//! Resolve declared grammar files lazily. A package can contribute a language
//! without specifying a grammar, or a grammar for a language from a peer.
use super::TextMateGrammar;
use crate::extensions::{self, Local, read_small, resource};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, OnceLock, RwLock,
    atomic::{AtomicU64, Ordering},
};

const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Default)]
struct Language {
    label: String,
    extensions: Vec<String>,
}

struct Source {
    package: PathBuf,
    relative: String,
    parsed: OnceLock<Option<TextMateGrammar>>,
}

impl Source {
    fn get(&self) -> Option<&TextMateGrammar> {
        self.parsed
            .get_or_init(|| {
                let path = resource(&self.package, &self.relative)?;
                TextMateGrammar::from_json(&read_small(&path, LIMIT)?)
            })
            .as_ref()
    }
}

#[derive(Default)]
struct Registry {
    languages: HashMap<String, Language>,
    by_name: HashMap<String, String>,
    by_ext: HashMap<String, String>,
    grammars: HashMap<String, Arc<Source>>,
}

fn usable(key: &str) -> bool {
    !key.is_empty() && key.len() <= 128 && !key.chars().any(char::is_control)
}

impl Registry {
    fn register(&mut self, package: &Local) {
        for language in package.manifest["contributes"]["languages"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(id) = language["id"].as_str().filter(|s| usable(s)) else {
                continue;
            };
            let info = self.languages.entry(id.to_owned()).or_default();
            if info.label.is_empty() || info.label == id {
                info.label = language["aliases"][0]
                    .as_str()
                    .filter(|s| usable(s))
                    .unwrap_or(id)
                    .to_owned();
            }
            for suffix in extensions::strings(&language["extensions"]) {
                let ext = suffix.trim_start_matches('.').to_ascii_lowercase();
                if usable(&ext) && !info.extensions.contains(&ext) {
                    self.by_ext.insert(ext.clone(), id.into());
                    info.extensions.push(ext);
                }
            }
            for name in extensions::strings(&language["filenames"]) {
                if usable(&name) {
                    self.by_name.insert(name.to_ascii_lowercase(), id.into());
                }
            }
        }
    }

    fn load_grammars(&mut self, package: &Local) {
        for grammar in package.manifest["contributes"]["grammars"]
            .as_array()
            .into_iter()
            .flatten()
            .take(128)
        {
            let Some(relative) = grammar["path"].as_str().filter(|s| s.len() <= 1024) else {
                continue;
            };
            let source = Arc::new(Source {
                package: package.root.clone(),
                relative: relative.into(),
                parsed: OnceLock::new(),
            });
            let language = grammar["language"].as_str().unwrap_or_default();
            if !language.is_empty() {
                self.grammars.insert(language.to_owned(), source.clone());
            }
            if let Some(info) = self
                .languages
                .get(language)
                .filter(|l| !l.extensions.is_empty())
            {
                for ext in &info.extensions {
                    self.grammars.insert(ext.clone(), source.clone());
                }
            } else if !language.is_empty()
                && let Some(grammar) = source.get()
            {
                for ext in &grammar.file_types {
                    self.grammars.insert(ext.clone(), source.clone());
                }
            }
        }
    }
    fn workspace(&mut self, root: &Path, dir: &Path, depth: usize, budget: &mut usize) {
        if depth > 6 || *budget == 0 || !dir.canonicalize().is_ok_and(|p| p.starts_with(root)) {
            return;
        }
        let Ok(entries) = dir.read_dir() else { return };
        for entry in entries.flatten().take(512) {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                self.workspace(root, &path, depth + 1, budget);
            } else if kind.is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmLanguage.json")
                && let Ok(rel) = path.strip_prefix(root)
                && let Some(relative) = rel.to_str()
            {
                let source = Arc::new(Source {
                    package: root.to_owned(),
                    relative: relative.into(),
                    parsed: OnceLock::new(),
                });
                if let Some(grammar) = source.get() {
                    for ext in &grammar.file_types {
                        self.grammars.insert(ext.clone(), source.clone());
                    }
                }
            }
        }
    }
    fn id_for_name(&self, name: &str) -> Option<&str> {
        if let Some(id) = self.by_name.get(name) {
            return Some(id);
        }
        name.match_indices('.')
            .find_map(|(i, _)| self.by_ext.get(&name[i + 1..]).map(String::as_str))
    }
}

