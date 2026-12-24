use super::*;
use edit::Input;

fn navigate(
    doc: &Index<'_>,
    (anchor, head): Span,
    goal: usize,
    key: Key,
    m: egui::Modifiers,
    tab: usize,
    sep: &str,
) -> Span {
    let word = if cfg!(target_os = "macos") {
        m.alt
    } else {
        m.ctrl
    };
    let control = m.ctrl || m.command;
    let next = match key {
        Key::ArrowLeft | Key::ArrowRight => {
            let right = key == Key::ArrowRight;
            if !m.shift && anchor != head && !word {
                if right {
                    anchor.max(head)
                } else {
                    anchor.min(head)
                }
            } else if word {
                doc.word_edge(head, right, sep)
            } else {
                doc.step(head, right)
            }
        }
        Key::ArrowUp | Key::ArrowDown => {
            doc.vertical(head, if key == Key::ArrowUp { -1 } else { 1 }, goal, tab)
        }
        Key::Home if control => 0,
        Key::End if control => doc.len,
        Key::Home => doc.home(head),
        Key::End => doc.end(doc.line(head)),
        _ => head,
    };
    (if m.shift { anchor } else { next }, next)
}

impl VSCodeClone {
    fn move_selections(&mut self, key: Key, m: egui::Modifiers) {
        let sep = self.str_setting("editor.wordSeparators", SEPARATORS);
        let (tab_width, _) = self.indentation();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let all = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let doc = Index::new(&tab.content);
        let goals = if tab.multi.goals.len() == all.len() {
            std::mem::take(&mut tab.multi.goals)
        } else {
            all.iter()
                .map(|span| doc.visual_column(span.1, tab_width))
                .collect()
        };
        let next = all
            .iter()
            .zip(&goals)
            .map(|(span, &column)| navigate(&doc, *span, column, key, m, tab_width, &sep))
            .collect();
        tab.multi.remember(&all);
        tab.multi.reset_motion();
        if matches!(key, Key::ArrowUp | Key::ArrowDown) {
            tab.multi.goals = goals;
        }
        tab.set_spans(next, false);
    }
    pub(in crate::app) fn copy_selections(&mut self, cut: bool) -> Option<String> {
        let tab = self.tabs.get(self.active_tab)?;
        if !tab.multi.active() {
            return None;
        };
        let spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let text = edit::clipboard(
            &Index::new(&tab.content),
            &spans,
            self.custom_setting("editor.emptySelectionClipboard", true),
        )?;
        if cut {
            self.edit_selections(Input::Cut);
        }
        self.clipboard_line_mode = false;
        Some(text)
    }

    pub(in crate::app) fn paste_selections(&mut self, text: String) {
        self.edit_selections(Input::Paste(text.replace("\r\n", "\n").replace('\r', "\n")));
    }

    fn multi_event(&mut self, ctx: &egui::Context, e: &egui::Event) -> bool {
        let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) else {
            return false;
        };
        let active = tab.multi.active();
        if let egui::Event::Key {
            key,
            modifiers: m,
            pressed: true,
            ..
        } = e
        {
            let ctrl = m.ctrl || m.command;
            if ctrl && !m.alt {
                match *key {
                    Key::D if !m.shift => {
                        self.pick_occurrence(Pick::Next);
                        return true;
                    }
                    Key::L if m.shift => {
                        self.pick_occurrence(Pick::All);
                        return true;
                    }
                    Key::U if !m.shift => {
                        self.undo_cursor();
                        return true;
                    }
                    Key::A if !m.shift => {
                        self.tabs[self.active_tab].multi.clear();
                        return false;
                    }
                    _ => {}
                }
            }
            if m.alt && matches!(key, Key::ArrowUp | Key::ArrowDown) {
                let add = if cfg!(target_os = "linux") {
                    m.shift && !ctrl
                } else {
                    ctrl && !m.shift
                };
                if add {
                    self.add_cursor_direction(if *key == Key::ArrowUp { -1 } else { 1 });
                    return true;
                }
                if cfg!(target_os = "linux") && ctrl && !m.shift {
                    return true;
                }
            }
            if !active {
                return false;
            }
            match *key {
                Key::Escape if m.is_none() => {
                    let current =
                        tab.selections(self.editor_selection_start, self.editor_selection_end);
                    let tab = &mut self.tabs[self.active_tab];
                    tab.multi.reset_motion();
                    tab.multi.remember(&current);
                    tab.set_spans(vec![current[0]], false);
                }
                Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Home
                | Key::End
                    if !m.alt || cfg!(target_os = "macos") =>
                {
                    self.move_selections(*key, *m);
                }
                Key::Enter if !ctrl && !m.alt => self.edit_selections(Input::Enter),
                Key::Backspace | Key::Delete if !m.alt => self.edit_selections(Input::Delete {
                    forward: *key == Key::Delete,
                    word: ctrl,
                }),
                Key::Tab if !m.alt && !ctrl => self.edit_selections(Input::Tab(m.shift)),
                Key::C | Key::X if ctrl && !m.alt && !m.shift => {
                    if let Some(text) = self.copy_selections(*key == Key::X) {
                        ctx.copy_text(text);
                    }
                }
                Key::V if ctrl && !m.alt && !m.shift => {
                    if let Ok(mut clipboard) = arboard::Clipboard::new()
                        && let Ok(text) = clipboard.get_text()
                    {
                        self.paste_selections(text);
                    }
                }
                _ => return false,
            }
            return true;
        }
        if !active {
            return false;
        }
        match e {
            egui::Event::Copy | egui::Event::Cut => {
                if let Some(text) = self.copy_selections(matches!(e, egui::Event::Cut)) {
                    ctx.copy_text(text);
                }
            }
            egui::Event::Text(t) if !t.is_empty() => self.edit_selections(Input::Type(t.clone())),
            egui::Event::Paste(t) => self.paste_selections(t.clone()),
            _ => return false,
        }
        true
    }
    /// Route edits before TextEdit can mutate only the primary range.
    pub(in crate::app) fn multi_keys(&mut self, ctx: &egui::Context) {
        if !self.editor_focused
            || self.command_palette
            || self.terminal_focused
            || self.inline_chat_open
            || self.suggest.visible()
        {
            return;
        }
        let mut events = ctx.input_mut(|i| std::mem::take(&mut i.events));
        let mut handled = false;
        events.retain(|e| {
            if self.multi_event(ctx, e) {
                handled = true;
                false
            } else {
                true
            }
        });
        ctx.input_mut(|i| i.events = events);
        if handled {
            ctx.request_repaint();
        }
    }
}
