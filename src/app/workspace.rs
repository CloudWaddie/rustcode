//! The full set of opened folders determines trust, watcher roots, settings
//! and hot-exit state. Loose files never grant access to their siblings.
use super::*;
use crate::cli::Request;
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Folder {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Scope {
    pub folders: Vec<Folder>,
    pub document: Option<PathBuf>,
    loose_files: Vec<PathBuf>,
}

impl Scope {
    pub(super) fn add(&mut self, path: &Path, name: Option<&str>) -> Result<(), String> {
        let root = path
            .canonicalize()
            .map_err(|e| format!("Cannot open {}. {e}", path.display()))?;
        if !root.is_dir() {
            return Err(format!("{} is not a directory.", root.display()));
        }
        if self.folders.iter().any(|f| f.path == root) {
            return Ok(());
        }
        let name = name
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                root.file_name()
                    .unwrap_or_else(|| root.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            });
        self.folders.push(Folder { path: root, name });
        Ok(())
    }

    pub(super) fn open(request: &Request) -> Result<Self, String> {
        let mut scope = Self::default();
        if let Some(path) = &request.workspace_file {
            let path = path.canonicalize().map_err(|e| e.to_string())?;
            let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let data = preferences::parse_document(&raw)?
                .to_serde_value()
                .ok_or("Empty workspace file.")?;
            let entries = data["folders"]
                .as_array()
                .ok_or("The workspace needs a folders array.")?;
            let base = path.parent().ok_or("Missing workspace directory.")?;
            for item in entries {
                let name = item.get("name").and_then(Value::as_str);
                let sub = item["path"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Only local workspace folders are supported.")?;
                scope.add(&base.join(sub), name)?;
            }
            scope.document = Some(path);
        }
        for folder in &request.folders {
            scope.add(folder, None)?;
        }
        if scope.is_empty() {
            scope.loose_files = request
                .files
                .iter()
                .map(|f| f.path.clone())
                .chain(request.diff.iter().flatten().cloned())
                .collect();
        }
        Ok(scope)
    }
    pub(super) fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }
    pub(super) fn multi(&self) -> bool {
        self.folders.len() > 1 || self.document.is_some()
    }
    pub(super) fn root(&self, path: &Path) -> Option<&Path> {
        self.folders
            .iter()
            .map(|f| f.path.as_path())
            .filter(|p| path.starts_with(p))
            .max_by_key(|p| p.components().count())
    }
    pub(super) fn relative<'a>(&self, path: &'a Path) -> &'a Path {
        self.root(path)
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
    }
    pub(super) fn label_path(&self, path: &Path) -> PathBuf {
        let Some(root) = self.root(path) else {
            return path.into();
        };
        let relative = self.relative(path);
        if self.multi()
            && let Some(folder) = self.folders.iter().find(|f| f.path == root)
        {
            Path::new(&folder.name).join(relative)
        } else {
            relative.to_owned()
        }
    }
    // A file operation must never move or remove a workspace root, including
    // a nested root or a parent of one of the other workspace folders.
    pub(super) fn mutable_entry(&self, path: &Path) -> bool {
        self.root(path).is_some() && !self.folders.iter().any(|f| f.path.starts_with(path))
    }
    pub(super) fn main_path(&self) -> PathBuf {
        // Use an unpopulated, per-user location for APIs that require a
        // path even when no folder is open. Never scan the current directory.
        self.folders
            .first()
            .map(|f| f.path.clone())
            .unwrap_or_else(|| {
                config_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("empty-window")
            })
    }
    pub(super) fn name(&self) -> String {
        if self.multi() {
            let name = self
                .document
                .as_deref()
                .and_then(Path::file_stem)
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled");
            format!("{name} (Workspace)")
        } else {
            self.folders
                .first()
                .map(|f| f.name.clone())
                .unwrap_or_default()
        }
    }
    pub(super) fn id(&self) -> u64 {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        // Keep the legacy state-file key for ordinary single-folder sessions.
        if !self.multi() && !self.is_empty() {
            self.folders[0].path.to_string_lossy().hash(&mut hash);
        } else {
            "rust-code/workspace/v2".hash(&mut hash);
            self.document.hash(&mut hash);
            for root in &self.folders {
                root.path.hash(&mut hash);
            }
            self.loose_files.hash(&mut hash);
        }
        hash.finish()
    }
    pub(super) fn recent_path(&self) -> Option<&Path> {
        self.document.as_deref().or_else(|| {
            if self.multi() {
                None
            } else {
                self.folders.first().map(|f| f.path.as_path())
            }
        })
    }
    pub(super) fn read_tree(&self, patterns: &[&str], sort: &str) -> Vec<FileNode> {
        let mut tree = vec![];
        for folder in &self.folders {
            let children = FileNode::read_with_options(&folder.path, patterns, sort);
            if !self.multi() {
                return children;
            }
            tree.push(FileNode {
                path: folder.path.clone(),
                name: folder.name.clone(),
                is_dir: true,
                children,
            });
        }
        tree
    }
    fn as_json(&self, base: &Path) -> Value {
        let folders = self
            .folders
            .iter()
            .map(|folder| {
                let rel = folder.path.strip_prefix(base).unwrap_or(&folder.path);
                let mut entry =
                    json!({"path":if rel.as_os_str().is_empty(){Path::new(".")}else{rel}});
                if folder.path.file_name().and_then(|n| n.to_str()) != Some(&folder.name) {
                    entry["name"] = json!(folder.name);
                }
                entry
            })
            .collect::<Vec<_>>();
        json!(folders)
    }
}

