//! The CSS colors and TextMate scopes in Code - OSS themes are used as data.
//! No JavaScript is loaded when discovering or rendering a theme.
use super::*;
use crate::extensions::{Local, read_small, resource};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub group: &'static str,
    pub owner: Option<String>,
}
impl Choice {
    pub fn description(&self) -> &str {
        match self.id.as_str() {
            "Light 2026" => "Default Light",
            "Dark 2026" => "Default Dark",
            id if id != self.label => id,
            _ => "",
        }
    }
}

struct Definition {
    choice: Choice,
    kind: String,
    file: Source,
    values: OnceLock<Option<Sheet>>,
}

enum Source {
    Builtin(&'static str),
    Package { root: PathBuf, path: PathBuf },
}

macro_rules! bundled {
    ($(($id:literal, $label:literal, $kind:literal, $name:literal)),* $(,)?) => {
        static BUILTINS: &[(&str,&str,&str,&str,&str)] = &[
            $(($id,$label,$kind,$name,include_str!(concat!("../../assets/themes/",$name)))),*
        ];
    }
}

#[rustfmt::skip]
bundled! {
    ("Light 2026", "Light 2026", "vs", "2026-light.json"),
    ("Dark 2026", "Dark 2026", "vs-dark", "2026-dark.json"),
    ("Dark+", "Dark+", "vs-dark", "dark_plus.json"),
    ("Dark Modern", "Dark Modern", "vs-dark", "dark_modern.json"),
    ("Light+", "Light+", "vs", "light_plus.json"),
    ("Light Modern", "Light Modern", "vs", "light_modern.json"),
    ("Visual Studio Dark", "Dark (Visual Studio)", "vs-dark", "dark_vs.json"),
    ("Visual Studio Light", "Light (Visual Studio)", "vs", "light_vs.json"),
    ("Default High Contrast", "Dark High Contrast", "hc-black", "hc_black.json"),
    ("Default High Contrast Light", "Light High Contrast", "hc-light", "hc_light.json"),
    ("Abyss", "Abyss", "vs-dark", "abyss-color-theme.json"),
    ("Kimbie Dark", "Kimbie Dark", "vs-dark", "kimbie-dark-color-theme.json"),
    ("Monokai", "Monokai", "vs-dark", "monokai-color-theme.json"),
    ("Monokai Dimmed", "Monokai Dimmed", "vs-dark", "dimmed-monokai-color-theme.json"),
    ("Quiet Light", "Quiet Light", "vs", "quietlight-color-theme.json"),
    ("Red", "Red", "vs-dark", "Red-color-theme.json"),
    ("Solarized Dark", "Solarized Dark", "vs-dark", "solarized-dark-color-theme.json"),
    ("Solarized Light", "Solarized Light", "vs", "solarized-light-color-theme.json"),
    ("Tomorrow Night Blue", "Tomorrow Night Blue", "vs-dark", "tomorrow-night-blue-color-theme.json"),
}

fn builtin_source(path: &str) -> Option<&'static str> {
    let key = path.strip_prefix("./").unwrap_or(path);
    BUILTINS.iter().find(|e| e.3 == key).map(|e| e.4)
}

