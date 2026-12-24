use super::*;
use controls::{focus_border, label, popup, scrollbar, text_width};
use egui::Painter;

enum Action {
    Close(Option<usize>),
    Cancel,
    Menu(Pos2),
    Expand,
}

impl Severity {
    fn icon(self) -> (char, Color32) {
        match self {
            Self::Info => (
                icons::INFO,
                themed("notificationsInfoIcon.foreground", LINK()),
            ),
            Self::Warning => (
                icons::WARNING,
                themed("notificationsWarningIcon.foreground", WARNING()),
            ),
            Self::Error => (
                icons::ERROR,
                themed("notificationsErrorIcon.foreground", ERROR()),
            ),
        }
    }
}

fn icon(ui: &mut Ui, p: &Painter, id: egui::Id, at: Pos2, glyph: char, tip: &str) -> bool {
    let r = Rect::from_center_size(at, Vec2::splat(21.));
    let hit = ui
        .interact(r.intersect(p.clip_rect()), id.with(tip), Sense::click())
        .on_hover_text(tip);
    if hit.hovered() {
        p.rect_filled(r, 4, HOVER());
    }
    p.text(
        at,
        Align2::CENTER_CENTER,
        glyph.to_string(),
        font(16.),
        FG_DIM(),
    );
    hit.clicked()
}
fn button(
    ui: &mut Ui,
    p: &Painter,
    id: egui::Id,
    r: Rect,
    title: &str,
    primary: bool,
    focus: bool,
) -> bool {
    let hit = ui.interact(r.intersect(p.clip_rect()), id, Sense::click());
    let bg = if primary {
        if hit.hovered() {
            BUTTON_HOVER()
        } else {
            BUTTON()
        }
    } else if hit.hovered() {
        HOVER()
    } else {
        themed("button.secondaryBackground", PANEL_ALT())
    };
    p.rect_filled(r, 4, bg);
    if !primary {
        p.rect_stroke(r, 4, Stroke::new(1., BORDER()), StrokeKind::Inside);
    }
    if focus {
        p.rect_stroke(
            r.expand(2.),
            5,
            Stroke::new(1., focus_border()),
            StrokeKind::Inside,
        );
    }
    p.with_clip_rect(p.clip_rect().intersect(r.shrink(3.)))
        .text(
            r.center() - Vec2::Y,
            Align2::CENTER_CENTER,
            title,
            font(12.),
            if primary { Color32::WHITE } else { FG() },
        );
    hit.clicked()
}

impl Notice {
    fn extra_line(&self) -> bool {
        !self.actions.is_empty()
            || self.progress.as_ref().is_some_and(|p| p.cancellable)
            || (self.expanded && !self.source.is_empty())
    }
    fn height(&self, p: &Painter, width: f32) -> f32 {
        let text = if self.expanded {
            p.layout(
                self.message.clone(),
                font(13.),
                FG(),
                (width - 110.).max(40.),
            )
            .size()
            .y
            .min(185.)
            .max(16.)
        } else {
            16.
        };
        20. + text + if self.extra_line() { 34. } else { 0. }
    }

