use super::*;
use editor_layout::EditorLayout;
use viewport::Rows;

pub(super) fn tint(removed: bool, strong: bool) -> Color32 {
    if EDITOR_BG().r() > 140 {
        let color = if removed {
            Color32::from_rgb(235, 65, 61)
        } else {
            Color32::from_rgb(84, 185, 61)
        };
        mix(EDITOR_BG(), color, if strong { 0.32 } else { 0.13 })
    } else {
        match (removed, strong) {
            (true, true) => Color32::from_rgb(103, 49, 45),
            (false, true) => Color32::from_rgb(40, 74, 42),
            (true, false) => Color32::from_rgb(45, 25, 25),
            (false, false) => Color32::from_rgb(23, 35, 25),
        }
    }
}

pub(super) fn hatch(p: &egui::Painter, rect: Rect) {
    let clip = rect.intersect(p.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let p = p.with_clip_rect(clip);
    let h = rect.height();
    let mut x = rect.left() - h;
    let color = mix(EDITOR_BG(), EDITOR_FG(), 0.20);
    while x < rect.right() {
        p.line_segment(
            [Pos2::new(x, rect.bottom()), Pos2::new(x + h, rect.top())],
            Stroke::new(1., color),
        );
        x += 8.;
    }
}

impl Frame {
    pub(in crate::app) fn paint_background(
        &self,
        ui: &mut Ui,
        chrome: &EditorLayout,
        rows: &Rows,
        top: f32,
        offset: Vec2,
    ) {
        let p = ui
            .painter()
            .with_clip_rect(ui.clip_rect().intersect(self.rect));
        let left_text = self.left_text();
        let h = editor_line_height();
        let side = self.left.is_some();
        let left = self.left.unwrap_or(self.right);
        let left_line = self
            .left_selection
            .map_or(0, |(_, at)| line_col_at_char(&self.original, at).0);
        let text_x = left_text.left() - offset.x;
        let old_p = p.with_clip_rect(left_text.intersect(p.clip_rect()));
        if let Some(left) = self.left {
            p.rect_filled(left, 0, EDITOR_BG());
            vline(&p, self.rect, self.right.left(), BORDER());
            if top > self.rect.top() {
                hatch(
                    &p,
                    Rect::from_min_max(left_text.min, Pos2::new(left.right(), top)),
                );
            }
        }
        let start = (offset.y / h).floor() as usize;
        let count = (self.rect.height() / h).ceil() as usize + 2;
        let selections = self.left_selection.filter(|(a, b)| a != b).map(|(a, b)| {
            (
                line_col_at_char(&self.original, a.min(b)),
                line_col_at_char(&self.original, a.max(b)),
            )
        });
        let mut indent_row = 0;
        let mut previous_indent = 0;
        for (i, row) in self
            .alignment
            .rows
            .iter()
            .enumerate()
            .skip(start)
            .take(count)
        {
            let y = top + i as f32 * h - offset.y;
            let mid = y + h * 0.5;
            let band = |l: f32, r: f32| Rect::from_min_max(Pos2::new(l, y), Pos2::new(r, y + h));
            let old_band = band(left_text.left(), left.right());
            let new_band = band(chrome.text.left(), self.right.right());
            if row.hidden > 0 {
                for rect in self.left.into_iter().chain([self.right]) {
                    let gap = band(rect.left(), rect.right());
                    p.rect_filled(gap, 0, mix(EDITOR_BG(), FG(), 0.045));
                    let x = gap.left() + 30.;
                    for (glyph, dy) in [(icons::CHEVRON_UP, -4.), (icons::CHEVRON_DOWN, 4.)] {
                        p.text(
                            Pos2::new(x, mid + dy),
                            Align2::CENTER_CENTER,
                            glyph.to_string(),
                            font(13.),
                            FG_DIM(),
                        );
                    }
                    controls::label(
                        &p,
                        gap.shrink2(Vec2::new(60., 0.)),
                        &format!("{} hidden lines", row.hidden),
                        font(13.),
                        FG(),
                    );
                }
                continue;
            }
            if side && row.old == Some(left_line) && selections.is_none() {
                p.rect_filled(old_band, 0, LINE_HIGHLIGHT());
            }
            if let Some(index) = row.change {
                let change = &self.script.changes[index];
                let chars = self.highlights.get(&i);
                for (old, line, rect, shaped) in [
                    (true, row.old, old_band, &self.old_rows),
                    (false, row.new, new_band, rows),
                ] {
                    let Some(line) = line else {
                        if side {
                            hatch(&p, rect);
                        }
                        continue;
                    };
                    let full = if old {
                        change.new.is_empty()
                    } else {
                        change.old.is_empty()
                    };
                    let active =
                        (!old && line == self.cursor) || (old && line == left_line && side);
                    let mut color = tint(old, side && full);
                    if active {
                        color = if !old && !full && EDITOR_BG().r() < 140 {
                            Color32::from_rgb(38, 50, 40)
                        } else {
                            mix(color, LINE_HIGHLIGHT(), 0.15)
                        };
                    }
                    p.rect_filled(rect, 0, color);
                    let clip = p.with_clip_rect(rect.intersect(p.clip_rect()));
                    let x = rect.left() - offset.x;
                    let strong = tint(old, true);
                    if let Some(mark) = chars {
                        let ranges = if old { &mark.removed } else { &mark.added };
                        for range in ranges {
                            let a = x + shaped.x(i, range.start);
                            let continued = if old {
                                change.old.len() > change.new.len()
                            } else {
                                change.new.len() > change.old.len()
                            };
                            let b = if side && continued && Some(range) == ranges.last() {
                                rect.right()
                            } else {
                                x + shaped.x(i, range.end)
                            };
                            clip.rect_filled(band(a, b), 0, strong);
                        }
                    } else if !(side && full) {
                        let end = shaped.x(i, shaped.columns(i).end);
                        clip.rect_filled(band(x, x + end.max(3.)), 0, strong);
                    }
                    let x = if side && old {
                        left_text.left()
                    } else {
                        chrome.text.left()
                    };
                    p.text(
                        Pos2::new(x - 11., mid - 1.),
                        Align2::CENTER_CENTER,
                        if old { "−" } else { "+" },
                        editor_mono(),
                        FG_DIM(),
                    );
                }
            }
            if self.line_numbers {
                for (old, line, x, active) in [
                    (
                        true,
                        row.old,
                        if side {
                            left_text.left() - 16.
                        } else {
                            chrome.text.left() - 60.
                        },
                        left_line,
                    ),
                    (false, row.new, chrome.text.left() - 16., self.cursor),
                ] {
                    if let Some(line) = line {
                        p.text(
                            Pos2::new(x, mid - 1.),
                            Align2::RIGHT_CENTER,
                            (line + 1).to_string(),
                            editor_mono(),
                            if line == active && (!old || side) {
                                EDITOR_FG()
                            } else {
                                FG_DIM()
                            },
                        );
                    }
                }
            }
            if let Some(line) = row.old.filter(|_| side || row.change.is_some()) {
                let old = &self.old_rows;
                if self.guides
                    && let Some(placed) = old.galley.rows.get(line)
                {
                    let mut indent = 0;
                    for g in &placed.glyphs {
                        match g.chr {
                            ' ' => indent += 1,
                            '\t' => indent += self.tab_size - indent % self.tab_size,
                            _ => break,
                        }
                    }
                    if !placed.glyphs.is_empty() {
                        previous_indent = indent;
                        indent_row = i;
                    } else if i > indent_row {
                        indent = previous_indent;
                    }
                    let cell = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    for j in 0..indent / self.tab_size {
                        let x = text_x + (j * self.tab_size) as f32 * cell;
                        if x > left_text.right() {
                            break;
                        }
                        old_p.rect_filled(band(x, x + 1.), 0, Color32::from_white_alpha(37));
                    }
                }
                if let Some(((start, a), (end, b))) = selections
                    && (start..=end).contains(&line)
                {
                    let lo = if line == start { a } else { 0 };
                    let hi = if line == end { b } else { old.columns(i).end };
                    let last = if line == end { 0. } else { 8. };
                    old_p.rect_filled(
                        band(text_x + old.x(i, lo), text_x + old.x(i, hi) + last),
                        0,
                        SELECTION(),
                    );
                } else if self.left_focused
                    && line == left_line
                    && let Some((_, at)) = self.left_selection
                {
                    let col = line_col_at_char(&self.original, at).1;
                    let x = text_x + old.x(i, col);
                    old_p.rect_filled(band(x, x + 1.5), 0, EDITOR_FG());
                }
            }
        }
        old_p.galley(
            Pos2::new(text_x, top - offset.y),
            self.old_rows.galley.clone(),
            EDITOR_FG(),
        );
    }
}
