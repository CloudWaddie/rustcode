//! Settings scopes. Treat JSONC on disk as the source of truth. A UI edit
//! patches just the affected properties, including when another window has
//! updated an unrelated setting in the meantime.
use super::*;
use jsonc_parser::{
    ParseOptions,
    cst::{CstInputValue, CstRootNode},
};
use serde_json::{Map, Value, json};
use std::io;

type Settings = Map<String, Value>;

#[derive(Default)]
pub(super) struct Preferences {
    defaults: Settings,
    user: Settings,
    workspace: Settings,
    previous: Settings,
    languages: HashMap<String, Settings>,
}

fn calculated_height(size: f32, height: f32) -> f32 {
    let height = if height <= 0. {
        size * if cfg!(target_os = "macos") { 1.5 } else { 1.35 }
    } else if height < 8. {
        size * height
    } else {
        height
    };
    height.round().clamp(8., 120.)
}

pub(super) fn parse_document(raw: &str) -> Result<CstRootNode, String> {
    CstRootNode::parse(raw.trim_start_matches('\u{feff}'), &ParseOptions::default())
        .map_err(|e| e.to_string())
}

fn read(file: &Path) -> Result<String, String> {
    match fs::read_to_string(file) {
        Ok(data) => Ok(data),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok("{\n}\n".to_owned()),
        Err(err) => Err(err.to_string()),
    }
}
fn read_map(file: &Path) -> Result<Settings, String> {
    let raw = read(file)?;
    let doc = parse_document(&raw)?;
    match doc.to_serde_value() {
        Some(Value::Object(mut map)) if file.extension().is_some_and(|e| e == "code-workspace") => {
            match map.remove("settings") {
                Some(Value::Object(scope)) => Ok(scope),
                None => Ok(Settings::new()),
                _ => Err("Workspace settings must be a JSON object.".into()),
            }
        }
        Some(Value::Object(map)) => Ok(map),
        None if doc.value().is_none() => Ok(Settings::new()),
        _ => Err("Settings must be a JSON object.".into()),
    }
}

pub(super) fn as_input(value: &Value) -> CstInputValue {
    use CstInputValue as V;
    match value {
        Value::Null => V::Null,
        Value::Bool(v) => V::Bool(*v),
        Value::Number(v) => V::Number(v.to_string()),
        Value::String(v) => V::String(v.clone()),
        Value::Array(v) => V::Array(v.iter().map(as_input).collect()),
        Value::Object(v) => V::Object(v.iter().map(|(k, v)| (k.clone(), as_input(v))).collect()),
    }
}

#[cfg(test)]
fn patch_document(raw: &str, edits: &Settings, removed: &[&str]) -> Result<String, String> {
    patch_scope(raw, edits, removed, false)
}

fn patch_scope(
    raw: &str,
    edits: &Settings,
    removed: &[&str],
    nested: bool,
) -> Result<String, String> {
    let doc = parse_document(raw)?;
    let obj = doc
        .object_value_or_create()
        .ok_or("Settings must be a JSON object.")?;
    let obj = if nested {
        obj.object_value_or_create("settings")
            .ok_or("Workspace settings must be a JSON object.")?
    } else {
        obj
    };
    for name in removed {
        if let Some(prop) = obj.get(name) {
            prop.remove();
        }
    }
    for (name, value) in edits {
        if let Some(prop) = obj.get(name) {
            if prop.value().and_then(|v| v.to_serde_value()).as_ref() != Some(value) {
                prop.set_value(as_input(value));
            }
        } else {
            obj.append(name, as_input(value));
        }
    }
    let mut new = doc.to_string();
    if raw.starts_with('\u{feff}') {
        new.insert(0, '\u{feff}');
    }
    let parsed = parse_document(&new)?
        .to_serde_value()
        .ok_or("Empty settings document.")?;
    let parsed = if nested { &parsed["settings"] } else { &parsed };
    if edits.iter().any(|(k, v)| parsed.get(k) != Some(v))
        || removed.iter().any(|k| parsed.get(*k).is_some())
    {
        return Err("Check for duplicate setting names before saving.".into());
    }
    Ok(new)
}

// Settings that select credentials, executable tools, extensions, trust or
// application state cannot be selected by an untrusted folder.
fn allowed_folder_key(key: &str, trusted: bool) -> bool {
    if matches!(
        key,
        "rustCode.extensionAutoUpdate"
            | "workbench.recentWorkspaces"
            | "extensions.installed"
            | "rustCode.customSettings"
    ) || ["security.", "update.", "telemetry.", "sync."]
        .iter()
        .any(|p| key.starts_with(p))
    {
        return false;
    }
    trusted
        || [
            "editor.",
            "workbench.",
            "explorer.",
            "files.",
            "search.",
            "breadcrumbs.",
            "window.",
            "markdown.",
            "diffEditor.",
        ]
        .iter()
        .any(|prefix| key.starts_with(prefix))
            && !matches!(
                key,
                "files.autoSave"
                    | "files.autoSaveDelay"
                    | "editor.formatOnSave"
                    | "editor.defaultFormatter"
            )
}