static REGISTRY: OnceLock<RwLock<Registry>> = OnceLock::new();
static REVISION: AtomicU64 = AtomicU64::new(0);
fn get() -> &'static RwLock<Registry> {
    REGISTRY.get_or_init(Default::default)
}
pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub fn reload<'a>(
    packages: impl IntoIterator<Item = &'a Local>,
    trusted_folders: impl IntoIterator<Item = &'a Path>,
) {
    let mut result = Registry::default();
    let active: Vec<_> = packages.into_iter().collect();
    for package in &active {
        result.register(package)
    }
    for package in active {
        result.load_grammars(package)
    }
    let mut budget = 512;
    for path in trusted_folders {
        if let Ok(root) = path.canonicalize() {
            result.workspace(&root, &root.join(".vscode/grammars"), 0, &mut budget);
        }
    }
    if let Ok(mut old) = get().write() {
        *old = result;
        REVISION.fetch_add(1, Ordering::Release);
    }
}
pub fn languages() -> Vec<(String, String)> {
    get()
        .read()
        .map(|db| {
            db.languages
                .iter()
                .map(|(id, info)| (info.label.clone(), id.clone()))
                .collect()
        })
        .unwrap_or_default()
}
pub fn label(id: &str) -> Option<String> {
    Some(get().read().ok()?.languages.get(id)?.label.clone())
}
pub fn language_id(name: &str) -> Option<String> {
    get()
        .read()
        .ok()?
        .languages
        .iter()
        .find(|(_, l)| l.label == name)
        .map(|(id, _)| id.clone())
}
pub fn language_name(extension: &str) -> Option<String> {
    let db = get().read().ok()?;
    let id = db
        .by_ext
        .get(extension)
        .map(String::as_str)
        .unwrap_or(extension);
    Some(db.languages.get(id)?.label.clone())
}
pub fn custom_extension(label: &str) -> Option<String> {
    let db = get().read().ok()?;
    let (id, info) = db.languages.iter().find(|(_, l)| l.label == label)?;
    Some(info.extensions.first().unwrap_or(id).clone())
}
pub fn file_extension(path: &Path) -> Option<String> {
    let db = get().read().ok()?;
    if db.languages.is_empty() {
        return None;
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let id = db.id_for_name(&name)?;
    Some(
        db.languages
            .get(id)?
            .extensions
            .first()
            .map(String::as_str)
            .unwrap_or(id)
            .to_owned(),
    )
}
pub(super) fn with_grammar<R>(ext: &str, f: impl FnOnce(&TextMateGrammar) -> R) -> Option<R> {
    let source = get()
        .read()
        .ok()?
        .grammars
        .get(&ext.to_lowercase())?
        .clone();
    Some(f(source.get()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn declared_grammar_uses_peer_language_and_does_not_scan_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        for (id, items) in [
            (
                "names",
                r#"{"languages":[{"id":"demoLang","aliases":["Demo"],"extensions":[".demo",".demo.tpl"],"filenames":["Dfile"]}]}"#,
            ),
            (
                "grammar",
                r#"{"grammars":[{"language":"demoLang","path":"./grammar.json"}]}"#,
            ),
        ] {
            let path = tmp.path().join(id);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("package.json"),format!(r#"{{"name":"{id}","publisher":"demo","version":"1.0.0","contributes":{items}}}"#)).unwrap();
            fs::write(
                path.join("other.tmLanguage.json"),
                r#"{"scopeName":"source.shadow","fileTypes":["shadow"]}"#,
            )
            .unwrap();
        }
        fs::write(
            tmp.path().join("grammar/grammar.json"),
            r#"{"scopeName":"source.demo","patterns":[{"match":"let","name":"keyword.demo"}]}"#,
        )
        .unwrap();
        let mut db = Registry::default();
        let active = extensions::scan(tmp.path());
        for p in &active {
            db.register(p)
        }
        for p in &active {
            db.load_grammars(p)
        }
        assert_eq!(db.id_for_name("dfile"), Some("demoLang"));
        assert_eq!(db.id_for_name("a.b.demo.tpl"), Some("demoLang"));
        assert_eq!(
            db.grammars["demo"].get().unwrap().tokenize_line("let a")[0].2,
            "keyword.demo"
        );
        assert!(!db.grammars.contains_key("shadow"));
    }
}