fn include_file(root: &Path, from: &Path, rel: &str) -> Option<PathBuf> {
    if rel.len() > 1024 || Path::new(rel).is_absolute() {
        return None;
    }
    let path = from.parent()?.join(rel).canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

#[derive(Default, Clone)]
pub(super) struct Sheet {
    pub colors: HashMap<String, Color32>,
    pub scopes: HashMap<String, Color32>,
    // Keep the original ordered rule list for TextMate parent selectors and
    // font styles. The flat color map serves tree-sitter fallback rendering.
    pub token_rules: Vec<Value>,
    pub semantic: HashMap<String, Color32>,
    pub semantic_enabled: Option<bool>,
}
impl Source {
    fn read(&self, depth: usize, budget: &mut u64, seen: &mut HashSet<PathBuf>) -> Option<Sheet> {
        if depth > 12 || *budget == 0 {
            return None;
        }
        let (key, contents);
        let text = match self {
            Source::Builtin(name) => {
                key = PathBuf::from(name);
                builtin_source(name)?
            }
            Source::Package { root, path } => {
                key = path.canonicalize().ok()?;
                if !key.starts_with(root) {
                    return None;
                }
                contents = read_small(&key, (*budget).min(4 * 1024 * 1024))?;
                &contents
            }
        };
        if !seen.insert(key) {
            return None;
        }
        *budget = budget.checked_sub(text.len() as u64)?;
        let data: Value = jsonc_parser::parse_to_serde_value(text, &Default::default()).ok()?;
        let mut sheet = if let Some(base) = data["include"].as_str() {
            let child = match self {
                Source::Builtin(_) => {
                    let filename = base.strip_prefix("./").unwrap_or(base);
                    Source::Builtin(BUILTINS.iter().find(|e| e.3 == filename)?.3)
                }
                Source::Package { root, path } => Source::Package {
                    root: root.clone(),
                    path: include_file(root, path, base)?,
                },
            };
            child.read(depth + 1, budget, seen)?
        } else {
            Sheet::default()
        };
        if !data.is_object() {
            return None;
        }
        sheet.colors(&data["colors"]);
        sheet.tokens(&data["tokenColors"]);
        sheet.semantic(&data["semanticTokenColors"]);
        if let Some(enabled) = data["semanticHighlighting"].as_bool() {
            sheet.semantic_enabled = Some(enabled)
        }
        Some(sheet)
    }
    fn load(&self) -> Option<Sheet> {
        self.read(0, &mut (8 * 1024 * 1024), &mut HashSet::new())
    }
}

pub fn hex(raw: &str) -> Option<Color32> {
    let raw = raw.strip_prefix('#')?;
    let n = raw.len();
    if !matches!(n, 3 | 4 | 6 | 8) || !raw.as_bytes().iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut rgba = [255; 4];
    for (part, out) in raw
        .as_bytes()
        .chunks(if n >= 6 { 2 } else { 1 })
        .zip(&mut rgba)
    {
        let x = u8::from_str_radix(std::str::from_utf8(part).ok()?, 16).ok()?;
        *out = if n <= 4 { x * 17 } else { x };
    }
    Some(Color32::from_rgba_unmultiplied(
        rgba[0], rgba[1], rgba[2], rgba[3],
    ))
}

fn color_value(v: &Value) -> Option<Color32> {
    v.as_str()
        .or_else(|| v["foreground"].as_str())
        .and_then(hex)
}
impl Sheet {
    fn colors(&mut self, data: &Value) {
        if let Some(colors) = data.as_object() {
            for (key, value) in colors {
                if let Some(c) = color_value(value) {
                    self.colors.insert(key.clone(), c);
                } else if value.is_null() || value == "default" {
                    self.colors.remove(key);
                }
            }
        }
    }
    fn tokens(&mut self, data: &Value) {
        for entry in data.as_array().into_iter().flatten().take(4096) {
            if entry["settings"].is_object() && self.token_rules.len() < 16384 {
                self.token_rules.push(entry.clone());
            }
            let Some(fg) = color_value(&entry["settings"]) else {
                continue;
            };
            let scope = &entry["scope"];
            if scope.is_null() {
                self.colors.entry("editor.foreground".into()).or_insert(fg);
                continue;
            }
            for value in scope
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(scope))
            {
                if let Some(group) = value.as_str() {
                    for name in group
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.len() < 256)
                    {
                        self.scopes.insert(name.into(), fg);
                    }
                }
            }
        }
    }
    fn semantic(&mut self, data: &Value) {
        if let Some(rules) = data.as_object() {
            for (key, value) in rules {
                if let Some(color) = color_value(value) {
                    self.semantic.insert(key.clone(), color);
                }
            }
        }
    }
    fn customize(&mut self, kind: &str, config: &Value) {
        match kind {
            "workbench.colorCustomizations" => self.colors(config),
            "editor.tokenColorCustomizations" => {
                for (key, scope) in [
                    ("comments", "comment"),
                    ("strings", "string"),
                    ("numbers", "constant.numeric"),
                    ("keywords", "keyword"),
                    ("types", "entity.name.type"),
                    ("functions", "entity.name.function"),
                    ("variables", "variable"),
                ] {
                    if let Some(value) = color_value(&config[key]) {
                        self.scopes.insert(scope.to_owned(), value);
                        let mut settings = config[key].clone();
                        if settings.is_string() {
                            settings = serde_json::json!({"foreground":settings});
                        }
                        self.token_rules
                            .push(serde_json::json!({"scope":scope,"settings":settings}));
                    } else if config[key]["fontStyle"].is_string() {
                        self.token_rules
                            .push(serde_json::json!({"scope":scope,"settings":config[key]}));
                    }
                }
                self.tokens(&config["textMateRules"]);
            }
            "editor.semanticTokenColorCustomizations" => {
                self.semantic(&config["rules"]);
                if let Some(enabled) = config["enabled"].as_bool() {
                    self.semantic_enabled = Some(enabled)
                }
            }
            _ => {}
        }
    }
    fn overrides(&mut self, choice: &Choice, config: &Map<String, Value>) {
        for key in [
            "workbench.colorCustomizations",
            "editor.tokenColorCustomizations",
            "editor.semanticTokenColorCustomizations",
        ] {
            let Some(data) = config.get(key) else {
                continue;
            };
            self.customize(key, data);
            if let Some(entries) = data.as_object() {
                for (key_set, overrides) in entries {
                    let Some(names) = key_set.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
                    else {
                        continue;
                    };
                    if names.split("][").any(|name| matches_name(name, choice)) {
                        self.customize(key, overrides);
                    }
                }
            }
        }
    }
    pub fn scope(&self, key: &str) -> Option<Color32> {
        let mut part = key;
        loop {
            if let Some(color) = self.scopes.get(part) {
                return Some(*color);
            }
            part = part.rsplit_once('.')?.0;
        }
    }
}

