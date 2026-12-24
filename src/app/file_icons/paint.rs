use super::*;
use std::cell::RefCell;

struct Layer {
    texture: egui::TextureHandle,
    // Mask layers follow the current foreground, even during color theme preview.
    tint: Option<Color32>,
}
#[derive(Default)]
pub(super) struct Cache {
    textures: RefCell<HashMap<(String, u32), Vec<Layer>>>,
    fonts: RefCell<HashMap<String, Option<Vec<u8>>>>,
}
impl Cache {
    fn layers(
        &self,
        ctx: &egui::Context,
        theme: &Active,
        id: &str,
        def: &Value,
        size: u32,
    ) -> Vec<Layer> {
        let mut layers = vec![];
        let mut add = |pixels: egui::ColorImage, tint: Option<Color32>| {
            layers.push(Layer {
                texture: ctx.load_texture(
                    format!("icon/{}/{id}/{size}", theme.choice.id),
                    pixels,
                    egui::TextureOptions::LINEAR,
                ),
                tint,
            })
        };
        let source = &theme.choice.source;
        if let Some(glyph) = fonts::character(def)
            && let Some(font) = fonts::font_info(&theme.doc, def)
        {
            let name = font["id"].as_str().unwrap_or_default();
            let mut fonts = self.fonts.borrow_mut();
            if fonts.len() < 8 || fonts.contains_key(name) {
                let data = fonts
                    .entry(name.to_owned())
                    .or_insert_with(|| fonts::load(source, font));
                let scale = def["fontSize"]
                    .as_str()
                    .or_else(|| font["size"].as_str())
                    .and_then(|s| s.strip_suffix('%'))
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(100.)
                    .clamp(25., 250.)
                    / 100.;
                if let Some(image) = data
                    .as_deref()
                    .and_then(|b| fonts::mask(b, glyph, size, scale))
                {
                    add(image, def["fontColor"].as_str().and_then(parse_theme_color));
                }
            }
        }
        for (key, mask) in [
            ("iconPath", theme.doc["usesCurrentColor"] == true),
            ("iconMaskPath", true),
        ] {
            let Some(data) = def[key]
                .as_str()
                .and_then(|path| source.asset(path, 2 * 1024 * 1024))
            else {
                continue;
            };
            let Ok(mut image) = media::icon_image(&data, size) else {
                continue;
            };
            if mask {
                for c in image.pixels_mut() {
                    *c = Color32::from_white_alpha(c.a())
                }
            }
            add(image, (!mask).then_some(Color32::WHITE));
        }
        layers
    }

    pub(super) fn paint(
        &self,
        p: &egui::Painter,
        pos: Pos2,
        theme: &Active,
        id: &str,
        points: f32,
    ) -> bool {
        let Some(def) = theme.doc["iconDefinitions"].get(id) else {
            return false;
        };
        if matches!(theme.choice.source, Source::Seti) {
            let Some(glyph) = fonts::character(def) else {
                return false;
            };
            p.text(
                pos,
                Align2::CENTER_CENTER,
                glyph.to_string(),
                seti_font(points),
                def["fontColor"]
                    .as_str()
                    .and_then(parse_theme_color)
                    .unwrap_or_else(FG),
            );
            return true;
        }
        let scale = p.pixels_per_point();
        let size = (16. * scale).round().clamp(8., 96.) as u32;
        let mut cache = self.textures.borrow_mut();
        if cache.len() >= 1024 {
            cache.clear()
        }
        let layers = cache
            .entry((id.into(), size))
            .or_insert_with(|| self.layers(p.ctx(), theme, id, def, size));
        for layer in &*layers {
            let dims = layer.texture.resolution_vec2();
            let wh = dims * (16. / dims.max_elem());
            let start = ((pos - wh / 2.) * scale).round() / scale;
            p.image(
                layer.texture.id(),
                Rect::from_min_size(start, wh),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                layer.tint.unwrap_or_else(|| themed("foreground", FG())),
            );
        }
        !layers.is_empty()
    }
}
