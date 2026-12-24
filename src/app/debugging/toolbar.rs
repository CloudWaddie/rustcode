use super::*;
use controls::context_menu;

#[derive(Default)]
pub(super) struct Toolbar {
    position: Option<Vec2>,
    pub menu: Option<(Pos2, Menu)>,
}
#[derive(Clone)]
pub(super) enum Menu {
    Session,
    Configurations,
    More,
    Breakpoint(PathBuf, usize),
    Variable(Variable, u64),
    Watch(usize),
}

pub(super) const GREEN: Color32 = Color32::from_rgb(0x89, 0xd1, 0x85);
const BLUE: Color32 = Color32::from_rgb(0x75, 0xbe, 0xff);
const RED: Color32 = Color32::from_rgb(0xf4, 0x87, 0x71);

impl VSCodeClone {
    pub(in crate::app) fn debug_select_configuration(
        &mut self,
        ctx: &egui::Context,
        position: Pos2,
    ) {
        self.debug_popup(ctx, position, Menu::Configurations);
    }
    fn debug_more_actions(&self) -> bool {
        let p = &self.debugger.protocol;
        self.debug_client.is_some()
            || p.process.is_some()
            || p.capabilities["supportTerminateDebuggee"] == true
            || p.capabilities["supportsTerminateRequest"] == true
            || p.capabilities["supportSuspendDebuggee"] == true
    }
    pub(super) fn debug_popup(&mut self, ctx: &egui::Context, anchor: Pos2, menu: Menu) {
        if matches!(menu, Menu::Configurations) {
            self.query_dynamic_configs();
        }
        self.mark_popup_open(ctx);
        self.debugger.toolbar.menu = Some((anchor, menu));
    }

    pub(in crate::app) fn debug_location_menu(
        &mut self,
        ctx: &egui::Context,
        at: Pos2,
        file: PathBuf,
        line: usize,
    ) {
        self.debug_popup(ctx, at, Menu::Breakpoint(file, line));
    }

