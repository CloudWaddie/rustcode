//! Markdown flow layout in local coordinates. A plan contains the original
//! line-to-pixel mapping and selectable text, including wrapped rows.
use super::*;
use egui::text::{CharIndex, LayoutJob, TextFormat};
use model::{Block, Document, Kind, Span, Spans, Table};
use pulldown_cmark::Alignment;
use std::ops::Range;
use std::sync::Arc;

pub(super) struct Text {
    pub pos: Pos2,
    pub galley: Arc<egui::Galley>,
    pub start: usize,
}
pub(super) struct Hit {
    pub rect: Rect,
    pub url: String,
    pub tip: String,
}
pub(super) struct Picture {
    pub rect: Rect,
    pub path: String,
}
pub(super) struct BoxStyle {
    pub rect: Rect,
    pub fill: Color32,
    pub border: Color32,
    pub radius: u8,
}
#[derive(Default)]
pub(super) struct Plan {
    pub boxes: Vec<BoxStyle>,
    pub images: Vec<Picture>,
    pub text: Vec<Text>,
    pub links: Vec<Hit>,
    pub headings: HashMap<String, f32>,
    pub source: Vec<(f32, f32)>,
    pub plain: String,
    chars: usize,
    pub height: f32,
}

impl Plan {
    fn anchor(&mut self, line: usize, top: f32) {
        if self
            .source
            .last()
            .is_none_or(|&(last, y)| last < line as f32 && y < top)
        {
            self.source.push((line as f32, top));
        }
    }
    pub fn top(&self, line: f32) -> f32 {
        self.map(line, true)
    }
    pub fn line(&self, y: f32) -> f32 {
        self.map(y, false)
    }
    fn map(&self, value: f32, forward: bool) -> f32 {
        let point = |(a, b)| if forward { (a, b) } else { (b, a) };
        let hi = self.source.partition_point(|&p| point(p).0 <= value);
        if hi == 0 {
            return 0.;
        }
        let (start, low) = point(self.source[hi - 1]);
        let Some(&(a, b)) = self.source.get(hi) else {
            return low;
        };
        let (end, high) = point((a, b));
        low + (value - start) / (end - start).max(0.0001) * (high - low)
    }
    pub fn position(&self, point: Pos2) -> usize {
        let closest = self.text.iter().min_by(|a, b| {
            let dist = |t: &Text| {
                t.galley
                    .rect
                    .translate(t.pos.to_vec2())
                    .distance_sq_to_pos(point)
            };
            dist(a).total_cmp(&dist(b))
        });
        closest.map_or(0, |t| {
            t.start + t.galley.cursor_from_pos(point - t.pos).index.0
        })
    }
    pub fn len(&self) -> usize {
        self.chars
    }
    fn add(&mut self, pos: Pos2, galley: Arc<egui::Galley>) {
        if !self.plain.is_empty() {
            self.plain.push('\n');
            self.chars += 1;
        }
        let start = self.chars;
        self.plain.push_str(&galley.job.text);
        self.chars += galley.job.text.chars().count();
        self.text.push(Text { pos, galley, start });
    }
    fn fill(&mut self, rect: Rect, fill: Color32, border: Color32, radius: u8) {
        self.boxes.push(BoxStyle {
            rect,
            fill,
            border,
            radius,
        });
    }
    fn divider(&mut self, x: f32, y: f32, width: f32, color: Color32) {
        self.fill(
            Rect::from_min_size(Pos2::new(x, y.round()), Vec2::new(width, 1.)),
            color,
            Color32::TRANSPARENT,
            0,
        );
    }
}

/// Return a rectangle for each line fragment in a link or selection. Never
/// confuse UTF-8 byte offsets with egui's character indices.
pub(super) fn fragments(galley: &egui::Galley, range: Range<usize>, mut emit: impl FnMut(Rect)) {
    let mut offset = 0;
    for row in &galley.rows {
        let end = offset + row.char_count_excluding_newline().0;
        let start = range.start.max(offset);
        let stop = range.end.min(end);
        if stop > start {
            let x1 = row.x_offset(CharIndex(start - offset));
            let x2 = row.x_offset(CharIndex(stop - offset));
            emit(Rect::from_min_max(
                row.pos + Vec2::new(x1, 0.),
                row.pos + Vec2::new(x2, row.size.y),
            ));
        }
        offset += row.char_count_including_newline().0;
        if offset >= range.end {
            break;
        }
    }
}

