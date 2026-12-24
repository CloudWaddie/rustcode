//! Extensions workbench. The list and the editor refer to the same package
//! identities. Network and archive operations never run in an egui frame.
use super::*;
use crate::extensions::{self, install, registry};
use serde_json::Value;
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::{Duration, Instant};
/// ids shared by the command palette, shortcuts and extensions menus.
#[rustfmt::skip]
pub(super) const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("workbench.extensions.action.installExtensions", "Extensions: Install Extensions", "ext-install", ""),
    ("workbench.extensions.action.installVSIX", "Extensions: Install from VSIX...", "ext-vsix", ""),
    ("workbench.extensions.action.installedExtensions", "Extensions: Show Installed Extensions", "@installed", ""),
    ("workbench.extensions.action.showDisabledExtensions", "Extensions: Show Disabled Extensions", "@disabled", ""),
    ("workbench.extensions.action.showEnabledExtensions", "Extensions: Show Enabled Extensions", "@enabled", ""),
    ("workbench.extensions.action.listBuiltInExtensions", "Extensions: Show Built-in Extensions", "@builtin", ""),
    ("workbench.extensions.action.showPopularExtensions", "Extensions: Show Popular Extensions", "@popular", ""),
    ("workbench.extensions.action.recentlyPublishedExtensions", "Extensions: Show Recently Published Extensions", "@recentlyPublished", ""),
    ("workbench.extensions.action.showRecommendedExtensions", "Extensions: Show Recommended Extensions", "@recommended", ""),
    ("workbench.extensions.action.listWorkspaceUnsupportedExtensions", "Extensions: Show Workspace Unsupported Extensions", "@workspaceUnsupported", ""),
    ("workbench.extensions.action.extensionUpdates", "Extensions: Show Extension Updates", "ext-updates", ""),
    ("workbench.extensions.action.checkForUpdates", "Extensions: Check for Extension Updates", "ext-check", ""),
    ("workbench.extensions.action.enableAll", "Extensions: Enable All Extensions", "ext-all-on", ""),
    ("workbench.extensions.action.disableAll", "Extensions: Disable All Installed Extensions", "ext-all-off", ""),
    ("workbench.extensions.action.enableAllWorkspace", "Extensions: Enable All Extensions for this Workspace", "ext-workspace-on", ""),
    ("workbench.extensions.action.disableAllWorkspace", "Extensions: Disable All Installed Extensions for this Workspace", "ext-workspace-off", ""),
    ("workbench.extensions.action.clearExtensionsSearchResults", "Extensions: Clear Extensions Search Results", "ext-clear", ""),
    ("workbench.action.showRuntimeExtensions", "Developer: Show Running Extensions", "@running", ""),
];

mod actions;
mod detail;
mod features;
mod icons_cache;
mod model;
mod query;
mod view;
use actions::{Menu, Prompt};
pub(super) use detail::Editor;
use model::{Card, Entry, Source};
use query::{Batch, Query};

fn field_id() -> egui::Id {
    egui::Id::unique("extensions-search")
}
fn list_id() -> egui::Id {
    egui::Id::unique("extensions-list")
}

type Reply<T> = Receiver<Result<T, String>>;
fn task<T: Send + 'static>(
    ctx: &egui::Context,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Reply<T> {
    let (sender, receiver) = mpsc::channel();
    let context = ctx.clone();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .unwrap_or_else(|_| Err("Extension operation failed.".into()));
        let _ = sender.send(result);
        context.request_repaint();
    });
    receiver
}

fn receive<T>(rx: &Reply<T>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(value) => Some(value),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("Extension worker stopped.".into())),
    }
}

