//! Stage a provider's workspace edit in memory. A failure in the last
//! file must leave the first file untouched. Closed files join the workbench
//! as dirty editors so save, undo, conflicts, encoding and hot exit still work.
use super::*;
use std::collections::BTreeMap;

type Checked<T> = Result<T, &'static str>;
const INVALID: &str = "The provider returned an invalid edit.";
const OUTSIDE: &str = "The edit includes a file outside this trusted workspace.";
const CHANGED: &str = "The document changed after the request was sent.";
const FILE_OP: &str =
    "This edit requires file operations that the editor cannot apply automatically.";

#[derive(Default)]
struct Changes {
    version: Option<u64>,
    edits: Vec<Value>,
}
type Batch = BTreeMap<PathBuf, Changes>;

fn document_path(uri: &str) -> Checked<PathBuf> {
    path_from_file_uri(uri).ok_or(OUTSIDE)
}

fn parse_edit(value: &Value) -> Checked<Batch> {
    let mut batch = Batch::new();
    if let Some(documents) = value.get("documentChanges") {
        for doc in documents.as_array().ok_or(INVALID)? {
            if doc.get("kind").is_some() {
                return Err(FILE_OP);
            }
            let target = doc.get("textDocument").ok_or(INVALID)?;
            let path = document_path(target["uri"].as_str().ok_or(INVALID)?)?;
            let version = if target["version"].is_null() {
                None
            } else {
                Some(target["version"].as_u64().ok_or(INVALID)?)
            };
            let edits = doc["edits"].as_array().ok_or(INVALID)?.clone();
            if batch.insert(path, Changes { version, edits }).is_some() {
                return Err("The same document occurs twice in this edit.");
            }
        }
    } else {
        for (uri, edits) in value["changes"].as_object().ok_or(INVALID)? {
            batch
                .entry(document_path(uri)?)
                .or_default()
                .edits
                .extend_from_slice(edits.as_array().ok_or(INVALID)?);
        }
    }
    if let Some(annotations) = value["changeAnnotations"].as_object() {
        for edit in batch.values().flat_map(|group| &group.edits) {
            if let Some(key) = edit["annotationId"].as_str()
                && annotations
                    .get(key)
                    .is_some_and(|a| a["needsConfirmation"] == true)
            {
                return Err("The provider requires confirmation before applying this edit.");
            }
        }
    }
    Ok(batch)
}

fn operations(message: &Value) -> Checked<Vec<Value>> {
    message["operations"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .filter(|operation| operation["kind"] != "eol")
        .map(|operation| {
            let kind = operation["kind"].as_str().ok_or(INVALID)?;
            let range = match kind {
                "insert" => {
                    let p = operation.get("position").ok_or(INVALID)?;
                    json!({"start":p,"end":p})
                }
                "replace" | "delete" => operation.get("range").ok_or(INVALID)?.clone(),
                _ => return Err(FILE_OP),
            };
            let text = if kind == "delete" {
                ""
            } else {
                operation["value"].as_str().ok_or(INVALID)?
            };
            Ok(json!({"range":range,"newText":text}))
        })
        .collect()
}

struct Source<'a> {
    text: &'a str,
    lines: Vec<usize>,
}
impl<'a> Source<'a> {
    fn new(text: &'a str) -> Self {
        let lines = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, lines }
    }
    fn offset(&self, point: &Value) -> Checked<usize> {
        let (line, mut units) = json_position(point).ok_or(INVALID)?;
        let start = *self.lines.get(line).ok_or(INVALID)?;
        let end = self
            .lines
            .get(line + 1)
            .map_or(self.text.len(), |next| next - 1);
        let slice = &self.text[start..end];
        if slice.is_ascii() {
            return if units <= slice.len() {
                Ok(start + units)
            } else {
                Err(INVALID)
            };
        }
        for (i, ch) in slice.char_indices() {
            if units == 0 {
                return Ok(start + i);
            }
            units = units.checked_sub(ch.len_utf16()).ok_or(INVALID)?;
        }
        if units == 0 { Ok(end) } else { Err(INVALID) }
    }
}