fn changes(previous: &Settings, current: &Settings) -> Settings {
    current
        .iter()
        .filter(|(name, value)| previous.get(*name) != Some(*value))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

impl VSCodeClone {
    pub(super) fn workspace_preferences(&self) -> Option<PathBuf> {
        if let Some(doc) = &self.scope.document {
            return Some(doc.clone());
        }
        if self.scope.multi() {
            // Untitled multi-root settings belong to the window. Never
            // write them into the first folder's .vscode directory.
            return self
                .default_state_file()
                .map(|p| p.with_extension("settings.json"));
        }
        (!self.scope.is_empty()).then(|| self.workspace.join(".vscode/settings.json"))
    }

    pub(super) fn search_exclusions(&self) -> Vec<String> {
        let mut skipped = std::collections::BTreeSet::from([
            "**/node_modules".to_owned(),
            "**/bower_components".to_owned(),
            "**/target".to_owned(),
            "**/*.code-search".to_owned(),
        ]);
        for scope in [&self.preferences.user, &self.preferences.workspace] {
            for key in ["files.exclude", "search.exclude"] {
                match scope.get(key) {
                    Some(Value::Object(map)) => {
                        for (name, value) in map {
                            let name = name.trim_end_matches("/**");
                            if value == &Value::Bool(true) {
                                skipped.insert(name.to_owned());
                            } else if value == &Value::Bool(false) {
                                skipped.remove(name);
                            }
                        }
                    }
                    Some(Value::String(patterns)) => {
                        skipped.extend(search::split_patterns(patterns))
                    }
                    _ => {}
                }
            }
        }
        skipped.into_iter().collect()
    }

    pub(super) fn remember_workspace(&mut self) {
        let file = self
            .state_file()
            .and_then(|p| p.parent().map(|p| p.join("recentWorkspaces.json")));
        if let Some(list) = file
            .as_ref()
            .and_then(|file| fs::read(file).ok())
            .and_then(|data| serde_json::from_slice::<Vec<PathBuf>>(&data).ok())
        {
            self.recent_workspaces = list;
        }
        let Some(current) = self.scope.recent_path() else {
            return;
        };
        self.recent_workspaces.retain(|path| path != current);
        self.recent_workspaces.insert(0, current.to_owned());
        self.recent_workspaces.truncate(12);
        if let (Some(file), Ok(bytes)) = (file, serde_json::to_vec_pretty(&self.recent_workspaces))
        {
            let _ = crate::storage::write_private(&file, &bytes);
        }
    }

    pub(super) fn associate_language(&mut self, ext: &str, id: &str) -> Result<(), String> {
        let path = Self::settings_file().ok_or("No user settings directory.")?;
        let current = read_map(&path)?;
        let mut assoc = current
            .get("files.associations")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        assoc.insert(format!("*.{ext}"), json!(id));
        let mut edits = Settings::new();
        edits.insert("files.associations".into(), Value::Object(assoc));
        self.patch_preferences(false, &edits, &[])
    }

    pub(super) fn configure_language(&mut self, id: &str) -> Result<(), String> {
        let key = format!("[{id}]");
        let path = Self::settings_file().ok_or("No user settings directory.")?;
        if !read_map(&path)?.contains_key(&key) {
            let mut patch = Settings::new();
            patch.insert(key.clone(), json!({}));
            self.patch_preferences(false, &patch, &[])?;
        }
        self.open_settings_json(false);
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|tab| tab.path.as_ref() == Some(&path))
        {
            if let Some(line) = tab.content.lines().position(|line| line.contains(&key)) {
                tab.cursor_line = line;
                tab.cursor_col = 0;
                tab.restore_position = true;
                self.editor_scroll_target =
                    Some((line.saturating_sub(3) as f32) * editor_line_height());
            }
        }
        Ok(())
    }

    pub(super) fn apply_file_association(&self, tab: &mut EditorTab) {
        let Some(path) = &tab.path else {
            return;
        };
        let relative = self.scope.relative(path);
        let name = Path::new(path.file_name().unwrap_or_default());
        for scope in [&self.preferences.workspace, &self.preferences.user] {
            if let Some(assoc) = scope.get("files.associations").and_then(Value::as_object) {
                for (pat, id) in assoc {
                    let candidate = if pat.contains('/') { relative } else { name };
                    if let Some(label) = id.as_str().and_then(picker::language_label) {
                        if globset::Glob::new(pat)
                            .is_ok_and(|g| g.compile_matcher().is_match(candidate))
                        {
                            tab.language_override = Some(label.into());
                            return;
                        }
                    }
                }
            }
        }
        if tab.language_override.is_none() && Self::extension_language(path) == "plaintext" {
            tab.language_override = crate::textmate::first_line_id(&tab.content)
                .as_deref()
                .and_then(picker::language_label);
        }
    }

    pub(super) fn indentation_defaults(&self, tab: &EditorTab) -> (usize, bool, bool) {
        self.indent_for_language(picker::language_id(&Self::language_for(tab)).as_deref())
    }

    pub(super) fn indent_for_language(&self, id: Option<&str>) -> (usize, bool, bool) {
        let mut size = self.tab_size;
        let mut spaces = self.insert_spaces;
        let mut detect = self.custom_setting("editor.detectIndentation", true);
        if let Some(id) = id {
            let key = format!("[{id}]");
            for scope in [&self.preferences.user, &self.preferences.workspace] {
                if let Some(value) = scope.get(&key) {
                    if let Some(n) = value.get("editor.tabSize").and_then(Value::as_u64) {
                        size = n.clamp(1, 16) as usize;
                    }
                    if let Some(b) = value.get("editor.insertSpaces").and_then(Value::as_bool) {
                        spaces = b;
                    }
                    if let Some(b) = value
                        .get("editor.detectIndentation")
                        .and_then(Value::as_bool)
                    {
                        detect = b;
                    }
                }
            }
        }
        (size.clamp(1, 16), spaces, detect)
    }

    pub(super) fn load_user_settings(&mut self) {
        if self.preferences.defaults.is_empty() {
            let mut defaults = self.snapshot_settings();
            defaults.insert("workbench.iconTheme".into(), json!("vs-seti"));
            defaults.insert("workbench.productIconTheme".into(), json!("Default"));
            defaults.insert("workbench.colorTheme".into(), json!("Dark 2026"));
            defaults.insert("editor.lineHeight".into(), json!(0));
            defaults.insert("editor.renderWhitespace".into(), json!("selection"));
            self.preferences.defaults = defaults;
        }
        for (workspace, file) in [
            (false, Self::settings_file()),
            (true, self.workspace_preferences()),
        ] {
            let Some(file) = file else { continue };
            match read_map(&file) {
                Ok(map) if workspace => self.preferences.workspace = map,
                Ok(map) => self.preferences.user = map,
                Err(err) => self.notify(format!("Could not read {}. {err}", file.display())),
            }
        }
        self.apply_preferences();
    }

    fn apply_preferences(&mut self) {
        let mut merged = self.preferences.defaults.clone();
        if let Some(legacy) = self
            .preferences
            .user
            .get("rustCode.customSettings")
            .and_then(Value::as_object)
        {
            merged.extend(legacy.clone());
        }
        merged.extend(self.preferences.user.clone());
        merged.extend(
            self.preferences
                .workspace
                .iter()
                .filter(|(k, _)| allowed_folder_key(k, self.workspace_trusted))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        self.preferences.languages.clear();
        // The built-in Markdown extension contributes these language defaults.
        if !crate::cli::config().disable_extensions
            && !self.preferences.user.contains_key("editor.wordWrap")
            && !self.preferences.workspace.contains_key("editor.wordWrap")
        {
            self.preferences.languages.insert(
                "markdown".to_owned(),
                Settings::from_iter([("editor.wordWrap".to_owned(), json!("on"))]),
            );
        }
        for (workspace, scope) in [
            (false, &self.preferences.user),
            (true, &self.preferences.workspace),
        ] {
            for (key, value) in scope {
                let Some(tags) = key.strip_prefix('[').and_then(|key| key.strip_suffix(']')) else {
                    continue;
                };
                let Some(options) = value.as_object() else {
                    continue;
                };
                for language in tags.split("][") {
                    let entry = self
                        .preferences
                        .languages
                        .entry(language.to_string())
                        .or_default();
                    for (key, value) in options {
                        if !workspace || allowed_folder_key(key, self.workspace_trusted) {
                            entry.insert(key.clone(), value.clone());
                        }
                    }
                }
            }
        }
        self.custom_settings.clear();
        self.string_settings.clear();
        self.extension_installed.clear();
        self.gallery.auto = self
            .preferences
            .user
            .get("rustCode.extensionAutoUpdate")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.load_settings_value(&Value::Object(merged));
        self.configure_extension_host();
        self.preferences.previous = self.snapshot_settings();
    }

    pub(super) fn configure_extension_host(&mut self) {
        let mut enabled = self.extension_installed.clone();
        enabled.extend(self.gallery.workspace.clone());
        let before = self
            .extension_host
            .infos
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>();
        self.extension_host.configure(
            enabled
                .iter()
                .filter(|(_, enabled)| !**enabled)
                .map(|(id, _)| id.to_ascii_lowercase())
                .collect(),
        );
        let revision = (self.extension_host.revision, self.workspace_trusted);
        if self.gallery.contributions != Some(revision) {
            self.gallery.contributions = Some(revision);
            for id in before {
                if !self.extension_host.infos.iter().any(|item| item.id == id) {
                    self.drop_extension_contributions(&id);
                }
            }
            crate::textmate::reload(
                self.extension_host.active_packages(),
                self.scope
                    .folders
                    .iter()
                    .filter(|_| self.workspace_trusted)
                    .map(|f| f.path.as_path()),
            );
        }
        self.file_icons.configure(
            self.extension_host.active_packages(),
            self.extension_host.revision,
            &self.preferences.user,
            &self.preferences.workspace,
        );
        configure_themes(
            self.extension_host.active_packages(),
            self.extension_host.revision,
            &self.preferences.user,
            &self.preferences.workspace,
        );
        let folders: Vec<_> = self
            .scope
            .folders
            .iter()
            .map(|f| json!({"path":f.path,"name":f.name}))
            .collect();
        let mut defaults = self.preferences.defaults.clone();
        for package in self.extension_host.active_packages() {
            let settings = &package.manifest["contributes"]["configuration"];
            let groups = settings
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(settings));
            for group in groups {
                if let Some(props) = group["properties"].as_object() {
                    for (key, description) in props {
                        if let Some(default) = description.get("default") {
                            defaults
                                .entry(key.clone())
                                .or_insert_with(|| default.clone());
                        }
                    }
                }
            }
        }
        self.extension_host.settings(
            json!({
                "user": self.preferences.user,
                "workspaceFile":self.scope.document,
                "workspace":self.preferences.workspace.iter().filter(|(k,_)|allowed_folder_key(k,self.workspace_trusted)).map(|(k,v)|(k.clone(),v.clone())).collect::<Settings>(),
                "defaults":defaults
            }),
            Value::Array(folders),
        );
    }
    pub(super) fn extension_setting_update(&mut self, extension: &str, msg: &Value) {
        let Some(id) = msg.get("id") else { return };
        let key = msg["key"].as_str().unwrap_or("");
        let result = if self.workspace_trusted
            && self.extension_host.is_running(extension)
            && !key.is_empty()
            && allowed_folder_key(key, true)
        {
            self.update_setting(
                msg["workspace"].as_bool().unwrap_or(true),
                None,
                key,
                msg.get("value").cloned(),
            )
        } else {
            Err("The extension may not change that setting.".to_owned())
        };
        self.extension_host.send_to(
            extension,
            &json!({"type":"configurationResult","id":id,"error":result.err()}),
        );
    }
    pub(super) fn theme_setting(&self, ctx: &egui::Context) -> &'static str {
        if !self.custom_setting("window.autoDetectColorScheme", false) {
            "workbench.colorTheme"
        } else if ctx.system_theme() == Some(egui::Theme::Light) {
            "workbench.preferredLightColorTheme"
        } else {
            "workbench.preferredDarkColorTheme"
        }
    }
    pub(super) fn sync_theme(&self, ctx: &egui::Context, force: bool) {
        if self.theme_picker {
            return;
        }
        let key = self.theme_setting(ctx);
        if !force && key == "workbench.colorTheme" {
            return;
        }
        let fallback = if key == "workbench.preferredLightColorTheme" {
            "Light 2026"
        } else {
            "Dark 2026"
        };
        let name = self
            .setting_value(key)
            .and_then(Value::as_str)
            .unwrap_or(fallback);
        if !apply_theme(name) {
            apply_theme(fallback);
        }
    }
    pub(super) fn setting_value(&self, id: &str) -> Option<&Value> {
        self.language_setting(id)
            .or_else(|| self.preferences.workspace.get(id))
            .or_else(|| self.preferences.user.get(id))
    }

    pub(super) fn language_setting(&self, id: &str) -> Option<&Value> {
        if self.preferences.languages.is_empty()
            || !(id.starts_with("editor.")
                || id.starts_with("files.")
                || id.starts_with("diffEditor."))
        {
            return None;
        }
        let tab = self.tabs.get(self.active_tab)?;
        let language = picker::language_id(&Self::language_for(tab))?;
        self.preferences.languages.get(&language)?.get(id)
    }

    pub(super) fn explorer_exclusions(&self) -> Vec<String> {
        let mut excluded = std::collections::BTreeSet::from([
            "**/.git".to_string(),
            "**/target".to_string(),
            "**/node_modules".to_string(),
        ]);
        for scope in [&self.preferences.user, &self.preferences.workspace] {
            match scope.get("files.exclude") {
                Some(Value::Object(map)) => {
                    for (glob, enabled) in map {
                        if enabled == &Value::Bool(true) {
                            excluded.insert(glob.clone());
                        } else if enabled == &Value::Bool(false) {
                            excluded.remove(glob);
                        }
                    }
                }
                Some(Value::String(legacy)) => {
                    excluded = legacy
                        .split(',')
                        .map(|pattern| pattern.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                _ => {}
            }
        }
        excluded.into_iter().collect()
    }

    pub(super) fn save_user_settings(&mut self) {
        self.save_preferences(false);
    }

    pub(super) fn inspect_setting(
        &self,
        workspace: bool,
        lang: Option<&str>,
        key: &str,
    ) -> (Option<&Value>, bool, bool) {
        fn value<'a>(map: &'a Settings, lang: Option<&str>, key: &str) -> Option<&'a Value> {
            if let Some(lang) = lang {
                map.get(format!("[{lang}]").as_str())?.get(key)
            } else {
                map.get(key)
            }
        }
        let a = value(&self.preferences.user, lang, key);
        let b = value(&self.preferences.workspace, lang, key);
        let scope = if workspace { b } else { a };
        let effective = scope.or(a).or_else(|| {
            if lang.is_some() {
                workspace
                    .then(|| self.preferences.workspace.get(key))
                    .flatten()
                    .or_else(|| self.preferences.user.get(key))
            } else {
                None
            }
        });
        (
            effective,
            scope.is_some(),
            if workspace { a.is_some() } else { b.is_some() },
        )
    }

    pub(super) fn update_setting(
        &mut self,
        workspace: bool,
        lang: Option<&str>,
        key: &str,
        value: Option<Value>,
    ) -> Result<(), String> {
        if workspace && !allowed_folder_key(key, true) {
            return Err("This setting can only be changed in User Settings.".into());
        }
        let mut edits = Settings::new();
        let mut removed = Vec::new();
        let name;
        if let Some(lang) = lang {
            name = format!("[{lang}]");
            let path = if workspace {
                self.workspace_preferences()
                    .ok_or("Open a folder or workspace to change Workspace settings.")?
            } else {
                Self::settings_file().ok_or("No user settings directory.")?
            };
            let map = read_map(&path)?;
            let mut group = match map.get(&name) {
                Some(Value::Object(group)) => group.clone(),
                None => Settings::new(),
                Some(_) => return Err(format!("Check the {name} entry in settings.json.")),
            };
            if let Some(value) = value {
                group.insert(key.into(), value);
            } else {
                group.remove(key);
            }
            if group.is_empty() {
                removed.push(name.as_str());
            } else {
                edits.insert(name.clone(), Value::Object(group));
            }
        } else if let Some(value) = value {
            edits.insert(key.into(), value);
        } else {
            removed.push(key);
        }
        self.patch_preferences(workspace, &edits, &removed)?;
        self.apply_preferences();
        if key == "editor.wordWrap" {
            for tab in self.tabs.iter_mut().chain(self.grid.other_tabs_mut()) {
                tab.viewport.wrap = None;
            }
        }
        if matches!(key, "files.exclude" | "explorer.sortOrder") {
            self.refresh_files();
        }
        if key.starts_with("git.") {
            self.git_status_dirty = true;
        }
        if key.starts_with("search.") || key == "files.exclude" {
            self.search.invalidate();
        }
        Ok(())
    }

    pub(super) fn setting_needs_trust(&self, workspace: bool, key: &str) -> bool {
        workspace
            && !self.workspace_trusted
            && allowed_folder_key(key, true)
            && !allowed_folder_key(key, false)
    }

    fn save_preferences(&mut self, workspace: bool) {
        let current = self.snapshot_settings();
        let edits = changes(&self.preferences.previous, &current);
        if edits.is_empty() {
            return;
        }
        if let Err(err) = self.patch_preferences(workspace, &edits, &[]) {
            self.notify(format!("Could not update settings. {err}"));
            self.apply_preferences();
        } else {
            self.preferences.previous = current;
        }
    }

    fn patch_preferences(
        &mut self,
        workspace: bool,
        edits: &Settings,
        removed: &[&str],
    ) -> Result<(), String> {
        let file = if workspace {
            self.workspace_preferences()
                .ok_or("Open a folder or workspace to change Workspace settings.")?
        } else {
            Self::settings_file().ok_or("No user settings directory.")?
        };
        if self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(|tab| tab.path.as_ref() == Some(&file) && tab.dirty())
        {
            return Err(format!(
                "Save your pending edits to {} first.",
                file.display()
            ));
        }
        if workspace
            && file.exists()
            && !self.workspace_trusted
            && !file.canonicalize().is_ok_and(|f| {
                if self.scope.multi() {
                    f == file
                } else {
                    f.starts_with(&self.workspace)
                }
            })
        {
            return Err("The workspace settings link points outside this folder.".into());
        }
        if workspace && !self.workspace_trusted && file.parent().is_some_and(Path::is_symlink) {
            return Err("The workspace settings directory is a symbolic link.".into());
        }
        let old = read(&file)?;
        let nested = workspace && self.scope.document.is_some();
        if nested && !file.is_file() {
            return Err("Workspace file is no longer available.".into());
        }
        let new = patch_scope(&old, edits, removed, nested)?;
        if old != new {
            crate::storage::write_private(&file, new.as_bytes()).map_err(|e| e.to_string())?;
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
        }
        let map = read_map(&file)?;
        if workspace {
            self.preferences.workspace = map;
        } else {
            self.preferences.user = map;
        }
        Ok(())
    }

    pub(super) fn open_settings_json(&mut self, workspace: bool) {
        let file = if workspace {
            let Some(path) = self.workspace_preferences() else {
                self.notify("Open a folder or workspace to change Workspace settings.");
                return;
            };
            path
        } else {
            let Some(file) = Self::settings_file() else {
                return;
            };
            file
        };
        if !file.exists() {
            if workspace && self.scope.document.is_some() {
                self.notify("Workspace file is no longer available.");
                return;
            }
            if workspace && !self.workspace_trusted && file.parent().is_some_and(Path::is_symlink) {
                self.notify("The workspace settings directory is a symbolic link.");
                return;
            }
            if let Err(e) = crate::storage::write_private(&file, b"{\n}\n") {
                self.notify(format!("Cannot create settings file. {e}"));
                return;
            }
        }
        self.open_file(file);
    }

    pub(super) fn open_user_settings_json(&mut self) {
        self.open_settings_json(false);
    }

    fn load_settings_value(&mut self, value: &serde_json::Value) {
        if let Some(obj) = value.as_object() {
            for (k, v) in obj {
                if let Some(b) = v.as_bool() {
                    self.custom_settings.insert(k.clone(), b);
                } else if let Some(s) = v.as_str() {
                    self.string_settings.insert(k.clone(), s.to_string());
                } else if k == "editor.rulers"
                    && let Some(columns) = v.as_array()
                {
                    self.string_settings.insert(
                        k.clone(),
                        columns
                            .iter()
                            .filter_map(|entry| {
                                entry.as_u64().or_else(|| entry.get("column")?.as_u64())
                            })
                            .map(|n| n.to_string())
                            .collect::<Vec<_>>()
                            .join(","),
                    );
                } else if let Some(n) = v.as_f64() {
                    self.string_settings.insert(k.clone(), format!("{n}"));
                }
            }
        }
        self.minimap_enabled = value
            .get("editor.minimap.enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.minimap_enabled);
        self.inlay_hints_enabled = value
            .get("editor.inlayHints.enabled")
            .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s != "off")))
            .unwrap_or(self.inlay_hints_enabled);
        self.line_numbers_enabled = value
            .get("editor.lineNumbers")
            .and_then(serde_json::Value::as_str)
            .map(|value| value != "off")
            .unwrap_or(self.line_numbers_enabled);
        self.auto_save_mode = value
            .get("files.autoSave")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(if self.auto_save { "afterDelay" } else { "off" })
            .to_string();
        self.auto_save = self.auto_save_mode != "off";
        self.auto_save_delay = value
            .get("files.autoSaveDelay")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(self.auto_save_delay);
        self.format_on_save = value
            .get("editor.formatOnSave")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.format_on_save);
        self.tab_size = value
            .get("editor.tabSize")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(self.tab_size as u64)
            .clamp(1, 16) as usize;
        self.insert_spaces = value
            .get("editor.insertSpaces")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.insert_spaces);
        self.render_whitespace = value
            .get("editor.renderWhitespace")
            .and_then(serde_json::Value::as_str)
            .map(|value| value != "none")
            .unwrap_or(self.render_whitespace);
        self.word_wrap = value
            .get("editor.wordWrap")
            .and_then(serde_json::Value::as_str)
            .map(|value| value != "off")
            .unwrap_or(self.word_wrap);
        self.zoom_level = value
            .get("window.zoomLevel")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(self.zoom_level as i64)
            .clamp(-5, 8) as i32;
        self.editor_font_size = value
            .get("editor.fontSize")
            .and_then(serde_json::Value::as_f64)
            .map(|size| size as f32)
            .unwrap_or(self.editor_font_size)
            .clamp(6.0, 72.0);
        self.editor_line_height = value
            .get("editor.lineHeight")
            .and_then(serde_json::Value::as_f64)
            .map(|height| calculated_height(self.editor_font_size, height as f32))
            .unwrap_or(self.editor_line_height)
            .clamp(8.0, 120.0);
        self.editor_font_family = value
            .get("editor.fontFamily")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&self.editor_font_family)
            .to_string();
        set_editor_font_family(select_editor_font_family(&self.editor_font_family));
        self.editor_font_weight = value
            .get("editor.fontWeight")
            .map(|weight| {
                weight
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| weight.as_u64().map(|number| number.to_string()))
                    .unwrap_or_else(|| self.editor_font_weight.clone())
            })
            .unwrap_or_else(|| self.editor_font_weight.clone());
        set_editor_font_weight(parse_editor_font_weight(&self.editor_font_weight));
        set_editor_typography(self.editor_font_size, self.editor_line_height);
        if self.recent_workspaces.is_empty()
            && let Some(recent) = value
                .get("workbench.recentWorkspaces")
                .and_then(serde_json::Value::as_array)
        {
            self.recent_workspaces = recent
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(PathBuf::from)
                .collect();
        }
        if let Some(installed) = value
            .get("extensions.installed")
            .and_then(serde_json::Value::as_object)
        {
            for (id, enabled) in installed {
                if let Some(enabled) = enabled.as_bool() {
                    self.extension_installed.insert(id.clone(), enabled);
                }
            }
        }
    }

    fn snapshot_settings(&self) -> Settings {
        let mut root = serde_json::Map::new();
        for (k, v) in &self.custom_settings {
            root.insert(k.clone(), serde_json::json!(v));
        }
        for (k, v) in &self.string_settings {
            let value = match k.as_str() {
                "terminal.integrated.lineHeight" | "editor.mouseWheelScrollSensitivity" => v
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|n| json!(n))
                    .unwrap_or_else(|| json!(v)),
                "editor.wordWrapColumn"
                | "editor.inlayHints.fontSize"
                | "editor.codeLensFontSize"
                | "editor.multiCursorLimit"
                | "terminal.integrated.fontSize"
                | "terminal.integrated.scrollback"
                | "editor.cursorWidth" => v
                    .parse::<u64>()
                    .map(|n| json!(n))
                    .unwrap_or_else(|_| json!(v)),
                _ => json!(v),
            };
            root.insert(k.clone(), value);
        }
        root.insert(
            "editor.minimap.enabled".into(),
            serde_json::json!(self.minimap_enabled),
        );
        root.insert(
            "editor.inlayHints.enabled".into(),
            serde_json::json!(self.str_setting(
                "editor.inlayHints.enabled",
                if self.inlay_hints_enabled {
                    "on"
                } else {
                    "off"
                }
            )),
        );
        let ln_mode = self.str_setting(
            "editor.lineNumbers",
            if self.line_numbers_enabled {
                "on"
            } else {
                "off"
            },
        );
        root.insert("editor.lineNumbers".into(), serde_json::json!(ln_mode));
        root.insert(
            "files.autoSave".into(),
            serde_json::json!(self.auto_save_mode),
        );
        root.insert(
            "files.autoSaveDelay".into(),
            serde_json::json!(self.auto_save_delay),
        );
        root.insert(
            "editor.formatOnSave".into(),
            serde_json::json!(self.format_on_save),
        );
        root.insert("editor.tabSize".into(), serde_json::json!(self.tab_size));
        root.insert(
            "editor.insertSpaces".into(),
            serde_json::json!(self.insert_spaces),
        );
        root.insert(
            "editor.renderWhitespace".into(),
            serde_json::json!(if self.render_whitespace {
                "all"
            } else {
                "none"
            }),
        );
        root.insert(
            "editor.wordWrap".into(),
            serde_json::json!(if self.word_wrap { "on" } else { "off" }),
        );
        root.insert(
            "editor.fontSize".into(),
            serde_json::json!(self.editor_font_size),
        );
        root.insert(
            "editor.lineHeight".into(),
            serde_json::json!(self.editor_line_height),
        );
        root.insert(
            "editor.fontFamily".into(),
            serde_json::json!(self.editor_font_family),
        );
        root.insert(
            "editor.fontWeight".into(),
            serde_json::json!(self.editor_font_weight),
        );
        root.insert(
            "workbench.colorTheme".into(),
            self.setting_value("workbench.colorTheme")
                .cloned()
                .unwrap_or_else(|| serde_json::json!("Dark 2026")),
        );
        root.insert(
            "window.zoomLevel".into(),
            serde_json::json!(self.zoom_level),
        );
        root.insert(
            "extensions.installed".into(),
            serde_json::json!(self.extension_installed),
        );
        root
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_line_height_tracks_font_size_and_fractional_multipliers() {
        #[cfg(not(target_os = "macos"))]
        assert_eq!(calculated_height(14., 0.), 19.);
        assert_eq!(calculated_height(20., 1.5), 30.);
        assert_eq!(calculated_height(20., 22.), 22.);
    }
    #[test]
    fn preserves_comments_trailing_commas_unknown_objects_bom_and_urls() {
        let raw = "\u{feff}{\r\n  // keep this\r\n  \"custom\": {\"url\": \"https://example.com/a\",},\r\n  \"editor.tabSize\": 4, /* keep too */\r\n}\r\n";
        let edits = Settings::from_iter([("editor.tabSize".into(), json!(2))]);
        let out = patch_document(raw, &edits, &[]).unwrap();
        assert_eq!(out, raw.replace(": 4,", ": 2,"));
    }
    #[test]
    fn new_keys_keep_their_types_and_neighbors() {
        let edits = Settings::from_iter([
            ("test".into(), json!([false,"a",1,{"key":"value"}])),
            ("fontSize".into(), json!(16)),
        ]);
        let out = patch_document("{\"other\":true}", &edits, &[]).unwrap();
        let parsed = parse_document(&out).unwrap().to_serde_value().unwrap();
        assert_eq!(parsed["test"], edits["test"]);
        assert_eq!(parsed["other"], true);
        assert_eq!(parsed["fontSize"], 16);
        let out = patch_document(&out, &Settings::new(), &["fontSize"]).unwrap();
        assert!(!out.contains("fontSize"));
    }
    #[test]
    fn invalid_settings_are_not_replaced() {
        for raw in ["[1]", "null", "\"x\"", "{\"bad\":"] {
            assert!(patch_document(raw, &Settings::new(), &[]).is_err());
        }
    }
    #[test]
    fn toggling_welcome_leaves_workspace_values_out_of_user_settings() {
        let before = Settings::from_iter([
            ("editor.tabSize".into(), json!(8)),
            ("workbench.colorTheme".into(), json!("Dark 2026")),
        ]);
        let mut after = before.clone();
        after.insert("workbench.startupEditor".into(), json!("none"));
        let edits = changes(&before, &after);
        assert_eq!(edits.len(), 1);
        let user = patch_document("{\"editor.tabSize\":2}", &edits, &[]).unwrap();
        let parsed = parse_document(&user).unwrap().to_serde_value().unwrap();
        assert_eq!(parsed["editor.tabSize"], 2);
        assert_eq!(parsed["workbench.startupEditor"], "none");
        assert!(parsed.get("workbench.colorTheme").is_none());
    }
    #[test]
    fn restricted_settings_cannot_enable_executable_integrations() {
        for key in [
            "extensions.installed",
            "editor.formatOnSave",
            "files.autoSave",
            "git.autofetch",
            "terminal.integrated.defaultProfile.linux",
            "security.workspace.trust.enabled",
        ] {
            assert!(!allowed_folder_key(key, false));
        }
        assert!(allowed_folder_key("editor.tabSize", false));
        assert!(allowed_folder_key("editor.formatOnSave", true));
        assert!(!allowed_folder_key("extensions.installed", true));
    }

    #[test]
    fn workspace_settings_stay_nested_and_keep_the_project_intact() {
        let doc = "{\n // Keep my folders\n \"folders\": [{\"path\":\".\"}],\n \"tasks\": {},\n}\n";
        let edits = Settings::from_iter([("editor.tabSize".to_string(), json!(6))]);
        let edited = patch_scope(doc, &edits, &[], true).unwrap();
        assert!(edited.contains("// Keep my folders"));
        let parsed = parse_document(&edited).unwrap().to_serde_value().unwrap();
        assert_eq!(parsed["settings"]["editor.tabSize"], 6);
        assert_eq!(parsed["folders"][0]["path"], ".");
        assert!(parsed.get("editor.tabSize").is_none());
        let removed = patch_scope(&edited, &Settings::new(), &["editor.tabSize"], true).unwrap();
        assert!(!removed.contains("editor.tabSize"));
        assert!(removed.contains("tasks"));
        assert!(patch_scope(r#"{"settings":[]}"#, &edits, &[], true).is_err());
    }
}
