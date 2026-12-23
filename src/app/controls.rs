//! Shared primitives for the chrome. Measure actual galleys so that long
//! workspace names, Unicode, custom DPI and system fonts all get the same layout.
use super::*;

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
