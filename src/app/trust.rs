//! Workspace trust belongs to this local profile, never to the opened folder.
//! A saved workspace is re-evaluated if its set of roots changes.
use super::*;
use serde::{Deserialize, Serialize};

mod view;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Grant {
    Folder(PathBuf),
    Workspace {
        document: Option<PathBuf>,
        roots: Vec<PathBuf>,
    },
}
impl Grant {
    fn for_scope(scope: &workspace::Scope) -> Option<Self> {
        if scope.is_empty() {
            return None;
        }
        if !scope.multi() {
            return Some(Self::Folder(scope.main_path()));
        }
        let mut roots: Vec<_> = scope.folders.iter().map(|f| f.path.clone()).collect();
        roots.sort();
        Some(Self::Workspace {
            document: scope.document.clone(),
            roots,
        })
    }
    fn label(&self) -> String {
        match self {
            Self::Folder(folder) => folder.display().to_string(),
            Self::Workspace { document, roots } => document
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| {
                    roots
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                }),
        }
    }
}
#[derive(Default, Serialize, Deserialize, Debug)]
struct Profile {
    #[serde(default)]
    grants: Vec<Grant>,
}
impl Profile {
    fn allows(&self, scope: &workspace::Scope) -> bool {
        let Some(id) = Grant::for_scope(scope) else {
            return false;
        };
        self.grants.contains(&id)
            || scope.folders.iter().all(|root| {
                self.grants
                    .iter()
                    .any(|g| matches!(g,Grant::Folder(parent) if root.path.starts_with(parent)))
            })
    }

    fn path() -> Result<PathBuf, String> {
        config_dir()
            .map(|dir| dir.join("workspaceTrust.json"))
            .ok_or("Profile directory unavailable.".to_owned())
    }
    fn read() -> Result<Self, String> {
        let path = Self::path()?;
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn update(grant: Grant, enabled: bool) -> Result<Self, String> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| {
            "Workspace trust is being changed in another window. Please retry.".to_owned()
        })?;
        let mut current = Self::read()?;
        current.grants.retain(|g| g != &grant);
        if enabled {
            current.grants.push(grant);
        }
        let data = serde_json::to_vec_pretty(&current).map_err(|e| e.to_string())?;
        crate::storage::write_private(&path, &data).map_err(|e| e.to_string())?;
        Ok(current)
    }
}

#[derive(Default)]
pub(super) struct State {
    profile: Profile,
    pub(super) managed: bool,
    scroll: f32,
    selection: usize,
    prompt_new: bool,
    error: String,
    pub(super) terminal: bool,
}

pub(super) fn terminal_directory(scope: &workspace::Scope) -> PathBuf {
    if scope.is_empty() {
        std::env::home_dir()
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    } else {
        scope.main_path()
    }
}

impl VSCodeClone {
    pub(super) fn restore_trust(&mut self) {
        let legacy = !self.trust.managed && self.workspace_trusted;
        match Profile::read() {
            Ok(profile) => {
                let allowed = profile.allows(&self.scope);
                self.workspace_trusted = legacy || allowed;
                self.trust.managed |= allowed;
                self.trust.profile = profile;
            }
            Err(message) => {
                self.trust.error = message;
                self.workspace_trusted = false;
            }
        }
        if self.workspace_trusted {
            self.info_visible = false;
        }
        if !self.workspace_trusted && !self.scope.is_empty() && self.bottom_tab == 3 {
            // Restoring a window must never launch a process on its own in
            // restricted mode or keep re-prompting after cancellation.
            self.panel_visible = false;
        }
    }
    // A second window can revoke this grant. Stop local services even if
    // the trust database has been deleted or can no longer be parsed.
    pub(super) fn refresh_trust(&mut self) {
        if !self.trust.managed && self.trust.profile.grants.is_empty() {
            return;
        }
        let profile = Profile::read().unwrap_or_default();
        let revoked = self.trust.managed && self.workspace_trusted && !profile.allows(&self.scope);
        self.trust.profile = profile;
        if revoked {
            self.set_workspace_trust(false);
            self.notify("Workspace trust was removed. Restricted Mode is active.");
        }
    }

