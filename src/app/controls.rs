//! Shared primitives for the chrome. Measure actual galleys so that long
//! workspace names, Unicode, custom DPI and system fonts all get the same layout.
use super::*;
pub(super) mod browser_scroll;

/// egui's consume_key intentionally ignores extra Shift/Alt modifiers.
/// Prompt fields must leave Shift+Enter available to the multiline editor.
pub(super) fn take_plain_key(input: &mut egui::InputState, key: Key) -> bool {
    let before = input.events.len();
    input.events.retain(|event| {
        !matches!(event, egui::Event::Key { key: pressed, pressed: true, modifiers, .. }
            if *pressed == key && modifiers.is_none())
    });
    before != input.events.len()
}

/// A key may be released before the frame is drawn. Use the modifiers
/// recorded at the press, especially when scanning or restoring many tabs.
pub(super) fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::AltLeft
            | Key::AltRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

fn shortcut_modifiers(events: &[egui::Event]) -> Option<egui::Modifiers> {
    // winit can batch the modifier down, the letter, and the release into
    // one frame. The first event precedes the modifier becoming active.
    events.iter().find_map(|event| match event {
        egui::Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } if !is_modifier(*key) => Some(*modifiers),
        _ => None,
    })
}

pub(super) fn key_modifiers(ctx: &egui::Context) -> egui::Modifiers {
    ctx.input(|i| shortcut_modifiers(&i.events).unwrap_or(i.modifiers))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_the_letter_in_a_batched_shortcut() {
        use egui::Modifiers as M;
        let key = |key, modifiers, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let keys = [
            key(Key::ControlLeft, M::NONE, true),
            key(Key::AltRight, M::CTRL, true),
            key(Key::Enter, M::CTRL | M::ALT, true),
            key(Key::ControlLeft, M::ALT, false),
        ];
        assert_eq!(shortcut_modifiers(&keys), Some(M::CTRL | M::ALT));
        assert!(shortcut_modifiers(&keys[..2]).is_none());
        assert!(!is_modifier(Key::H));
    }
}

pub(super) fn text_width(p: &egui::Painter, text: &str, id: FontId) -> f32 {
    p.layout_no_wrap(text.to_owned(), id, FG()).rect.width()
}

pub(super) fn label(p: &egui::Painter, rect: Rect, text: &str, id: FontId, color: Color32) -> bool {
    styled_label(p, rect, text, id, color, false)
}

/// Use the same face for both states so keeping an editor open doesn't change its width.
pub(super) fn styled_label(
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    id: FontId,
    color: Color32,
    italic: bool,
) -> bool {
    if !rect.is_positive() {
        return true;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), id, color);
    for section in &mut job.sections {
        section.format.italics = italic;
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = p.layout_job(job);
    let elided = galley.elided;
    p.with_clip_rect(rect).galley(
        rect.left_center() - Vec2::new(0.0, galley.size().y * 0.5),
        galley,
        color,
    );
    elided
}

/// Draw a platform shortcut right-to-left and return the left edge.
pub(super) fn keycaps(p: &egui::Painter, right: Pos2, keys: &str, color: Color32) -> f32 {
    let mut x = right.x;
    for (chord_index, chord) in keys.split_whitespace().rev().enumerate() {
        if chord_index > 0 {
            x -= 6.0;
        }
        for (index, key) in chord.rsplit('+').enumerate() {
            if index > 0 {
                p.text(
                    Pos2::new(x - 7.0, right.y),
                    Align2::CENTER_CENTER,
                    "+",
                    font(11.0),
                    color,
                );
                x -= 13.0;
            }
            let w = (text_width(p, key, font(11.0)).ceil() + 10.0).max(24.0);
            let cap = Rect::from_min_size(Pos2::new(x - w, right.y - 9.0), Vec2::new(w, 18.0));
            p.rect_filled(cap, 3, HOVER());
            p.rect_stroke(cap, 3, Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
            p.text(
                cap.center() - Vec2::Y,
                Align2::CENTER_CENTER,
                key,
                font(11.0),
                color,
            );
            x -= w;
        }
    }
    x
}

pub(super) fn popup(p: &egui::Painter, rect: Rect) {
    let shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 2,
        color: Color32::from_black_alpha(75),
    };
    p.add(shadow.as_shape(rect, CornerRadius::same(8)));
    p.rect_filled(rect, 8, PANEL_ALT());
    p.rect_stroke(rect, 8, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
}

pub(super) fn focus_border() -> Color32 {
    mix(BG(), ACCENT(), 0.7)
}
/// A scroll thumb for virtualized lists. Call after drawing the rows so the
/// thumb wins hit-testing without making the row labels narrower.
pub(super) fn scrollbar(ui: &mut Ui, id: egui::Id, port: Rect, height: f32, offset: &mut f32) {
    if !port.is_positive() || height <= port.height() {
        *offset = 0.;
        return;
    }
    let track = Rect::from_min_max(Pos2::new(port.right() - 10., port.top()), port.max);
    let h =
        (port.height() * port.height() / height).clamp(18.0_f32.min(port.height()), port.height());
    let max = height - port.height();
    *offset = offset.clamp(0., max);
    let top = port.top() + *offset / max * (port.height() - h);
    let thumb = Rect::from_min_size(Pos2::new(track.left(), top), Vec2::new(track.width(), h));
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let mut changed = false;
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.drag_started() {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let grab = if thumb.contains(start) {
                start.y - top
            } else {
                h * 0.5
            };
            ui.data_mut(|d| d.insert_temp(id, grab));
        }
        if resp.dragged() || (resp.clicked() && !thumb.contains(pos)) {
            let grab = if resp.clicked() {
                h * 0.5
            } else {
                ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(h * 0.5)
            };
            *offset =
                ((pos.y - port.top() - grab) / (port.height() - h).max(1.)).clamp(0., 1.) * max;
            changed = true;
        }
    }
    if ui.rect_contains_pointer(port) || resp.dragged() {
        let amount = if resp.dragged() {
            0.58
        } else if resp.hovered() {
            0.48
        } else {
            0.31
        };
        ui.painter()
            .rect_filled(thumb, 0, mix(BG(), FG_DIM(), amount));
    }
    if changed {
        ui.ctx().request_repaint();
    }
}

