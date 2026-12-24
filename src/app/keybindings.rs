//! User keybindings are a layer on top of contributed and system commands.
//! Keep the original JSONC document so editing a shortcut never serializes
//! somebody else's arguments, comments, or unknown fields.
use super::*;
use serde_json::{Value, json};
use std::time::{Instant, SystemTime};

mod registry;
mod resolver;
mod view;
pub(super) use resolver::palette_action;

const EMPTY: &str = "// Place your key bindings in this file to override the defaults\n[\n]\n";

#[derive(Clone, PartialEq, Debug)]
enum Source {
    System,
    Extension(String),
    User(usize),
}
impl Source {
    fn name(&self) -> &str {
        match self {
            Self::System => "System",
            Self::Extension(id) => id,
            Self::User(_) => "User",
        }
    }
}

#[derive(Clone, Debug)]
struct Row {
    id: String,
    title: String,
    key: String,
    when: String,
    source: Source,
    modified: bool,
}

impl Row {
    fn json(&self) -> Value {
        let mut v = json!({"key":self.key, "command":self.id});
        if !self.when.is_empty() {
            v["when"] = json!(self.when);
        }
        v
    }
    fn matches(&self, entry: &Value) -> bool {
        entry["command"].as_str() == Some(&self.id)
            && entry["key"]
                .as_str()
                .is_some_and(|s| normalize(s) == self.key)
            && entry["when"].as_str().unwrap_or("") == self.when
    }
    fn removed_by(&self, rows: &[Row]) -> bool {
        rows.iter().any(|r| {
            r.id.strip_prefix('-') == Some(&self.id)
                && (r.key.is_empty() || r.key == self.key)
                && (r.when.is_empty() || r.when == self.when)
        })
    }
}

pub(super) fn command_ids() -> impl Iterator<Item = &'static str> {
    system_rows().iter().map(|row| row.id.as_str())
}

fn system_rows() -> &'static [Row] {
    static ROWS: std::sync::OnceLock<Vec<Row>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        registry::DEFAULTS
            .iter()
            .copied()
            .chain(
                groups::COMMANDS
                    .iter()
                    .chain(gallery::COMMANDS)
                    .chain(notebook::COMMANDS)
                    .map(|&(id, title, _, key)| (id, title, key)),
            )
            .map(|(id, title, key)| {
                let when = match id {
                    "notebook.cell.execute"
                    | "notebook.cell.executeAndSelectBelow"
                    | "notebook.cell.executeAndInsertBelow"
                    | "notebook.cell.clearOutputs"
                    | "notebook.cell.changeLanguage"
                    | "notebook.cell.split"
                    | "notebook.cell.insertCodeCellAbove" => "notebookEditorFocused",
                    "notebook.cell.quitEdit" => {
                        "notebookEditorFocused && notebookCellEditorFocused"
                    }
                    _ if id.starts_with("notebook.") => {
                        "notebookEditorFocused && !notebookCellEditorFocused"
                    }
                    "workbench.action.toggleSidebarVisibility" => "!layoutMode",
                    "workbench.action.terminal.focusNextPane"
                    | "workbench.action.terminal.focusPreviousPane"
                    | "workbench.action.terminal.resizePaneLeft"
                    | "workbench.action.terminal.resizePaneRight" => {
                        "terminalFocus && terminalSplitTerminalActive"
                    }
                    "workbench.action.terminal.focusNext"
                    | "workbench.action.terminal.focusPrevious" => "terminalFocus",
                    "workbench.action.nextEditor" | "workbench.action.previousEditor" => {
                        "!terminalFocus"
                    }
                    "workbench.action.debug.start" | "workbench.action.toggleFullScreen" => {
                        "!inDebugMode"
                    }
                    "editor.action.inlineSuggest.trigger" => "editorTextFocus && !editorReadonly",
                    "editor.action.inlineSuggest.showNext"
                    | "editor.action.inlineSuggest.showPrevious"
                    | "editor.action.inlineSuggest.hide"
                    | "editor.action.inlineSuggest.commit" => {
                        "inlineSuggestionVisible && !suggestWidgetVisible && !editorReadonly"
                    }
                    "editor.action.inlineSuggest.acceptNextWord" => {
                        "cursorBeforeGhostText && inlineSuggestionVisible"
                    }
                    "editor.action.triggerSuggest" => "editorTextFocus && !editorReadonly",
                    "markdown.showPreview" | "markdown.showPreviewToSide" => {
                        "editorLangId == markdown"
                    }
                    _ if id.starts_with("workbench.action.debug.")
                        && id != "workbench.action.debug.run" =>
                    {
                        "inDebugMode"
                    }
                    _ if id.starts_with("editor.action.") && !id.contains("Find") => {
                        "editorTextFocus"
                    }
                    _ => "",
                };
                Row {
                    id: id.into(),
                    title: title.into(),
                    key: normalize(key),
                    when: when.into(),
                    source: Source::System,
                    modified: false,
                }
            })
            .collect()
    })
}

