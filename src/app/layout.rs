//! Workbench sizing is in logical points. Constrain the *rendered* dimensions
//! on a small window without overwriting the user's preferred sash positions.
use super::*;

const MIN_EDITOR: f32 = 216.0;
const MIN_SIDE: f32 = 170.0;
const MIN_CHAT: f32 = 220.0;

#[derive(Clone, Copy)]
pub(super) struct TitleLayout {
    pub field: Rect,
    pub sign_in: Option<Rect>,
    pub controls_left: f32,
    pub layout_count: usize,
    pub nav: bool,
}

impl TitleLayout {
    pub fn new(bar: Rect) -> Self {
        let w = bar.width();
        let controls_left = bar.right() - 96.0;
        let layout_count = if w >= 670.0 { 4 } else { 1 };
        let sign = w >= 720.0;
        let nav = w >= 570.0;
        let available_right =
            controls_left - 1.0 - 26.0 * layout_count as f32 - if sign { 91.0 } else { 6.0 };
        let start = bar.left() + if nav { 144.0 } else { 88.0 };
        let width = (w * 0.38)
            .ceil()
            .min(600.0)
            .min((available_right - start).max(1.0));
        let left = (bar.center().x + 26.0 - width * 0.5)
            .round()
            .min(available_right - width)
            .max(start);
        let field = Rect::from_min_size(Pos2::new(left, bar.top() + 6.0), Vec2::new(width, 24.0));
        let sign_in = sign.then(|| {
            Rect::from_min_size(
                field.right_top() + Vec2::new(32.0, 1.0),
                Vec2::new(59.0, 22.0),
            )
        });
        Self {
            field,
            sign_in,
            controls_left,
            layout_count,
            nav,
        }
    }

    pub fn menu_limit(&self) -> f32 {
        self.field.left() - if self.nav { 90.0 } else { 8.0 }
    }
}

#[derive(Debug)]
pub(super) struct WorkbenchLayout {
    pub activity: Option<Rect>,
    pub sidebar: Option<Rect>,
    pub chat: Option<Rect>,
    pub editor: Rect,
    pub panel: Option<Rect>,
    pub primary_right: bool,
    pub gap: f32,
}

pub(super) struct LayoutSizes<'a> {
    pub primary_right: bool,
    pub activity: bool,
    pub sidebar: f32,
    pub chat: f32,
    pub panel: f32,
    pub alignment: &'a str,
    pub gap: f32,
    pub split_columns: bool,
}

