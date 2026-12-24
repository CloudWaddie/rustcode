#![windows_subsystem = "windows"]

mod app;
mod cli;
mod instance;
mod copilot;
mod dap;
mod debug;
mod exthost;
mod extensions;
mod fonts;
mod icons;
mod lsp;
mod mcp;
mod storage;
mod stdio;
mod sync;
mod textmate;
mod theme;
mod updater;

use app::VSCodeClone;
use eframe::egui;
use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

// Fontconfig may resolve a generic family to a web font (WOFF/WOFF2).
// egui expects sfnt data and panics when an invalid face is first used.
fn read_font(path: impl AsRef<std::path::Path>) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    ttf_parser::Face::parse(&data, 0).ok()?;
    Some(data)
}

pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(not(windows))]
fn fontconfig_match(query: &str, field: &str) -> Option<String> {
    let output = quiet_command("fc-match").arg("-f").arg(field).arg(query).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string()).filter(|value| !value.is_empty())
}

#[cfg(not(windows))]
fn exact_system_font(family: &str, bold: bool) -> Option<Vec<u8>> {
    let query = if bold { format!("{family}:style=Bold") } else { family.to_string() };
    let matched = fontconfig_match(&query, "%{family}")?;
    let exact = matched.split(',').next().unwrap_or_default().trim().eq_ignore_ascii_case(family);
    if !exact { return None; }
    let path = fontconfig_match(&query, "%{file}")?;
    read_font(path)
}