pub fn canonical(name: &str) -> &str {
    match name {
        "2026 Light" | "Default Light" => "Light 2026",
        "2026 Dark" | "Default Dark" => "Dark 2026",
        "Default Dark+" => "Dark+",
        "Default Light+" => "Light+",
        "High Contrast Black" | "Dark High Contrast" => "Default High Contrast",
        "High Contrast Light" | "Light High Contrast" => "Default High Contrast Light",
        "Dark (Visual Studio)" => "Visual Studio Dark",
        "Light (Visual Studio)" => "Visual Studio Light",
        _ => name,
    }
}

fn matches_name(pattern: &str, choice: &Choice) -> bool {
    let pattern = canonical(pattern);
    let matches = |name: &str| {
        if let Some((start, end)) = pattern.split_once('*') {
            name.starts_with(start) && name.ends_with(end) && name.len() >= start.len() + end.len()
        } else {
            pattern == name
        }
    };
    matches(&choice.id) || matches(&choice.label)
}

fn choice(id: &str, label: &str, kind: &str, owner: Option<String>) -> Choice {
    Choice {
        id: id.into(),
        label: label.into(),
        owner,
        group: match kind {
            "vs" => "light themes",
            "hc-light" | "hc-black" => "high contrast themes",
            _ => "dark themes",
        },
    }
}

