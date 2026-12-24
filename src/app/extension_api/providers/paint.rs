use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(in crate::app) struct Adornments {
    lenses: BTreeMap<usize, Vec<Label>>,
    lens_size: f32,
    hints: Vec<Hint>,
    pub spaces: Vec<(usize, f32)>,
}
struct Hint {
    label: Label,
    col: usize,
    offset: f32,
    width: f32,
    size: f32,
}

impl VSCodeClone {
    pub(in crate::app) fn adornments(
        &self,
        ui: &Ui,
        tab: &EditorTab,
        code: &syntax::Snapshot,
        hidden: &HashSet<usize>,
        enabled: bool,
    ) -> Adornments {
        let mut result = Adornments::default();
        if !enabled {
            return result;
        }
        let mut labels = Vec::new();
        let pressed = ui.input(|i| i.modifiers.ctrl && i.modifiers.alt);
        let show_hints = self.inlay_hints_enabled
            && match self.str_setting("editor.inlayHints.enabled", "on").as_str() {
                "off" => false,
                "offUnlessPressed" => pressed,
                "onUnlessPressed" => !pressed,
                _ => true,
            };
        let lens_size = self.num_setting("editor.codeLensFontSize", 0.);
        result.lens_size = if lens_size < 5. {
            (editor_font_size() * 0.9).floor().max(8.)
        } else {
            lens_size.min(editor_line_height())
        };
        let show_lenses = self.custom_setting("editor.codeLens", true);
        if let Some(entries) = self.features.for_tab(tab, &self.extension_host) {
            for entry in entries {
                if show_lenses {
                    for item in &entry.lenses {
                        if !hidden.contains(&item.line) && code.line_bytes(item.line).is_some() {
                            result
                                .lenses
                                .entry(item.line)
                                .or_default()
                                .push(item.clone());
                        }
                    }
                }
                if show_hints {
                    labels.extend(entry.hints.iter().cloned());
                }
            }
        }
        if show_lenses
            && let Some(items) = tab
                .path
                .as_ref()
                .and_then(|p| self.language_requests.lenses.get(p))
        {
            for item in items {
                if !hidden.contains(&item.line) && code.line_bytes(item.line).is_some() {
                    result
                        .lenses
                        .entry(item.line)
                        .or_default()
                        .push(item.clone());
                }
            }
        }
        if show_hints
            && let Some(hints) = tab.path.as_ref().and_then(|p| self.lsp_inlay_hints.get(p))
        {
            labels.extend(hints.iter().cloned());
        }
        // One gap per source offset, even when multiple extensions use it.
        if !labels.is_empty() {
            labels.sort_by_key(|label| (label.line, label.utf16));
            let pref = self.num_setting("editor.inlayHints.fontSize", 0.);
            let size = if pref < 5. || pref > editor_font_size() {
                editor_font_size()
            } else {
                pref
            };
            let mut font = editor_mono();
            font.size = size;
            let mut last = None;
            let mut first = 0;
            let mut width = 0.;
            let mut last_inline = false;
            for label in labels {
                if hidden.contains(&label.line) {
                    continue;
                }
                let Some(bytes) = code.line_bytes(label.line) else {
                    continue;
                };
                let text = &tab.content[bytes.clone()];
                let col = scalar_at_utf16_col(text, label.utf16);
                let local = text.char_indices().nth(col).map_or(text.len(), |(n, _)| n);
                let byte = bytes.start + local;
                if last != Some(byte) {
                    if let Some(at) = last.filter(|_| last_inline) {
                        result.space(first, at, width);
                    }
                    last = Some(byte);
                    first = result.hints.len();
                    width = 0.;
                    last_inline = local < text.len();
                }
                if label.left {
                    width += size * 0.32;
                }
                let w = controls::text_width(ui.painter(), &label.label, font.clone()).ceil();
                let right = label.right;
                result.hints.push(Hint {
                    label,
                    col,
                    offset: width,
                    width: w,
                    size,
                });
                width += w;
                if right {
                    width += size * 0.25;
                }
            }
            if let Some(at) = last.filter(|_| last_inline) {
                result.space(first, at, width);
            }
        }
        result
    }
}