struct Replacement {
    start: usize,
    end: usize,
    text: String,
}
struct Prepared {
    text: String,
    // Ranges relative to the original document, in editor character units.
    shifts: Vec<(usize, usize, usize)>,
}
impl Prepared {
    fn new(original: &str, edits: &[Value]) -> Checked<Self> {
        let source = Source::new(original);
        let mut deltas = Vec::with_capacity(edits.len());
        for edit in edits {
            let range = &edit["range"];
            let start = source.offset(&range["start"])?;
            let end = source.offset(&range["end"])?;
            if end < start {
                return Err(INVALID);
            }
            let text = edit["newText"]
                .as_str()
                .ok_or(INVALID)?
                .replace("\r\n", "\n");
            deltas.push(Replacement { start, end, text });
        }
        // Stable ordering keeps multiple insertions at one offset in the
        // order supplied by the provider, ahead of a following replacement.
        deltas.sort_by_key(|edit| (edit.start, edit.end));
        let mut text = String::with_capacity(original.len());
        let mut shifts = Vec::with_capacity(deltas.len());
        let (mut at, mut chars) = (0, 0);
        for delta in deltas {
            if delta.start < at {
                return Err("The provider returned overlapping edits.");
            }
            let prefix = &original[at..delta.start];
            text.push_str(prefix);
            text.push_str(&delta.text);
            let start = chars + prefix.chars().count();
            chars = start + original[delta.start..delta.end].chars().count();
            shifts.push((start, chars, delta.text.chars().count()));
            at = delta.end;
        }
        text.push_str(&original[at..]);
        Ok(Self { text, shifts })
    }

    fn cursor(&self, old: usize) -> usize {
        let (mut previous, mut at) = (0, 0);
        for &(start, end, len) in &self.shifts {
            if old < start {
                break;
            }
            at += start - previous;
            if old < end {
                return at + (old - start).min(len);
            }
            at += len;
            previous = end;
        }
        at + old.saturating_sub(previous)
    }

    fn apply(self, tab: &mut EditorTab) {
        if self.text == tab.content {
            return;
        }
        tab.finish_edit();
        let caret = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col);
        let (anchor, head) = tab.selection_request.unwrap_or((caret, caret));
        let next = (self.cursor(anchor), self.cursor(head));
        for (a, b) in &mut tab.multi.extra {
            *a = self.cursor(*a);
            *b = self.cursor(*b);
        }
        tab.selection_request = Some(next);
        tab.content = self.text;
        (tab.cursor_line, tab.cursor_col) = line_col_at_char(&tab.content, next.1);
        tab.pairs = typing::Pairs::default();
        tab.restore_position = false;
        tab.preview = false;
        tab.finish_edit();
    }
}

enum Target {
    Existing { group: usize, index: usize },
    Closed(Box<EditorTab>),
}
struct Staged {
    target: Target,
    edit: Prepared,
}
impl VSCodeClone {
    fn stage_edits(&self, batch: Batch) -> Checked<Vec<Staged>> {
        if !self.workspace_trusted || crate::cli::config().disable_extensions {
            return Err(OUTSIDE);
        }
        let mut staged = Vec::with_capacity(batch.len());
        let mut targets = HashSet::new();
        for (requested, changes) in batch {
            if changes.edits.is_empty() {
                continue;
            }
            let path = requested
                .canonicalize()
                .map_err(|_| "The provider selected an unavailable file.")?;
            if !path.is_file()
                || self.scope.root(&path).is_none()
                || self.scope.root(&requested).is_none()
            {
                return Err(OUTSIDE);
            }
            if !targets.insert(path.clone()) {
                return Err("The edit includes multiple paths to the same file.");
            }
            let find = |tab: &EditorTab| {
                tab.editable()
                    && tab
                        .path
                        .as_ref()
                        .is_some_and(|p| p == &requested || p == &path)
            };
            let target = std::iter::once(self.grid.loaded)
                .chain(0..self.grid.len())
                .find_map(|group| {
                    self.group(group)
                        .0
                        .iter()
                        .position(find)
                        .map(|index| Target::Existing { group, index })
                })
                .unwrap_or_else(|| Target::Closed(Box::new(EditorTab::file(path))));
            let tab = match &target {
                Target::Existing { group, index } => &self.group(*group).0[*index],
                Target::Closed(tab) => tab.as_ref(),
            };
            if !tab.editable() || tab.disk_fingerprint.is_none() {
                return Err("This document cannot be edited.");
            }
            if let Some(version) = changes.version {
                let Some(current) = tab.path.as_ref().and_then(|p| self.lsp_versions.get(p)) else {
                    return Err(CHANGED);
                };
                if version != current.0
                    || documents::fingerprint(tab.content.as_bytes()) != current.1
                {
                    return Err(CHANGED);
                }
            }
            let edit = Prepared::new(&tab.content, &changes.edits)?;
            if edit.text != tab.content {
                staged.push(Staged { target, edit });
            }
        }
        Ok(staged)
    }

