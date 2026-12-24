use super::*;
use controls::{browser_scroll, context_menu};
use layout::{Plan, fragments};

fn paint(
    p: &egui::Painter,
    origin: Pos2,
    plan: &Plan,
    md: &State,
    hover: Option<&str>,
    find: Option<&find::Find>,
) {
    let area = p.clip_rect().translate(-origin.to_vec2());
    for b in plan.boxes.iter().filter(|b| area.intersects(b.rect)) {
        let rect = b.rect.translate(origin.to_vec2());
        p.rect_filled(rect, b.radius, b.fill);
        if b.border != Color32::TRANSPARENT {
            p.rect_stroke(
                rect,
                b.radius,
                Stroke::new(1., b.border),
                StrokeKind::Inside,
            );
        }
    }
    if let Some(line) = md.mark {
        let top = plan.top(line as f32);
        let bottom = plan.top((line + 1) as f32);
        let rect = Rect::from_min_size(
            origin + Vec2::new(30., top),
            Vec2::new(3., (bottom - top).max(16.)),
        );
        p.rect_filled(rect, 0, FG_DIM());
    }
    for pic in plan.images.iter().filter(|pic| area.intersects(pic.rect)) {
        if let Some(asset) = md.assets.get(&pic.path) {
            asset
                .asset
                .paint(p, pic.rect.translate(origin.to_vec2()), false);
        }
    }
    let selection = md.selection.map(|(a, b)| a.min(b)..a.max(b));
    for text in &plan.text {
        let rect = text.galley.rect.translate(text.pos.to_vec2());
        if !rect.intersects(area) {
            continue;
        }
        let pos = origin + text.pos.to_vec2();
        let end = text.start + text.galley.job.text.chars().count();
        let highlight = |range: &std::ops::Range<usize>, color| {
            if range.start >= end || range.end <= text.start {
                return;
            }
            fragments(
                &text.galley,
                range.start.saturating_sub(text.start)..range.end - text.start,
                |r| {
                    p.rect_filled(r.translate(pos.to_vec2()), 1, color);
                },
            );
        };
        if let Some(find) = find {
            for (hit, current) in find.preview_hits(text.start, end) {
                highlight(
                    hit,
                    if current {
                        Color32::from_rgb(255, 151, 50)
                    } else {
                        Color32::from_rgb(255, 233, 94)
                    },
                );
            }
        }
        if let Some(selection) = &selection {
            highlight(selection, SELECTION());
        }
        p.galley(pos, text.galley.clone(), FG());
    }
    if let Some(href) = hover {
        for link in plan
            .links
            .iter()
            .filter(|l| l.url == href && area.intersects(l.rect))
        {
            let rect = link.rect.translate(origin.to_vec2());
            let bottom = rect.bottom() - 4.;
            p.line_segment(
                [
                    Pos2::new(rect.left(), bottom),
                    Pos2::new(rect.right(), bottom),
                ],
                Stroke::new(1., LINK()),
            );
        }
    }
}

impl State {
    fn scroll_input(&mut self, ui: &mut Ui, focus: bool, port: Rect, limit: f32) {
        if ui.rect_contains_pointer(port) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y) * 1.5;
        }
        if focus {
            ui.input(|i| {
                let page = port.height() * 0.9;
                if i.key_pressed(Key::ArrowUp) {
                    self.scroll -= 40.;
                }
                if i.key_pressed(Key::ArrowDown) {
                    self.scroll += 40.;
                }
                if i.key_pressed(Key::PageUp) {
                    self.scroll -= page;
                }
                if i.key_pressed(Key::PageDown) {
                    self.scroll += page;
                }
                if i.key_pressed(Key::Space) && !i.modifiers.command {
                    self.scroll += if i.modifiers.shift { -page } else { page };
                }
                if i.key_pressed(Key::Home) {
                    self.scroll = 0.;
                }
                if i.key_pressed(Key::End) {
                    self.scroll = limit;
                }
                if i.key_pressed(Key::Escape) {
                    self.selection = None;
                }
                if i.key_pressed(Key::A) && i.modifiers.command {
                    self.selection = self.cache.as_ref().map(|p| (0, p.len()));
                }
            });
            if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                self.copy(ui.ctx());
            }
        }
        self.scroll = self.scroll.clamp(0., limit);
    }
}