struct Inline {
    galley: Arc<egui::Galley>,
    links: Vec<(Range<usize>, String, String)>,
    images: Vec<(usize, String, Vec2)>,
    height: f32,
}
impl Inline {
    fn place(self, plan: &mut Plan, pos: Pos2) {
        for (range, url, tip) in &self.links {
            fragments(&self.galley, range.clone(), |rect| {
                plan.links.push(Hit {
                    rect: rect.translate(pos.to_vec2()),
                    url: url.clone(),
                    tip: tip.clone(),
                });
            });
        }
        for (idx, path, size) in self.images {
            let mut at = 0;
            for row in &self.galley.rows {
                if let Some(glyph) = row.glyphs.get(idx.saturating_sub(at)) {
                    let top = pos
                        + row.pos.to_vec2()
                        + Vec2::new(glyph.pos.x - size.x, row.size.y - size.y - 5.);
                    let rect = Rect::from_min_size(top.round(), size);
                    if let Some((_, url, tip)) =
                        self.links.iter().find(|(r, _, _)| r.contains(&idx))
                    {
                        plan.links.push(Hit {
                            rect,
                            url: url.clone(),
                            tip: tip.clone(),
                        });
                    }
                    plan.images.push(Picture { rect, path });
                    break;
                }
                at += row.char_count_including_newline().0;
            }
        }
        plan.add(pos, self.galley);
    }
}

struct Flow<'a> {
    p: &'a egui::Painter,
    opts: &'a Options,
    assets: &'a HashMap<String, Embedded>,
    plan: Plan,
    y: f32,
    code_bg: Color32,
    code_border: Color32,
    line: Color32,
}

