//! One cancellable search per window. Walk and decode on the worker, send
//! only previews and verified ranges to the UI. Never follow a workspace link.
use super::*;
use crate::app::matching::{Pattern, Position, Query};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::{
    io::{self, Read},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Options {
    pub root: PathBuf,
    pub extra_roots: Vec<PathBuf>,
    pub query: Query,
    pub include: String,
    pub exclude: String,
    pub defaults: Vec<String>,
    pub ignore: bool,
    pub open_only: bool,
    pub max_results: usize,
    pub max_bytes: u64,
    pub preview_regex: Option<(String, bool)>,
}

fn containing_root<'a>(roots: &'a [PathBuf], path: &Path) -> Option<&'a Path> {
    roots
        .iter()
        .map(PathBuf::as_path)
        .filter(|base| path.starts_with(base))
        .max_by_key(|p| p.components().count())
}
impl Options {
    pub(super) fn root_for(&self, path: &Path) -> io::Result<&Path> {
        std::iter::once(self.root.as_path())
            .chain(self.extra_roots.iter().map(PathBuf::as_path))
            .filter(|base| path.starts_with(base))
            .max_by_key(|base| base.components().count())
            .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }
}

pub(super) struct OpenDoc {
    pub text: String,
    pub disk: Option<u64>,
}

#[derive(Debug)]
pub(super) struct Hit {
    pub bytes: Range<usize>,
    pub chars: Range<usize>,
    pub line: usize,
    pub column: usize,
    pub before: String,
    pub matched: String,
    pub after: String,
    pub preview: Option<String>,
}

#[derive(Debug)]
pub(super) struct File {
    pub path: PathBuf,
    pub disk: Option<u64>,
    pub content: u64,
    pub hits: Vec<Hit>,
}

#[derive(Debug, Default)]
pub(super) struct Batch {
    pub files: Vec<File>,
    pub skipped: usize,
    pub truncated: bool,
    pub done: bool,
}

pub(super) struct Job {
    pub output: mpsc::Receiver<Batch>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

// Commas inside a brace expression or character class are part of the glob.
pub(in crate::app) fn split_patterns(text: &str) -> Vec<String> {
    let mut patterns = Vec::new();
    let mut depth = 0usize;
    let mut from = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                patterns.push(text[from..i].trim().to_owned());
                from = i + 1;
            }
            _ => {}
        }
    }
    patterns.push(text[from..].trim().to_owned());
    patterns.retain(|pat| !pat.is_empty());
    patterns
}

pub(in crate::app) fn globs(patterns: Vec<String>) -> Result<GlobSet, String> {
    let mut set = GlobSetBuilder::new();
    for raw in patterns {
        let raw = raw.replace('\\', "/");
        let rooted = raw.starts_with("./") || raw.starts_with('/');
        let pat = raw.trim_start_matches("./").trim_matches('/');
        if pat.is_empty() {
            continue;
        }
        let pat = if rooted || pat.starts_with("**/") {
            pat.to_owned()
        } else {
            format!("**/{pat}")
        };
        // Bare directory patterns apply to every child of the folder.
        for expression in [&pat, &format!("{pat}/**")] {
            set.add(
                GlobBuilder::new(expression)
                    .literal_separator(true)
                    .case_insensitive(cfg!(windows))
                    .build()
                    .map_err(|e| e.to_string())?,
            );
        }
    }
    set.build().map_err(|e| e.to_string())
}

struct Filter {
    include: GlobSet,
    exclude: GlobSet,
}
impl Filter {
    fn new(options: &Options) -> Result<Self, String> {
        let include = globs(split_patterns(&options.include))?;
        let mut exclude = split_patterns(&options.exclude);
        exclude.extend(options.defaults.clone());
        exclude.extend([".git", ".svn", ".hg"].map(str::to_owned));
        Ok(Self {
            include,
            exclude: globs(exclude)?,
        })
    }
    fn allows(&self, relative: &Path) -> bool {
        (self.include.is_empty() || self.include.is_match(relative))
            && !self.exclude.is_match(relative)
    }
}