    pub(super) fn dock_trust(&mut self) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.trust_ui) {
            self.active_tab = index;
        } else {
            self.tabs.push(EditorTab::trust());
            self.active_tab = self.tabs.len() - 1;
        }
    }
    fn change_grant(&mut self, grant: Grant, enabled: bool) -> bool {
        let profile = match Profile::update(grant, enabled) {
            Ok(profile) => profile,
            Err(e) => {
                self.trust.error = format!("Could not save workspace trust. {e}");
                return false;
            }
        };
        self.trust.error.clear();
        let trusted = profile.allows(&self.scope);
        self.trust.profile = profile;
        self.trust.managed = true;
        self.set_workspace_trust(trusted);
        true
    }
    fn set_workspace_trust(&mut self, enabled: bool) {
        let changed = self.workspace_trusted != enabled;
        self.workspace_trusted = enabled;
        self.info_visible = !enabled;
        if changed {
            self.git_status_dirty = enabled;
            self.load_user_settings();
            if enabled {
                self.activate_workspace_services();
            } else {
                self.stop_debugging();
                self.extension_host.shutdown();
                self.lsp = None;
                self.lsp_startup = None;
                self.lsp_language = None;
                self.lsp_startup_language = None;
                self.lsp_suspended.clear();
                self.lsp_versions.clear();
                self.clear_lsp_session_state();
                self.stop_terminals();
                if self.bottom_tab == 3 {
                    self.panel_visible = false;
                }
            }
        }
        self.save_workspace_state();
    }
    fn trust_current(&mut self) -> bool {
        if let Some(grant) = Grant::for_scope(&self.scope) {
            self.change_grant(grant, true)
        } else {
            self.set_workspace_trust(true);
            true
        }
    }
    /// Only an explicitly selected action can start a process in a folder
    /// that has not yet been trusted. Never replay queued keys or commands.
    pub(super) fn terminal_permitted(&mut self) -> bool {
        if self.workspace_trusted || self.scope.is_empty() {
            return true;
        }
        if !self.trust.terminal {
            self.trust.terminal = true;
            self.trust.prompt_new = true;
            self.trust.selection = 2;
            self.trust_dialog_open = true;
            self.terminal_focused = false;
        }
        false
    }
    fn resolve_terminal_permission(&mut self, choice: usize) {
        if choice == 2 && !self.trust_current() {
            return;
        }
        self.trust.terminal = false;
        self.trust_dialog_open = false;
        if choice == 2 {
            self.panel_visible = true;
            self.bottom_tab = 3;
            self.terminal_explicitly_closed = false;
            self.terminal_focused = true;
            self.ensure_terminal();
        } else {
            self.panel_visible = false;
            self.terminal_focused = false;
            self.terminal_explicitly_closed = true;
            self.terminal_shell = default_terminal_shell();
            self.terminal_cwd = terminal_directory(&self.scope);
            self.editor_focus_request = true;
            if choice == 0 {
                self.open_trust_editor();
            }
        }
    }
    pub(super) fn stop_terminals(&mut self) {
        if let Some(child) = &mut self.terminal_child {
            let _ = child.kill();
        }
        for terminal in self.terminal_sessions.iter_mut().flatten() {
            if let Some(child) = &mut terminal.child {
                let _ = child.kill();
            }
        }
        self.terminal_sessions.clear();
        self.active_terminal = 0;
        self.terminal_explicitly_closed = true;
        self.terminal_focused = false;
        self.terminal_split = false;
        self.clear_active_terminal_state();
    }
}

impl EditorTab {
    pub(super) fn trust() -> Self {
        Self {
            title: "Workspace Trust".to_owned(),
            trust_ui: true,
            ..Self::settings()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grants_cover_children_but_never_siblings_or_new_roots() {
        let dir = tempfile::tempdir().unwrap();
        let scope = |names: &[&str]| {
            let mut scope = workspace::Scope::default();
            for name in names {
                let path = dir.path().join(name);
                fs::create_dir_all(&path).unwrap();
                scope.add(&path, None).unwrap();
            }
            scope
        };
        let mut profile = Profile::default();
        profile
            .grants
            .push(Grant::for_scope(&scope(&["app"])).unwrap());
        assert!(profile.allows(&scope(&["app/src"])));
        assert!(!profile.allows(&scope(&["application"])));
        assert!(!profile.allows(&scope(&["app", "other"])));
        let multi = Grant::for_scope(&scope(&["app", "lib"])).unwrap();
        profile.grants.push(multi);
        assert!(profile.allows(&scope(&["lib", "app"])));
        assert!(!profile.allows(&scope(&["lib"])));
        assert!(!profile.allows(&scope(&["lib", "app", "unrelated"])));
        assert!(!profile.allows(&scope(&[])));
    }
}