#[derive(Clone, Default)]
struct ListState {
    selected: Option<usize>,
    scroll: f32,
}

pub(super) type MenuItem<'a> = (&'a str, &'a str, &'a str, bool);

/// Context menus are drawn at the root, never inside a clipped editor or
/// sidebar. Actions use a stable id; an empty result dismisses the menu.
pub(super) fn context_menu<'a>(
    ui: &mut Ui,
    root: Rect,
    anchor: Pos2,
    salt: &str,
    items: &[MenuItem<'a>],
    opening: bool,
) -> Option<&'a str> {
    let p = ui.painter().clone();
    let id = ui.scope_id().with(salt);
    let mut state = if opening {
        ListState::default()
    } else {
        ui.data(|d| d.get_temp::<ListState>(id)).unwrap_or_default()
    };
    let mut width = match salt {
        "shortcut-context" => 369.,
        "tab-context" => 348.,
        "editor-context" => 339.,
        "image-menu" => 162.,
        "notebook-layout" => 297.,
        "notebook-cell" => 330.,
        "group-actions" => 313.,
        "settings-filters" => 250.,
        "setting-options" => 320.,
        "panel-popup" => 162.,
        "ext-menu" => 271.,
        "ext-manage" => 400.,
        "test-menu" => 226.,
        "test-filter-menu" => 286.,
        "scm-file" => 267.,
        "scm-commit" => 225.,
        "scm-view" => 194.,
        _ => 205.0_f32,
    };
    let mut height = 0.0_f32;
    let mut rows = Vec::with_capacity(items.len());
    for (title, action, keys, _) in items {
        let row_height = if *action == "sep" { 11. } else { 24. };
        width = width.max(text_width(&p, title, font(13.)) + text_width(&p, keys, font(13.)) + 80.);
        rows.push((height, row_height));
        height += row_height;
    }
    width = width.min((root.width() - 12.).max(10.)).ceil();
    let outer_height = (height + 10.).min((root.height() - 12.).max(10.));
    let min = Pos2::new(
        anchor
            .x
            .min(root.right() - width - 6.)
            .max(root.left() + 6.),
        anchor
            .y
            .min(root.bottom() - outer_height - 6.)
            .max(root.top() + 6.),
    );
    let popup_rect = Rect::from_min_size(min, Vec2::new(width, outer_height));
    let port = popup_rect.shrink(5.);
    let mut result = None;
    if ui.input(|i| i.key_pressed(Key::Escape))
        || (!opening
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| !popup_rect.contains(pos))
            }))
    {
        return Some("");
    }
    let next = ui.input(|i| i.key_pressed(Key::ArrowDown));
    let previous = ui.input(|i| i.key_pressed(Key::ArrowUp));
    let home = ui.input(|i| i.key_pressed(Key::Home));
    let end = ui.input(|i| i.key_pressed(Key::End));
    if next || previous || home || end {
        let indices = items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.3 && item.1 != "sep")
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if !indices.is_empty() {
            let index = state
                .selected
                .and_then(|i| indices.iter().position(|j| *j == i));
            let selected = if home {
                0
            } else if end {
                indices.len() - 1
            } else if next {
                index.map_or(0, |j| (j + 1) % indices.len())
            } else {
                index
                    .unwrap_or(0)
                    .checked_sub(1)
                    .unwrap_or(indices.len() - 1)
            };
            state.selected = Some(indices[selected]);
            let (y, h) = rows[indices[selected]];
            state.scroll = state.scroll.max(y + h - port.height()).min(y).max(0.);
        }
    }
    if ui.rect_contains_pointer(port) {
        state.scroll = (state.scroll - ui.input(|i| i.smooth_scroll_delta.y))
            .clamp(0., (height - port.height()).max(0.));
    }
    ui.interact(root, id.with("backdrop"), Sense::click());
    popup(&p, popup_rect);
    let p = p.with_clip_rect(port);
    for (i, (title, action, keys, enabled)) in items.iter().enumerate() {
        let (y, h) = rows[i];
        let row = Rect::from_min_size(
            port.min + Vec2::new(0., y - state.scroll.round()),
            Vec2::new(port.width(), h),
        );
        if !row.intersects(port) {
            continue;
        }
        if *action == "sep" {
            hline(&p, row.shrink2(Vec2::new(7., 0.)), row.center().y, BORDER());
            continue;
        }
        let resp = ui.interact(row.intersect(port), id.with(i), Sense::click());
        if *enabled && resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
            state.selected = Some(i);
        }
        let selected = state.selected == Some(i) && *enabled;
        if selected {
            p.rect_filled(row, 4, ACTIVE());
        }
        let color = if *enabled {
            if selected { FG_BRIGHT() } else { FG() }
        } else {
            FG_DISABLED()
        };
        let keys_w = text_width(&p, keys, font(13.));
        let title = if let Some(title) = title.strip_prefix("✓ ") {
            p.text(
                row.left_center() + Vec2::X * 12.,
                Align2::CENTER_CENTER,
                icons::CHECK.to_string(),
                font(14.),
                color,
            );
            title
        } else {
            *title
        };
        let title_rect = Rect::from_min_max(
            row.min + Vec2::new(26., -1.),
            row.max - Vec2::new(37. + keys_w, 1.),
        );
        label(&p, title_rect, title, font(13.), color);
        if *keys == ">" {
            p.text(
                row.right_center() - Vec2::X * 15.,
                Align2::CENTER_CENTER,
                icons::CHEVRON_RIGHT.to_string(),
                font(13.),
                color,
            );
        } else if !keys.is_empty() {
            p.text(
                row.right_center() - Vec2::new(25., 1.),
                Align2::RIGHT_CENTER,
                *keys,
                font(13.),
                if *enabled { FG_DIM() } else { FG_DISABLED() },
            );
        }
        if *enabled && (resp.clicked() || (selected && ui.input(|i| i.key_pressed(Key::Enter)))) {
            result = Some(*action);
        }
    }
    scrollbar(ui, id.with("scroll"), port, height, &mut state.scroll);
    if result.is_none() {
        ui.data_mut(|d| d.insert_temp(id, state));
    }
    result
}