// Reject links in any component, including a directory swapped out since
// the search. This also rejects local paths containing ".." from a provider.
pub(super) fn regular_file(root: &Path, path: &Path) -> io::Result<fs::Metadata> {
    use std::path::Component;
    let relative = path
        .strip_prefix(root)
        .map_err(|_| io::ErrorKind::PermissionDenied)?;
    let mut current = root.to_path_buf();
    let mut last = None;
    for part in relative.components() {
        if let Component::Normal(seg) = part {
            current.push(seg);
        } else {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let metadata = fs::symlink_metadata(&current)?;
        if metadata.file_type().is_symlink() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        last = Some(metadata);
    }
    last.filter(fs::Metadata::is_file)
        .ok_or(io::ErrorKind::InvalidInput.into())
}

pub(super) fn read_limited(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(meta.len().min(1024 * 1024) as usize);
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn load(path: &Path, max: u64) -> io::Result<Option<OpenDoc>> {
    let bytes = read_limited(path, max)?;
    let Some((text, _)) = decode_file_text(&bytes) else {
        return Ok(None);
    };
    if text.contains('\0') {
        return Ok(None);
    }
    let text = if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text
    };
    Ok(Some(OpenDoc {
        text,
        disk: Some(documents::fingerprint(&bytes)),
    }))
}

pub(super) fn short(text: &str, limit: usize) -> String {
    let end = text.floor_char_boundary(limit.min(text.len()));
    let mut s = text[..end].replace(['\n', '\r'], "↵").replace('\t', "    ");
    if end < text.len() {
        s.push('…');
    }
    s
}

fn search_document(
    options: &Options,
    pattern: &Pattern,
    path: PathBuf,
    doc: OpenDoc,
    cancel: &AtomicBool,
    remaining: &mut usize,
) -> Option<File> {
    let text = &doc.text;
    let mut pos = Position::default();
    let mut hits = Vec::new();
    for range in pattern.ranges(text) {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if *remaining == 0 {
            break;
        }
        pos.advance(text, range.start);
        let (line, column, first) = (pos.line, pos.column, pos.index);
        let start = text.ceil_char_boundary(pos.line_start.max(range.start.saturating_sub(128)));
        let before = text[start..range.start].trim_start();
        let before = if start > pos.line_start {
            format!("…{before}")
        } else {
            before.to_owned()
        };
        let matched = short(&text[range.clone()], 256);
        let preview = options
            .preview_regex
            .as_ref()
            .and_then(|(template, preserve)| {
                pattern.replacement_at(text, range.clone(), template, *preserve)
            })
            .map(|new| short(&new, 256));
        let end = text.floor_char_boundary((range.end + 256).min(text.len()));
        let after = text[range.end..end]
            .split('\n')
            .next()
            .unwrap_or("")
            .trim_end();
        pos.advance(text, range.end);
        hits.push(Hit {
            bytes: range,
            chars: first..pos.index,
            line,
            column,
            before: short(&before, 256),
            matched,
            after: short(after, 256),
            preview,
        });
        *remaining -= 1;
    }
    if hits.is_empty() {
        return None;
    }
    Some(File {
        path,
        disk: doc.disk,
        content: documents::fingerprint(text.as_bytes()),
        hits,
    })
}

fn scan(
    options: Options,
    pattern: Pattern,
    filter: Filter,
    mut buffers: HashMap<PathBuf, OpenDoc>,
    cancel: &AtomicBool,
    mut send: impl FnMut(Batch) -> bool,
) {
    let mut batch = Batch::default();
    let mut remaining = options.max_results;
    let mut last = Instant::now();
    let root = options.root.clone();
    let mut tree = ignore::WalkBuilder::new(&root);
    let ignore = options.ignore;
    let excluded = filter.exclude.clone();
    let mut roots = vec![root.clone()];
    for path in &options.extra_roots {
        tree.add(path);
        roots.push(path.clone());
    }
    let mut seen = std::collections::HashSet::new();
    tree.hidden(false)
        .parents(false)
        .ignore(ignore)
        .git_ignore(ignore)
        .git_exclude(ignore)
        .git_global(false)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |entry| {
            entry.depth() == 0
                || (!entry.path_is_symlink()
                    && containing_root(&roots, entry.path())
                        .and_then(|base| entry.path().strip_prefix(base).ok())
                        .is_some_and(|rel| !excluded.is_match(rel)))
        });
    let files: Box<dyn Iterator<Item = Result<PathBuf, ()>>> = if options.open_only {
        let mut paths = buffers.keys().cloned().collect::<Vec<_>>();
        paths.sort();
        Box::new(paths.into_iter().map(Ok))
    } else {
        Box::new(tree.build().filter_map(|entry| match entry {
            Ok(item) if item.file_type().is_some_and(|t| t.is_file()) => Some(Ok(item.into_path())),
            Ok(_) => None,
            Err(_) => Some(Err(())),
        }))
    };
    for path in files {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(path) = path else {
            batch.skipped += 1;
            continue;
        };
        if !options.extra_roots.is_empty() && !seen.insert(path.clone()) {
            continue;
        }
        let relative = options
            .root_for(&path)
            .ok()
            .and_then(|base| path.strip_prefix(base).ok())
            .or_else(|| {
                (options.open_only && buffers.contains_key(&path)).then_some(path.as_path())
            });
        if !relative.is_some_and(|rel| filter.allows(rel)) {
            continue;
        }
        let doc = if let Some(doc) = buffers.remove(&path) {
            doc
        } else {
            match load(&path, options.max_bytes) {
                Ok(Some(doc)) => doc,
                Ok(None) => continue,
                Err(_) => {
                    batch.skipped += 1;
                    continue;
                }
            }
        };
        if let Some(file) = search_document(&options, &pattern, path, doc, cancel, &mut remaining) {
            batch.files.push(file);
        }
        if remaining == 0 {
            batch.truncated = true;
            break;
        }
        if !batch.files.is_empty() && last.elapsed().as_millis() > 80 {
            if !send(std::mem::take(&mut batch)) {
                return;
            }
            last = Instant::now();
        }
    }
    batch.done = true;
    if !cancel.load(Ordering::Relaxed) {
        send(batch);
    }
}

