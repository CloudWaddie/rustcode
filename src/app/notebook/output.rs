//! Render saved MIME bundles without executing HTML, JavaScript or remote URLs.
use super::*;
use base64::Engine;
use egui::text::{LayoutJob, TextFormat};
use std::sync::{Arc, OnceLock};

fn escapes() -> &'static regex::Regex {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        regex::Regex::new(r"\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))").unwrap()
    })
}
fn ansi_color(code: u8) -> Option<Color32> {
    let color = match code {
        30 => [0, 0, 0],
        31 => [205, 49, 49],
        32 => [13, 188, 121],
        33 => [229, 229, 16],
        34 => [36, 114, 200],
        35 => [188, 63, 188],
        36 => [17, 168, 205],
        37 => [229, 229, 229],
        90 => [102, 102, 102],
        91 => [241, 76, 76],
        92 => [35, 209, 139],
        93 => [245, 245, 67],
        94 => [59, 142, 234],
        95 => [214, 112, 214],
        96 => [41, 184, 219],
        97 => [255, 255, 255],
        _ => return None,
    };
    Some(Color32::from_rgb(color[0], color[1], color[2]))
}
fn ansi(source: &str, base: Color32, size: f32, height: f32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width.max(1.);
    let initial = TextFormat {
        font_id: mono(size),
        line_height: Some(height),
        color: base,
        ..Default::default()
    };
    let mut style = initial.clone();
    let mut start = 0;
    for code in escapes().find_iter(source).take(5000) {
        if code.start() > start {
            job.append(&source[start..code.start()], 0., style.clone())
        }
        start = code.end();
        let Some(s) = code
            .as_str()
            .strip_prefix("\x1b[")
            .and_then(|s| s.strip_suffix('m'))
        else {
            continue;
        };
        let mut values = s.split(';').filter_map(|v| {
            if v.is_empty() {
                Some(0)
            } else {
                v.parse::<u8>().ok()
            }
        });
        while let Some(v) = values.next() {
            match v {
                0 => style = initial.clone(),
                1 => style.font_id = mono_bold(size),
                3 => style.italics = true,
                4 => style.underline = Stroke::new(1., style.color),
                22 => style.font_id = mono(size),
                23 => style.italics = false,
                24 => style.underline = Stroke::NONE,
                38 | 48 => match values.next() {
                    Some(2) => {
                        if let (Some(r), Some(g), Some(b)) =
                            (values.next(), values.next(), values.next())
                        {
                            if v == 38 {
                                style.color = Color32::from_rgb(r, g, b)
                            } else {
                                style.background = Color32::from_rgb(r, g, b)
                            }
                        }
                    }
                    Some(5) => {
                        values.next();
                    }
                    _ => {}
                },
                39 => style.color = base,
                49 => style.background = Color32::TRANSPARENT,
                n => {
                    if let Some(c) = ansi_color(n) {
                        style.color = c
                    }
                }
            }
        }
    }
    job.append(&source[start..], 0., style);
    job
}

