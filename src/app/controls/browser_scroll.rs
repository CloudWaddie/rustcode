//! Chromium-style scroll tracks shared by document and image previews.
use super::*;
pub(in crate::app) const WIDTH: f32 = 15.;

/// The track starts just outside the viewport. Both axes may be visible.
pub(in crate::app) fn bar(
    ui: &mut Ui,
    id: egui::Id,
    port: Rect,
    content: f32,
    offset: &mut f32,
    vertical: bool,
) {
    let side = if vertical {
        port.height()
    } else {
        port.width()
    };
    let limit = (content - side).max(0.);
    *offset = offset.clamp(0., limit);
    if limit <= 0. || side < 38. {
        return;
    }
    let origin = if vertical {
        port.right_top()
    } else {
        port.left_bottom()
    };
    let to_point = |along: f32, across: f32| {
        if vertical {
            origin + Vec2::new(across, along)
        } else {
            origin + Vec2::new(along, across)
        }
    };
    let coord = |pos: Pos2| {
        if vertical {
            pos.y - origin.y
        } else {
            pos.x - origin.x
        }
    };
    let track = Rect::from_min_max(origin, to_point(side, WIDTH));
    let runway = side - 36.;
    let size = (runway * side / content)
        .round()
        .clamp(16_f32.min(runway), runway);
    let travel = runway - size;
    let start = 18. + (*offset / limit * travel).round();
    let thumb = Rect::from_min_max(to_point(start, 3.), to_point(start + size, 12.));
    let response = ui.interact(track, id, Sense::click_and_drag());
    let previous = *offset;
    if let Some(pos) = response.interact_pointer_pos() {
        let here = coord(pos);
        if response.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let anchor = if thumb.contains(from) {
                coord(from) - start
            } else {
                size / 2.
            };
            ui.data_mut(|d| d.insert_temp(id, anchor));
        }
        if response.dragged() {
            let anchor = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(size / 2.);
            *offset = ((here - 18. - anchor) / travel.max(1.)).clamp(0., 1.) * limit;
        } else if response.clicked() {
            let delta = if here < WIDTH {
                -40.
            } else if here > side - WIDTH {
                40.
            } else if here < start {
                -side * 0.9
            } else if here > start + size {
                side * 0.9
            } else {
                0.
            };
            *offset = (*offset + delta).clamp(0., limit);
        }
    }
    if previous != *offset {
        ui.ctx().request_repaint();
    }
    let p = ui.painter();
    let color = if response.dragged() {
        FG_DIM()
    } else if response.hovered() {
        mix(EDITOR_BG(), FG(), 0.6)
    } else {
        mix(EDITOR_BG(), FG(), 0.46)
    };
    p.rect_filled(track, 0, EDITOR_BG());
    p.rect_filled(thumb, 5, color);
    for (edge, sign) in [(0., 1.), (side, -1.)] {
        p.add(egui::Shape::convex_polygon(
            vec![
                to_point(edge + sign * 6., 7.5),
                to_point(edge + sign * 11., 2.5),
                to_point(edge + sign * 11., 12.5),
            ],
            color,
            Stroke::NONE,
        ));
    }
}
