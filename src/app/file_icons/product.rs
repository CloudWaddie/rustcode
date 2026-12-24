//! A product icon theme supplies glyphs, often at different character codes
//! from the bundled Codicons. Give its font a private, restricted Unicode map
//! so a new icon never takes over ordinary text or unrelated UI symbols.
use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

const PREFIX: &str = "workbench-product-icons/";

#[derive(Default)]
pub(super) struct Product {
    selected: Option<String>,
    faces: Vec<Arc<egui::FontData>>,
    pending: bool,
}

fn icon_code(name: &str) -> Option<u32> {
    static CODES: OnceLock<HashMap<String, u32>> = OnceLock::new();
    let library = CODES.get_or_init(|| {
        catalog::bundled("codicons.json")
            .and_then(|raw| serde_json::from_slice(raw).ok())
            .unwrap_or_default()
    });
    library.get(name).copied().or_else(|| {
        Some(match name {
            "explorer-view-icon" => icons::FILES,
            "search-view-icon" => icons::SEARCH,
            "source-control-view-icon" => icons::SOURCE_CONTROL,
            "run-view-icon" => icons::RUN,
            "extensions-view-icon" => icons::EXTENSIONS,
            "accounts-view-bar-icon" => icons::ACCOUNT,
            "settings-view-bar-icon" => icons::SETTINGS_GEAR,
            "tree-item-expanded" => icons::CHEVRON_DOWN,
            "widget-close" | "dialog-close" => icons::CLOSE,
            "dialog-info" => icons::INFO,
            "dialog-warning" => icons::WARNING,
            "dialog-error" => icons::ERROR,
            _ => return None,
        } as u32)
    })
}

// Replace only the in-memory cmap directory entry. A format 12 subtable
// represents an arbitrary sparse set of Unicode-to-glyph mappings.
fn remap(mut data: Vec<u8>, map: &BTreeMap<u32, char>) -> Option<Vec<u8>> {
    if !matches!(data.get(..4)?, b"OTTO" | b"\0\x01\0\0" | b"true") {
        return None;
    }
    let face = ttf_parser::Face::parse(&data, 0).ok()?;
    let pairs: Vec<_> = map
        .iter()
        .filter_map(|(&code, &character)| Some((code, u32::from(face.glyph_index(character)?.0))))
        .collect();
    if pairs.is_empty() {
        return None;
    }
    let count = u16::from_be_bytes(data.get(4..6)?.try_into().ok()?) as usize;
    let index = data
        .get(12..12 + 16 * count)?
        .chunks_exact(16)
        .position(|row| &row[..4] == b"cmap")?;
    let table = 12 + 16 * index;
    let n = u32::try_from(pairs.len()).ok()?;
    let mut cmap = Vec::new();
    // version, number of records, Windows Unicode full repertoire, offset
    for word in [1u32, 0x0003000a, 12, 0x000c0000, 16 + 12 * n, 0, n] {
        cmap.extend_from_slice(&word.to_be_bytes());
    }
    for (code, glyph) in pairs {
        for value in [code, code, glyph] {
            cmap.extend_from_slice(&value.to_be_bytes())
        }
    }
    let checksum = cmap.chunks_exact(4).fold(0u32, |sum, b| {
        sum.wrapping_add(u32::from_be_bytes(b.try_into().unwrap()))
    });
    data.resize(data.len().next_multiple_of(4), 0);
    let len = data.len() as u32;
    data[table + 4..table + 8].copy_from_slice(&checksum.to_be_bytes());
    data[table + 8..table + 12].copy_from_slice(&len.to_be_bytes());
    data[table + 12..table + 16].copy_from_slice(&(cmap.len() as u32).to_be_bytes());
    data.extend(cmap);
    ttf_parser::Face::parse(&data, 0).ok()?;
    Some(data)
}

fn load(source: &Source) -> Option<Vec<Arc<egui::FontData>>> {
    if matches!(source, Source::Disabled) {
        return Some(vec![]);
    }
    let doc = source.document()?;
    let defs = doc["iconDefinitions"].as_object()?;
    let mut faces = vec![];
    let mut bytes = 0;
    for (i, info) in doc["fonts"].as_array()?.iter().take(8).enumerate() {
        let mut codes = BTreeMap::new();
        for (key, def) in defs {
            if !def["fontId"].as_str().map_or(i == 0, |id| info["id"] == id) {
                continue;
            }
            if let (Some(code), Some(glyph)) = (icon_code(key), fonts::character(def)) {
                codes.insert(code, glyph);
            }
        }
        if codes.is_empty() {
            continue;
        }
        if let Some(data) = fonts::load(source, info).and_then(|data| remap(data, &codes)) {
            bytes += data.len();
            if bytes > 24 * 1024 * 1024 {
                break;
            }
            faces.push(Arc::new(egui::FontData::from_owned(data)));
        }
    }
    (!faces.is_empty()).then_some(faces)
}

impl Product {
    pub(super) fn id(&self) -> &str {
        self.selected.as_deref().unwrap_or("Default")
    }
    pub(super) fn invalidate(&mut self) {
        self.selected = None;
        if !self.faces.is_empty() {
            self.pending = true;
            self.faces.clear()
        }
    }
    pub(super) fn select(&mut self, choice: &Choice) -> bool {
        if self.id() == choice.id {
            return true;
        }
        let Some(faces) = load(&choice.source) else {
            self.invalidate();
            return false;
        };
        self.faces = faces;
        self.selected = Some(choice.id.clone());
        self.pending = true;
        true
    }
    pub(super) fn sync(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.pending) {
            return;
        }
        let mut definitions = ctx.fonts(|f| f.definitions().clone());
        definitions
            .font_data
            .retain(|name, _| !name.starts_with(PREFIX));
        for fonts in definitions.families.values_mut() {
            fonts.retain(|name| !name.starts_with(PREFIX));
        }
        for (i, face) in self.faces.iter().enumerate() {
            let name = format!("{PREFIX}{i}");
            definitions.font_data.insert(name.clone(), face.clone());
            for fonts in definitions.families.values_mut() {
                if let Some(index) = fonts.iter().position(|n| n == "codicon") {
                    fonts.insert(index, name.clone());
                }
            }
        }
        ctx.set_fonts(definitions);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remapped_product_icons_only_override_specified_glyphs() {
        let source = include_bytes!("../../../assets/codicon.ttf").to_vec();
        let expected = ttf_parser::Face::parse(&source, 0)
            .unwrap()
            .glyph_index(icons::RUN)
            .unwrap();
        let code = icon_code("files").unwrap();
        assert_eq!(code, icons::FILES as u32);
        let font = remap(source, &BTreeMap::from([(code, icons::RUN)])).unwrap();
        let face = ttf_parser::Face::parse(&font, 0).unwrap();
        assert_eq!(face.glyph_index(icons::FILES), Some(expected));
        assert_eq!(face.glyph_index(icons::RUN), None);
        assert_eq!(face.glyph_index('A'), None);
    }
}
