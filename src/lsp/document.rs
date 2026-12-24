//! The workbench counts Unicode scalar values. LSP positions are UTF-16
//! code units within a line. Keep offsets and version with the exact text
//! last sent to a particular server, shared across all editor groups.
use super::*;
use std::hash::{Hash, Hasher};

pub(super) struct Document {
    pub text: String,
    pub version: u64,
    hash: u64,
    lines: Vec<usize>,
    disk: Option<u64>,
}
impl Document {
    fn new(text: &str, version: u64) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.as_bytes().hash(&mut hasher);
        let mut lines = vec![0];
        lines.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Self {
            text: text.into(),
            version,
            hash: hasher.finish(),
            lines,
            disk: None,
        }
    }
    fn line(&self, n: usize) -> &str {
        let Some(&start) = self.lines.get(n) else {
            return "";
        };
        let end = self
            .lines
            .get(n + 1)
            .map_or(self.text.len(), |next| next - 1);
        &self.text[start..end]
    }
    fn units(&self, line: usize, column: usize) -> usize {
        let text = self.line(line);
        if text.is_ascii() {
            column.min(text.len())
        } else {
            text.chars().take(column).map(char::len_utf16).sum()
        }
    }
    fn position(&self, offset: usize) -> Value {
        let line = self
            .lines
            .partition_point(|&i| i <= offset)
            .saturating_sub(1);
        let character = self.text[self.lines[line]..offset].encode_utf16().count();
        json!({"line":line,"character":character})
    }
    fn change(&self, next: &str) -> Value {
        let old = self.text.as_bytes();
        let new = next.as_bytes();
        let mut prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        while !self.text.is_char_boundary(prefix) || !next.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let mut suffix = old[prefix..]
            .iter()
            .rev()
            .zip(new[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        while !self.text.is_char_boundary(old.len() - suffix)
            || !next.is_char_boundary(new.len() - suffix)
        {
            suffix -= 1;
        }
        json!({
            "range":{"start":self.position(prefix),"end":self.position(old.len()-suffix)},
            "text":&next[prefix..new.len()-suffix],
        })
    }
}

fn language_id(path: &Path) -> &'static str {
    match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        "tsx" => "typescriptreact",
        "jsx" => "javascriptreact",
        "ts" | "mts" | "cts" => "typescript",
        "js" | "mjs" | "cjs" => "javascript",
        "py" | "pyi" => "python",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "json" => "json",
        "jsonc" => "jsonc",
        "md" | "markdown" => "markdown",
        "rs" => "rust",
        _ => "plaintext",
    }
}

impl LspClient {
    pub(super) fn column(&self, path: &Path, line: usize, scalar: usize) -> usize {
        self.documents
            .get(path)
            .map_or(scalar, |doc| doc.units(line, scalar))
    }
    pub(super) fn hint_range(&self, path: &Path, start: usize, end: usize) -> Option<Value> {
        let doc = self.documents.get(path)?;
        let last = doc.lines.len().saturating_sub(1);
        let start = start.min(last);
        let end = if end <= last {
            json!({"line":end.max(start),"character":0})
        } else {
            doc.position(doc.text.len())
        };
        Some(json!({"start":{"line":start,"character":0},"end":end}))
    }
    pub fn did_open(&mut self, path: &Path, text: &str) {
        let uri = file_uri(path);
        let language = language_id(path);
        let _ = self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":language,"version":1,"text":text}}),
        );
        self.documents
            .insert(path.to_owned(), Document::new(text, 1));
    }
    pub fn did_close(&mut self, path: &Path) {
        if self.documents.remove(path).is_some() {
            // A reopen may start again at version one. A response from the
            // old open must never be allowed to match the new buffer.
            for (target, version) in self.pending.values_mut() {
                if target == path {
                    *version = 0;
                }
            }
            let _ = self.notify(
                "textDocument/didClose",
                json!({"textDocument":{"uri":file_uri(path)}}),
            );
        }
    }
    pub fn did_change(&mut self, path: &Path, text: &str, version: u64) {
        let delta = if self.incremental
            && let Some(old) = self.documents.get(path)
        {
            old.change(text)
        } else {
            json!({"text":text})
        };
        let _=self.notify("textDocument/didChange",json!({"textDocument":{"uri":file_uri(path),"version":version},"contentChanges":[delta]}));
        self.documents
            .insert(path.to_owned(), Document::new(text, version));
    }
    pub fn tracked(&self) -> impl Iterator<Item = &PathBuf> {
        self.documents.keys()
    }
    pub fn sync(&mut self, path: &Path, text: &str, disk: Option<u64>) -> (u64, u64) {
        let previous = self.documents.get(path);
        let saved = previous.is_some_and(|doc| doc.disk != disk && disk.is_some());
        match previous {
            None => self.did_open(path, text),
            Some(old) if old.text != text => self.did_change(path, text, old.version + 1),
            _ => {}
        }
        if saved && let Some(include) = self.save_text {
            let mut params = json!({"textDocument":{"uri":file_uri(path)}});
            if include {
                params["text"] = Value::String(text.into());
            }
            let _ = self.notify("textDocument/didSave", params);
        }
        let current = self.documents.get_mut(path).expect("synchronized document");
        current.disk = disk;
        (current.version, current.hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn positions_count_non_bmp_as_two_units() {
        let doc = Document::new("x😺beta\n🪶a\n", 9);
        assert_eq!(doc.units(0, 2), 3);
        assert_eq!(doc.units(1, 1), 2);
        assert_eq!(doc.units(2, 1), 0);
        assert_eq!(doc.units(0, 900), 7);
        assert_eq!(
            doc.position(doc.text.len()),
            json!({"line":2,"character":0})
        );
    }
    #[test]
    fn incremental_edits_never_split_utf8_or_utf16() {
        let doc = Document::new("😺root\nabc🐱def\nunchanged", 4);
        assert_eq!(
            doc.change("😺root\nabc🐯def\nunchanged"),
            json!({
                "range":{"start":{"line":1,"character":3},"end":{"line":1,"character":5}},"text":"🐯"
            })
        );
        assert_eq!(
            doc.change("😺root\nabc🐱X\nYdef\nunchanged"),
            json!({
                "range":{"start":{"line":1,"character":5},"end":{"line":1,"character":5}},"text":"X\nY"
            })
        );
        assert_eq!(
            doc.change("😺unchanged"),
            json!({
                "range":{"start":{"line":0,"character":2},"end":{"line":2,"character":0}},"text":""
            })
        );
    }
}