    fn row(&self, ui: &mut Ui, p: &Painter, r: Rect, center: bool) -> Option<Action> {
        let id = ui.scope_id().with(("notice", self.key));
        let hovered = ui.rect_contains_pointer(r.intersect(p.clip_rect()));
        let response = ui.interact(r.intersect(p.clip_rect()), id, Sense::click());
        let bottom = r.bottom() - 7.;
        let mut action = None;
        let y = r.top() + 17.;
        let fg = themed("notifications.foreground", FG());
        let (glyph, color) = self.severity.icon();
        p.text(
            Pos2::new(r.left() + 17., y),
            Align2::CENTER_CENTER,
            glyph.to_string(),
            font(16.),
            color,
        );
        let mut right = r.right() - 6.;
        let mut tool = |glyph, tip, result| {
            let pos = Pos2::new(right - 11., y);
            if icon(ui, p, id, pos, glyph, tip) {
                action = Some(result);
            }
            right -= 22.;
        };
        if self.progress.is_none() {
            tool(icons::CLOSE, "Clear Notification", Action::Close(None));
        }
        if !self.owner.is_empty() {
            tool(
                icons::SETTINGS_GEAR,
                "Manage Notification",
                Action::Menu(Pos2::new(r.right() - 40., y + 12.)),
            );
        }
        let long = self.message.contains('\n')
            || text_width(p, &self.message, font(13.)) > r.width() - 95.;
        if long || self.expanded || (center && hovered && !self.source.is_empty()) {
            tool(
                if self.expanded {
                    icons::CHEVRON_UP
                } else {
                    icons::CHEVRON_DOWN
                },
                if self.expanded {
                    "Collapse Notification"
                } else {
                    "Expand Notification"
                },
                Action::Expand,
            );
        }
        let left = r.left() + 33.;
        if self.expanded {
            let galley = p.layout(
                self.message.clone(),
                font(13.),
                fg,
                (right - left - 3.).max(1.),
            );
            let end = if self.extra_line() {
                bottom - 28.
            } else {
                bottom
            };
            p.with_clip_rect(p.clip_rect().intersect(Rect::from_min_max(
                Pos2::new(left, r.top()),
                Pos2::new(right, end),
            )))
            .galley(Pos2::new(left, r.top() + 9.), galley, fg);
        } else {
            let line = Rect::from_min_max(Pos2::new(left, y - 11.), Pos2::new(right, y + 11.));
            label(
                p,
                line,
                &self.message.replace(['\r', '\n'], " "),
                font(13.),
                fg,
            );
        }
        if self.extra_line() {
            let mut x = r.right() - 7.;
            let y = bottom - 26.;
            let choices = if self.progress.as_ref().is_some_and(|v| v.cancellable) {
                vec![if self.progress.as_ref().is_some_and(|pr| pr.cancelled) {
                    "Cancelling…"
                } else {
                    "Cancel"
                }]
            } else {
                self.actions.iter().map(String::as_str).collect::<Vec<_>>()
            };
            let mut width = 0.;
            let count = choices
                .iter()
                .take_while(|title| {
                    width += text_width(p, title, font(12.)) + 23.;
                    width < r.width() * 0.77
                })
                .count()
                .max(1)
                .min(choices.len());
            if count < choices.len() {
                if icon(
                    ui,
                    p,
                    id,
                    Pos2::new(x - 11., y + 13.),
                    icons::ELLIPSIS,
                    "More Actions",
                ) {
                    action = Some(Action::Menu(Pos2::new(x, y)));
                }
                x -= 25.;
            }
            for (i, title) in choices.iter().take(count).enumerate().rev() {
                let w = (text_width(p, title, font(12.)).ceil() + 19.)
                    .min((x - r.left() - 12.).max(30.));
                let rect = Rect::from_min_size(Pos2::new(x - w, y), Vec2::new(w, 26.));
                if button(ui, p, id.with(i), rect, title, i == 0, false) {
                    action = Some(if self.progress.is_some() {
                        Action::Cancel
                    } else {
                        Action::Close(Some(i))
                    });
                }
                x -= w + 4.;
            }
            if !self.source.is_empty() && x > left + 40. {
                let rect = Rect::from_min_max(Pos2::new(left, y), Pos2::new(x - 6., bottom));
                label(
                    p,
                    rect,
                    &format!("Source: {}", self.source),
                    font(12.),
                    FG_DIM(),
                );
            }
        }
        if let Some(progress) = &self.progress {
            let (left, right) = if let Some(f) = progress.fraction {
                (r.left(), r.left() + r.width() * f)
            } else {
                let t = ui.input(|i| (i.time * 0.6).fract() as f32);
                ui.ctx().request_repaint();
                let x = r.left() + (r.width() - 72.) * t;
                (x, x + 72.)
            };
            p.hline(
                left..=right,
                r.bottom() - 2.,
                Stroke::new(2., themed("progressBar.background", ACCENT())),
            );
        }
        if action.is_none() && response.clicked() && (long || !self.source.is_empty()) {
            action = Some(Action::Expand);
        }
        action
    }

