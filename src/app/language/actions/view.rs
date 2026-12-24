use super::*;
use controls::{label, popup, scrollbar, text_width};
const ROW: f32 = 24.;
const HEADERS: [&str; 8] = [
    "Quick Fix",
    "Extract",
    "Inline",
    "Move",
    "Rewrite",
    "Refactor",
    "Source Action",
    "More Actions...",
];

impl Item {
    fn icon(&self) -> (char, Color32) {
        if matches!(self.owner, Owner::Editor(_)) {
            (icons::SPARKLE, FG())
        } else if self.group() == 6 {
            (icons::FILE, FG())
        } else if is(&self.kind, "refactor") {
            ('\u{eb65}', FG())
        } else {
            (
                icons::LIGHTBULB,
                themed("editorLightBulb.foreground", Color32::from_rgb(255, 204, 0)),
            )
        }
    }
    fn binding(&self) -> &'static str {
        if self.kind == "source.organizeImports" {
            "Shift+Alt+O"
        } else {
            ""
        }
    }
}
impl Actions {
    fn step(&mut self, key: Key) {
        let list = self.visible();
        if list.is_empty() {
            return;
        }
        let n = list.len();
        let at = list.iter().position(|&i| i == self.selected).unwrap_or(0);
        self.selected = list[match key {
            Key::ArrowUp => (at + n - 1) % n,
            Key::ArrowDown => (at + 1) % n,
            Key::Home => 0,
            Key::End => n - 1,
            Key::PageDown => (at + 7).min(n - 1),
            Key::PageUp => at.saturating_sub(7),
            _ => at,
        }];
        self.show_selection = true;
        self.opening = false;
    }
    pub(in crate::app) fn bulb(&self) -> (char, Color32) {
        let auto = self.items.iter().any(|item| item.preferred);
        let ai = self
            .items
            .iter()
            .any(|item| matches!(item.owner, Owner::Editor(_)));
        let icon = if ai {
            '\u{ec1f}'
        } else if auto {
            '\u{eb13}'
        } else {
            icons::LIGHTBULB
        };
        let color = if auto {
            themed(
                "editorLightBulbAutoFix.foreground",
                Color32::from_rgb(117, 190, 255),
            )
        } else {
            themed("editorLightBulb.foreground", Color32::from_rgb(255, 204, 0))
        };
        (icon, color)
    }
}