#[derive(Default)]
pub(super) struct Window {
    server: Option<crate::instance::Server>,
    waiters: Vec<(WaitFor, crate::instance::Reply)>,
    initial: Option<WaitFor>,
}

enum WaitFor {
    Workspace(u64),
    Files(Vec<PathBuf>),
    Compare(u64),
}
impl WaitFor {
    fn new(app: &VSCodeClone, request: &Request) -> Self {
        if request.diff.is_some()
            && let Some(tab) = app.tabs.get(app.active_tab)
        {
            Self::Compare(tab.view_id)
        } else if !request.files.is_empty() {
            Self::Files(request.files.iter().map(|f| f.path.clone()).collect())
        } else {
            Self::Workspace(app.scope.id())
        }
    }
    fn pending(&self, app: &VSCodeClone) -> bool {
        let mut tabs = app.tabs.iter().chain(&app.right_tabs);
        match self {
            Self::Workspace(id) => *id == app.scope.id(),
            Self::Files(paths) => tabs.any(|t| {
                t.diff_original.is_none() && t.path.as_ref().is_some_and(|p| paths.contains(p))
            }),
            Self::Compare(view) => tabs.any(|t| t.view_id == *view),
        }
    }
}

impl VSCodeClone {
    pub(super) fn poll_window(&mut self, ctx: &egui::Context) {
        if self
            .window
            .initial
            .as_ref()
            .is_some_and(|wait| !wait.pending(self))
        {
            self.window.initial = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if !self.window.waiters.is_empty() {
            let mut pending = std::mem::take(&mut self.window.waiters);
            pending.retain(|(wait, _)| wait.pending(self));
            self.window.waiters = pending;
        }
        let Some(server) = self.window.server.as_mut() else {
            return;
        };
        let Some((request, receipt)) =
            server.next(ctx.input(|i| i.viewport().focused.unwrap_or(false)))
        else {
            return;
        };
        let result = if request.has_workspace() {
            self.switch_request(&request)
        } else {
            self.open_request_files(&request)
        };
        match result {
            Ok(()) => {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                receipt.respond(Ok(()));
                if request.wait {
                    self.window
                        .waiters
                        .push((WaitFor::new(self, &request), receipt));
                }
            }
            Err(error) => {
                receipt.respond(Err(&error));
                self.notify(error);
            }
        }
    }

    pub(crate) fn launch(request: Request) -> Result<Self, String> {
        let scope = Scope::open(&request)?;
        let mut app = Self::new(scope);
        app.open_request_files(&request)?;
        app.window.server = crate::instance::Server::start();
        if request.wait && request.has_editors() {
            app.window.initial = Some(WaitFor::new(&app, &request));
        }
        Ok(app)
    }

    fn open_request_files(&mut self, request: &Request) -> Result<(), String> {
        if !request.has_editors() {
            return Ok(());
        }
        if self.settings.is_open() {
            self.close_preferences();
        }
        self.command_palette = false;
        self.open_menu = None;
        self.explorer.focused = false;
        let right = self.editor_split && self.focused_editor_group == 1 && request.diff.is_none();
        if right {
            self.swap_editor_groups();
        }
        let mut first = None;
        for file in &request.files {
            self.open_here(file.path.clone(), false);
            if let Some((line, column)) = file.at {
                self.goto_address(picker::Address::new(line, column));
            }
            first.get_or_insert(self.active_tab);
        }
        if let Some(index) = first {
            self.select_tab(index);
            self.editor_cursor_restore = true;
        }
        if right {
            self.swap_editor_groups();
        }
        if let Some([left, right]) = &request.diff {
            self.focused_editor_group = 0;
            self.compare_files(left, right, None)?;
        }
        Ok(())
    }
    pub(super) fn compare_files(
        &mut self,
        left: &Path,
        right: &Path,
        title: Option<String>,
    ) -> Result<(), String> {
        let load = |path: &Path| -> Result<String, String> {
            let bytes =
                fs::read(path).map_err(|e| format!("Cannot read {}. {e}", path.display()))?;
            decode_file_text(&bytes)
                .map(|(s, _)| s.replace("\r\n", "\n"))
                .ok_or_else(|| format!("Cannot compare {} as text.", path.display()))
        };
        let original = load(left)?;
        let current = load(right)?;
        let name = |path: &Path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let mut tab = EditorTab::untitled(0);
        tab.title = title.unwrap_or_else(|| format!("{} ↔ {}", name(left), name(right)));
        tab.path = Some(right.to_owned());
        tab.diff_original = Some(original);
        tab.content = current;
        tab.saved.clone_from(&tab.content);
        tab.read_only = true;
        tab.preview = false;
        if self.tabs.len() == 1 && self.tabs[0].welcome && !self.tabs[0].pinned {
            self.tabs.clear();
        }
        self.tabs.push(tab);
        self.select_tab(self.tabs.len() - 1);
        Ok(())
    }

    pub(super) fn queue_workspace(&mut self, path: PathBuf) {
        self.pending_workspace = Some(path);
    }
    pub(super) fn switch_pending(&mut self) {
        if let Some(request) = self.pending_request.take() {
            if let Err(error) = self.switch_request(&request) {
                self.notify(error);
            }
            return;
        }
        let Some(path) = self.pending_workspace.take() else {
            return;
        };
        let mut request = Request::default();
        if path.is_dir() {
            request.folders.push(path);
        } else if !path.as_os_str().is_empty() {
            request.workspace_file = Some(path);
        }
        if let Err(error) = self.switch_request(&request) {
            self.notify(error);
        }
    }

    pub(super) fn switch_request(&mut self, request: &Request) -> Result<(), String> {
        let mut next = Scope::open(request)?;
        if request.add {
            let mut merged = self.scope.clone();
            for f in next.folders {
                merged.add(&f.path, None)?;
            }
            if merged.folders == self.scope.folders {
                return Ok(());
            }
            merged.loose_files.clear();
            // Adding roots to a saved workspace creates a separate untitled
            // workspace until the user explicitly saves it.
            merged.document = None;
            next = merged;
        }
        if self.scope.id() == next.id() {
            return self.open_request_files(request);
        }
        if !self.save_workspace_state()
            && self
                .tabs
                .iter()
                .chain(&self.right_tabs)
                .any(EditorTab::dirty)
        {
            return Err(
                "Save your changes before switching workspaces. Window state could not be saved."
                    .into(),
            );
        }
        let mut new = Self::new(next);
        if request.add {
            for tab in self
                .tabs
                .iter()
                .chain(&self.right_tabs)
                .filter(|t| !t.welcome)
            {
                if let Some(old) = new
                    .tabs
                    .iter_mut()
                    .chain(&mut new.right_tabs)
                    .find(|old| old.same_document(tab))
                {
                    if old.dirty() && tab.dirty() && tab.content != old.content {
                        return Err(
                            "Save conflicting editor changes before adding this folder.".into()
                        );
                    }
                    if tab.dirty() {
                        *old = tab.clone();
                    }
                } else {
                    new.tabs.push(tab.clone());
                }
            }
            if new.tabs.iter().any(|t| !t.welcome) {
                new.tabs.retain(|t| !t.welcome || t.pinned);
            }
            if let Some(current) = self.tabs.get(self.active_tab)
                && let Some(index) = new.tabs.iter().position(|t| t.same_document(current))
            {
                new.select_tab(index);
            }
        }
        new.open_request_files(request)?;
        new.window = std::mem::take(&mut self.window);
        new.clone_rx = self.clone_rx.take();
        *self = new;
        Ok(())
    }
}
impl VSCodeClone {
    pub(super) fn restricted_window(&self) -> bool {
        !self.workspace_trusted
            && (!self.scope.is_empty()
                || self
                    .tabs
                    .iter()
                    .chain(&self.right_tabs)
                    .any(|t| t.path.is_some()))
    }
    pub(super) fn add_folder_to_workspace(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            self.pending_request = Some(Request {
                add: true,
                folders: vec![folder],
                ..Default::default()
            });
        }
    }
    pub(super) fn open_workspace_file(&mut self) {
        if let Some(src) = rfd::FileDialog::new()
            .add_filter("VS Code Workspace", &["code-workspace"])
            .pick_file()
        {
            self.queue_workspace(src);
        }
    }
    pub(super) fn save_workspace_as(&mut self) {
        let name = self
            .scope
            .document
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("workspace.code-workspace");
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(name)
            .add_filter("VS Code Workspace", &["code-workspace"])
            .save_file()
        {
            let path = if path.extension().is_none_or(|e| e != "code-workspace") {
                let mut name = path.into_os_string();
                name.push(".code-workspace");
                PathBuf::from(name)
            } else {
                path
            };
            match self.write_workspace(&path) {
                Ok(()) => {
                    self.save_workspace_state();
                    let changed = self.scope.document.as_ref() != Some(&path);
                    self.scope.document = Some(path);
                    if changed {
                        self.claim_state();
                    }
                    self.load_user_settings();
                    self.expanded
                        .extend(self.scope.folders.iter().map(|f| f.path.clone()));
                    self.workspace_name = self.scope.name();
                    self.remember_workspace();
                    self.refresh_files();
                    self.save_workspace_state();
                }
                Err(error) => self.notify(format!("Cannot save workspace. {error}")),
            }
        }
    }
    fn write_workspace(&self, target: &Path) -> Result<(), String> {
        let base = target.parent().ok_or("Missing destination directory.")?;
        if self.tabs.iter().chain(&self.right_tabs).any(|t| {
            t.dirty()
                && t.path
                    .as_deref()
                    .is_some_and(|p| p == target || Some(p) == self.scope.document.as_deref())
        }) {
            return Err("Save your workspace file edits first.".into());
        }
        let source = if let Some(file) = &self.scope.document {
            fs::read_to_string(file).map_err(|e| e.to_string())?
        } else {
            "{\n    \"folders\": [],\n    \"settings\": {}\n}\n".into()
        };
        let doc = preferences::parse_document(&source)?;
        let obj = doc.object_value().ok_or("Expected a workspace object.")?;
        if self.scope.document.is_none()
            && self.scope.multi()
            && let Some(settings) = self.workspace_preferences().filter(|path| path.exists())
        {
            let text = fs::read_to_string(settings).map_err(|e| e.to_string())?;
            let values = preferences::parse_document(&text)?
                .to_serde_value()
                .filter(Value::is_object)
                .ok_or("Settings must be a JSON object.")?;
            obj.get("settings")
                .ok_or("Missing workspace settings.")?
                .set_value(preferences::as_input(&values));
        }
        let folders = preferences::as_input(&self.scope.as_json(base));
        if let Some(prop) = obj.get("folders") {
            prop.set_value(folders);
        } else {
            obj.append("folders", folders);
        }
        let mut out = doc.to_string();
        if source.starts_with('\u{feff}') {
            out.insert(0, '\u{feff}');
        }
        preferences::parse_document(&out)?;
        crate::storage::write_private(target, out.as_bytes()).map_err(|e| e.to_string())
    }
}

