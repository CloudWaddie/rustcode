//! Extend text families with installed system fonts that actually contain
//! the requested characters. A collection shares its data across families,
//! and the symbol fonts keep their private-use codepoints.
use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::sync::{Arc, OnceLock};

fn face(bytes: Vec<u8>, index: u32, example: char) -> Option<FontData> {
    let font = ttf_parser::Face::parse(&bytes, index).ok()?;
    font.glyph_index(example)?;
    Some(FontData::from_blob(Arc::new(bytes), index))
}

#[cfg(not(windows))]
fn system_face(example: char) -> Option<FontData> {
    // fc-match returns its generic default when no font matches. Check the
    // cmap before registering it, including the chosen face of TTC files.
    let query = format!("sans-serif:charset={:x}", example as u32);
    let result = crate::fontconfig_match(&query, "%{index}\n%{file}")?;
    let (index, path) = result.split_once('\n')?;
    let index = index.parse::<u32>().ok()? & 0xffff;
    face(std::fs::read(path).ok()?, index, example)
}

#[cfg(windows)]
fn system_face(example: char) -> Option<FontData> {
    let names: &[&str] = match example {
        '中' => &["msyh.ttc", "YuGothR.ttc", "msgothic.ttc", "simsun.ttc"],
        '한' => &["malgun.ttf", "gulim.ttc"],
        'अ' => &["Nirmala.ttf", "mangal.ttf"],
        'ก' => &["tahoma.ttf", "LeelawUI.ttf"],
        _ => &[],
    };
    let folder = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    names
        .iter()
        .find_map(|name| face(std::fs::read(folder.join(name)).ok()?, 0, example))
}

fn alternatives() -> &'static [(String, FontData)] {
    static FACES: OnceLock<Vec<(String, FontData)>> = OnceLock::new();
    FACES.get_or_init(|| {
        let mut items: Vec<(String, FontData)> = vec![];
        for sample in ['中', '한', 'अ', 'ก'] {
            if items.iter().any(|(_, data)| {
                ttf_parser::Face::parse(data.bytes(), data.index)
                    .ok()
                    .and_then(|font| font.glyph_index(sample))
                    .is_some()
            }) {
                continue;
            }
            let mut data = system_face(sample);
            // macOS often has no Fontconfig. Linux distributions can ship
            // Noto even when the user's Fontconfig only lists Latin faces.
            if sample == '中' && data.is_none() {
                data = [
                    "/System/Library/Fonts/PingFang.ttc",
                    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                ]
                .into_iter()
                .find_map(|path| face(std::fs::read(path).ok()?, 0, sample));
            }
            if let Some(data) = data {
                items.push((format!("fallback-{:x}", sample as u32), data));
            }
        }
        items
    })
}

pub fn register(definitions: &mut FontDefinitions) {
    for (name, face) in alternatives() {
        definitions
            .font_data
            .insert(name.clone(), Arc::new(face.clone()));
        for (family, fonts) in &mut definitions.families {
            if matches!(family,FontFamily::Name(n) if n.as_ref()=="seti"||n.starts_with("tab-")) {
                continue;
            }
            fonts.push(name.clone());
        }
    }
}

pub fn register_editor(ctx: &egui::Context, family: &FontFamily, bold: &FontFamily) {
    use egui::{FontInsert, FontPriority, InsertFontFamily};
    for (name, face) in alternatives() {
        ctx.add_font(FontInsert::new(
            &format!("{name}-{family:?}"),
            face.clone(),
            vec![
                InsertFontFamily {
                    family: family.clone(),
                    priority: FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: bold.clone(),
                    priority: FontPriority::Lowest,
                },
            ],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verify_font_cmap_and_collection_index_before_registration() {
        let data = include_bytes!("../assets/DejaVuSans.ttf");
        assert!(face(data.to_vec(), 0, 'π').is_some());
        assert!(face(data.to_vec(), 0, '中').is_none());
        assert!(face(data.to_vec(), 3, 'π').is_none());
        assert!(face(b"wOF2".to_vec(), 0, 'A').is_none());
    }
}