pub(super) fn search_field(
    ui: &mut Ui,
    area: Rect,
    text: &mut String,
    id: egui::Id,
    hint: &str,
    padding: f32,
    focus: bool,
    error: &str,
) -> bool {
    ui.painter().rect_filled(area, 4, BG());
    if focus {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            )));
        state.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
    }
    let bounds = Rect::from_min_max(
        area.min + Vec2::new(7., 2.),
        area.max - Vec2::new(padding, 2.),
    );
    let field = ui
        .scope_builder(
            UiBuilder::new()
                .max_rect(bounds)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(bounds.intersect(ui.clip_rect()));
                ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        .lock_focus(true)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .font(font(13.))
                        .text_color(FG())
                        .hint_text(hint)
                        .desired_width(bounds.width().max(1.)),
                )
            },
        )
        .inner;
    let border = if !error.is_empty() {
        Color32::from_rgb(244, 135, 113)
    } else if field.has_focus() {
        focus_border()
    } else {
        INPUT_BORDER()
    };
    ui.painter()
        .rect_stroke(area, 4, Stroke::new(1., border), StrokeKind::Inside);
    let changed = field.changed();
    if !error.is_empty() {
        field.on_hover_text(error);
    }
    changed
}

pub(super) fn tool_button(
    ui: &mut Ui,
    center: Pos2,
    icon: char,
    title: &str,
    active: bool,
    enabled: bool,
) -> bool {
    let rect = Rect::from_center_size(center, Vec2::splat(21.));
    let resp = ui
        .interact(rect, ui.scope_id().with(("tool", title)), Sense::click())
        .on_hover_text(title);
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 4, mix(BG(), ACCENT(), 0.47));
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, 4, HOVER());
    }
    let fg = if enabled {
        FG()
    } else {
        mix(PANEL_ALT(), FG(), 0.38)
    };
    if icon == '\0' {
        for (dy, w) in [(-4., 9.), (0., 12.), (4., 6.)] {
            p.line_segment(
                [center + Vec2::new(-5., dy), center + Vec2::new(-5. + w, dy)],
                Stroke::new(1., fg),
            );
        }
    } else {
        p.text(
            center,
            Align2::CENTER_CENTER,
            icon.to_string(),
            font(16.),
            fg,
        );
    }
    enabled && resp.clicked()
}
