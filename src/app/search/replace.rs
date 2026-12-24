//! Apply exactly the displayed ranges. Recheck the editor and the disk
//! before writing, preserving unrelated unsaved edits and original codecs.
use super::*;
use engine::{File, Hit, read_limited, regular_file};
use std::io::{self, Write};

#[derive(Clone, Copy, Debug)]
pub(super) enum Target {
    All,
    File(usize),
    Match(usize, usize),
}

pub(super) struct Transaction {
    remaining: std::collections::VecDeque<(usize, Option<usize>)>,
    pattern: matching::Pattern,
    replacement: String,
    preserve: bool,
    replaced: usize,
    written: usize,
    failures: Vec<String>,
}

fn changed() -> io::Error {
    io::Error::other("The document changed after the search. Refresh results first.")
}

fn edit_text(
    text: &str,
    hits: &[Hit],
    pattern: &matching::Pattern,
    template: &str,
    preserve: bool,
) -> io::Result<String> {
    let mut output = String::with_capacity(text.len());
    let mut last = 0;
    for hit in hits {
        output.push_str(text.get(last..hit.bytes.start).ok_or_else(changed)?);
        let new = pattern
            .replacement_at(text, hit.bytes.clone(), template, preserve)
            .ok_or_else(changed)?;
        output.push_str(&new);
        last = hit.bytes.end;
    }
    output.push_str(text.get(last..).ok_or_else(changed)?);
    Ok(output)
}

fn write_verified(options: &Options, file: &File, bytes: &[u8]) -> io::Result<fs::Metadata> {
    let meta = regular_file(options.root_for(&file.path)?, &file.path)?;
    if meta.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let parent = file.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".rust-code-search-")
        .tempfile_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().set_permissions(meta.permissions())?;
    temp.as_file().sync_all()?;
    regular_file(options.root_for(&file.path)?, &file.path)?;
    let current = read_limited(&file.path, options.max_bytes)?;
    if Some(documents::fingerprint(&current)) != file.disk {
        return Err(changed());
    }
    if current != bytes {
        temp.persist(&file.path).map_err(|e| e.error)?;
    }
    fs::metadata(&file.path)
}

impl Transaction {
    pub(super) fn new(search: &Search, target: Target) -> Option<Self> {
        let pattern = search.options.as_ref()?.query.compile().ok()?;
        let remaining = match target {
            Target::All => (0..search.files.len()).map(|i| (i, None)).collect(),
            Target::File(i) => [(i, None)].into(),
            Target::Match(i, j) => [(i, Some(j))].into(),
        };
        Some(Self {
            remaining,
            pattern,
            replacement: search.replacement.clone(),
            preserve: search.preserve,
            replaced: 0,
            written: 0,
            failures: Vec::new(),
        })
    }

