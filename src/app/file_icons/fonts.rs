use super::*;
use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

pub(super) fn character(def: &Value) -> Option<char> {
    let raw = def.get("fontCharacter")?.as_str()?;
    if let Some(code) = raw.strip_prefix('\\') {
        char::from_u32(u32::from_str_radix(code, 16).ok()?)
    } else {
        let mut chars = raw.chars();
        let glyph = chars.next()?;
        chars.next().is_none().then_some(glyph)
    }
}

pub(super) fn font_info<'a>(doc: &'a Value, def: &Value) -> Option<&'a Value> {
    let fonts = doc["fonts"].as_array()?;
    match def["fontId"].as_str() {
        Some(id) => fonts.iter().find(|item| item["id"].as_str() == Some(id)),
        None => fonts.first(),
    }
}

fn sfnt(bytes: Vec<u8>) -> Option<Vec<u8>> {
    // Bound compressed and declared SFNT sizes before attempting decompression.
    let format = bytes.get(..4)?;
    let data = if matches!(format, b"wOFF" | b"wOF2") {
        let size = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        if !(12..=16 * 1024 * 1024).contains(&size) {
            return None;
        }
        std::panic::catch_unwind(|| {
            if format == b"wOFF" {
                wuff::decompress_woff1(&bytes)
            } else {
                wuff::decompress_woff2(&bytes)
            }
        })
        .ok()?
        .ok()?
    } else {
        bytes
    };
    if data.len() > 16 * 1024 * 1024 {
        return None;
    }
    ttf_parser::Face::parse(&data, 0).ok()?;
    Some(data)
}

pub(super) fn load(source: &Source, info: &Value) -> Option<Vec<u8>> {
    info["src"]
        .as_array()?
        .iter()
        .take(8)
        .find_map(|entry| sfnt(source.asset(entry["path"].as_str()?, 8 * 1024 * 1024)?))
}

#[derive(Default)]
struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y)
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y)
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y)
    }
    fn close(&mut self) {
        self.0.close()
    }
}

pub(super) fn mask(bytes: &[u8], glyph: char, size: u32, scale: f32) -> Option<egui::ColorImage> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let mut outline = Outline::default();
    face.outline_glyph(face.glyph_index(glyph)?, &mut outline)?;
    let path = outline.0.finish()?;
    let bounds = path.bounds();
    let center = size as f32 / 2.;
    let factor = (scale * size as f32 / face.units_per_em() as f32)
        .min(size as f32 / bounds.width().max(bounds.height()).max(1.));
    let tx = center - (bounds.left() + bounds.right()) * factor / 2.;
    let ty = center + (bounds.top() + bounds.bottom()) * factor / 2.;
    let mut pixmap = Pixmap::new(size, size)?;
    let mut paint = Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_row(factor, 0., 0., -factor, tx, ty),
        None,
    );
    Some(egui::ColorImage::from_rgba_premultiplied(
        [size as usize; 2],
        pixmap.data(),
    ))
}