#[derive(Default)]
pub(super) struct State {
    pub workspace: HashMap<String, bool>,
    pub auto: HashSet<String>,
    initialized: bool,
    pub contributions: Option<(u64, bool)>,
    local: Vec<Card>,
    builtin: Vec<Card>,
    remote: Vec<Card>,
    suggestions: Vec<String>,
    suggested: usize,
    selected: Option<String>,
    rows: Vec<Card>,
    last_input: String,
    query: Query,
    total: usize,
    more: bool,
    next: Option<(Instant, Batch)>,
    search: Option<Reply<(Vec<Card>, usize)>>,
    current: Arc<()>,
    message: Option<String>,
    hidden: HashSet<String>,
    offset: f32,
    reveal: bool,
    focus: bool,
    input: Option<Rect>,
    menu: Option<(Pos2, Menu)>,
    prompt: Option<Prompt>,
    icons: icons_cache::Cache,
    pending: Vec<(String, Reply<actions::Done>)>,
    updates: HashMap<String, Card>,
    checking: Option<Reply<Vec<Card>>>,
    recommended: Vec<String>,
    last_check: Option<Instant>,
    modified: Option<std::time::SystemTime>,
    detail: HashMap<String, Arc<detail::Info>>,
    documents: HashMap<String, Reply<detail::Info>>,
}

impl State {
    pub fn modal(&self) -> bool {
        self.menu.is_some() || self.prompt.is_some()
    }
    fn busy(&self, id: &str) -> bool {
        self.pending.iter().any(|(key, _)| key == id)
    }
    fn installed(&self, id: &str) -> Option<&Card> {
        self.local.iter().find(|item| item.id == id)
    }
    fn submit(&mut self, ctx: &egui::Context, input: &str, immediate: bool) {
        self.offset = 0.;
        self.rows.clear();
        self.selected = None;
        self.message = None;
        self.search = None;
        self.current = Arc::new(());
        self.next = None;
        self.remote.clear();
        self.total = 0;
        self.more = false;
        self.last_input = input.to_string();
        let q = Query::parse(input);
        let ids = if matches!(q.scope.as_str(), "@recommended" | "@workspace") {
            &self.recommended
        } else {
            &q.ids
        };
        let exact: Vec<_> = ids
            .iter()
            .filter(|id| self.installed(id).is_none() && !self.builtin.iter().any(|b| b.id == **id))
            .cloned()
            .collect();
        if !exact.is_empty() || q.online(!self.local.is_empty()).is_some() {
            let delay = if immediate {
                Duration::ZERO
            } else {
                Duration::from_millis(320)
            };
            self.next = Some((
                Instant::now() + delay,
                Batch {
                    request: q.online(!self.local.is_empty()).unwrap_or_default(),
                    exact,
                },
            ));
            ctx.request_repaint_after(delay);
        }
        self.query = q;
    }
    fn fetch(&mut self, ctx: &egui::Context, batch: Batch) {
        let active = Arc::downgrade(&self.current);
        self.search = Some(task(ctx, move || batch.run(active)));
    }
    fn start_more(&mut self, ctx: &egui::Context) {
        if self.more
            && self.search.is_none()
            && self.message.is_none()
            && let Some(mut request) = self.query.online(!self.local.is_empty())
        {
            request.offset = self.remote.len();
            self.fetch(
                ctx,
                Batch {
                    request,
                    exact: Vec::new(),
                },
            );
        }
    }
    fn poll_search(&mut self, ctx: &egui::Context) {
        if let Some((deadline, _)) = &self.next {
            if Instant::now() >= *deadline {
                let (_, batch) = self.next.take().unwrap();
                self.fetch(ctx, batch);
            } else {
                ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            }
        }
        if let Some(result) = self.search.as_ref().and_then(receive) {
            self.search = None;
            match result {
                Ok((data, total)) => {
                    let before = self.remote.len();
                    let mut seen: HashSet<_> = self.remote.iter().map(|c| c.id.clone()).collect();
                    self.remote
                        .extend(data.into_iter().filter(|item| seen.insert(item.id.clone())));
                    self.total = total;
                    self.more = self.remote.len() > before && self.remote.len() < total;
                    self.message = None;
                }
                Err(message) => {
                    self.message = Some(message);
                    self.more = false;
                }
            }
        }
    }
}