    fn commit_edits(&mut self, batch: Checked<Batch>) -> bool {
        let staged = match batch.and_then(|batch| self.stage_edits(batch)) {
            Ok(edits) => edits,
            Err(error) => {
                self.notify(format!("Could not apply changes. {error}"));
                return false;
            }
        };
        if staged.is_empty() {
            return true;
        }
        let count = staged.len();
        let mut group = Vec::with_capacity(count);
        let original = self.grid.loaded;
        for Staged { target, edit } in staged {
            let index = match target {
                Target::Existing { group, index } => {
                    self.mount(group);
                    index
                }
                Target::Closed(tab) => {
                    self.mount(original);
                    self.tabs.push(*tab);
                    self.tabs.len() - 1
                }
            };
            let (tabs, others) = (&mut self.tabs, self.grid.other_tabs_mut());
            let (before, rest) = tabs.split_at_mut(index);
            let (tab, after) = rest.split_first_mut().expect("validated workspace edit");
            edit.apply(tab);
            group.push(tab.history.clone());
            for peer in before.iter_mut().chain(after).chain(others) {
                if tab.same_document(peer) {
                    tab.update_copy(peer);
                }
            }
        }
        self.mount(original);
        if count > 1 {
            history::group_edits(&group);
            self.notify(format!("Applied changes to {count} files."));
        }
        self.last_edit_at = Some(std::time::Instant::now());
        self.suggest.close();
        self.snippet_tabstops.clear();
        self.search.invalidate();
        true
    }

    pub(in crate::app) fn apply_rename_workspace_edit(&mut self, value: &Value) -> bool {
        self.commit_edits(parse_edit(value))
    }

    pub(in crate::app) fn apply_text_edits(&mut self, path: &Path, edits: &[Value]) {
        let mut batch = Batch::new();
        batch.insert(
            path.to_owned(),
            Changes {
                version: None,
                edits: edits.to_vec(),
            },
        );
        self.commit_edits(Ok(batch));
    }

    pub(in crate::app) fn apply_extension_edit(&mut self, extension: &str, value: &Value) {
        let original = self.grid.loaded;
        let result = operations(value).and_then(|ops| {
            if !self.workspace_trusted {
                return Err(OUTSIDE);
            }
            let file = value["file"].as_str().ok_or(INVALID)?;
            let (group, index) = self
                .extension_view(file, value["view"].as_u64())
                .ok_or(CHANGED)?;
            self.mount(group);
            let (before, rest) = self.tabs.split_at_mut(index);
            let (tab, after) = rest.split_first_mut().ok_or(CHANGED)?;
            if !tab.text_editable() || self.extension_host.model.get(file).is_none() {
                return Err(OUTSIDE);
            }
            if let Some(version) = value["version"].as_u64()
                && !self
                    .extension_host
                    .model
                    .current(file, version, &tab.content)
            {
                return Err(CHANGED);
            }
            let eol = value["operations"]
                .as_array()
                .and_then(|list| list.iter().rev().find(|op| op["kind"] == "eol"))
                .map(|op| match op["eol"].as_u64() {
                    Some(1) => Ok(false),
                    Some(2) => Ok(true),
                    _ => Err(INVALID),
                })
                .transpose()?;
            let prepared = Prepared::new(&tab.content, &ops)?;
            tab.selection_request = tab.selection_request.or(tab.viewport.selection);
            prepared.apply(tab);
            if let Some(crlf) = eol
                && crlf != tab.crlf
            {
                tab.finish_edit();
                tab.crlf = crlf;
                tab.preview = false;
                tab.finish_edit();
            }
            for peer in before
                .iter_mut()
                .chain(after)
                .chain(self.grid.other_tabs_mut())
            {
                if tab.same_document(peer) {
                    tab.update_copy(peer);
                }
            }
            self.last_edit_at = Some(std::time::Instant::now());
            Ok(())
        });
        self.mount(original);
        self.sync_extension_editor_state();
        if let Err(error) = result {
            self.notify(format!("Could not apply changes. {error}"));
        }
        self.extension_host.send_to(
            extension,
            &json!({"type":"editResult","id":value["id"],"success":result.is_ok()}),
        );
    }