impl VSCodeClone {
    pub(in crate::app) fn draw_markdown_preview(&mut self, ui: &mut Ui, rect: Rect) {
        let options = Options {
            size: self
                .num_setting("markdown.preview.fontSize", 14.)
                .clamp(8., 72.),
            height: self
                .num_setting("markdown.preview.lineHeight", 1.6)
                .clamp(1., 4.),
            breaks: self.custom_setting("markdown.preview.breaks", false),
            linkify: self.custom_setting("markdown.preview.linkify", true),
            typographer: self.custom_setting("markdown.preview.typographer", false),
            front: self.str_setting("markdown.preview.frontMatter", "table"),
            ppp: ui.ctx().pixels_per_point(),
            palette: current_palette(),
            embedded: false,
            notebook: false,
        };
        let double_click =
            self.custom_setting("markdown.preview.doubleClickToSwitchToEditor", false);
        let active = self.grid.loaded == self.focused_editor_group;
        let available = active
            && !self.command_palette
            && self.editor_context_menu.is_none()
            && !self.terminal_focused
            && !self.explorer.focused
            && !self.find.visible;
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let root = tab
            .path
            .as_deref()
            .and_then(|p| self.scope.root(p))
            .map(Path::to_owned)
            .or_else(|| {
                tab.path
                    .is_none()
                    .then(|| self.scope.folders.first().map(|f| f.path.clone()))
                    .flatten()
            });
        let base = links::Base {
            file: tab.path.clone(),
            root,
        };
        let plan = tab
            .md
            .prepare(ui.painter(), &tab.content, base, options, rect.size());
        let id = ui.scope_id().with(("markdown", tab.view_id));
        let mut port = rect;
        if plan.height > rect.height() {
            port.max.x -= browser_scroll::WIDTH;
        }
        if !port.is_positive() {
            return;
        }
        let resp = ui.interact(port, id, Sense::click_and_drag());
        if active {
            self.editor_focused = false;
        }
        if resp.clicked() || resp.drag_started() || (available && self.editor_focus_request) {
            resp.request_focus();
            self.editor_focus_request = false;
        }
        let find = if active && self.find.visible {
            self.prepare_find();
            Some(&self.find)
        } else {
            None
        };
        let tab = &mut self.tabs[self.active_tab];
        let md = &mut tab.md;
        let previous = md.scroll;
        let limit = (plan.height - port.height()).max(0.);
        md.scroll_input(ui, available && resp.has_focus(), port, limit);
        browser_scroll::bar(
            ui,
            id.with("scroll"),
            port,
            plan.height,
            &mut md.scroll,
            true,
        );
        if previous != md.scroll {
            md.source_update = Some(plan.line(md.scroll));
        }
        let origin = port.min - Vec2::new(0., md.scroll.round());
        let point = |pos: Pos2| pos - origin.to_vec2();
        let pointer = resp.hover_pos().map(point);
        let hover = pointer.and_then(|pos| plan.links.iter().find(|hit| hit.rect.contains(pos)));
        if let Some(link) = hover {
            resp.clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if link.tip.is_empty() {
                    &link.url
                } else {
                    &link.tip
                });
        } else if pointer.is_some_and(|pos| {
            plan.text
                .iter()
                .any(|t| t.galley.rect.translate(t.pos.to_vec2()).contains(pos))
        }) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if resp.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
        {
            let at = plan.position(point(pos));
            md.selection = Some((at, at));
        }
        if resp.dragged()
            && let Some((a, _)) = md.selection
            && let Some(pos) = resp.interact_pointer_pos()
        {
            md.selection = Some((a, plan.position(point(pos))));
            let speed = pos.y - pos.y.clamp(port.top(), port.bottom());
            if speed != 0. {
                md.scroll = (md.scroll + speed.clamp(-22., 22.)).clamp(0., limit);
                md.source_update = Some(plan.line(md.scroll));
                ui.ctx().request_repaint();
            }
        }
        let mut target = None;
        let mut reveal = None;
        if resp.clicked() {
            md.selection = None;
            if let Some(link) = hover {
                target = Some(link.url.clone());
            } else if resp.double_clicked()
                && let Some(pos) = pointer
            {
                if double_click {
                    reveal = Some(plan.line(pos.y).floor() as usize);
                } else {
                    let chars = plan.position(pos);
                    let (line, col) = line_col_at_char(&plan.plain, chars);
                    if let Some((start, end, _)) = word_span_at(&plan.plain, line, col) {
                        let first = chars.saturating_sub(col);
                        md.selection = Some((first + start, first + end));
                    }
                }
            }
        }
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(port));
        paint(
            &p,
            origin,
            &plan,
            md,
            hover.map(|hit| hit.url.as_str()),
            find,
        );
        if resp.secondary_clicked() {
            md.menu_link = hover.map(|h| h.url.clone());
            self.editor_context_menu = resp.interact_pointer_pos();
            self.mark_popup_open(ui.ctx());
        }
        if active && self.find.visible {
            self.draw_preview_find(ui, rect);
        }
        if let Some(url) = target {
            self.markdown_link(ui.ctx(), &url);
        } else if let Some(line) = reveal {
            self.markdown_reveal(Some(line));
        }
    }

    pub(in crate::app) fn markdown_menu(&mut self, ui: &mut Ui, root: Rect, pos: Pos2) {
        let md = &self.tabs[self.active_tab].md;
        let mut actions = Vec::new();
        if md.menu_link.is_some() {
            actions.push(("Open Link", "open", "", true));
            actions.push(("Copy Link", "copy-link", "", true));
            actions.push(("", "sep", "", false));
        }
        actions.push((
            "Copy",
            "copy",
            "Ctrl+C",
            md.selection.is_some_and(|(a, b)| a != b),
        ));
        actions.push(("Select All", "all", "Ctrl+A", true));
        actions.push(("", "sep", "", false));
        actions.push(("Open Source", "source", "Ctrl+Shift+V", true));
        let Some(action) = context_menu(
            ui,
            root,
            pos,
            "markdown-menu",
            &actions,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        self.editor_context_menu = None;
        self.editor_focus_request = true;
        let md = &mut self.tabs[self.active_tab].md;
        match action {
            "copy" => md.copy(ui.ctx()),
            "copy-link" => {
                if let Some(url) = md.menu_link.take() {
                    ui.ctx().copy_text(url);
                }
            }
            "open" => {
                if let Some(url) = md.menu_link.take() {
                    self.markdown_link(ui.ctx(), &url);
                }
            }
            "all" => md.selection = md.cache.as_ref().map(|p| (0, p.len())),
            "source" => self.markdown_reveal(None),
            _ => {}
        }
    }
}
/// Use the same read-only renderer in extension details and notebook cells.
/// Return local links to the caller so it can choose the right editor.
impl State {
    pub(in crate::app) fn document(
        &mut self,
        ui: &mut Ui,
        id: egui::Id,
        mut port: Rect,
        text: &str,
        root: Option<&Path>,
        focus: bool,
    ) -> Option<PathBuf> {
        if port.width() < 20. || port.height() < 10. {
            return None;
        }
        let options = Options {
            size: 13.,
            height: 22. / 13.,
            breaks: false,
            linkify: true,
            typographer: false,
            front: "hide".into(),
            ppp: ui.ctx().pixels_per_point(),
            palette: current_palette(),
            embedded: true,
            notebook: false,
        };
        let base = links::Base {
            file: None,
            root: root.map(Path::to_owned),
        };
        let plan = self.prepare(ui.painter(), text, base, options, port.size());
        let limit = (plan.height - port.height()).max(0.);
        if limit > 0. {
            port.max.x -= browser_scroll::WIDTH;
        }
        let response = ui.interact(port, id, Sense::click_and_drag());
        if response.clicked() || response.drag_started() || focus {
            response.request_focus();
        }
        self.scroll_input(ui, response.has_focus(), port, limit);
        browser_scroll::bar(
            ui,
            id.with("scroll"),
            port,
            plan.height,
            &mut self.scroll,
            true,
        );
        let origin = port.min - Vec2::new(0., self.scroll.round());
        let point = |pos: Pos2| pos - origin.to_vec2();
        let target = response
            .hover_pos()
            .map(point)
            .and_then(|pos| plan.links.iter().find(|h| h.rect.contains(pos)));
        if response.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
        {
            let at = plan.position(point(pos));
            self.selection = Some((at, at));
        }
        if response.dragged()
            && let Some((a, _)) = self.selection
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.selection = Some((a, plan.position(point(pos))));
        }
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        paint(
            &p,
            origin,
            &plan,
            self,
            target.map(|t| t.url.as_str()),
            None,
        );
        if limit > 0. && port.height() > 90. && port.width() > 100. {
            let center = port.right_bottom() - Vec2::new(42., 40.);
            let resp = ui
                .interact(
                    Rect::from_center_size(center, Vec2::splat(32.)),
                    id.with("top"),
                    Sense::click(),
                )
                .on_hover_text("Scroll to Top");
            p.circle_filled(
                center,
                16.,
                if resp.hovered() { HOVER() } else { EDITOR_BG() },
            );
            p.text(
                center,
                Align2::CENTER_CENTER,
                icons::CHEVRON_UP.to_string(),
                font(18.),
                FG(),
            );
            if resp.clicked() {
                self.scroll = 0.;
            }
        }
        if response.clicked() {
            self.selection = None;
        }
        if let Some(target) = target {
            let clicked = response.clicked();
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&target.url);
            if clicked {
                match self.base.resolve(&target.url) {
                    Some(links::Target::Anchor(hash)) => self.fragment = Some(hash),
                    Some(links::Target::External(url)) => {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url))
                    }
                    Some(links::Target::File(path, _)) => return Some(path),
                    None => {}
                }
                ui.ctx().request_repaint();
            }
        }
        None
    }
}

