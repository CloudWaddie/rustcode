//! One code action query across all providers. Keep its document version,
// selection and owner until the selected edit has been resolved.
use super::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

mod view;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Owner {
    Server(String),
    Extension(String, u64),
    Editor(&'static str),
}
#[derive(Clone)]
struct Item {
    title: String,
    kind: String,
    preferred: bool,
    disabled: Option<String>,
    owner: Owner,
    data: Value,
}
fn is(kind: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || kind == prefix
        || kind
            .strip_prefix(prefix)
            .is_some_and(|s| s.starts_with('.'))
}
fn accepted(kind: &str, only: &str) -> bool {
    if only.is_empty() {
        !is(kind, "source") && !is(kind, "notebook")
    } else {
        is(kind, only)
    }
}
impl Item {
    fn new(data: &Value, owner: &Owner, only: &str) -> Option<Self> {
        let kind = data["kind"].as_str().unwrap_or("");
        if !accepted(kind, only) {
            return None;
        }
        let title = data["title"]
            .as_str()?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            return None;
        }
        let disabled = data["disabled"]
            .as_str()
            .or_else(|| data["disabled"]["reason"].as_str())
            .map(str::to_string);
        if disabled.is_some() && only.is_empty() {
            return None;
        }
        Some(Self {
            title,
            kind: kind.into(),
            preferred: data["isPreferred"] == true || data["preferred"] == true,
            disabled,
            owner: owner.clone(),
            data: data.clone(),
        })
    }
    fn editor(action: &'static str, title: &str, kind: &str) -> Self {
        Self {
            title: title.into(),
            kind: kind.into(),
            preferred: false,
            disabled: None,
            owner: Owner::Editor(action),
            data: Value::Null,
        }
    }
    fn group(&self) -> usize {
        [
            "quickfix",
            "refactor.extract",
            "refactor.inline",
            "refactor.move",
            "refactor.rewrite",
            "refactor",
            "source",
        ]
        .iter()
        .position(|prefix| is(&self.kind, prefix))
        .unwrap_or(7)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    view: u64,
    version: u64,
    selection: (usize, usize),
    reversed: bool,
    providers: usize,
    server: bool,
    problems: usize,
}

#[derive(Default)]
pub(in crate::app) struct Actions {
    snapshot: Option<Snapshot>,
    active: bool,
    pub(in crate::app) anchor: Option<Pos2>,
    only: String,
    pending: BTreeMap<(bool, u64), Owner>,
    items: Vec<Item>,
    resolve: Option<(u64, Owner)>,
    started: Option<Instant>,
    delayed: Option<(Snapshot, Instant)>,
    empty: Option<(Instant, &'static str)>,
    selected: usize,
    disabled: bool,
    scroll: f32,
    show_selection: bool,
    opening: bool,
}

impl Actions {
    pub(in crate::app) fn open(&self) -> bool {
        self.active
    }
    pub(in crate::app) fn start(&self) -> Option<usize> {
        self.snapshot.as_ref().map(|s| s.selection.0)
    }
    fn visible(&self) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.disabled || item.disabled.is_none())
            .map(|(i, _)| i)
            .collect()
    }
    fn add(&mut self, owner: Owner, values: &Value) {
        let selected = self
            .items
            .get(self.selected)
            .map(|i| (i.owner.clone(), i.title.clone()));
        for data in values.as_array().into_iter().flatten() {
            if let Some(item) = Item::new(data, &owner, &self.only)
                && !self.items.iter().any(|other| {
                    other.title == item.title
                        && other.kind == item.kind
                        && other.owner == item.owner
                })
            {
                self.items.push(item);
            }
        }
        self.items.sort_by_key(|item| {
            (
                item.group(),
                item.disabled.is_some(),
                matches!(item.owner, Owner::Editor(_)),
                !item.preferred,
            )
        });
        self.selected = selected
            .and_then(|(owner, title)| {
                self.items
                    .iter()
                    .position(|i| i.title == title && i.owner == owner)
            })
            .filter(|_| !self.opening)
            .or_else(|| self.items.iter().position(|i| i.disabled.is_none()))
            .unwrap_or(0);
    }
    pub(in crate::app) fn ready(&self) -> bool {
        !self.active
            && self.resolve.is_none()
            && self.pending.is_empty()
            && self.only.is_empty()
            && self.items.iter().any(|item| item.disabled.is_none())
    }
}

