//! Resolve provider locations, or look for declarations and whole words
//! when a language has no provider. Disk reads stay off the UI thread.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

const MAX_HITS: usize = 5000;
const MAX_FILE: u64 = 8 * 1024 * 1024;

pub(super) struct Worker {
    pub receive: mpsc::Receiver<Results>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
pub(super) struct Sources {
    pub roots: Vec<PathBuf>,
    pub open: HashMap<PathBuf, String>,
}
fn read(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let raw = fs::read(path).ok()?;
    if !raw.starts_with(&[0xff, 0xfe])
        && !raw.starts_with(&[0xfe, 0xff])
        && raw.iter().take(8192).any(|b| *b == 0)
    {
        return None;
    }
    decode_file_text(&raw).map(|(text, _)| text.replace("\r\n", "\n"))
}

fn word_boundary(c: char) -> bool {
    !c.is_alphanumeric() && !matches!(c, '_' | '$')
}

fn lookup(query: &Query, path: &Path, text: &str, hits: &mut Vec<Hit>) {
    for (i, row) in text.split('\n').enumerate() {
        if !row.contains(&query.word) {
            continue;
        }
        if query.kind != Kind::References {
            let declaration = picker::declaration(row, false);
            let mut matches = declaration.is_some_and(|(name, kind)| {
                name == query.word
                    && (query.kind != Kind::Type || matches!(kind, 5 | 10 | 11 | 23 | 26))
            });
            if query.kind == Kind::Implementation && row.trim_start().starts_with("impl ") {
                matches = true;
            }
            if !matches {
                continue;
            }
        }
        for (at, word) in row.match_indices(&query.word) {
            if row[..at]
                .chars()
                .next_back()
                .is_some_and(|c| !word_boundary(c))
                || row[at + word.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| !word_boundary(c))
            {
                continue;
            }
            let col = row[..at].encode_utf16().count();
            let location = Location {
                path: path.to_owned(),
                line: i,
                col,
                end: col + word.encode_utf16().count(),
            };
            hits.push(Hit::new(location, row, word));
            if hits.len() >= MAX_HITS {
                return;
            }
            if query.kind != Kind::References {
                break;
            }
        }
    }
}

impl Sources {
    fn fallback(&self, query: &Query, cancel: &AtomicBool) -> Vec<Hit> {
        let mut hits = Vec::new();
        for (path, text) in &self.open {
            if path == &query.path || self.roots.iter().any(|r| path.starts_with(r)) {
                lookup(query, path, text, &mut hits);
                if hits.len() >= MAX_HITS || cancel.load(Ordering::Relaxed) {
                    return hits;
                }
            }
        }
        let Some(root) = self.roots.first() else {
            return hits;
        };
        let mut walk = ignore::WalkBuilder::new(root);
        for extra in &self.roots[1..] {
            walk.add(extra);
        }
        walk.follow_links(false)
            .max_filesize(Some(MAX_FILE))
            .require_git(false)
            .filter_entry(|entry| {
                !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "node_modules" | "target" | "__pycache__" | ".venv")
                )
            });
        for item in walk.build().flatten() {
            if cancel.load(Ordering::Relaxed) || hits.len() >= MAX_HITS {
                break;
            }
            let path = item.path();
            if !item.file_type().is_some_and(|kind| kind.is_file()) || self.open.contains_key(path)
            {
                continue;
            }
            if query.kind != Kind::References
                && path_lsp_language(&query.path).is_some()
                && path_lsp_language(path) != path_lsp_language(&query.path)
            {
                continue;
            }
            if let Some(text) = read(path) {
                lookup(query, path, &text, &mut hits);
            }
        }
        hits
    }

    fn resolve(
        &self,
        query: &Query,
        mut locations: Vec<Location>,
        cancel: &AtomicBool,
    ) -> Vec<Hit> {
        let mut hits = Vec::new();
        locations.sort_unstable();
        locations.dedup();
        let mut group = locations.as_slice();
        while let Some(first) = group.first() {
            if cancel.load(Ordering::Relaxed) || hits.len() >= MAX_HITS {
                break;
            }
            let n = group.iter().take_while(|l| l.path == first.path).count();
            let (members, rest) = group.split_at(n);
            group = rest;
            let owned;
            let text = if let Some(text) = self.open.get(&first.path) {
                text
            } else {
                let Some(content) = read(&first.path) else {
                    continue;
                };
                owned = content;
                &owned
            };
            let mut source = text.split('\n').enumerate().peekable();
            for loc in members {
                while source.peek().is_some_and(|(i, _)| *i < loc.line) {
                    source.next();
                }
                if let Some((i, row)) = source.peek()
                    && *i == loc.line
                    && loc.col <= row.encode_utf16().count()
                {
                    hits.push(Hit::new(loc.clone(), row, &query.word));
                }
                if hits.len() >= MAX_HITS {
                    break;
                }
            }
        }
        hits
    }

    pub fn start(self, query: Query, locations: Option<Vec<Location>>) -> Worker {
        let (send, receive) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::spawn(move || {
            let hits = match locations {
                Some(known) => self.resolve(&query, known, &stop),
                None => self.fallback(&query, &stop),
            };
            let _ = send.send(Results::new(query, hits));
        });
        Worker { receive, cancel }
    }
}
