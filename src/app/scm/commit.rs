use super::*;

impl VSCodeClone {
    pub(super) fn commit_box(&mut self, ui: &mut Ui, repo: &Repository, area: Rect) -> f32 {
        let id = commit_id(&repo.root);
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(area));
        let (x, y, w) = (area.left(), area.top(), area.width());
        let input_width = (w - 43.).max(1.);
        let message = self.scm.messages.entry(repo.root.clone()).or_default();
        let hint = format!("Message (Ctrl+Enter to commit on “{}”)", repo.on_branch());
        let lines = if message.is_empty() {
            1
        } else {
            p.layout(message.to_owned(), font(13.), FG(), input_width)
                .rows
                .len()
                .clamp(1, 6)
        };
        let height = (26. + (lines - 1) as f32 * 16.).min((area.height() - 36.).max(26.));
        let field = rect(x, y, w, height);
        let input = rect(x + 7., y + 5., input_width, height - 9.);
        p.rect_filled(field, 4, BG());
        let requested = std::mem::take(&mut self.scm.view.want_focus);
        if requested {
            ui.memory_mut(|m| m.request_focus(id));
            self.editor_focused = false;
            self.editor_focus_request = false;
        }
        let focus = ui.interact(
            rect(x, y, w - 30., height),
            id.with("frame"),
            Sense::click(),
        );
        if focus.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let response = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(input)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(input));
                    egui::ScrollArea::vertical()
                        .id_salt(id)
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(message)
                                    .id(id)
                                    .frame(Frame::NONE)
                                    .margin(Margin::ZERO)
                                    .font(font(13.))
                                    .text_color(FG())
                                    .desired_rows(1)
                                    .desired_width(input_width),
                            )
                        })
                        .inner
                },
            )
            .inner;
        if message.is_empty() {
            label(
                &p,
                rect(x + 7., y - 1., input_width - 7., 26.),
                &hint,
                font(13.),
                FG_DIM(),
            );
        }
        if requested {
            response.request_focus();
            ui.ctx().request_repaint();
        }
        let focus = requested || response.has_focus();
        p.rect_stroke(
            field,
            4,
            Stroke::new(
                1.,
                if focus {
                    controls::focus_border()
                } else {
                    INPUT_BORDER()
                },
            ),
            StrokeKind::Inside,
        );
        response.on_hover_text(hint);
        let ai = ui
            .interact(
                rect(area.right() - 26., y + 2., 22., 22.),
                id.with("suggest"),
                Sense::click(),
            )
            .on_hover_text("Draft a commit message in Chat");
        if ai.hovered() {
            p.rect_filled(ai.rect, 4, HOVER());
        }
        p.text(
            ai.rect.center(),
            Align2::CENTER_CENTER,
            icons::SPARKLE.to_string(),
            font(16.),
            FG_DIM(),
        );
        if ai.clicked() {
            let changes = repo
                .entries
                .iter()
                .filter(|e| !repo.staged() || e.index())
                .take(80)
                .map(|e| {
                    format!(
                        "{} {}",
                        e.label(),
                        e.path.strip_prefix(&repo.root).unwrap_or(&e.path).display()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            if self.chat_input.is_empty() {
                self.chat_input = format!(
                    "Suggest a concise commit message based on these changed file names. Ask for context if needed.\n\n{changes}"
                );
            } else {
                self.notify("You already have a draft in Chat.");
            }
            self.focus_chat();
        }
        let top = field.bottom() + 9.;
        if top + 26. > area.bottom() || !self.custom_setting("git.showActionButton", true) {
            return top;
        }
        let bounds = rect(x, top, w, 26.);
        let action = if let Some(active) = &self.scm.running {
            (icons::SYNC, format!("{}…", active.job.label()), "", false)
        } else if !repo.entries.is_empty() || repo.merge.is_some() {
            (icons::CHECK, "Commit".into(), "commit", true)
        } else if repo.upstream.is_empty() && !repo.head.is_empty() {
            (
                icons::CLOUD_UPLOAD,
                "Publish Branch".into(),
                "publish",
                true,
            )
        } else if repo.ahead + repo.behind > 0 {
            (
                icons::SYNC,
                format!("Sync Changes {}↓ {}↑", repo.behind, repo.ahead),
                "sync",
                true,
            )
        } else {
            (icons::CHECK, "Commit".into(), "commit", false)
        };
        let split = action.2 == "commit";
        let main = rect(x, top, if split { w - 26. } else { w }, 26.);
        let button = ui
            .interact(main, id.with("git-action"), Sense::click())
            .on_hover_text(if split {
                "Commit (Ctrl+Enter)".to_owned()
            } else {
                action.1.clone()
            });
        let fill = if !action.3 {
            mix(BG(), BUTTON(), 0.48)
        } else if button.hovered() {
            BUTTON_HOVER()
        } else {
            BUTTON()
        };
        p.rect_filled(bounds, 4, fill);
        let center = main.center();
        let len = text_width(&p, &action.1, font(12.));
        let start = center.x - len * 0.5 - 9.;
        let fg = if action.3 { Color32::WHITE } else { FG_DIM() };
        let cp = p.with_clip_rect(main);
        cp.text(
            Pos2::new(start + 8., center.y),
            Align2::CENTER_CENTER,
            action.0.to_string(),
            font(16.),
            fg,
        );
        cp.text(
            Pos2::new(start + 19., center.y - 0.5),
            Align2::LEFT_CENTER,
            action.1,
            font(12.),
            fg,
        );
        if action.3 && button.clicked() {
            self.scm_command(action.2);
        }
        if split {
            let more = rect(main.right(), top, 26., 26.);
            let response = ui
                .interact(more, id.with("commit-options"), Sense::click())
                .on_hover_text("More Commit Actions");
            if response.hovered() {
                p.rect_filled(more, 4, BUTTON_HOVER());
            }
            p.line_segment(
                [
                    Pos2::new(more.left() + 0.5, top + 5.),
                    Pos2::new(more.left() + 0.5, top + 21.),
                ],
                Stroke::new(1., Color32::from_white_alpha(128)),
            );
            p.text(
                more.center(),
                Align2::CENTER_CENTER,
                icons::CHEVRON_DOWN.to_string(),
                font(15.),
                Color32::WHITE,
            );
            if response.clicked() {
                self.open_scm_menu(ui, more.left_bottom(), Target::Commit);
            }
        }
        bounds.bottom() + 5.
    }
}
