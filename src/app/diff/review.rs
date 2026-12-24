//! Readable unified hunks with keyboard navigation. Document coordinates
//! are kept independent of temporary padding and collapsed regions.
use super::*;

impl VSCodeClone {
    pub(super) fn draw_review(&mut self, ui: &mut Ui, rect: Rect) {
        let tab = &mut self.tabs[self.active_tab];
        let Some(state) = tab.diff_original.as_mut() else {
            return;
        };
        let groups = state.script.groups();
        let n = state
            .review
            .unwrap_or(0)
            .min(groups.len().saturating_sub(1));
        let Some(group) = groups.get(n) else {
            state.review = None;
            return;
        };
        let first = &state.script.changes[group.start];
        let last = &state.script.changes[group.end - 1];
        let from = first.old.start.saturating_sub(3);
        let to = (last.old.end + 3).min(state.script.old_count);
        let old = state.left.split('\n').collect::<Vec<_>>();
        let current = tab.content.split('\n').collect::<Vec<_>>();
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        p.rect_filled(rect, 0, EDITOR_BG());
        let h = editor_line_height();
        let mut y = rect.top() + h;
        let mut body = rect;
        body.min.y = y;
        let mut output = Vec::new();
        let mut a = from;
        let mut b = first.new.start.saturating_sub(3);
        for change in &state.script.changes[group.clone()] {
            while a < change.old.start {
                output.push((Some(a), Some(b), old[a]));
                a += 1;
                b += 1;
            }
            for r in change.old.clone() {
                output.push((Some(r), None, old[r]));
            }
            for r in change.new.clone() {
                output.push((None, Some(r), current[r]));
            }
            a = change.old.end;
            b = change.new.end;
        }
        while a < to {
            output.push((Some(a), Some(b), old[a]));
            a += 1;
            b += 1;
        }
        let height = output.len() as f32 * h;
        if ui.rect_contains_pointer(body) {
            state.review_offset -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        state.review_offset = state
            .review_offset
            .clamp(0., (height - body.height()).max(0.));
        y -= state.review_offset;
        let label = format!(
            "{}/{}: @@ -{},{} +{},{} @@",
            n + 1,
            groups.len(),
            first.new.start + 1,
            last.new.end - first.new.start,
            first.old.start + 1,
            last.old.end - first.old.start
        );
        let title = Rect::from_min_size(rect.min, Vec2::new(rect.width(), h));
        p.rect_stroke(title, 0, Stroke::new(1., LINK()), StrokeKind::Inside);
        controls::label(
            &p,
            title.shrink2(Vec2::new(10., 0.)),
            &label,
            editor_mono(),
            EDITOR_FG(),
        );
        let clip = p.with_clip_rect(body.intersect(p.clip_rect()));
        for (left, right, text) in output {
            let line = Rect::from_min_size(Pos2::new(body.left(), y), Vec2::new(body.width(), h));
            y += h;
            if !line.intersects(body) {
                continue;
            }
            let mut numbers = line;
            numbers.max.x = body.left() + 108.;
            if left.is_none() || right.is_none() {
                clip.rect_filled(line, 0, paint::tint(right.is_none(), false));
                clip.rect_filled(numbers, 0, paint::tint(right.is_none(), true));
                clip.text(
                    numbers.right_center(),
                    Align2::LEFT_CENTER,
                    if right.is_none() { "−" } else { "+" },
                    editor_mono(),
                    FG_DIM(),
                );
            }
            for (at, x) in [(left, 44.), (right, 98.)] {
                if let Some(i) = at {
                    clip.text(
                        line.left_center() + Vec2::X * x,
                        Align2::RIGHT_CENTER,
                        (i + 1).to_string(),
                        editor_mono(),
                        FG_DIM(),
                    );
                }
            }
            clip.text(
                line.left_center() + Vec2::X * 118.,
                Align2::LEFT_CENTER,
                text,
                editor_mono(),
                EDITOR_FG(),
            );
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with(("review", tab.view_id)),
            body,
            height,
            &mut state.review_offset,
        );
        if controls::tool_button(
            ui,
            title.right_center() - Vec2::X * 13.,
            icons::CLOSE,
            "Close Accessible Diff Viewer (Escape)",
            false,
            true,
        ) {
            state.review = None;
            self.editor_focus_request = true;
        }
    }
}
