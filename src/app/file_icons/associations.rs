use super::*;

fn language(filename: &str) -> String {
    VSCodeClone::extension_language(Path::new(filename))
}

pub(super) struct Associations<'a> {
    base: &'a Value,
    overlay: &'a Value,
    high_contrast: &'a Value,
}

impl<'a> Associations<'a> {
    pub fn new(doc: &'a Value, kind: &str) -> Self {
        let light = matches!(kind, "vs" | "hc-light");
        Self {
            base: doc,
            overlay: if light { &doc["light"] } else { &Value::Null },
            high_contrast: if kind.starts_with("hc-") {
                &doc["highContrast"]
            } else {
                &Value::Null
            },
        }
    }
    fn lookup(&self, table: &str, name: &str) -> Option<&'a str> {
        [self.high_contrast, self.overlay, self.base]
            .into_iter()
            .find_map(|v| {
                if table.is_empty() {
                    v.get(name)
                } else {
                    v.get(table)?.get(name)
                }?
                .as_str()
            })
    }
    fn entry(&self, table: &str, name: &str, parent: Option<&str>) -> Option<&'a str> {
        if let Some(parent) = parent.filter(|_| !matches!(self.base[table], Value::Null)) {
            if let Some(id) = self.lookup(table, &format!("{parent}/{name}")) {
                return Some(id);
            }
        }
        self.lookup(table, name)
    }
    pub fn file(&self, path: &Path, override_language: Option<&str>) -> Option<&'a str> {
        let name = path.file_name()?.to_str()?.to_lowercase();
        let parent = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .map(str::to_lowercase);
        let parent = parent.as_deref();
        if let Some(id) = self.entry("fileNames", &name, parent) {
            return Some(id);
        }
        // Match compound extensions longest first (test.ts before ts).
        for (i, _) in name.match_indices('.') {
            if let Some(id) = self.entry("fileExtensions", &name[i + 1..], parent) {
                return Some(id);
            }
        }
        let inferred;
        let id = if let Some(id) = override_language {
            id
        } else {
            inferred = language(&name);
            &inferred
        };
        self.lookup("languageIds", id)
            .or_else(|| {
                (id == "jsonc")
                    .then(|| self.lookup("languageIds", "json"))
                    .flatten()
            })
            .or_else(|| self.lookup("", "file"))
    }
    pub fn folder(&self, path: &Path, expanded: bool, root: bool) -> Option<&'a str> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let parent = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .map(str::to_lowercase);
        for (table, key) in [
            ("rootFolderNamesExpanded", "rootFolderExpanded"),
            ("rootFolderNames", "rootFolder"),
            ("folderNamesExpanded", "folderExpanded"),
            ("folderNames", "folder"),
        ] {
            if (!root && key.starts_with("root")) || (!expanded && key.ends_with("Expanded")) {
                continue;
            }
            if let Some(id) = self.entry(table, &name, parent.as_deref()) {
                return Some(id);
            }
        }
        for key in [
            "rootFolderExpanded",
            "rootFolder",
            "folderExpanded",
            "folder",
        ] {
            if (!root && key.starts_with("root")) || (!expanded && key.ends_with("Expanded")) {
                continue;
            }
            if let Some(id) = self.lookup("", key) {
                return Some(id);
            }
        }
        None
    }
}