impl Adornments {
    fn space(&mut self, first: usize, at: usize, width: f32) {
        let gap = width.ceil();
        for hint in &mut self.hints[first..] {
            hint.offset -= gap;
        }
        self.spaces.push((at, gap));
    }
    pub(in crate::app) fn reserve(&self, rows: &mut viewport::Rows) {
        if self.lenses.is_empty() {
            return;
        }
        rows.reserve_lenses(&self.lenses.keys().copied().collect::<BTreeSet<_>>());
    }
    pub(in crate::app) fn paint(
        &self,
        ui: &mut Ui,
        rows: &viewport::Rows,
        port: Rect,
        origin: Pos2,
        code: &syntax::Snapshot,
        clicked: &mut Option<Callback>,
    ) -> bool {
        if self.lenses.is_empty() && self.hints.is_empty() {
            return false;
        }
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let mut over = false;
        let h = editor_line_height();
        let font = font(self.lens_size);
        let fg = themed("editorCodeLens.foreground", FG_DIM());
        for (&line, items) in &self.lenses {
            let Some(row) = rows.first(line) else {
                continue;
            };
            let top = origin.y + (row as f32 - 1.) * h;
            if top + h < port.top() || top > port.bottom() {
                continue;
            }
            let Some(bytes) = code.line_bytes(line) else {
                continue;
            };
            let indent = code.job.text[bytes]
                .chars()
                .take_while(|c| c.is_whitespace())
                .count();
            let mut x = origin.x + rows.x(row, indent);
            for (i, item) in items.iter().enumerate() {
                if x > port.right() {
                    break;
                }
                if i > 0 {
                    let separator = " | ";
                    p.text(
                        Pos2::new(x, top + h / 2.),
                        Align2::LEFT_CENTER,
                        separator,
                        font.clone(),
                        fg,
                    );
                    x += controls::text_width(&p, separator, font.clone());
                }
                let w = controls::text_width(&p, &item.label, font.clone());
                let rect = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, h));
                let active = hit(ui, port, rect, item, ("lens", line, i), clicked);
                over |= active;
                let color = if active && item.action.is_some() {
                    themed("editorLink.activeForeground", LINK())
                } else {
                    fg
                };
                p.text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    &item.label,
                    font.clone(),
                    color,
                );
                x += w;
            }
        }
        for (i, hint) in self.hints.iter().enumerate() {
            let label = &hint.label;
            let Some(row) = rows.at(label.line, hint.col) else {
                continue;
            };
            let x = origin.x + rows.x(row, hint.col) + hint.offset;
            let rect = Rect::from_min_size(
                Pos2::new(x, origin.y + row as f32 * h),
                Vec2::new(hint.width, h),
            );
            if !rect.intersects(port) {
                continue;
            }
            let (bg, fg) = if label.parameter {
                (
                    "editorInlayHint.parameterBackground",
                    "editorInlayHint.parameterForeground",
                )
            } else {
                (
                    "editorInlayHint.typeBackground",
                    "editorInlayHint.typeForeground",
                )
            };
            let bg = themed(
                bg,
                themed("editorInlayHint.background", Color32::from_white_alpha(12)),
            );
            let color = themed(fg, themed("editorInlayHint.foreground", FG_DIM()));
            let mut font = editor_mono();
            font.size = hint.size;
            let h = (hint.size + 2.).min(rect.height());
            p.rect_filled(
                Rect::from_center_size(rect.center(), Vec2::new(rect.width(), h)),
                0,
                bg,
            );
            p.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                &label.label,
                font,
                color,
            );
            if !label.tip.is_empty() || label.action.is_some() {
                over |= hit(ui, port, rect, label, ("inlay", label.line, i), clicked);
            }
        }
        over
    }
}

