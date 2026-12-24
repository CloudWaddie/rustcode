//! One suggestion session per focused editor. The editor owns all typing.
//! The widget only takes navigation and acceptance keys while it is visible.
use super::*;
use serde_json::Value;
use std::{collections::BTreeSet, ops::Range, sync::Arc};

mod edit;
pub(super) use edit::preview_snippet;
mod items;
mod provider;
mod snippets;
mod widget;

#[derive(Clone)]
struct Item {
    label: String,
    kind: &'static str,
    filter: Option<String>,
    sort: Option<String>,
    detail: String,
    documentation: String,
    insert: Option<String>,
    snippet: bool,
    template: bool,
    edit: Option<Value>,
    additional: Vec<Value>,
    resolve: Option<Arc<Value>>,
}
impl Item {
    fn new(label: &str, kind: &'static str) -> Self {
        Self {
            label: label.into(),
            kind,
            filter: None,
            sort: None,
            detail: String::new(),
            documentation: String::new(),
            insert: None,
            snippet: false,
            template: false,
            edit: None,
            additional: Vec::new(),
            resolve: None,
        }
    }
}
#[derive(Default)]
struct Session {
    view: u64,
    path: Option<PathBuf>,
    position: (usize, usize),
    cursor: usize,
    token: Range<usize>,
    prefix: String,
    original: String,
    fingerprint: u64,
    explicit: bool,
    words: BTreeSet<String>,
    providers: Vec<Item>,
    snippet_order: String,
    items: Vec<Item>,
    selected: usize,
    user_selected: bool,
    reveal: bool,
    scroll: f32,
    rows: usize,
    bounds: Option<Rect>,
    docs: Option<Rect>,
    extension_request: Option<u64>,
    lsp_request: Option<u64>,
    sent: bool,
    resolving: Option<(u64, String)>,
    resolved: HashSet<String>,
}
impl Session {
    fn applies_to(&self, tab: &EditorTab) -> bool {
        self.view == tab.view_id
            && tab.path == self.path
            && tab.text_editable()
            && self.position == (tab.cursor_line, tab.cursor_col)
            && tab.content.get(self.token.clone()) == Some(self.original.as_str())
    }
    fn visible(&self) -> bool {
        self.explicit || !self.items.is_empty()
    }
    fn contains(&self, pos: Pos2) -> bool {
        self.bounds.is_some_and(|r| r.contains(pos)) || self.docs.is_some_and(|r| r.contains(pos))
    }
    fn move_selection(&mut self, key: Key) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        let page = self.rows.saturating_sub(1).max(1);
        self.selected = match key {
            Key::ArrowDown => (self.selected + 1) % n,
            Key::ArrowUp => (self.selected + n - 1) % n,
            Key::PageDown => (self.selected + page).min(n - 1),
            Key::PageUp => self.selected.saturating_sub(page),
            _ => return,
        };
        self.user_selected = true;
        self.reveal = true;
    }
}
#[derive(Default)]
pub(super) struct State {
    session: Option<Session>,
    trigger: bool,
    details: bool,
    snippet_owner: Option<u64>,
    catalog: snippets::Catalog,
    mirrors: Vec<(usize, usize, usize)>,
}
impl State {
    pub(super) fn snippet_rows(&self) -> impl Iterator<Item = (&str, &str, &str, &str, &str)> {
        self.catalog.templates.iter().map(|s| {
            (
                s.name.as_str(),
                s.description.as_str(),
                s.origin.as_str(),
                s.body.as_str(),
                s.prefix.as_str(),
            )
        })
    }
    pub(super) fn close(&mut self) {
        self.session = None;
        self.trigger = false;
    }
    pub(super) fn visible(&self) -> bool {
        self.session.as_ref().is_some_and(Session::visible)
    }
    pub(super) fn trigger(&mut self) {
        self.trigger = true;
    }
}