    fn dialog(
        &self,
        ui: &mut Ui,
        root: Rect,
        focus: &mut usize,
        scroll: &mut f32,
        first: bool,
    ) -> Option<Action> {
        let p = ui.painter().clone();
        let id = ui.scope_id().with(("modal", self.key));
        ui.interact(root, id.with("block"), Sense::click());
        p.rect_filled(root, 0, Color32::from_black_alpha(95));
        let mut buttons = self.actions.iter().map(|s| s.as_str()).collect::<Vec<_>>();
        if buttons.is_empty() {
            buttons.push("OK");
        } else if self.close.is_none() {
            buttons.push("Cancel");
        }
        let count = buttons.len();
        let width = 480_f32.min((root.width() - 32.).max(100.));
        let title = p.layout(self.message.clone(), bold(14.), FG_BRIGHT(), width - 80.);
        let info = p.layout(self.detail.clone(), font(13.), FG(), width - 80.);
        let height = title.size().y
            + if self.detail.is_empty() {
                0.
            } else {
                info.size().y + 10.
            }
            + 96.;
        let area = Rect::from_center_size(
            root.center(),
            Vec2::new(width, height.min(root.height() - 12.)),
        );
        popup(&p, area);
        let (glyph, color) = self.severity.icon();
        p.text(
            area.min + Vec2::new(27., 30.),
            Align2::CENTER_CENTER,
            glyph.to_string(),
            font(26.),
            color,
        );
        let x = area.left() + 52.;
        let p = p.with_clip_rect(area);
        let y = area.top() + 20.;
        let offset = title.size().y + 10.;
        p.galley(Pos2::new(x, y), title, FG());
        if !self.detail.is_empty() {
            let port = Rect::from_min_max(
                Pos2::new(x, y + offset),
                Pos2::new(area.right() - 10., area.bottom() - 53.),
            );
            if port.is_positive() {
                if ui.rect_contains_pointer(area) {
                    *scroll -= ui.input(|i| i.smooth_scroll_delta.y);
                }
                if ui.input(|i| i.key_pressed(Key::PageUp)) {
                    *scroll -= port.height();
                }
                if ui.input(|i| i.key_pressed(Key::PageDown)) {
                    *scroll += port.height();
                }
                scrollbar(ui, id.with("scroll"), port, info.size().y, scroll);
                p.with_clip_rect(port)
                    .galley(Pos2::new(x, y + offset - *scroll), info, FG());
            }
        }
        let pressed = |key| !first && ui.input(|i| i.key_pressed(key));
        if pressed(Key::Escape) {
            return Some(Action::Close(self.close));
        }
        if pressed(Key::Tab) || pressed(Key::ArrowLeft) || pressed(Key::ArrowRight) {
            let reverse = pressed(Key::ArrowLeft) || ui.input(|i| i.modifiers.shift);
            *focus = (*focus + if reverse { count - 1 } else { 1 }) % count;
        }
        let mut result = (pressed(Key::Enter) || pressed(Key::Space)).then_some(*focus);
        let mut right = area.right() - 20.;
        let limit = ((width - 40.) / count as f32 - 7.).max(16.);
        for (i, title) in buttons.iter().enumerate() {
            let w = (text_width(&p, title, font(12.)) + 24.).max(78.).min(limit);
            let r =
                Rect::from_min_size(Pos2::new(right - w, area.bottom() - 45.), Vec2::new(w, 26.));
            if button(ui, &p, id.with(i), r, title, i == 0, *focus == i) {
                result = Some(i);
            }
            right -= w + 7.;
        }
        result.map(|i| Action::Close((i < self.actions.len()).then_some(i)))
    }
}
impl VSCodeClone {
    pub(in crate::app) fn draw_notifications(&mut self, ui: &mut Ui, root: Rect) {
        self.notices.status(self.notification_center_open);
        let width = 452_f32.min((root.width() - 16.).max(80.));
        let p = ui.painter().clone();
        let id = ui.scope_id().with("notification-center");
        let mut result = None;
        if self.notification_center_open {
            let mut header_action = None;
            let items = self
                .notices
                .messages
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, n)| !n.dialog && !n.window())
                .collect::<Vec<_>>();
            let height = items.iter().map(|(_, n)| n.height(&p, width)).sum::<f32>();
            let h = height.min((root.height() * 0.60 - 35.).max(48.));
            let bottom = root.bottom() - 36.;
            let area = Rect::from_min_size(
                Pos2::new(root.right() - width - 8., bottom - h - 35.),
                Vec2::new(width, 35. + h),
            );
            ui.interact(area, id, Sense::click());
            popup(&p, area);
            let header = Rect::from_min_size(area.min, Vec2::new(width, 35.));
            let title = if items.is_empty() {
                "NO NEW NOTIFICATIONS"
            } else {
                "NOTIFICATIONS"
            };
            label(
                &p,
                header.shrink2(Vec2::new(10., 0.)),
                title,
                font(11.),
                FG(),
            );
            let at = header.right_center();
            if icon(
                ui,
                &p,
                id,
                at - Vec2::X * 16.,
                icons::CHEVRON_DOWN,
                "Hide Notifications",
            ) {
                header_action = Some("notice-hide");
            }
            if icon(
                ui,
                &p,
                id,
                at - Vec2::X * 40.,
                if self.notices.quiet {
                    icons::BELL
                } else {
                    icons::BELL_SLASH
                },
                "Toggle Do Not Disturb Mode",
            ) {
                header_action = Some("notice-dnd");
            }
            if !items.is_empty()
                && icon(
                    ui,
                    &p,
                    id,
                    at - Vec2::X * 64.,
                    icons::CLEAR_ALL,
                    "Clear All Notifications",
                )
            {
                header_action = Some("notice-clear");
            }
            if self.notices.menu.is_none()
                && !self.notices.modal()
                && ui.input(|i| {
                    i.key_pressed(Key::Escape)
                        || i.pointer.any_pressed()
                            && i.pointer.interact_pos().is_some_and(|pos| {
                                !area.contains(pos) && pos.y < root.bottom() - 28.
                            })
                })
            {
                header_action = Some("notice-hide");
            }
            let port = Rect::from_min_max(header.left_bottom(), area.max);
            if ui.rect_contains_pointer(port) {
                self.notices.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            self.notices.scroll = self.notices.scroll.clamp(0., (height - h).max(0.));
            let clipped = p.with_clip_rect(port);
            let mut top = port.top() - self.notices.scroll.round();
            for (i, n) in items {
                let height = n.height(&p, width);
                let r = Rect::from_min_size(Pos2::new(area.left(), top), Vec2::new(width, height));
                top += height;
                if r.intersects(port) {
                    clipped.hline(r.x_range(), r.top(), Stroke::new(1., BORDER()));
                    if let Some(action) = n.row(ui, &clipped, r, true) {
                        result = Some((i, action));
                    }
                }
            }
            scrollbar(
                ui,
                id.with("scroll"),
                port,
                height,
                &mut self.notices.scroll,
            );
            if let Some(action) = header_action {
                self.notification_action(action);
                result = None;
            }
        } else {
            let mut bottom = root.bottom() - 36.;
            let x = root.right() - width - 8.;
            for (i, n) in self
                .notices
                .messages
                .iter_mut()
                .enumerate()
                .rev()
                .filter(|(_, m)| m.toast.is_some())
                .take(3)
            {
                let height = n.height(&p, width);
                let r =
                    Rect::from_min_size(Pos2::new(x, bottom - height), Vec2::new(width, height));
                if r.top() < root.top() + 10. {
                    break;
                }
                bottom = r.top() - 8.;
                if ui.rect_contains_pointer(r) {
                    n.toast = Some(Instant::now());
                }
                popup(&p, r);
                p.rect_filled(
                    r.shrink(1.),
                    7,
                    themed("notifications.background", PANEL_ALT()),
                );
                if let Some(action) = n.row(ui, &p.with_clip_rect(r), r, false) {
                    result = Some((i, action));
                }
            }
        }
        if let Some((key, at)) = self.notices.menu {
            if let Some(i) = self.notices.messages.iter().position(|m| m.key == key) {
                let n = &self.notices.messages[i];
                let muted = self.notices.muted.contains(&n.owner);
                let title = format!(
                    "{} Notifications from '{}'",
                    if muted { "Enable" } else { "Turn Off" },
                    n.source
                );
                let entries = n
                    .actions
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (s.as_str(), i.to_string()))
                    .collect::<Vec<_>>();
                let mut menu = entries
                    .iter()
                    .map(|(title, action)| (*title, action.as_str(), "", true))
                    .collect::<Vec<_>>();
                if !menu.is_empty() {
                    menu.push(("", "sep", "", true));
                }
                menu.push((&title, "mute", "", true));
                if let Some(selected) = controls::context_menu(
                    ui,
                    root,
                    at,
                    "notification-settings",
                    &menu,
                    self.popup_opening_this_frame(ui.ctx()),
                ) {
                    if selected == "mute" {
                        let owner = n.owner.clone();
                        if !self.notices.muted.remove(&owner) {
                            self.notices.muted.insert(owner.clone());
                            for m in &mut self.notices.messages {
                                if m.owner == owner && m.severity != Severity::Error {
                                    m.toast = None;
                                }
                            }
                        }
                    } else if let Ok(choice) = selected.parse::<usize>() {
                        result = Some((i, Action::Close(Some(choice))));
                    }
                    self.notices.menu = None;
                }
            } else {
                self.notices.menu = None;
            }
        }
        if let Some((i, n)) = self
            .notices
            .messages
            .iter()
            .enumerate()
            .find(|(_, n)| n.dialog)
        {
            let first = self.notices.dialog_key != n.key;
            if first {
                self.notices.dialog_key = n.key;
                self.notices.focus = if n.review.is_some() { 1 } else { 0 };
                self.notices.dialog_scroll = 0.;
                ui.ctx().memory_mut(|m| m.stop_text_input());
            }
            result = n
                .dialog(
                    ui,
                    root,
                    &mut self.notices.focus,
                    &mut self.notices.dialog_scroll,
                    first,
                )
                .map(|a| (i, a));
        }
        let Some((i, action)) = result else { return };
        let n = &mut self.notices.messages[i];
        match action {
            Action::Close(choice) => {
                let n = self.notices.messages.remove(i);
                let dialog = n.dialog;
                self.notification_reply(n, choice);
                if dialog && !self.notices.modal() && self.notices.restore_editor {
                    self.editor_focus_request = true;
                }
            }
            Action::Cancel => {
                if let Some(progress) = &mut n.progress
                    && !progress.cancelled
                {
                    progress.cancelled = true;
                    self.extension_host
                        .send_to(&n.owner, &json!({"type":"progressCancel","id":n.request}));
                }
            }
            Action::Expand => n.expanded = !n.expanded,
            Action::Menu(pos) => {
                self.notices.menu = Some((n.key, pos));
                self.mark_popup_open(ui.ctx());
            }
        }
        ui.ctx().request_repaint();
    }
}