    fn apply(
        &self,
        options: &Options,
        file: &File,
        only: Option<usize>,
        open: Option<&mut EditorTab>,
    ) -> io::Result<usize> {
        let hits = match only {
            Some(j) => file.hits.get(j..j + 1).ok_or_else(changed)?,
            None => file.hits.as_slice(),
        };
        if hits.is_empty() {
            return Ok(0);
        }
        let (source, crlf, encoding, dirty) = if let Some(tab) = open.as_deref() {
            if !tab.editable() || tab.disk_fingerprint != file.disk {
                return Err(changed());
            }
            (tab.content.clone(), tab.crlf, tab.encoding, tab.dirty())
        } else {
            regular_file(options.root_for(&file.path)?, &file.path)?;
            let bytes = read_limited(&file.path, options.max_bytes)?;
            if Some(documents::fingerprint(&bytes)) != file.disk {
                return Err(changed());
            }
            let (raw, encoding) = decode_file_text(&bytes).ok_or_else(changed)?;
            let crlf = raw.contains("\r\n");
            if crlf && raw.matches("\r\n").count() != raw.matches('\n').count() {
                return Err(io::Error::other(
                    "Mixed line endings. Open the file to choose an end-of-line format.",
                ));
            }
            (raw.replace("\r\n", "\n"), crlf, encoding, false)
        };
        if documents::fingerprint(source.as_bytes()) != file.content {
            return Err(changed());
        }
        let next = edit_text(
            &source,
            hits,
            &self.pattern,
            &self.replacement,
            self.preserve,
        )?;
        if next == source {
            return Ok(0);
        }
        let saved = if dirty {
            None
        } else {
            let bytes = encode_file_text(&next, crlf, encoding)?;
            let meta = write_verified(options, file, &bytes)?;
            Some((documents::fingerprint(&bytes), meta.modified().ok()))
        };
        if let Some(tab) = open {
            tab.finish_edit();
            tab.content = next;
            tab.preview = false;
            tab.multi.clear();
            let caret = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col)
                .min(tab.content.chars().count());
            tab.selection_request = Some((caret, caret));
            if let Some((stamp, modified)) = saved {
                tab.disk_fingerprint = Some(stamp);
                tab.modified_time = modified;
                tab.saved.clone_from(&tab.content);
                tab.disk_format = (crlf, encoding);
            }
            tab.finish_edit();
        }
        Ok(hits.len())
    }

    pub(super) fn advance(
        &mut self,
        search: &Search,
        app: &mut VSCodeClone,
        ctx: &egui::Context,
    ) -> bool {
        let Some(options) = search.options.as_ref() else {
            return true;
        };
        let start = Instant::now();
        while let Some((index, only)) = self.remaining.pop_front() {
            let Some(file) = search.files.get(index) else {
                continue;
            };
            let is_doc =
                |tab: &&mut EditorTab| tab.path.as_ref() == Some(&file.path) && tab.editable();
            let mut views = app
                .tabs
                .iter_mut()
                .chain(app.grid.other_tabs_mut())
                .filter(is_doc);
            let mut open = views.next();
            let conflict = open
                .as_ref()
                .is_some_and(|tab| views.any(|other| other.content != tab.content));
            drop(views);
            let outcome = if conflict {
                Err(changed())
            } else {
                self.apply(options, file, only, open.as_deref_mut())
            };
            match outcome {
                Ok(0) => {}
                Ok(count) => {
                    self.replaced += count;
                    self.written += 1;
                    if let Some(tab) = open {
                        let edited = tab.clone();
                        for other in app.tabs.iter_mut().chain(app.grid.other_tabs_mut()) {
                            if edited.view_id != other.view_id && edited.same_document(other) {
                                edited.update_copy(other);
                            }
                        }
                    }
                }
                Err(e) => self.failures.push(format!("{} — {e}", file.path.display())),
            }
            if start.elapsed() >= Duration::from_millis(10) && !self.remaining.is_empty() {
                ctx.request_repaint();
                return false;
            }
        }
        let mut message = format!(
            "Replaced {} in {}.",
            count_word(self.replaced, "match", "matches"),
            count_word(self.written, "file", "files")
        );
        if !self.failures.is_empty() {
            message.push_str(&format!(
                " Skipped {}. {}",
                self.failures.len(),
                self.failures[0]
            ));
            app.output_log.extend(std::mem::take(&mut self.failures));
        }
        app.notify(message);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::*;
    fn setup(
        text: &str,
        encoding: FileEncoding,
        crlf: bool,
    ) -> (tempfile::TempDir, Search, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.txt");
        fs::write(&path, encode_file_text(text, crlf, encoding).unwrap()).unwrap();
        let options = Options {
            root: dir.path().to_owned(),
            query: matching::Query {
                text: "fox".into(),
                ..Default::default()
            },
            max_results: 20000,
            max_bytes: 1024 * 1024,
            ..Default::default()
        };
        let files = super::super::engine::run_test(options.clone(), HashMap::new());
        let search = Search {
            files,
            options: Some(options),
            replacement: "bear".into(),
            ..Default::default()
        };
        (dir, search, path)
    }
    #[test]
    fn replaces_only_requested_matches_and_preserves_bom_and_crlf() {
        let (_dir, search, path) = setup("fox fox\nfox\n", FileEncoding::Utf16Le, true);
        let t = Transaction::new(&search, Target::All).unwrap();
        assert_eq!(
            t.apply(
                search.options.as_ref().unwrap(),
                &search.files[0],
                Some(1),
                None
            )
            .unwrap(),
            1
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            encode_file_text("fox bear\nfox\n", true, FileEncoding::Utf16Le).unwrap()
        );
        assert!(
            t.apply(
                search.options.as_ref().unwrap(),
                &search.files[0],
                None,
                None
            )
            .is_err()
        );
    }
    #[test]
    fn changed_files_are_never_overwritten() {
        let (_dir, search, path) = setup("fox", FileEncoding::Utf8, false);
        let t = Transaction::new(&search, Target::All).unwrap();
        fs::write(&path, "fox elsewhere").unwrap();
        assert!(
            t.apply(
                search.options.as_ref().unwrap(),
                &search.files[0],
                None,
                None
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "fox elsewhere");
    }
    #[test]
    fn unsaved_buffers_stay_dirty_and_do_not_flush_to_disk() {
        let (_dir, mut search, path) = setup("fox", FileEncoding::Utf8, false);
        let mut tab = EditorTab::file(path.clone());
        tab.content.push_str(" changed");
        search.files[0].content = documents::fingerprint(tab.content.as_bytes());
        let t = Transaction::new(&search, Target::All).unwrap();
        assert_eq!(
            t.apply(
                search.options.as_ref().unwrap(),
                &search.files[0],
                None,
                Some(&mut tab)
            )
            .unwrap(),
            1
        );
        assert_eq!(tab.content, "bear changed");
        assert_eq!(fs::read_to_string(&path).unwrap(), "fox");
        assert!(tab.dirty());
    }
    #[test]
    #[cfg(unix)]
    fn a_late_symlink_does_not_redirect_writes() {
        let (dir, search, path) = setup("fox", FileEncoding::Utf8, false);
        let target = dir.path().join("other.txt");
        fs::rename(&path, &target).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let t = Transaction::new(&search, Target::All).unwrap();
        assert!(
            t.apply(
                search.options.as_ref().unwrap(),
                &search.files[0],
                None,
                None
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "fox");
    }
}
