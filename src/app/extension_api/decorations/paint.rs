//! Decorations use logical document coordinates. Resolve their geometry
//! against the same shaped, wrapped rows that handle mouse and caret input.
use super::*;
use egui::{
    pos2,
    text::{ByteIndex, LayoutJob},
    vec2,
};
use std::collections::BTreeSet;

struct Span {
    start: (usize, usize),
    end: (usize, usize),
    style: Rc<Style>,
    hover: Rc<str>,
}

#[derive(Default)]
struct Attachments {
    width: f32,
    inline: bool,
    entries: Vec<(usize, bool)>,
}

#[derive(Default)]
pub(in crate::app) struct Plan {
    spans: Vec<Span>,
    // Events are (byte, starts, span id). End events precede starts.
    events: Vec<(usize, bool, usize)>,
    order: Vec<usize>,
    max_line: Vec<usize>,
    notes: BTreeMap<(usize, usize), Attachments>,
    gaps: Vec<(usize, f32)>,
}

fn icon(p: &egui::Painter, texture: &egui::TextureHandle, rect: Rect) {
    let source = texture.resolution_vec2();
    let scale = (rect.size() / source).min_elem();
    p.image(
        texture.id(),
        Rect::from_center_size(rect.center(), source * scale),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
}
impl Plan {
    pub(super) fn add(&mut self, index: &Index<'_>, item: &Item, style: Rc<Style>) {
        if index.text.get(item.bytes.clone()).is_none() {
            return;
        }
        let mut bytes = item.bytes.clone();
        let a = index.position(bytes.start);
        let b = index.position(bytes.end);
        let (mut start, mut end) = (index.position_in_line(a), index.position_in_line(b));
        if style.whole {
            start.1 = 0;
            end.1 = index.end(end.0) - index.start(end.0);
            bytes = index.byte(index.start(start.0))..index.byte(index.end(end.0));
        }
        let id = self.spans.len();
        if style.text.visible() && !bytes.is_empty() {
            self.events.push((bytes.start, true, id));
            self.events.push((bytes.end, false, id));
        }
        for (pos, byte, slot, before) in [
            (start, bytes.start, &style.before, true),
            (end, bytes.end, &style.after, false),
        ] {
            if let Some(attachment) = slot {
                let note = self.notes.entry(pos).or_default();
                note.inline = byte < index.byte(index.end(pos.0));
                note.entries.push((id, before));
                note.width += attachment.total();
                if note.inline {
                    self.gaps.push((byte, attachment.total()));
                }
            }
        }
        self.spans.push(Span {
            start,
            end,
            style,
            hover: item.hover.clone(),
        });
        self.order.push(id);
    }
    pub(super) fn finish(&mut self) {
        self.order.sort_by_key(|&i| self.spans[i].start);
        let mut last = 0;
        for &id in &self.order {
            last = last.max(self.spans[id].end.0);
            self.max_line.push(last);
        }
        self.events.sort_unstable();
        self.gaps.sort_by_key(|g| g.0);
    }
    pub(in crate::app) fn gaps(&self) -> &[(usize, f32)] {
        &self.gaps
    }
    pub(in crate::app) fn apply(&self, job: &mut LayoutJob) {
        if self.events.is_empty() {
            return;
        }
        let mut events = self.events.iter().copied().peekable();
        let mut active = BTreeSet::new();
        let mut out = Vec::with_capacity(job.sections.len() + self.events.len());
        for section in job.sections.drain(..) {
            let mut start = section.byte_range.start.0;
            let end = section.byte_range.end.0;
            while start < end {
                while let Some(&(_, open, i)) = events.peek().filter(|(at, _, _)| *at <= start) {
                    if open {
                        active.insert(i);
                    } else {
                        active.remove(&i);
                    }
                    events.next();
                }
                let until = end.min(events.peek().map_or(end, |&(at, _, _)| at));
                let mut part = section.clone();
                part.byte_range = ByteIndex(start)..ByteIndex(until);
                if start != section.byte_range.start.0 {
                    part.leading_space = 0.;
                }
                for &i in active.iter().rev().take(64).rev() {
                    self.spans[i].style.text.apply(&mut part.format);
                }
                out.push(part);
                start = until;
            }
        }
        job.sections = out;
    }
    pub(in crate::app) fn ruler(&self, p: &egui::Painter, rect: Rect, at: impl Fn(usize) -> f32) {
        for span in &self.spans {
            let Some(color) = span.style.overview else {
                continue;
            };
            let y = at(span.start.0);
            let height = (at(span.end.0 + 1) - y).max(3.);
            let lane = (rect.width() - 1.) / 3.;
            for i in 0..3 {
                if span.style.lane & (1 << i) == 0 {
                    continue;
                }
                let x = (rect.left() + 1. + lane * i as f32).round();
                let right = (rect.left() + 1. + lane * (i + 1) as f32).round();
                p.rect_filled(
                    Rect::from_min_max(pos2(x, y), pos2(right, y + height)).intersect(rect),
                    0,
                    color,
                );
            }
        }
    }

    pub(in crate::app) fn paint(
        &self,
        ui: &Ui,
        rows: &viewport::Rows,
        clip: Rect,
        gutter: Rect,
        origin: Pos2,
        first: usize,
        delay: f32,
    ) -> bool {
        let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let gp = ui
            .painter()
            .with_clip_rect(gutter.intersect(ui.clip_rect()));
        let lh = editor_line_height();
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut hover = None;
        let visible = (clip.height() / lh).ceil() as usize + 2;
        for row in first..(first + visible).min(rows.lines.len()) {
            let line = rows.lines[row];
            if line >= rows.first.len() {
                continue;
            }
            let y = origin.y + row as f32 * lh;
            let cols = rows.columns(row);
            let x = |col| origin.x + rows.x(row, col);
            let first_item = self.max_line.partition_point(|&end| end < line);
            for &id in &self.order[first_item..] {
                let span = &self.spans[id];
                if span.start.0 > line {
                    break;
                }
                if span.end.0 < line {
                    continue;
                }
                let style = &span.style;
                let a = if line == span.start.0 {
                    span.start.1
                } else {
                    0
                };
                let b = if line == span.end.0 {
                    span.end.1
                } else {
                    usize::MAX
                };
                if let Some(image) = &style.gutter
                    && rows.first(line) == Some(row)
                    && line == span.start.0
                {
                    let side = style.gutter_size.unwrap_or(lh).clamp(1., lh);
                    let rect = Rect::from_center_size(
                        pos2(gutter.left() + 10., y + lh / 2.),
                        Vec2::splat(side),
                    );
                    icon(&gp, image, rect);
                    if pointer.is_some_and(|pt| rect.contains(pt)) && !span.hover.is_empty() {
                        hover = Some((id, rect));
                    }
                }
                if b < cols.start || a > cols.end {
                    continue;
                }
                let (start, end) = if style.whole {
                    (clip.left(), clip.right())
                } else {
                    let right = b.min(cols.end);
                    let gap = self
                        .notes
                        .get(&(line, right))
                        .filter(|n| n.inline)
                        .map_or(0., |n| n.width);
                    (x(a.max(cols.start)), x(right) - gap)
                };
                if end <= start {
                    continue;
                }
                let rect = Rect::from_min_max(pos2(start, y), pos2(end, y + lh));
                if let Some(fill) = style.fill {
                    p.rect_filled(rect, style.radius, fill);
                }
                if let Some(stroke) = style.border {
                    p.rect_stroke(rect, style.radius, stroke, StrokeKind::Inside);
                }
                if let Some(stroke) = style.outline {
                    p.rect_stroke(rect, style.radius, stroke, StrokeKind::Outside);
                }
                if pointer.is_some_and(|pt| clip.contains(pt) && rect.contains(pt)) {
                    if style.pointer {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if !span.hover.is_empty() {
                        hover = Some((id, rect));
                    }
                }
            }
            for (&(_, col), note) in self.notes.range((line, cols.start)..=(line, cols.end)) {
                if rows.at(line, col) != Some(row) {
                    continue;
                }
                let mut cursor = x(col) - if note.inline { note.width } else { 0. };
                for &(id, before) in &note.entries {
                    let span = &self.spans[id];
                    let slot = if before {
                        &span.style.before
                    } else {
                        &span.style.after
                    };
                    let Some(a) = slot else {
                        continue;
                    };
                    let rect = Rect::from_min_size(
                        pos2(cursor + a.left, y + (lh - a.height) * 0.5),
                        vec2(a.width, a.height),
                    );
                    if let Some(fill) = a.fill {
                        p.rect_filled(rect, 0, fill);
                    }
                    if let Some(border) = a.border {
                        p.rect_stroke(rect, 0, border, StrokeKind::Inside);
                    }
                    if let Some(image) = &a.icon {
                        icon(&p, image, rect);
                    }
                    if let Some(galley) = &a.galley {
                        p.with_clip_rect(p.clip_rect().intersect(rect.expand(1.)))
                            .galley(
                                rect.left_center() - vec2(0., galley.size().y / 2.),
                                galley.clone(),
                                EDITOR_FG(),
                            );
                    }
                    if pointer.is_some_and(|pt| clip.contains(pt) && rect.contains(pt))
                        && !span.hover.is_empty()
                    {
                        hover = Some((id, rect));
                    }
                    cursor += a.total();
                }
            }
        }
        if let Some((id, area)) = hover
            && delay >= 0.
        {
            self.hover(ui, id, area, delay);
            true
        } else {
            false
        }
    }
}
// Render hover text as inert Markdown. Links, commands and HTML cannot
// execute from a hover, including when a MarkdownString was marked trusted.
fn hover_job(text: &str, width: f32) -> LayoutJob {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    job.wrap.max_rows = 16;
    let mut strong = 0usize;
    let mut emphasis = 0usize;
    let mut paragraph = false;
    for item in Parser::new(text).take(2048) {
        let mut code = false;
        let value = match item {
            Event::Start(Tag::Strong) => {
                strong += 1;
                continue;
            }
            Event::End(TagEnd::Strong) => {
                strong = strong.saturating_sub(1);
                continue;
            }
            Event::Start(Tag::Emphasis) => {
                emphasis += 1;
                continue;
            }
            Event::End(TagEnd::Emphasis) => {
                emphasis = emphasis.saturating_sub(1);
                continue;
            }
            Event::End(TagEnd::Paragraph) => {
                paragraph = true;
                continue;
            }
            Event::SoftBreak | Event::HardBreak => "\n".into(),
            Event::Code(value) => {
                code = true;
                value
            }
            Event::Text(value) => value,
            _ => continue,
        };
        let format = egui::TextFormat {
            font_id: if code {
                mono(14.)
            } else if strong > 0 {
                bold(14.)
            } else {
                font(14.)
            },
            italics: emphasis > 0,
            color: themed("editorHoverWidget.foreground", EDITOR_FG()),
            background: if code {
                themed("textCodeBlock.background", EDITOR_BG())
            } else {
                Color32::TRANSPARENT
            },
            line_height: Some(19.),
            ..Default::default()
        };
        if paragraph {
            job.append("\n\n", 0., format.clone());
            paragraph = false;
        }
        job.append(&value, 0., format);
    }
    job
}
impl Plan {
    fn hover(&self, ui: &Ui, id: usize, area: Rect, delay: f32) {
        let key = ui.scope_id().with(("decoration-tip", id));
        let now = ui.input(|i| i.time);
        let start = ui.data_mut(|memory| {
            let t = memory
                .get_temp::<(f64, f64)>(key)
                .filter(|(_, last)| now - *last < 0.35)
                .map_or(now, |(first, _)| first);
            memory.insert_temp(key, (t, now));
            t
        });
        let wait = (f64::from(delay.clamp(0., 60000.)) * 0.001) - (now - start);
        if wait > 0. {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(wait.min(0.1)));
            return;
        }
        let root = ui.ctx().content_rect();
        let p = ui
            .ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Tooltip, key));
        let galley = ui.fonts_mut(|f| {
            f.layout_job(hover_job(
                &self.spans[id].hover,
                (root.width() - 32.).clamp(40., 580.),
            ))
        });
        if galley.text().is_empty() {
            return;
        }
        let size = galley.size() + vec2(18., 10.);
        let x = area
            .left()
            .min(root.right() - size.x - 6.)
            .max(root.left() + 6.);
        let y = if area.top() - size.y > root.top() + 4. {
            area.top() - size.y
        } else {
            area.bottom()
        };
        let rect = Rect::from_min_size(pos2(x, y), size);
        p.rect_filled(rect, 8, themed("editorHoverWidget.background", PANEL_ALT()));
        p.rect_stroke(
            rect,
            8,
            Stroke::new(1., themed("editorHoverWidget.border", BORDER())),
            StrokeKind::Inside,
        );
        p.galley(rect.min + vec2(9., 5.), galley, EDITOR_FG());
    }
}