pub(super) fn start(
    options: Options,
    docs: HashMap<PathBuf, OpenDoc>,
    ctx: egui::Context,
) -> Result<Job, String> {
    let pattern = options.query.compile()?;
    let filter = Filter::new(&options)?;
    let (tx, output) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::Builder::new()
        .name("workspace-search".into())
        .spawn(move || {
            scan(options, pattern, filter, docs, &flag, |batch| {
                let ok = tx.send(batch).is_ok();
                ctx.request_repaint();
                ok
            });
        })
        .map_err(|e| e.to_string())?;
    Ok(Job { output, cancel })
}
#[cfg(test)]
pub(super) fn run_test(options: Options, docs: HashMap<PathBuf, OpenDoc>) -> Vec<File> {
    let pat = options.query.compile().unwrap();
    let filter = Filter::new(&options).unwrap();
    let mut files = Vec::new();
    scan(options, pat, filter, docs, &AtomicBool::new(false), |b| {
        files.extend(b.files);
        true
    });
    files
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_each_root_once_with_relative_includes() {
        let temp = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("client", "fox"),
            ("server", "fox"),
            ("client/nested", "fox"),
        ] {
            let dir = temp.path().join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("sample.txt"), text).unwrap();
        }
        let mut options = opts(&temp.path().join("client"));
        options.extra_roots = vec![
            temp.path().join("server"),
            temp.path().join("client/nested"),
        ];
        options.query.text = "fox".into();
        options.include = "*.txt".into();
        let hits = run_test(options, HashMap::new());
        assert_eq!(hits.len(), 3);
    }
    fn opts(root: &Path) -> Options {
        Options {
            root: root.to_owned(),
            query: Query {
                text: "foo".into(),
                ..Default::default()
            },
            ignore: true,
            max_results: 20000,
            max_bytes: 1024 * 1024,
            ..Default::default()
        }
    }
    #[test]
    fn counts_all_occurrences_and_respects_exclusions_and_open_buffers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join(".gitignore"), "*.tmp\n").unwrap();
        fs::write(root.join("src/skip.tmp"), "foo").unwrap();
        fs::write(root.join("src/a.rs"), "foo foo\n".repeat(400)).unwrap();
        fs::write(root.join("binary"), "foo\0bin").unwrap();
        fs::write(root.join("empty.txt"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("loop")).unwrap();
        let mut options = opts(root);
        let doc = OpenDoc {
            text: "😀FOO\r\n".into(),
            disk: None,
        };
        let files = run_test(
            options.clone(),
            HashMap::from([(root.join("empty.txt"), doc)]),
        );
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].hits[0].bytes, 4..7);
        assert_eq!(files[0].hits[0].chars, 1..4);
        assert_eq!(files[1].hits.len(), 800);
        assert_eq!(files[1].hits[799].line, 399);
        assert_eq!(files[1].hits[799].column, 4);
        options.ignore = false;
        options.include = "src/**/*.{tmp,rs},foo.txt".into();
        options.exclude = "*.rs".into();
        let files = run_test(options.clone(), HashMap::new());
        assert_eq!(files.len(), 1);
        assert!(files[0].path.ends_with("skip.tmp"));
        options.exclude.clear();
        options.max_results = 23;
        let files = run_test(options, HashMap::new());
        assert_eq!(files[0].hits.len(), 23);
    }
    #[test]
    fn directory_patterns_and_rooted_include() {
        let mut options = opts(Path::new("src"));
        options.include = "./app, **/*.{js,ts}".into();
        options.exclude = "node_modules,not/*".into();
        let filter = Filter::new(&options).unwrap();
        assert!(filter.allows(Path::new("app/test.txt")));
        assert!(!filter.allows(Path::new("other/app/test.txt")));
        assert!(filter.allows(Path::new("other/a.ts")));
        assert!(!filter.allows(Path::new("app/node_modules/b.js")));
        assert!(!filter.allows(Path::new("app/.git/config")));
        assert!(!filter.allows(Path::new("not/a.ts")));
    }
    #[test]
    fn regex_previews_use_the_same_captures_as_the_replacement() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), "name=7\nname=43\n").unwrap();
        let mut options = opts(dir.path());
        options.query.regex = true;
        options.query.text = r"^(\w+)=(\d+)$".into();
        options.preview_regex = Some(("$2.$1".to_owned(), false));
        let files = run_test(options, HashMap::new());
        assert_eq!(files[0].hits[1].preview.as_deref(), Some("43.name"));
    }
}