impl LayoutSizes<'_> {
    /// Reserve a vertical panel before sizing the sidebars so a narrow
    /// window can shrink them without taking the editor's final columns.
    fn docked(
        mut self,
        rect: Rect,
        position: &str,
        panel_width: f32,
        maximized: bool,
    ) -> WorkbenchLayout {
        if self.panel <= 0.5 {
            return self.arrange(rect);
        }
        if maximized {
            self.panel = 0.;
            let mut result = self.arrange(rect);
            result.panel = Some(result.editor);
            return result;
        }
        if matches!(position, "left" | "right") {
            self.panel = 0.;
            let max_width = (rect.width()
                - MIN_EDITOR
                - if self.activity { ACTIVITY_W } else { 0. }
                - 3. * self.gap)
                .max(0.);
            let width = panel_width.min(max_width);
            if width <= 0.5 {
                return self.arrange(rect);
            }
            let stride = width + self.gap;
            let small = Rect::from_min_max(rect.min, rect.max - Vec2::X * stride);
            let mut workbench = self.arrange(small);
            let editor = workbench.editor;
            for r in [
                &mut workbench.activity,
                &mut workbench.sidebar,
                &mut workbench.chat,
            ]
            .into_iter()
            .flatten()
            {
                if r.left() >= editor.right() {
                    *r = r.translate(Vec2::X * stride);
                }
            }
            let x = if position == "left" {
                workbench.editor = editor.translate(Vec2::X * stride);
                editor.left()
            } else {
                editor.right() + workbench.gap
            };
            workbench.panel = Some(Rect::from_min_size(
                Pos2::new(x, editor.top()),
                Vec2::new(width, editor.height()),
            ));
            return workbench;
        }
        let mut workbench = self.arrange(rect);
        if position == "top" {
            let flip = |r: Rect| {
                let sum = rect.top() + rect.bottom() - workbench.gap;
                Rect::from_min_max(
                    Pos2::new(r.left(), sum - r.bottom()),
                    Pos2::new(r.right(), sum - r.top()),
                )
            };
            workbench.panel = workbench.panel.map(flip);
            workbench.sidebar = workbench.sidebar.map(flip);
            workbench.chat = workbench.chat.map(flip);
            workbench.editor = flip(workbench.editor);
        }
        workbench
    }

    pub fn arrange(self, rect: Rect) -> WorkbenchLayout {
        let Self {
            primary_right,
            activity,
            sidebar,
            chat,
            panel,
            alignment,
            gap,
            split_columns,
        } = self;
        let total = rect.width().max(0.0);
        let activity_width = if activity { ACTIVITY_W.min(total) } else { 0.0 };
        let usable = (total - activity_width).max(0.0);
        let min_editor = if split_columns {
            2.0 * 170.0
        } else if panel > 0.5 && alignment == "center" {
            296.0
        } else {
            MIN_EDITOR
        };
        let available = (usable - min_editor - gap).max(0.0);
        let mut side = sidebar.clamp(0.0, available);
        let mut secondary = chat.clamp(0.0, available);
        if side + secondary > available {
            // VS Code first shrinks Explorer, preserving room for the chat composer.
            side = side.min((available - secondary).max(MIN_SIDE));
            secondary = secondary.min(available - side);
            if secondary < MIN_CHAT && chat >= MIN_CHAT {
                if available >= MIN_CHAT + MIN_SIDE {
                    secondary = MIN_CHAT;
                    side = available - secondary;
                } else if sidebar > 0.0 {
                    secondary = 0.0;
                    side = sidebar.min(available);
                }
            }
        }
        if side <= gap {
            side = 0.0;
        }
        if secondary <= 2.0 * gap {
            secondary = 0.0;
        }
        let top = rect.top();
        let bottom = (rect.bottom() - gap).max(top);
        let panel_h = panel.clamp(0.0, (bottom - top - 96.0 - gap).max(0.0));
        let editor_bottom = if panel_h > 0.5 {
            bottom - panel_h - gap
        } else {
            bottom
        };
        // In right-hand mode the outer gap belongs to Explorer and the
        // inner divider belongs to the left chat view.
        let inset = if primary_right && side > gap {
            gap
        } else {
            0.0
        };
        let primary_width = activity_width + side - inset;
        let primary_gap = if primary_width > 0.0 || secondary > 0.0 {
            gap
        } else {
            0.0
        };
        let secondary_width =
            (secondary + if secondary > 0.0 { inset } else { 0.0 }).max(primary_gap);
        let primary_end = (primary_width + primary_gap).min(total);
        let secondary_start = (total - secondary_width).max(primary_end);

        let surface = |from: f32, to: f32, y: f32, end: f32| {
            let (left, right) = if primary_right {
                (rect.right() - to, rect.right() - from)
            } else {
                (rect.left() + from, rect.left() + to)
            };
            Rect::from_min_max(Pos2::new(left, y), Pos2::new(right, end))
        };
        let editor = surface(primary_end, secondary_start, top, editor_bottom);
        let mut panel_left = editor.left();
        let mut panel_right = editor.right();
        if matches!(alignment, "left" | "justify") {
            panel_left = rect.left()
                + if primary_right {
                    gap
                } else {
                    activity_width + gap
                };
        }
        if matches!(alignment, "right" | "justify") {
            panel_right = rect.right()
                - if primary_right {
                    activity_width + gap
                } else {
                    gap
                };
        }
        let panel = (panel_h > 0.5).then(|| {
            Rect::from_min_max(
                Pos2::new(panel_left, bottom - panel_h),
                Pos2::new(panel_right, bottom),
            )
        });
        let side_bottom = |right: bool| {
            if (right && panel_right > editor.right()) || (!right && panel_left < editor.left()) {
                editor_bottom
            } else {
                bottom
            }
        };
        let sidebar = (side > 0.0).then(|| {
            surface(
                activity_width,
                primary_width,
                top,
                side_bottom(primary_right),
            )
        });
        let chat = (secondary > 0.0).then(|| {
            surface(
                secondary_start + gap,
                total - gap,
                top,
                side_bottom(!primary_right),
            )
        });
        let activity = activity.then(|| surface(0.0, activity_width, top, bottom));
        WorkbenchLayout {
            activity,
            sidebar,
            chat,
            editor,
            panel,
            primary_right,
            gap,
        }
    }
}

