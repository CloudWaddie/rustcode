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
    let head = if m.shift {
        head
    } else if key == Key::ArrowUp {
        anchor.min(head)
    } else if key == Key::ArrowDown {
        anchor.max(head)
    } else {
        head
    };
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
                .map(|&(anchor, head)| {
                    let at = if m.shift {
                        head
                    } else if key == Key::ArrowUp {
                        anchor.min(head)
                    } else {
                        anchor.max(head)
                    };
                    doc.visual_column(at, tab_width)
                })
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
    pub(in crate::app) fn copy_editor_text(&mut self, ctx: &egui::Context, cut: bool) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if tab.markdown_mode != tabs::MarkdownMode::Source {
            tab.md.copy(ctx);
            return;
        }
        let spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let Some(text) = edit::clipboard(
            &Index::new(&tab.content),
            &spans,
            self.custom_setting("editor.emptySelectionClipboard", true),
        ) else {
            return;
        };
        // Only a line copied from an empty selection gets paste-above
        // behavior. An ordinary external clipboard ending in LF stays literal.
        self.line_clipboard = (spans.len() == 1 && spans[0].0 == spans[0].1).then(|| text.clone());
        ctx.copy_text(text);
        if cut && tab.text_editable() {
            self.edit_selections(Input::Cut);
        }
        self.editor_focus_request = true;
    }

    pub(in crate::app) fn paste_selections(&mut self, text: String) {
        self.edit_selections(Input::Paste(text.replace("\r\n", "\n").replace('\r', "\n")));
    }

    fn multi_event(&mut self, ctx: &egui::Context, e: &egui::Event) -> bool {
        let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.text_editable()) else {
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
                    Key::C | Key::X if !m.shift => {
                        self.copy_editor_text(ctx, *key == Key::X);
                        return true;
                    }
                    Key::ArrowUp | Key::ArrowDown if cfg!(target_os = "linux") && m.shift => {
                        self.add_cursor_direction(if *key == Key::ArrowUp { -1 } else { 1 });
                        return true;
                    }
                    Key::ArrowUp | Key::ArrowDown if !m.shift && !cfg!(target_os = "macos") => {
                        let offset = &mut self.tabs[self.active_tab].viewport.offset.y;
                        *offset = (*offset
                            + if *key == Key::ArrowUp {
                                -editor_line_height()
                            } else {
                                editor_line_height()
                            })
                        .max(0.);
                        return true;
                    }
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
                Key::Tab if !m.alt && !ctrl => {
                    if m.shift {
                        self.indent_selection_lines(false);
                    } else {
                        self.edit_selections(Input::Tab);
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
        match e {
            egui::Event::Copy | egui::Event::Cut => {
                self.copy_editor_text(ctx, matches!(e, egui::Event::Cut))
            }
            egui::Event::Paste(t) if self.line_clipboard.as_ref() == Some(t) => {
                self.paste_selections(t.clone())
            }
            _ if !active => return false,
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
        {
            return;
        }
        let mut events = ctx.input_mut(|i| std::mem::take(&mut i.events));
        let mut handled = false;
        events.retain(|e| {
            if self.suggest.visible()
                && !matches!(
                    e,
                    egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                )
            {
                return true;
            }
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
