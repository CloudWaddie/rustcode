//! The shared workbench panel. Focus and layout belong to the panel, while
//! each view keeps its own filter, selection and scroll position.
use super::*;
use controls::{label, text_width, tool_button};

mod console;
mod header;
mod logs;
mod ports;
mod problems;

const TABS: [&str; 6] = [
    "Problems",
    "Output",
    "Debug Console",
    "Terminal",
    "Ports",
    "Test Results",
];
const KEYS: [&str; 6] = [
    "Ctrl+Shift+M",
    "Ctrl+Shift+U",
    "Ctrl+Shift+Y",
    "Ctrl+\u{60}",
    "",
    "",
];
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Target {
    #[default]
    Body,
    Filter,
    Console,
    Port,
}
#[derive(Default)]
pub(super) struct State {
    pub(super) focused: bool,
    request: Option<Target>,
    port: Option<Rect>,
    popup: Option<(Pos2, header::Popup)>,
    filters: [String; 3],
    problems: problems::Tree,
    logs: logs::Logs,
    pub(super) console: console::Console,
    ports: ports::Ports,
    pub(super) key: Option<Key>,
}

fn field_id(tab: usize) -> egui::Id {
    egui::Id::unique(("panel-field", tab))
}

fn filter_changed(panel: &mut State, tab: usize) {
    if tab == 0 {
        panel.problems.reset();
    } else {
        panel.logs.reset(tab);
    }
}

impl VSCodeClone {
    pub(super) fn focus_panel(&mut self, ctx: &egui::Context, tab: usize) {
        self.panel_visible = true;
        self.bottom_tab = tab;
        self.panel.focused = true;
        self.panel.popup = None;
        self.panel.request = Some(if tab == 2 {
            Target::Console
        } else {
            Target::Body
        });
        self.dismiss_terminal_overlays();
        self.terminal_focused = tab == 3;
        if tab == 3 {
            self.terminal_explicitly_closed = false;
        }
        self.editor_focused = false;
        self.editor_focus_request = false;
        self.explorer.focused = false;
        self.suggest.close();
        ctx.memory_mut(|m| m.stop_text_input());
        ctx.request_repaint();
    }

    fn leave_panel(&mut self, ctx: &egui::Context, hide: bool) {
        if hide {
            self.panel_visible = false;
        }
        self.dismiss_terminal_overlays();
        self.terminal_focused = false;
        self.panel.focused = false;
        self.panel.popup = None;
        self.panel.request = None;
        self.editor_focus_request = true;
        ctx.memory_mut(|m| m.stop_text_input());
        ctx.request_repaint();
    }

    pub(super) fn toggle_panel(&mut self, ctx: &egui::Context) {
        if self.panel_visible {
            self.leave_panel(ctx, true);
        } else {
            self.focus_panel(ctx, self.bottom_tab);
        }
    }

    pub(super) fn toggle_panel_tab(&mut self, ctx: &egui::Context, tab: usize) {
        if self.panel_visible
            && self.bottom_tab == tab
            && (self.panel.focused || self.terminal_focused)
        {
            self.leave_panel(ctx, true);
        } else {
            self.focus_panel(ctx, tab);
        }
    }

