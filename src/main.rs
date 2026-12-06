#![windows_subsystem = "windows"]

mod app;
mod dap;
mod debug;
mod exthost;
mod icons;
mod lsp;
mod theme;
mod updater;

use app::VSCodeClone;
use eframe::egui;
use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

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

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    #[cfg(windows)]
    if let Ok(segoe) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("Segoe UI".into(), Arc::new(FontData::from_owned(segoe)));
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
            list.insert(if fonts.font_data.contains_key("Segoe UI") { 2 } else { 1 }, "DejaVuSans".into());
        } else {
            list.insert(1, "DejaVuSansMono".into());
        }
    }
    fonts.families.insert(
        FontFamily::Name("seti".into()),
        vec!["seti".into()],
    );
    fonts.families.insert(
        FontFamily::Name("italic".into()),
        vec!["DejaVuSansOblique".into(), "DejaVuSans".into(), "codicon".into(), "seti".into()],
    );
    fonts.families.insert(
        FontFamily::Name("mono-bold".into()),
        vec!["DejaVuSansMonoBold".into(), "DejaVuSansMono".into(), "codicon".into(), "seti".into()],
    );
    fonts.families.insert(
        FontFamily::Name("bold".into()),
        vec!["DejaVuSansBold".into(), "DejaVuSans".into(), "codicon".into(), "seti".into()],
    );
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let workspace = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Visual Studio Code")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([800.0, 520.0])
            .with_decorations(false)
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "Visual Studio Code",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            Ok(Box::new(VSCodeClone::new(workspace)))
        }),
    )
}
