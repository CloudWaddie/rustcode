use super::*;
use controls::{label, scrollbar, text_width, tool_button};

const DOCS: &str = "https://code.visualstudio.com/docs/editing/workspaces/workspace-trust";

fn button(ui: &mut Ui, r: Rect, title: &str, primary: bool, focus: bool) -> bool {
    let response = ui
        .interact(
            r,
            ui.scope_id().with(("workspace-trust", title)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let bg = match (primary, response.hovered()) {
        (true, false) => BUTTON(),
        (true, true) => BUTTON_HOVER(),
        (false, true) => HOVER(),
        _ => PANEL_ALT(),
    };
    p.rect_filled(r, 4, bg);
    if !primary {
        p.rect_stroke(r, 4, Stroke::new(1., INPUT_BORDER()), StrokeKind::Inside);
    }
    if focus {
        p.rect_stroke(
            r.expand(2.),
            6,
            Stroke::new(1., ACCENT()),
            StrokeKind::Inside,
        );
    }
    p.text(
        r.center() - Vec2::Y,
        Align2::CENTER_CENTER,
        title,
        font(12.),
        if primary { Color32::WHITE } else { FG() },
    );
    response.clicked()
}

fn link(ui: &mut Ui, at: Pos2, text: &str, underline: bool) -> bool {
    let p = ui.painter();
    let r = Rect::from_min_size(
        at - Vec2::Y * 9.,
        Vec2::new(text_width(p, text, font(13.)), 18.),
    );
    let response = ui
        .interact(r, ui.scope_id().with(("trust-link", text)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    p.text(at, Align2::LEFT_CENTER, text, font(13.), LINK());
    if underline || response.hovered() {
        p.line_segment(
            [
                r.left_bottom() - Vec2::Y * 1.5,
                r.right_bottom() - Vec2::Y * 1.5,
            ],
            Stroke::new(1., LINK()),
        );
    }
    response.clicked()
}

impl VSCodeClone {
    pub(in crate::app) fn draw_terminal_trust(&mut self, ui: &mut Ui, root: Rect) {
        if !self.trust_dialog_open || !self.trust.terminal {
            return;
        }
        let ctx = ui.ctx().clone();
        let mut selected = None;
        if !std::mem::take(&mut self.trust.prompt_new) {
            ctx.input_mut(|i| {
                for event in &i.events {
                    let egui::Event::Key {
                        key,
                        modifiers,
                        pressed: true,
                        ..
                    } = event
                    else {
                        continue;
                    };
                    match key {
                        Key::Escape => selected = Some(1),
                        Key::Tab | Key::ArrowLeft | Key::ArrowRight => {
                            self.trust.selection = (self.trust.selection
                                + if modifiers.shift || *key == Key::ArrowLeft {
                                    2
                                } else {
                                    1
                                })
                                % 3
                        }
                        Key::Enter | Key::Space if modifiers.is_none() => {
                            selected = Some(self.trust.selection)
                        }
                        _ => {}
                    }
                }
            });
        }
        let id = egui::Id::unique("workspace-trust-terminal");
        let width = 450.0_f32.min((root.width() - 16.).max(1.));
        let multi = self.scope.multi();
        let question = if multi {
            "Do you trust the authors of the files in this workspace?"
        } else {
            "Do you trust the authors of the files in this folder?"
        };
        let title = ui
            .painter()
            .layout(question.into(), bold(13.), FG(), (width - 77.).max(1.));
        let body=ui.painter().layout("If you don't trust the authors of these files, we do not recommend continuing as the files may be malicious.".into(),font(13.),FG(),(width-75.).max(1.));
        let heading = ui.painter().layout(
            "Creating a terminal process requires executing code".into(),
            font(13.),
            FG(),
            (width - 75.).max(1.),
        );
        let extra = (title.rows.len() + body.rows.len() + heading.rows.len()).saturating_sub(4)
            as f32
            * 18.;
        let size = Vec2::new(
            width,
            224. + extra
                + if !self.trust.error.is_empty() {
                    28.
                } else {
                    0.
                },
        );
        let modal = egui::Modal::new(id)
            .frame(Frame::NONE)
            .backdrop_color(Color32::from_black_alpha(153))
            .area(
                egui::Modal::default_area(id)
                    .fade_in(false)
                    .default_size(size),
            );
        modal.show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter().clone();
            controls::popup(&p, r);
            let origin = r.min;
            let point = |x, y| origin + Vec2::new(x, y);
            if tool_button(
                ui,
                r.right_top() + Vec2::new(-20., 20.),
                icons::CLOSE,
                "Close (Escape)",
                false,
                true,
            ) {
                selected = Some(1);
            }
            p.text(
                point(25., 34.),
                Align2::CENTER_CENTER,
                icons::SHIELD.to_string(),
                font(23.),
                Color32::from_rgb(0x4d, 0xae, 0xff),
            );
            let mut y = 70. + 18. * (title.rows.len() - 1) as f32;
            p.galley(point(45., 26.), title, FG());
            y += 18. * (heading.rows.len() - 1) as f32;
            p.galley(
                point(45., y - 18. * (heading.rows.len() - 1) as f32),
                heading,
                FG(),
            );
            y += 31.;
            for row in &body.rows {
                let text = String::from_iter(row.glyphs.iter().map(|g| g.chr));
                p.text(point(45., y), Align2::LEFT_TOP, text, font(13.), FG());
                y += 19.;
            }
            let at = point(45., y + 6.);
            p.text(at, Align2::LEFT_CENTER, "See ", font(13.), FG());
            let x = text_width(&p, "See ", font(13.));
            if link(ui, at + Vec2::X * x, "our docs", true) {
                ctx.open_url(egui::OpenUrl::new_tab(DOCS));
            }
            p.text(
                at + Vec2::X * (x + text_width(&p, "our docs", font(13.))),
                Align2::LEFT_CENTER,
                " to learn more.",
                font(13.),
                FG(),
            );
            if !self.trust.error.is_empty() {
                label(
                    &p,
                    Rect::from_min_size(point(45., y + 20.), Vec2::new(width - 58., 25.)),
                    &self.trust.error,
                    font(12.),
                    ERROR(),
                );
            }
            let mut right = r.right() - 10.;
            let primary = if multi {
                "Trust Workspace & Continue"
            } else {
                "Trust Folder & Continue"
            };
            for (index, title) in [(2, primary), (1, "Cancel"), (0, "Manage")] {
                let w = if !multi {
                    [65., 59., 159.][index]
                } else {
                    text_width(&p, title, font(12.)).round() + 17.
                };
                let rect =
                    Rect::from_min_size(Pos2::new(right - w, r.bottom() - 35.), Vec2::new(w, 26.));
                if button(ui, rect, title, index == 2, self.trust.selection == index) {
                    selected = Some(index);
                }
                right -= w + 8.;
            }
        });
        if let Some(choice) = selected {
            self.resolve_terminal_permission(choice);
            ctx.request_repaint();
        }
    }
}
fn paragraph(p: &egui::Painter, top: Pos2, width: f32, text: &str, face: FontId, step: f32) -> f32 {
    let lines = p.layout(text.into(), face.clone(), FG(), width.max(12.));
    let mut y = top.y;
    for row in &lines.rows {
        let s = String::from_iter(row.glyphs.iter().map(|g| g.chr));
        p.text(Pos2::new(top.x, y), Align2::LEFT_TOP, s, face.clone(), FG());
        y += step;
    }
    y
}
fn status_color(trusted: bool) -> Color32 {
    if trusted {
        Color32::from_rgb(0x8d, 0xbe, 0x77)
    } else {
        Color32::from_rgb(0xfe, 0x4b, 0x4b)
    }
}

impl VSCodeClone {
    pub(in crate::app) fn draw_trust_editor(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 90. || rect.height() < 36. {
            return;
        }
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let trusted = self.workspace_trusted;
        let stack = rect.width() < 660.;
        let narrow = rect.width() < 490.;
        let width = rect.width();
        let inner = (width - 50.).min(964.).max(1.);
        let w = if stack { inner } else { (inner - 16.) / 2. };
        let card_h = if w < 260. {
            465.
        } else if w < 330. {
            395.
        } else if w < 400. {
            360.
        } else {
            330.
        };
        let main_h = 176. + if stack { card_h * 2. + 16. } else { card_h } + 32.;
        let total = main_h + 130. + self.trust.profile.grants.len() as f32 * 30.;
        if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos))) {
            self.trust.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let mut trust = false;
        ui.input(|i|{
            if i.key_pressed(Key::PageDown){self.trust.scroll+=rect.height()*0.9;}
            if i.key_pressed(Key::PageUp){self.trust.scroll-=rect.height()*0.9;}
            if i.key_pressed(Key::End){self.trust.scroll=total;}
            if i.key_pressed(Key::Home){self.trust.scroll=0.;}
            if i.events.iter().any(|event|matches!(event,egui::Event::Key{key:Key::Enter,modifiers,pressed:true,..} if modifiers.command&&!modifiers.alt&&!modifiers.shift)){
                trust=!trusted;
            }
        });
        self.trust.scroll = self.trust.scroll.clamp(0., (total - rect.height()).max(0.));
        let top = rect.top() - self.trust.scroll;
        let center = rect.center().x;
        let title = if trusted {
            "You are in a Trusted Workspace"
        } else {
            "You are in Restricted Mode"
        };
        let size = (if narrow { 18. } else { 24.0_f32 }).min(((width - 64.) / 19.).max(10.));
        let title_w = text_width(&p, title, bold(size));
        p.text(
            Pos2::new(center - title_w / 2. - 7., top + 54.),
            Align2::CENTER_CENTER,
            icons::SHIELD.to_string(),
            font(size + 5.),
            if trusted {
                status_color(true)
            } else {
                BUTTON()
            },
        );
        p.text(
            Pos2::new(center + 20., top + 54.),
            Align2::CENTER_CENTER,
            title,
            bold(size),
            FG(),
        );
        let caption = if trusted {
            "Code can run arbitrary code in this workspace."
        } else {
            "Code is in a restricted mode intended for safe code browsing."
        };
        if narrow {
            paragraph(
                &p,
                Pos2::new(rect.left() + 24., top + 82.),
                width - 48.,
                caption,
                font(12.),
                16.,
            );
        } else {
            p.text(
                Pos2::new(center, top + 97.),
                Align2::CENTER_CENTER,
                caption,
                font(13.),
                FG(),
            );
        }
        let links = Pos2::new(center - 125., top + if narrow { 132. } else { 116. });
        if link(ui, links, "Configure your settings", false) {
            self.open_settings();
        }
        let gap = links + Vec2::X * text_width(&p, "Configure your settings", font(13.));
        p.text(gap, Align2::LEFT_CENTER, " or ", font(13.), FG());
        if link(
            ui,
            gap + Vec2::X * text_width(&p, " or ", font(13.)),
            "learn more.",
            false,
        ) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(DOCS));
        }
        let multi = self.scope.multi();
        for i in 0..2 {
            let allowed = i == 0;
            let x = center - inner / 2. + if stack { 0. } else { i as f32 * (w + 16.) };
            let y = top + 176. + if stack { i as f32 * (card_h + 16.) } else { 0. };
            let card = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, card_h));
            if !card.intersects(rect) {
                continue;
            }
            if allowed == trusted {
                p.rect_stroke(card, 6, Stroke::new(2., BUTTON()), StrokeKind::Inside);
            }
            let heading = if allowed {
                if multi {
                    "In a Trusted Workspace"
                } else {
                    "In a Trusted Folder"
                }
            } else {
                "In Restricted Mode"
            };
            p.text(
                card.center_top() + Vec2::Y * 36.,
                Align2::CENTER_CENTER,
                heading,
                bold(if w < 260. { 13. } else { 16. }),
                FG(),
            );
            let padding = if w < 320. { 16. } else { 36. };
            let left = x + padding + 1.;
            let width = w - padding * 2.;
            let subject = if multi { "workspace" } else { "folder" };
            let description = if allowed {
                format!(
                    "You trust the authors of the files in the current {subject}. All features are enabled:"
                )
            } else {
                format!(
                    "You do not trust the authors of the files in the current {subject}. The following features are disabled:"
                )
            };
            let mut y = paragraph(
                &p,
                Pos2::new(left, y + 65.),
                width,
                &description,
                font(13.),
                18.,
            ) + 20.;
            let features = if allowed {
                [
                    "Tasks are allowed to run",
                    "Debugging is enabled",
                    "All workspace settings are applied",
                    "All enabled extensions are activated",
                ]
            } else {
                [
                    "Tasks are not allowed to run",
                    "Debugging is disabled",
                    "Some workspace settings are not applied",
                    "Extensions and language servers are restricted",
                ]
            };
            for feature in features {
                p.text(
                    Pos2::new(left + 8., y + 8.),
                    Align2::CENTER_CENTER,
                    if allowed { icons::CHECK } else { icons::CLOSE }.to_string(),
                    font(16.),
                    status_color(allowed),
                );
                y = paragraph(
                    &p,
                    Pos2::new(left + 22., y),
                    width - 22.,
                    feature,
                    font(if w < 260. { 12. } else { 14. }),
                    22.,
                ) + 6.;
            }
            if allowed && !trusted {
                let r = Rect::from_center_size(
                    card.center_bottom() - Vec2::Y * 62.,
                    Vec2::new(98., 26.),
                );
                if button(ui, r, "Trust", true, false) {
                    trust = true;
                }
                p.text(
                    r.center_bottom() + Vec2::Y * 13.,
                    Align2::CENTER_CENTER,
                    "Ctrl+Enter",
                    italic(11.),
                    FG(),
                );
            }
        }
        let divider = top + main_h;
        hline(&p, rect, divider, BORDER());
        let left = rect.left() + if narrow { 18. } else { 36. };
        p.text(
            Pos2::new(left, divider + 33.),
            Align2::LEFT_CENTER,
            "Trusted Folders & Workspaces",
            bold(13.),
            FG(),
        );
        let mut y = divider + 52.;
        let mut remove = None;
        if self.trust.profile.grants.is_empty() {
            let description = if trusted {
                "This workspace is trusted in this profile."
            } else {
                "You haven't trusted any folders or workspace files yet."
            };
            label(
                &p,
                Rect::from_min_max(
                    Pos2::new(left, y - 10.),
                    Pos2::new(rect.right() - 12., y + 10.),
                ),
                description,
                font(13.),
                FG(),
            );
        }
        for (i, grant) in self.trust.profile.grants.iter().enumerate() {
            let r = Rect::from_min_max(
                Pos2::new(left, y - 12.),
                Pos2::new(rect.right() - 24., y + 16.),
            );
            if r.is_positive() && r.intersects(rect) {
                let name = grant.label();
                let response = ui
                    .interact(r, ui.scope_id().with(("trust-entry", i)), Sense::hover())
                    .on_hover_text(&name);
                if response.hovered() {
                    p.rect_filled(r, 4, HOVER());
                }
                label(
                    &p,
                    Rect::from_min_max(r.min + Vec2::X * 6., r.max - Vec2::X * 36.),
                    &name,
                    font(13.),
                    FG(),
                );
                if tool_button(
                    ui,
                    r.right_center() - Vec2::X * 14.,
                    icons::CLOSE,
                    &format!("Remove trust for {name}"),
                    false,
                    true,
                ) {
                    remove = Some(grant.clone());
                }
            }
            y += 30.;
        }
        if let Some(id) = remove {
            self.change_grant(id, false);
        }
        let r = Rect::from_min_size(Pos2::new(left + 4., y + 24.), Vec2::new(82., 26.));
        if button(ui, r, "Add Folder", true, false)
            && let Some(path) = rfd::FileDialog::new()
                .set_title("Trust this folder and all of its subfolders")
                .pick_folder()
            && let Ok(dir) = path.canonicalize()
        {
            self.change_grant(Grant::Folder(dir), true);
        }
        if trust && self.trust_current() {
            ui.ctx().request_repaint();
        }
        if !self.trust.error.is_empty() {
            let err = Rect::from_min_max(rect.left_bottom() - Vec2::Y * 26., rect.max);
            p.rect_filled(err, 0, BG());
            label(
                &p,
                err.shrink2(Vec2::new(10., 2.)),
                &self.trust.error,
                font(12.),
                ERROR(),
            );
        }
        scrollbar(
            ui,
            ui.scope_id().with("trust-scroll"),
            rect,
            total,
            &mut self.trust.scroll,
        );
    }
}