impl VSCodeClone {
    pub(in crate::app) fn action_keys(&mut self, ctx: &egui::Context) {
        let keys = ctx.input_mut(|i| {
            let mut keys = vec![];
            i.events.retain(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if !controls::is_modifier(*key) {
                        keys.push((*key, modifiers.shift));
                    }
                    false
                }
                egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut => false,
                _ => true,
            });
            keys
        });
        for (key, shift) in keys {
            if !self.code_actions.active {
                break;
            }
            match key {
                Key::Escape => self.dismiss_code_actions(),
                Key::Enter if self.code_actions.pending.is_empty() => {
                    self.pick_code_action(self.code_actions.selected)
                }
                Key::Tab => {
                    self.code_actions
                        .step(if shift { Key::ArrowUp } else { Key::ArrowDown })
                }
                _ => self.code_actions.step(key),
            }
        }
    }
    fn action_anchor(&self, root: Rect) -> Pos2 {
        self.code_actions
            .anchor
            .or(self.editor_cursor_pos)
            .unwrap_or_else(|| root.center())
    }
    pub(in crate::app) fn draw_code_actions(&mut self, ui: &mut Ui, root: Rect) {
        if !self.code_actions.active
            && self.code_actions.empty.is_none()
            && self.code_actions.resolve.is_none()
        {
            return;
        }
        let at = self.action_anchor(root);
        let p = ui.painter().clone();
        let id = ui.scope_id().with("editor-actions");
        let state = &mut self.code_actions;
        let loading = !state.pending.is_empty() || state.resolve.is_some();
        if loading || state.items.is_empty() {
            if let Some((_, reason)) = state.empty {
                let width = (text_width(&p, reason, font(13.)) + 14.).min(root.width() - 8.);
                let left = at.x.clamp(
                    root.left() + 4.,
                    (root.right() - width - 4.).max(root.left() + 4.),
                );
                let y = if at.y < root.top() + 32. {
                    at.y + editor_line_height() + 3.
                } else {
                    at.y - 30.
                };
                let rect = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, 26.));
                p.rect_filled(
                    rect,
                    4,
                    themed("inputValidation.infoBackground", PANEL_ALT()),
                );
                p.rect_stroke(
                    rect,
                    4,
                    Stroke::new(1., themed("inputValidation.infoBorder", LINK())),
                    StrokeKind::Inside,
                );
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    reason,
                    font(13.),
                    FG(),
                );
                if ui.input(|i| {
                    i.pointer.any_pressed()
                        || i.events
                            .iter()
                            .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
                }) {
                    state.empty = None;
                }
            } else if loading
                && state
                    .started
                    .is_some_and(|t| t.elapsed() > Duration::from_millis(380))
            {
                let rect =
                    Rect::from_min_size(at + Vec2::Y * editor_line_height(), Vec2::new(156., 27.));
                popup(&p, rect);
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Loading code actions…",
                    font(12.),
                    FG(),
                );
            }
            return;
        }
        let mut rows = Vec::new();
        let mut last = None;
        let mut width = 130f32;
        let headings = self.custom_setting("editor.codeActionWidget.showHeaders", true);
        let state = &mut self.code_actions;
        for index in state.visible() {
            let item = &state.items[index];
            if headings && last != Some(item.group()) {
                last = Some(item.group());
                rows.push((Some(HEADERS[item.group()]), index));
            }
            width = width.max(
                52. + text_width(&p, &item.title, font(13.))
                    + if item.binding().is_empty() {
                        0.
                    } else {
                        11. + text_width(&p, item.binding(), font(13.))
                    },
            );
            rows.push((None, index));
        }
        if rows.is_empty() {
            return;
        }
        let toggle = state.items.iter().any(|i| i.disabled.is_some());
        let footer = if toggle { 29. } else { 0. };
        let full = rows.len() as f32 * ROW;
        let width = width.ceil().min((root.width() - 12.).max(24.));
        let below = at.y + editor_line_height() + 2.;
        let above = (at.y - root.top() - 8.).max(0.);
        let available = (root.bottom() - below - 6.).max(0.);
        let wanted = full + 10. + footer;
        let down = available >= wanted || available >= above;
        let height = wanted
            .min(if down { available } else { above })
            .min(root.height() * 0.7);
        if height < ROW + footer + 10. {
            return;
        }
        let top = if down { below } else { at.y - height - 2. };
        let left = at.x.clamp(
            root.left() + 6.,
            (root.right() - width - 6.).max(root.left() + 6.),
        );
        let bounds = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));
        if !state.opening
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_none_or(|pos| !bounds.contains(pos))
            })
        {
            self.dismiss_code_actions();
            return;
        }
        state.opening = false;
        ui.interact(bounds, id, Sense::click());
        popup(&p, bounds);
        let port = Rect::from_min_max(
            bounds.min + Vec2::splat(5.),
            bounds.max - Vec2::new(5., 5. + footer),
        );
        if ui.rect_contains_pointer(bounds) {
            state.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        if state.show_selection
            && let Some(i) = rows
                .iter()
                .position(|&(head, index)| head.is_none() && index == state.selected)
        {
            let y = i as f32 * ROW;
            state.scroll = state.scroll.max(y + ROW - port.height()).min(y);
        }
        state.show_selection = false;
        state.scroll = state.scroll.clamp(0., (full - port.height()).max(0.));
        let clip = p.with_clip_rect(port);
        let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
        let mut pick = None;
        for (row, (heading, index)) in rows.into_iter().enumerate() {
            let r = Rect::from_min_size(
                port.min + Vec2::Y * (row as f32 * ROW - state.scroll),
                Vec2::new(port.width(), ROW),
            );
            if !port.intersects(r) {
                continue;
            }
            if let Some(title) = heading {
                clip.text(
                    r.left_center() + Vec2::new(6., if row == 0 { -1. } else { 1. }),
                    Align2::LEFT_CENTER,
                    title,
                    bold(11.),
                    FG_DIM(),
                );
                continue;
            }
            let item = &state.items[index];
            let response = ui.interact(r.intersect(port), id.with(index), Sense::click());
            if response.hovered() && moved {
                state.selected = index;
            }
            if response.clicked() {
                pick = Some(index);
            }
            if let Some(reason) = &item.disabled {
                response.on_hover_text(reason);
            }
            let selected = index == state.selected;
            if selected {
                clip.rect_filled(r, 4, themed("editorActionList.focusBackground", ACTIVE()));
                clip.rect_stroke(
                    r,
                    4,
                    Stroke::new(1., themed("menu.selectionBorder", ACCENT())),
                    StrokeKind::Inside,
                );
            }
            let (glyph, color) = item.icon();
            let fg = if item.disabled.is_some() {
                FG_DIM()
            } else {
                FG()
            };
            clip.text(
                r.left_center() + Vec2::new(12., 0.),
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(12.),
                color,
            );
            let mut text = r.shrink2(Vec2::new(6., 0.));
            text.min.x = r.left() + 24.;
            if !item.binding().is_empty() {
                clip.text(
                    r.right_center() - Vec2::new(16., 1.),
                    Align2::RIGHT_CENTER,
                    item.binding(),
                    font(13.),
                    FG_DIM(),
                );
                text.max.x -= text_width(&p, item.binding(), font(13.)) + 14.;
            }
            label(
                &clip,
                text.translate(-2. * Vec2::Y),
                &item.title,
                font(13.),
                fg,
            );
        }
        scrollbar(ui, id.with("scroll"), port, full, &mut state.scroll);
        if toggle {
            let r = Rect::from_min_max(
                Pos2::new(port.left(), port.bottom() + 5.),
                bounds.max - Vec2::new(5., 3.),
            );
            p.hline(r.x_range(), r.top(), Stroke::new(1., BORDER()));
            let text = if state.disabled {
                "Hide Disabled"
            } else {
                "Show Disabled"
            };
            p.text(
                r.left_center() + Vec2::new(26., 0.),
                Align2::LEFT_CENTER,
                text,
                font(12.),
                LINK(),
            );
            let response = ui
                .interact(r, id.with("disabled"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                state.disabled = !state.disabled;
                if !state.disabled && state.items[state.selected].disabled.is_some() {
                    state.selected = state.visible().first().copied().unwrap_or(0);
                }
            }
        }
        if let Some(which) = pick {
            self.pick_code_action(which);
        }
    }
}
