use super::*;
use serde_json::json;

#[test]
fn shipped_themes_resolve_all_svg_assets_including_mask_layers() {
    let mut counts = (0, 0);
    for entry in catalog::list([]) {
        let active = Active::read(&entry).unwrap();
        if !matches!(entry.source, Source::Shipped(_)) {
            continue;
        }
        for def in active.doc["iconDefinitions"].as_object().unwrap().values() {
            for key in ["iconPath", "iconMaskPath"] {
                let Some(name) = def[key].as_str() else {
                    continue;
                };
                let data = entry.source.asset(name, 2 * 1024 * 1024).unwrap();
                let img = media::icon_image(&data, 16).unwrap();
                assert_eq!(img.resolution(), [16, 16], "{name}");
                if key == "iconMaskPath" {
                    counts.1 += 1
                } else {
                    counts.0 += 1
                }
                assert!(
                    img.pixels().iter().any(|c| c.a() > 0) || def["iconMaskPath"].is_string(),
                    "{name}"
                );
            }
        }
    }
    assert_eq!(counts, (334, 44));
}

#[test]
fn file_associations_use_names_then_longest_extension_then_language_and_variants() {
    let doc = json!({
        "file":"fallback",
        "fileNames":{"src/a.test.js":"special","readme":"readme"},
        "fileExtensions":{"test.js":"test","js":"js"},
        "languageIds":{"rust":"rust","json":"json","python":"python"},
        "light":{"file":"paper","languageIds":{"rust":"rust-white"}},
        "highContrast":{"file":"outlined"}
    });
    let dark = Associations::new(&doc, "vs-dark");
    for (name, expected) in [
        ("SRC/A.test.JS", "special"),
        ("src/b.TEST.js", "test"),
        ("a.js", "js"),
        ("README", "readme"),
        ("main.RS", "rust"),
        ("settings.jsonc", "json"),
        ("unknown.xyz", "fallback"),
    ] {
        assert_eq!(dark.file(Path::new(name), None), Some(expected), "{name}")
    }
    assert_eq!(dark.file(Path::new("f"), Some("python")), Some("python"));
    assert_eq!(
        Associations::new(&doc, "vs").file(Path::new("a.rs"), None),
        Some("rust-white")
    );
    assert_eq!(
        Associations::new(&doc, "hc-light").file(Path::new("a.qq"), None),
        Some("outlined")
    );
}

#[test]
fn file_icon_preview_reverts_to_workspace_choice_and_respects_null() {
    let mut icons = State::default();
    let user = Map::from_iter([("workbench.iconTheme".into(), json!("vs-minimal"))]);
    let workspace = Map::from_iter([("workbench.iconTheme".into(), Value::Null)]);
    icons.configure([].into_iter(), 0, &user, &workspace);
    assert!(!icons.enabled());
    assert!(icons.preview(Kind::File, "vscode-modern-icons"));
    assert!(icons.folders() && icons.enabled());
    let assoc = icons.files.as_ref().unwrap().associations();
    assert_eq!(
        assoc.folder(Path::new("src/.git"), false, false),
        Some("_git_folder")
    );
    assert_eq!(
        assoc.folder(Path::new("src"), true, true),
        Some("_folderOpen")
    );
    icons.restore();
    assert!(!icons.enabled());
    icons.configure([].into_iter(), 0, &user, &Map::new());
    assert_eq!(icons.selected(Kind::File), "vs-minimal");
    assert!(icons.preview(Kind::File, "vs-seti"));
    let doc = &icons.files.as_ref().unwrap().doc;
    assert_eq!(
        Associations::new(doc, "vs-dark").file(Path::new(".gitignore"), None),
        Some("_git")
    );
    assert_eq!(
        Associations::new(doc, "vs-dark").file(Path::new("a.test.js"), None),
        Some("_javascript_1")
    );
    assert!(!icons.folders());
    icons.restore();
    assert_eq!(icons.selected(Kind::File), "vs-minimal");
}

#[test]
fn custom_package_accepts_sibling_icons_but_rejects_paths_outside_extension() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("theme");
    fs::create_dir_all(root.join("themes")).unwrap();
    fs::write(root.join("image.svg"), "<svg/>").unwrap();
    fs::write(temp.path().join("outside.txt"), "outside").unwrap();
    let path = root.join("themes/one.json");
    fs::write(
        &path,
        "{ // theme\n \"iconDefinitions\":{}, \"file\":\"test\",}",
    )
    .unwrap();
    let source = Source::Package {
        root: root.clone(),
        path,
    };
    assert!(source.document().is_some());
    assert_eq!(source.asset("../image.svg", 24).unwrap(), b"<svg/>");
    assert!(source.asset("../image.svg", 3).is_none());
    assert!(source.asset("../../outside.txt", 64).is_none());
    assert!(source.asset("https://example.org/icon.svg", 64).is_none());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(temp.path().join("outside.txt"), root.join("link")).unwrap();
        assert!(source.asset("../link", 64).is_none());
    }
}

#[test]
fn custom_icon_font_resolves_encoded_and_literal_glyphs() {
    let code = fonts::character(&json!({"fontCharacter":"\\EA60"})).unwrap();
    assert_eq!(code, icons::ADD);
    assert_eq!(fonts::character(&json!({"fontCharacter":code})), Some(code));
    let image = fonts::mask(include_bytes!("../../../assets/codicon.ttf"), code, 32, 1.).unwrap();
    assert!(image.pixels().iter().any(|p| p.a() > 0));
}
