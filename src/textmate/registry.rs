//! Resolve declared grammar files lazily. A package can contribute a language
//! without specifying a grammar, or a grammar for a language from a peer.
use super::{Configuration, TextMateGrammar, configuration};
use crate::extensions::{self, Local, read_small, resource};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, OnceLock, RwLock,
    atomic::{AtomicU64, Ordering},
};

const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Default)]
struct Language {
    label: String,
    extensions: Vec<String>,
    configs: Vec<(PathBuf, String)>,
    rules: OnceLock<Option<Arc<Configuration>>>,
}

struct Source {
    package: PathBuf,
    relative: String,
    parsed: OnceLock<Option<TextMateGrammar>>,
    scope: String,
    targets: Vec<String>,
}

impl Source {
    fn get(&self) -> Option<&TextMateGrammar> {
        self.parsed
            .get_or_init(|| {
                let path = resource(&self.package, &self.relative)?;
                TextMateGrammar::read(&read_small(&path, LIMIT)?, &self.scope, &self.targets)
            })
            .as_ref()
    }
}

#[derive(Default)]
pub(super) struct Registry {
    languages: HashMap<String, Language>,
    by_name: HashMap<String, String>,
    by_ext: HashMap<String, String>,
    patterns: Vec<(globset::GlobMatcher, String)>,
    first_lines: Vec<(regex::Regex, String)>,
    grammars: HashMap<String, Arc<Source>>,
    scopes: HashMap<String, Arc<Source>>,
    injectors: HashMap<String, Vec<Arc<Source>>>,
    engine: OnceLock<Option<irosashi::Highlighter>>,
    loaded: Mutex<HashSet<String>>,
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
            if let Some(file) = language["configuration"]
                .as_str()
                .filter(|s| s.len() <= 1024)
                && info.configs.len() < 16
            {
                info.configs.push((package.root.clone(), file.into()));
            }
            if self.first_lines.len() < 256
                && let Some(re) = configuration::pattern(&language["firstLine"])
            {
                self.first_lines.push((re, id.into()));
            }
            for pattern in extensions::strings(&language["filenamePatterns"]) {
                if pattern.len() <= 512
                    && self.patterns.len() < 1024
                    && let Ok(g) = globset::GlobBuilder::new(&pattern)
                        .case_insensitive(true)
                        .build()
                {
                    self.patterns.push((g.compile_matcher(), id.into()));
                }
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
                scope: grammar["scopeName"]
                    .as_str()
                    .filter(|s| usable(s))
                    .unwrap_or_default()
                    .to_owned(),
                targets: extensions::strings(&grammar["injectTo"])
                    .into_iter()
                    .filter(|s| usable(s))
                    .take(128)
                    .collect(),
            });
            if !source.scope.is_empty() {
                self.scopes.insert(source.scope.clone(), source.clone());
            }
            for target in &source.targets {
                self.injectors
                    .entry(target.clone())
                    .or_default()
                    .push(source.clone());
            }
            let language = grammar["language"].as_str().unwrap_or_default();
            if !language.is_empty() {
                self.grammars
                    .insert(language.to_ascii_lowercase(), source.clone());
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
                && (entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmLanguage.json")
                    || entry.file_name().to_string_lossy().ends_with(".tmLanguage"))
                && let Ok(rel) = path.strip_prefix(root)
                && let Some(relative) = rel.to_str()
            {
                let source = Arc::new(Source {
                    package: root.to_owned(),
                    relative: relative.into(),
                    parsed: OnceLock::new(),
                    scope: String::new(),
                    targets: vec![],
                });
                if let Some(grammar) = source.get() {
                    self.scopes
                        .insert(grammar.scope_name.clone(), source.clone());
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
        if let Some((_, id)) = self
            .patterns
            .iter()
            .filter(|(g, _)| g.is_match(name))
            .max_by_key(|(g, _)| g.glob().glob().len())
        {
            return Some(id);
        }
        name.match_indices('.')
            .find_map(|(i, _)| self.by_ext.get(&name[i + 1..]).map(String::as_str))
    }
}

static REGISTRY: OnceLock<RwLock<Arc<Registry>>> = OnceLock::new();
static REVISION: AtomicU64 = AtomicU64::new(0);
fn get() -> &'static RwLock<Arc<Registry>> {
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
        *old = Arc::new(result);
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
pub(super) fn language_for_extension(extension: &str) -> Option<String> {
    let db = get().read().ok()?;
    let id = db
        .by_ext
        .get(extension)
        .map(String::as_str)
        .unwrap_or(extension);
    db.languages.contains_key(id).then(|| id.to_owned())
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
pub fn language_config(ext: &str) -> Option<Arc<Configuration>> {
    let db = snapshot()?;
    let id = db
        .by_ext
        .get(ext)
        .map(String::as_str)
        .or_else(|| super::languages::builtin_id(ext))
        .unwrap_or(ext);
    let lang = db.languages.get(id)?;
    lang.rules
        .get_or_init(|| {
            let mut rules = Configuration::default();
            let mut loaded = false;
            for (root, relative) in &lang.configs {
                if let Some(path) = resource(root, relative)
                    && let Some(text) = read_small(&path, 256 * 1024)
                {
                    loaded |= rules.merge(&text).is_some();
                }
            }
            loaded.then(|| Arc::new(rules))
        })
        .clone()
}
pub fn first_line_id(text: &str) -> Option<String> {
    let limit = text.len().min(1024);
    let line = text[..text.floor_char_boundary(limit)]
        .lines()
        .next()?
        .trim_start_matches('\u{feff}');
    if let Some((_, id)) = get()
        .read()
        .ok()?
        .first_lines
        .iter()
        .rev()
        .find(|(pattern, _)| pattern.is_match(line))
    {
        return Some(id.clone());
    }
    if line.starts_with("<?xml ") {
        return Some("xml".into());
    }
    if line.to_ascii_lowercase().starts_with("<!doctype html") {
        return Some("html".into());
    }
    let script = line.strip_prefix("#!")?;
    let mut args = script
        .split_whitespace()
        .map(|s| s.rsplit('/').next().unwrap_or_default());
    let mut bin = args.next()?;
    if bin == "env" {
        bin = args.find(|s| !s.starts_with('-') && !s.contains('='))?;
    }
    Some(
        match bin.trim_end_matches(|ch: char| ch.is_ascii_digit() || ch == '.') {
            "python" | "pypy" => "python",
            "node" | "nodejs" | "deno" | "bun" => "javascript",
            "ruby" => "ruby",
            "perl" => "perl",
            "php" => "php",
            "lua" => "lua",
            "pwsh" => "powershell",
            "bash" | "sh" | "zsh" | "dash" | "ksh" | "fish" => "shellscript",
            _ => return None,
        }
        .into(),
    )
}

pub(super) fn has_rules_for(ext: &str) -> bool {
    let Some(db) = snapshot() else {
        return false;
    };
    let id = super::languages::builtin_id(ext).unwrap_or(ext);
    let scope = match id {
        "markdown" => "text.html.markdown",
        "diff" => "source.diff",
        "plaintext" => "text.plain",
        "mdx" => "source.mdx",
        _ => return false,
    };
    db.grammars.contains_key(ext)
        || db.grammars.contains_key(id)
        || db.injectors.contains_key(scope)
}
pub(super) fn snapshot() -> Option<Arc<Registry>> {
    Some(get().read().ok()?.clone())
}

impl Registry {
    fn register_rules(
        &self,
        engine: &irosashi::Highlighter,
        source: &Source,
        loaded: &mut HashSet<String>,
        budget: &mut usize,
    ) -> Option<String> {
        let grammar = source.get()?;
        let scope = &grammar.scope_name;
        let id = format!("contribution.{}", scope.to_lowercase());
        if loaded.contains(scope) {
            return Some(id);
        }
        if *budget == 0 || loaded.len() >= 1024 {
            return None;
        }
        *budget -= 1;
        engine.load_language(&id, grammar.bytes.clone()).ok()?;
        loaded.insert(scope.clone());
        // Register the current grammar before descending into dependencies so
        // recursive includes can refer back to it without walking a cycle.
        for dep in &grammar.dependencies {
            if let Some(peer) = self.scopes.get(dep) {
                self.register_rules(engine, peer, loaded, budget);
            }
            self.inject(engine, dep, loaded, budget);
        }
        self.inject(engine, scope, loaded, budget);
        Some(id)
    }
    fn inject(
        &self,
        engine: &irosashi::Highlighter,
        scope: &str,
        loaded: &mut HashSet<String>,
        budget: &mut usize,
    ) {
        if let Some(list) = self.injectors.get(scope) {
            for source in list {
                if *budget == 0 {
                    break;
                }
                self.register_rules(engine, source, loaded, budget);
            }
        }
    }
    pub(super) fn session(&self, ext: &str) -> Option<irosashi::Session> {
        let engine = self
            .engine
            .get_or_init(|| {
                let engine = irosashi::Highlighter::new().ok()?;
                // Keep the native Rust editor aligned with the current Rust
                // grammar. Extension contributions may override it as usual.
                let rust = include_bytes!("../../assets/grammars/rust.tmLanguage.json");
                let _ = engine.load_language("rust", &rust[..]);
                Some(engine)
            })
            .as_ref()?;
        let mut loaded = self.loaded.lock().ok()?;
        let mut budget = 64;
        let registry = engine.registry();
        let ext = ext.to_ascii_lowercase();
        let name = super::languages::grammar_id(&ext);
        let language = self.by_ext.get(&ext).map(|id| id.to_ascii_lowercase());
        let selected = self
            .grammars
            .get(&ext)
            .or_else(|| language.as_ref().and_then(|s| self.grammars.get(s)))
            .or_else(|| super::languages::builtin_id(&ext).and_then(|id| self.grammars.get(id)))
            .or_else(|| self.grammars.get(name));
        let custom = selected
            .and_then(|source| self.register_rules(engine, source, &mut loaded, &mut budget));
        let id = if let Some(custom) = custom {
            custom
        } else {
            let built_in = registry
                .resolve_language(name)
                .or_else(|| registry.detect_by_filename(&format!("file.{ext}")))?;
            if let Some(meta) = registry.grammar_meta(built_in) {
                self.inject(engine, &meta.scope_name, &mut loaded, &mut budget);
            }
            built_in.to_owned()
        };
        drop(loaded);
        engine.session(&id).ok()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn grammar_can_include_a_peer_repository_and_an_injected_language() {
        let tmp = tempfile::tempdir().unwrap();
        for (id, language, scope, targets, body) in [
            (
                "ember",
                "ember",
                "source.ember",
                vec![],
                r#"{"patterns":[{"begin":"<","end":">","name":"comment.block.ember"},{"include":"source.words#keywords"}]}"#,
            ),
            (
                "words",
                "",
                "source.words",
                vec![],
                r#"{"patterns":[],"repository":{"keywords":{"match":"when","name":"keyword.control.ember"}}}"#,
            ),
            (
                "todo",
                "",
                "ember.todo",
                vec!["source.ember"],
                r#"{"injectionSelector":"L:comment.block.ember","patterns":[{"match":"TODO","name":"keyword.todo"}]}"#,
            ),
        ] {
            let dir = tmp.path().join(id);
            fs::create_dir(&dir).unwrap();
            let manifest = serde_json::json!({"name":id,"version":"1.0.0","publisher":"example","contributes":{
                "grammars":[{"language":language,"path":"syntax.json","scopeName":scope,"injectTo":targets}]
            }});
            fs::write(dir.join("package.json"), manifest.to_string()).unwrap();
            fs::write(dir.join("syntax.json"), body).unwrap();
        }
        let mut db = Registry::default();
        for package in extensions::scan(tmp.path()) {
            db.load_grammars(&package);
        }
        for _ in 0..2 {
            let mut s = db.session("ember").unwrap();
            let src = "when <TODO> TODO";
            let row = s.tokenize_line(src, &s.initial_state(), true, Default::default());
            let scopes = |pos| {
                s.scope_names(
                    row.tokens
                        .iter()
                        .find(|t| t.start <= pos && pos < t.end)
                        .unwrap()
                        .scopes,
                )
            };
            assert_eq!(scopes(1), ["source.ember", "keyword.control.ember"]);
            assert_eq!(
                scopes(7),
                ["source.ember", "comment.block.ember", "keyword.todo"]
            );
            assert_eq!(scopes(13), ["source.ember"]);
        }
    }
    #[test]
    fn shebang_modes_and_markup_headers() {
        for (text, id) in [
            ("#!/usr/bin/env -S python3.12 -u", "python"),
            ("#! /bin/bash", "shellscript"),
            ("#!/usr/bin/ruby", "ruby"),
            ("<!DOCTYPE HTML>", "html"),
        ] {
            assert_eq!(first_line_id(text).as_deref(), Some(id));
        }
        assert!(first_line_id("text\n#!/bin/sh").is_none());
    }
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