#[cfg(not(windows))]
fn generic_system_font(family: &str, bold: bool) -> Option<Vec<u8>> {
    let query = if bold { format!("{family}:style=Bold") } else { family.to_string() };
    let path = fontconfig_match(&query, "%{file}")?;
    read_font(path)
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    #[cfg(windows)]
    if let Some(segoe) = read_font(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("Segoe UI".into(), Arc::new(FontData::from_owned(segoe)));
        if let Some(bold) = read_font(r"C:\Windows\Fonts\segoeuib.ttf") {
            fonts.font_data.insert("SystemUIBold".into(), Arc::new(FontData::from_owned(bold)));
        }
        if let Some(italic) = read_font(r"C:\Windows\Fonts\segoeuii.ttf") {
            fonts.font_data.insert("SystemUIItalic".into(), Arc::new(FontData::from_owned(italic)));
        }
    }
    #[cfg(not(windows))]
    {
        // VS Code's workbench font stack is system-ui/Ubuntu/Droid Sans — browsers match each
        // family exactly in order, so replicate that: exact Ubuntu first, then system-ui.
        let ui_regular = exact_system_font("Ubuntu", false).or_else(|| generic_system_font("system-ui", false));
        let ui_bold = exact_system_font("Ubuntu", true).or_else(|| generic_system_font("system-ui", true));
        if let Some(system) = ui_regular {
            fonts.font_data.insert("SystemUI".into(), Arc::new(FontData::from_owned(system)));
        }
        if let Some(system_bold) = ui_bold {
            fonts.font_data.insert("SystemUIBold".into(), Arc::new(FontData::from_owned(system_bold)));
        }
        // Resolve "monospace" through fontconfig exactly like Chromium does for VS Code's
        // `"Droid Sans Mono", monospace` editor stack, so the same physical font file is used.
        // CSS stack semantics for `"Droid Sans Mono", monospace`: exact Droid first if installed.
        let mono_path = if exact_system_font("Droid Sans Mono", false).is_some() {
            fontconfig_match("Droid Sans Mono", "%{file}")
        } else {
            fontconfig_match("monospace", "%{file}")
        };
        if let Some(path) = mono_path {
            if let Some(regular) = read_font(&path) {
                fonts.font_data.insert("SystemMono".into(), Arc::new(FontData::from_owned(regular)));
            }
            let family = fontconfig_match("monospace", "%{family}").unwrap_or_default();
            let family = family.split(',').next().unwrap_or_default().trim().to_string();
            if !family.is_empty() {
                if let Some(bold) = exact_system_font(&family, true) {
                    fonts.font_data.insert("SystemMonoBold".into(), Arc::new(FontData::from_owned(bold)));
                }
            }
        }
        if !fonts.font_data.contains_key("SystemMono") {
            let mono = ["Ubuntu Mono", "Liberation Mono", "DejaVu Sans Mono"].iter()
                .find(|family| exact_system_font(family, false).is_some())
                .copied();
            if let Some(family) = mono {
                if let Some(regular) = exact_system_font(family, false) {
                    fonts.font_data.insert("SystemMono".into(), Arc::new(FontData::from_owned(regular)));
                }
                if let Some(bold) = exact_system_font(family, true) {
                    fonts.font_data.insert("SystemMonoBold".into(), Arc::new(FontData::from_owned(bold)));
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(consolas) = read_font(r"C:\Windows\Fonts\consola.ttf") {
            fonts.font_data.insert("SystemMono".into(), Arc::new(FontData::from_owned(consolas)));
        }
        if let Some(consolas_bold) = read_font(r"C:\Windows\Fonts\consolab.ttf") {
            fonts.font_data.insert("SystemMonoBold".into(), Arc::new(FontData::from_owned(consolas_bold)));
        }
    }
    fonts.font_data.insert(
        "DejaVuSans".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/DejaVuSans.ttf"))),
    );
    fonts.font_data.insert(
        "DejaVuSansBold".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/DejaVuSans-Bold.ttf"))),
    );
    fonts.font_data.insert(
        "DejaVuSansOblique".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/DejaVuSans-Oblique.ttf"))),
    );
    fonts.font_data.insert(
        "DejaVuSansMono".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/DejaVuSansMono.ttf"))),
    );
    fonts.font_data.insert(
        "DejaVuSansMonoBold".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/DejaVuSansMono-Bold.ttf"))),
    );
    fonts.font_data.insert(
        "seti".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/seti.ttf"))),
    );
    fonts.font_data.insert(
        "codicon".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/codicon.ttf"))),
    );
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(family.clone()).or_default();
        list.insert(0, "codicon".into());
        list.push("seti".into());
        if family == FontFamily::Proportional {
            #[cfg(windows)]
            if fonts.font_data.contains_key("Segoe UI") { list.insert(1, "Segoe UI".into()); }
            #[cfg(not(windows))]
            if fonts.font_data.contains_key("SystemUI") { list.insert(1, "SystemUI".into()); }
            list.insert(if fonts.font_data.contains_key("Segoe UI") || fonts.font_data.contains_key("SystemUI") { 2 } else { 1 }, "DejaVuSans".into());
        } else {
            if fonts.font_data.contains_key("SystemMono") { list.insert(1, "SystemMono".into()); }
            list.insert(if fonts.font_data.contains_key("SystemMono") { 2 } else { 1 }, "DejaVuSansMono".into());
        }
    }
    fonts.families.insert(
        FontFamily::Name("seti".into()),
        vec!["seti".into()],
    );
    fonts.families.insert(
        FontFamily::Name("italic".into()),
        vec![if fonts.font_data.contains_key("SystemUIItalic") { "SystemUIItalic".into() } else { "DejaVuSansOblique".into() }, "DejaVuSans".into(), "codicon".into(), "seti".into()],
    );
    fonts.families.insert(
        FontFamily::Name("mono-bold".into()),
        vec![if fonts.font_data.contains_key("SystemMonoBold") { "SystemMonoBold".into() } else { "DejaVuSansMonoBold".into() }, if fonts.font_data.contains_key("SystemMono") { "SystemMono".into() } else { "DejaVuSansMono".into() }, "codicon".into(), "seti".into()],
    );
    fonts.families.insert(
        FontFamily::Name("bold".into()),
        vec![if fonts.font_data.contains_key("SystemUIBold") { "SystemUIBold".into() } else { "DejaVuSansBold".into() }, if fonts.font_data.contains_key("SystemUI") { "SystemUI".into() } else { "DejaVuSans".into() }, "codicon".into(), "seti".into()],
    );
    // The same font bytes are shared for all 16 possible tab advances.
    let mono = if fonts.font_data.contains_key("SystemMono") { "SystemMono" } else { "DejaVuSansMono" };
    let source=fonts.font_data[mono].clone();
    // The first family member defines the baseline. Take its metrics from
    // the code font even if the UI's monospace family starts with Codicons.
    let mut fallback=fonts.families[&FontFamily::Monospace].clone();
    fallback.retain(|name|name!=mono);
    fallback.insert(0,mono.to_owned());
    fonts.families.insert(FontFamily::Name("editor".into()),fallback);
    for width in 1..=16 {
        let name=format!("tab-{width}");
        let mut data = (*source).clone();
        data.tweak.tab_size = width as f32;
        fonts.font_data.insert(name.clone(), Arc::new(data));
        fonts.families.insert(FontFamily::Name(name.clone().into()), vec![name]);
    }
    fonts::register(&mut fonts);
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        style.visuals.text_options.color_transfer_function = egui::epaint::FontColorTransferFunction::Gamma(0.88);
    });
}

fn main() -> eframe::Result<()> {
    let launch = match cli::from_env() {
        Ok(Some(launch)) => launch,
        Ok(None) => return Ok(()),
        Err(message) => {
            eprintln!("rust-code: {message}");
            std::process::exit(2);
        }
    };
    if !launch.extension_commands.empty() {
        if let Err(err) = launch.extension_commands.run() {
            eprintln!("rust-code: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    match instance::forward(&launch) {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(message) => {
            eprintln!("rust-code: {message}");
            std::process::exit(1);
        }
    }
    let options = eframe::NativeOptions {
        #[cfg(target_os = "linux")]
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("Visual Studio Code")
            .with_inner_size(if launch.request.has_workspace() {
                [1440.0, 900.0]
            } else {
                [1200., 800.]
            })
            .with_min_inner_size([800.0, 520.0])
            .with_decorations(false)
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "Visual Studio Code",
        options,
        Box::new(move |cc| {
            // The workbench must own these shortcuts, including while
            // recording a new keybinding or waiting for a second stroke.
            cc.egui_ctx.options_mut(|options| {
                options.quit_shortcuts.clear();
                options.zoom_with_keyboard = false;
            });
            install_fonts(&cc.egui_ctx);
            Ok(Box::new(VSCodeClone::launch(launch.request)?))
        }),
    )
}
