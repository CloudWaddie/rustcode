use super::*;

#[derive(Clone)]
pub(super) struct Drag {
    at: Pos2,
    column: bool,
    before: Vec<Span>,
}
fn color() -> Color32 {
    colors_over(
        EDITOR_BG(),
        themed("editor.selectionBackground", SELECTION()),
    )
}

impl EditorTab {
    pub(in crate::app) fn cursor_pointer(
        &mut self,
        ui: &mut Ui,
        port: Rect,
        origin: Pos2,
        rows: &viewport::Rows,
        old: Span,
        multi: bool,
        column: bool,
    ) {
        let (pressed, released, shift, pos) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.modifiers.shift,
                i.pointer.interact_pos(),
            )
        });
        if pressed && let Some(at) = pos.filter(|pos| port.contains(*pos)) {
            if column || multi {
                let before = self.selections(old.0, old.1);
                self.multi.remember(&before);
                self.multi.reset_motion();
                self.multi.mouse = Some(Drag {
                    at,
                    column: column || shift,
                    before,
                });
            } else {
                self.multi.clear();
            }
        }
        let Some(drag) = &self.multi.mouse else {
            return;
        };
        let point = pos.unwrap_or(drag.at);
        let doc = Index::new(&self.content);
        let row = |p: Pos2| {
            (((p.y - origin.y) / editor_line_height()).floor().max(0.) as usize)
                .min(rows.lines.len().saturating_sub(1))
        };
        let at = |r: usize, x: f32| {
            let line = rows
                .lines
                .get(r)
                .copied()
                .filter(|&l| l <= doc.last())
                .unwrap_or_else(|| {
                    rows.lines[r..]
                        .iter()
                        .copied()
                        .find(|&l| l <= doc.last())
                        .unwrap_or(doc.last())
                });
            (doc.start(line) + rows.column_at(r, x - origin.x)).min(doc.end(line))
        };
        let a = row(drag.at);
        let b = row(point);
        let mut next = vec![];
        if drag.column {
            for i in 0..=a.abs_diff(b).min(MAX - 1) {
                let line = if a <= b { a + i } else { a - i };
                if rows.lines.get(line).is_some_and(|&l| l > doc.last()) {
                    continue;
                }
                let col = at(line, point.x);
                if line != b && col == at(line, drag.at.x) && (point.x - drag.at.x).abs() > 4. {
                    continue;
                }
                next.push((at(line, drag.at.x), col));
            }
        } else {
            next.clone_from(&drag.before);
            let range = (at(a, drag.at.x), at(b, point.x));
            if let Some(i) = next.iter().position(|&s| {
                let (left, right) = ordered(s);
                (range.0 == range.1 && (left..=right).contains(&range.0))
                    || ordered(range) == (left, right)
            }) {
                if next.len() > 1 {
                    next.remove(i);
                }
            } else {
                next.push(range);
            }
        }
        if released {
            self.multi.mouse = None;
        }
        self.set_spans(next, false);
    }

    pub(in crate::app) fn paint_selections(
        &self,
        ui: &mut Ui,
        port: Rect,
        origin: Pos2,
        rows: &viewport::Rows,
        focused: bool,
    ) {
        let fill = color();
        ui.visuals_mut().selection.bg_fill = fill;
        if !self.multi.active() {
            return;
        }
        let h = editor_line_height();
        let doc = Index::new(&self.content);
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(port));
        for &s in &self.multi.extra {
            let (a, b) = ordered(s);
            let (first, from) = doc.position_in_line(a);
            let (last, to) = doc.position_in_line(b);
            if a != b {
                for line in first..=last {
                    let Some(begin) = rows.first(line) else {
                        continue;
                    };
                    let left = if line == first { from } else { 0 };
                    let right = if line == last {
                        to
                    } else {
                        doc.end(line) - doc.start(line)
                    };
                    for r in begin..begin + rows.count(line) {
                        let y = origin.y + r as f32 * h;
                        if y + h < port.top() || y > port.bottom() {
                            continue;
                        }
                        let x = origin.x + rows.x(r, left);
                        let end = origin.x + rows.x(r, right);
                        if end > x {
                            p.rect_filled(
                                Rect::from_min_max(Pos2::new(x, y), Pos2::new(end, y + h - 1.)),
                                2,
                                if focused {
                                    fill
                                } else {
                                    mix(fill, EDITOR_BG(), 0.55)
                                },
                            );
                        }
                    }
                }
            }
            if focused {
                let (line, col) = doc.position_in_line(s.1);
                if let Some(r) = rows.at(line, col) {
                    let at = origin + Vec2::new(rows.x(r, col), r as f32 * h);
                    if at.y + h >= port.top() && at.y < port.bottom() {
                        p.line_segment(
                            [at, at + Vec2::Y * (h - 1.)],
                            Stroke::new(1.5, EDITOR_FG()),
                        );
                    }
                }
            }
        }
    }
    pub(in crate::app) fn cursor_feedback(&mut self, ui: &mut Ui, port: Rect) {
        let Some((start, case, whole)) = self.multi.feedback else {
            return;
        };
        let duration = std::time::Duration::from_millis(1100);
        let Some(left) = duration.checked_sub(start.elapsed()) else {
            self.multi.feedback = None;
            return;
        };
        ui.ctx().request_repaint_after(left);
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let corner = port.right_top() - Vec2::X * 66.;
        p.rect_filled(
            Rect::from_min_size(corner, Vec2::new(66., 20.)),
            1,
            PANEL_ALT(),
        );
        for (i, (glyph, on)) in [
            (icons::CASE_SENSITIVE, case),
            (icons::WHOLE_WORD, whole),
            (icons::REGEX, false),
        ]
        .into_iter()
        .enumerate()
        {
            let center = corner + Vec2::new(12. + i as f32 * 21., 10.);
            if on {
                p.rect_filled(Rect::from_center_size(center, Vec2::splat(18.)), 2, HOVER());
            }
            p.text(
                center,
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(15.),
                if on { FG_BRIGHT() } else { FG_DIM() },
            );
        }
    }
}