fn selection(tab: &EditorTab) -> (usize, usize) {
    let (a, b) = tab
        .selection_request
        .or(tab.viewport.selection)
        .unwrap_or_else(|| tab.primary_span(0, 0));
    (a.min(b), a.max(b))
}
fn position(text: &str, offset: usize) -> Value {
    let (line, column) = line_utf16_col_at_char(text, offset);
    json!({"line":line,"character":column})
}

impl VSCodeClone {
    fn action_snapshot(&self) -> Option<Snapshot> {
        let tab = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.text_editable())?;
        let path = tab.path.as_deref();
        let server = path.is_some_and(|p| {
            self.lsp_versions.contains_key(p)
                && self.lsp_language.as_deref() == path_lsp_language(p)
        }) && self.lsp.as_ref().is_some_and(LspClient::supports_actions);
        let providers = self.extension_code_action_providers.len();
        let problems = path.map_or(0, |p| {
            self.lsp_diagnostics.get(p).map_or(0, Vec::len)
                + self.extension_diagnostics.get(p).map_or(0, Vec::len)
                + self.task_diagnostics.get(p).map_or(0, Vec::len)
        });
        Some(Snapshot {
            view: tab.view_id,
            version: documents::fingerprint(tab.content.as_bytes()),
            selection: selection(tab),
            reversed: tab
                .selection_request
                .or(tab.viewport.selection)
                .is_some_and(|(a, b)| a > b),
            providers,
            server,
            problems,
        })
    }
    fn cancel_actions(&mut self) {
        let mut state = std::mem::take(&mut self.code_actions);
        if let Some((id, owner)) = state.resolve.take() {
            state
                .pending
                .insert((matches!(owner, Owner::Server(_)), id), owner);
        }
        for ((_, id), owner) in state.pending {
            match owner {
                Owner::Server(language) => {
                    if let Some(client) = self.server_for(&language) {
                        client.cancel(id);
                    }
                }
                Owner::Extension(owner, provider) => {
                    self.extension_host.send_to(
                        &owner,
                        &json!({"type":"codeActionCancel","requestId":id,"providerId":provider}),
                    );
                }
                Owner::Editor(_) => (),
            }
        }
    }
    fn restore_action_selection(&mut self) {
        if let Some(snapshot) = &self.code_actions.snapshot
            && let Some(tab) = self.tabs.get_mut(self.active_tab)
            && tab.view_id == snapshot.view
            && tab.selection_request.is_none()
            && documents::fingerprint(tab.content.as_bytes()) == snapshot.version
            && selection(tab) == snapshot.selection
        {
            let (a, b) = snapshot.selection;
            tab.selection_request = Some(if snapshot.reversed { (b, a) } else { (a, b) });
        }
    }
    pub(in crate::app) fn dismiss_code_actions(&mut self) {
        let was_open = self.code_actions.active;
        if was_open {
            self.restore_action_selection();
        }
        self.cancel_actions();
        if was_open {
            self.editor_focus_request = true;
        }
    }
    pub(in crate::app) fn request_code_actions(&mut self, only: &str) {
        if let Some(snapshot) = self.action_snapshot() {
            self.begin_code_actions(snapshot, only, true);
        }
    }

    fn begin_code_actions(&mut self, snapshot: Snapshot, only: &str, manual: bool) {
        self.cancel_actions();
        if manual {
            self.suggest.close();
            self.editor_focused = false;
            self.editor_focus_request = false;
        }
        let mut state = Actions {
            snapshot: Some(snapshot.clone()),
            active: manual,
            opening: manual,
            only: only.into(),
            started: Some(Instant::now()),
            ..Default::default()
        };
        let tab = &self.tabs[self.active_tab];
        let (a, b) = snapshot.selection;
        let start = position(&tab.content, a);
        let end = position(&tab.content, b);
        let range = json!({"start":start,"end":end});
        let first = start["line"].as_u64().unwrap_or_default() as usize;
        let last = end["line"].as_u64().unwrap_or_default() as usize;
        let raw = self.active_diagnostics();
        let diagnostics=raw.iter().filter(|d|d.0<=last && d.2>=first).map(|(row,col,end_row,end_col,message,severity)|{
            let at=|line:usize,c:usize|tab.content.split('\n').nth(line).unwrap_or("").chars().take(c).map(char::len_utf16).sum::<usize>();
            json!({"range":{"start":{"line":row,"character":at(*row,*col)},"end":{"line":end_row,"character":at(*end_row,*end_col)}},"severity":severity,"message":message})
        }).collect::<Vec<_>>();
        if !diagnostics.is_empty() && only.is_empty() && self.custom_setting("chat.enabled", true) {
            state.items.push(Item::editor("fix", "Fix", "quickfix"));
            state
                .items
                .push(Item::editor("explain", "Explain", "quickfix"));
        }
        if only == "refactor" && a != b && self.custom_setting("chat.enabled", true) {
            state
                .items
                .push(Item::editor("modify", "Modify", "refactor.rewrite"));
        }
        let trigger = if manual { 1 } else { 2 };
        let valid = self.workspace_trusted && !crate::cli::config().disable_extensions;
        if valid
            && snapshot.server
            && let Some(path) = tab.path.as_deref()
            && let Some((language, client)) = self.lsp_language.as_ref().zip(self.lsp.as_mut())
        {
            let data = self
                .extension_host
                .diagnostics
                .server_problems(path)
                .filter(|d| {
                    let r = &d["range"];
                    r["start"]["line"]
                        .as_u64()
                        .is_some_and(|l| l <= last as u64)
                        && r["end"]["line"].as_u64().is_some_and(|l| l >= first as u64)
                })
                .cloned()
                .map(|mut d| {
                    d["severity"] = json!(d["severity"].as_u64().unwrap_or(0) + 1);
                    d
                })
                .collect();
            if let Some(id) = client.code_action(path, &range, data, only, trigger) {
                state
                    .pending
                    .insert((true, id), Owner::Server(language.clone()));
            }
        }
        if valid
            && let Some(file) = extension_api::uri(tab)
            && let Some(doc) = self.extension_host.model.get(&file)
            && doc["text"].as_str() == Some(&tab.content)
        {
            let language = doc["language"].as_str().unwrap_or_default().to_owned();
            let version = doc["version"].clone();
            for (owner, provider, languages) in &self.extension_code_action_providers {
                if !languages.iter().any(|l| l == "*" || l == &language) {
                    continue;
                }
                self.extension_completion_sequence += 1;
                let id = self.extension_completion_sequence;
                let message = json!({"type":"codeActionRequest","requestId":id,"providerId":provider,"file":file,
                    "language":language,"version":version,"text":tab.content,"range":range,"diagnostics":diagnostics,
                    "only":only,"triggerKind":trigger});
                self.extension_host.send_to(owner, &message);
                state
                    .pending
                    .insert((false, id), Owner::Extension(owner.clone(), *provider));
            }
        }
        self.code_actions = state;
    }
}
impl VSCodeClone {
    pub(in crate::app) fn poll_code_actions(&mut self, ctx: &egui::Context) {
        if let Some((at, _)) = self.code_actions.empty {
            if at.elapsed() > Duration::from_secs(2) {
                self.code_actions.empty = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
                return;
            }
        }
        let waiting = self.code_actions.resolve.is_some() || !self.code_actions.pending.is_empty();
        if waiting
            && self
                .code_actions
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_secs(8))
        {
            if self.code_actions.resolve.is_some() {
                self.dismiss_code_actions();
                self.notify("The code action provider timed out.");
                return;
            }
            self.code_actions.pending.clear();
        }
        let manual = self.code_actions.active || self.code_actions.resolve.is_some();
        if !manual {
            let skip = self.terminal_focused
                || self.command_palette
                || (!self.editor_focused && !self.editor_focus_request)
                || self.str_setting("editor.lightbulb.enabled", "onCode") == "off"
                || !self.tabs.get(self.active_tab).is_some_and(|tab| {
                    tab.content.len() < 2 * 1024 * 1024
                        && (!self.extension_code_action_providers.is_empty()
                            || tab.path.as_ref().is_some_and(|p| {
                                self.lsp_diagnostics.contains_key(p)
                                    || self.extension_diagnostics.contains_key(p)
                                    || self.task_diagnostics.contains_key(p)
                            })
                            || self.lsp.as_ref().is_some_and(LspClient::supports_actions))
                });
            if skip {
                if self.code_actions.snapshot.is_some() {
                    self.cancel_actions();
                }
                return;
            }
        }
        let Some(snapshot) = self.action_snapshot() else {
            if self.code_actions.snapshot.is_some() {
                self.cancel_actions();
            }
            return;
        };
        if let Some(active) = &self.code_actions.snapshot {
            if snapshot.view != active.view
                || snapshot.version != active.version
                || snapshot.selection != active.selection
                || (!manual && &snapshot != active)
            {
                self.dismiss_code_actions();
                return;
            }
            if self.code_actions.active
                && self.code_actions.pending.is_empty()
                && self.code_actions.resolve.is_none()
            {
                if self.code_actions.items.is_empty() {
                    let reason = match self.code_actions.only.as_str() {
                        "refactor" => "No refactorings available",
                        "source" => "No source actions available",
                        "source.organizeImports" => "No organize imports action available",
                        "source.fixAll" => "No fix all action available",
                        _ => "No code actions available",
                    };
                    self.dismiss_code_actions();
                    self.code_actions.empty = Some((Instant::now(), reason));
                    ctx.request_repaint_after(Duration::from_secs(2));
                } else if matches!(
                    self.code_actions.only.as_str(),
                    "source.organizeImports" | "source.fixAll"
                ) {
                    self.pick_code_action(self.code_actions.selected);
                } else if self
                    .code_actions
                    .items
                    .iter()
                    .all(|item| item.disabled.is_some())
                {
                    self.code_actions.disabled = true;
                }
            }
            if waiting {
                ctx.request_repaint_after(Duration::from_millis(55));
            }
            return;
        }
        if self
            .code_actions
            .delayed
            .as_ref()
            .is_none_or(|(s, _)| s != &snapshot)
        {
            self.code_actions.delayed = Some((snapshot, Instant::now()));
            ctx.request_repaint_after(Duration::from_millis(260));
        } else if self
            .code_actions
            .delayed
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(230))
        {
            self.begin_code_actions(snapshot, "", false);
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn pick_code_action(&mut self, which: usize) {
        let Some(item) = self.code_actions.items.get(which).cloned() else {
            return;
        };
        if let Some(reason) = item.disabled {
            self.dismiss_code_actions();
            self.notify(reason);
            return;
        }
        let mut pending = None;
        match &item.owner {
            Owner::Editor(action) => {
                self.dismiss_code_actions();
                if *action == "modify" {
                    self.inline_chat_open = true;
                    self.inline_chat_input.clear();
                } else {
                    self.prepare_chat_action(action);
                }
                return;
            }
            Owner::Server(language) => {
                if item.data["edit"].is_null()
                    && !item.data["command"].is_string()
                    && let Some(client) = self.server_for(language)
                    && client.resolves_actions()
                {
                    pending = client.request("codeAction/resolve", item.data.clone()).ok();
                }
            }
            Owner::Extension(owner, _) => {
                if item.data["resolve"].is_object() {
                    self.extension_completion_sequence += 1;
                    let id = self.extension_completion_sequence;
                    let mut msg = item.data["resolve"].clone();
                    msg["type"] = "codeActionResolve".into();
                    msg["requestId"] = id.into();
                    self.extension_host.send_to(owner, &msg);
                    pending = Some(id);
                }
            }
        }
        if let Some(id) = pending {
            self.restore_action_selection();
            self.code_actions.active = false;
            self.code_actions.started = Some(Instant::now());
            self.code_actions.resolve = Some((id, item.owner));
            self.editor_focus_request = true;
        } else {
            self.finish_code_action(item.owner, item.data);
        }
    }

    fn finish_code_action(&mut self, owner: Owner, mut data: Value) {
        let original = self.code_actions.snapshot.clone();
        let current = self.action_snapshot();
        self.dismiss_code_actions();
        if !original.zip(current).is_some_and(|(a, b)| {
            a.view == b.view && a.version == b.version && a.selection == b.selection
        }) {
            return;
        }
        if !data.is_object() {
            self.notify("Could not resolve this code action.");
            return;
        }
        match owner {
            Owner::Extension(id, _) => data["provider"] = id.into(),
            Owner::Server(language) => data["language"] = language.into(),
            Owner::Editor(_) => return,
        }
        self.apply_code_action(&data);
    }
    pub(super) fn server_action_response(
        &mut self,
        language: &str,
        id: u64,
        message: &Value,
    ) -> bool {
        let owner = Owner::Server(language.into());
        if self
            .code_actions
            .resolve
            .as_ref()
            .is_some_and(|(i, p)| *i == id && *p == owner)
        {
            self.code_actions.resolve = None;
            self.finish_code_action(owner, message["result"].clone());
            return true;
        }
        if self.code_actions.pending.get(&(true, id)) != Some(&owner) {
            return false;
        }
        self.code_actions.pending.remove(&(true, id));
        self.code_actions.add(owner, &message["result"]);
        true
    }
    pub(in crate::app) fn extension_action_response(&mut self, extension: &str, msg: &Value) {
        let Some(id) = msg["requestId"].as_u64() else {
            return;
        };
        let Some(provider) = msg["providerId"].as_u64() else {
            return;
        };
        let owner = Owner::Extension(extension.into(), provider);
        if msg["type"] == "codeActionResolved" {
            if self
                .code_actions
                .resolve
                .as_ref()
                .is_some_and(|(i, p)| *i == id && *p == owner)
            {
                self.code_actions.resolve = None;
                self.finish_code_action(owner, msg["action"].clone());
            }
        } else if self.code_actions.pending.get(&(false, id)) == Some(&owner) {
            self.code_actions.pending.remove(&(false, id));
            self.code_actions.add(owner, &msg["actions"]);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_actions_require_an_explicit_request_and_only_filters_subkinds() {
        assert!(!accepted("source.organizeImports", ""));
        assert!(accepted("source.organizeImports", "source"));
        assert!(accepted("refactor.extract.constant", "refactor"));
        assert!(!accepted("refactorInline", "refactor"));
        assert!(!accepted("source.fixAll", "source.organizeImports"));
        assert!(accepted("", ""));
    }
    #[test]
    fn grouped_actions_are_preferred_and_provider_owned() {
        let mut actions = Actions {
            opening: true,
            ..Default::default()
        };
        let server = Owner::Server("rust".into());
        let ext = Owner::Extension("demo.ext".into(), 2);
        actions.add(
            server.clone(),
            &json!([
                {"title":"Other", "kind":"quickfix"},
                {"title":"Missing", "kind":"refactor", "disabled":{"reason":"no selection"}},
                {"title":"Organize","kind":"source.organizeImports"},
                {"title":"Extract","kind":"refactor.extract"},
                {"title":"Make preferred","kind":"quickfix","isPreferred":true}
            ]),
        );
        actions.add(
            ext.clone(),
            &json!([
                {"title":"Other","kind":"quickfix"},
                {"title":"Slow provider","kind":""}
            ]),
        );
        assert_eq!(
            actions
                .items
                .iter()
                .map(|item| item.title.as_str())
                .collect::<Vec<_>>(),
            [
                "Make preferred",
                "Other",
                "Other",
                "Extract",
                "Slow provider"
            ]
        );
        assert_eq!(actions.items[1].owner, server);
        assert_eq!(actions.items[2].owner, ext);
        assert_eq!(actions.selected, 0);
    }
    #[test]
    fn selection_positions_are_utf16_and_keep_reversed_endpoints() {
        let mut tab = EditorTab::untitled(1);
        tab.content = "😺 greet\n語".into();
        tab.selection_request = Some((9, 2));
        assert_eq!(selection(&tab), (2, 9));
        assert_eq!(position(&tab.content, 2), json!({"line":0,"character":3}));
        assert_eq!(position(&tab.content, 9), json!({"line":1,"character":1}));
    }
}
