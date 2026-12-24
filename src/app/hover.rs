//! A single transient hover follows a range, not one provider. The editor can
//! show partial results, cancel a previous query, and reject stale responses
//! independently of the order in which extensions and servers answer.
use super::*;
use egui::{pos2, vec2};
use markdown::{HoverContent as Content, HoverPlan};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
mod view;

#[derive(Clone, Debug, PartialEq)]
struct Target {
    view: u64,
    line: usize,
    start: usize,
    end: usize,
    word: String,
    version: Option<u64>,
    server_version: Option<u64>,
}
#[derive(Clone, Debug, PartialEq)]
enum Route {
    Server(String, u64),
    Extension(String, u64),
}
struct Reply {
    route: Route,
    documents: Vec<Content>,
    range: Option<(usize, usize)>,
    done: bool,
}
impl Reply {
    fn waiting(route: Route) -> Self {
        Self {
            route,
            documents: Vec::new(),
            range: None,
            done: false,
        }
    }
}
struct Query {
    target: Target,
    column: usize,
    keyboard: bool,
    anchor: Rect,
    editor: Vec2,
    created: Instant,
    delay: Duration,
    sequence: Option<u64>,
    replies: Vec<Reply>,
    diagnostics: Vec<Content>,
    debug: Option<String>,
    cache: Option<(u64, u32, u32, HoverPlan)>,
    scroll: f32,
}
impl Query {
    fn range(&self) -> (usize, usize) {
        let mut result = None;
        for (a, b) in self.replies.iter().filter_map(|r| r.range) {
            result = Some(result.map_or((a, b), |(l, r): (usize, usize)| (l.min(a), r.max(b))));
        }
        result.unwrap_or((self.target.start, self.target.end))
    }
    fn receive(&mut self, route: &Route, result: &Value, line: &str) -> bool {
        let Some(reply) = self
            .replies
            .iter_mut()
            .find(|r| r.route == *route && !r.done)
        else {
            return false;
        };
        reply.done = true;
        reply.documents = Content::parse(&result["contents"]);
        if !reply.documents.is_empty() {
            if let (Some((a, start)), Some((b, end))) = (
                json_position(&result["range"]["start"]),
                json_position(&result["range"]["end"]),
            ) && a <= self.target.line
                && b >= self.target.line
            {
                let left = if a < self.target.line {
                    0
                } else {
                    scalar_at_utf16_col(line, start)
                };
                let right = if b > self.target.line {
                    line.chars().count()
                } else {
                    scalar_at_utf16_col(line, end)
                };
                if left <= self.column && self.column <= right && left < right {
                    reply.range = Some((left, right));
                }
            }
            self.cache = None;
        }
        true
    }
}

#[derive(Default)]
pub(super) struct State {
    current: Option<Query>,
    keyboard: Option<u64>,
    dismissed: Option<Pos2>,
    area: Option<Rect>,
    last_frame: u64,
    left: Option<Instant>,
}
impl State {
    pub(super) fn contains(&self, point: Pos2) -> bool {
        self.area.is_some_and(|area| area.contains(point))
    }
    pub(super) fn request(&mut self, view: u64) {
        self.keyboard = Some(view);
        self.dismissed = None;
    }
    pub(super) fn remove_provider(&mut self, owner: &str, id: Option<u64>) {
        if let Some(q) = self.current.as_mut() {
            q.replies.retain(|r|!matches!(&r.route,Route::Extension(name,n) if name==owner && id.is_none_or(|value|value==*n)));
            q.cache = None;
        }
    }
}