fn theme_list<'a>(packages: impl IntoIterator<Item = &'a Local>) -> Vec<Definition> {
    let mut definitions = BUILTINS
        .iter()
        .map(|&(id, name, kind, path, _)| Definition {
            choice: choice(id, name, kind, None),
            kind: kind.into(),
            file: Source::Builtin(path),
            values: OnceLock::new(),
        })
        .collect::<Vec<_>>();
    let mut seen: HashSet<_> = definitions
        .iter()
        .map(|d| d.choice.id.to_ascii_lowercase())
        .collect();
    for package in packages {
        for theme in package.manifest["contributes"]["themes"]
            .as_array()
            .into_iter()
            .flatten()
            .take(256)
        {
            let Some(label) = theme["label"].as_str().filter(|v| usable(v)) else {
                continue;
            };
            let id = theme["id"].as_str().filter(|v| usable(v)).unwrap_or(label);
            let kind = theme["uiTheme"].as_str().unwrap_or("vs-dark");
            let Some(root) = package.root.canonicalize().ok() else {
                continue;
            };
            let Some(path) = theme["path"].as_str().and_then(|p| resource(&root, p)) else {
                continue;
            };
            if !seen.insert(canonical(id).to_ascii_lowercase()) {
                continue;
            }
            definitions.push(Definition {
                choice: choice(id, label, kind, Some(package.id.clone())),
                kind: kind.into(),
                file: Source::Package { root, path },
                values: OnceLock::new(),
            });
        }
    }
    definitions.sort_by_cached_key(|def| {
        let c = &def.choice;
        let section = match c.group {
            "light themes" => 0,
            "dark themes" => 1,
            _ => 2,
        };
        (
            section,
            !matches!(c.id.as_str(), "Light 2026" | "Dark 2026"),
            c.label.to_lowercase(),
        )
    });
    definitions
}

fn usable(v: &str) -> bool {
    !v.trim().is_empty() && v.len() < 256 && !v.chars().any(char::is_control)
}
#[derive(Default)]
struct Catalog {
    entries: Vec<Definition>,
    revision: Option<u64>,
    user: Map<String, Value>,
    workspace: Map<String, Value>,
}
static CATALOG: LazyLock<RwLock<Catalog>> = LazyLock::new(|| {
    RwLock::new(Catalog {
        entries: theme_list([]),
        ..Default::default()
    })
});

pub fn choices() -> Vec<Choice> {
    CATALOG
        .read()
        .map(|c| c.entries.iter().map(|d| d.choice.clone()).collect())
        .unwrap_or_default()
}

fn settings(values: &Map<String, Value>) -> Map<String, Value> {
    [
        "workbench.colorCustomizations",
        "editor.tokenColorCustomizations",
        "editor.semanticTokenColorCustomizations",
    ]
    .into_iter()
    .filter_map(|key| values.get(key).cloned().map(|v| (key.to_string(), v)))
    .collect()
}
pub fn configure<'a>(
    packages: impl IntoIterator<Item = &'a Local>,
    revision: u64,
    user: &Map<String, Value>,
    workspace: &Map<String, Value>,
) {
    if let Ok(mut store) = CATALOG.write() {
        if store.revision != Some(revision) {
            store.entries = theme_list(packages);
            store.revision = Some(revision);
        }
        store.user = settings(user);
        store.workspace = settings(workspace);
    }
    let name = workspace
        .get("workbench.colorTheme")
        .or_else(|| user.get("workbench.colorTheme"))
        .and_then(Value::as_str)
        .unwrap_or("Dark 2026");
    if !select(name) {
        select("Dark 2026");
    }
}