impl VSCodeClone {
    fn horizontal_activity_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, 6, BG());
        let mut items = vec![
            (icons::FILES, Activity::Explorer, "Explorer"),
            (icons::SEARCH, Activity::Search, "Search"),
            (
                icons::SOURCE_CONTROL,
                Activity::SourceControl,
                "Source Control",
            ),
            (icons::RUN, Activity::Run, "Run and Debug"),
            (icons::EXTENSIONS, Activity::Extensions, "Extensions"),
        ];
        if self.peek.has_sidebar() {
            items.push((icons::REFERENCES, Activity::References, "References"));
        }
        if self.activity == Activity::Testing
            || self.custom_setting("testing.alwaysShowTestExplorer", false)
            || !self.test_items.is_empty()
        {
            items.push((icons::BEAKER, Activity::Testing, "Testing"));
        }
        let count = items.len();
        let pitch = ((rect.width() - 8.) / (count + 1) as f32).clamp(12., 36.);
        for (i, (glyph, activity, tooltip)) in items.iter().enumerate().take(count) {
            let center = Pos2::new(rect.left() + 4. + pitch * (i as f32 + 0.5), rect.center().y);
            let bounds = Rect::from_center_size(center, Vec2::new(pitch - 2., 30.));
            let response = ui
                .interact(
                    bounds,
                    ui.scope_id().with(("activity-inline", i)),
                    Sense::click(),
                )
                .on_hover_text(*tooltip);
            let active = self.activity == *activity;
            if active || response.hovered() {
                p.rect_filled(bounds, 5, if active { ACTIVE() } else { HOVER() });
            }
            p.text(
                center,
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(20_f32.min(pitch - 2.)),
                if active { FG_BRIGHT() } else { FG_DIM() },
            );
            if response.clicked() {
                self.activity = *activity;
                match self.activity {
                    Activity::Explorer => self.focus_explorer(ui.ctx()),
                    Activity::Search => self.show_search(false),
                    _ => self.explorer.focused = false,
                }
            }
        }
        let more = Rect::from_center_size(
            rect.right_center() - Vec2::X * (pitch * 0.5 + 4.),
            Vec2::splat((pitch - 2.).min(28.)),
        );
        if Self::draw_icon_button(ui, more, icons::SETTINGS_GEAR, "horizontal-gear", false) {
            self.begin_menu(ui.ctx(), "gear", false);
        }
    }

    pub(super) fn draw_workbench(&mut self, ui: &mut Ui, rect: Rect) {
        if self.chat.maximized && self.chat_visible && !self.zen_mode {
            let area = rect.shrink2(Vec2::new(FLOATING_PANEL_MARGIN, 0.));
            let area = Rect::from_min_max(area.min, area.max - Vec2::Y * FLOATING_PANEL_MARGIN);
            ui.scope_builder(
                UiBuilder::new().id_salt("secondary-sidebar").max_rect(area),
                |ui| {
                    ui.set_clip_rect(area.intersect(ui.clip_rect()));
                    self.draw_chat(ui, area);
                },
            );
            return;
        }
        let side_t = ui.ctx().animate_bool(
            ui.scope_id().with("sidebar-visible"),
            self.sidebar_visible && !self.zen_mode,
        );
        let chat_t = ui.ctx().animate_bool(
            ui.scope_id().with("chat-visible"),
            self.chat_visible && !self.zen_mode,
        );
        let panel_t = ui.ctx().animate_bool(
            ui.scope_id().with("panel-visible"),
            self.panel_visible && !self.zen_mode,
        );
        let compact = self.str_setting("workbench.layoutDensity", "default") == "compact";
        let panel_position = self.str_setting("workbench.panel.defaultLocation", "bottom");
        let activity_position = self.str_setting("workbench.activityBar.location", "default");
        let layout = LayoutSizes {
            primary_right: self.str_setting("workbench.sideBar.location", "left") == "right",
            activity: !self.zen_mode && activity_position == "default",
            sidebar: self.sidebar_width * side_t,
            chat: self.chat_width * chat_t,
            panel: self.panel_height * panel_t,
            alignment: &self.str_setting("workbench.panel.alignment", "center"),
            gap: if compact { 0.0 } else { FLOATING_PANEL_MARGIN },
            split_columns: self.editor_split && !self.editor_split_horizontal,
        }
        .docked(
            rect,
            &panel_position,
            self.panel_width * panel_t,
            self.panel_maximized,
        );

        if let Some(r) = layout.activity {
            self.draw_activity_bar(ui, r);
        }
        if let Some(r) = layout.sidebar {
            if side_t > 0.9 {
                ui.scope_builder(
                    UiBuilder::new().id_salt("primary-sidebar").max_rect(r),
                    |ui| {
                        ui.set_clip_rect(r.intersect(ui.clip_rect()));
                        let mut body = r;
                        if matches!(activity_position.as_str(), "top" | "bottom")
                            && r.height() > 80.
                        {
                            let mut bar = r;
                            if activity_position == "top" {
                                bar.max.y = bar.top() + 36.;
                                body.min.y = bar.bottom();
                            } else {
                                bar.min.y = bar.bottom() - 36.;
                                body.max.y = bar.top();
                            }
                            self.horizontal_activity_bar(ui, bar);
                        }
                        self.draw_sidebar(ui, body);
                    },
                );
            }
        }
        if let Some(r) = layout.chat {
            if chat_t > 0.9 {
                ui.scope_builder(
                    UiBuilder::new().id_salt("secondary-sidebar").max_rect(r),
                    |ui| {
                        ui.set_clip_rect(r.intersect(ui.clip_rect()));
                        self.draw_chat(ui, r);
                    },
                );
            }
        }
        if !self.panel_maximized || layout.panel.is_none() {
            self.draw_editor_groups(ui, layout.editor);
        }
        if let Some(r) = layout.panel {
            if panel_t > 0.9 {
                ui.scope_builder(UiBuilder::new().id_salt("panel").max_rect(r), |ui| {
                    ui.set_clip_rect(r.intersect(ui.clip_rect()));
                    self.draw_bottom_panel(ui, r);
                });
            }
            if !self.panel_maximized {
                let side = matches!(panel_position.as_str(), "left" | "right");
                let before = matches!(panel_position.as_str(), "left" | "top");
                let sign = if before { 1. } else { -1. };
                let axis = if side { Vec2::X } else { Vec2::Y };
                let length = if side { r.width() } else { r.height() };
                let center = r.center() + axis * sign * ((length + layout.gap) * 0.5);
                let sash = Rect::from_center_size(
                    center,
                    if side {
                        Vec2::new(6., r.height())
                    } else {
                        Vec2::new(r.width(), 6.)
                    },
                );
                let response = ui.interact(
                    sash,
                    ui.scope_id().with("panel-sash"),
                    Sense::click_and_drag(),
                );
                if response.hovered() || response.dragged() {
                    ui.ctx().set_cursor_icon(if side {
                        egui::CursorIcon::ResizeHorizontal
                    } else {
                        egui::CursorIcon::ResizeVertical
                    });
                    ui.painter().rect_filled(sash.shrink2(axis), 2, ACCENT());
                }
                if response.double_clicked() {
                    if side {
                        self.panel_width = 320.;
                    } else {
                        self.panel_height = 292.;
                    }
                } else if response.dragged() {
                    let delta = response.drag_delta().dot(axis) * sign;
                    if side {
                        self.panel_width = (length + delta).clamp(
                            165.,
                            (length + layout.editor.width() - MIN_EDITOR).max(165.),
                        );
                    } else {
                        self.panel_height =
                            (length + delta).clamp(100., (rect.height() - 100.).max(100.));
                    }
                }
            }
        }
        for (is_chat, r, is_right) in [
            (false, layout.sidebar, layout.primary_right),
            (true, layout.chat, !layout.primary_right),
        ] {
            let Some(r) = r else {
                continue;
            };
            let x = if is_right {
                r.left() - layout.gap * 0.5
            } else {
                r.right() + layout.gap * 0.5
            };
            let sash =
                Rect::from_center_size(Pos2::new(x, r.center().y), Vec2::new(5.0, r.height()));
            let response = ui.interact(
                sash,
                ui.scope_id().with(("vertical-sash", is_chat)),
                Sense::click_and_drag(),
            );
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter()
                    .rect_filled(sash.shrink2(Vec2::new(0.5, 0.0)), 2, ACCENT());
            } else if layout.gap > 0.0 {
                for dy in [-5.0, 0.0, 5.0] {
                    ui.painter().circle_filled(
                        sash.center() + Vec2::new(0.0, 2.0 + dy),
                        1.0,
                        FG_DISABLED(),
                    );
                }
            }
            let delta = response.drag_delta().x * if is_right { -1.0 } else { 1.0 };
            let limit = (r.width() + layout.editor.width() - MIN_EDITOR).max(r.width());
            if is_chat {
                if response.dragged() {
                    let margins = if layout.primary_right {
                        layout.gap
                    } else {
                        2.0 * layout.gap
                    };
                    self.chat_width = (r.width() + margins + delta)
                        .clamp(MIN_CHAT, (limit + margins).max(MIN_CHAT));
                }
                if response.double_clicked() {
                    self.chat_width = CHAT_W;
                }
            } else {
                if response.dragged() {
                    let inset = if layout.primary_right {
                        layout.gap
                    } else {
                        0.0
                    };
                    self.sidebar_width =
                        (r.width() + delta + inset).clamp(MIN_SIDE, (limit + inset).max(MIN_SIDE));
                }
                if response.double_clicked() {
                    self.sidebar_width = SIDEBAR_W;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(width: f32) -> Rect {
        Rect::from_min_max(Pos2::new(0.0, 61.0), Pos2::new(width, 872.0))
    }
    fn defaults() -> LayoutSizes<'static> {
        LayoutSizes {
            primary_right: false,
            activity: true,
            sidebar: 300.0,
            chat: 300.0,
            panel: 0.0,
            alignment: "center",
            gap: 4.0,
            split_columns: false,
        }
    }
    #[test]
    fn matches_desktop_dimensions() {
        let editor = defaults().arrange(window(1440.)).editor;
        assert_eq!(editor.min, Pos2::new(352., 61.));
        assert_eq!(editor.max, Pos2::new(1140., 868.));
        let narrow = defaults().arrange(window(800.));
        assert_eq!(narrow.editor.width(), 216.);
        assert_eq!(narrow.sidebar.unwrap().width(), 232.);
        let with_panel = LayoutSizes {
            panel: 292.,
            ..defaults()
        }
        .arrange(window(800.));
        assert_eq!(with_panel.panel.unwrap().width(), 296.);
        assert_eq!(with_panel.editor.left(), 222.);
        let right = LayoutSizes {
            primary_right: true,
            ..defaults()
        }
        .arrange(window(1440.));
        assert_eq!(right.editor.left(), 304.);
        assert_eq!(right.editor.right(), 1092.);
        assert_eq!(right.chat.unwrap().left(), 4.);
        assert_eq!(right.activity.unwrap().right(), 1440.);
    }

    #[test]
    fn sizes_and_panel_alignment_never_overlap() {
        for width in [444., 620., 800., 1000., 1440., 1920., 3000.] {
            for alignment in ["center", "left", "right", "justify"] {
                for primary_right in [false, true] {
                    for (sidebar, chat) in [(0., 300.), (400., 0.), (0., 0.), (470., 515.)] {
                        let r = window(width);
                        let layout = LayoutSizes {
                            primary_right,
                            alignment,
                            panel: 500.,
                            sidebar,
                            chat,
                            ..defaults()
                        }
                        .arrange(r);
                        let surfaces = [
                            layout.activity,
                            layout.sidebar,
                            layout.chat,
                            Some(layout.editor),
                            layout.panel,
                        ];
                        for (i, a) in surfaces.iter().enumerate() {
                            let Some(a) = a else {
                                continue;
                            };
                            assert!(
                                a.is_positive() && r.contains_rect(*a),
                                "{a:?} in {layout:?}"
                            );
                            for b in surfaces.iter().skip(i + 1).flatten() {
                                assert!(
                                    !a.intersect(*b).is_positive(),
                                    "{a:?}, {b:?} in {layout:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn panels_fit_on_each_edge_with_either_sidebar_position() {
        for width in [444., 620., 800., 1440., 1920.] {
            for position in ["top", "bottom", "left", "right"] {
                for primary_right in [true, false] {
                    for alignment in ["center", "justify", "left", "right"] {
                        let frame = window(width);
                        let layout = LayoutSizes {
                            panel: 292.,
                            primary_right,
                            alignment,
                            ..defaults()
                        }
                        .docked(frame, position, 320., false);
                        let areas = [
                            layout.panel,
                            layout.activity,
                            layout.sidebar,
                            layout.chat,
                            Some(layout.editor),
                        ];
                        for (i, area) in areas.iter().enumerate() {
                            let Some(area) = area else {
                                continue;
                            };
                            assert!(
                                area.is_positive() && frame.contains_rect(*area),
                                "{layout:?}"
                            );
                            for other in areas.iter().skip(i + 1).flatten() {
                                assert!(!area.intersect(*other).is_positive(), "{layout:?}");
                            }
                        }
                        let panel = layout.panel.unwrap();
                        assert!(match position {
                            "top" => panel.bottom() <= layout.editor.top(),
                            "bottom" => panel.top() >= layout.editor.bottom(),
                            "left" => panel.right() <= layout.editor.left(),
                            _ => panel.left() >= layout.editor.right(),
                        });
                    }
                }
            }
        }
    }

    #[test]
    fn command_center_stays_clear_of_buttons() {
        for width in [444., 620., 720., 800., 1000., 1440., 1920., 3200.] {
            let title =
                TitleLayout::new(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, TITLE_H)));
            let end = title.sign_in.unwrap_or(title.field).right();
            assert!(end <= title.controls_left - title.layout_count as f32 * 26.);
            assert!(title.field.left() > 70.);
            if width == 1440. {
                assert_eq!((title.field.left(), title.field.right()), (472., 1020.));
            }
        }
    }
}