    pub(super) fn panel_keys(&mut self, ctx: &egui::Context) -> bool {
        if !self.panel_visible {
            self.panel.focused = false;
            self.panel.popup = None;
            self.panel.request = None;
            self.terminal_focused = false;
            return false;
        }
        if self.panel.popup.is_some() {
            return true;
        }
        if self.bottom_tab != 3 {
            self.terminal_focused = false;
        }
        if ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|pos| self.panel.port.is_none_or(|r| !r.contains(pos)))
        }) || self.editor_focus_request
        {
            self.terminal_focused = false;
            self.panel.focused = false;
            self.panel.request = None;
            return false;
        }
        if self.bottom_tab == 3 && self.terminal_overlay_keys(ctx) {
            return true;
        }
        if !self.panel.focused || self.bottom_tab == 3 {
            return false;
        }
        let tab = self.bottom_tab;
        let (filter, typing) = ctx.memory(|m| {
            (
                tab <= 2 && m.has_focus(field_id(tab)),
                m.has_focus(field_id(5)) || m.has_focus(field_id(6)),
            )
        });
        let event = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !controls::is_modifier(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = event else {
            return filter || typing;
        };
        if mods.ctrl || mods.command {
            if mods.shift
                && matches!(
                    key,
                    Key::M | Key::U | Key::Y | Key::P | Key::Backtick | Key::E | Key::F
                )
                || !mods.shift
                    && matches!(
                        key,
                        Key::J
                            | Key::B
                            | Key::Backtick
                            | Key::P
                            | Key::Comma
                            | Key::Num1
                            | Key::Num2
                    )
            {
                return false;
            }
            if tab <= 2 && !mods.shift && key == Key::F {
                self.panel.request = Some(Target::Filter);
                return true;
            }
            if filter || typing {
                return true;
            }
            if key == Key::C || key == Key::A {
                self.panel.key = Some(key);
                return true;
            }
            return false;
        }
        if mods.alt {
            return false;
        }
        if key == Key::Escape {
            if filter && !self.panel.filters[tab].is_empty() {
                self.panel.filters[tab].clear();
                filter_changed(&mut self.panel, tab);
            } else if filter || typing {
                self.panel.ports.adding = false;
                ctx.memory_mut(|m| m.stop_text_input());
            } else {
                self.leave_panel(ctx, false);
            }
        } else if filter && matches!(key, Key::ArrowDown | Key::Enter) {
            self.panel.request = Some(if tab == 2 {
                Target::Console
            } else {
                Target::Body
            });
            ctx.memory_mut(|m| m.stop_text_input());
            if tab == 0 {
                self.panel.key = Some(Key::Home);
            }
        } else if filter || typing {
            return true;
        } else if matches!(
            key,
            Key::ArrowDown
                | Key::ArrowUp
                | Key::ArrowLeft
                | Key::ArrowRight
                | Key::Enter
                | Key::PageUp
                | Key::PageDown
                | Key::Home
                | Key::End
                | Key::Space
        ) {
            self.panel.key = Some(key);
        } else {
            return true;
        }
        ctx.input_mut(|i| {
            i.events
                .retain(|e| !matches!(e,egui::Event::Key{key:k,..} if *k==key));
        });
        true
    }

    pub(super) fn draw_bottom_panel(&mut self, ui: &mut Ui, rect: Rect) {
        self.panel.port = Some(rect);
        let p = ui.painter().clone();
        let radius = CornerRadius::same(FLOATING_PANEL_RADIUS);
        p.rect_filled(rect, radius, BG());
        let mut body = rect.shrink(1.);
        body.min.y = rect.top() + TAB_H;
        let clicked = ui.rect_contains_pointer(body) && ui.input(|i| i.pointer.any_pressed());
        if clicked && self.panel.popup.is_none() {
            self.panel.focused = true;
            self.explorer.focused = false;
            self.editor_focus_request = false;
            self.editor_focused = false;
        }
        let issues = if self.bottom_tab == 0 {
            self.panel_problems()
        } else {
            Vec::new()
        };
        let count = if self.bottom_tab == 0 {
            issues.len()
        } else {
            let (errors, warnings) = self.problem_totals();
            errors + warnings
        };
        let selected = self.bottom_tab;
        self.draw_panel_header(ui, rect, count, &mut body);
        if selected == self.bottom_tab && body.is_positive() {
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(("panel-content", selected))
                    .max_rect(body),
                |ui| {
                    ui.set_clip_rect(body.intersect(ui.clip_rect()));
                    match selected {
                        0 => self.draw_problems(ui, body, &issues),
                        1 | 2 => self.draw_logs(ui, body),
                        3 => self.draw_terminal_body(ui, body),
                        5 => self.draw_test_results(ui, body),
                        _ => self.draw_ports(ui, body),
                    }
                },
            );
            self.panel.request = None;
            self.panel.key = None;
        }
        p.rect_stroke(rect, radius, Stroke::new(1., BORDER()), StrokeKind::Inside);
    }
}