    pub(in crate::app) fn apply_extension_workspace_edit(&mut self, value: &Value) -> bool {
        let batch = (|| {
            let mut batch = Batch::new();
            for entry in value["entries"].as_array().ok_or(INVALID)? {
                let file = entry["file"].as_str().ok_or(INVALID)?;
                if let Some(version) = entry["version"].as_u64() {
                    let (group, index) = self.extension_view(file, None).ok_or(CHANGED)?;
                    let candidate = &self.group(group).0[index];
                    if !self
                        .extension_host
                        .model
                        .current(file, version, &candidate.content)
                    {
                        return Err(CHANGED);
                    }
                }
                let path = if file.starts_with("file:") {
                    document_path(file)?
                } else {
                    self.workspace.join(file)
                };
                batch
                    .entry(path)
                    .or_default()
                    .edits
                    .extend(operations(entry)?);
            }
            Ok(batch)
        })();
        let applied = self.commit_edits(batch);
        self.sync_extension_editor_state();
        applied
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn edit(start: usize, end: usize, value: &str) -> Value {
        json!({"range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},"newText":value})
    }
    #[test]
    fn multiple_insertions_preserve_order_and_utf16_offsets() {
        let source = "🦀 old name\nend";
        let prepared = Prepared::new(
            source,
            &[
                edit(7, 11, "title"),
                edit(3, 3, "first "),
                edit(3, 3, "second "),
                edit(3, 6, "new"),
            ],
        )
        .unwrap();
        assert_eq!(prepared.text, "🦀 first second new title\nend");
        assert_eq!(prepared.cursor(2), 15);
        assert_eq!(prepared.cursor(10), 24);
        let mut tab = EditorTab::untitled(1);
        tab.content = source.into();
        tab.selection_request = Some((2, 10));
        prepared.apply(&mut tab);
        assert_eq!(tab.selection_request, Some((15, 24)));
        assert!(tab.undo_edit(false));
        assert_eq!(tab.content, source);
        assert_eq!(tab.selection_request, Some((2, 10)));
        assert!(tab.undo_edit(true));
        assert_eq!(tab.content, "🦀 first second new title\nend");
    }
    #[test]
    fn invalid_ranges_cannot_be_silently_clamped() {
        let source = "🦀 ab\nc";
        for set in [
            vec![edit(1, 3, "X")],
            vec![edit(0, 1, "X")],
            vec![edit(3, 2, "X")],
            vec![edit(2, 900, "X")],
            vec![edit(0, 3, "X"), edit(2, 4, "Y")],
            vec![edit(2, 5, "X"), edit(3, 3, "Y")],
            vec![json!({"newText":"missing range"})],
        ] {
            assert!(Prepared::new(source, &set).is_err());
        }
    }
    #[test]
    fn multiline_edits_and_final_empty_line() {
        let source = "one\n🦀 two\n";
        let value = json!({"range":{"start":{"line":1,"character":2},"end":{"line":2,"character":0}},"newText":"\r\nnew\r\n"});
        let prepared = Prepared::new(source, &[value]).unwrap();
        assert_eq!(prepared.text, "one\n🦀\nnew\n");
    }
    #[test]
    fn unsupported_workspace_operations_fail_as_a_batch() {
        let path = std::env::temp_dir().join("sandbox #文.rs");
        let uri = crate::lsp::file_uri(&path);
        let change =
            json!({"textDocument":{"uri":uri,"version":7},"edits":[edit(0,0,"use item;\n")]});
        let good = parse_edit(&json!({"documentChanges":[change]})).unwrap();
        assert_eq!(good[&path].version, Some(7));
        let invalid = json!({"documentChanges":[change,{"kind":"delete","uri":uri}]});
        assert!(matches!(parse_edit(&invalid), Err(FILE_OP)));
        assert!(parse_edit(&json!({"changes":{"https://example.org/":[edit(0,0,"X")]}})).is_err());
        assert!(parse_edit(&json!({"documentChanges":[change,change]})).is_err());
    }
}