fn raw(output: &Value) -> String {
    match output["output_type"].as_str() {
        Some("stream") => model::text(&output["text"]),
        Some("error") => {
            let frames = output["traceback"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            if frames.is_empty() {
                format!(
                    "{}: {}",
                    output["ename"].as_str().unwrap_or("Error"),
                    output["evalue"].as_str().unwrap_or_default()
                )
            } else {
                frames
            }
        }
        _ => {
            let data = &output["data"];
            for mime in ["text/plain", "text/markdown", "text/html", "text/latex"] {
                if let Some(text) = data.get(mime) {
                    return model::text(text);
                }
            }
            if let Some(value) = data.get("application/json") {
                return serde_json::to_string_pretty(value).unwrap_or_default();
            }
            if let Some(key) = data.as_object().and_then(|o| o.keys().next()) {
                return format!("Output of type {key}");
            }
            String::new()
        }
    }
}
fn normalize(data: &str) -> String {
    let lines = data.replace("\r\n", "\n");
    let lines = if lines.contains('\r') {
        lines
            .split('\n')
            .map(|s| {
                s.trim_end_matches('\r')
                    .rsplit('\r')
                    .next()
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        lines
    };
    if !lines.contains('\x08') {
        return lines;
    }
    let mut result = String::new();
    for c in lines.chars() {
        if c == '\x08' {
            result.pop();
        } else {
            result.push(c)
        }
    }
    result
}
pub(super) fn plain(output: &Value) -> String {
    escapes()
        .replace_all(&normalize(&raw(output)), "")
        .into_owned()
}
pub(super) fn full_text(cell: &Cell) -> String {
    cell.outputs()
        .iter()
        .map(plain)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone)]
enum Content {
    Text(Arc<egui::Galley>),
    Image(media::Asset, Option<f32>),
    Markdown(Box<markdown::State>),
}
#[derive(Clone, Default)]
pub(super) struct Outputs {
    signature: u64,
    rows: Vec<(Content, f32)>,
    pub expanded: bool,
    pub truncated: bool,
}
impl Outputs {
    pub fn prepare(
        &mut self,
        p: &egui::Painter,
        cell: &Cell,
        width: f32,
        size: f32,
        limit: usize,
        budget: &media::ImageBudget,
    ) -> f32 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (
            cell.outputs(),
            width.to_bits(),
            size.to_bits(),
            limit,
            self.expanded,
            p.pixels_per_point().to_bits(),
            theme_revision(),
        )
            .hash(&mut hash);
        let signature = hash.finish();
        if self.signature != signature {
            self.signature = signature;
            self.rows.clear();
            self.truncated = false;
            let mut lines = 0;
            for out in cell.outputs().iter().take(512) {
                let bundle = &out["data"];
                if let Some((mime, bytes)) = image(bundle) {
                    let requested = out["metadata"][mime]["width"]
                        .as_f64()
                        .filter(|v| *v > 0.)
                        .map(|w| w as f32);
                    self.rows.push((
                        Content::Image(
                            media::Asset::output(bytes, mime == "image/svg+xml", budget),
                            requested,
                        ),
                        25.,
                    ));
                } else if let Some(md) = bundle.get("text/markdown") {
                    let mut state = Box::<markdown::State>::default();
                    let h = state.cell_height(p, &model::text(md), width, None, None, size);
                    self.rows.push((Content::Markdown(state), h));
                } else {
                    let text = normalize(&raw(out));
                    let text = text.strip_suffix('\n').unwrap_or(&text);
                    if text.is_empty() {
                        continue;
                    }
                    let max = if self.expanded { 5000 } else { limit };
                    let count = text.lines().count();
                    let mut text = if lines + count > max {
                        self.truncated = true;
                        text.lines()
                            .take(max.saturating_sub(lines))
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        text.to_owned()
                    };
                    if text.len() > 512 * 1024 {
                        self.truncated = true;
                        text.truncate(text.floor_char_boundary(512 * 1024))
                    }
                    let color = if out["name"] == "stderr" {
                        ERROR()
                    } else {
                        EDITOR_FG()
                    };
                    let job = ansi(&text, color, size, (size * 1.36).round(), width);
                    let galley = p.layout_job(job);
                    let h = galley.size().y;
                    self.rows.push((Content::Text(galley), h));
                    lines += count;
                    if self.truncated {
                        break;
                    }
                }
            }
            self.truncated |= cell.outputs().len() > 512;
        }
        let mut height = 0.;
        for (row, h) in &mut self.rows {
            if let Content::Image(asset, requested) = row {
                if let Some(size) = asset.size() {
                    *h = (size.y * (requested.unwrap_or(size.x).min(width) / size.x.max(1.)))
                        .round();
                } else {
                    asset.pending(p.ctx());
                }
            }
            height += *h;
        }
        if self.truncated {
            height += 25.;
        }
        if height == 0. { 0. } else { height + 18. }
    }
    pub fn copy(&self, ctx: &egui::Context, cell: &Cell) {
        if let [(Content::Image(asset, _), _)] = self.rows.as_slice() {
            asset.copy(ctx)
        } else {
            ctx.copy_text(full_text(cell))
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, area: Rect, id: egui::Id) {
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let mut top = area.top() + 7.;
        let left = area.left() + 9.;
        for (i, (row, h)) in self.rows.iter().enumerate() {
            let pos = Pos2::new(left, top);
            let rect = Rect::from_min_size(pos, Vec2::new((area.width() - 20.).max(1.), *h));
            if rect.intersects(p.clip_rect()) {
                match row {
                    Content::Text(g) => p.galley(pos, g.clone(), FG()),
                    Content::Image(asset, _) => {
                        if let Some(size) = asset.size() {
                            asset.paint(
                                &p,
                                Rect::from_min_size(pos, size * (*h / size.y.max(1.))),
                                false,
                            );
                        } else if !asset.pending(ui.ctx()) {
                            controls::label(
                                &p,
                                rect,
                                "Could not display image",
                                font(13.),
                                FG_DIM(),
                            );
                        }
                    }
                    Content::Markdown(md) => {
                        md.paint_cell(ui, id.with(i), rect);
                    }
                }
            }
            top += *h;
        }
        if self.truncated {
            let rect = Rect::from_min_size(
                Pos2::new(left, top),
                Vec2::new((area.width() - 20.).max(1.), 24.),
            );
            controls::label(
                &p,
                rect,
                if self.expanded {
                    "Output exceeds the preview limit. Copy to read all."
                } else {
                    "Output is truncated. Show more…"
                },
                font(13.),
                LINK(),
            );
            if !self.expanded
                && ui
                    .interact(rect, id.with("more"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                self.expanded = true
            }
        }
    }
}

fn image(data: &Value) -> Option<(&'static str, Vec<u8>)> {
    for kind in [
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/svg+xml",
    ] {
        let Some(value) = data.get(kind) else {
            continue;
        };
        let text = model::text(value);
        if text.len() > 24 * 1024 * 1024 {
            return None;
        }
        let bytes = if kind == "image/svg+xml" {
            text.into_bytes()
        } else {
            let mut data = text.into_bytes();
            data.retain(|b| !b.is_ascii_whitespace());
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .ok()?
        };
        return Some((kind, bytes));
    }
    None
}
