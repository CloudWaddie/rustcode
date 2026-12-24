use super::*;

impl EditorTab {
    pub(in crate::app) fn can_show_image(&self) -> bool {
        self.path.as_deref().is_some_and(supported)
            && self.diff_original.is_none()
            && self.multi_diff.is_none()
    }
    pub(in crate::app) fn vector(&self) -> bool {
        self.path.as_deref().is_some_and(is_svg)
    }
    pub(in crate::app) fn image_editor(&mut self, preview: bool) {
        if !self.can_show_image() || self.image.is_some() == preview {
            return;
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if !is_svg(path) {
            // Binary bytes never pass through the text encoder, even if the
            // decoder failed. Showing the text editor should not dirty a file.
            self.content = if preview {
                String::new()
            } else {
                "The file is not displayed in the text editor because it is either binary or uses an unsupported text encoding.".to_owned()
            };
            self.saved.clone_from(&self.content);
            self.read_only = true;
        }
        self.image =
            preview.then(|| ImageView::open(path, is_svg(path).then_some(self.content.as_str())));
    }
}

impl VSCodeClone {
    pub(in crate::app) fn image_mode(&mut self, preview: bool) {
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.can_show_image())
        {
            tab.image_editor(preview);
            self.editor_focus_request = true;
            self.editor_cursor_restore = true;
        }
    }
    pub(in crate::app) fn image_zoom(&mut self, percent: u32) {
        if let Some(view) = self
            .tabs
            .get_mut(self.active_tab)
            .and_then(|t| t.image.as_mut())
        {
            view.change(
                (percent > 0).then_some(percent as f32 * 0.01),
                view.port * 0.5,
            );
            self.editor_focus_request = true;
        }
    }
    pub(in crate::app) fn image_step(&mut self, increase: bool) {
        if let Some(view) = self
            .tabs
            .get_mut(self.active_tab)
            .and_then(|t| t.image.as_mut())
        {
            view.step(increase, view.port * 0.5);
        }
    }
    pub(in crate::app) fn image_menu(&mut self, ui: &mut Ui, root: Rect, pos: Pos2) {
        let copy = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.image.as_ref())
            .is_some_and(|view| view.asset.size().is_some());
        let Some(action) = controls::context_menu(
            ui,
            root,
            pos,
            "image-menu",
            &[("Copy", "copy", "", copy)],
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        self.editor_context_menu = None;
        if action == "copy"
            && let Some(view) = self
                .tabs
                .get(self.active_tab)
                .and_then(|tab| tab.image.as_ref())
        {
            view.asset.copy(ui.ctx());
        }
        self.editor_focus_request = true;
    }
    pub(in crate::app) fn draw_image_viewer(&mut self, ui: &mut Ui, rect: Rect) {
        let group = self.grid.loaded == self.focused_editor_group;
        let focused = group
            && !self.command_palette
            && !self.terminal_focused
            && !self.explorer.focused
            && self.editor_context_menu.is_none();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let Some(view) = tab.image.as_mut() else {
            return;
        };
        if let Some(path) = tab.path.as_deref().filter(|p| is_svg(p))
            && view.source.as_ref() != Some(&tab.content)
        {
            view.refresh(path, Some(&tab.content));
        }
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let id = ui.scope_id().with(("media", tab.view_id));
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        if group {
            self.editor_focused = false;
        }
        if resp.clicked() || resp.drag_started() || (self.editor_focus_request && focused) {
            resp.request_focus();
            self.editor_focus_request = false;
        }
        let mut source = false;
        if let Some(size) = view.asset.size() {
            view.port = rect.size();
            view.clamp(size);
            let modifiers = controls::key_modifiers(ui.ctx());
            if resp.hovered() {
                let anchor = resp.hover_pos().unwrap_or(rect.center()) - rect.min;
                if resp.clicked() {
                    view.step(!modifiers.alt, view.port * 0.5);
                }
                let (delta, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
                if (zoom - 1.).abs() > 0.0001 {
                    view.change(Some(view.scale(size) * zoom), anchor);
                } else if modifiers.ctrl && delta.y != 0. {
                    view.change(Some(view.scale(size) * (delta.y * 0.002).exp()), anchor);
                } else {
                    view.offset -= delta;
                }
                ui.ctx().set_cursor_icon(if modifiers.alt {
                    egui::CursorIcon::ZoomOut
                } else {
                    egui::CursorIcon::ZoomIn
                });
            }
            if resp.dragged() {
                view.offset -= resp.drag_delta();
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if focused && resp.has_focus() {
                if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                    view.asset.copy(ui.ctx());
                }
                ui.input(|i| {
                    if i.key_pressed(Key::ArrowUp) {
                        view.offset.y -= 40.;
                    }
                    if i.key_pressed(Key::ArrowDown) {
                        view.offset.y += 40.;
                    }
                    if i.key_pressed(Key::ArrowLeft) {
                        view.offset.x -= 40.;
                    }
                    if i.key_pressed(Key::ArrowRight) {
                        view.offset.x += 40.;
                    }
                    if i.key_pressed(Key::PageUp) {
                        view.offset.y -= view.port.y * 0.9;
                    }
                    if i.key_pressed(Key::PageDown) {
                        view.offset.y += view.port.y * 0.9;
                    }
                    if i.key_pressed(Key::Home) {
                        view.offset.y = 0.;
                    }
                    if i.key_pressed(Key::End) {
                        view.offset.y = f32::MAX;
                    }
                });
            }
            view.clamp(size);
            let scale = view.scale(size);
            let image = Rect::from_min_size(
                (rect.min + view.origin(size)).round(),
                (size * scale).round(),
            );
            let port = Rect::from_min_size(rect.min, view.available(size));
            let img = p.with_clip_rect(p.clip_rect().intersect(port));
            let tile = if view.zoom.is_some() {
                16. * scale
            } else {
                16.
            };
            img.image(
                checker(ui.ctx(), &mut view.checker),
                image,
                Rect::from_min_size(Pos2::ZERO, image.size() / tile),
                Color32::WHITE,
            );
            view.asset.paint(
                &img,
                image,
                scale >= 3. && !tab.path.as_deref().is_some_and(is_svg),
            );
            controls::browser_scroll::bar(
                ui,
                id.with("vertical"),
                port,
                image.height(),
                &mut view.offset.y,
                true,
            );
            controls::browser_scroll::bar(
                ui,
                id.with("horizontal"),
                port,
                image.width(),
                &mut view.offset.x,
                false,
            );
        } else if !view.asset.pending(ui.ctx()) {
            p.text(
                rect.center() - Vec2::new(0., 24.),
                Align2::CENTER_CENTER,
                "An error occurred while loading the image.",
                font(14.),
                FG(),
            );
            let button =
                Rect::from_center_size(rect.center() + Vec2::new(0., 14.), Vec2::new(132., 26.));
            let open = ui
                .interact(button, id.with("source"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(
                button,
                4,
                if open.hovered() {
                    BUTTON_HOVER()
                } else {
                    BUTTON()
                },
            );
            p.text(
                button.center() - Vec2::new(0., 2.),
                Align2::CENTER_CENTER,
                "Open in Text Editor",
                font(12.),
                Color32::WHITE,
            );
            source = open.clicked();
        }
        if focused && resp.has_focus() {
            p.rect_stroke(
                rect,
                0,
                Stroke::new(1., controls::focus_border()),
                StrokeKind::Inside,
            );
        }
        if resp.secondary_clicked() {
            self.editor_context_menu = resp.interact_pointer_pos();
            self.mark_popup_open(ui.ctx());
        }
        if source {
            self.image_mode(false);
        }
    }
}

fn checker(ctx: &egui::Context, texture: &mut Option<egui::TextureHandle>) -> egui::TextureId {
    // Repeat one translucent tile, independent of the zoom and pixel density.
    let handle = texture.get_or_insert_with(|| {
        let mut pixels = egui::ColorImage::filled([16, 16], Color32::TRANSPARENT);
        for y in 0..16 {
            for x in 0..16 {
                if (x / 8 + y / 8) % 2 == 1 {
                    pixels[(x, y)] = if EDITOR_BG().r() < 90 {
                        Color32::from_gray(20)
                    } else {
                        mix(EDITOR_BG(), FG(), 0.07)
                    };
                }
            }
        }
        ctx.load_texture(
            "image-transparency",
            pixels,
            egui::TextureOptions::LINEAR_REPEAT,
        )
    });
    handle.id()
}
