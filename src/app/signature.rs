//! Parameter hints follow an invocation, not every caret placed inside an
//! argument list. The same session can retrigger, change overload, or close
//! while several providers are still computing its next signature.
use super::*;
use egui::{pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod view;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Extension(String, u64),
    Server(String),
    Native,
}
impl Source {
    fn belongs_to(&self, owner: &str, id: Option<u64>) -> bool {
        matches!(self,Self::Extension(ext,n) if ext==owner && id.is_none_or(|k|k==*n))
    }
}

struct Registration {
    source: Source,
    languages: Vec<String>,
    start: Vec<char>,
    again: Vec<char>,
}
impl Registration {
    fn matches(&self, language: &str) -> bool {
        self.languages.iter().any(|id| id == "*" || id == language)
    }
    fn triggers(&self, language: &str, ch: char, active: bool) -> bool {
        self.matches(language) && (self.start.contains(&ch) || active && self.again.contains(&ch))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Trigger {
    Manual,
    Character(char),
    Changed,
}
impl Trigger {
    fn context(&self, previous: Option<&Help>, source: &Source, active: bool) -> Value {
        let mut ctx = json!({"isRetrigger":active,"triggerKind":match self {Self::Manual=>1, Self::Character(_)=>2, Self::Changed=>3}});
        if let Self::Character(c) = self {
            ctx["triggerCharacter"] = json!(c);
        }
        if let Some(previous) = previous.filter(|p| &p.source == source) {
            ctx["activeSignatureHelp"] = previous.raw.clone();
        }
        ctx
    }
}

struct Help {
    source: Source,
    raw: Value,
}
impl Help {
    fn new(source: Source, mut data: Value) -> Option<Self> {
        let items = data["signatures"].as_array()?;
        if items.is_empty() {
            return None;
        }
        let index = active_index(&data);
        if data["signatures"][index]["label"]
            .as_str()
            .is_none_or(|s| s.is_empty())
        {
            return None;
        }
        data["activeSignature"] = json!(index);
        Some(Self { source, raw: data })
    }
    fn len(&self) -> usize {
        self.raw["signatures"].as_array().map_or(0, Vec::len)
    }
    fn step(&mut self, back: bool, cycle: bool) -> bool {
        let n = self.len();
        let current = active_index(&self.raw);
        if n < 2 || (!cycle && (if back { current == 0 } else { current + 1 == n })) {
            return false;
        }
        self.raw["activeSignature"] = json!(if back {
            (current + n - 1) % n
        } else {
            (current + 1) % n
        });
        true
    }
}
fn active_index(data: &Value) -> usize {
    data["activeSignature"]
        .as_u64()
        .map(|i| i as usize)
        .filter(|&i| data["signatures"].get(i).is_some())
        .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Position {
    view: u64,
    line: usize,
    column: usize,
}
struct Pending {
    trigger: Trigger,
    deadline: Instant,
    retrigger: bool,
}
struct Request {
    source: Source,
    id: u64,
    priority: usize,
}
struct Session {
    at: Position,
    pending: Option<Pending>,
    requests: Vec<Request>,
    help: Option<Help>,
    best: Option<usize>,
    plan: Option<view::Layout>,
    scroll: f32,
}
impl Session {
    fn new(at: Position) -> Self {
        Self {
            at,
            pending: None,
            requests: vec![],
            help: None,
            best: None,
            plan: None,
            scroll: 0.,
        }
    }
    fn update(&mut self, source: Source, id: u64, data: Value) -> bool {
        let Some(index) = self
            .requests
            .iter()
            .position(|r| r.id == id && r.source == source)
        else {
            return false;
        };
        let priority = self.requests.remove(index).priority;
        if self.best.is_some_and(|n| n < priority) {
            return true;
        }
        if let Some(help) = Help::new(source, data) {
            // Providers are ordered by priority. A slow reply from a lower
            // priority provider must not overwrite an earlier valid result.
            self.best = Some(priority);
            self.help = Some(help);
            self.plan = None;
            self.scroll = 0.;
        } else if self.requests.is_empty() && self.best.is_none() {
            self.help = None;
            self.plan = None;
        }
        true
    }
}

#[derive(Default)]
pub(super) struct State {
    providers: Vec<Registration>,
    session: Option<Session>,
    manual: bool,
    typed: Option<char>,
    area: Option<Rect>,
    anchor: Pos2,
    frame: u64,
}
impl State {
    pub(super) fn invoke(&mut self) {
        self.manual = true;
    }
    pub(super) fn contains(&self, point: Pos2) -> bool {
        self.area.is_some_and(|a| a.contains(point))
    }
    pub(super) fn remove_provider(&mut self, owner: &str, id: Option<u64>) {
        self.providers.retain(|p| !p.source.belongs_to(owner, id));
        if let Some(session) = &mut self.session {
            session.requests.retain(|r| !r.source.belongs_to(owner, id));
            if session
                .help
                .as_ref()
                .is_some_and(|h| h.source.belongs_to(owner, id))
            {
                session.best = None;
                session.help = None;
                session.plan = None;
            }
        }
    }
    pub(super) fn extension_event(&mut self, kind: &str, owner: &str, msg: &Value) {
        let Some(id) = msg["id"].as_u64().or_else(|| msg["providerId"].as_u64()) else {
            return;
        };
        match kind {
            "registerSignatureProvider" => {
                let strings = |key: &str| {
                    msg[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                };
                let chars = |key| {
                    strings(key)
                        .iter()
                        .filter_map(|s| s.chars().last())
                        .collect::<Vec<_>>()
                };
                self.providers.push(Registration {
                    source: Source::Extension(owner.to_owned(), id),
                    languages: strings("languages"),
                    start: chars("triggerCharacters"),
                    again: chars("retriggerCharacters"),
                });
            }
            "unregisterSignatureProvider" => self.remove_provider(owner, Some(id)),
            "signatureResult" => {
                if let (Some(session), Some(seq)) = (&mut self.session, msg["requestId"].as_u64()) {
                    session.update(
                        Source::Extension(owner.into(), id),
                        seq,
                        msg["result"].clone(),
                    );
                }
            }
            _ => {}
        }
    }
    pub(super) fn server_response(&mut self, language: &str, id: u64, message: &Value) -> bool {
        let Some(session) = &mut self.session else {
            return false;
        };
        if !session
            .requests
            .iter()
            .any(|r| r.id == id && matches!(&r.source,Source::Server(s) if s==language))
        {
            return false;
        }
        session.update(
            Source::Server(language.into()),
            id,
            message["result"].clone(),
        )
    }
}

impl VSCodeClone {
    fn cancel_parameter_queries(&mut self) {
        let Some(session) = &mut self.parameter_hints.session else {
            return;
        };
        for r in std::mem::take(&mut session.requests) {
            match r.source {
                Source::Server(s) => {
                    if let Some(server) = self.server_for(&s) {
                        server.cancel(r.id);
                    }
                }
                Source::Extension(owner, id) => self.extension_host.send_to(
                    &owner,
                    &json!({"type":"cancelSignature","providerId":id,"requestId":r.id}),
                ),
                Source::Native => {}
            }
        }
    }
    pub(super) fn close_parameters(&mut self) {
        self.cancel_parameter_queries();
        let state = &mut self.parameter_hints;
        state.session = None;
        state.area = None;
        state.manual = false;
        state.typed = None;
    }
    fn choose_overload(&mut self, back: bool) {
        let cycle = self.custom_setting("editor.parameterHints.cycle", true);
        if let Some(s) = &mut self.parameter_hints.session
            && let Some(help) = &mut s.help
        {
            if help.step(back, cycle) {
                s.plan = None;
                s.scroll = 0.;
            } else {
                self.close_parameters();
            }
        }
    }
    pub(super) fn parameter_keys(&mut self, ctx: &egui::Context) {
        if !self.editor_focused || self.terminal_focused || self.command_palette {
            return;
        }
        self.parameter_hints.typed = ctx.input(|i| {
            i.events.iter().rev().find_map(|e| match e {
                egui::Event::Text(s) => s.chars().last(),
                _ => None,
            })
        });
        let Some(session) = &self.parameter_hints.session else {
            return;
        };
        let multi = session.help.as_ref().is_some_and(|h| h.len() > 1);
        let over = ctx.input(|i| {
            i.pointer
                .hover_pos()
                .is_some_and(|p| self.parameter_hints.contains(p))
        });
        if over {
            let session = self.parameter_hints.session.as_mut().unwrap();
            ctx.input_mut(|i| {
                session.scroll = (session.scroll - i.smooth_scroll_delta.y).max(0.);
                i.smooth_scroll_delta = Vec2::ZERO;
                if i.pointer.any_pressed() {
                    self.editor_focus_request = true;
                }
            });
        } else if ctx.input(|i| i.pointer.any_pressed()) {
            self.close_parameters();
            return;
        }
        if self.suggest.visible() {
            return;
        }
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                    && modifiers.is_none()
                    && (*key == Key::Escape
                        || (multi && matches!(key, Key::ArrowUp | Key::ArrowDown)))
                {
                    actions.push(*key);
                    return false;
                }
                true
            })
        });
        for key in actions {
            if key == Key::Escape {
                self.close_parameters();
            } else {
                self.choose_overload(key == Key::ArrowUp);
            }
        }
    }
}
impl VSCodeClone {
    pub(super) fn update_parameters(
        &mut self,
        ui: &Ui,
        port: Rect,
        anchor: Pos2,
        edited: bool,
        code: &syntax::Snapshot,
    ) {
        let manual = std::mem::take(&mut self.parameter_hints.manual);
        let typed = self.parameter_hints.typed.take();
        if !manual && typed.is_none() && self.parameter_hints.session.is_none() {
            return;
        }
        if !self.editor_focused
            || self.command_palette
            || self.terminal_focused
            || self.inline_chat_open
            || self.scm.modal()
            || self.extension_quick.is_some()
        {
            self.close_parameters();
            return;
        }
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let at = Position {
            view: tab.view_id,
            line: tab.cursor_line,
            column: tab.cursor_col,
        };
        let language =
            picker::language_id(&Self::language_for(tab)).unwrap_or_else(|| "plaintext".into());
        let current = self
            .parameter_hints
            .session
            .as_ref()
            .filter(|s| s.at.view == at.view);
        let active = current
            .is_some_and(|s| s.pending.is_some() || !s.requests.is_empty() || s.help.is_some());
        let trigger = if manual {
            Some(Trigger::Manual)
        } else if let Some(ch) = typed
            && self.custom_setting("editor.parameterHints.enabled", true)
            && (self
                .parameter_hints
                .providers
                .iter()
                .any(|p| p.triggers(&language, ch, active))
                || self
                    .lsp
                    .as_ref()
                    .is_some_and(|lsp| lsp.signature_trigger(ch, active))
                || (self.lsp.is_none() && language == "rust" && matches!(ch, '(' | ',')))
        {
            Some(Trigger::Character(ch))
        } else if active && (edited || typed.is_some() || current.is_some_and(|s| s.at != at)) {
            Some(Trigger::Changed)
        } else {
            None
        };
        if !active && trigger.is_none() {
            self.close_parameters();
            return;
        }
        if current.is_none() && self.parameter_hints.session.is_some() {
            self.close_parameters();
        }
        if let Some(trigger) = trigger {
            self.cancel_parameter_queries();
            let s = self
                .parameter_hints
                .session
                .get_or_insert_with(|| Session::new(at));
            s.at = at;
            let mut pending = Pending {
                trigger,
                deadline: Instant::now() + Duration::from_millis(if manual { 0 } else { 120 }),
                retrigger: active,
            };
            if let Some(previous) = s.pending.take()
                && pending.trigger == Trigger::Changed
            {
                pending.trigger = previous.trigger;
                pending.retrigger = previous.retrigger;
            }
            s.pending = Some(pending);
        }
        self.parameter_hints.frame = self.frame_counter;
        self.parameter_hints.anchor = anchor;
        let Some(session) = self.parameter_hints.session.as_mut() else {
            return;
        };
        if !port.expand(editor_line_height()).contains(anchor) {
            self.close_parameters();
            return;
        }
        if let Some(pending) = &session.pending {
            let wait = pending.deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                self.request_parameters(&language, code);
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }
        if self
            .parameter_hints
            .session
            .as_ref()
            .is_some_and(|s| !s.requests.is_empty())
        {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }

    fn request_parameters(&mut self, language: &str, code: &syntax::Snapshot) {
        let Some(mut s) = self.parameter_hints.session.take() else {
            return;
        };
        let Some(pending) = s.pending.take() else {
            return;
        };
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.view_id == s.at.view)
        else {
            return;
        };
        let (line, column) = (s.at.line, s.at.column);
        let path = tab.path.clone();
        s.best = None;
        let context = |source: &Source| {
            pending
                .trigger
                .context(s.help.as_ref(), source, pending.retrigger)
        };
        if let Some(file) = extension_api::uri(tab)
            && let Some(version) = self.extension_host.model.version(&file)
        {
            let character = tab
                .content
                .split('\n')
                .nth(line)
                .unwrap_or_default()
                .chars()
                .take(column)
                .map(char::len_utf16)
                .sum::<usize>();
            for p in self
                .parameter_hints
                .providers
                .iter()
                .rev()
                .filter(|p| p.matches(language))
            {
                let Source::Extension(owner, provider) = &p.source else {
                    continue;
                };
                self.extension_completion_sequence += 1;
                let id = self.extension_completion_sequence;
                self.extension_host.send_to(owner,&json!({"type":"signatureRequest","requestId":id,"providerId":provider,
                    "file":file,"version":version,"line":line,"character":character,"context":context(&p.source)}));
                s.requests.push(Request {
                    source: p.source.clone(),
                    id,
                    priority: s.requests.len(),
                });
            }
        }
        if let Some(path) = path.as_deref()
            && self.lsp_versions.contains_key(path)
            && let Some(server) = path_lsp_language(path)
            && let Some(client) = self.server_for(server)
        {
            let source = Source::Server(server.into());
            if let Some(id) = client.signature_help(path, line, column, context(&source)) {
                s.requests.push(Request {
                    source,
                    id,
                    priority: s.requests.len(),
                });
            }
        }
        if s.requests.is_empty() {
            if language != "rust" {
                return;
            }
            let Some((callee, arg)) = code.call_at(line, column) else {
                return;
            };
            let Some(help) = macro_hint(callee, arg) else {
                return;
            };
            s.help = Some(help);
            s.plan = None;
        }
        self.parameter_hints.session = Some(s);
    }
}

