//! Only handle keystrokes owned by the focused notebook. Text navigation,
//! pointer selection and IME events still go to the active text field.
use super::*;
use egui::Event;
use multicursor::{LineCommand as Line, LineOptions, TextIndex};
use typing::{Action, Edit, Rules};

fn binding(key: Key, mods: egui::Modifiers, editing: bool) -> Option<&'static str> {
    use Key::*;
    let ctrl = mods.ctrl || mods.command;
    let command = match (key, ctrl, mods.shift, mods.alt) {
        (Enter, true, true, false) => "nb-code-above",
        (Enter, true, false, false) => "nb-run",
        (Enter, false, true, false) => "nb-run-next",
        (Enter, false, false, true) => "nb-run-insert",
        (Enter, false, false, false) if !editing => "nb-edit",
        (Escape, false, false, false) if editing => "nb-leave",
        (Delete, false, false, true) => "nb-clear",
        (Minus, true, true, false) => "nb-split",
        (Z, true, false, false) => "nb-undo",
        (Y, true, false, false) | (Z, true, true, false) => "nb-redo",
        (G, true, false, false) => "nb-goto",
        _ if editing => return None,
        (M, false, false, false) => "nb-as-markdown",
        (Y, false, false, false) => "nb-as-code",
        (Delete, false, false, false) => "nb-delete",
        (C, true, false, false) => "nb-copy",
        (X, true, false, false) => "nb-cut",
        (V, true, false, false) => "nb-paste",
        (ArrowUp, false, false, true) => "nb-up",
        (ArrowDown, false, false, true) => "nb-down",
        (ArrowUp, false, true, true) => "nb-duplicate-up",
        (ArrowDown, false, true, true) => "nb-duplicate-down",
        _ => return None,
    };
    Some(command)
}
impl View {
    /// A collapsed section is a single step in the keyboard navigation order.
    fn navigate(&mut self, key: Key, mods: egui::Modifiers) -> bool {
        if self.editing || mods.alt {
            return false;
        }
        let command = mods.ctrl || mods.command;
        if key == Key::A && command && !mods.shift {
            self.select(0, false);
            self.anchor = self.doc.cells.len().saturating_sub(1);
            return true;
        }
        if !matches!(
            key,
            Key::Home | Key::End | Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown
        ) {
            return false;
        }
        if command && !matches!(key, Key::Home | Key::End) {
            return false;
        }
        let mut at = 0;
        let mut visible = Vec::new();
        while let Some(cell) = self.doc.cells.get(at) {
            visible.push(at);
            at = if self.folded.contains(&cell.key) {
                self.doc.section_end(at)
            } else {
                at + 1
            };
        }
        let n = visible.partition_point(|&i| i < self.selected);
        let last = visible.len().saturating_sub(1);
        let next = match key {
            Key::Home => 0,
            Key::End => last,
            Key::PageUp => n.saturating_sub(5),
            Key::PageDown => (n + 5).min(last),
            Key::ArrowUp => n.saturating_sub(1),
            _ => (n + 1).min(last),
        };
        if let Some(&i) = visible.get(next) {
            self.select(i, mods.shift)
        }
        true
    }
    fn edit_input(&mut self, app: &VSCodeClone, tab: &EditorTab, event: &Event) -> bool {
        if !self.editing || !tab.editable() {
            return false;
        }
        let Some(cell) = self.doc.cells.get_mut(self.selected) else {
            return false;
        };
        let lang = cell.language(&self.doc.language).to_string();
        let ext = view::extension(&lang);
        let (size, spaces, _) = app.indent_for_language(Some(&lang));
        let s = &mut cell.source;
        let selection = self.cursor.unwrap_or(self.selection);
        let index = TextIndex::new(s);
        let span = index.bytes(selection);
        let card = self.cards.entry(cell.key.clone()).or_default();
        let rules = Rules::for_cell(app, tab, ext, size, spaces);
        let action = |op| rules.plan(s, span.clone(), op, &card.pairs, &card.code);
        let plain = |value: String| Edit::plain(span.clone(), value);
        let mut line = None;
        let mut next = None;
        let edit = match event {
            Event::Text(text) if !text.is_empty() => {
                let mut chars = text.chars();
                let ch = chars.next().unwrap();
                let planned = if chars.next().is_none() && "()[]{}'\"\u{60}*".contains(ch) {
                    action(Action::Input(ch))
                } else {
                    None
                };
                Some(planned.unwrap_or_else(|| plain(text.clone())))
            }
            Event::Paste(value) => Some(plain(value.replace("\r\n", "\n").replace('\r', "\n"))),
            Event::Key {
                key,
                modifiers: m,
                pressed: true,
                ..
            } => {
                let ctrl = m.ctrl || m.command;
                let down = *key == Key::ArrowDown;
                match (*key, ctrl, m.shift, m.alt) {
                    (Key::Enter, false, false, false) => {
                        Some(action(Action::Enter).unwrap_or_else(|| plain("\n".into())))
                    }
                    (Key::Backspace, false, _, false) => {
                        Some(action(Action::Backspace).unwrap_or_else(|| {
                            let start = if span.is_empty() {
                                index.byte(index.step(selection.1, false))
                            } else {
                                span.start
                            };
                            Edit::plain(start..span.end, String::new())
                        }))
                    }
                    (Key::Delete, false, _, false) => {
                        let end = if span.is_empty() {
                            index.byte(index.step(selection.1, true))
                        } else {
                            span.end
                        };
                        Some(Edit::plain(span.start..end, String::new()))
                    }
                    (Key::A, true, false, false) => {
                        next = Some((0, index.len));
                        None
                    }
                    (Key::Home, false, shift, false) => {
                        let cursor = index.home(selection.1);
                        next = Some((if shift { selection.0 } else { cursor }, cursor));
                        None
                    }
                    (Key::Tab, false, false, false) if !s[span.clone()].contains('\n') => {
                        let column = index.visual_column(selection.0.min(selection.1), size);
                        Some(plain(indentation::tab_string(size, spaces, column)))
                    }
                    (Key::Tab, false, shift, false) => {
                        line = Some(Line::Indent(!shift));
                        None
                    }
                    (Key::OpenBracket | Key::CloseBracket, true, false, false) => {
                        line = Some(Line::Indent(*key == Key::CloseBracket));
                        None
                    }
                    (Key::ArrowDown | Key::ArrowUp, false, false, true) => {
                        line = Some(Line::Move(down));
                        None
                    }
                    (Key::ArrowDown | Key::ArrowUp, _, true, true) => {
                        line = Some(Line::Duplicate(down));
                        None
                    }
                    (Key::Slash, true, false, false) => {
                        line = Some(Line::Comment(None));
                        None
                    }
                    (Key::L, true, false, false) => {
                        line = Some(Line::Select);
                        None
                    }
                    (Key::K, true, true, false) => {
                        line = Some(Line::Delete);
                        None
                    }
                    _ => return false,
                }
            }
            _ => return false,
        };
        if let Some(cmd) = line {
            let options = LineOptions::new(app, size, spaces);
            let (text, selected) = options.apply(s, &[selection], cmd, ext);
            next = selected.first().copied();
            if text != *s {
                card.pairs.changed(s, &text);
                *s = text;
                self.modified = true;
                self.typing = false;
            }
        }
        if let Some(edit) = edit {
            self.modified |= edit.changes_text();
            self.typing = true;
            next = Some(typing::apply(s, edit, &mut card.pairs));
        }
        if let Some(cursor) = next {
            self.cursor = Some(cursor);
            self.selection = cursor;
            self.reveal = true;
        }
        true
    }
}
impl VSCodeClone {
    pub(in crate::app) fn notebook_keys(&mut self, ctx: &egui::Context) {
        if self.terminal_focused || self.explorer.focused || self.command_palette {
            return;
        }
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|tab| tab.notebook_editor())
        else {
            return;
        };
        if !tab
            .notebook
            .as_ref()
            .is_some_and(|v| v.focused && !v.find.input && !v.menu_open() && v.error.is_none())
        {
            return;
        }
        if !ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key { pressed: true, .. }
                        | Event::Text(_)
                        | Event::Paste(_)
                        | Event::Copy
                        | Event::Cut
                )
            })
        }) {
            return;
        }
        let events = ctx.input_mut(|input| std::mem::take(&mut input.events));
        let mut keep = Vec::with_capacity(events.len());
        for event in events {
            let Some(tab) = self.tabs.get(self.active_tab).filter(|t| {
                t.notebook_editor() && !self.command_palette && !self.trust_dialog_open
            }) else {
                keep.push(event);
                continue;
            };
            let Some(book) = tab.notebook.as_ref() else {
                keep.push(event);
                continue;
            };
            let editing = book.editing;
            let command = match &event {
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => binding(*key, *modifiers, editing),
                Event::Copy if !editing => Some("nb-copy"),
                Event::Cut if !editing => Some("nb-cut"),
                Event::Paste(value) if !editing => {
                    if !value.is_empty()
                        && actions::clipboard_text(&self.notebooks.clipboard) != *value
                    {
                        self.notebooks.clipboard =
                            vec![Cell::new(Kind::Code, &value.replace("\r\n", "\n"), false)];
                    }
                    Some("nb-paste")
                }
                _ => None,
            };
            if let Some(cmd) = command {
                self.book_action(ctx, cmd, None);
                continue;
            }
            let mut book = self.tabs[self.active_tab].take_book();
            let used = match &event {
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } if book.navigate(*key, *modifiers) => true,
                Event::Text(_) if !book.editing => true,
                _ => book.edit_input(self, &self.tabs[self.active_tab], &event),
            };
            if self.tabs[self.active_tab].store_book(book) {
                self.last_edit_at = Some(Instant::now())
            }
            if used {
                ctx.request_repaint()
            } else {
                keep.push(event)
            }
        }
        ctx.input_mut(|input| input.events = keep);
    }
}