fn hit(
    ui: &mut Ui,
    port: Rect,
    rect: Rect,
    label: &Label,
    id: (&str, usize, usize),
    clicked: &mut Option<Callback>,
) -> bool {
    let clipped = rect.intersect(port);
    if !clipped.is_positive() {
        return false;
    }
    let sense = if label.action.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(clipped, ui.scope_id().with(id), sense);
    if !label.tip.is_empty() {
        response.clone().on_hover_text(&label.tip);
    }
    if let Some(callback) = &label.action {
        if response.clicked() {
            *clicked = Some(callback.clone());
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    ui.input(|i| {
        i.pointer
            .hover_pos()
            .is_some_and(|pos| clipped.contains(pos))
    })
}
pub(in crate::app) struct Preview {
    line: usize,
    col: usize,
    text: String,
    rest: std::ops::Range<usize>,
}
impl Inline {
    pub(in crate::app) fn reserve_preview(
        &self,
        rows: &mut viewport::Rows,
        code: &syntax::Snapshot,
    ) -> Option<Preview> {
        let row = rows.at(self.line, self.col)?;
        let first = rows.first(self.line)?;
        let end = code.line_bytes(self.line)?.end;
        let start = self.items[self.selected].cursor;
        if row + 1 != first + rows.count(self.line) || start > end {
            return None;
        }
        let mut lines = self.text().split('\n');
        let mut text = lines.by_ref().take(16).collect::<Vec<_>>().join("\n");
        if lines.next().is_some() {
            text.push('…');
        }
        let count = text.bytes().filter(|&b| b == b'\n').count();
        if count > 0 {
            rows.reserve_after(self.line, count)?;
        }
        Some(Preview {
            line: self.line,
            col: self.col,
            text,
            rest: start..end,
        })
    }
}

impl Preview {
    pub(in crate::app) fn paint(
        &self,
        ui: &Ui,
        rows: &viewport::Rows,
        origin: Pos2,
        port: Rect,
        code: &syntax::Snapshot,
    ) {
        let Some(row) = rows.at(self.line, self.col) else {
            return;
        };
        let x = origin.x + rows.x(row, self.col);
        let h = editor_line_height();
        let y = origin.y + row as f32 * h;
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let fg = themed("editorGhostText.foreground", FG_DIM());
        if !self.rest.is_empty() {
            p.rect_filled(
                Rect::from_min_max(Pos2::new(x, y), Pos2::new(port.right(), y + h)),
                0,
                themed("editor.lineHighlightBackground", LINE_HIGHLIGHT()),
            );
        }
        let mut tail = Pos2::new(x, y);
        for (index, line) in self.text.split('\n').enumerate() {
            let base = Pos2::new(if index == 0 { x } else { origin.x }, y + index as f32 * h);
            let mut job =
                egui::text::LayoutJob::simple(line.into(), editor_mono(), fg, f32::INFINITY);
            for section in &mut job.sections {
                section.format.italics = true;
                section.format.line_height = Some(h);
            }
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            tail = base + Vec2::new(galley.size().x, 0.);
            p.galley(base, galley, fg);
        }
        if !self.rest.is_empty() {
            let mut job = egui::text::LayoutJob::default();
            let start = code
                .job
                .sections
                .partition_point(|s| s.byte_range.end.0 <= self.rest.start);
            for section in &code.job.sections[start..] {
                if section.byte_range.start.0 >= self.rest.end {
                    break;
                }
                let range = section.byte_range.start.0.max(self.rest.start)
                    ..section.byte_range.end.0.min(self.rest.end);
                job.append(&code.job.text[range], 0., section.format.clone());
            }
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            p.galley(tail, galley, EDITOR_FG());
            p.line_segment(
                [Pos2::new(x, y), Pos2::new(x, y + h)],
                Stroke::new(1., themed("editorCursor.foreground", EDITOR_FG())),
            );
        }
    }
}
