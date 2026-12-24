//! Lossless handling of nbformat 4 cells. Only the fields changed by a
//! specific operation are replaced, including in notebooks from other kernels.
use super::*;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Code,
    Markdown,
    Raw,
}
impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Markdown => "markdown",
            Self::Raw => "raw",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "code" => Some(Self::Code),
            "markdown" => Some(Self::Markdown),
            "raw" => Some(Self::Raw),
            _ => None,
        }
    }
}

pub(super) fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}
fn valid_text(value: &Value) -> bool {
    value.is_string()
        || value
            .as_array()
            .is_some_and(|a| a.iter().all(Value::is_string))
}
fn lines(value: &str) -> Value {
    Value::Array(
        value
            .split_inclusive('\n')
            .map(|line| Value::String(line.into()))
            .collect(),
    )
}

fn unique() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{time:x}-{:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone)]
pub(super) struct Cell {
    pub raw: Value,
    pub kind: Kind,
    pub source: String,
    pub key: String,
}
impl Cell {
    fn read(raw: Value, i: usize) -> Result<Self, String> {
        let Some(kind) = raw["cell_type"].as_str().and_then(Kind::parse) else {
            return Err(format!("Cell {} has an unsupported cell type.", i + 1));
        };
        if !valid_text(&raw["source"]) {
            return Err(format!(
                "The source of cell {} must be text or an array of strings.",
                i + 1
            ));
        }
        if raw.get("metadata").is_some_and(|v| !v.is_object()) {
            return Err(format!("Invalid metadata in cell {}.", i + 1));
        }
        if kind == Kind::Code && raw.get("outputs").is_some_and(|v| !v.is_array()) {
            return Err(format!("Expected an array of outputs in cell {}.", i + 1));
        }
        let source = text(&raw["source"]);
        let key = raw["id"]
            .as_str()
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("@{i}-{:x}", documents::fingerprint(source.as_bytes())));
        Ok(Self {
            kind,
            source,
            raw,
            key,
        })
    }
    pub fn new(kind: Kind, source: &str, ids: bool) -> Self {
        let mut raw = json!({"cell_type":kind.id(),"metadata":{},"source":lines(source)});
        let key = unique();
        if ids {
            raw["id"] = json!(key)
        }
        let mut cell = Self {
            kind,
            source: source.into(),
            key,
            raw,
        };
        cell.clear();
        cell
    }
    pub fn duplicate(&self, ids: bool) -> Self {
        let mut other = self.clone();
        other.key = unique();
        if ids {
            other.raw["id"] = json!(other.key)
        } else {
            other.raw.as_object_mut().unwrap().remove("id");
        }
        other
    }
    pub fn set_kind(&mut self, kind: Kind) {
        if kind == self.kind {
            return;
        }
        self.kind = kind;
        self.raw["cell_type"] = json!(kind.id());
        let obj = self.raw.as_object_mut().unwrap();
        obj.remove("execution_count");
        obj.remove("outputs");
        if kind == Kind::Code {
            obj.remove("attachments");
            self.clear();
        }
        self.set_language(None);
    }
    pub fn language<'a>(&'a self, default: &'a str) -> &'a str {
        match self.kind {
            Kind::Code => self.raw["metadata"]["vscode"]["languageId"]
                .as_str()
                .unwrap_or(default),
            Kind::Markdown => "markdown",
            Kind::Raw => "raw",
        }
    }
    pub fn set_language(&mut self, language: Option<&str>) {
        if let Some(lang) = language {
            if !self.raw["metadata"]["vscode"].is_object() {
                self.raw["metadata"]["vscode"] = json!({})
            }
            self.raw["metadata"]["vscode"]["languageId"] = json!(lang);
        } else if let Some(obj) = self.raw["metadata"]["vscode"].as_object_mut() {
            obj.remove("languageId");
            if obj.is_empty() {
                self.raw["metadata"]
                    .as_object_mut()
                    .unwrap()
                    .remove("vscode");
            }
        }
    }
    pub fn outputs(&self) -> &[Value] {
        self.raw["outputs"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn clear(&mut self) -> bool {
        if self.kind != Kind::Code {
            return false;
        }
        let changed = !self.outputs().is_empty() || !self.raw["execution_count"].is_null();
        self.raw["execution_count"] = Value::Null;
        self.raw["outputs"] = json!([]);
        if let Some(obj) = self.raw["metadata"].as_object_mut() {
            obj.remove("execution");
        }
        changed
    }
    pub fn heading(&self) -> Option<(usize, &str)> {
        if self.kind != Kind::Markdown {
            return None;
        }
        self.source.lines().find_map(|line| {
            let line = line.trim_start();
            let n = line.bytes().take_while(|b| *b == b'#').count();
            ((1..=6).contains(&n) && line[n..].starts_with(char::is_whitespace))
                .then(|| (n, line[n..].trim()))
        })
    }
    pub fn title(&self) -> &str {
        self.heading()
            .map(|(_, name)| name)
            .or_else(|| self.source.lines().map(str::trim).find(|s| !s.is_empty()))
            .unwrap_or("Empty Cell")
    }
    pub fn input_hidden(&self) -> bool {
        self.raw["metadata"]["jupyter"]["source_hidden"] == true
    }
    pub fn output_hidden(&self) -> bool {
        self.raw["metadata"]["jupyter"]["outputs_hidden"] == true
            || self.raw["metadata"]["collapsed"] == true
    }
    pub fn collapse(&mut self, input: bool, hidden: bool) {
        let key = if input {
            "source_hidden"
        } else {
            "outputs_hidden"
        };
        let meta = &mut self.raw["metadata"];
        if !input && let Some(obj) = meta.as_object_mut() {
            obj.remove("collapsed");
        }
        if hidden {
            if !meta["jupyter"].is_object() {
                meta["jupyter"] = json!({})
            }
            meta["jupyter"][key] = json!(true);
        } else if let Some(obj) = meta["jupyter"].as_object_mut() {
            obj.remove(key);
            if obj.is_empty() {
                meta.as_object_mut().unwrap().remove("jupyter");
            }
        }
    }
    fn sync_source(&mut self) {
        if self.raw["source"].as_str() == Some(&self.source)
            || (self.raw["source"].is_array() && text(&self.raw["source"]) == self.source)
        {
            return;
        }
        self.raw["source"] = if self.raw["source"].is_string() {
            json!(self.source)
        } else {
            lines(&self.source)
        };
    }
}

#[derive(Clone)]
pub(super) struct Document {
    root: Value,
    pub cells: Vec<Cell>,
    pub language: String,
    indent: String,
    newline: bool,
}

impl Document {
    pub fn new() -> Self {
        Self {
            root: json!({"metadata":{"language_info":{"name":"python"}},"nbformat":4,"nbformat_minor":5}),
            cells: vec![],
            language: "python".into(),
            indent: " ".into(),
            newline: true,
        }
    }
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.trim().is_empty() {
            return Ok(Self::new());
        }
        let mut root: Value =
            serde_json::from_str(source).map_err(|e| format!("Invalid notebook JSON. {e}"))?;
        if root["nbformat"] != 4 {
            return Err("This editor supports Jupyter notebooks in nbformat 4.".into());
        }
        if root.get("metadata").is_some_and(|v| !v.is_object()) {
            return Err("Expected an object for notebook metadata.".into());
        }
        let language = root["metadata"]["language_info"]["name"]
            .as_str()
            .or_else(|| root["metadata"]["kernelspec"]["language"].as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("python")
            .to_ascii_lowercase();
        let Some(Value::Array(rows)) = root.as_object_mut().and_then(|doc| doc.remove("cells"))
        else {
            return Err("Expected a notebook with a cells array.".into());
        };
        let mut keys = HashSet::new();
        let cells = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let mut cell = Cell::read(row, i)?;
                if !keys.insert(cell.key.clone()) {
                    cell.key = unique();
                    keys.insert(cell.key.clone());
                }
                Ok(cell)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let indent = source
            .lines()
            .skip(1)
            .find(|s| !s.trim().is_empty())
            .map(|s| {
                s.chars()
                    .take_while(|c| matches!(c, ' ' | '\t'))
                    .take(16)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            root,
            cells,
            language,
            indent,
            newline: source.ends_with('\n'),
        })
    }
    pub fn ids(&self) -> bool {
        self.root["nbformat_minor"].as_u64().is_some_and(|v| v >= 5)
    }
    pub fn serialize(&mut self) -> String {
        // Move the original JSON values into the array during serialization.
        // Avoid cloning large image outputs on each keystroke.
        let mut ids = HashSet::new();
        let with_ids = self.ids();
        let mut rows = Vec::with_capacity(self.cells.len());
        for cell in &mut self.cells {
            if with_ids
                && cell.raw["id"]
                    .as_str()
                    .is_none_or(|id| id.is_empty() || !ids.insert(id.to_owned()))
            {
                let id = if !cell.key.starts_with('@') && !ids.contains(&cell.key) {
                    cell.key.clone()
                } else {
                    unique()
                };
                ids.insert(id.clone());
                cell.raw["id"] = json!(id);
            }
            cell.sync_source();
            rows.push(cell.raw.take());
        }
        self.root["cells"] = Value::Array(rows);
        let mut out = vec![];
        if self.indent.is_empty() {
            serde_json::to_writer(&mut out, &self.root).unwrap();
        } else {
            let fmt = serde_json::ser::PrettyFormatter::with_indent(self.indent.as_bytes());
            self.root
                .serialize(&mut serde_json::Serializer::with_formatter(&mut out, fmt))
                .unwrap();
        }
        if self.newline {
            out.push(b'\n')
        }
        let rows = self.root["cells"].as_array_mut().unwrap();
        for (cell, raw) in self.cells.iter_mut().zip(rows.drain(..)) {
            cell.raw = raw;
        }
        String::from_utf8(out).unwrap()
    }
    pub fn insert(&mut self, index: usize, kind: Kind, source: &str) -> usize {
        let at = index.min(self.cells.len());
        self.cells.insert(at, Cell::new(kind, source, self.ids()));
        at
    }
    pub fn section_end(&self, index: usize) -> usize {
        let Some((level, _)) = self.cells.get(index).and_then(Cell::heading) else {
            return (index + 1).min(self.cells.len());
        };
        (index + 1..self.cells.len())
            .find(|&i| self.cells[i].heading().is_some_and(|(n, _)| n <= level))
            .unwrap_or(self.cells.len())
    }
    pub fn breadcrumbs(&self, index: usize) -> Vec<usize> {
        let mut chain = vec![];
        let mut level = 7;
        for (i, cell) in self.cells.iter().enumerate().take(index + 1).rev() {
            if let Some((n, _)) = cell.heading()
                && n < level
            {
                level = n;
                chain.push(i);
            } else if i == index {
                chain.push(i)
            }
        }
        chain.reverse();
        chain
    }
}
