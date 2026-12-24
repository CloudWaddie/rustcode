use super::*;

fn language(filename: &str) -> String {
    if let Some(id) = crate::textmate::file_extension(Path::new(filename))
        .and_then(|ext| crate::textmate::language_name(&ext))
        .and_then(|name| crate::textmate::language_id(&name))
    {
        return id;
    }
    if matches!(filename, "dockerfile" | "containerfile") || filename.starts_with("dockerfile.") {
        return "dockerfile".into();
    }
    if matches!(filename, "makefile" | "gnumakefile") {
        return "makefile".into();
    }
    let ext = filename.rsplit_once('.').map_or("", |(_, ext)| ext);
    match ext {
        "gitignore" | "ignore" | "hgignore" | "git-blame-ignore-revs" => "ignore",
        "rs" => "rust",
        "md" | "mdown" | "markdown" => "markdown",
        "mdx" => "mdx",
        "jsonc" | "code-snippets" | "code-workspace" => "jsonc",
        "json" | "jsonl" | "ipynb" => "json",
        "py" | "pyi" | "pyw" => "python",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "yml" | "yaml" => "yaml",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "csharp",
        "go" => "go",
        "sh" | "bash" | "zsh" | "bashrc" | "zshrc" | "bash_profile" | "profile" => "shellscript",
        "ps1" | "psm1" | "psd1" => "powershell",
        "cmd" | "bat" => "bat",
        "java" => "java",
        "xml" | "xsd" | "xsl" | "xaml" | "svg" => "xml",
        "php" | "phtml" => "php",
        "rb" => "ruby",
        "swift" => "swift",
        "lua" => "lua",
        "pl" | "pm" => "perl",
        "sql" => "sql",
        "ini" | "conf" | "cfg" | "editorconfig" | "properties" => "properties",
        "toml" => "toml",
        "m" => "objective-c",
        "mm" => "objective-cpp",
        "dockerfile" => "dockerfile",
        "diff" | "patch" => "diff",
        "fs" | "fsx" => "fsharp",
        "r" => "r",
        "dart" => "dart",
        "vue" => "vue",
        "tex" => "tex",
        "kt" | "kts" => "kotlin",
        _ => "plaintext",
    }
    .into()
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
