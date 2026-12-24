use super::{catalog::Sheet, *};
use egui::Color32;

pub(super) fn palette(id: &str, kind: &str, s: &Sheet) -> Palette {
    let mut p = match id {
        "Dark 2026" => THEME_2026_DARK,
        "Light 2026" => THEME_2026_LIGHT,
        "Dark Modern" => THEME_DARK_MODERN,
        "Light Modern" => THEME_LIGHT_MODERN,
        "Dark+" => THEME_DARK_PLUS,
        "Light+" => THEME_LIGHT_PLUS,
        "Visual Studio Dark" => THEME_DARK_VS,
        "Visual Studio Light" => THEME_LIGHT_VS,
        _ => match kind {
            "vs" => THEME_LIGHT_PLUS,
            "hc-light" => THEME_HC_LIGHT,
            "hc-black" => THEME_HC_BLACK,
            _ => THEME_DARK_PLUS,
        },
    };
    let c = |keys: &[&str], default: Color32| {
        keys.iter()
            .find_map(|k| s.colors.get(*k).copied())
            .unwrap_or(default)
    };
    p.editor_bg = c(&["editor.background"], p.editor_bg);
    p.editor_fg = c(&["editor.foreground"], p.editor_fg);
    p.fg = c(&["foreground"], p.fg);
    p.fg_dim = c(&["descriptionForeground", "icon.foreground"], p.fg_dim);
    p.fg_disabled = c(&["disabledForeground"], p.fg_disabled);
    p.fg_bright = c(
        &["list.activeSelectionForeground", "tab.activeForeground"],
        p.fg_bright,
    );
    p.bg = c(
        &[
            "modernUI.shellBackground",
            "titleBar.activeBackground",
            "sideBar.background",
        ],
        p.bg,
    );
    p.panel_alt = c(
        &[
            "quickInput.background",
            "editorWidget.background",
            "menu.background",
            "editorGroupHeader.tabsBackground",
        ],
        p.panel_alt,
    );
    p.border = c(
        &[
            "surface.border",
            "sideBar.border",
            "editorGroup.border",
            "panel.border",
            "contrastBorder",
        ],
        p.border,
    );
    p.input_border = c(
        &["input.border", "dropdown.border", "contrastBorder"],
        p.input_border,
    );
    p.button = c(&["button.background"], p.button);
    p.button_hover = c(&["button.hoverBackground"], p.button_hover);
    p.badge = c(
        &["badge.background", "activityBarBadge.background"],
        p.badge,
    );
    p.link = c(&["textLink.foreground", "list.highlightForeground"], p.link);
    p.selection = c(&["editor.selectionBackground"], p.selection);
    p.line_highlight = c(&["editor.lineHighlightBackground"], p.line_highlight);
    p.error = c(&["errorForeground", "editorError.foreground"], p.error);
    p.warning = c(
        &["editorWarning.foreground", "list.warningForeground"],
        p.warning,
    );
    p.success = c(
        &[
            "testing.iconPassed",
            "gitDecoration.addedResourceForeground",
        ],
        p.success,
    );
    p.hover = c(
        &[
            "toolbar.hoverBackground",
            "menubar.selectionBackground",
            "list.hoverBackground",
        ],
        p.hover,
    );
    p.active = c(
        &[
            "activityBar.activeBackground",
            "list.activeSelectionBackground",
        ],
        p.active,
    );
    p.welcome_card = c(&["welcomePage.tileBackground"], p.welcome_card);
    if let Some(accent) = s.colors.get("focusBorder").filter(|c| c.a() > 0) {
        let [r, g, b, _] = accent.to_srgba_unmultiplied();
        p.accent = Color32::from_rgb(r, g, b);
    }
    let scope =
        |keys: &[&str], default: Color32| keys.iter().find_map(|k| s.scope(k)).unwrap_or(default);
    p.syn_keyword = scope(&["keyword", "storage.type"], p.syn_keyword);
    p.syn_control = scope(&["keyword.control"], p.syn_control);
    p.syn_string = scope(&["string.quoted"], p.syn_string);
    p.syn_comment = scope(&["comment.line"], p.syn_comment);
    p.syn_type = scope(
        &["entity.name.type", "support.type", "storage.type"],
        p.syn_type,
    );
    p.syn_function = scope(
        &["entity.name.function", "support.function"],
        p.syn_function,
    );
    p.syn_number = scope(&["constant.numeric"], p.syn_number);
    p.syn_variable = scope(&["variable.other.readwrite", "variable"], p.syn_variable);
    p.syn_operator = scope(&["keyword.operator"], p.syn_operator);
    p.syn_property = scope(
        &["variable.other.property", "support.type.property-name"],
        p.syn_property,
    );
    p.syn_bracket = scope(&["constant.character.escape"], p.syn_bracket);
    p.syn_md_heading = scope(&["markup.heading"], p.syn_md_heading);
    p
}
/// Missing keys inherit the workbench defaults for the declared UI style.
/// This matters in particular for older themes consisting mostly of syntax
/// rules. Inherit before applying user and folder overrides.
pub(super) fn defaults(kind: &str, sheet: &mut Sheet) {
    let hc = kind.starts_with("hc-");
    let light = matches!(kind, "vs" | "hc-light");
    let value = |dark: u32, pale: u32| {
        let rgb = if light { pale } else { dark };
        Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    };
    if !hc {
        for (key, dark, pale) in [
            ("titleBar.activeBackground", 0x3c3c3c, 0xdddddd),
            ("titleBar.activeForeground", 0xcccccc, 0x333333),
            ("sideBar.background", 0x252526, 0xf3f3f3),
            ("activityBar.background", 0x333333, 0x2c2c2c),
            ("activityBar.foreground", 0xffffff, 0xffffff),
            ("statusBar.background", 0x007acc, 0x007acc),
            ("statusBar.foreground", 0xffffff, 0xffffff),
            ("statusBar.noFolderBackground", 0x68217a, 0x68217a),
            ("editorGroupHeader.tabsBackground", 0x252526, 0xf3f3f3),
            ("tab.activeForeground", 0xffffff, 0x333333),
            ("input.background", 0x3c3c3c, 0xffffff),
            ("editorWidget.background", 0x252526, 0xf3f3f3),
            ("list.activeSelectionBackground", 0x04395e, 0x0060c0),
            ("list.inactiveSelectionBackground", 0x37373d, 0xe4e6f1),
            ("list.hoverBackground", 0x2a2d2e, 0xf0f0f0),
            ("button.background", 0x0e639c, 0x007acc),
            ("foreground", 0xcccccc, 0x616161),
            ("descriptionForeground", 0x969696, 0x717171),
            ("editorLineNumber.foreground", 0x858585, 0x237893),
            ("editorLineNumber.activeForeground", 0xc6c6c6, 0x0b216f),
        ] {
            sheet
                .colors
                .entry(key.into())
                .or_insert_with(|| value(dark, pale));
        }
        sheet
            .colors
            .entry("statusBarItem.prominentBackground".into())
            .or_insert(Color32::from_black_alpha(128));
        if let Some(&fg) = sheet.colors.get("activityBar.foreground") {
            sheet
                .colors
                .entry("activityBar.inactiveForeground".into())
                .or_insert_with(|| fg.gamma_multiply(0.4));
        }
    }
    if let Some(&fg) = sheet.colors.get("tab.activeForeground") {
        sheet
            .colors
            .entry("tab.inactiveForeground".into())
            .or_insert_with(|| fg.gamma_multiply(if light { 0.7 } else { 0.5 }));
    }
    if let Some(&bg) = sheet.colors.get("list.activeSelectionBackground") {
        let banner = if light && !hc {
            let [r, g, b, a] = bg.to_srgba_unmultiplied();
            let darker = |n: u8| (n as f32 * 0.7).round() as u8;
            Color32::from_rgba_unmultiplied(darker(r), darker(g), darker(b), a)
        } else {
            bg
        };
        sheet
            .colors
            .entry("banner.background".into())
            .or_insert(banner);
    }
}