impl State {
    pub(in crate::app) fn cell_height(
        &mut self,
        p: &egui::Painter,
        text: &str,
        width: f32,
        root: Option<&Path>,
        path: Option<&Path>,
        size: f32,
    ) -> f32 {
        let options = Options {
            size,
            height: 1.25,
            breaks: false,
            linkify: true,
            typographer: false,
            front: "hide".into(),
            ppp: p.pixels_per_point(),
            palette: current_palette(),
            embedded: true,
            notebook: true,
        };
        let base = links::Base {
            root: root.map(Path::to_owned),
            file: path.map(Path::to_owned),
        };
        self.prepare(p, text, base, options, Vec2::new(width.max(1.), 0.))
            .height
            .round()
            .max(24.)
    }
    pub(in crate::app) fn paint_cell(
        &self,
        ui: &mut Ui,
        id: egui::Id,
        port: Rect,
    ) -> Option<PathBuf> {
        let plan = self.cache.as_deref()?;
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let target = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|pos| port.contains(*pos))
            .and_then(|pos| {
                plan.links
                    .iter()
                    .enumerate()
                    .find(|(_, link)| link.rect.contains(pos - port.min.to_vec2()))
            });
        paint(
            &p,
            port.min,
            plan,
            self,
            target.map(|(_, link)| link.url.as_str()),
            None,
        );
        for (i, link) in plan.links.iter().enumerate() {
            let r = link.rect.translate(port.min.to_vec2()).intersect(port);
            if ui
                .interact(r, id.with(("link", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&link.url)
                .clicked()
            {
                match self.base.resolve(&link.url) {
                    Some(links::Target::External(url)) => {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url))
                    }
                    Some(links::Target::File(path, _)) => return Some(path),
                    _ => {}
                }
            }
        }
        None
    }
}