impl VSCodeClone {
    pub(super) fn suggest_keys(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.text_editable()) else {
            self.suggest.close();
            self.snippet_tabstops.clear();
            return;
        };
        if self.suggest.snippet_owner != Some(tab.view_id) {
            self.snippet_tabstops.clear();
        }
        if !self.editor_focused
            || self.command_palette
            || self.terminal_focused
            || self.inline_chat_open
        {
            self.suggest.close();
            return;
        }
        if self
            .suggest
            .session
            .as_ref()
            .is_some_and(|s| !s.applies_to(tab))
        {
            self.suggest.close();
        }
        if self.tab_completion(ctx) {
            return;
        }
        let mut accept = false;
        let mut typed = false;
        let mut enter = false;
        let on_enter = self.str_setting("editor.acceptSuggestionOnEnter", "on");
        ctx.input_mut(|input| {
            let pointer = input.pointer.hover_pos();
            if let Some(session) = self.suggest.session.as_mut()
                && pointer.is_some_and(|p| session.contains(p))
            {
                // Wheel events over the widget should never scroll the text behind it.
                session.scroll = (session.scroll - input.smooth_scroll_delta.y).max(0.);
                input.smooth_scroll_delta.y = 0.;
            }
            input.events.retain(|event| {
                match event {
                    egui::Event::PointerButton {
                        pos, pressed: true, ..
                    } => {
                        if self
                            .suggest
                            .session
                            .as_ref()
                            .is_some_and(|s| !s.contains(*pos))
                        {
                            self.suggest.close();
                        }
                    }
                    egui::Event::Text(text) if enter && matches!(text.as_str(), "\r" | "\n") => {
                        return false;
                    }
                    egui::Event::Text(_) => typed = true,
                    egui::Event::Cut
                    | egui::Event::Paste(_)
                    | egui::Event::WindowFocused(false) => self.suggest.close(),
                    egui::Event::Key {
                        key,
                        modifiers,
                        pressed: true,
                        ..
                    } if !controls::is_modifier(*key) => {
                        if *key == Key::Space
                            && modifiers.ctrl
                            && !modifiers.shift
                            && !modifiers.alt
                        {
                            if self
                                .suggest
                                .session
                                .as_ref()
                                .is_some_and(|s| s.visible() && !s.items.is_empty())
                            {
                                self.suggest.details = !self.suggest.details;
                            } else {
                                self.suggest.trigger();
                            }
                            return false;
                        }
                        if *key == Key::Escape
                            && modifiers.is_none()
                            && !self.suggest.visible()
                            && !self.snippet_tabstops.is_empty()
                        {
                            self.snippet_tabstops.clear();
                            return false;
                        }
                        let Some(session) = self.suggest.session.as_mut() else {
                            return true;
                        };
                        if *key == Key::Escape && modifiers.is_none() {
                            let consume = session.visible();
                            self.suggest.close();
                            return !consume;
                        }
                        if modifiers.is_none() && !typed && !session.items.is_empty() && !accept {
                            match key {
                                Key::ArrowUp | Key::ArrowDown | Key::PageDown | Key::PageUp => {
                                    session.move_selection(*key);
                                    return false;
                                }
                                Key::Tab | Key::Enter => {
                                    let item = &session.items[session.selected];
                                    let changes = item.insert.as_deref().unwrap_or(&item.label)
                                        != session.prefix
                                        || !item.additional.is_empty()
                                        || item.snippet;
                                    if *key == Key::Tab
                                        || on_enter != "off"
                                            && (on_enter != "smart"
                                                || changes
                                                || session.explicit
                                                || session.user_selected)
                                    {
                                        accept = true;
                                        enter = *key == Key::Enter;
                                        return false;
                                    }
                                }
                                _ => {}
                            }
                        }
                        if matches!(
                            key,
                            Key::ArrowLeft
                                | Key::ArrowRight
                                | Key::Home
                                | Key::End
                                | Key::PageUp
                                | Key::PageDown
                                | Key::ArrowUp
                                | Key::ArrowDown
                                | Key::Enter
                                | Key::Tab
                                | Key::Delete
                        ) || modifiers.command
                            || modifiers.ctrl
                            || modifiers.alt
                        {
                            self.suggest.close();
                        }
                    }
                    _ => {}
                }
                true
            });
        });
        if accept {
            self.accept_suggestion(ctx, false);
        } else if let Some(&(from, len)) = self.snippet_tabstops.get(self.snippet_tabstop_index) {
            let inside =
                self.editor_selection_start >= from && self.editor_selection_end <= from + len;
            if !inside {
                self.snippet_tabstops.clear();
                return;
            }
            let key = ctx.input(|i| {
                i.events
                    .iter()
                    .enumerate()
                    .find_map(|(index, event)| match event {
                        egui::Event::Key {
                            key: Key::Tab,
                            pressed: true,
                            modifiers,
                            ..
                        } if modifiers.is_none() || modifiers.shift_only() => {
                            Some((index, modifiers.shift))
                        }
                        _ => None,
                    })
            });
            if let Some((index, backwards)) = key {
                ctx.input_mut(|i| {
                    i.events.remove(index);
                });
                self.snippet_tabstop_index = if backwards {
                    self.snippet_tabstop_index.saturating_sub(1)
                } else {
                    self.snippet_tabstop_index + 1
                };
                if let Some(&(from, len)) = self.snippet_tabstops.get(self.snippet_tabstop_index) {
                    self.tabs[self.active_tab].selection_request = Some((from, from + len));
                }
                if self.snippet_tabstop_index + 1 >= self.snippet_tabstops.len() {
                    self.snippet_tabstops.clear();
                }
                self.suggest.close();
                ctx.request_repaint();
            }
        }
    }

    fn auto_suggest(&self, tab: &EditorTab, at: usize, extension: &str, member: bool) -> bool {
        if !self.snippet_tabstops.is_empty()
            && self.custom_setting("editor.suggest.snippetsPreventQuickSuggestions", true)
        {
            return false;
        }
        if member {
            return self.custom_setting("editor.suggestOnTriggerCharacters", true);
        }
        let snapshot = tab.syntax.get(
            &tab.content,
            extension,
            self.custom_setting("editor.bracketPairColorization.enabled", true),
        );
        let at = at.saturating_sub(1);
        let area = if snapshot.in_comment(at) {
            "comments"
        } else if snapshot.in_literal(at) {
            "strings"
        } else {
            "other"
        };
        if let Some(value) = self.setting_value("editor.quickSuggestions") {
            let setting = value.get(area).unwrap_or(value);
            if let Some(enabled) = setting.as_bool() {
                return enabled;
            }
            if let Some(enabled) = setting.as_str() {
                return enabled == "on";
            }
        }
        area == "other" && !matches!(extension, "md" | "markdown")
    }

    fn start_suggestions(&mut self, ctx: &egui::Context, explicit: bool, backspace: bool) {
        let snippet_order = self.str_setting("editor.snippetSuggestions", "inline");
        let show_snippets =
            snippet_order != "none" && self.custom_setting("editor.suggest.showSnippets", true);
        if show_snippets {
            self.refresh_snippets(explicit);
        }
        let tab = &self.tabs[self.active_tab];
        let extension = Self::syntax_extension_for(tab);
        let css = matches!(extension.as_str(), "css" | "scss" | "less");
        let cursor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
        let token = items::token(&tab.content, cursor, css);
        let prefix = &tab.content[token.start..cursor];
        let before = &tab.content[..token.start];
        let previous = self.suggest.session.take().filter(|s| {
            s.view == tab.view_id && s.token.start == token.start && s.position.0 == tab.cursor_line
        });
        let explicit = explicit || previous.as_ref().is_some_and(|s| s.explicit);
        let member = prefix.is_empty()
            && !backspace
            && (before.ends_with('.')
                || before.ends_with("::")
                || matches!(extension.as_str(), "html" | "xml" | "htm") && before.ends_with('<'));
        if !explicit
            && (cursor != token.end
                || !member && (prefix.is_empty() || prefix.chars().all(char::is_numeric))
                || !self.auto_suggest(tab, cursor, &extension, member))
        {
            return;
        }
        let mut session = Session {
            view: tab.view_id,
            path: tab.path.clone(),
            position: (tab.cursor_line, tab.cursor_col),
            cursor,
            original: tab.content[token.clone()].to_owned(),
            fingerprint: documents::fingerprint(tab.content.as_bytes()),
            words: previous
                .map(|s| s.words)
                .unwrap_or_else(|| items::words(self, tab, token.clone())),
            providers: items::markup(&extension, before, prefix),
            snippet_order,
            prefix: prefix.to_owned(),
            token,
            explicit,
            rows: 12,
            ..Default::default()
        };
        if show_snippets {
            for t in &self.suggest.catalog.templates {
                if t.prefix.is_empty() || !fuzzy_completion_match(&t.prefix, prefix) {
                    continue;
                }
                let mut item = Item::new(&t.prefix, "snippet");
                item.insert = Some(t.body.clone());
                item.detail = t.name.clone();
                item.documentation = if t.description.is_empty() {
                    t.body.clone()
                } else {
                    format!("{}\n{}", t.description, t.body)
                };
                item.snippet = true;
                item.template = true;
                session.providers.push(item);
            }
        }
        session.refresh();
        self.suggest.session = Some(session);
        ctx.request_repaint();
    }

    pub(super) fn draw_suggestions(&mut self, ui: &mut Ui, rect: Rect, at: Pos2, changed: bool) {
        let ctx = &ui.ctx().clone();
        let over =
            self.suggest.session.as_ref().is_some_and(|s| {
                ui.input(|i| i.pointer.hover_pos().is_some_and(|p| s.contains(p)))
            });
        if !(self.editor_focused || over || self.editor_focus_request)
            || self.terminal_focused
            || self.command_palette
            || self.tab_menu.is_some()
            || self.editor_context_menu.is_some()
            || self.breadcrumb_file_menu.is_some()
            || self.find.focus.is_some()
            || self.chat_focus_request
            || self.inline_chat_open
            || self.trust_dialog_open
            || self.settings.is_open()
            || self.open_menu.is_some()
            || self.editor_selection_len != 0
            || !self
                .tabs
                .get(self.active_tab)
                .is_some_and(|t| t.text_editable() && !t.multi.active())
        {
            self.suggest.close();
            return;
        }
        let explicit = std::mem::take(&mut self.suggest.trigger);
        let (typed, backspace) = ui.input(|i| {
            (
                i.events
                    .iter()
                    .any(|e| matches!(e,egui::Event::Text(t) if !t.is_empty())),
                i.key_pressed(Key::Backspace),
            )
        });
        if explicit || changed && (typed || backspace && self.suggest.session.is_some()) {
            self.start_suggestions(ctx, explicit, backspace);
            if changed && !explicit {
                return;
            } // the newly shaped row is available next frame
        }
        let Some(session) = self.suggest.session.as_mut() else {
            return;
        };
        if !session.applies_to(&self.tabs[self.active_tab]) || changed && !explicit {
            self.suggest.close();
            return;
        }
        if !session.visible() {
            return;
        }
        let (clicked, toggle) = session.draw(ui, rect, at, self.suggest.details);
        if toggle {
            self.suggest.details = !self.suggest.details;
        }
        if clicked {
            self.accept_suggestion(ctx, false);
        } else if over && ui.input(|i| i.pointer.any_down()) {
            self.editor_focus_request = true;
        }
    }
}