// The palette uses compact internal action names. Resolve the public
// command id once when connecting its gear and keycap to the bindings editor.
pub(super) fn command_id(action: &str, title: &str) -> String {
    if let Some(id) = action.strip_prefix("extension-command:") {
        return id.into();
    }
    if let Some(entry) = groups::COMMANDS
        .iter()
        .chain(gallery::COMMANDS)
        .chain(notebook::COMMANDS)
        .find(|entry| entry.2 == action)
    {
        return entry.0.into();
    }
    match action {
        "select-icons" => "workbench.action.selectIconTheme",
        "product-icons" => "workbench.action.selectProductIconTheme",
        "md-front" => "_markdown.openFrontMatterSettings",
        "markdown-preview" => "markdown.showPreview",
        "md-side" => "markdown.showPreviewToSide",
        "md-locked" => "markdown.showLockedPreviewToSide",
        "md-source" => "markdown.showSource",
        "md-toggle" => "markdown.togglePreview",
        "md-refresh" => "markdown.preview.refresh",
        "md-lock" => "markdown.preview.toggleLock",
        "image-zoom-in" => "imagePreview.zoomIn",
        "image-zoom-out" => "imagePreview.zoomOut",
        "image-select-zoom" => "imagePreview.selectZoomLevel",
        "reopen-editor" => "workbench.action.reopenWithEditor",
        "sidebar" => "workbench.action.toggleSidebarVisibility",
        "chat" => "workbench.action.toggleAuxiliaryBar",
        "new" => "workbench.action.files.newUntitledFile",
        "close" => "workbench.action.closeActiveEditor",
        "close-saved" => "workbench.action.closeSavedEditors",
        "explorer" => "workbench.view.explorer",
        "extensions" => "workbench.view.extensions",
        "source-control" => "workbench.view.scm",
        "run" => "workbench.view.debug",
        "search" => "workbench.view.search",
        "navigate-back" => "workbench.action.navigateBack",
        "navigate-forward" => "workbench.action.navigateForward",
        "trim-whitespace" => "editor.action.trimTrailingWhitespace",
        "select-line" => "editor.action.expandLineSelection",
        "settings" => "workbench.action.openSettings",
        "keybindings" => "workbench.action.openGlobalKeybindings",
        "replace-files" => "workbench.action.replaceInFiles",
        "terminal-toggle" => "workbench.action.terminal.toggleTerminal",
        "terminal" => "workbench.action.terminal.new",
        _ => {
            if let Some((id, _, _)) = registry::DEFAULTS
                .iter()
                .find(|(id, label, _)| *label == title || palette_action(id) == Some(action))
            {
                return id.to_string();
            }
            return format!("rustCode.action.{action}");
        }
    }
    .to_owned()
}