impl Flow<'_> {
    fn inline(&self, spans: &Spans, width: f32, heading: Option<u8>, header: bool) -> Inline {
        let mut links = Vec::new();
        let mut images = Vec::new();
        let base = self.opts.size;
        let size = heading.map_or(base, |n| {
            if self.opts.notebook {
                return base
                    * match n {
                        1 => 2.29,
                        2 => 1.94,
                        3 => 1.55,
                        4 => 1.25,
                        5 => 1.1,
                        _ => 1.,
                    };
            }
            base * match n {
                1 => 2.,
                2 => 1.5,
                3 => 1.25,
                4 => 1.,
                5 => 0.875,
                _ => 0.85,
            }
        });
        let line = if heading.is_some() {
            if self.opts.notebook {
                match heading {
                    Some(1) => base * 2.94,
                    Some(2) => base * 2.62,
                    _ => size * 1.25,
                }
            } else {
                size * 1.25
            }
        } else {
            self.opts.line_height()
        };
        let mut job = LayoutJob {
            round_output_to_gui: false,
            ..Default::default()
        };
        job.wrap.max_width = width.max(1.);
        let mut chars = 0;
        let mut gap = 0.;
        let mut image_height = 0_f32;
        for Span { text, style, image } in spans {
            let mut format = TextFormat {
                font_id: if (heading.is_some() && !self.opts.embedded) || header || style.strong {
                    bold(size)
                } else {
                    font(size)
                },
                line_height: Some(line),
                italics: style.emphasis,
                color: if style.link.is_some() { LINK() } else { FG() },
                ..Default::default()
            };
            if style.strike {
                format.strikethrough = Stroke::new(1., format.color);
            }
            if style.code {
                format.font_id = mono(if self.opts.notebook {
                    size * 0.985
                } else {
                    size
                });
                format.color = if style.link.is_some() {
                    LINK()
                } else {
                    FG_DIM()
                };
                format.background = if EDITOR_BG().r() < 90 {
                    Color32::from_gray(38)
                } else {
                    self.code_bg
                };
                format.background_corner_radius = CornerRadius::same(3);
                format.background_margin = Margin::symmetric(3, 0);
                gap += 3.;
            }
            let start = chars;
            if let Some(raw) = image
                && let Some(loaded) = self.assets.get(raw).and_then(|a| a.asset.size())
            {
                let image_size = (loaded * (width / loaded.x).min(1.)).round();
                image_height = image_height.max(image_size.y + 5.);
                images.push((chars, raw.clone(), image_size));
                // The layout engine can discard a trailing zero-width space.
                // Keep an actual object-replacement glyph for hit testing.
                format.color = Color32::TRANSPARENT;
                format.font_id = font(1.);
                job.append("\u{fffc}", gap + image_size.x, format);
                chars += 1;
            } else if image.is_some() {
                let fallback = if text.is_empty() { "[image]" } else { text };
                format.color = FG_DIM();
                job.append(fallback, gap, format);
                chars += fallback.chars().count();
            } else {
                job.append(text, gap, format);
                chars += text.chars().count();
            }
            gap = if style.code { 3. } else { 0. };
            if let Some(url) = &style.link {
                links.push((start..chars, url.clone(), style.tip.clone()));
            }
        }
        if image_height > line {
            job.first_row_min_height = image_height;
            for section in &mut job.sections {
                section.format.valign = Align::Max;
            }
        }
        let galley = self.p.layout_job(job);
        let height = (galley.rows.len().max(1) as f32 * line) + (image_height - line).max(0.);
        Inline {
            galley,
            links,
            images,
            height,
        }
    }
    fn code(&mut self, block: &Block, language: &str, x: f32, width: f32) {
        let text = block.text();
        let text = text.strip_suffix('\n').unwrap_or(&text);
        let extension = match language {
            "c++" => "cpp",
            "csharp" => "cs",
            "yml" => "yaml",
            "sh" | "shell" | "console" => "bash",
            lang => picker::document::extension(lang),
        };
        let size = if self.opts.embedded {
            14.
        } else {
            self.opts.size
        };
        let line = if self.opts.embedded {
            21.
        } else {
            size * 1.357143
        };
        let mut job = if text.len() < 256 * 1024 && !extension.is_empty() {
            syntax::preview_job(text, extension, size, line)
        } else {
            LayoutJob::simple(text.to_string(), mono(size), FG(), width)
        };
        for section in &mut job.sections {
            section.format.font_id = mono(size);
            section.format.line_height = Some(line);
        }
        let padding = 17_f32.min(width * 0.25);
        job.wrap.max_width = (width - padding * 2.).max(1.);
        job.round_output_to_gui = false;
        let galley = self.p.layout_job(job);
        let height = 2. * padding + line * galley.rows.len().max(1) as f32 + 1.;
        if !self.opts.embedded {
            self.plan.fill(
                Rect::from_min_size(Pos2::new(x, self.y), Vec2::new(width, height)),
                self.code_bg,
                self.code_border,
                3,
            );
        }
        let pos = Pos2::new(x + padding, self.y + padding - 2.);
        let mut source = block.line + 1;
        for row in &galley.rows {
            if source < block.end {
                self.plan.anchor(source, pos.y + row.pos.y);
            }
            source += usize::from(row.ends_with_newline);
        }
        self.plan.add(pos, galley);
        self.y += height;
    }
    fn table(&mut self, table: &Table, x: f32, width: f32) {
        let columns = table.align.len();
        if columns == 0 {
            return;
        }
        let mut widths = vec![0_f32; columns];
        let mut measured = Vec::new();
        for (i, row) in table.rows.iter().enumerate() {
            let mut cells = Vec::new();
            for (j, spans) in row.iter().take(columns).enumerate() {
                let part = self.inline(
                    spans,
                    width,
                    None,
                    if table.front { j == 0 } else { i == 0 },
                );
                let padding = if table.front {
                    28.
                } else if spans.last().is_some_and(|s| s.style.code) {
                    17.
                } else {
                    20.
                };
                widths[j] = widths[j].max(part.galley.size().x + padding);
                cells.push(part);
            }
            measured.push(cells);
        }
        let natural = widths.iter().sum::<f32>();
        if natural > width {
            for w in &mut widths {
                *w = (*w * width / natural).max(1.);
            }
        }
        let length = widths.iter().sum();
        for (i, cells) in measured.into_iter().enumerate() {
            let mut left = x;
            let mut height = self.opts.line_height();
            self.plan.anchor(table.lines[i], self.y);
            for (j, mut part) in cells.into_iter().enumerate() {
                let pad = (if table.front { 14_f32 } else { 10_f32 }).min(widths[j] * 0.25);
                let space = (widths[j] - 2. * pad).max(1.);
                if part.galley.size().x > space + 4. {
                    part = self.inline(
                        &table.rows[i][j],
                        space,
                        None,
                        if table.front { j == 0 } else { i == 0 },
                    );
                }
                let margin = (space - part.galley.size().x).max(0.);
                let dx = match table.align[j] {
                    Alignment::Center => margin * 0.5,
                    Alignment::Right => margin,
                    _ => 0.,
                };
                height = height.max(part.height);
                let dy = if table.front {
                    6.
                } else if i == 0 {
                    5.
                } else {
                    4.
                };
                if table.front {
                    self.plan.divider(left, self.y, widths[j], self.code_border);
                    self.plan.fill(
                        Rect::from_min_size(Pos2::new(left, self.y), Vec2::new(1., height + 13.)),
                        self.code_border,
                        Color32::TRANSPARENT,
                        0,
                    );
                }
                part.place(&mut self.plan, Pos2::new(left + pad + dx, self.y + dy));
                left += widths[j];
            }
            if table.front {
                self.plan.fill(
                    Rect::from_min_size(Pos2::new(left, self.y), Vec2::new(1., height + 13.)),
                    self.code_border,
                    Color32::TRANSPARENT,
                    0,
                );
                self.y += height + 13.;
                self.plan.divider(x, self.y, length, self.code_border);
            } else {
                self.y += height + 10.;
            }
            if !table.front && i + 1 < table.rows.len() {
                self.plan.divider(
                    x,
                    self.y,
                    length,
                    if i == 0 {
                        mix(EDITOR_BG(), FG(), 0.95)
                    } else {
                        self.line
                    },
                );
                self.y += 1.;
            }
        }
    }
    fn block(&mut self, block: &Block, prev: Option<&Block>, inset: f32, total: f32) {
        let heading = if let Kind::Heading(level, _) = &block.kind {
            Some(*level)
        } else {
            None
        };
        let margin = if heading == Some(1) && prev.is_some() {
            16.
        } else if heading.is_some() && !(prev.is_none() && heading == Some(1)) {
            24.
        } else if let Some(prev) = prev {
            if prev.indent > 0 && block.indent > 0 {
                0.
            } else if prev.indent > 0 || matches!(prev.kind, Kind::Table(_)) {
                10.3
            } else {
                16.
            }
        } else {
            0.
        };
        let margin = if self.opts.notebook {
            if prev.is_none() {
                0.
            } else if prev.is_some_and(|b| matches!(b.kind, Kind::Heading(..))) {
                24.
            } else {
                margin
            }
        } else if self.opts.embedded && margin > 0. {
            if prev.is_some_and(|b| matches!(b.kind, Kind::Heading(..))) {
                16.
            } else {
                14.
            }
        } else {
            margin
        };
        self.y += margin;
        let left =
            ((block.indent as f32 * 40.) + (block.quote as f32 * 15.)).min((total - 32.).max(0.));
        let x = inset + left;
        let width = (total - left).max(1.);
        let start = self.y;
        self.plan
            .anchor(block.line, if block.line == 0 { 0. } else { start });
        if let Some(marker) = &block.marker {
            let text = self
                .p
                .layout_no_wrap(marker.clone(), font(self.opts.size), FG());
            let gap = if marker.ends_with('.') {
                4.5
            } else if self.opts.notebook {
                10.
            } else {
                7.
            };
            self.plan.add(
                Pos2::new(
                    x - gap - text.size().x,
                    self.y + (self.opts.line_height() - text.size().y) * 0.5,
                ),
                text,
            );
        }
        match &block.kind {
            Kind::Table(table) => self.table(table, x, width),
            Kind::Code(lang) => self.code(block, lang, x, width),
            Kind::Rule => {
                self.plan.divider(x, self.y, width, self.line);
                self.y += 1.;
            }
            Kind::Paragraph | Kind::Heading(_, _) => {
                let inline = self.inline(
                    &block.spans,
                    if block.quote > 0 {
                        (width - 10.).max(1.)
                    } else {
                        width
                    },
                    heading,
                    false,
                );
                let height = inline.height;
                let dy = if self.opts.notebook {
                    if heading.is_some() { -4. } else { -2. }
                } else if self.opts.embedded && heading == Some(1) {
                    -3.
                } else if block.quote > 0 {
                    -2.
                } else if block.indent > 0 || heading == Some(3) {
                    -1.
                } else {
                    0.
                };
                inline.place(&mut self.plan, Pos2::new(x, self.y + dy));
                self.y += height;
                if let Kind::Heading(n, slug) = &block.kind {
                    self.plan
                        .headings
                        .insert(slug.clone(), (start - 14.).max(0.));
                    if !self.opts.notebook && (*n == 1 || *n == 2 && !self.opts.embedded) {
                        self.y += self.opts.size
                            * if self.opts.embedded {
                                0.675
                            } else if *n == 1 {
                                0.6
                            } else {
                                0.45
                            };
                        self.plan.divider(x, self.y, width, self.line);
                        self.y += 1.;
                    }
                }
            }
        }
        if block.quote > 0 {
            let origin = Pos2::new(x - 15., start);
            self.plan.fill(
                Rect::from_min_size(origin, Vec2::new(width + 15., self.y - start)),
                self.code_bg,
                Color32::TRANSPARENT,
                2,
            );
            self.plan.fill(
                Rect::from_min_size(origin, Vec2::new(5., self.y - start)),
                self.code_border,
                Color32::TRANSPARENT,
                1,
            );
        }
        if block.end > block.line {
            self.plan.anchor(
                block.end,
                self.y - self.opts.line_height().min((self.y - start) * 0.5),
            );
        }
    }
}