impl VSCodeClone {
    pub(super) fn cancel_hover(&mut self) {
        self.hover.area = None;
        self.hover.left = None;
        let Some(q) = self.hover.current.take() else {
            return;
        };
        for reply in q.replies.into_iter().filter(|r| !r.done) {
            match reply.route {
                Route::Extension(owner, id) => self.extension_host.send_to(
                    &owner,
                    &json!({"type":"cancelHover","providerId":id,"requestId":q.sequence}),
                ),
                Route::Server(language, id) => {
                    if let Some(server) = self.server_for(&language) {
                        server.cancel(id);
                    }
                }
            }
        }
    }
    pub(super) fn hover_input(&mut self, ctx: &egui::Context) {
        let (pointer, escape, typing, click) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.key_pressed(Key::Escape),
                i.events.iter().any(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => !controls::is_modifier(*key),
                    egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut => true,
                    _ => false,
                }),
                i.pointer.any_pressed(),
            )
        });
        if pointer != self.hover.dismissed {
            self.hover.dismissed = None;
        }
        let over = pointer.is_some_and(|pt| self.hover.contains(pt));
        if escape || typing || (click && !over) || self.command_palette {
            if escape && self.hover.area.is_some() {
                ctx.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            egui::Event::Key {
                                key: Key::Escape,
                                pressed: true,
                                ..
                            }
                        )
                    })
                });
            }
            // The same stationary pointer may now be over a new document
            // revision. Wait for mouse movement before starting another query.
            self.hover.dismissed = pointer;
            self.hover.keyboard = None;
            self.cancel_hover();
        } else if over && let Some(q) = self.hover.current.as_mut() {
            if click && self.editor_focused {
                self.editor_focus_request = true;
            }
            ctx.input_mut(|i| {
                q.scroll = (q.scroll - i.smooth_scroll_delta.y).max(0.);
                i.smooth_scroll_delta = Vec2::ZERO;
            });
        }
    }

    fn hover_result(&mut self, route: Route, sequence: Option<u64>, result: &Value) -> bool {
        let Some(q) = self
            .hover
            .current
            .as_mut()
            .filter(|q| sequence.is_none() || q.sequence == sequence)
        else {
            return false;
        };
        let Some(tab) = self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .find(|t| t.view_id == q.target.view)
        else {
            return false;
        };
        let Some(line) = tab.content.split('\n').nth(q.target.line) else {
            return false;
        };
        q.receive(&route, result, line)
    }
    pub(super) fn hover_extension_response(&mut self, owner: &str, msg: &Value) {
        if let (Some(seq), Some(id)) = (msg["requestId"].as_u64(), msg["providerId"].as_u64()) {
            self.hover_result(Route::Extension(owner.into(), id), Some(seq), msg);
        }
    }
    pub(super) fn hover_server_response(&mut self, language: &str, id: u64, msg: &Value) -> bool {
        if !self.hover.current.as_ref().is_some_and(|q| {
            q.replies
                .iter()
                .any(|r| matches!(&r.route,Route::Server(lang,n) if *n==id && lang==language))
        }) {
            return false;
        }
        self.hover_result(Route::Server(language.into(), id), None, &msg["result"])
    }

    fn ask_hover_providers(&mut self) {
        let Some(mut q) = self.hover.current.take() else {
            return;
        };
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|tab| tab.view_id == q.target.view)
        else {
            return;
        };
        let lang =
            picker::language_id(&Self::language_for(tab)).unwrap_or_else(|| "plaintext".into());
        let file = extension_api::uri(tab);
        let path = tab.path.clone();
        let start = q.target.line;
        let character = tab
            .content
            .split('\n')
            .nth(start)
            .unwrap_or_default()
            .chars()
            .take(q.column)
            .map(char::len_utf16)
            .sum::<usize>();
        self.extension_completion_sequence += 1;
        let seq = self.extension_completion_sequence;
        q.sequence = Some(seq);
        if let Some(path) = path.as_deref()
            && q.target.server_version.is_some()
            && let Some(server) = path_lsp_language(path)
            && let Some(id) = self
                .server_for(server)
                .and_then(|client| client.hover(path, start, q.column))
        {
            q.replies
                .push(Reply::waiting(Route::Server(server.into(), id)));
        }
        if let Some(file) = file
            && let Some(version) = q.target.version
        {
            // VS Code visits more recently registered providers first.
            for (owner, id, languages) in self.extension_hover_providers.iter().rev() {
                if !languages.iter().any(|key| key == "*" || key == &lang) {
                    continue;
                }
                self.extension_host.send_to(owner,&json!({"type":"hoverRequest","providerId":id,"requestId":seq,
                    "file":file,"version":version,"language":lang,"line":start,"character":character}));
                q.replies
                    .push(Reply::waiting(Route::Extension(owner.clone(), *id)));
            }
        }
        if self.debug_active && self.debug_stopped && !q.target.word.is_empty() {
            let name = &q.target.word;
            if !self.debug_hover_values.contains_key(name)
                && !self.debug_hover_requests.values().any(|word| word == name)
            {
                let id = if let Some(client) = &mut self.debug_client {
                    Some(client.evaluate(name))
                } else {
                    self.dap_client
                        .as_mut()
                        .map(|c| c.evaluate(name, self.dap_frame_id, "hover"))
                };
                if let Some(id) = id {
                    self.debug_hover_requests.insert(id, name.clone());
                }
            }
        }
        q.diagnostics = self
            .active_diagnostics()
            .into_iter()
            .filter_map(|(a, l, b, r, message, _)| {
                ((a, l) <= (start, q.column) && (b, r) >= (start, q.column))
                    .then_some(Content::Text(message))
            })
            .take(8)
            .collect();
        self.hover.current = Some(q);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_order_and_utf16_ranges_survive_partial_empty_and_late_results() {
        let ext = Route::Extension("demo.help".into(), 2);
        let empty = Route::Extension("demo.help".into(), 3);
        let lang = Route::Server("typescript".into(), 2);
        let line = "📚 book.name";
        let mut q = Query {
            target: Target {
                view: 9,
                line: 1,
                start: 7,
                end: 11,
                word: "name".into(),
                version: Some(1),
                server_version: Some(3),
            },
            column: 9,
            keyboard: true,
            anchor: Rect::NOTHING,
            editor: Vec2::ZERO,
            created: Instant::now(),
            delay: Duration::ZERO,
            sequence: Some(10),
            replies: [lang.clone(), empty.clone(), ext.clone()]
                .into_iter()
                .map(Reply::waiting)
                .collect(),
            diagnostics: vec![],
            debug: None,
            cache: None,
            scroll: 0.,
        };
        let hover = |start, end| {
            json!({
                "range":{"start":{"line":1,"character":start},"end":{"line":1,"character":end}},
                "contents":{"kind":"plaintext","value":"string"}
            })
        };
        assert!(!q.receive(&Route::Server("rust".into(), 2), &hover(3, 12), line));
        assert!(q.receive(&empty, &Value::Null, line));
        assert!(q.receive(&ext, &hover(9, 12), line));
        assert_eq!(q.range(), (8, 11));
        assert!(q.receive(&lang, &hover(3, 12), line));
        assert_eq!(q.range(), (2, 11));
        assert!(!q.receive(&lang, &Value::Null, line));
        assert_eq!(q.replies[0].documents, vec![Content::Text("string".into())]);
        assert!(q.replies[1].documents.is_empty());
        assert!(q.replies.iter().all(|reply| reply.done));
    }
}
