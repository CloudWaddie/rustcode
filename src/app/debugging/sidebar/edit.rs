use super::*;
impl VSCodeClone {
    pub(in crate::app::debugging) fn has_breakpoints(&self) -> bool {
        !self.function_breakpoints.is_empty() || self.breakpoints.values().any(|v| !v.is_empty())
    }
    pub(in crate::app) fn debugging_input(&self) -> bool {
        self.debugger.toolbar.menu.is_some()
            || self.breakpoint_condition_edit.is_some()
            || (self.activity == Activity::Run
                && self.sidebar_visible
                && (self.watch_input_open
                    || self.function_breakpoint_input_open
                    || self.debugger.view.variable_edit.is_some()))
    }
    pub(in crate::app::debugging) fn toggle_disabled(&mut self, path: &Path, line: usize) {
        let off = self
            .disabled_breakpoints
            .entry(path.to_owned())
            .or_default();
        if !off.remove(&line) {
            off.insert(line);
        }
        if off.is_empty() {
            self.disabled_breakpoints.remove(path);
        }
        self.refresh_breakpoint(path, line);
    }
    pub(in crate::app) fn edit_condition(&mut self, path: PathBuf, line: usize) {
        self.breakpoint_condition_input = self
            .breakpoint_conditions
            .get(&path)
            .and_then(|c| c.get(&line))
            .cloned()
            .unwrap_or_default();
        self.breakpoint_condition_edit = Some((path, line));
    }
    pub(super) fn cancel_debug_input(&mut self) {
        self.function_breakpoint_input_open = false;
        self.watch_input_open = false;
        self.debugger.view.watch_edit = None;
        self.debugger.view.variable_edit = None;
        self.debugger.view.focus = false;
    }
    fn begin_debug_edit(&mut self, section: usize) {
        self.cancel_debug_input();
        self.run_section_expanded
            .insert(SECTIONS[section].into(), true);
        self.activity = Activity::Run;
        self.sidebar_visible = true;
        self.editor_focused = false;
        self.editor_focus_request = false;
        self.debugger.view.focus = true;
    }
    pub(in crate::app) fn begin_function_breakpoint(&mut self) {
        self.begin_debug_edit(4);
        self.function_breakpoint_input_open = true;
        self.function_breakpoint_input.clear();
    }
    pub(in crate::app) fn edit_watch(&mut self, index: Option<usize>) {
        self.begin_debug_edit(1);
        self.watch_input_open = true;
        self.debugger.view.watch_edit = index;
        self.watch_input = index
            .and_then(|i| self.watch_expressions.get(i))
            .cloned()
            .unwrap_or_default();
    }
    pub(in crate::app) fn add_watch(&mut self, expr: String) {
        if !expr.is_empty() && !self.watch_expressions.contains(&expr) {
            self.watch_expressions.push(expr);
            self.refresh_watches();
        }
        self.run_section_expanded.insert(SECTIONS[1].into(), true);
        self.activity = Activity::Run;
        self.sidebar_visible = true;
    }
    pub(in crate::app::debugging) fn remove_watch(&mut self, index: usize) {
        if index >= self.watch_expressions.len() {
            return;
        }
        let expr = self.watch_expressions.remove(index);
        self.watch_values.remove(&expr);
        self.debugger.protocol.watches.remove(&expr);
        self.debug_watch_requests.retain(|_, s| s != &expr);
    }
    pub(in crate::app::debugging) fn edit_variable(&mut self, parent: u64, var: &Variable) {
        if parent == 0 || self.debugger.protocol.capabilities["supportsSetVariable"] != true {
            return;
        }
        self.begin_debug_edit(0);
        self.debugger.view.variable_edit = Some((parent, var.name.clone(), var.value.clone()));
    }
    pub(super) fn debug_input(&mut self, ui: &mut Ui, hit: Rect) {
        let field = hit.shrink2(Vec2::new(10., 0.5));
        let focus = std::mem::take(&mut self.debugger.view.focus);
        let (value, hint) = if self.watch_input_open {
            (&mut self.watch_input, "Expression")
        } else if self.function_breakpoint_input_open {
            (&mut self.function_breakpoint_input, "Function to break on")
        } else if let Some((_, _, value)) = &mut self.debugger.view.variable_edit {
            (value, "New value")
        } else {
            return;
        };
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        ui.painter().rect_filled(field, 3, EDITOR_BG());
        ui.painter()
            .rect_stroke(field, 3, Stroke::new(1., ACCENT()), StrokeKind::Inside);
        let response = ui.put(
            field.shrink2(Vec2::new(5., 1.)),
            egui::TextEdit::singleline(value)
                .id_salt("run-inline-input")
                .frame(Frame::NONE)
                .font(mono(13.))
                .hint_text(hint)
                .margin(Margin::ZERO),
        );
        if focus {
            response.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(value.chars().count()),
                    )));
                state.store(ui.ctx(), response.id);
            }
        }
        if escape {
            self.cancel_debug_input();
        } else if enter || (!focus && response.lost_focus()) {
            let text = value.trim().to_owned();
            let watch = self.watch_input_open;
            let index = self.debugger.view.watch_edit;
            let variable = self.debugger.view.variable_edit.take();
            self.cancel_debug_input();
            if text.is_empty() {
                return;
            }
            if watch {
                if let Some(i) = index
                    && i < self.watch_expressions.len()
                {
                    self.remove_watch(i);
                    if !self.watch_expressions.contains(&text) {
                        self.watch_expressions.insert(i, text);
                    }
                    self.refresh_watches();
                } else {
                    self.add_watch(text);
                }
            } else if let Some((parent, name, _)) = variable {
                if enter {
                    self.change_variable(parent, &name, &text);
                }
            } else if !self.function_breakpoints.contains(&text) {
                if let Some(client) = &mut self.debug_client
                    && !self.debugger.muted
                {
                    client.insert_function_breakpoint(&text);
                }
                self.function_breakpoints.push(text);
                self.send_functions();
            }
        }
    }
}
