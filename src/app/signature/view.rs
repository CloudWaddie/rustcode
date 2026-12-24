use super::*;
use egui::text::{LayoutJob, TextFormat};
use markdown::{HoverContent as Content, HoverPlan};
use std::ops::Range;

/// Convert the protocol's UTF-16 pair to byte boundaries. A string label
/// can occur in the method name, so start searching in the parameter list.
fn label_range(label: &str, item: &Value) -> Option<Range<usize>> {
    if let Some(text) = item.as_str().filter(|s| !s.is_empty()) {
        let offset = label.find('(').map_or(0, |i| i + 1);
        let start = offset + label[offset..].find(text)?;
        return Some(start..start + text.len());
    }
    let start = item.get(0)?.as_u64()? as usize;
    let end = item.get(1)?.as_u64()? as usize;
    if end <= start {
        return None;
    }
    let to_byte = |offset: usize| {
        let mut units = 0;
        for (i, ch) in label.char_indices() {
            if units == offset {
                return Some(i);
            }
            units += ch.len_utf16();
        }
        (units == offset).then_some(label.len())
    };
    Some(to_byte(start)?..to_byte(end)?)
}

pub(super) struct Layout {
    key: (u64, u32, u32, u32),
    caption: std::sync::Arc<egui::Galley>,
    docs: HoverPlan,
    size: Vec2,
    row_height: f32,
    controls: f32,
}
impl Layout {
    fn build(ui: &Ui, help: &Help, max_width: f32, key: (u64, u32, u32, u32)) -> Self {
        let sig = &help.raw["signatures"][active_index(&help.raw)];
        let raw = sig["label"].as_str().unwrap_or_default();
        let label = &raw[..raw.floor_char_boundary(raw.len().min(8192))];
        let i = sig["activeParameter"]
            .as_u64()
            .or_else(|| help.raw["activeParameter"].as_u64())
            .unwrap_or(0);
        let param = &sig["parameters"][i as usize];
        let part = label_range(label, &param["label"]).unwrap_or(0..0);
        let controls = if help.len() > 1 {
            (editor_font_size() * 2.12).ceil()
        } else {
            0.
        };
        let content = (max_width - controls).max(20.);
        let mut job = LayoutJob::default();
        job.wrap.max_width = (content - 12.).max(10.);
        job.wrap.max_rows = 12;
        let color = themed("editorHoverWidget.foreground", EDITOR_FG());
        for (text, active) in [
            (&label[..part.start], false),
            (&label[part.clone()], true),
            (&label[part.end..], false),
        ] {
            if text.is_empty() {
                continue;
            }
            job.append(
                text,
                0.,
                TextFormat {
                    font_id: if active {
                        editor_mono_bold()
                    } else {
                        editor_mono()
                    },
                    color: if active {
                        themed("editorHoverWidget.highlightForeground", LINK())
                    } else {
                        color
                    },
                    line_height: Some(editor_line_height()),
                    ..Default::default()
                },
            );
        }
        let caption = ui.fonts_mut(|f| f.layout_job(job));
        let mut body = Content::parse(&param["documentation"]);
        body.extend(Content::parse(&sig["documentation"]));
        let docs = HoverPlan::layout(ui, &[body], content, 6., 10.);
        let row_height = caption.size().y + 9.;
        let width = if caption.rows.len() > 1 || docs.size.x >= content - 32. {
            max_width
        } else {
            (caption.size().x + 12.).max(docs.size.x).ceil() + controls
        };
        let height = (row_height
            + if docs.size.y > 0. {
                docs.size.y + 7.
            } else {
                1.
            })
        .max(if controls > 0. { 48. } else { 0. });
        Self {
            key,
            caption,
            docs,
            size: vec2(width.min(max_width), height.ceil()),
            row_height,
            controls,
        }
    }
}