pub(super) fn select(name: &str) -> bool {
    let Ok(store) = CATALOG.read() else {
        return false;
    };
    let key = canonical(name);
    let Some(entry) = store
        .entries
        .iter()
        .find(|d| d.choice.id == key)
        .or_else(|| store.entries.iter().find(|d| d.choice.label == key))
    else {
        return false;
    };
    let Some(sheet) = entry.values.get_or_init(|| entry.file.load()).as_ref() else {
        return false;
    };
    let mut parsed = sheet.clone();
    // The default syntax palette has language-specific refinements. Preserve
    // those as the base when only an unrelated UI color was customized.
    let standard = matches!(entry.choice.id.as_str(), "Light 2026" | "Dark 2026");
    if standard {
        parsed.scopes.clear();
    }
    if entry.choice.id == "Dark 2026" {
        // Native renderers composite translucent layers in a different color
        // space. Resolve the default over the shell before painting the strip.
        parsed
            .colors
            .entry("banner.background".into())
            .or_insert(Color32::from_rgb(54, 55, 56));
        parsed
            .colors
            .entry("list.activeSelectionBackground".into())
            .and_modify(|c| *c = Color32::from_rgb(54, 55, 56));
    }
    super::mapping::defaults(&entry.kind, &mut parsed);
    parsed.overrides(&entry.choice, &store.user);
    parsed.overrides(&entry.choice, &store.workspace);
    let palette = if standard {
        let mut custom = Sheet::default();
        custom.overrides(&entry.choice, &store.user);
        custom.overrides(&entry.choice, &store.workspace);
        super::mapping::palette(&entry.choice.id, &entry.kind, &custom)
    } else {
        super::mapping::palette(&entry.choice.id, &entry.kind, &parsed)
    };
    if let Ok(mut current) = CURRENT.write() {
        *current = Applied {
            kind: match entry.kind.as_str() {
                "vs" => "vs",
                "hc-black" => "hc-black",
                "hc-light" => "hc-light",
                _ => "vs-dark",
            },
            name: entry.choice.id.clone(),
            palette,
            sheet: Arc::new(parsed),
        };
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
        true
    } else {
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    #[test]
    fn bundled_color_themes_have_parseable_inheritance_and_distinct_public_ids() {
        let list = theme_list([]);
        let mut ids = HashSet::new();
        for item in &list {
            assert!(ids.insert(&item.choice.id));
            let sheet = item
                .file
                .load()
                .unwrap_or_else(|| panic!("bad theme {}", item.choice.id));
            assert!(
                !sheet.scopes.is_empty(),
                "{} missing syntax rules",
                item.choice.id
            );
            if item.choice.id == "Dark 2026" {
                assert_eq!(sheet.colors["editor.background"], THEME_2026_DARK.editor_bg);
                assert_eq!(sheet.colors["statusBar.foreground"], THEME_2026_DARK.fg_dim);
            }
        }
        assert_eq!(list.len(), 19);
        assert_eq!(list[0].choice.id, "Light 2026");
        assert_eq!(canonical("2026 Dark"), "Dark 2026");
        assert_eq!(canonical("Dark (Visual Studio)"), "Visual Studio Dark");
    }
    #[test]
    fn themes_with_only_syntax_inherit_workbench_colors() {
        let mut sheet = Sheet::default();
        super::super::mapping::defaults("vs-dark", &mut sheet);
        assert_eq!(
            sheet.colors["statusBar.background"],
            hex("#007ACC").unwrap()
        );
        assert_eq!(
            sheet.colors["activityBar.background"],
            hex("#333333").unwrap()
        );
        assert_eq!(
            sheet.colors["titleBar.activeBackground"],
            hex("#3c3c3c").unwrap()
        );
        let light = super::super::mapping::palette(
            "Default High Contrast Light",
            "hc-light",
            &Sheet::default(),
        );
        assert_eq!(light.editor_bg, Color32::WHITE);
    }
    #[test]
    fn includes_resolve_relative_to_parent_and_cannot_escape_or_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("package");
        fs::create_dir_all(root.join("themes")).unwrap();
        let path = root.join("themes/dark.json");
        let src = Source::Package {
            root: root.canonicalize().unwrap(),
            path: path.clone(),
        };
        fs::write(
            root.join("base.json"),
            r##"{
            // Color schemes are JSON with comments and trailing commas.
            "colors":{"foreground":"#345","editor.background":"#222"},
            "tokenColors":[{"scope":"comment, string", "settings":{"foreground":"#579"}}],
        }"##,
        )
        .unwrap();
        fs::write(&path,r##"{"include":"../base.json","colors":{"editor.background":"#212326"},"tokenColors":[{"scope":["string.quoted"],"settings":{"foreground":"#ABC"}}]}"##).unwrap();
        let values = src.load().unwrap();
        assert_eq!(
            values.colors["foreground"],
            Color32::from_rgb(0x33, 0x44, 0x55)
        );
        assert_eq!(values.colors["editor.background"], hex("#212326").unwrap());
        assert_eq!(values.scope("string.quoted.double.test"), hex("#abc"));
        assert_eq!(values.scope("string"), hex("#579"));
        fs::write(dir.path().join("outside.json"), "{}").unwrap();
        fs::write(&path, r#"{"include":"../../outside.json"}"#).unwrap();
        assert!(src.load().is_none());
        fs::write(&path, r#"{"include":"dark.json"}"#).unwrap();
        assert!(src.load().is_none());
    }
    #[test]
    fn theme_specific_overrides_include_scopes_and_semantic_rules() {
        let d = choice("Test Dark", "Test Dark", "vs-dark", None);
        let settings = json!({
            "workbench.colorCustomizations":{
                "editor.background":"#222",
                "[Foo][Test *]":{"editor.background":"#333"},
                "[Other]":{"editor.background":"#444"}
            },
            "editor.tokenColorCustomizations":{"keywords":"#009988", "textMateRules":[{"scope":["keyword.control"], "settings":{"foreground":"#cba"}}]},
            "editor.semanticTokenColorCustomizations":{"enabled":true,"[Test Dark]":{"rules":{"method":{"foreground":"#fedcba"}}}}
        });
        let mut sheet = Sheet::default();
        sheet.overrides(&d, settings.as_object().unwrap());
        assert_eq!(sheet.colors["editor.background"], hex("#333").unwrap());
        assert_eq!(sheet.scope("keyword.control"), hex("#cba"));
        assert_eq!(sheet.scope("keyword.operator"), hex("#009988"));
        assert_eq!(sheet.semantic_enabled, Some(true));
        assert_eq!(sheet.semantic["method"], hex("#fedcba").unwrap());
        assert!(hex("#éa").is_none());
        assert_eq!(hex("#1237"), hex("#11223377"));
    }
}
/// Locate the selector responsible for the displayed TextMate foreground.
/// Keep the declaration so the token inspector can show the actual rule.
pub(super) fn foreground_rule(
    sheet: &Sheet,
    scopes: &[String],
    color: Color32,
) -> Option<(String, String)> {
    fn prefix(rule: &str, scope: &str) -> bool {
        scope == rule
            || scope
                .strip_prefix(rule)
                .is_some_and(|rest| rest.starts_with('.'))
    }
    fn score(selector: &str, scopes: &[String]) -> Option<(usize, usize, usize)> {
        let mut selectors = selector.split_whitespace().rev();
        let last = selectors.next()?;
        let mut head = scopes.iter().rposition(|s| prefix(last, s))?;
        let pos = head;
        let mut exact = false;
        for outer in selectors {
            if outer == ">" {
                exact = true;
                continue;
            }
            let parent = scopes[..head].iter().rposition(|s| prefix(outer, s))?;
            if exact && parent + 1 != head {
                return None;
            }
            exact = false;
            head = parent;
        }
        Some((pos, last.len(), selector.len()))
    }
    let mut best = None;
    for entry in &sheet.token_rules {
        let settings = &entry["settings"];
        if color_value(settings) != Some(color) {
            continue;
        }
        let value = &entry["scope"];
        let groups = value
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(value));
        for selector in groups
            .iter()
            .filter_map(Value::as_str)
            .flat_map(|s| s.split(','))
            .map(str::trim)
        {
            if let Some(rank) = score(selector, scopes)
                && best.is_none_or(|(r, _, _)| rank >= r)
            {
                best = Some((rank, selector, settings));
            }
        }
    }
    let (_, selector, settings) = best?;
    let properties = settings
        .as_object()?
        .iter()
        .map(|(k, v)| format!("\"{k}\": {v}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some((selector.to_owned(), format!("{{ {properties} }}")))
}