    pub(in crate::app) fn draw_debug_toolbar(&mut self, ui: &mut Ui, content: Rect) {
        if !self.debug_active {
            return;
        }
        let location = self.str_setting("debug.toolBarLocation", "floating");
        if location == "hidden"
            || (location == "docked" && self.sidebar_visible && self.activity == Activity::Run)
        {
            return;
        }
        let p = ui.painter().clone();
        let size = Vec2::new(
            if self.debug_more_actions() {
                192.
            } else {
                180.
            },
            30.,
        );
        let start = Pos2::new(content.center().x - size.x / 2., content.top());
        let offset = self.debugger.toolbar.position.unwrap_or_default();
        let pos = (start + offset)
            .min((content.max - size).max(content.min))
            .max(content.min);
        let rect = Rect::from_min_size(pos, size);
        let grip = Rect::from_min_size(rect.min, Vec2::new(22., rect.height()));
        let drag = ui
            .interact(
                grip,
                ui.scope_id().with("debug-toolbar-grip"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text("Drag to move, double-click to reset");
        if drag.double_clicked() {
            self.debugger.toolbar.position = None;
        } else if drag.dragged() {
            self.debugger.toolbar.position = Some(pos - start + drag.drag_delta());
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        for i in (1..=5).rev() {
            p.rect_filled(
                rect.expand(i as f32).translate(Vec2::new(0., 2.)),
                8,
                Color32::from_black_alpha(10),
            );
        }
        p.rect_filled(rect, 8, BG());
        p.rect_stroke(rect, 8, Stroke::new(1., HOVER()), StrokeKind::Inside);
        for x in [10., 14.] {
            for y in [-4., 0., 4.] {
                p.circle_filled(
                    rect.left_center() + Vec2::new(x, y),
                    0.9,
                    mix(BG(), FG(), 0.5),
                );
            }
        }
        self.debug_session_buttons(ui, rect.left_center() + Vec2::new(33., 0.), 26.);
    }

    pub(super) fn debug_session_buttons(&mut self, ui: &mut Ui, first: Pos2, gap: f32) {
        let paused = self.debug_stopped;
        let busy = self.debugger.build.is_some();
        let active = !busy && self.debugger.protocol.control.is_none();
        let resume = if paused {
            (
                "continue",
                icons::DEBUG_CONTINUE,
                "Continue (F5)",
                BLUE,
                active,
            )
        } else {
            ("pause", icons::DEBUG_PAUSE, "Pause (F6)", BLUE, active)
        };
        let disconnect = self
            .debugger
            .session
            .as_ref()
            .is_some_and(|l| l.request == "attach");
        let buttons = [
            resume,
            (
                "next",
                icons::DEBUG_STEP_OVER,
                "Step Over (F10)",
                BLUE,
                paused && active,
            ),
            (
                "step",
                icons::DEBUG_STEP_INTO,
                "Step Into (F11)",
                BLUE,
                paused && active,
            ),
            (
                "finish",
                icons::DEBUG_STEP_OUT,
                "Step Out (Shift+F11)",
                BLUE,
                paused && active && self.debug_frames.len() > 1,
            ),
            (
                "restart",
                icons::DEBUG_RESTART,
                "Restart (Ctrl+Shift+F5)",
                GREEN,
                !busy,
            ),
            (
                "quit",
                icons::DEBUG_STOP,
                if disconnect {
                    "Disconnect (Shift+F5)"
                } else {
                    "Stop (Shift+F5)"
                },
                RED,
                true,
            ),
            (
                "more",
                icons::CHEVRON_DOWN,
                "More Debug Actions",
                FG_DIM(),
                true,
            ),
        ];
        for (index, (command, icon, title, color, enabled)) in buttons.iter().enumerate() {
            let more = *command == "more";
            if more && !self.debug_more_actions() {
                continue;
            }
            let center = first
                + Vec2::new(
                    (index.min(5) as f32) * gap + if more { 16. } else { 0. },
                    0.,
                );
            let hit = Rect::from_center_size(center, Vec2::new(if more { 11. } else { 21. }, 22.));
            let response = ui
                .interact(
                    hit,
                    ui.scope_id().with(("debug-btn", command)),
                    Sense::click(),
                )
                .on_hover_text(*title);
            if *enabled && response.hovered() {
                ui.painter().rect_filled(hit, 4, HOVER());
            }
            ui.painter().text(
                center,
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(if more { 11. } else { 16. }),
                if *enabled {
                    *color
                } else {
                    mix(BG(), *color, 0.45)
                },
            );
            if *enabled && response.clicked() {
                if more {
                    self.debug_popup(ui.ctx(), hit.left_bottom(), Menu::Session);
                } else {
                    self.debug_control(command);
                }
            }
        }
    }

    pub(in crate::app) fn draw_debug_overlays(&mut self, ui: &mut Ui, root: Rect) {
        let Some((anchor, menu)) = self.debugger.toolbar.menu.take() else {
            return;
        };
        let mut items = vec![];
        let sep = ("", "sep", "", false);
        let paused = self.debug_stopped;
        let mut dynamic = vec![];
        match &menu {
            Menu::Configurations => {
                dynamic = self
                    .launch_configurations()
                    .into_iter()
                    .enumerate()
                    .map(|(i, c)| {
                        (
                            if self.launch_configuration_selected == i {
                                format!("✓  {}", c.name)
                            } else {
                                format!("    {}", c.name)
                            },
                            i.to_string(),
                        )
                    })
                    .collect();
                for (label, id) in &dynamic {
                    items.push((label.as_str(), id.as_str(), "", true));
                }
                if !dynamic.is_empty() {
                    items.push(sep);
                }
                items.push(("Add Configuration…", "config", "", true));
            }
            Menu::Session => {
                items.extend([
                    ("Stop", "quit", "Shift+F5", self.debug_active),
                    ("Restart", "restart", "Ctrl+Shift+F5", self.debug_active),
                    ("Run to Cursor", "cursor", "", paused),
                    ("Debug Console", "console", "Ctrl+Shift+Y", true),
                    sep,
                    ("Dock Debug Toolbar", "docked", "", true),
                    ("Float Debug Toolbar", "floating", "", true),
                    ("Hide Debug Toolbar", "hidden", "", true),
                ]);
            }
            Menu::More => {
                items.extend([
                    ("Start Debugging", "debug", "F5", !self.debug_active),
                    (
                        "Run Without Debugging",
                        "run",
                        "Ctrl+F5",
                        !self.debug_active,
                    ),
                    ("Open Configurations", "config", "", true),
                    ("Debug Console", "console", "Ctrl+Shift+Y", true),
                    sep,
                    ("Add Watch Expression…", "watch", "", true),
                    ("Add Function Breakpoint…", "function", "", true),
                    (
                        if self.debugger.muted {
                            "Activate Breakpoints"
                        } else {
                            "Deactivate Breakpoints"
                        },
                        "mute",
                        "",
                        true,
                    ),
                    (
                        "Remove All Breakpoints",
                        "remove-all",
                        "",
                        self.has_breakpoints(),
                    ),
                    sep,
                    ("Show Debug Toolbar", "floating", "", true),
                ]);
            }
            Menu::Breakpoint(file, line) => {
                let exists = self.breakpoints.get(file).is_some_and(|v| v.contains(line));
                let disabled = self
                    .disabled_breakpoints
                    .get(file)
                    .is_some_and(|v| v.contains(line));
                items.extend([
                    (
                        if exists {
                            "Remove Breakpoint"
                        } else {
                            "Add Breakpoint"
                        },
                        "toggle",
                        "F9",
                        true,
                    ),
                    (
                        if exists {
                            "Edit Breakpoint…"
                        } else {
                            "Add Conditional Breakpoint…"
                        },
                        "condition",
                        "",
                        true,
                    ),
                ]);
                if exists {
                    items.push((
                        if disabled {
                            "Enable Breakpoint"
                        } else {
                            "Disable Breakpoint"
                        },
                        "disable",
                        "",
                        true,
                    ));
                }
                if paused {
                    items.push(sep);
                    items.push(("Run to Cursor", "goto", "", true));
                }
            }
            Menu::Variable(var, parent) => {
                items.extend([
                    (
                        "Set Value…",
                        "value",
                        "",
                        *parent > 0
                            && self.debugger.protocol.capabilities["supportsSetVariable"] == true,
                    ),
                    ("Copy Value", "copy", "", true),
                    (
                        "Copy as Expression",
                        "expression",
                        "",
                        var.expression.is_some(),
                    ),
                    sep,
                    ("Add to Watch", "add", "", !var.name.is_empty()),
                ]);
            }
            Menu::Watch(i) => {
                let valid = self.watch_expressions.get(*i).is_some();
                items.extend([
                    ("Edit Expression…", "watch-edit", "", valid),
                    ("Remove Expression", "watch-remove", "", valid),
                    ("Remove All Expressions", "watch-clear", "", true),
                    sep,
                    ("Move Up", "watch-up", "", valid && *i > 0),
                    (
                        "Move Down",
                        "watch-down",
                        "",
                        valid && *i + 1 < self.watch_expressions.len(),
                    ),
                ]);
            }
        }
        let Some(action) = context_menu(
            ui,
            root,
            anchor,
            "debug-context",
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            self.debugger.toolbar.menu = Some((anchor, menu));
            return;
        };
        if action.is_empty() {
            return;
        }
        if let Ok(i) = action.parse::<usize>() {
            if i < dynamic.len() {
                self.launch_configuration_selected = i;
            }
            return;
        }
        match action {
            "debug" => self.start_debugging(),
            "run" => self.run_without_debugging(),
            "config" => self.create_or_open_launch_json(),
            "cursor" => self.run_to_cursor(),
            "console" => self.focus_panel(ui.ctx(), 2),
            "restart" | "quit" => self.debug_control(action),
            "mute" => self.mute_breakpoints(),
            "remove-all" => self.remove_all_breakpoints(),
            "watch" => self.edit_watch(None),
            "function" => self.begin_function_breakpoint(),
            "floating" | "docked" | "hidden" => {
                self.debugger.toolbar.position = None;
                if let Err(e) =
                    self.update_setting(false, None, "debug.toolBarLocation", Some(json!(action)))
                {
                    self.notify(e);
                }
            }
            _ => match menu {
                Menu::Breakpoint(path, line) => match action {
                    "toggle" => self.set_breakpoint_state(path, line),
                    "disable" => self.toggle_disabled(&path, line),
                    "condition" => self.edit_condition(path, line),
                    "goto" => {
                        self.reveal_debug_location(path, line, 1);
                        self.run_to_cursor();
                    }
                    _ => {}
                },
                Menu::Variable(var, parent) => match action {
                    "copy" => ui.ctx().copy_text(var.value),
                    "expression" => ui.ctx().copy_text(var.expression.unwrap_or(var.name)),
                    "add" => self.add_watch(var.expression.unwrap_or(var.name)),
                    "value" => self.edit_variable(parent, &var),
                    _ => {}
                },
                Menu::Watch(i) if i < self.watch_expressions.len() => match action {
                    "watch-edit" => self.edit_watch(Some(i)),
                    "watch-remove" => self.remove_watch(i),
                    "watch-clear" => self.watch_expressions.clear(),
                    "watch-up" if i > 0 => self.watch_expressions.swap(i, i - 1),
                    "watch-down" if i + 1 < self.watch_expressions.len() => {
                        self.watch_expressions.swap(i, i + 1)
                    }
                    _ => {}
                },
                _ => {}
            },
        }
    }
}