impl VSCodeClone {
    pub(in crate::app) fn draw_parameters(&mut self, ui: &Ui, root: Rect) {
        if self.parameter_hints.frame != self.frame_counter
            || self.command_palette
            || self.code_actions.open()
            || self.find.visible
        {
            self.close_parameters();
            return;
        }
        let state = &mut self.parameter_hints;
        state.area = None;
        let Some(session) = state.session.as_mut() else {
            return;
        };
        let Some(help) = session.help.as_ref() else {
            return;
        };
        let anchor = state.anchor;
        let max_width = (root.width() - 12.).clamp(60., 442.);
        let key = (
            theme_revision(),
            max_width.to_bits(),
            editor_font_size().to_bits(),
            editor_line_height().to_bits(),
        );
        if session.plan.as_ref().is_none_or(|p| p.key != key) {
            session.plan = Some(Layout::build(ui, help, max_width, key));
        }
        let plan = session.plan.as_ref().unwrap();
        let above = anchor.y - root.top() - 4.;
        let below = root.bottom() - anchor.y - editor_line_height() - 4.;
        let height = plan
            .size
            .y
            .min((root.height() * 0.45).clamp(85., 340.))
            .min(above.max(below));
        if height < 24. {
            return;
        }
        let up = above >= height;
        let left = anchor
            .x
            .min(root.right() - plan.size.x - 5.)
            .max(root.left() + 5.);
        let top = if up {
            anchor.y - height
        } else {
            anchor.y + editor_line_height()
        };
        let area = Rect::from_min_size(pos2(left.round(), top.round()), vec2(plan.size.x, height));
        state.area = Some(area);
        ui.interact(
            area,
            ui.scope_id().with("parameter-hit"),
            Sense::click_and_drag(),
        );
        let layer = egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("editor-parameters"),
        );
        let p = ui.ctx().layer_painter(layer);
        let fill = themed("editorHoverWidget.background", PANEL_ALT());
        let edge = themed("editorHoverWidget.border", BORDER());
        let color = themed("editorHoverWidget.foreground", EDITOR_FG());
        for i in (1..=5).rev() {
            p.rect_filled(
                area.expand(i as f32 * 1.6).translate(vec2(0., 1.)),
                8 + i,
                Color32::from_black_alpha(8),
            );
        }
        p.rect_filled(area, 8, fill);
        p.rect_stroke(area, 8, Stroke::new(1., edge), StrokeKind::Inside);
        let p = p.with_clip_rect(area.shrink(1.));
        let x = area.left() + plan.controls;
        session.scroll = session.scroll.min((plan.size.y - height).max(0.));
        let y = area.top() - session.scroll;
        p.galley(pos2(x + 6., y + 5.), plan.caption.clone(), color);
        if plan.docs.size.y > 0. {
            let line = y + plan.row_height;
            p.hline(x..=area.right(), line + 0.5, Stroke::new(1., edge));
            let clip = Rect::from_min_max(pos2(x, line + 3.), area.max).intersect(area);
            if clip.is_positive() {
                plan.docs
                    .paint(ui, &p, clip, (clip.top() - line - 3.).max(0.));
            }
        }
        if plan.size.y > height {
            let fraction = height / plan.size.y;
            p.rect_filled(
                Rect::from_min_size(
                    pos2(area.right() - 8., area.top() + session.scroll * fraction),
                    vec2(7., height * fraction),
                ),
                3,
                themed("scrollbarSlider.background", Color32::from_white_alpha(48)),
            );
        }
        if plan.controls > 0. {
            p.vline(x + 0.5, area.y_range(), Stroke::new(1., edge));
            let mid = pos2(area.left() + plan.controls / 2., area.bottom() - 23.);
            let label = format!("{}/{}", active_index(&help.raw) + 1, help.len());
            let label_size = (editor_font_size().min(14.) * 3. / label.len() as f32).max(8.);
            p.text(mid, Align2::CENTER_CENTER, label, mono(label_size), color);
            let mut step = None;
            for (back, offset, icon) in [
                (true, -14., icons::CHEVRON_UP),
                (false, 14., icons::CHEVRON_DOWN),
            ] {
                let center = mid + vec2(0., offset);
                let button = Rect::from_center_size(center, vec2(plan.controls - 4., 14.));
                let over = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| button.contains(p)));
                if over {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    p.rect_filled(button, 3, Color32::from_white_alpha(18));
                    if ui.input(|i| i.pointer.primary_clicked()) {
                        step = Some(back);
                    }
                }
                p.text(
                    center,
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(14.),
                    if over { color } else { FG_DIM() },
                );
            }
            if let Some(back) = step {
                self.choose_overload(back);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn label_ranges_are_utf16_or_literal_and_never_slice_inside_a_scalar() {
        let label = "sum(📚, sum)";
        assert_eq!(label_range(label, &json!("sum")), Some(10..13));
        assert_eq!(label_range(label, &json!([4, 6])), Some(4..8));
        assert!(label_range(label, &json!([4, 5])).is_none());
        assert!(label_range(label, &json!([5, 90])).is_none());
        assert!(label_range(label, &json!([8, 2])).is_none());
    }
}
