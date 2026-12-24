use super::*;
use crate::extensions::{self, Local, registry::Release};
use serde_json::Value;

pub(super) type Card = Arc<Entry>;
#[derive(Clone)]
pub(super) enum Source {
    Local(Local),
    Registry(Release),
    Builtin(&'static str, char),
}

pub(super) struct Entry {
    pub id: String,
    pub title: String,
    pub publisher: String,
    pub description: String,
    pub version: String,
    pub categories: Vec<String>,
    pub downloads: u64,
    pub rating: f32,
    pub verified: bool,
    pub source: Source,
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

impl Entry {
    pub fn local(local: &Local) -> Card {
        let json = &local.manifest;
        Arc::new(Self {
            id: local.id.clone(),
            title: local.title().to_owned(),
            description: string(json, "description"),
            publisher: string(json, "publisher"),
            version: local.version().to_owned(),
            categories: extensions::strings(&json["categories"]),
            downloads: 0,
            rating: 0.,
            verified: false,
            source: Source::Local(local.clone()),
        })
    }
    pub fn remote(release: Release) -> Card {
        let json = &release.raw;
        Arc::new(Self {
            id: release.id.clone(),
            title: release.title().to_owned(),
            description: string(json, "description"),
            publisher: json["namespaceDisplayName"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| json["namespace"].as_str())
                .unwrap_or_default()
                .into(),
            version: release.version.clone(),
            categories: extensions::strings(&json["categories"]),
            downloads: json["downloadCount"].as_u64().unwrap_or_default(),
            rating: json["averageRating"].as_f64().unwrap_or_default() as f32,
            verified: json["verified"].as_bool().unwrap_or(false),
            source: Source::Registry(release),
        })
    }
    pub fn has_themes(&self) -> bool {
        self.local_manifest().is_some_and(|m| {
            m["contributes"]["themes"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        })
    }
    pub fn has_icons(&self, kind: file_icons::Kind) -> bool {
        if self.builtin() {
            return kind == file_icons::Kind::File
                && matches!(
                    self.id.as_str(),
                    "vscode.theme-seti" | "vscode.vscode-modern-icons" | "vscode.theme-defaults"
                );
        }
        let key = match kind {
            file_icons::Kind::File => "iconThemes",
            file_icons::Kind::Product => "productIconThemes",
        };
        self.local_manifest().is_some_and(|m| {
            m["contributes"][key]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        })
    }
    pub fn builtin(&self) -> bool {
        matches!(self.source, Source::Builtin(..))
    }
    pub fn local_manifest(&self) -> Option<&Value> {
        if let Source::Local(local) = &self.source {
            Some(local.manifest.as_ref())
        } else {
            None
        }
    }
    pub fn key(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }
    pub fn page(&self) -> String {
        let (owner, name) = self.id.split_once('.').unwrap_or_default();
        format!("https://open-vsx.org/extension/{owner}/{name}")
    }
    pub fn source(&self) -> &str {
        match &self.source {
            Source::Local(local) if !local.registry => "VSIX",
            Source::Builtin(..) => "Built-in",
            _ => "Open VSX",
        }
    }
    pub fn version_key(&self) -> Option<semver::Version> {
        semver::Version::parse(&self.version).ok()
    }
    pub fn matches(&self, text: &str) -> bool {
        if text.is_empty() {
            return true;
        }
        let corpus = format!(
            "{} {} {} {} {}",
            self.id,
            self.title,
            self.publisher,
            self.description,
            self.categories.join(" ")
        )
        .to_lowercase();
        text.to_lowercase()
            .split_whitespace()
            .all(|word| corpus.contains(word))
    }
    pub fn supports(&self, suffix: &str) -> bool {
        let Some(manifest) = self.local_manifest() else {
            return false;
        };
        let ext = format!(".{}", suffix.trim_start_matches('.'));
        manifest["contributes"]["languages"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|lang| {
                lang["extensions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(|s| s.eq_ignore_ascii_case(&ext))
            })
    }
}

pub(super) fn downloads(n: u64) -> String {
    for (threshold, suffix) in [(1_000_000_000, "B"), (1_000_000, "M"), (1000, "K")] {
        if n >= threshold {
            let shown = format!("{:.1}", n as f64 / threshold as f64);
            return format!("{}{suffix}", shown.strip_suffix(".0").unwrap_or(&shown));
        }
    }
    n.to_string()
}

pub(super) fn builtins() -> Vec<Card> {
    let mut out = Vec::new();
    let mut add = |group: &'static str, id: &str, title: &str, description: &str, icon| {
        out.push(Arc::new(Entry {
            id: format!("vscode.{id}"),
            title: title.into(),
            description: description.into(),
            publisher: "RustCode".into(),
            version: crate::cli::version().into(),
            categories: vec![group.into()],
            downloads: 0,
            rating: 0.,
            verified: false,
            source: Source::Builtin(group, icon),
        }))
    };
    for (id, title, description, icon) in [
        (
            "ipynb",
            ".ipynb Support",
            "Provides basic support for opening and reading Jupyter notebook files.",
            '\u{ebaf}',
        ),
        (
            "configuration-editing",
            "Configuration Editing",
            "Edit user and workspace settings and keyboard shortcuts.",
            icons::SETTINGS_GEAR,
        ),
        (
            "css-language-features",
            "CSS Language Features",
            "Provides CSS completions and diagnostics through the installed language server.",
            '\u{eb40}',
        ),
        (
            "git",
            "Git",
            "Git source control integration, history, graph and changes.",
            '\u{ea68}',
        ),
        (
            "html-language-features",
            "HTML Language Features",
            "Provides HTML completions and validation through the installed language server.",
            '\u{eae9}',
        ),
        (
            "json-language-features",
            "JSON Language Features",
            "JSON validation and editing support.",
            '\u{eb0f}',
        ),
        (
            "markdown-language-features",
            "Markdown Language Features",
            "Markdown preview, document links and synchronized scrolling.",
            icons::MARKDOWN,
        ),
        (
            "media-preview",
            "Media Preview",
            "Preview local images, animated files and SVG documents.",
            '\u{eaea}',
        ),
        (
            "merge-conflict",
            "Merge Conflict",
            "Resolve Git merge conflicts in the editor.",
            '\u{eaab}',
        ),
        (
            "typescript-language-features",
            "TypeScript and JavaScript Language Features",
            "Completions, definitions, references and diagnostics through the installed TypeScript server.",
            '\u{eae9}',
        ),
    ] {
        add("Features", id, title, description, icon)
    }
    add(
        "Themes",
        "theme-defaults",
        "Default Themes",
        "The default light and dark workbench themes.",
        '\u{eb65}',
    );
    add(
        "Themes",
        "theme-seti",
        "Seti File Icon Theme",
        "Seti file icons for the Explorer and editor tabs.",
        '\u{eaf0}',
    );
    add(
        "Themes",
        "vscode-modern-icons",
        "VS Code Modern Icons",
        "Monochrome and color file icons for files and folders.",
        icons::FILES,
    );
    for (name, id) in [
        ("C/C++", "cpp"),
        ("CSS", "css"),
        ("Diff", "diff"),
        ("Go", "go"),
        ("HTML", "html"),
        ("Java", "java"),
        ("JavaScript", "javascript"),
        ("JSON", "json"),
        ("Lua", "lua"),
        ("Markdown", "markdown"),
        ("PHP", "php"),
        ("Python", "python"),
        ("Rust", "rust"),
        ("Shell Script", "shellscript"),
        ("TOML", "toml"),
        ("TypeScript", "typescript"),
        ("YAML", "yaml"),
    ] {
        add(
            "Programming Languages",
            id,
            &format!("{name} Language Basics"),
            &format!("Syntax highlighting and editing support for {name} files."),
            '\u{eae9}',
        );
    }
    out
}