fn normalize(text: &str) -> String {
    text.split_whitespace()
        .map(|key| {
            if let Some((mods, k)) = parse_keybinding_key(key) {
                resolver::stroke(mods, k)
            } else {
                key.to_ascii_lowercase()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_rules(raw: &str) -> Result<Vec<Row>, String> {
    let doc = preferences::parse_document(raw)?;
    let entries = doc
        .array_value_or_create()
        .ok_or("Keybindings must be a JSON array.")?;
    Ok(entries
        .elements()
        .into_iter()
        .enumerate()
        .filter_map(|(index, n)| {
            let v = n.to_serde_value()?;
            let id = v["command"].as_str()?;
            let title = system_rows()
                .iter()
                .find(|r| r.id == id)
                .map(|row| row.title.as_str())
                .or_else(|| {
                    let action = id.strip_prefix("rustCode.action.")?;
                    commands::COMMANDS
                        .iter()
                        .find(|(_, a, _)| *a == action)
                        .map(|r| r.0)
                })
                .unwrap_or(id);
            Some(Row {
                id: id.into(),
                title: title.into(),
                key: normalize(v["key"].as_str()?),
                when: v["when"].as_str().unwrap_or_default().into(),
                source: Source::User(index),
                modified: true,
            })
        })
        .collect())
}

enum Change<'a> {
    Set(&'a str, &'a str),
    Add(&'a str),
    Remove,
    Reset,
}

fn patch(raw: &str, row: &Row, change: Change<'_>) -> Result<String, String> {
    use preferences::as_input;
    let doc = preferences::parse_document(raw)?;
    let arr = doc
        .array_value_or_create()
        .ok_or("Keybindings must be a JSON array.")?;
    if matches!(change, Change::Reset) {
        for item in arr.elements().into_iter().rev() {
            if item.to_serde_value().is_some_and(|v| {
                v["command"]
                    .as_str()
                    .is_some_and(|id| id.trim_start_matches('-') == row.id)
            }) {
                item.remove();
            }
        }
    } else if let Change::Add(keys) = change {
        let mut v = row.json();
        v["key"] = json!(keys);
        arr.append(as_input(&v));
    } else if let Source::User(index) = row.source {
        let node = arr
            .elements()
            .into_iter()
            .nth(index)
            .filter(|node| node.to_serde_value().is_some_and(|v| row.matches(&v)))
            .ok_or("Keybindings changed on disk. Please try again.")?;
        if let Change::Set(keys, when) = change {
            let obj = node.as_object().ok_or("Expected a keybinding object.")?;
            for (k, val) in [("key", keys), ("when", when)] {
                if let Some(prop) = obj.get(k) {
                    if val.is_empty() {
                        prop.remove()
                    } else {
                        prop.set_value(as_input(&json!(val)));
                    }
                } else if !val.is_empty() {
                    obj.append(k, as_input(&json!(val)));
                }
            }
        } else {
            node.remove();
        }
    } else {
        if !row.key.is_empty() {
            let mut remove = row.json();
            remove["command"] = json!(format!("-{}", row.id));
            arr.append(as_input(&remove));
        }
        if let Change::Set(keys, when) = change {
            let mut v = json!({"key":keys,"command":row.id});
            if !when.is_empty() {
                v["when"] = json!(when);
            }
            arr.append(as_input(&v));
        }
    }
    let mut out = doc.to_string();
    if raw.starts_with('\u{feff}') {
        out.insert(0, '\u{feff}');
    }
    // A parse failure must never replace the last valid file on disk.
    parse_rules(&out)?;
    Ok(out)
}

struct Capture {
    row: Row,
    text: String,
    add: bool,
    when: bool,
    opening: bool,
}
struct Popup {
    row: Row,
    origin: Pos2,
    opening: bool,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) query: String,
    previous: String,
    selected: Option<usize>,
    scroll: f32,
    sort: bool,
    recording: bool,
    capture: Option<Capture>,
    menu: Option<Popup>,
    error: String,
    cache_key: Option<(SystemTime, u64)>,
    user: Vec<Row>,
    prefix: Option<(String, Instant)>,
    pub(super) actions: Vec<&'static str>,
}

impl State {
    pub(super) fn chord_hint(&self) -> Option<String> {
        let (first, time) = self.prefix.as_ref()?;
        (time.elapsed().as_secs_f32() < 5.).then(|| {
            format!(
                "({}) was pressed. Waiting for second key of chord…",
                resolver::display(first)
            )
        })
    }

    pub(super) fn menu_shortcut(&self, action: &str, title: &str, default: &str) -> String {
        if self.user.is_empty() {
            return default.into();
        }
        self.shortcut(&command_id(action, title), default)
    }
    pub(super) fn shortcut(&self, id: &str, default: &str) -> String {
        if let Some(positive) = self.user.iter().rev().find(|r| r.id == id) {
            return resolver::display(&positive.key);
        }
        if self.user.iter().any(|r| r.id.strip_prefix('-') == Some(id)) {
            return system_rows()
                .iter()
                .find(|r| r.id == id && !r.removed_by(&self.user))
                .map_or_else(String::new, |row| resolver::display(&row.key));
        }
        default.to_owned()
    }
    pub(super) fn busy(&self) -> bool {
        self.capture.is_some() || self.menu.is_some() || self.recording
    }
    pub(super) fn clear_popups(&mut self) {
        self.capture = None;
        self.menu = None;
        self.recording = false;
        self.prefix = None;
    }
    fn reload(&mut self) {
        let Some(path) = keybinding_file() else {
            return;
        };
        let meta = fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if meta == self.cache_key {
            return;
        }
        self.cache_key = meta;
        if meta.is_none() {
            self.user.clear();
            return;
        }
        match fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| parse_rules(&s))
        {
            Ok(rows) => {
                self.user = rows;
                self.error.clear();
            }
            Err(e) => self.error = e,
        }
    }
}

fn rows(defaults: &[Row], user: &[Row]) -> Vec<Row> {
    let mut result: Vec<Row> = user
        .iter()
        .rev()
        .filter(|r| !r.id.starts_with('-'))
        .cloned()
        .collect();
    let mut removed = vec![];
    for r in defaults {
        if r.removed_by(user) {
            removed.push(r);
        } else {
            result.push(r.clone());
        }
    }
    for r in removed {
        if !result.iter().any(|other| other.id == r.id) {
            result.push(Row {
                key: String::new(),
                modified: true,
                ..r.clone()
            });
        } else {
            for item in result.iter_mut().filter(|other| other.id == r.id) {
                item.modified = true;
            }
        }
    }
    result
}

impl VSCodeClone {
    fn binding_rows(&self) -> Vec<Row> {
        let mut defaults = system_rows().to_vec();
        for &(title, action, _) in commands::COMMANDS {
            let id = command_id(action, title);
            if !defaults.iter().any(|r| r.id == id) {
                defaults.push(Row {
                    id,
                    title: title.to_string(),
                    key: String::new(),
                    when: String::new(),
                    source: Source::System,
                    modified: false,
                });
            }
        }
        for info in &self.extension_host.infos {
            for (key, id, when) in &info.keybindings {
                defaults.push(Row {
                    id: id.clone(),
                    title: id.clone(),
                    key: normalize(key),
                    when: when.clone(),
                    source: Source::Extension(info.id.clone()),
                    modified: false,
                });
            }
        }
        rows(&defaults, &self.bindings.user)
    }
    fn change_binding(&mut self, row: &Row, change: Change<'_>) -> Result<(), String> {
        let file = keybinding_file().ok_or("No user settings directory.")?;
        if self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(|t| t.path.as_ref() == Some(&file) && t.dirty())
        {
            return Err("Save your edits to keybindings.json first.".into());
        }
        let raw = match fs::read_to_string(&file) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => EMPTY.to_owned(),
            Err(e) => return Err(e.to_string()),
        };
        let out = patch(&raw, row, change)?;
        crate::storage::write_private(&file, out.as_bytes()).map_err(|e| e.to_string())?;
        if let Ok(modified) = fs::metadata(&file).and_then(|m| m.modified()) {
            for tab in self
                .tabs
                .iter_mut()
                .chain(self.grid.other_tabs_mut())
                .filter(|t| t.path.as_ref() == Some(&file))
            {
                tab.refresh_if_clean(modified);
            }
        }
        self.bindings.cache_key = None;
        self.bindings.reload();
        self.bindings.error.clear();
        Ok(())
    }

    pub(super) fn open_user_keybindings_json(&mut self) {
        let Some(file) = keybinding_file() else {
            return;
        };
        if !file.exists()
            && let Err(err) = crate::storage::write_private(&file, EMPTY.as_bytes())
        {
            self.notify(err.to_string());
            return;
        }
        self.open_file(file);
    }
    pub(super) fn open_default_keybindings_json(&mut self) {
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "Default Keyboard Shortcuts (JSON)".into();
        let entries = system_rows()
            .iter()
            .filter(|r| !r.key.is_empty())
            .map(|r| r.json().to_string())
            .collect::<Vec<_>>();
        tab.content = format!("[\n    {}\n]\n", entries.join(",\n    "));
        tab.saved.clone_from(&tab.content);
        tab.read_only = true;
        self.tabs.push(tab);
        self.select_tab(self.tabs.len() - 1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const COMMENT: &str = "\u{feff}// Keep this comment\n[\n // My editor binding\n { \"key\":\"ctrl+u\", \"command\":\"example\", \"args\":{\"a\":42}, \"when\":\"editorTextFocus\" },\n {\"key\":\"alt+b\",\"command\":\"example\"},\n]\n";
    #[test]
    fn change_preserves_comments_args_order_and_other_bindings() {
        let row = &parse_rules(COMMENT).unwrap()[0];
        let new = patch(COMMENT, row, Change::Set("ctrl+k m", "editorTextFocus")).unwrap();
        assert!(new.starts_with("\u{feff}// Keep this comment"));
        assert!(new.contains("// My editor binding"));
        assert!(new.contains("\"args\":{\"a\":42}"));
        let rows = parse_rules(&new).unwrap();
        assert_eq!(rows[0].key, "ctrl+k m");
        assert_eq!(rows[1].key, "alt+b");
        assert!(patch(&new, row, Change::Remove).is_err());
        let deleted = patch(&new, &rows[0], Change::Remove).unwrap();
        assert_eq!(parse_rules(&deleted).unwrap().len(), 1);
    }
    #[test]
    fn rebinding_system_keys_disables_and_restores_the_default() {
        let system = system_rows().iter().find(|r| r.key == "ctrl+b").unwrap();
        let new = patch(COMMENT, system, Change::Set("ctrl+alt+m", &system.when)).unwrap();
        let rules = parse_rules(&new).unwrap();
        assert!(system.removed_by(&rules));
        let effective = rows(system_rows(), &rules);
        assert_eq!(
            effective.iter().filter(|row| row.id == system.id).count(),
            1
        );
        let edited = effective.iter().find(|row| row.id == system.id).unwrap();
        assert_eq!(edited.key, "ctrl+alt+m");
        let reset = patch(&new, edited, Change::Reset).unwrap();
        assert_eq!(parse_rules(&reset).unwrap().len(), 2);
        assert!(!system.removed_by(&parse_rules(&reset).unwrap()));
    }
    #[test]
    fn invalid_json_cannot_be_replaced() {
        for bad in ["[", "{}", "null", "[ // unfinished\n {\"key\":]"] {
            assert!(patch(bad, &system_rows()[0], Change::Add("ctrl+k")).is_err());
        }
    }
}
