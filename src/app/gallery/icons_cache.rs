use super::*;
use std::io::Read;

#[derive(Default)]
pub(super) struct Cache {
    textures: HashMap<String, Option<egui::TextureHandle>>,
    requests: HashMap<String, Reply<Arc<egui::ColorImage>>>,
}
fn load_icon(card: &Card) -> Result<Arc<egui::ColorImage>, String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let bytes = match &card.source {
        Source::Registry(release) => {
            registry::bytes(release.asset("icon").ok_or("No icon")?, LIMIT)?
        }
        Source::Local(local) => {
            let path = extensions::resource(
                &local.root,
                local.manifest["icon"].as_str().ok_or("No icon")?,
            )
            .ok_or("Missing icon")?;
            let mut data = vec![];
            fs::File::open(path)
                .map_err(|e| e.to_string())?
                .take(LIMIT + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() as u64 > LIMIT {
                return Err("Icon is too large".into());
            }
            data
        }
        _ => return Err("No icon".into()),
    };
    media::thumbnail(&bytes)
}

impl Cache {
    pub fn poll(&mut self, ctx: &egui::Context) {
        if self.textures.len() > 256 {
            self.textures.clear();
        }
        self.requests.retain(|key, rx| {
            let Some(result) = receive(rx) else {
                return true;
            };
            self.textures.insert(
                key.clone(),
                result
                    .ok()
                    .map(|icon| ctx.load_texture("extension", icon, egui::TextureOptions::LINEAR)),
            );
            false
        });
    }
    pub fn paint(&mut self, p: &egui::Painter, bounds: Rect, card: &Card, dim: bool) {
        if !bounds.intersects(p.clip_rect()) {
            return;
        }
        let key = card.key();
        let alpha = if dim { 0.48 } else { 1. };
        let large = bounds.width() > 75.;
        if let Some(Some(texture)) = self.textures.get(&key) {
            let size = texture.resolution_vec2();
            let scale = (bounds.height() / size.y).min(bounds.width() / size.x);
            let rect = Rect::from_center_size(bounds.center(), size * scale);
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE.gamma_multiply(alpha),
            );
        } else {
            let glyph = if let Source::Builtin(_, icon) = card.source {
                let color = match card.id.as_str() {
                    "vscode.git" => Color32::from_rgb(219, 90, 64),
                    "vscode.markdown-language-features" => Color32::from_rgb(50, 128, 172),
                    _ => ACCENT(),
                };
                p.circle_filled(
                    bounds.center(),
                    bounds.width() * 0.5,
                    color.gamma_multiply(alpha),
                );
                icon
            } else {
                if self.requests.len() < 4
                    && !self.requests.contains_key(&key)
                    && !self.textures.contains_key(&key)
                {
                    let item = card.clone();
                    self.requests
                        .insert(key, task(p.ctx(), move || load_icon(&item)));
                }
                icons::EXTENSIONS
            };
            let color = if card.builtin() {
                Color32::WHITE
            } else {
                FG_DIM()
            };
            p.text(
                bounds.center(),
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(if large { bounds.width() * 0.6 } else { 22. }),
                color.gamma_multiply(alpha),
            );
        }
    }
}
