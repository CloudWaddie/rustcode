//! Compact documentation layout for language providers. Share the CommonMark
//! parser, text styles and link geometry with the native Markdown viewer.
use super::*;
use egui::{
    pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use model::{Kind, Spans};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Content {
    Markdown(String),
    Code(String, String),
    Text(String),
}
impl Content {
    pub(in crate::app) fn parse(data: &Value) -> Vec<Self> {
        let mut result = Vec::new();
        let mut remaining = 64 * 1024;
        for item in data
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(data))
            .iter()
            .take(64)
        {
            let Some(raw) = item.as_str().or_else(|| item["value"].as_str()) else {
                continue;
            };
            let text = &raw[..raw.floor_char_boundary(raw.len().min(remaining))];
            if text.trim().is_empty() {
                continue;
            }
            remaining -= text.len();
            result.push(if let Some(id) = item["language"].as_str() {
                Self::Code(id.chars().take(64).collect(), text.to_owned())
            } else if item["kind"] == "plaintext" {
                Self::Text(text.to_owned())
            } else {
                Self::Markdown(text.to_owned())
            });
            if remaining == 0 {
                break;
            }
        }
        result
    }
}

#[derive(Default)]
pub(in crate::app) struct HoverPlan {
    pub size: Vec2,
    text: Vec<(Pos2, Arc<egui::Galley>)>,
    links: Vec<(Rect, String)>,
    rules: Vec<f32>,
}
struct Flow<'a> {
    ui: &'a Ui,
    width: f32,
    inset: f32,
    y: f32,
    line: f32,
    size: f32,
    color: Color32,
    plan: HoverPlan,
}
impl Flow<'_> {
    fn add(&mut self, mut job: LayoutJob, links: Vec<(std::ops::Range<usize>, String)>, gap: f32) {
        if job.text.is_empty() {
            return;
        }
        job.wrap.max_width = self.width;
        job.wrap.max_rows = 128;
        let galley = self.ui.fonts_mut(|f| f.layout_job(job));
        let at = pos2(self.inset, self.y);
        self.plan.size.x = self.plan.size.x.max(galley.size().x);
        for (range, url) in links {
            if url::Url::parse(&url)
                .is_ok_and(|u| matches!(u.scheme(), "https" | "http" | "mailto"))
            {
                layout::fragments(&galley, range, |rect| {
                    self.plan
                        .links
                        .push((rect.translate(at.to_vec2()), url.clone()))
                });
            }
        }
        self.y += galley.size().y + gap;
        self.plan.text.push((at, galley));
    }
    fn code(&mut self, language: &str, text: &str) {
        let ext = crate::textmate::mode_extension(language);
        let mut job = highlight_job(text.trim_end_matches('\n'), ext);
        for section in &mut job.sections {
            section.format.line_height = Some(self.line);
        }
        self.add(job, vec![], 8.);
    }
    fn paragraph(&mut self, spans: &Spans, level: Option<u8>, prefix: &str, gap: f32) {
        let mut job = LayoutJob::default();
        let size = level.map_or(self.size, |n| {
            self.size
                * match n {
                    1 => 1.8,
                    2 => 1.5,
                    3 => 1.2,
                    _ => 1.,
                }
        });
        let height = if level.is_some() {
            size * 1.4
        } else {
            self.line
        };
        let mut links = vec![];
        if !prefix.is_empty() {
            job.append(
                prefix,
                0.,
                TextFormat {
                    font_id: font(size),
                    color: self.color,
                    line_height: Some(height),
                    ..Default::default()
                },
            );
        }
        let mut index = prefix.chars().count();
        for span in spans {
            let style = &span.style;
            let mut value = span.text.clone();
            let mut format = TextFormat {
                font_id: if style.strong || level.is_some() {
                    bold(size)
                } else if style.emphasis {
                    italic(size)
                } else {
                    font(size)
                },
                color: self.color,
                line_height: Some(height),
                ..Default::default()
            };
            if style.code {
                value = format!("\u{2009}{value}\u{2009}");
                format.background = themed(
                    "textCodeBlock.background",
                    mix(PANEL_ALT(), EDITOR_FG(), 0.06),
                );
                format.font_id = editor_mono();
            }
            if style.strike {
                format.strikethrough = Stroke::new(1., format.color);
            }
            let next = index + value.chars().count();
            if let Some(link) = &style.link {
                format.color = themed("textLink.foreground", LINK());
                links.push((index..next, link.clone()));
            }
            index = next;
            job.append(&value, 0., format);
        }
        self.add(job, links, gap)
    }
    fn rule(&mut self) {
        if !self.plan.text.is_empty() {
            self.plan.rules.push(self.y - 4.);
            self.y += 1.;
        }
    }
    fn render(&mut self, body: &Content) {
        match body {
            Content::Code(language, text) => self.code(language, text),
            Content::Text(text) => {
                let mut job = LayoutJob::default();
                job.append(
                    text,
                    0.,
                    TextFormat {
                        font_id: font(self.size),
                        color: self.color,
                        line_height: Some(self.line),
                        ..Default::default()
                    },
                );
                self.add(job, vec![], 8.);
            }
            Content::Markdown(value) => {
                let doc = model::parse(value, false);
                for (i, block) in doc.blocks.iter().take(256).enumerate() {
                    if self.y > 12000. {
                        break;
                    }
                    let prefix = if let Some(mark) = &block.marker {
                        format!(" {mark}  ")
                    } else if block.quote > 0 {
                        "│  ".into()
                    } else {
                        String::new()
                    };
                    let gap = if block.marker.is_some()
                        && doc.blocks.get(i + 1).is_some_and(|b| b.marker.is_some())
                    {
                        0.
                    } else {
                        8.
                    };
                    match &block.kind {
                        Kind::Paragraph => self.paragraph(&block.spans, None, &prefix, gap),
                        Kind::Heading(level, _) => {
                            self.y += 3.;
                            self.paragraph(&block.spans, Some(*level), &prefix, 5.)
                        }
                        Kind::Code(id) => self.code(id, &block.text()),
                        Kind::Rule => self.rule(),
                        Kind::Table(table) => {
                            for row in table.rows.iter().take(64) {
                                let mut line = vec![];
                                for cell in row {
                                    if !line.is_empty() {
                                        line.push(model::Span {
                                            text: "  ·  ".into(),
                                            style: Default::default(),
                                            image: None,
                                        });
                                    }
                                    line.extend(cell.iter().cloned());
                                }
                                self.paragraph(&line, None, &prefix, 2.);
                            }
                            self.y += 6.;
                        }
                    }
                }
            }
        }
    }
}