pub(super) fn layout(
    p: &egui::Painter,
    doc: &Document,
    opts: &Options,
    assets: &HashMap<String, Embedded>,
    width: f32,
    height: f32,
) -> Plan {
    let mut flow = Flow {
        p,
        opts,
        assets,
        plan: Plan::default(),
        y: if opts.notebook {
            0.
        } else if opts.embedded {
            25.
        } else {
            14.
        },
        code_bg: mix(EDITOR_BG(), FG(), 0.106),
        code_border: mix(EDITOR_BG(), FG(), 0.142),
        line: mix(EDITOR_BG(), FG(), 0.247),
    };
    flow.plan.anchor(0, 0.);
    let inset = (if opts.notebook {
        0.
    } else if opts.embedded {
        20_f32
    } else {
        52_f32
    })
    .min((width - 60.).max(0.) * 0.5);
    for (i, block) in doc.blocks.iter().enumerate() {
        flow.block(
            block,
            i.checked_sub(1).map(|n| &doc.blocks[n]),
            inset,
            (width - 2. * inset).max(1.),
        );
    }
    flow.plan.height = flow.y
        + if opts.notebook {
            0.
        } else if opts.embedded {
            92.
        } else {
            (height - 16.).max(64.)
        };
    flow.plan.anchor(doc.lines, flow.plan.height);
    flow.plan
}
#[test]
fn scroll_map_preserves_fractional_lines_and_ignores_duplicate_anchors() {
    let mut plan = Plan::default();
    for (line, y) in [
        (0, 0.),
        (3, 100.),
        (3, 110.),
        (5, 140.),
        (6, 139.),
        (20, 495.),
    ] {
        plan.anchor(line, y);
    }
    assert_eq!(plan.source.len(), 4);
    for x in [0., 0.5, 3., 4.25, 12., 16.66, 20.] {
        assert!((plan.line(plan.top(x)) - x).abs() < 0.001);
    }
    assert_eq!(plan.line(120.), 4.);
}
