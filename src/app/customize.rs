//! The Customize Layout quick pick is also used by View > Appearance.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum LayoutAction {
    Menu,
    ActivityBar,
    Primary,
    Secondary,
    Panel,
    Status,
    Position(&'static str),
    PanelAlign(&'static str),
    QuickInput(&'static str),
    Density(&'static str),
    FullScreen,
    Zen,
    Center,
}
use LayoutAction::*;

const ROWS: &[(LayoutAction, char, &str, &str, &str)] = &[
    (Menu, icons::LAYOUT_MENU, "Menu Bar", "Visibility", ""),
    (
        ActivityBar,
        icons::LAYOUT_ACTIVITYBAR,
        "Activity Bar",
        "",
        "",
    ),
    (
        Primary,
        icons::LAYOUT_SIDEBAR_LEFT,
        "Primary Side Bar",
        "",
        "Ctrl+B",
    ),
    (
        Secondary,
        icons::LAYOUT_SIDEBAR_RIGHT,
        "Secondary Side Bar",
        "",
        "Ctrl+Alt+B",
    ),
    (Panel, icons::LAYOUT_PANEL, "Panel", "", "Ctrl+J"),
    (Status, icons::LAYOUT_STATUS, "Status Bar", "", ""),
    (
        Position("left"),
        icons::LAYOUT_SIDEBAR_LEFT,
        "Left",
        "Primary Side Bar Position",
        "",
    ),
    (
        Position("right"),
        icons::LAYOUT_SIDEBAR_RIGHT,
        "Right",
        "",
        "",
    ),
    (
        PanelAlign("left"),
        icons::LAYOUT_PANEL_LEFT,
        "Left",
        "Panel Alignment",
        "",
    ),
    (
        PanelAlign("right"),
        icons::LAYOUT_PANEL_RIGHT,
        "Right",
        "",
        "",
    ),
    (
        PanelAlign("center"),
        icons::LAYOUT_PANEL_CENTER,
        "Center",
        "",
        "",
    ),
    (
        PanelAlign("justify"),
        icons::LAYOUT_PANEL_JUSTIFY,
        "Justify",
        "",
        "",
    ),
    (
        QuickInput("top"),
        icons::ARROW_UP,
        "Top",
        "Quick Input Position",
        "",
    ),
    (QuickInput("center"), icons::CIRCLE_SMALL, "Center", "", ""),
    (
        Density("default"),
        icons::DENSITY_DEFAULT,
        "Default",
        "Layout Density",
        "",
    ),
    (
        Density("compact"),
        icons::DENSITY_COMPACT,
        "Compact",
        "",
        "",
    ),
    (
        FullScreen,
        icons::SCREEN_FULL,
        "Full Screen",
        "Modes",
        "F11",
    ),
    (Zen, icons::SCREEN_NORMAL, "Zen Mode", "", "Ctrl+K Z"),
    (Center, icons::LAYOUT_CENTERED, "Centered Layout", "", ""),
];

impl LayoutAction {
    fn setting(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            Position(value) => Some(("workbench.sideBar.location", "left", value)),
            PanelAlign(value) => Some(("workbench.panel.alignment", "center", value)),
            QuickInput(value) => Some(("workbench.quickInput.position", "top", value)),
            Density(value) => Some(("workbench.layoutDensity", "default", value)),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct LayoutPicker {
    selected: usize,
    first: usize,
    wheel: f32,
}

impl VSCodeClone {
    pub(super) fn toggle_layout_picker(&mut self, ctx: &egui::Context) {
        if self.layout_picker.take().is_none() {
            self.layout_picker = Some(LayoutPicker::default());
            self.command_palette = false;
            self.open_menu = None;
            self.mark_popup_open(ctx);
            ctx.memory_mut(|m| m.stop_text_input());
        }
    }

    fn layout_value(&self, action: LayoutAction, ctx: &egui::Context) -> bool {
        if let Some((id, default, value)) = action.setting() {
            return self.str_setting(id, default) == value;
        }
        match action {
            Menu => self.str_setting("window.menuBarVisibility", "classic") != "hidden",
            ActivityBar => {
                self.str_setting("workbench.activityBar.location", "default") != "hidden"
            }
            Primary => self.sidebar_visible,
            Secondary => self.chat_visible,
            Panel => self.panel_visible,
            Status => self.custom_setting("workbench.statusBar.visible", true),
            FullScreen => ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
            Zen => self.zen_mode,
            Center => self.centered_layout,
            _ => false,
        }
    }

    pub(super) fn apply_layout_action(&mut self, action: LayoutAction, ctx: &egui::Context) {
        let enable = !self.layout_value(action, ctx);
        if let Some((id, _, value)) = action.setting() {
            self.string_settings.insert(id.into(), value.into());
        } else {
            match action {
                Menu => {
                    self.string_settings.insert(
                        "window.menuBarVisibility".into(),
                        if enable { "classic" } else { "hidden" }.into(),
                    );
                }
                ActivityBar => {
                    self.string_settings.insert(
                        "workbench.activityBar.location".into(),
                        if enable { "default" } else { "hidden" }.into(),
                    );
                }
                Primary => self.sidebar_visible = enable,
                Secondary => self.chat_visible = enable,
                Panel => self.panel_visible = enable,
                Status => {
                    self.custom_settings
                        .insert("workbench.statusBar.visible".into(), enable);
                }
                FullScreen => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(enable)),
                Zen => self.toggle_zen_mode(),
                Center => self.toggle_centered_layout(),
                _ => {}
            }
        }
        if action.setting().is_some() || matches!(action, Menu | ActivityBar | Status) {
            self.save_user_settings();
        }
        ctx.request_repaint();
    }

    pub(super) fn reset_layout(&mut self) {
        for action in [
            Position("left"),
            PanelAlign("center"),
            QuickInput("top"),
            Density("default"),
        ] {
            if let Some((id, default, _)) = action.setting() {
                self.string_settings.insert(id.into(), default.into());
            }
        }
        self.string_settings
            .insert("window.menuBarVisibility".into(), "classic".into());
        self.string_settings
            .insert("workbench.activityBar.location".into(), "default".into());
        self.custom_settings
            .insert("workbench.statusBar.visible".into(), true);
        self.sidebar_visible = true;
        self.chat_visible = true;
        self.panel_visible = false;
        self.centered_layout = false;
        self.sidebar_width = SIDEBAR_W;
        self.chat_width = CHAT_W;
        self.panel_height = 292.0;
        self.panel_width = 320.;
        self.panel_maximized = false;
        self.string_settings
            .insert("workbench.panel.defaultLocation".into(), "bottom".into());
        self.grid.tree.even();
        self.grid.maximized=false;
        if self.zen_mode {
            self.toggle_zen_mode();
        }
        self.save_user_settings();
    }

    pub(super) fn picker_top(&self, root: Rect, height: f32) -> f32 {
        if self.str_setting("workbench.quickInput.position", "top") == "center" {
            (root.center().y - height * 0.5).max(root.top() + 6.)
        } else {
            root.top() + 6.
        }
    }

    pub(super) fn layout_keys(&mut self, ctx: &egui::Context) {
        let Some(state) = &mut self.layout_picker else {
            return;
        };
        let mut close = false;
        let mut activate = None;
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key, pressed: true, ..
                } = event
                {
                    match key {
                        Key::Escape => close = true,
                        Key::ArrowDown => state.selected = (state.selected + 1) % ROWS.len(),
                        Key::ArrowUp => {
                            state.selected = (state.selected + ROWS.len() - 1) % ROWS.len()
                        }
                        Key::Home => state.selected = 0,
                        Key::End => state.selected = ROWS.len() - 1,
                        Key::Enter | Key::Space => activate = Some(ROWS[state.selected].0),
                        _ => {}
                    }
                    if state.selected < state.first {
                        state.first = state.selected;
                    }
                    if state.selected >= state.first + 16 {
                        state.first = state.selected - 15;
                    }
                    return false;
                }
                !matches!(event, egui::Event::Text(_) | egui::Event::Paste(_))
            });
        });
        if let Some(action) = activate {
            self.apply_layout_action(action, ctx);
            close = matches!(action, Zen | FullScreen);
        }
        if close {
            self.layout_picker = None;
            self.editor_focus_request = true;
        }
    }

    pub(super) fn draw_layout_picker(&mut self, ui: &mut Ui, root: Rect) {
        let Some(mut state) = self.layout_picker.take() else {
            return;
        };
        let height = (root.height() - 14.).min(401.).max(55.);
        let w = (root.width() - 20.).min(602.);
        let rect = Rect::from_min_size(
            Pos2::new(
                root.center().x - w * 0.5 + 1.,
                self.picker_top(root, height),
            ),
            Vec2::new(w, height),
        );
        if !self.popup_opening_this_frame(ui.ctx())
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
            })
        {
            return;
        }
        ui.interact(
            rect,
            ui.scope_id().with("layout-picker-surface"),
            Sense::click(),
        );
        let p = ui.painter().clone();
        controls::popup(&p, rect);
        p.text(
            rect.center_top() + Vec2::new(-24., 14.),
            Align2::CENTER_CENTER,
            "Customize Layout",
            font(13.),
            FG(),
        );
        if Self::draw_icon_button(
            ui,
            Rect::from_center_size(rect.right_top() + Vec2::new(-38., 15.), Vec2::splat(22.)),
            icons::DISCARD,
            "reset-layout",
            false,
        ) {
            self.reset_layout();
            state = LayoutPicker::default();
        }
        if Self::draw_icon_button(
            ui,
            Rect::from_center_size(rect.right_top() + Vec2::new(-15., 15.), Vec2::splat(22.)),
            icons::CLOSE,
            "close-layout",
            false,
        ) {
            self.editor_focus_request = true;
            return;
        }
        let list = Rect::from_min_max(rect.min + Vec2::new(7., 31.), rect.max - Vec2::new(7., 6.));
        let visible = (list.height() / 22.).floor() as usize;
        let max_first = ROWS.len().saturating_sub(visible);
        let scroll = ui.input(|i| {
            if i.pointer.hover_pos().is_some_and(|p| list.contains(p)) {
                -i.smooth_scroll_delta.y
            } else {
                0.
            }
        });
        state.wheel += scroll;
        if state.wheel.abs() >= 22. {
            let steps = (state.wheel / 22.).trunc() as isize;
            state.wheel -= steps as f32 * 22.;
            state.first = state.first.saturating_add_signed(steps).min(max_first);
        }
        if ui.input(|i| i.key_pressed(Key::ArrowDown)) && state.selected >= state.first + visible {
            state.first = state.selected.saturating_sub(visible - 1);
        }
        let p = p.with_clip_rect(list);
        let mut clicked = None;
        for (n, &(action, icon, label, group, keys)) in
            ROWS.iter().enumerate().skip(state.first).take(visible + 1)
        {
            let r = Rect::from_min_size(
                list.min + Vec2::new(0., (n - state.first) as f32 * 22.),
                Vec2::new(list.width(), 22.),
            );
            let response = ui.interact(
                r.intersect(list),
                ui.scope_id().with(("layout-row", n)),
                Sense::click(),
            );
            let selected = n == state.selected;
            let active = self.layout_value(action, ui.ctx());
            let fg = if selected { Color32::WHITE } else { FG() };
            let dim = if selected { Color32::WHITE } else { FG_DIM() };
            if !group.is_empty() && n > state.first {
                hline(&p, r, r.top() + 0.5, BORDER());
            }
            if selected || response.hovered() {
                p.rect_filled(r, 3, if selected { BUTTON() } else { HOVER() });
            }
            let origin = r.left_center();
            p.text(
                origin + Vec2::new(17., 0.),
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(16.),
                dim,
            );
            let label_rect = p.text(
                origin + Vec2::new(29., -1.),
                Align2::LEFT_CENTER,
                label,
                font(13.),
                fg,
            );
            let mut x = r.right() - 5.;
            if action.setting().is_some() {
                if active {
                    p.text(
                        label_rect.right_center() + Vec2::new(12., 0.),
                        Align2::CENTER_CENTER,
                        icons::CHECK.to_string(),
                        font(16.),
                        FG_DIM(),
                    );
                }
            } else if selected || response.hovered() {
                p.text(
                    Pos2::new(x - 9., origin.y),
                    Align2::CENTER_CENTER,
                    if active {
                        icons::EYE
                    } else {
                        icons::EYE_CLOSED
                    }
                    .to_string(),
                    font(14.),
                    dim,
                );
                x -= 22.;
            }
            if !group.is_empty() {
                x = p
                    .text(
                        Pos2::new(x, origin.y - 1.),
                        Align2::RIGHT_CENTER,
                        group,
                        font(11.),
                        dim,
                    )
                    .left()
                    - 12.;
            }
            if !keys.is_empty() {
                controls::keycaps(&p, Pos2::new(x, origin.y), keys, FG());
            }
            if response.clicked() {
                clicked = Some(action);
                state.selected = n;
            }
        }
        if visible < ROWS.len() {
            let fraction = list.height() / ROWS.len() as f32;
            let thumb = Rect::from_min_size(
                list.right_top() + Vec2::new(-2., fraction * state.first as f32),
                Vec2::new(7., fraction * visible as f32),
            );
            ui.painter().rect_filled(thumb, 3, mix(BG(), FG_DIM(), 0.6));
        }
        if let Some(action) = clicked {
            self.apply_layout_action(action, ui.ctx());
            if matches!(action, Zen | FullScreen) {
                return;
            }
        }
        self.layout_picker = Some(state);
    }
}