impl HoverPlan {
    pub(in crate::app) fn new(ui: &Ui, groups: &[Vec<Content>], width: f32) -> Self {
        Self::layout(ui, groups, width, 9., 32.)
    }
    pub(in crate::app) fn layout(
        ui: &Ui,
        groups: &[Vec<Content>],
        width: f32,
        inset: f32,
        right: f32,
    ) -> Self {
        let mut flow = Flow {
            ui,
            inset,
            width: (width - inset - right).max(20.),
            y: 5.,
            line: editor_line_height(),
            size: editor_font_size(),
            color: themed("editorHoverWidget.foreground", EDITOR_FG()),
            plan: Self::default(),
        };
        for group in groups.iter().filter(|g| !g.is_empty()).take(32) {
            flow.rule();
            for body in group {
                flow.render(body);
                if flow.y > 12000. {
                    break;
                }
            }
            if flow.y > 12000. {
                break;
            }
        }
        flow.plan.size.x = (flow.plan.size.x.ceil() + inset + right).min(width);
        flow.plan.size.y = if flow.plan.text.is_empty() {
            0.
        } else {
            (flow.y - 3.).ceil().max(28.)
        };
        flow.plan
    }
    pub(in crate::app) fn paint(&self, ui: &Ui, p: &egui::Painter, rect: Rect, scroll: f32) {
        let origin = rect.min - vec2(0., scroll);
        let p = p.with_clip_rect(rect.shrink(1.));
        for &y in &self.rules {
            p.hline(
                (rect.left() + 1.)..=(rect.right() - 1.),
                (origin.y + y).floor() + 0.5,
                Stroke::new(1., themed("editorHoverWidget.border", BORDER())),
            );
        }
        for (at, galley) in &self.text {
            let pos = origin + at.to_vec2();
            if pos.y < rect.bottom() && pos.y + galley.size().y > rect.top() {
                p.galley(pos, galley.clone(), FG());
            }
        }
        for (area, url) in &self.links {
            let line = area.translate(origin.to_vec2()).intersect(rect);
            if ui.input(|i| i.pointer.hover_pos().is_some_and(|pt| line.contains(pt))) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                p.hline(line.x_range(), line.bottom() - 1., Stroke::new(1., LINK()));
                if ui.input(|i| i.pointer.primary_clicked()) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_marked_strings_preserve_code_markdown_and_plain_text() {
        let raw = serde_json::json!([{"language":"rust","value":"fn example()"}, "hello **world**",{"kind":"plaintext","value":"*literal*"},null,{}]);
        assert_eq!(
            Content::parse(&raw),
            vec![
                Content::Code("rust".into(), "fn example()".into()),
                Content::Markdown("hello **world**".into()),
                Content::Text("*literal*".into())
            ]
        );
        let long = "📜".repeat(18000);
        assert!(
            matches!(&Content::parse(&Value::String(long))[0],Content::Markdown(s) if s.len()==65536)
        );
    }
}