pub(super) fn repository(input: &str) -> Result<(url::Url, String), &'static str> {
    const INVALID: &str = "Enter an HTTPS repository URL without credentials.";
    let raw = input.trim();
    if raw.contains(['\\', '\n', '\r', '\t']) {
        return Err(INVALID);
    }
    let url = url::Url::parse(raw).map_err(|_| INVALID)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(INVALID);
    }
    let tail = url
        .path()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .ok_or(INVALID)?;
    let name = tail.strip_suffix(".git").unwrap_or(tail);
    if name.trim_matches('.').is_empty()
        || name.starts_with('-')
        || name.ends_with('.')
        || name.eq_ignore_ascii_case(".git")
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("Use a repository URL ending in a valid folder name.");
    }
    let name = name.to_owned();
    Ok((url, name))
}

impl VSCodeClone {
    pub(super) fn clone_repository(&mut self, source: &str) {
        if self.clone_rx.is_some() {
            self.notify("A repository is already being cloned.");
            return;
        }
        let (url, name) = match repository(source) {
            Ok(values) => values,
            Err(error) => {
                self.notify(error);
                return;
            }
        };
        let Some(parent) = rfd::FileDialog::new()
            .set_title("Select Repository Location")
            .pick_folder()
        else {
            return;
        };
        let dest = parent.join(&name);
        if dest.exists() || dest.is_symlink() {
            self.notify("That folder already exists. Choose another repository location.");
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = crate::quiet_command("git")
                .current_dir(parent)
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_ALLOW_PROTOCOL", "https")
                .args(["clone", "--", url.as_str()])
                .arg(&dest)
                .output()
                .map_err(|error| format!("Git clone failed. {error}"))
                .and_then(|out| {
                    if out.status.success() {
                        Ok(dest)
                    } else {
                        Err(format!(
                            "Git clone failed. {}",
                            String::from_utf8_lossy(&out.stderr)
                                .trim()
                                .chars()
                                .take(350)
                                .collect::<String>()
                        ))
                    }
                });
            let _ = tx.send(result);
        });
        self.clone_rx = Some(rx);
        self.notify(format!("Cloning {name}…"));
    }
    pub(super) fn poll_clone(&mut self) {
        let Some(rx) = self.clone_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(path)) => {
                if rfd::MessageDialog::new()
                    .set_title("Git")
                    .set_description("Would you like to open the cloned repository?")
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    == rfd::MessageDialogResult::Yes
                {
                    self.queue_workspace(path);
                }
            }
            Ok(Err(error)) => self.notify(error),
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => self.notify("Git clone was interrupted."),
        }
        self.clone_rx = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspace_identity_includes_all_canonical_folders() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let a = base.join("a");
        let b = base.join("b");
        let file = base.join("project.code-workspace");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(&file,"{\n// user comment\n\"folders\":[{\"name\":\"Client\",\"path\":\"a\"},{\"path\":\"a/.\"},],\n}").unwrap();
        let req = Request {
            workspace_file: Some(file.clone()),
            ..Default::default()
        };
        let single = Scope::open(&req).unwrap();
        assert_eq!(single.folders.len(), 1);
        assert_eq!(single.folders[0].name, "Client");
        fs::write(&file, r#"{"folders":[{"path":"a"},{"path":"b"}]}"#).unwrap();
        let multi = Scope::open(&req).unwrap();
        assert_ne!(multi.id(), single.id());
        assert_ne!(
            multi.id(),
            Scope::open(&Request {
                folders: vec![a],
                ..Default::default()
            })
            .unwrap()
            .id()
        );
        assert_eq!(multi.read_tree(&[], "default").len(), 2);
        for folder in &multi.folders {
            assert!(!multi.mutable_entry(&folder.path));
            assert!(multi.mutable_entry(&folder.path.join("test.rs")));
            assert_eq!(
                multi.label_path(&folder.path.join("test.rs")),
                Path::new(&folder.name).join("test.rs")
            );
        }
        assert_eq!(multi.name(), "project (Workspace)");
        assert_eq!(multi.as_json(&base.canonicalize().unwrap())[1]["path"], "b");
    }

    #[test]
    fn cloning_requires_a_plain_https_repository_with_a_safe_leaf() {
        let (_, name) = repository(" https://example.org/acme/project.git/ ").unwrap();
        assert_eq!(name, "project");
        for input in [
            "-x",
            "file:///repo",
            "https://example.org/",
            "https://u:p@example.org/repo",
            "https://example.org/a?q=1",
            "https://example.org/--help",
            "https://example.org/%2F",
        ] {
            assert!(repository(input).is_err(), "{input}");
        }
    }
    #[test]
    fn missing_or_malformed_workspaces_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("project.code-workspace");
        for text in [
            "{",
            r#"{"folders":[{"path":"missing"}]}"#,
            r#"{"folders":[{"uri":"untitled:x"}]}"#,
        ] {
            fs::write(&file, text).unwrap();
            assert!(
                Scope::open(&Request {
                    workspace_file: Some(file.clone()),
                    ..Default::default()
                })
                .is_err()
            );
        }
    }
}
