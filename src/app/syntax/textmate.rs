//! Apply TextMate scope styles without disturbing native structural metadata.
//! Documents with no parse tree derive brackets and string/comment boundaries
//! from the grammar so typing and navigation can use the same source ranges.
use super::*;
use crate::textmate::{Attributes, Report};

impl Painter<'_> {
    fn styled(&mut self, end: usize, attrs: Attributes) {
        if self.cursor >= end {
            return;
        }
        let color = attrs.fg.unwrap_or(self.style.palette.editor_fg);
        if attrs.font.is_empty() && attrs.bg.is_none() {
            self.append(end, color);
            return;
        }
        let format = TextFormat {
            font_id: if attrs.font.is_bold() {
                editor_mono_bold()
            } else {
                self.style.font.clone()
            },
            line_height: Some(self.style.height),
            color,
            italics: attrs.font.is_italic(),
            background: attrs.bg.unwrap_or(Color32::TRANSPARENT),
            underline: if attrs.font.is_underline() {
                Stroke::new(1., color)
            } else {
                Stroke::NONE
            },
            strikethrough: if attrs.font.is_strikethrough() {
                Stroke::new(1., color)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        };
        self.output.job.sections.push(LayoutSection {
            leading_space: 0.,
            wrap_indent: 0.,
            byte_range: ByteIndex(self.cursor)..ByteIndex(end),
            format,
        });
        self.cursor = end;
    }
}

pub(super) fn render(old: &Snapshot, style: &Style, report: Report, parsed: bool) -> Snapshot {
    let text = &old.job.text;
    let mut p = Painter {
        source: text,
        style,
        colors: ColorScheme::new(style.palette),
        cursor: 0,
        stack: Vec::new(),
        started: Instant::now(),
        output: Snapshot {
            job: LayoutJob {
                text: text.clone(),
                first_row_min_height: style.height,
                ..Default::default()
            },
            line_starts: old.line_starts.clone(),
            diagnostics: old.diagnostics.clone(),
            scopes: if parsed { old.scopes.clone() } else { vec![] },
            ..Default::default()
        },
    };
    let mut bracket = 0;
    for span in report.spans {
        let range = span.range;
        if range.start < p.cursor || text.get(range.clone()).is_none() {
            continue;
        }
        p.append(range.start, style.palette.editor_fg);
        let attrs = span.attributes;
        if parsed {
            while let Some(b) = old.brackets.get(bracket).filter(|b| b.byte < range.end) {
                if b.byte >= range.start {
                    p.styled(b.byte, attrs);
                    p.bracket(b.byte, text.as_bytes()[b.byte]);
                }
                bracket += 1;
            }
        } else if attrs.literal {
            if attrs.comment {
                p.output.comments.push(range.clone());
            }
            if let Some(last) = p.output.literals.last_mut()
                && last.end == range.start
            {
                last.end = range.end;
            } else {
                p.output.literals.push(range.clone());
            }
        } else {
            for (index, &byte) in text.as_bytes()[range.clone()].iter().enumerate() {
                if matches!(byte, b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                    p.styled(range.start + index, attrs);
                    p.bracket(range.start + index, byte);
                }
            }
        }
        p.styled(range.end, attrs);
    }
    if parsed {
        p.output.literals = old.literals.clone();
        p.output.comments = old.comments.clone();
    }
    p.append(text.len(), style.palette.editor_fg);
    p.output.scopes.sort_unstable();
    p.output.scopes.dedup();
    p.output
}