// Preserve the built-in Rust macro hints when rust-analyzer is unavailable.
fn macro_hint(callee: &str, arg: usize) -> Option<Help> {
    let (label, first, other, doc) = match callee {
        "println!" => (
            "println!(format, args...)",
            "format",
            "args...",
            "Prints formatted text followed by a newline.",
        ),
        "format!" => (
            "format!(format, args...)",
            "format",
            "args...",
            "Creates a formatted string.",
        ),
        "vec!" => (
            "vec!(elements...)",
            "elements...",
            "",
            "Creates a vector containing the elements.",
        ),
        _ => return None,
    };
    let mut parameters = vec![json!({"label":first})];
    if !other.is_empty() {
        parameters.push(json!({"label":other}));
    }
    Help::new(
        Source::Native,
        json!({"activeSignature":0,"activeParameter":arg.saturating_sub(1).min(parameters.len()-1),
        "signatures":[{"label":label,"parameters":parameters,"documentation":{"kind":"plaintext","value":doc}}]}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Value {
        json!({"signatures":[{"label":"add(a, b)"},{"label":"add(...args)"}],"activeSignature":18,"activeParameter":1})
    }

    #[test]
    fn only_the_owner_receives_the_previous_overload_and_its_documentation() {
        let owner = Source::Extension("library".into(), 2);
        let mut help = Help::new(owner.clone(), sample()).unwrap();
        assert_eq!(active_index(&help.raw), 0);
        assert!(help.step(true, true));
        assert_eq!(active_index(&help.raw), 1);
        assert!(!help.step(false, false));
        let char = Trigger::Character(',');
        let revive = char.context(Some(&help), &owner, true);
        assert_eq!(revive["activeSignatureHelp"]["activeSignature"], 1);
        assert_eq!(revive["triggerCharacter"], ",");
        assert_eq!(revive["isRetrigger"], true);
        let other =
            Trigger::Changed.context(Some(&help), &Source::Extension("other".into(), 2), true);
        assert!(other.get("activeSignatureHelp").is_none());
        assert_eq!(other["triggerKind"], 3);
    }

    #[test]
    fn an_empty_provider_cannot_hide_a_valid_result_or_reopen_a_stale_query() {
        let mut s = Session::new(Position {
            view: 7,
            line: 0,
            column: 3,
        });
        let a = Source::Extension("foo".into(), 1);
        let b = Source::Server("python".into());
        let requests = || {
            vec![
                Request {
                    source: a.clone(),
                    id: 3,
                    priority: 0,
                },
                Request {
                    source: b.clone(),
                    id: 3,
                    priority: 1,
                },
            ]
        };
        s.requests = requests();
        assert!(!s.update(a.clone(), 2, sample()));
        assert!(s.update(b.clone(), 3, sample()));
        assert!(s.update(a.clone(), 3, Value::Null));
        assert_eq!(s.help.as_ref().unwrap().source, b);
        assert!(!s.update(a.clone(), 3, sample()));
        s.requests = requests();
        s.best = None;
        assert!(s.update(a.clone(), 3, sample()));
        assert!(s.update(b.clone(), 3, sample()));
        assert_eq!(s.help.as_ref().unwrap().source, a);
        s.requests = requests();
        s.best = None;
        assert!(s.update(a, 3, Value::Null));
        assert!(s.update(b, 3, Value::Null));
        assert!(s.help.is_none());
    }
}