impl VSCodeClone {
    pub(super) fn focus_extensions(&mut self) {
        self.activity = Activity::Extensions;
        self.sidebar_visible = true;
        self.gallery.focus = true;
        self.gallery.menu = None;
        self.gallery.suggestions.clear();
        self.editor_focused = false;
        self.editor_focus_request = false;
        self.explorer.focused = false;
        self.terminal_focused = false;
    }
    pub(super) fn extension_enabled(&self, id: &str) -> bool {
        !crate::cli::config().disable_extensions
            && !crate::cli::config()
                .disabled
                .iter()
                .any(|disabled| disabled == id)
            && self
                .gallery
                .workspace
                .get(id)
                .or_else(|| self.extension_installed.get(id))
                .copied()
                .unwrap_or(true)
    }

    fn recommended_extensions(&self) -> Vec<String> {
        let mut result = Vec::new();
        for folder in &self.scope.folders {
            let path = folder.path.join(".vscode/extensions.json");
            if let Some(text) = extensions::read_small(&path, 1024 * 1024)
                && let Ok(value) = preferences::parse_document(&text)
                && let Some(json) = value.to_serde_value()
            {
                result.extend(extensions::strings(&json["recommendations"]));
            }
        }
        let mut seen = HashSet::new();
        result
            .into_iter()
            .map(|id| id.to_ascii_lowercase())
            .filter(|id| extensions::valid_id(id) && seen.insert(id.clone()))
            .collect()
    }

    pub(super) fn watch_extensions(&mut self) {
        self.gallery.modified =
            extensions::directory().and_then(|d| fs::metadata(d).ok()?.modified().ok());
        self.gallery.last_check = Some(Instant::now());
    }

    fn refresh_extensions(&mut self, ctx: &egui::Context, reload: bool) {
        if reload {
            let old = self.extension_host.infos.clone();
            self.extension_host.refresh();
            for prior in old {
                if !self.extension_host.infos.iter().any(|item| {
                    item.id == prior.id
                        && item.root == prior.root
                        && item.executable == prior.executable
                }) {
                    self.drop_extension_contributions(&prior.id);
                }
            }
            self.configure_extension_host();
            self.activate_workspace_services();
            self.gallery.icons = Default::default();
            self.gallery.documents.clear();
            self.gallery.detail.clear();
        }
        self.watch_extensions();
        if !self.gallery.initialized
            && (!self.sidebar_visible || self.activity != Activity::Extensions)
        {
            return;
        }
        self.gallery.initialized = true;
        self.gallery.local = self
            .extension_host
            .catalog
            .iter()
            .map(Entry::local)
            .collect();
        self.gallery
            .local
            .sort_by_cached_key(|item| item.title.to_lowercase());
        self.gallery.builtin = model::builtins();
        self.gallery.recommended = self.recommended_extensions();
        if self.sidebar_visible && self.activity == Activity::Extensions {
            self.gallery.submit(ctx, &self.extensions_query, true);
        } else {
            self.gallery.last_input = "\0".into();
        }
    }

    pub(super) fn poll_gallery(&mut self, ctx: &egui::Context) {
        let visible = self.sidebar_visible && self.activity == Activity::Extensions;
        if self.gallery.pending.is_empty()
            && self.gallery.last_check.is_none_or(|t| {
                visible && !self.gallery.initialized || t.elapsed() >= Duration::from_secs(2)
            })
        {
            self.gallery.last_check = Some(Instant::now());
            let modified =
                extensions::directory().and_then(|d| fs::metadata(d).ok()?.modified().ok());
            if modified != self.gallery.modified {
                self.refresh_extensions(ctx, true);
            }
        }
        if visible && !self.gallery.initialized {
            self.refresh_extensions(ctx, false);
        }
        if visible && self.extensions_query != self.gallery.last_input {
            self.gallery.submit(ctx, &self.extensions_query, true);
        }
        self.gallery.poll_search(ctx);
        self.poll_package_work(ctx);
        self.poll_extension_documents();
    }
}
