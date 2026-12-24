mod chat;
mod welcome;
mod preferences;
mod controls;
mod indentation;
mod encoding;
mod matching;
mod find;
mod syntax;
mod typing;
use syntax::highlight_job;
mod history;
mod search;
use encoding::{FileEncoding,decode_file_text,encode_file_text,encoding_from_state_name,encoding_state_name};
mod documents;
mod groups;
mod explorer;
mod file_ops;
mod editor_layout;
mod tabs;
mod editor_menus;
mod commands;
mod picker;
mod customize;
mod titlebar;
mod session;
mod status;
mod layout;

use crate::icons;
use crate::debug::{self, GdbMiClient};
use crate::exthost::ExtensionHostManager;
use crate::lsp::LspClient;
use crate::theme::*;
use crate::updater;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Key, Layout, Margin, Pos2,
    Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use regex::RegexBuilder;
use portable_pty::PtySystem;
use notify::Watcher;

const CODE_ICON_PNG: &[u8] = include_bytes!("../assets/code-32.png");

type MarketplaceExtension = (String, String, String, String, f64, f64, bool, String, String);

fn codicon_markup(text: &str) -> String {
    fn icon(name: &str) -> Option<char> {
        Some(match name {
            "files" => icons::FILES, "search" => icons::SEARCH, "source-control" => icons::SOURCE_CONTROL,
            "run" => icons::RUN, "extensions" => icons::EXTENSIONS, "account" => icons::ACCOUNT,
            "gear" | "settings-gear" => icons::SETTINGS_GEAR, "chevron-down" => icons::CHEVRON_DOWN,
            "chevron-up" => icons::CHEVRON_UP, "chevron-right" => icons::CHEVRON_RIGHT,
            "file" => icons::FILE, "folder" => icons::FOLDER, "folder-opened" => icons::FOLDER_OPENED,
            "close" | "x" => icons::CLOSE, "add" | "plus" => icons::ADD, "ellipsis" => icons::ELLIPSIS,
            "arrow-left" => icons::ARROW_LEFT, "arrow-right" => icons::ARROW_RIGHT, "bell" => icons::BELL,
            "error" => icons::ERROR, "warning" => icons::WARNING, "sync" => icons::SYNC,
            "cloud-upload" => icons::CLOUD_UPLOAD, "check" => icons::CHECK, "terminal" => icons::TERMINAL,
            "menu" => icons::MENU, "keyboard" => icons::KEYBOARD, "markdown" => icons::MARKDOWN,
            "copilot" => icons::COPILOT, "send" => icons::SEND, "pinned" => icons::PINNED,
            "history" => icons::HISTORY, "edit" | "pencil" => icons::EDIT, "save" => icons::SAVE,
            "refresh" => icons::REFRESH, "collapse-all" => icons::COLLAPSE_ALL, "new-file" => icons::NEW_FILE,
            "new-folder" => icons::NEW_FOLDER, "git-branch" => icons::GIT_BRANCH, "remote" => icons::REMOTE,
            "heart" => icons::HEART, "window" => icons::WINDOW, "comment" => icons::COMMENT,
            "plug" => icons::PLUG, "code" => icons::CODE, "info" => icons::INFO, "shield" => icons::SHIELD,
            "zap" => icons::ZAP, "lightbulb" => icons::LIGHTBULB, "go-to-file" => icons::GO_TO_FILE,
            "github-inverted" => icons::GITHUB_INVERTED, "sparkle" => icons::SPARKLE,
            _ => return None,
        })
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("$(") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find(')') {
            let name = &after[..end];
            if let Some(icon) = icon(name) { out.push(icon); } else { out.push_str(&rest[start..start + 3 + end]); }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn marketplace_search(query: &str) -> Result<Vec<MarketplaceExtension>, String> {
    let popular = query.trim().is_empty();
    let criteria = if popular {
        serde_json::json!([{"filterType": 8, "value": "Microsoft.VisualStudio.Code"}])
    } else {
        serde_json::json!([{"filterType": 10, "value": query}])
    };
    let body = serde_json::json!({
        "filters": [{"criteria": criteria, "pageNumber": 1, "pageSize": 20, "sortBy": if popular { 4 } else { 0 }, "sortOrder": 0}],
        "assetTypes": [],
        "flags": 914
    });
    let response = ureq::post("https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery")
        .set("Content-Type", "application/json")
        .set("Accept", "application/json;api-version=3.0-preview.1")
        .set("User-Agent", "rust-code")
        .send_bytes(&serde_json::to_vec(&body).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    let text = response.into_string().map_err(|error| error.to_string())?;
    let value = serde_json::from_str::<serde_json::Value>(&text).map_err(|error| error.to_string())?;
    let mut extensions = Vec::new();
    for extension in value.get("results").and_then(|results| results.as_array().and_then(|items| items.first())).and_then(|result| result.get("extensions")).and_then(serde_json::Value::as_array).into_iter().flatten() {
        let name = extension.get("displayName").or_else(|| extension.get("extensionName")).and_then(serde_json::Value::as_str).unwrap_or("Extension");
        let extension_name = extension.get("extensionName").and_then(serde_json::Value::as_str).unwrap_or("");
        let publisher = extension.get("publisher").and_then(|publisher| publisher.get("publisherName")).and_then(serde_json::Value::as_str).unwrap_or("");
        let description = extension.get("shortDescription").and_then(serde_json::Value::as_str).unwrap_or("Visual Studio Code extension");
        let download = extension.get("versions").and_then(|versions| versions.as_array().and_then(|items| items.first()))
            .and_then(|version| version.get("files")).and_then(serde_json::Value::as_array)
            .and_then(|files| files.iter().find(|file| file.get("assetType").and_then(serde_json::Value::as_str) == Some("Microsoft.VisualStudio.Services.VSIXPackage")))
            .and_then(|file| file.get("source")).and_then(serde_json::Value::as_str).unwrap_or("");
        if !extension_name.is_empty() && !publisher.is_empty() {
            let stat = |key: &str| extension.get("statistics").and_then(serde_json::Value::as_array).and_then(|stats| stats.iter().find(|stat| stat.get("statisticName").and_then(serde_json::Value::as_str) == Some(key))).and_then(|stat| stat.get("value")).and_then(serde_json::Value::as_f64).unwrap_or(0.0);
            let verified = extension.get("publisher").and_then(|publisher| publisher.get("flags")).and_then(serde_json::Value::as_str).is_some_and(|flags| flags.contains("verified"));
            let publisher_display = extension.get("publisher").and_then(|publisher| publisher.get("displayName")).and_then(serde_json::Value::as_str).unwrap_or(publisher);
            let icon = extension.get("versions").and_then(|versions| versions.as_array().and_then(|items| items.first()))
                .and_then(|version| version.get("files")).and_then(serde_json::Value::as_array)
                .and_then(|files| files.iter().find(|file| file.get("assetType").and_then(serde_json::Value::as_str) == Some("Microsoft.VisualStudio.Services.Icons.Default")))
                .and_then(|file| file.get("source")).and_then(serde_json::Value::as_str).unwrap_or("");
            extensions.push((name.to_string(), format!("{publisher}.{extension_name}"), description.to_string(), download.to_string(), stat("install"), stat("averagerating"), verified, icon.to_string(), publisher_display.to_string()));
        }
    }
    Ok(extensions)
}

fn installed_extension_metadata() -> Vec<MarketplaceExtension> {
    let mut out = Vec::new();
    let Some(root) = config_dir().map(|path| path.join("extensions")) else { return out; };
    let Ok(entries) = fs::read_dir(root) else { return out; };
    for entry in entries.flatten() {
        let manifest = entry.path().join("extension/package.json");
        let Ok(text) = fs::read_to_string(manifest) else { continue; };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { continue; };
        let name = json.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
        let publisher = json.get("publisher").and_then(serde_json::Value::as_str).unwrap_or_default();
        if name.is_empty() || publisher.is_empty() { continue; }
        let display = json.get("displayName").and_then(serde_json::Value::as_str).unwrap_or(name).to_string();
        let description = json.get("description").and_then(serde_json::Value::as_str).unwrap_or("Installed extension").to_string();
        out.push((display, format!("{publisher}.{name}"), description, String::new(), 0.0, 0.0, false, String::new(), publisher.to_string()));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn install_extension_vsix(id: &str, url: &str) -> Result<(), String> {
    let response = ureq::get(url).set("User-Agent", "rust-code").call().map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    let mut reader = response.into_reader();
    let mut limited = std::io::Read::take(&mut reader, 96 * 1024 * 1024);
    std::io::Read::read_to_end(&mut limited, &mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() < 100 { return Err("downloaded extension package is empty".into()); }
    let safe_id: String = id.chars().map(|ch| if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') { ch } else { '_' }).collect();
    let Some(root) = config_dir().map(|path| path.join("extensions")) else { return Err("extension directory unavailable".into()); };
    let package_dir = root.join(&safe_id);
    fs::create_dir_all(&package_dir).map_err(|error| error.to_string())?;
    let package = root.join(format!("{safe_id}.vsix"));
    fs::write(&package, bytes).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let output = crate::quiet_command("tar")
        .arg("-xf").arg(&package)
        .arg("-C").arg(&package_dir)
        .output()
        .map_err(|error| error.to_string())?;
    #[cfg(not(windows))]
    let output = crate::quiet_command("unzip")
        .arg("-qo").arg(&package)
        .arg("-d").arg(&package_dir)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).trim().to_string()); }
    if !package_dir.join("extension/package.json").is_file() { return Err("extension package did not contain extension/package.json".into()); }
    Ok(())
}

static EDITOR_FONT_SIZE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(14.0f32.to_bits());
static EDITOR_LINE_HEIGHT_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(19.0f32.to_bits());
static EDITOR_FONT_FAMILY: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);
static EDITOR_FONT_WEIGHT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(400);

fn editor_font_size() -> f32 {
    f32::from_bits(EDITOR_FONT_SIZE_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

fn editor_line_height() -> f32 {
    f32::from_bits(EDITOR_LINE_HEIGHT_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

fn set_editor_typography(font_size: f32, line_height: f32) {
    EDITOR_FONT_SIZE_BITS.store(font_size.clamp(6.0, 72.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
    EDITOR_LINE_HEIGHT_BITS.store(line_height.clamp(8.0, 120.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn configured_editor_font_family() -> Option<String> {
    EDITOR_FONT_FAMILY.read().ok().and_then(|family| family.clone())
}

fn set_editor_font_family(family: Option<String>) {
    if let Ok(mut slot) = EDITOR_FONT_FAMILY.write() { *slot = family; }
}

fn set_editor_font_weight(weight: u32) {
    EDITOR_FONT_WEIGHT.store(weight.clamp(100, 1000), std::sync::atomic::Ordering::Relaxed);
}

fn editor_font_weight() -> u32 {
    EDITOR_FONT_WEIGHT.load(std::sync::atomic::Ordering::Relaxed)
}

fn parse_editor_font_weight(value: &str) -> u32 {
    match value.trim().to_ascii_lowercase().as_str() {
        "normal" => 400,
        "bold" => 700,
        other => other.parse::<u32>().unwrap_or(400),
    }
}

fn editor_mono() -> FontId {
    if editor_font_weight() >= 600 { return editor_mono_bold(); }
    if let Some(family) = configured_editor_font_family() {
        FontId::new(editor_font_size(), FontFamily::Name(family.into()))
    } else {
        FontId::new(editor_font_size(), FontFamily::Name("editor".into()))
    }
}

fn editor_mono_bold() -> FontId {
    if let Some(family) = configured_editor_font_family() {
        FontId::new(editor_font_size(), FontFamily::Name(format!("{family} Bold").into()))
    } else {
        mono_bold(editor_font_size())
    }
}

fn first_editor_font_family(setting: &str) -> Option<String> {
    let normalized = setting.replace('\'', "").replace('"', "").split(',').map(str::trim).collect::<Vec<_>>().join(",");
    if normalized.eq_ignore_ascii_case("Droid Sans Mono,monospace,monospace") { return None; }
    let first = setting.split(',').next()?.trim().trim_matches('\'').trim_matches('"');
    if first.is_empty() || matches!(first.to_ascii_lowercase().as_str(), "monospace" | "mono" | "system-ui" | "sans-serif" | "droid sans mono") { None } else { Some(first.to_string()) }
}

fn editor_font_family_available(family: &str) -> bool {
    #[cfg(not(windows))]
    {
        let output = crate::quiet_command("fc-match").arg("-f").arg("%{family}").arg(family).output().ok();
        output.filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).split(',').next().unwrap_or_default().trim().eq_ignore_ascii_case(family))
            .unwrap_or(false)
    }
    #[cfg(windows)]
    {
        let normalized = family.to_ascii_lowercase();
        normalized.contains("consolas") || normalized.contains("cascadia") || normalized.contains("courier") || normalized.contains("lucida")
    }
}

fn select_editor_font_family(setting: &str) -> Option<String> {
    for part in setting.split(',') {
        let family = part.trim().trim_matches('\'').trim_matches('"');
        if family.is_empty() { continue; }
        if matches!(family.to_ascii_lowercase().as_str(), "monospace" | "mono") { return None; }
        if matches!(family.to_ascii_lowercase().as_str(), "system-ui" | "sans-serif" | "droid sans mono") { continue; }
        if editor_font_family_available(family) && resolve_editor_font_file(family, false).is_some() { return Some(family.to_string()); }
    }
    None
}

fn resolve_editor_font_file(family: &str, bold: bool) -> Option<Vec<u8>> {
    #[cfg(not(windows))]
    {
        let query = if bold { format!("{family}:style=Bold") } else { family.to_string() };
        let output = crate::quiet_command("fc-match").arg("-f").arg("%{file}").arg(query).output().ok()?;
        if !output.status.success() { return None; }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        crate::read_font(path)
    }
    #[cfg(windows)]
    {
        let normalized = family.to_ascii_lowercase();
        let (regular, bold_name) = if normalized.contains("consolas") { ("consola.ttf", "consolab.ttf") }
            else if normalized.contains("cascadia") { ("CascadiaMono.ttf", "CascadiaMono.ttf") }
            else if normalized.contains("courier") { ("cour.ttf", "courbd.ttf") }
            else if normalized.contains("lucida") { ("lucon.ttf", "lucon.ttf") }
            else { ("consola.ttf", "consolab.ttf") };
        crate::read_font(format!(r"C:\Windows\Fonts\{}", if bold { bold_name } else { regular }))
    }
}

fn install_editor_font_family(ctx: &egui::Context, family: &str) -> bool {
    use egui::{FontData, FontInsert, FontPriority, InsertFontFamily};
    let regular_family = FontFamily::Name(family.into());
    let bold_family = FontFamily::Name(format!("{family} Bold").into());
    let mut inserted = false;
    if let Some(bytes) = resolve_editor_font_file(family, false) {
        ctx.add_font(FontInsert::new(&format!("{family} Regular"), FontData::from_owned(bytes), vec![
            InsertFontFamily { family: regular_family.clone(), priority: FontPriority::Highest },
            InsertFontFamily { family: bold_family.clone(), priority: FontPriority::Lowest },
        ]));
        inserted = true;
    }
    if let Some(bytes) = resolve_editor_font_file(family, true) {
        ctx.add_font(FontInsert::new(&format!("{family} Bold"), FontData::from_owned(bytes), vec![
            InsertFontFamily { family: bold_family.clone(), priority: FontPriority::Highest },
        ]));
        inserted = true;
    }
    for (name, bytes) in [(format!("editor-codicon-fallback-{family}"), &include_bytes!("../assets/codicon.ttf")[..]), (format!("editor-seti-fallback-{family}"), &include_bytes!("../assets/seti.ttf")[..])] {
        ctx.add_font(FontInsert::new(&name, FontData::from_static(bytes), vec![
            InsertFontFamily { family: regular_family.clone(), priority: FontPriority::Lowest },
            InsertFontFamily { family: bold_family.clone(), priority: FontPriority::Lowest },
        ]));
    }
    inserted
}

fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn italic(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("italic".into()))
}

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn mono_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono-bold".into()))
}

fn seti_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("seti".into()))
}

fn default_terminal_shell() -> String {
    #[cfg(windows)]
    { "powershell.exe".to_string() }
    #[cfg(not(windows))]
    { std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string()) }
}

fn terminal_shell_name(shell: &str) -> String {
    shell.rsplit(|ch| ch == '\\' || ch == '/').next().unwrap_or(shell).trim_end_matches(".exe").to_string()
}

fn available_terminal_profiles() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut profiles = vec!["powershell.exe".to_string(), "cmd.exe".to_string()];
        for shell in ["pwsh.exe", r"C:\Program Files\Git\bin\bash.exe"] {
            if std::path::Path::new(shell).exists() || shell == "pwsh.exe" { profiles.push(shell.to_string()); }
        }
        profiles
    }
    #[cfg(not(windows))]
    {
        let mut profiles = Vec::new();
        for shell in [std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string()), "/bin/bash".into(), "/usr/bin/zsh".into(), "/bin/sh".into(), "/usr/bin/fish".into()] {
            if !profiles.contains(&shell) && (std::path::Path::new(&shell).exists() || shell == "bash") { profiles.push(shell); }
        }
        profiles
    }
}

struct StoredTerminal {
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    stdin: Option<Box<dyn std::io::Write + Send>>,
    rx: Option<std::sync::mpsc::Receiver<Vec<u8>>>,
    parser: std::sync::Arc<std::sync::Mutex<vt100::Parser>>,
    cwd: PathBuf,
    size: (u16, u16),
    scrollback: usize,
    shell: String,
    commands: Vec<(u16, i32, String)>,
}

fn seti_theme() -> &'static serde_json::Value {
    static THEME: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    THEME.get_or_init(|| serde_json::from_str(include_str!("../assets/vs-seti-icon-theme.json")).unwrap_or(serde_json::Value::Null))
}

fn seti_icon(icon_key: &str) -> Option<(char, Color32)> {
    let definition = seti_theme().get("iconDefinitions")?.get(icon_key)?;
    let character = definition.get("fontCharacter").and_then(serde_json::Value::as_str)?;
    let code = u32::from_str_radix(character.trim_start_matches('\\'), 16).ok()?;
    let glyph = char::from_u32(code)?;
    let color_text = definition.get("fontColor").and_then(serde_json::Value::as_str).unwrap_or("#d4d7d6");
    let color = u32::from_str_radix(color_text.trim_start_matches('#'), 16).unwrap_or(0xd4d7d6);
    Some((glyph, Color32::from_rgb(((color >> 16) & 0xff) as u8, ((color >> 8) & 0xff) as u8, (color & 0xff) as u8)))
}

fn file_icon(name: &str) -> (char, Color32) {
    let lower = name.to_lowercase();
    let theme = seti_theme();
    let mut icon_key = theme.get("fileNames").and_then(|names| names.get(&lower)).and_then(serde_json::Value::as_str);
    if icon_key.is_none() {
        let mut best_len = 0usize;
        if let Some(entries) = theme.get("fileExtensions").and_then(serde_json::Value::as_object) {
            for (extension, key) in entries {
                if lower.len() > extension.len() + 1
                    && lower.ends_with(extension)
                    && lower.as_bytes().get(lower.len() - extension.len() - 1) == Some(&b'.')
                    && extension.len() > best_len
                {
                    if let Some(key) = key.as_str() {
                        best_len = extension.len();
                        icon_key = Some(key);
                    }
                }
            }
        }
    }
    if icon_key.is_none() && lower.rsplit_once('.').is_some_and(|(_, extension)| matches!(extension, "toml" | "ini" | "conf" | "cfg" | "editorconfig")) {
        icon_key = Some("_config");
    }
    if icon_key.is_none() {
        let extension = lower.rsplit_once('.').map(|(_, extension)| extension).unwrap_or(lower.as_str());
        let special_name = lower.as_str();
        let language = if special_name == "dockerfile" || special_name.ends_with(".dockerfile") { Some("dockerfile") }
            else if special_name == "makefile" || special_name == "gnumakefile" { Some("makefile") }
            else {
                Some(match extension {
                    "rs" => "rust",
                    "md" | "markdown" => "markdown",
                    "json" => "json",
                    "jsonc" => "jsonc",
                    "py" | "pyi" => "python",
                    "ts" | "mts" | "cts" => "typescript",
                    "tsx" => "typescriptreact",
                    "js" | "mjs" | "cjs" => "javascript",
                    "jsx" => "javascriptreact",
                    "yml" | "yaml" => "yaml",
                    "html" | "htm" => "html",
                    "css" => "css",
                    "scss" => "scss",
                    "less" => "less",
                    "c" => "c",
                    "cpp" | "cc" | "cxx" => "cpp",
                    "sh" | "bash" | "zsh" => "shellscript",
                    "go" => "go",
                    "java" => "java",
                    "xml" => "xml",
                    "php" => "php",
                    "rb" => "ruby",
                    "cs" => "csharp",
                    "swift" => "swift",
                    "lua" => "lua",
                    "pl" | "pm" => "perl",
                    "sql" => "sql",
                    _ => "",
                })
            };
        if let Some(language) = language.filter(|language| !language.is_empty()) {
            icon_key = theme.get("languageIds").and_then(|languages| languages.get(language)).and_then(serde_json::Value::as_str);
        }
    }
    icon_key.and_then(seti_icon).or_else(|| seti_icon("_default")).unwrap_or((icons::SETI_FILE, Color32::from_rgb(0xd4, 0xd7, 0xd6)))
}

fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    { return std::env::var_os("APPDATA").map(PathBuf::from).map(|path| path.join("rust-code")); }
    #[cfg(target_os = "macos")]
    { return std::env::var_os("HOME").map(PathBuf::from).map(|path| path.join("Library/Application Support/rust-code")); }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from).map(|path| path.join(".config")))
            .map(|path| path.join("rust-code"));
    }
}

fn keybinding_file() -> Option<PathBuf> {
    config_dir().map(|path| path.join("keybindings.json"))
}


fn lsp_publish_diagnostics(message: &serde_json::Value) -> Option<(PathBuf, Vec<(usize, usize, usize, usize, String, u64)>)> {
    if message.get("method").and_then(serde_json::Value::as_str) != Some("textDocument/publishDiagnostics") { return None; }
    let params = message.get("params")?;
    let path = params.get("uri").and_then(serde_json::Value::as_str).and_then(path_from_file_uri)?;
    let mut diagnostics = Vec::new();
    for diagnostic in params.get("diagnostics").and_then(serde_json::Value::as_array).into_iter().flatten() {
        let Some(range) = diagnostic.get("range") else { continue; };
        let start = range.get("start").cloned().unwrap_or_default();
        let end = range.get("end").cloned().unwrap_or_default();
        let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
        let col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
        let end_line = end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(line as u64) as usize;
        let end_col = end.get("character").and_then(serde_json::Value::as_u64).unwrap_or((col + 1) as u64) as usize;
        let text = diagnostic.get("message").and_then(serde_json::Value::as_str).unwrap_or("diagnostic").to_string();
        let severity = diagnostic.get("severity").and_then(serde_json::Value::as_u64).unwrap_or(2);
        diagnostics.push((line, col, end_line, end_col, text, severity));
    }
    Some((path, diagnostics))
}

fn path_lsp_language(path: &Path) -> Option<&'static str> {
    let lower = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".rs") { return Some("rust"); }
    if lower.ends_with(".ts") || lower.ends_with(".tsx") || lower.ends_with(".mts") || lower.ends_with(".cts")
        || lower.ends_with(".js") || lower.ends_with(".jsx") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
        return Some("typescript");
    }
    if lower.ends_with(".py") || lower.ends_with(".pyi") { return Some("python"); }
    if lower.ends_with(".html") || lower.ends_with(".htm") { return Some("html"); }
    if lower.ends_with(".css") || lower.ends_with(".scss") || lower.ends_with(".less") { return Some("css"); }
    if lower.ends_with(".json") || lower.ends_with(".jsonc") { return Some("json"); }
    if lower.ends_with(".md") || lower.ends_with(".markdown") { return Some("markdown"); }
    None
}

fn typescript_server_script() -> Option<PathBuf> {
    config_dir().map(|path| path.join("node-tools/node_modules/typescript-language-server/lib/cli.mjs"))
}

fn install_node_language_tools(root: &Path) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let npm_program = "npm.cmd";
    #[cfg(not(windows))]
    let npm_program = "npm";
    let output = crate::quiet_command(npm_program)
        .args(["install", "--silent", "--prefix"])
        .arg(root)
        .args(["typescript-language-server@4.4.1", "typescript@5.9.3", "pyright@1.1.414", "vscode-langservers-extracted@4.10.0"])
        .output()
        .map_err(|error| format!("failed to run npm: {error}"))?;
    if !output.status.success() {
        return Err(format!("failed to install language servers: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
}

fn ensure_typescript_server() -> Result<PathBuf, String> {
    let Some(script) = typescript_server_script() else { return Err("configuration directory unavailable".into()); };
    if script.is_file() { return Ok(script); }
    let Some(root) = config_dir().map(|path| path.join("node-tools")) else { return Err("configuration directory unavailable".into()); };
    install_node_language_tools(&root)?;
    if script.is_file() { Ok(script) } else { Err("TypeScript language server installation did not produce cli.mjs".into()) }
}

fn ensure_pyright_server() -> Result<PathBuf, String> {
    let Some(root) = config_dir().map(|path| path.join("node-tools")) else { return Err("configuration directory unavailable".into()); };
    let script = root.join("node_modules/pyright/langserver.index.js");
    if script.is_file() { return Ok(script); }
    install_node_language_tools(&root)?;
    if script.is_file() { Ok(script) } else { Err("Pyright installation did not produce langserver.index.js".into()) }
}

fn ensure_extracted_server(language: &str) -> Result<PathBuf, String> {
    let Some(root) = config_dir().map(|path| path.join("node-tools")) else { return Err("configuration directory unavailable".into()); };
    let script = root.join(format!("node_modules/vscode-langservers-extracted/bin/vscode-{language}-language-server"));
    if script.is_file() { return Ok(script); }
    install_node_language_tools(&root)?;
    if script.is_file() { Ok(script) } else { Err(format!("{language} language server installation did not produce its launcher")) }
}

fn spawn_language_server(workspace: &Path, language: &str) -> Result<LspClient, String> {
    match language {
        "rust" => LspClient::spawn(workspace),
        "typescript" => {
            let script = ensure_typescript_server()?;
            LspClient::spawn_typescript(workspace, &script)
        }
        "python" => {
            let script = ensure_pyright_server()?;
            LspClient::spawn_pyright(workspace, &script)
        }
        "html" | "css" | "json" | "markdown" => {
            let script = ensure_extracted_server(language)?;
            LspClient::spawn_node_server(workspace, &script, &format!("vscode-{language}-language-server"))
        }
        _ => Err(format!("unsupported language server: {language}")),
    }
}

fn parse_keybinding_key(text: &str) -> Option<(egui::Modifiers, Key)> {
    let normalized = text.trim().to_ascii_lowercase();
    let parts: Vec<String> = if normalized.ends_with("++") {
        let mut parts: Vec<String> = normalized.trim_end_matches('+').split('+').map(str::to_string).collect();
        parts.push("+".into());
        parts
    } else {
        normalized.split('+').map(|part| part.trim().to_string()).filter(|part| !part.is_empty()).collect()
    };
    let key_name = parts.last()?.as_str();
    let mut modifiers = egui::Modifiers::NONE;
    for part in &parts[..parts.len().saturating_sub(1)] {
        match part.as_str() {
            "ctrl" | "control" => modifiers.ctrl = true,
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            "cmd" | "command" | "meta" | "super" | "win" => modifiers.command = true,
            _ => {}
        }
    }
    if modifiers.ctrl && !modifiers.command { modifiers.command = true; }
    if modifiers.command && !modifiers.ctrl { modifiers.mac_cmd = true; }
    let key = match key_name {
        "a" => Key::A, "b" => Key::B, "c" => Key::C, "d" => Key::D, "e" => Key::E,
        "f" => Key::F, "g" => Key::G, "h" => Key::H, "i" => Key::I, "j" => Key::J,
        "k" => Key::K, "l" => Key::L, "m" => Key::M, "n" => Key::N, "o" => Key::O,
        "p" => Key::P, "q" => Key::Q, "r" => Key::R, "s" => Key::S, "t" => Key::T,
        "u" => Key::U, "v" => Key::V, "w" => Key::W, "x" => Key::X, "y" => Key::Y, "z" => Key::Z,
        "0" => Key::Num0, "1" => Key::Num1, "2" => Key::Num2, "3" => Key::Num3, "4" => Key::Num4,
        "5" => Key::Num5, "6" => Key::Num6, "7" => Key::Num7, "8" => Key::Num8, "9" => Key::Num9,
        "f1" => Key::F1, "f2" => Key::F2, "f3" => Key::F3, "f4" => Key::F4, "f5" => Key::F5,
        "f6" => Key::F6, "f7" => Key::F7, "f8" => Key::F8, "f9" => Key::F9, "f10" => Key::F10,
        "f11" => Key::F11, "f12" => Key::F12, "enter" => Key::Enter, "escape" | "esc" => Key::Escape,
        "tab" => Key::Tab, "backspace" => Key::Backspace, "delete" => Key::Delete, "insert" => Key::Insert,
        "up" | "arrowup" => Key::ArrowUp, "down" | "arrowdown" => Key::ArrowDown,
        "left" | "arrowleft" => Key::ArrowLeft, "right" | "arrowright" => Key::ArrowRight,
        "home" => Key::Home, "end" => Key::End, "pageup" => Key::PageUp, "pagedown" => Key::PageDown,
        "space" => Key::Space, "comma" | "," => Key::Comma, "period" | "." => Key::Period,
        "slash" | "/" => Key::Slash, "backslash" | "\\" => Key::Backslash,
        "openbracket" | "[" => Key::OpenBracket, "closebracket" | "]" => Key::CloseBracket,
        "backtick" | "`" => Key::Backtick, "minus" | "-" => Key::Minus,
        "equals" | "=" => Key::Equals, "plus" | "+" => Key::Plus,
        _ => return None,
    };
    Some((modifiers, key))
}

fn user_keybinding_rules() -> Vec<(egui::Modifiers, Key, bool, String, String)> {
    let Some(path) = keybinding_file() else { return Vec::new(); };
    let Ok(text) = fs::read_to_string(path) else { return Vec::new(); };
    let Ok(serde_json::Value::Array(entries)) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new(); };
    entries.iter().filter_map(|entry| {
        let key_text = entry.get("key")?.as_str()?;
        let command = entry.get("command")?.as_str()?.to_string();
        let when = entry.get("when").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let mut parts = key_text.split_whitespace();
        let first = parts.next().unwrap_or(key_text);
        let second = parts.next();
        let chord = second.is_some() && first.eq_ignore_ascii_case("ctrl+k");
        let effective = if chord { second? } else { key_text };
        let (modifiers, key) = parse_keybinding_key(effective)?;
        Some((modifiers, key, chord, command, when))
    }).collect()
}

fn keybinding_context_value(name: &str, editor: bool, terminal: bool, quick_open: bool, sidebar: bool, panel: bool) -> Option<bool> {
    match name {
        "editorTextFocus" | "editorFocus" => Some(editor),
        "terminalFocus" => Some(terminal),
        "inQuickOpen" | "inCommandPalette" => Some(quick_open),
        "sideBarVisible" => Some(sidebar),
        "panelVisible" => Some(panel),
        _ => None,
    }
}

fn keybinding_when_matches(expression: &str, editor: bool, terminal: bool, quick_open: bool, sidebar: bool, panel: bool, custom: &HashMap<String, serde_json::Value>) -> bool {
    if expression.trim().is_empty() { return true; }
    expression.split("||").any(|or_part| {
        or_part.split("&&").map(str::trim).all(|clause| {
            let (negated, name) = clause.strip_prefix('!').map(|name| (true, name.trim())).unwrap_or((false, clause));
            if let Some((left, right)) = name.split_once("==") {
                let name = left.trim();
                let expected = right.trim().trim_matches(|ch| ch == '\'' || ch == '"');
                let matches = custom.get(name).is_some_and(|value| match value {
                    serde_json::Value::String(actual) => actual == expected,
                    serde_json::Value::Bool(_) | serde_json::Value::Number(_) => value.to_string() == expected,
                    _ => false,
                });
                return matches != negated;
            }
            if let Some((left, right)) = name.split_once("!=") {
                let name = left.trim();
                let expected = right.trim().trim_matches(|ch| ch == '\'' || ch == '"');
                let matches = custom.get(name).is_some_and(|value| match value {
                    serde_json::Value::String(actual) => actual == expected,
                    serde_json::Value::Bool(_) | serde_json::Value::Number(_) => value.to_string() == expected,
                    _ => false,
                });
                return matches == negated;
            }
            let value = keybinding_context_value(name, editor, terminal, quick_open, sidebar, panel).unwrap_or_else(|| custom.get(name).and_then(|value| value.as_bool()).unwrap_or(false));
            value != negated
        })
    })
}

fn fold_target_line(lines: &[&str], cursor: usize, folded: &HashSet<usize>) -> Option<usize> {
    if fold_region_end(lines, cursor).is_some() { return Some(cursor); }
    folded.iter().copied().filter(|start| {
        fold_region_end(lines, *start).is_some_and(|end| cursor > *start && cursor < end)
    }).max()
}

fn indentation_width(line: &str) -> usize {
    line.chars().take_while(|ch| ch.is_whitespace() && *ch != '\n').map(|ch| if ch == '\t' { 4 } else { 1 }).sum()
}

fn fold_region_end(lines: &[&str], start: usize) -> Option<usize> {
    let start_text = lines.get(start)?.trim_end();
    if start_text.is_empty() { return None; }
    if let Some(level) = start_text.chars().take_while(|ch| *ch == '#').count().checked_sub(1).filter(|_| start_text.starts_with('#')) {
        for index in start + 1..lines.len() {
            let trimmed = lines[index].trim_start();
            let next_level = trimmed.chars().take_while(|ch| *ch == '#').count();
            if next_level > 0 && next_level <= level + 1 {
                return (index > start + 1).then_some(index);
            }
        }
        return (lines.len() > start + 1).then_some(lines.len());
    }
    let start_indent = indentation_width(lines[start]);
    let mut saw_content = false;
    for index in start + 1..lines.len() {
        let line = lines[index];
        if line.trim().is_empty() { continue; }
        let indent = indentation_width(line);
        if indent <= start_indent {
            return if saw_content && index > start + 1 { Some(index) } else { None };
        }
        saw_content = true;
    }
    if saw_content && lines.len() > start + 1 { Some(lines.len()) } else { None }
}

fn folded_hidden_lines(lines: &[&str], folded: &HashSet<usize>) -> HashSet<usize> {
    let mut hidden = HashSet::new();
    for start in folded {
        if let Some(end) = fold_region_end(lines, *start) {
            for line in start + 1..end { hidden.insert(line); }
        }
    }
    hidden
}

fn line_utf16_col_at_char(text: &str, target: usize) -> (usize, usize) {
    let mut line = 0usize;
    let mut col = 0usize;
    for (index, ch) in text.chars().enumerate() {
        if index >= target { break; }
        if ch == '\n' { line += 1; col = 0; }
        else { col += ch.len_utf16(); }
    }
    (line, col)
}

fn line_col_at_char(text: &str, target: usize) -> (usize, usize) {
    let mut index = 0usize;
    for (line, text) in text.split('\n').enumerate() {
        let len = text.chars().count();
        if target <= index + len { return (line, target.saturating_sub(index)); }
        index += len + 1;
    }
    let line = text.split('\n').count().saturating_sub(1);
    (line, text.split('\n').last().map(|line| line.chars().count()).unwrap_or(0))
}

fn char_index_at_line_col(text: &str, target_line: usize, target_col: usize) -> usize {
    let mut index = 0usize;
    for (line, text) in text.split('\n').enumerate() {
        let len = text.chars().count();
        if line == target_line { return index + target_col.min(len); }
        index += len + 1;
    }
    index
}

fn char_diff_range(old: &str, new: &str) -> (usize, usize, usize) {
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    let mut start = 0usize;
    while start < old_chars.len() && start < new_chars.len() && old_chars[start] == new_chars[start] { start += 1; }
    let mut old_end = old_chars.len();
    let mut new_end = new_chars.len();
    while old_end > start && new_end > start && old_chars[old_end - 1] == new_chars[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    (start, old_end, new_end)
}

fn replace_char_range(text: &str, start: usize, end: usize, replacement: &str) -> String {
    let byte_at = |chars: usize| text.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(text.len());
    let (start, end) = (byte_at(start.min(text.chars().count())), byte_at(end.min(text.chars().count())));
    format!("{}{}{}", &text[..start], replacement, &text[end..])
}

fn folding_region_end(lines: &[&str], start: usize, lsp_ranges: &[(usize, usize)]) -> Option<usize> {
    lsp_ranges.iter().find(|(range_start, _)| *range_start == start).map(|(_, end)| *end)
        .or_else(|| fold_region_end(lines, start))
}

fn folded_hidden_lines_with_ranges(lines: &[&str], folded: &HashSet<usize>, lsp_ranges: &[(usize, usize)]) -> HashSet<usize> {
    let mut hidden = HashSet::new();
    let mut starts: Vec<usize> = folded.iter().copied().collect();
    starts.sort_unstable();
    let mut hidden_until = 0usize;
    for start in starts {
        if start < hidden_until { continue; }
        if let Some(end) = folding_region_end(lines, start, lsp_ranges) {
            hidden.extend(start + 1..end.min(lines.len()));
            hidden_until = hidden_until.max(end);
        }
    }
    hidden
}

fn visual_line_index(line: usize, hidden: &HashSet<usize>) -> Option<usize> {
    if hidden.contains(&line) { return None; }
    Some(line.saturating_sub(hidden.iter().filter(|hidden_line| **hidden_line < line).count()))
}

fn apply_folding_to_layout(job: &mut egui::text::LayoutJob, text: &str, lines: &[&str], folded: &HashSet<usize>, lsp_ranges: &[(usize, usize)]) {
    if folded.is_empty() { return; }
    let hidden_lines = folded_hidden_lines_with_ranges(lines, folded, lsp_ranges);
    if hidden_lines.is_empty() { return; }
    let mut byte = 0usize;
    let mut hidden_ranges = Vec::new();
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let end = byte + line.len();
        if hidden_lines.contains(&index) { hidden_ranges.push((byte, end)); }
        byte = end;
    }
    if byte < text.len() && hidden_lines.contains(&lines.len().saturating_sub(1)) {
        hidden_ranges.push((byte, text.len()));
    }
    if hidden_ranges.is_empty() { return; }
    let mut points = Vec::new();
    for section in &job.sections {
        points.push(section.byte_range.start.0);
        points.push(section.byte_range.end.0);
        for (start, end) in &hidden_ranges {
            if *start > section.byte_range.start.0 && *start < section.byte_range.end.0 { points.push(*start); }
            if *end > section.byte_range.start.0 && *end < section.byte_range.end.0 { points.push(*end); }
        }
    }
    points.sort_unstable();
    points.dedup();
    let mut sections = Vec::new();
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if start >= end { continue; }
        let Some(original) = job.sections.iter().find(|section| start >= section.byte_range.start.0 && end <= section.byte_range.end.0).cloned() else { continue; };
        let hidden = hidden_ranges.iter().any(|(hidden_start, hidden_end)| start >= *hidden_start && end <= *hidden_end);
        let mut section = original;
        section.byte_range = egui::text::ByteIndex(start)..egui::text::ByteIndex(end);
        if hidden {
            section.format.font_id.size = 0.0;
            section.format.line_height = Some(0.0);
            section.format.color = Color32::TRANSPARENT;
        }
        sections.push(section);
    }
    if !sections.is_empty() { job.sections = sections; }
}

fn overlay_alpha(base: u8, t: f32) -> Color32 {
    Color32::from_white_alpha((base as f32 * t.clamp(0.0, 1.0)) as u8)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}


fn terminal_color(color: vt100::Color, default: Color32) -> Color32 {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(index) => {
            const ANSI: [(u8, u8, u8); 16] = [
                (12, 12, 12), (197, 15, 31), (19, 161, 14), (193, 156, 0),
                (0, 55, 218), (136, 23, 152), (58, 150, 221), (204, 204, 204),
                (118, 118, 118), (231, 72, 86), (22, 198, 12), (234, 198, 0),
                (59, 120, 255), (180, 0, 158), (17, 168, 205), (255, 255, 255),
            ];
            let (r, g, b) = if index < 16 {
                ANSI[index as usize]
            } else if index < 232 {
                let n = index - 16;
                let scale = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                (scale(n / 36), scale((n / 6) % 6), scale(n % 6))
            } else {
                let v = 8 + (index - 232) * 10;
                (v, v, v)
            };
            Color32::from_rgb(r, g, b)
        }
    }
}

fn terminal_mouse_sequence(mode: vt100::MouseProtocolMode, encoding: vt100::MouseProtocolEncoding, button: u8, row: usize, col: usize, release: bool) -> Vec<u8> {
    if mode == vt100::MouseProtocolMode::None { return Vec::new(); }
    let row = (row + 1).min(223);
    let col = (col + 1).min(223);
    match encoding {
        vt100::MouseProtocolEncoding::Sgr => {
            let suffix = if release { 'm' } else { 'M' };
            format!("\x1b[<{};{};{}{}", button, col, row, suffix).into_bytes()
        }
        _ => vec![0x1b, b'[', b'M', 32 + if release { 3 } else { button }, 32 + col as u8, 32 + row as u8],
    }
}

fn terminal_line_text(screen: &vt100::Screen, row: u16, cols: u16) -> String {
    let mut out = String::new();
    for col in 0..cols {
        if let Some(cell) = screen.cell(row, col) {
            if cell.is_wide_continuation() { continue; }
            let contents = cell.contents();
            if contents.is_empty() { out.push(' '); } else { out.push_str(&contents); }
        }
    }
    out
}

fn terminal_find_count(screen: &vt100::Screen, rows: u16, cols: u16, query: &str) -> usize {
    if query.is_empty() { return 0; }
    let needle = query.to_lowercase();
    (0..rows).map(|row| terminal_line_text(screen, row, cols).to_lowercase().match_indices(&needle).count()).sum()
}

fn paint_terminal_surface(p: &egui::Painter, char_w: f32, font_size: f32, cursor_style: &str, parser: &std::sync::Arc<std::sync::Mutex<vt100::Parser>>, rect: Rect, focused: bool, blinking: bool, selection: Option<((usize, usize), (usize, usize))>, find: Option<(&str, usize)>, commands: &[(u16, i32, String)]) {
    let row_h = (font_size * 1.32).clamp(13.0, 34.0);
    let term_font = mono(font_size.clamp(9.0, 28.0));
    let rows = ((rect.height() - 9.0) / row_h).floor().max(1.0) as u16;
    let cols = ((rect.width() - 24.0) / char_w).floor().max(1.0) as u16;
    let origin = rect.left_top() + Vec2::new(12.0, 5.0);
    if let Ok(parser) = parser.lock() {
        let screen = parser.screen();
        let mut find_ordinal = 0usize;
        for row in 0..rows {
            let find_spans: Vec<(usize, usize, bool)> = find.and_then(|(query, active_match)| {
                if query.is_empty() { return None; }
                let line = terminal_line_text(screen, row, cols);
                let haystack = line.to_lowercase();
                let needle = query.to_lowercase();
                let mut spans = Vec::new();
                for (byte_index, _) in haystack.match_indices(&needle) {
                    let start = line[..byte_index].chars().count();
                    let end = start + query.chars().count();
                    let active = find_ordinal == active_match;
                    find_ordinal += 1;
                    spans.push((start, end, active));
                }
                Some(spans)
            }).unwrap_or_default();
            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else { continue; };
                if cell.is_wide_continuation() { continue; }
                let cell_rect = Rect::from_min_size(origin + Vec2::new(col as f32 * char_w, row as f32 * row_h), Vec2::new(char_w * if cell.is_wide() { 2.0 } else { 1.0 }, row_h));
                let default_fg = FG_DIM();
                let default_bg = BG();
                let fgcolor = if cell.bold() {
                    match cell.fgcolor() {
                        vt100::Color::Idx(index) if index < 8 => vt100::Color::Idx(index + 8),
                        other => other,
                    }
                } else { cell.fgcolor() };
                let mut fg = terminal_color(fgcolor, default_fg);
                let mut bg = terminal_color(cell.bgcolor(), default_bg);
                if cell.inverse() { std::mem::swap(&mut fg, &mut bg); }
                if bg != default_bg { p.rect_filled(cell_rect, CornerRadius::ZERO, bg); }
                if let Some(((start_row, start_col), (end_row, end_col))) = selection {
                    let row = row as usize;
                    let col = col as usize;
                    let selected = (row > start_row || (row == start_row && col >= start_col)) && (row < end_row || (row == end_row && col <= end_col));
                    if selected { p.rect_filled(cell_rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x39, 0x94, 0xbc, 72)); }
                }
                if let Some((_, _, active)) = find_spans.iter().find(|(start, end, _)| col as usize >= *start && (col as usize) < *end) {
                    p.rect_filled(cell_rect, CornerRadius::ZERO, if *active { Color32::from_rgba_unmultiplied(0xd7, 0xba, 0x55, 105) } else { Color32::from_rgba_unmultiplied(0x8a, 0x76, 0x28, 72) });
                }
                let contents = cell.contents();
                if !contents.trim().is_empty() {
                    p.text(cell_rect.left_top() + Vec2::new(0.0, 1.0), Align2::LEFT_TOP, contents, term_font.clone(), fg);
                    if cell.underline() {
                        p.line_segment([cell_rect.left_bottom() + Vec2::new(0.0, -2.0), cell_rect.right_bottom() + Vec2::new(0.0, -2.0)], Stroke::new(1.0, fg));
                    }
                }
            }
        }
        for row in 0..rows {
            let line = terminal_line_text(screen, row, cols);
            // Terminal Shell Integration command decoration dot in left gutter
            let trimmed = line.trim_start();
            let is_prompt = trimmed.contains("$ ") || trimmed.contains("❯ ") || trimmed.contains("➜ ") || (trimmed.starts_with("ubuntu@") && trimmed.contains('$'));
            if is_prompt {
                let next_line = if row + 1 < rows { terminal_line_text(screen, row + 1, cols).to_lowercase() } else { String::new() };
                let dot_color = if next_line.contains("error") || next_line.contains("not found") || next_line.contains("failed") || next_line.contains("denied") {
                    Color32::from_rgb(0xf4, 0x87, 0x71)
                } else if row + 1 < rows && !next_line.trim().is_empty() {
                    Color32::from_rgb(0x4e, 0xc9, 0xb0)
                } else {
                    Color32::from_rgb(0x7a, 0x7e, 0x85)
                };
                p.circle_filled(Pos2::new(origin.x - 7.0, origin.y + row as f32 * row_h + row_h * 0.5), 2.5, dot_color);
            }
            for (start, end, _) in url_spans(&line) {
                let x = origin.x + start as f32 * char_w;
                let y = origin.y + row as f32 * row_h + row_h - 3.0;
                p.line_segment([Pos2::new(x, y), Pos2::new(x + (end - start) as f32 * char_w, y)], Stroke::new(1.0, LINK()));
            }
        }
        for (command_row, code, _) in commands {
            if *command_row < rows {
                let center = Pos2::new(rect.left() + 5.5, origin.y + *command_row as f32 * row_h + row_h / 2.0);
                let color = if *code == i32::MIN { Color32::from_rgb(0x39, 0x94, 0xbc) } else if *code == 0 { FG_DIM() } else { Color32::from_rgb(0xe5, 0x14, 0x28) };
                p.circle_stroke(center, 2.6, Stroke::new(1.2, color));
                if *code != i32::MIN && *code != 0 { p.circle_filled(center, 1.6, color); }
            }
        }
        if !screen.hide_cursor() {
            let (cursor_row, cursor_col) = screen.cursor_position();
            if cursor_row < rows && cursor_col < cols {
                let phase = p.ctx().input(|input| input.time) % 1.1;
                let visible = !blinking || phase < 0.65;
                if visible {
                    let cursor_rect = match cursor_style {
                        "line" => Rect::from_min_size(origin + Vec2::new(cursor_col as f32 * char_w, cursor_row as f32 * row_h + 1.0), Vec2::new(2.0, row_h - 2.0)),
                        "underline" => Rect::from_min_size(origin + Vec2::new(cursor_col as f32 * char_w, (cursor_row as f32 + 1.0) * row_h - 3.0), Vec2::new(char_w, 2.0)),
                        _ => Rect::from_min_size(origin + Vec2::new(cursor_col as f32 * char_w, cursor_row as f32 * row_h + 1.0), Vec2::new(char_w, row_h - 2.0)),
                    };
                    if focused {
                        p.rect_filled(cursor_rect, CornerRadius::ZERO, Color32::from_white_alpha(if cursor_style == "block" { 72 } else { 200 }));
                    } else {
                        p.rect_stroke(cursor_rect, CornerRadius::ZERO, Stroke::new(1.0, FG_DIM()), StrokeKind::Inside);
                    }
                }
                if blinking { p.ctx().request_repaint_after(std::time::Duration::from_millis(550)); }
            }
        }
    }
}

fn hline(p: &egui::Painter, rect: Rect, y: f32, color: Color32) {
    p.line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(1.0, color),
    );
}

fn vline(p: &egui::Painter, rect: Rect, x: f32, color: Color32) {
    p.line_segment(
        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
        Stroke::new(1.0, color),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    Explorer,
    Search,
    SourceControl,
    Run,
    Extensions,
    Testing,
}

#[derive(Clone)]
struct FileNode {
    path: PathBuf,
    name: String,
    is_dir: bool,
    children: Vec<FileNode>,
}

impl FileNode {
    fn read(path: &Path) -> Vec<FileNode> {
        Self::read_with_options(path, &[".git", "target", "node_modules"], "default")
    }

    fn read_with_options(path: &Path, excludes: &[&str], sort_order: &str) -> Vec<FileNode> {
        let mut nodes = Vec::new();
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if excludes.iter().any(|ex| !ex.is_empty() && (name == *ex || ex.strip_prefix("**/")==Some(name.as_str()))) {
                    continue;
                }
                let is_dir = path.is_dir();
                let children = if is_dir && !path.is_symlink() { Self::read_with_options(&path, excludes, sort_order) } else { Vec::new() };
                nodes.push(FileNode { path, name, is_dir, children });
            }
        }
        nodes.sort_by(|a, b| match sort_order {
            "mixed" => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            "filesFirst" => match (a.is_dir, b.is_dir) {
                (false, true) => std::cmp::Ordering::Less,
                (true, false) => std::cmp::Ordering::Greater,
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            },
            "type" => {
                let ext_a = a.path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                let ext_b = b.path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                match (a.is_dir, b.is_dir) {
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    _ => ext_a.cmp(&ext_b).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                }
            }
            _ => match (a.is_dir, b.is_dir) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            },
        });
        nodes
    }
}

#[derive(Clone)]
struct LaunchConfiguration {
    name: String,
    program: String,
    args: Vec<String>,
    pre_launch: String,
    cwd: String,
    kind: String,
    request: String,
    raw: serde_json::Value,
}

fn collect_extension_tree_rows(
    nodes: &HashMap<(String, String, u64), ExtensionTreeNode>,
    children: &HashMap<(String, String, u64), Vec<u64>>,
    collapsed: &HashSet<(String, String, u64)>,
    extension: &str,
    view_id: &str,
    parent: u64,
    depth: usize,
    out: &mut Vec<(u64, usize, ExtensionTreeNode)>,
) {
    let key = (extension.to_string(), view_id.to_string(), parent);
    for child in children.get(&key).into_iter().flatten() {
        let node_key = (extension.to_string(), view_id.to_string(), *child);
        let Some(node) = nodes.get(&node_key).cloned() else { continue; };
        out.push((*child, depth, node.clone()));
        if node.collapsible != 0 && !collapsed.contains(&node_key) {
            collect_extension_tree_rows(nodes, children, collapsed, extension, view_id, *child, depth + 1, out);
        }
    }
}

#[derive(Clone)]
struct ExtensionTreeNode {
    parent: u64,
    label: String,
    description: String,
    collapsible: u64,
    command: String,
    icon: String,
}

fn diff_rows(old_text: &str, new_text: &str) -> Vec<(Option<usize>, Option<usize>)> {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    let (n, m) = (old_lines.len(), new_lines.len());
    if n == 0 && m == 0 { return Vec::new(); }
    if n * m > 6_000_000 {
        let mut rows = Vec::new();
        for i in 0..n.max(m) {
            rows.push((if i < n { Some(i) } else { None }, if i < m { Some(i) } else { None }));
        }
        return rows;
    }
    let mut table = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if old_lines[i] == new_lines[j] { table[i + 1][j + 1] + 1 } else { table[i + 1][j].max(table[i][j + 1]) };
        }
    }
    let mut rows = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old_lines[i] == new_lines[j] {
            rows.push((Some(i), Some(j)));
            i += 1; j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            rows.push((Some(i), None));
            i += 1;
        } else {
            rows.push((None, Some(j)));
            j += 1;
        }
    }
    while i < n { rows.push((Some(i), None)); i += 1; }
    while j < m { rows.push((None, Some(j))); j += 1; }
    rows
}

#[derive(Clone)]
struct EditorTab {
    view_id: u64,
    restore_position: bool,
    title: String,
    path: Option<PathBuf>,
    content: String,
    saved: String,
    welcome: bool,
    settings_ui: bool,
    keybindings_ui: bool,
    read_only: bool,
    pinned: bool,
    preview: bool,
    markdown_mode: tabs::MarkdownMode,
    language_override: Option<String>,
    detected_indent: indentation::Detection,
    indent_override: Option<(usize, bool)>,
    selection_request: Option<(usize,usize)>,
    history: history::History,
    syntax: syntax::Cache,
    pairs: typing::Pairs,
    viewport_height: f32,
    crlf: bool,
    encoding: FileEncoding,
    modified_time: Option<std::time::SystemTime>,
    disk_format: (bool, FileEncoding),
    disk_fingerprint: Option<u64>,
    cursor_line: usize,
    cursor_col: usize,
    folded_lines: HashSet<usize>,
    extra_cursors: Vec<usize>,
    extra_selections: Vec<(usize, usize)>,
    image: Option<image::RgbaImage>,
    diff_original: Option<String>,
    webview_html: Option<(String, String, String)>,
}

impl EditorTab {
    fn welcome() -> Self {
        Self {
            view_id: session::new_editor_id(),
            restore_position: false,
            title: "Welcome".into(),
            path: None,
            content: String::new(),
            saved: String::new(),
            welcome: true,
            settings_ui: false,
            keybindings_ui: false,
            read_only: false,
            pinned: false,
            preview: true,
            markdown_mode: tabs::MarkdownMode::Source,
            language_override: None,
            detected_indent: indentation::Detection::Unknown,
            indent_override: None,
            selection_request: None,
            history: history::History::default(),
            syntax: syntax::Cache::default(),
            pairs: typing::Pairs::default(),
            viewport_height: 0.,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            disk_format: (false, FileEncoding::Utf8),
            disk_fingerprint: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
            webview_html: None,
        }
    }

    fn file(path: PathBuf) -> Self {
        let is_image = matches!(path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase).as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "ico"));
        let image_data = if is_image { image::open(&path).ok().map(|image| image.to_rgba8()) } else { None };
        let raw_bytes = if image_data.is_some() { Vec::new() } else { fs::read(&path).unwrap_or_default() };
        let is_utf16 = raw_bytes.starts_with(&[0xff,0xfe]) || raw_bytes.starts_with(&[0xfe,0xff]);
        let decoded = if !is_utf16 && raw_bytes.iter().take(8192).any(|byte| *byte == 0) { None } else { decode_file_text(&raw_bytes) };
        let is_binary = decoded.is_none();
        let (decoded_content,encoding)=decoded.unwrap_or_else(||(
            "The file is not displayed in the text editor because it is either binary or uses an unsupported text encoding.".to_string(),
            FileEncoding::Utf8
        ));
        let raw_content = decoded_content;
        let crlf = raw_content.contains("\r\n");
        let content = raw_content.replace("\r\n", "\n");
        let detected_indent = indentation::detect(&content);
        let title = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        Self {
            view_id: session::new_editor_id(),
            restore_position: false,
            title,
            path: Some(path.clone()),
            saved: content.clone(),
            content,
            welcome: false,
            settings_ui: false,
            keybindings_ui: false,
            read_only: image_data.is_some() || is_binary,
            pinned: false,
            preview: true,
            markdown_mode: tabs::MarkdownMode::Source,
            language_override: None,
            detected_indent,
            indent_override: None,
            selection_request: None,
            history: history::History::default(),
            syntax: syntax::Cache::default(),
            pairs: typing::Pairs::default(),
            viewport_height: 0.,
            crlf,
            encoding,
            modified_time: fs::metadata(&path).and_then(|metadata| metadata.modified()).ok(),
            disk_format: (crlf,encoding),
            disk_fingerprint: Some(documents::fingerprint(&raw_bytes)),
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: image_data,
            diff_original: None,
            webview_html: None,
        }
    }

    fn untitled(index: usize) -> Self {
        Self {
            view_id: session::new_editor_id(),
            restore_position: false,
            title: format!("Untitled-{index}"),
            path: None,
            content: String::new(),
            saved: String::new(),
            welcome: false,
            settings_ui: false,
            keybindings_ui: false,
            read_only: false,
            pinned: false,
            preview: false,
            markdown_mode: tabs::MarkdownMode::Source,
            language_override: None,
            detected_indent: indentation::Detection::Unknown,
            indent_override: None,
            selection_request: None,
            history: history::History::default(),
            syntax: syntax::Cache::default(),
            pairs: typing::Pairs::default(),
            viewport_height: 0.,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            disk_format: (false, FileEncoding::Utf8),
            disk_fingerprint: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
            webview_html: None,
        }
    }

    fn settings() -> Self {
        Self {
            view_id: session::new_editor_id(),
            restore_position: false,
            title: "Settings".into(),
            path: None,
            content: String::new(),
            saved: String::new(),
            welcome: false,
            settings_ui: true,
            keybindings_ui: false,
            read_only: false,
            pinned: false,
            preview: false,
            markdown_mode: tabs::MarkdownMode::Source,
            language_override: None,
            detected_indent: indentation::Detection::Unknown,
            indent_override: None,
            selection_request: None,
            history: history::History::default(),
            syntax: syntax::Cache::default(),
            pairs: typing::Pairs::default(),
            viewport_height: 0.,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            disk_format: (false, FileEncoding::Utf8),
            disk_fingerprint: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
            webview_html: None,
        }
    }

    fn keybindings() -> Self {
        Self {
            view_id: session::new_editor_id(),
            restore_position: false,
            title: "Keyboard Shortcuts".into(),
            path: None,
            content: String::new(),
            saved: String::new(),
            welcome: false,
            settings_ui: false,
            keybindings_ui: true,
            read_only: false,
            pinned: false,
            preview: false,
            markdown_mode: tabs::MarkdownMode::Source,
            language_override: None,
            detected_indent: indentation::Detection::Unknown,
            indent_override: None,
            selection_request: None,
            history: history::History::default(),
            syntax: syntax::Cache::default(),
            pairs: typing::Pairs::default(),
            viewport_height: 0.,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            disk_format: (false, FileEncoding::Utf8),
            disk_fingerprint: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
            webview_html: None,
        }
    }

    fn dirty(&self) -> bool {
        !self.welcome && (self.content != self.saved || (self.crlf,self.encoding) != self.disk_format)
    }
}


fn conflict_blocks(content: &str) -> Vec<(usize, usize, usize)> {
    let mut blocks = Vec::new();
    let mut start = None;
    let mut sep = None;
    for (index, line) in content.lines().enumerate() {
        if line.starts_with("<<<<<<<") {
            start = Some(index);
            sep = None;
        } else if line.starts_with("=======") && start.is_some() && sep.is_none() {
            sep = Some(index);
        } else if line.starts_with(">>>>>>>") {
            if let (Some(start_line), Some(sep_line)) = (start, sep) {
                blocks.push((start_line, sep_line, index));
            }
            start = None;
            sep = None;
        }
    }
    blocks
}

fn resolve_conflict(content: &str, block: (usize, usize, usize), mode: &str) -> String {
    let (start, sep, end) = block;
    let lines: Vec<&str> = content.lines().collect();
    let mut out: Vec<&str> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if index == start {
            match mode {
                "current" => out.extend(lines[start + 1..sep].iter().copied()),
                "incoming" => out.extend(lines[sep + 1..end].iter().copied()),
                "both" => {
                    out.extend(lines[start + 1..sep].iter().copied());
                    out.extend(lines[sep + 1..end].iter().copied());
                }
                _ => {}
            }
        }
        if index >= start && index <= end { continue; }
        out.push(line);
    }
    let mut result = out.join("\n");
    if content.ends_with('\n') { result.push('\n'); }
    result
}

fn editor_line_count(content: &str) -> usize {
    content.lines().count().max(1) + usize::from(content.ends_with('\n') && !content.is_empty())
}

fn byte_index_at(text: &str, line: usize, col: usize) -> usize {
    let mut byte = 0;
    for (index, part) in text.split('\n').enumerate() {
        if index == line {
            let mut cols = 0;
            for (offset, ch) in part.char_indices() {
                if cols >= col { return byte + offset; }
                cols += 1;
            }
            return byte + part.len();
        }
        byte += part.len() + 1;
    }
    text.len()
}

fn byte_index_at_utf16(text: &str, line: usize, character: usize) -> usize {
    let mut byte = 0;
    for (index, content) in text.split('\n').enumerate() {
        if index == line {
            let mut units = 0;
            for (offset, ch) in content.char_indices() {
                if units >= character { return byte + offset; }
                units += ch.len_utf16();
            }
            return byte + content.len();
        }
        byte += content.len() + 1;
    }
    text.len()
}

fn json_position(value: &serde_json::Value) -> Option<(usize, usize)> {
    Some((value.get("line")?.as_u64()? as usize, value.get("character")?.as_u64()? as usize))
}

fn completion_prefix(text: &str, byte_index: usize) -> (usize, String) {
    let before = &text[..text.floor_char_boundary(byte_index.min(text.len()))];
    let mut start = before.len();
    for (index, ch) in before.char_indices().rev() {
        if ch.is_alphanumeric() || ch == '_' { start = index; } else { break; }
    }
    (start, before[start..].to_string())
}

fn expand_lsp_snippet(text: &str) -> (String, Option<usize>, Vec<(usize, usize, usize)>) {
    fn parse(text: &str, base: usize, stops: &mut Vec<(usize, usize, usize)>) -> String {
        let mut out = String::new();
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i] != '$' {
                out.push(chars[i]);
                i += 1;
                continue;
            }
            i += 1;
            if i < chars.len() && chars[i].is_ascii_digit() {
                let mut number = 0usize;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    number = number * 10 + chars[i].to_digit(10).unwrap_or(0) as usize;
                    i += 1;
                }
                stops.push((number, base + out.len(), 0));
                continue;
            }
            if i >= chars.len() || chars[i] != '{' {
                out.push('$');
                continue;
            }
            i += 1;
            let mut number = 0usize;
            while i < chars.len() && chars[i].is_ascii_digit() {
                number = number * 10 + chars[i].to_digit(10).unwrap_or(0) as usize;
                i += 1;
            }
            let mut default = String::new();
            if i < chars.len() && chars[i] == ':' {
                i += 1;
                let mut depth = 1usize;
                while i < chars.len() {
                    if chars[i] == '{' { depth += 1; }
                    if chars[i] == '}' {
                        depth -= 1;
                        if depth == 0 { i += 1; break; }
                    }
                    default.push(chars[i]);
                    i += 1;
                }
            } else {
                while i < chars.len() && chars[i] != '}' { i += 1; }
                if i < chars.len() { i += 1; }
            }
            let start = base + out.len();
            let expanded = parse(&default, start, stops);
            let len = expanded.len();
            out.push_str(&expanded);
            stops.push((number, start, len));
        }
        out
    }
    let mut stops = Vec::new();
    let expanded = parse(text, 0, &mut stops);
    stops.sort_by_key(|(number, start, _)| (if *number == 0 { usize::MAX } else { *number }, *start));
    stops.dedup_by_key(|(number, start, _)| (*number, *start));
    let cursor = stops.first().map(|(_, start, _)| *start).or(Some(expanded.len()));
    (expanded, cursor, stops)
}

fn fuzzy_completion_match(candidate: &str, query: &str) -> bool {
    if query.is_empty() { return true; }
    let mut chars = candidate.chars().flat_map(char::to_lowercase);
    query.chars().flat_map(char::to_lowercase).all(|needle| chars.any(|ch| ch == needle))
}

fn completion_rank(label: &str, prefix: &str) -> (u8, usize) {
    if prefix.is_empty() { return (4, label.len()); }
    let label_lower = label.to_lowercase();
    let prefix_lower = prefix.to_lowercase();
    if label_lower.starts_with(&prefix_lower) { return (0, label.len()); }
    let boundary = label.char_indices().any(|(index, ch)| {
        index > 0 && ch.is_uppercase() && label[index..].to_lowercase().starts_with(&prefix_lower)
    });
    if boundary { return (1, label.len()); }
    if label_lower.contains(&prefix_lower) { return (2, label.len()); }
    (3, label.len())
}

fn extension_completion_kind(kind: u64) -> &'static str {
    match kind {
        1 | 2 | 3 => "function",
        4 | 5 | 9 => "property",
        6 | 7 | 21 => "class",
        8 => "module",
        12 | 19 => "enum",
        13 => "keyword",
        14 => "snippet",
        15 => "color",
        16 => "file",
        17 => "reference",
        18 => "folder",
        20 => "constant",
        _ => "value",
    }
}

fn completion_items(content: &str, prefix: &str, extension: &str, include_words: bool) -> Vec<(String, &'static str)> {
    let lower = prefix.to_lowercase();
    let mut out: Vec<(String, &'static str)> = Vec::new();
    fn push(out: &mut Vec<(String, &'static str)>, name: &str, kind: &'static str, lower: &str) {
        if fuzzy_completion_match(name, lower) && !out.iter().any(|(existing, _)| existing == name) {
            out.push((name.to_string(), kind));
        }
    }
    if extension == "rs" {
        for keyword in ["fn", "let", "mut", "impl", "struct", "enum", "match", "if", "else", "for", "while", "loop", "return", "pub", "use", "mod", "crate", "self", "Self", "super", "where", "trait", "const", "static", "async", "await", "move", "ref", "in"] { push(&mut out, keyword, "keyword", &lower); }
        for item in ["println!", "format!", "vec!", "String::new", "Some", "None", "Ok", "Err", "Result", "Option", "Vec", "HashMap"] { push(&mut out, item, if item.contains('!') { "macro" } else { "value" }, &lower); }
    } else if matches!(extension, "css" | "scss" | "less") {
        for property in ["align-items", "background", "background-color", "border", "border-radius", "color", "display", "flex", "flex-direction", "font", "font-family", "font-size", "gap", "grid", "height", "justify-content", "line-height", "margin", "padding", "position", "width"] { push(&mut out, property, "property", &lower); }
    } else if matches!(extension, "html" | "xml") {
        for tag in ["a", "body", "button", "div", "head", "html", "img", "input", "link", "meta", "script", "span", "style", "title"] { push(&mut out, tag, "element", &lower); }
    } else if matches!(extension, "js" | "ts" | "tsx" | "jsx") {
        for item in ["console.log", "document", "window", "Promise", "Array", "Object", "JSON.parse", "JSON.stringify", "setTimeout", "fetch", "async", "await", "function", "const", "let", "return"] { push(&mut out, item, if item.chars().next().is_some_and(|ch| ch.is_uppercase()) { "class" } else { "function" }, &lower); }
    } else if extension == "py" {
        for item in ["print", "len", "range", "str", "int", "list", "dict", "set", "tuple", "open", "isinstance", "self", "def", "class", "return", "import"] { push(&mut out, item, "function", &lower); }
    } else if matches!(extension, "json" | "jsonc") {
        for item in ["true", "false", "null"] { push(&mut out, item, "value", &lower); }
    }
    if include_words {
        for token in content.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')) {
            if token.len() >= 2 && token != prefix { push(&mut out, token, "symbol", &lower); }
            if out.len() >= 32 { break; }
        }
    }
    out.truncate(9);
    out
}


fn word_at(text: &str, line: usize, col: usize) -> String {
    let Some(line_text) = text.lines().nth(line) else { return String::new(); };
    let chars: Vec<char> = line_text.chars().collect();
    if chars.is_empty() { return String::new(); }
    let mut index = col.min(chars.len().saturating_sub(1));
    if index < chars.len() && !(chars[index].is_alphanumeric() || chars[index] == '_') && index > 0 { index -= 1; }
    if index >= chars.len() || !(chars[index].is_alphanumeric() || chars[index] == '_') { return String::new(); }
    let mut start = index;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') { start -= 1; }
    let mut end = index + 1;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') { end += 1; }
    chars[start..end].iter().collect()
}

fn word_span_at(text: &str, line: usize, col: usize) -> Option<(usize, usize, String)> {
    let line_text = text.lines().nth(line)?;
    let chars: Vec<char> = line_text.chars().collect();
    if chars.is_empty() { return None; }
    let mut index = col.min(chars.len().saturating_sub(1));
    if index < chars.len() && !(chars[index].is_alphanumeric() || chars[index] == '_') && index > 0 { index -= 1; }
    if index >= chars.len() || !(chars[index].is_alphanumeric() || chars[index] == '_') { return None; }
    let mut start = index;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') { start -= 1; }
    let mut end = index + 1;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') { end += 1; }
    Some((start, end, chars[start..end].iter().collect()))
}

fn lsp_markup_text(value: &serde_json::Value) -> String {
    if let Some(text) = value.as_str() { return text.to_string(); }
    if let Some(text) = value.get("value").and_then(serde_json::Value::as_str) { return text.to_string(); }
    if let Some(items) = value.as_array() {
        return items.iter().map(lsp_markup_text).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n");
    }
    String::new()
}


fn flatten_document_symbols(values: &[serde_json::Value], depth: usize, out: &mut Vec<(usize, String, u64, usize)>) {
    for symbol in values {
        let name = symbol.get("name").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let kind = symbol.get("kind").and_then(serde_json::Value::as_u64).unwrap_or(13);
        let range = symbol.get("selectionRange").or_else(|| symbol.get("range")).cloned().unwrap_or_default();
        let line = range.get("start").and_then(|start| start.get("line")).and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
        if !name.is_empty() { out.push((line, name, kind, depth)); }
        if let Some(children) = symbol.get("children").and_then(serde_json::Value::as_array) {
            flatten_document_symbols(children, depth + 1, out);
        }
    }
}

fn flatten_selection_ranges(value: &serde_json::Value, out: &mut Vec<(usize, usize, usize, usize)>) {
    if let Some(range) = value.get("range") {
        let start = range.get("start").cloned().unwrap_or_default();
        let end = range.get("end").cloned().unwrap_or_default();
        out.push((
            start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
            start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
            end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
            end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
        ));
    }
    if let Some(parent) = value.get("parent") { flatten_selection_ranges(parent, out); }
}

fn plain_hover_text(markdown: &str) -> String {
    let mut lines = Vec::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") { in_fence = !in_fence; continue; }
        let cleaned = trimmed.trim_start_matches("# ").trim_start_matches("## ");
        if !cleaned.is_empty() {
            let mut cleaned = cleaned.replace('`', "").replace("**", "").replace("__", "");
            if let Ok(link_re) = regex::Regex::new(r"\[([^\]]+)\]\([^\)]+\)") {
                cleaned = link_re.replace_all(&cleaned, "$1").to_string();
            }
            lines.push(cleaned);
        }
        if lines.len() >= 7 { break; }
    }
    lines.join("\n")
}

fn completion_documentation(word: &str) -> Option<(&'static str, &'static str)> {
    match word {
        "fn" => Some(("fn name(arguments) -> return_type", "Declares a Rust function.")),
        "let" => Some(("let binding = value", "Creates an immutable local binding.")),
        "mut" => Some(("mut binding", "Marks a binding or reference as mutable.")),
        "impl" => Some(("impl Type", "Defines inherent or trait implementations.")),
        "struct" => Some(("struct Name", "Defines a nominal record type.")),
        "enum" => Some(("enum Name", "Defines a tagged union type.")),
        "match" => Some(("match value", "Matches a value against exhaustive patterns.")),
        "println" | "println!" => Some(("println!(format, args...)", "Prints formatted text followed by a newline.")),
        "format" | "format!" => Some(("format!(format, args...)", "Creates a formatted String.")),
        "vec" | "vec!" => Some(("vec![elements...]", "Creates a Vec containing the elements.")),
        "main" => Some(("fn main()", "Program entry point.")),
        _ => None,
    }
}


fn path_from_file_uri(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?;
    let bytes = encoded.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Some(value) = encoded.get(index+1..index+3).and_then(|s|u8::from_str_radix(s,16).ok()) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

struct Row {
    path: PathBuf,
    name: String,
    is_dir: bool,
    depth: usize,
}

fn collect_rows(nodes: &[FileNode], expanded: &HashSet<PathBuf>, depth: usize, compact: bool, out: &mut Vec<Row>) {
    for node in nodes {
        if compact && node.is_dir {
            let mut cur = node;
            let mut combined = node.name.clone();
            while cur.is_dir && cur.children.len() == 1 && cur.children[0].is_dir {
                cur = &cur.children[0];
                combined.push('/');
                combined.push_str(&cur.name);
            }
            out.push(Row {
                path: cur.path.clone(),
                name: combined,
                is_dir: true,
                depth,
            });
            if expanded.contains(&cur.path) {
                collect_rows(&cur.children, expanded, depth + 1, compact, out);
            }
        } else {
            out.push(Row {
                path: node.path.clone(),
                name: node.name.clone(),
                is_dir: node.is_dir,
                depth,
            });
            if node.is_dir && expanded.contains(&node.path) {
                collect_rows(&node.children, expanded, depth + 1, compact, out);
            }
        }
    }
}

pub struct VSCodeClone {
    workspace: PathBuf,
    workspace_name: String,
    tree: Vec<FileNode>,
    expanded: HashSet<PathBuf>,
    activity: Activity,
    sidebar_visible: bool,
    zen_mode: bool,
    frame_counter: u64,
    zen_fullscreen_request: bool,
    centered_layout: bool,
    chat_visible: bool,
    panel_visible: bool,
    info_visible: bool,
    workspace_trusted: bool,
    trust_dialog_open: bool,
    task_picker_open: bool,
    task_picker_selected: usize,

    tabs: Vec<EditorTab>,
    active_tab: usize,
    open_menu: Option<&'static str>,
    menu_selected: usize,
    menu_anchor: f32,
    visible_menu_count: usize,
    layout_picker: Option<customize::LayoutPicker>,
    chat_focus_request: bool,
    popup_open_frame: u64,
    command_palette: bool,
    confirm_close: Option<u64>,
    close_queue: Vec<u64>,
    editor_context_menu: Option<Pos2>,
    hover_stable_since: Option<((usize, usize), std::time::Instant)>,
    picker: picker::Picker,
    search: search::Search,
    confirm_discard: Option<PathBuf>,
    confirm_git_sync: bool,
    notifications: Vec<(String, std::time::Instant)>,
    extension_notifications: Vec<(String, u64, String, Vec<String>, std::time::Instant)>,
    extension_progress: HashMap<u64, (String, String, String)>,
    extension_context: HashMap<String, serde_json::Value>,
    notification_history: Vec<String>,
    output_log: Vec<String>,
    notification_center_open: bool,
    command_query: String,
    command_selected: usize,
    recent_commands: Vec<String>,
    extensions_query: String,
    extension_installed: HashMap<String, bool>,
    extension_results: Vec<MarketplaceExtension>,
    theme_picker: bool,
    theme_before_picker: String,
    extension_search_rx: Option<std::sync::mpsc::Receiver<Result<Vec<MarketplaceExtension>, String>>>,
    extension_icon_pending: HashMap<String, std::sync::mpsc::Receiver<Result<Vec<u8>, String>>>,
    extension_icon_bytes: HashMap<String, Vec<u8>>,
    extension_icon_textures: HashMap<String, egui::TextureHandle>,
    extensions_scroll: f32,
    extension_search_query: String,
    extension_installing: HashSet<String>,
    extension_install_rx: Option<(String, std::sync::mpsc::Receiver<Result<(), String>>)>,
    extension_host: ExtensionHostManager,
    extension_editor_state: Option<(PathBuf, u64)>,
    extension_input_box: Option<(String, u64, String, String)>,
    extension_quick_pick: Option<(String, u64, Vec<String>, usize)>,
    extension_completion_providers: Vec<(String, u64, Vec<String>)>,
    extension_completion_items: Vec<(String, &'static str)>,
    extension_completion_request: Option<u64>,
    extension_completion_position: Option<(PathBuf, usize, usize)>,
    extension_completion_sequence: u64,
    extension_hover_providers: Vec<(String, u64, Vec<String>)>,
    extension_hover_text: Option<(PathBuf, usize, usize, String)>,
    extension_hover_request: Option<u64>,
    extension_hover_position: Option<(PathBuf, usize, usize)>,
    extension_code_action_providers: Vec<(String, u64, Vec<String>)>,
    extension_code_action_request: Option<u64>,
    extension_rename_providers: Vec<(String, u64, Vec<String>)>,
    extension_rename_request: Option<u64>,
    extension_reference_providers: Vec<(String, u64, Vec<String>)>,
    extension_reference_request: Option<u64>,
    extension_definition_providers: Vec<(String, u64, Vec<String>)>,
    extension_definition_request: Option<u64>,
    extension_document_symbol_providers: Vec<(String, u64, Vec<String>)>,
    extension_document_symbol_request: Option<(u64, PathBuf)>,
    extension_document_symbol_requested: HashMap<PathBuf, u64>,
    extension_format_providers: Vec<(String, u64, Vec<String>)>,
    extension_format_request: Option<(u64, PathBuf)>,
    extension_tree_providers: HashSet<(String, String)>,
    extension_tree_nodes: HashMap<(String, String, u64), ExtensionTreeNode>,
    extension_tree_children: HashMap<(String, String, u64), Vec<u64>>,
    extension_tree_pending: HashMap<u64, (String, String, u64)>,
    extension_tree_collapsed_nodes: HashSet<(String, String, u64)>,
    extension_tree_collapsed_views: HashSet<(String, String)>,
    extension_diagnostics: HashMap<PathBuf, Vec<(usize, usize, usize, usize, String, u64)>>,
    extension_status_items: HashMap<String, (String, String, bool, String)>,
    preferences: preferences::Preferences,
    custom_settings: HashMap<String, bool>,
    editor_font_size: f32,
    editor_line_height: f32,
    editor_font_family: String,
    editor_fonts_installed_for: Option<String>,
    editor_font_weight: String,
    recent_workspaces: Vec<PathBuf>,
    find: find::Find,
    untitled_count: usize,
    editor_scroll: f32,
    editor_scroll_target: Option<f32>,
    editor_selection_len: usize,
    editor_selection_start: usize,
    editor_selection_end: usize,
    previous_primary_cursor: usize,
    box_select_anchor: Option<(usize, usize)>,
    editor_focused: bool,
    fs_watcher: Option<notify::RecommendedWatcher>,
    fs_watch_rx: std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    editor_cursor_restore: bool,
    editor_focus_request: bool,
    snippet_tabstops: Vec<(usize, usize)>,
    snippet_tabstop_index: usize,
    snippet_advance_pending: bool,
    navigation_history: Vec<(PathBuf, usize, usize)>,
    recent_files: Vec<PathBuf>,
    closed_files: Vec<PathBuf>,
    navigation_index: isize,
    navigating_history: bool,
    bottom_tab: usize,
    git_status_cache: String,
    git_branch_cache: String,
    git_ahead: usize,
    git_merging: bool,
    git_incoming_commits: Vec<(String, String)>,
    git_outgoing_commits: Vec<(String, String)>,
    git_graph_cache: Vec<(String, String, String)>,
    git_graph_expanded: bool,
    git_has_upstream: bool,
    git_behind: usize,
    last_git_fetch: Option<std::time::Instant>,
    git_diff_cache: HashMap<PathBuf, Vec<(usize, char)>>,
    image_textures: HashMap<PathBuf, egui::TextureHandle>,
    workspace_tree_signature: Option<u64>,
    breakpoints: HashMap<PathBuf, HashSet<usize>>,
    disabled_breakpoints: HashMap<PathBuf, HashSet<usize>>,
    breakpoint_conditions: HashMap<PathBuf, HashMap<usize, String>>,
    breakpoint_condition_edit: Option<(PathBuf, usize)>,
    breakpoint_condition_input: String,
    function_breakpoints: Vec<String>,
    function_breakpoint_input_open: bool,
    function_breakpoint_input: String,
    launch_configuration_selected: usize,
    last_state_save: std::time::Instant,
    last_file_watch: std::time::Instant,
    ctrl_k_at: Option<std::time::Instant>,
    tab_mru: Vec<usize>,
    ctrl_tab_switcher: bool,
    ctrl_tab_selected: usize,
    git_commit_message: String,
    new_branch_name: String,
    branch_menu_open: bool,
    debug_console_input: String,
    git_status_dirty: bool,
    blame: status::Blame,
    chat_input: String,
    chat_messages: Vec<(String, String)>,
    terminal_cwd: PathBuf,
    terminal_commands: Vec<(u16, i32, String)>,
    terminal_prompt_row: u16,
    terminal_command_col: u16,
    terminal_recent: Vec<String>,
    terminal_recent_open: bool,
    terminal_recent_selected: usize,
    terminal_child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    terminal_master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    terminal_stdin: Option<Box<dyn std::io::Write + Send>>,
    terminal_rx: Option<std::sync::mpsc::Receiver<Vec<u8>>>,
    terminal_parser: std::sync::Arc<std::sync::Mutex<vt100::Parser>>,
    terminal_focused: bool,
    debug_active: bool,
    debug_client: Option<GdbMiClient>,
    dap_client: Option<crate::dap::DapClient>,
    dap_launch_arguments: Option<serde_json::Value>,
    dap_launch_is_attach: bool,
    dap_thread_id: Option<u64>,
    dap_frame_id: Option<u64>,
    dap_breakpoint_requests: HashSet<u64>,
    dap_configuration_done: bool,
    debug_start_rx: Option<std::sync::mpsc::Receiver<(Result<GdbMiClient, String>, Vec<String>)>>,
    debug_stopped: bool,
    debug_location: Option<(PathBuf, usize)>,
    debug_function: String,
    debug_frames: Vec<(usize, String, Option<PathBuf>, usize)>,
    debug_variables: Vec<(String, String)>,
    debug_var_refs: HashMap<String, u64>,
    debug_expanded_vars: HashSet<u64>,
    debug_var_children: HashMap<u64, Vec<(String, String)>>,
    debug_var_child_requests: HashMap<u64, u64>,
    debug_stack_request: Option<u64>,
    debug_variables_request: Option<u64>,
    debug_eval_requests: HashMap<u64, String>,
    debug_watch_requests: HashMap<u64, String>,
    debug_hover_requests: HashMap<u64, String>,
    debug_hover_values: HashMap<String, String>,
    watch_expressions: Vec<String>,
    watch_values: HashMap<String, String>,
    watch_input_open: bool,
    watch_input: String,
    run_section_expanded: HashMap<String, bool>,
    terminal_size: (u16, u16),
    terminal_scrollback: usize,
    terminal_selection: Option<((usize, usize), (usize, usize))>,
    terminal_menu: Option<Pos2>,
    terminal_find_visible: bool,
    terminal_find_query: String,
    terminal_find_focus: bool,
    terminal_find_match: usize,
    terminal_mouse_left_down: bool,
    terminal_mouse_right_down: bool,
    terminal_mouse_last_cell: Option<(usize, usize)>,
    terminal_sessions: Vec<Option<StoredTerminal>>,
    terminal_shell: String,
    terminal_profile_menu_open: bool,
    terminal_explicitly_closed: bool,
    terminal_split: bool,
    active_terminal: usize,
    status_save_flash: f32,
    last_edit_at: Option<std::time::Instant>,
    new_file_name: String,
    creating_file: bool,
    creating_folder: bool,
    explorer_menu: Option<(PathBuf, Pos2)>,
    editor_menu: Option<Pos2>,
    peek_definition: Option<(PathBuf, usize, Vec<String>)>,
    color_picker: Option<(usize, usize, Color32, Pos2)>,
    tab_menu: Option<editor_menus::TabMenu>,
    group_locked: [bool; 2],
    breadcrumb_file_menu: Option<editor_menus::BreadcrumbMenu>,




    explorer_clipboard: Option<(PathBuf, bool)>,
    folder_dialog_open: bool,
    about_open: bool,
    folder_path_input: String,
    pending_workspace: Option<PathBuf>,

    renaming_path: Option<PathBuf>,
    explorer: explorer::Explorer,
    outline_expanded: bool,
    timeline_expanded: bool,
    timeline_cache: Vec<(String, String)>,
    sidebar_width: f32,
    chat_width: f32,
    panel_height: f32,
    editor_content_height: f32,
    right_tab_mru: Vec<usize>,
    groups_swapped: bool,
    editor_split: bool,
    focused_editor_group: usize,
    right_tabs: Vec<EditorTab>,
    right_active_tab: usize,
    right_editor_scroll: f32,
    right_editor_scroll_target: Option<f32>,
    logo_texture: Option<egui::TextureHandle>,
    watermark_texture: Option<egui::TextureHandle>,
    settings_query: String,
    settings_scroll: f32,
    keybinding_query: String,
    keybinding_scroll: f32,
    keybinding_edit: Option<(String, String, String)>,
    keybinding_capture: String,
    minimap_enabled: bool,
    inlay_hints_enabled: bool,
    line_numbers_enabled: bool,
    auto_save: bool,
    auto_save_mode: String,
    settings_auto_save_menu_open: bool,
    auto_save_delay: u64,
    editor_focused_before: bool,
    window_focused_before: bool,
    format_on_save: bool,
    tab_size: usize,
    insert_spaces: bool,
    render_whitespace: bool,
    word_wrap: bool,
    zoom_level: i32,
    update_state: std::sync::Arc<std::sync::Mutex<updater::UpdateState>>,
    lsp: Option<LspClient>,
    lsp_language: Option<String>,
    lsp_suspended: HashMap<String, LspClient>,
    lsp_suspended_messages: HashMap<String, Vec<serde_json::Value>>,
    lsp_pending_messages: Vec<serde_json::Value>,
    lsp_failed_languages: HashSet<String>,
    lsp_startup: Option<std::sync::mpsc::Receiver<Result<LspClient, String>>>,
    lsp_startup_language: Option<String>,
    lsp_versions: HashMap<PathBuf, (u64, u64)>,
    lsp_completion_request: Option<(u64, PathBuf, usize, usize)>,
    lsp_last_completion: Option<(PathBuf, usize, usize)>,
    lsp_completions: Vec<(String, &'static str)>,
    lsp_completion_edits: HashMap<String, String>,
    lsp_completion_additional_edits: HashMap<String, Vec<(usize, usize, usize, usize, String)>>,
    lsp_completion_ranges: HashMap<String, (usize, usize, usize, usize)>,
    lsp_completion_items: HashMap<String, serde_json::Value>,
    lsp_completion_resolve_request: Option<(u64, String)>,
    lsp_completion_resolved: HashSet<String>,
    lsp_completion_docs: HashMap<String, String>,
    lsp_completion_details: HashMap<String, String>,
    lsp_diagnostics: HashMap<PathBuf, Vec<(usize, usize, usize, usize, String, u64)>>,
    task_diagnostics: HashMap<PathBuf, Vec<(usize, usize, usize, usize, String, u64)>>,
    lsp_hover_request: Option<(u64, PathBuf, usize, usize)>,
    lsp_hover_last: Option<(PathBuf, usize, usize)>,
    lsp_hover_text: Option<(PathBuf, usize, usize, String)>,
    pending_lsp_hover: Option<(PathBuf, usize, usize)>,
    keyboard_hover_until: Option<std::time::Instant>,
    lsp_definition_request: Option<(u64, std::time::Instant)>,
    lsp_signature_request: Option<(u64, PathBuf, usize, usize)>,
    lsp_signature_last: Option<(PathBuf, usize, usize)>,
    lsp_signature_text: Option<(PathBuf, usize, usize, String, String)>,
    lsp_references_request: Option<u64>,
    peek_references: Option<(String, Vec<(PathBuf, usize, String)>)>,
    peek_references_pending: bool,
    reference_query: String,
    problems_filter: String,
    problems_collapsed: HashSet<PathBuf>,
    problems_scroll: f32,
    marker_nav_open: bool,
    marker_nav_index: usize,
    extensions_collapsed: HashSet<String>,
    output_channel: usize,
    output_scroll: f32,
    diff_inline: bool,
    diff_hide_unchanged: bool,
    snippet_tab_stops: Vec<(usize, usize)>,
    snippet_tab_index: usize,
    ghost_text: Option<(usize, usize, String)>,
    hierarchy_open: bool,
    hierarchy_kind: String,
    hierarchy_symbol: String,
    hierarchy_outgoing: bool,
    hierarchy_items: Vec<(String, PathBuf, usize, String)>,
    test_items: Vec<(String, PathBuf, usize, i8)>, // (name, path, line, status: 0=idle, 1=pass, -1=fail)
    test_filter: String,
    test_scroll: f32,
    tests_discovered: bool,
    notebook_scroll: f32,
    extension_detail_tab: usize,
    active_extension_detail: Option<(String, String, String, String)>,
    disabled_extensions: HashSet<String>,
    git_branch_picker_open: bool,
    git_branch_query: String,
    git_branches: Vec<String>,
    debug_toolbar_offset: Vec2,
    copilot_config: crate::copilot::CopilotConfig,
    copilot_settings_open: bool,
    copilot_device_code: Option<(String, String)>,
    copilot_auth_rx: Option<std::sync::mpsc::Receiver<Result<(String, String), String>>>,
    copilot_chat_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    copilot_thinking: bool,
    chat: chat::Chat,
    welcome_start: Option<Option<usize>>,
    sync_state: crate::sync::SyncState,
    accounts_menu_open: bool,
    remote_menu_open: bool,
    ssh_hosts: Vec<String>,
    inline_chat_open: bool,
    inline_chat_input: String,
    inline_chat_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    inline_chat_busy: bool,
    active_profile: String,
    profiles: Vec<String>,
    profile_picker_open: bool,
    profile_new_name: String,
    workspace_folders: Vec<PathBuf>,
    discovered_ports: Vec<(u16, String, String)>,
    manual_ports: Vec<u16>,
    port_input: String,
    ports_scanned: bool,
    merge_editor_open: bool,
    terminal_profile_menu: bool,
    screencast_mode: bool,
    screencast_last_key: String,
    screencast_until: f64,
    screencast_click_pos: Option<(Pos2, f64)>,
    bookmarks: HashMap<PathBuf, Vec<usize>>,
    review_comments: HashMap<(PathBuf, usize), Vec<(String, String)>>,
    comment_editor_open: Option<(PathBuf, usize)>,
    comment_draft: String,
    scroll_locked: bool,
    string_settings: HashMap<String, String>,
    settings_category: String,
    settings_scope_workspace: bool,
    settings_open_dropdown: Option<String>,
    mcp_manager: crate::mcp::McpManager,
    editor_split_horizontal: bool,
    editor_split_ratio: f32,
    rename_symbol_open: bool,
    editor_cursor_pos: Option<Pos2>,
    rename_symbol_name: String,
    rename_symbol_origin: Option<(PathBuf, usize, usize)>,
    rename_symbol_original: String,
    lsp_rename_request: Option<u64>,
    lsp_format_request: Option<(u64, PathBuf)>,
    lsp_code_action_request: Option<u64>,
    lsp_code_action_last: Option<(PathBuf, usize, usize, u64)>,
    lsp_code_actions: Vec<(String, serde_json::Value)>,
    lsp_inlay_request: Option<u64>,
    lsp_inlay_last: Option<(PathBuf, usize)>,
    lsp_inlay_hints: HashMap<PathBuf, Vec<(usize, usize, String)>>,
    lsp_semantic_request: Option<(u64, PathBuf, u64)>,
    lsp_semantic_requested: HashMap<PathBuf, u64>,
    lsp_semantic_tokens: HashMap<PathBuf, Vec<(usize, usize, usize, String)>>,
    lsp_folding_ranges: HashMap<PathBuf, Vec<(usize, usize)>>,
    lsp_document_highlights: HashMap<PathBuf, Vec<(usize, usize, usize)>>,
    lsp_document_highlight_request: Option<(u64, PathBuf, usize, usize)>,
    lsp_document_highlight_last: Option<(PathBuf, usize, usize, u64)>,
    lsp_folding_request: Option<(u64, PathBuf, u64)>,
    lsp_folding_requested: HashMap<PathBuf, u64>,
    lsp_symbols_request: Option<(u64, PathBuf, u64)>,
    lsp_symbols_requested: HashMap<PathBuf, u64>,
    lsp_symbols: HashMap<PathBuf, Vec<(usize, String, u64, usize)>>,
    lsp_workspace_symbol_request: Option<(u64, String)>,
    lsp_workspace_symbol_query: String,
    lsp_workspace_symbols: Vec<(String, PathBuf, usize, usize, u64)>,
    code_action_open: bool,
    pending_lsp_signature: Option<(PathBuf, usize, usize)>,
    pending_go_definition: bool,
    completion_open: bool,
    completion_selected: usize,
    completion_explicit: bool,
    select_all_pending: bool,
    select_word_pending: bool,
    select_all_occurrences_pending: bool,
    select_next_occurrence_pending: bool,
    smart_home_pending: bool,
    smart_home_target: usize,
    clipboard_line_mode: bool,
    select_line_pending: bool,
    select_line_target: Option<usize>,
    expand_selection_pending: bool,
    shrink_selection_pending: bool,
    lsp_selection_request: Option<(u64, PathBuf, bool)>,
    lsp_selection_ranges: Vec<(usize, usize)>,
    lsp_selection_apply: Option<bool>,
}

fn expand_textmate_snippet(template: &str, filename: &str) -> (String, Vec<(usize, usize)>) {
    let base = std::path::Path::new(filename).file_stem().and_then(|s| s.to_str()).unwrap_or(filename);
    let expanded = template
        .replace("$TM_FILENAME_BASE", base)
        .replace("$TM_FILENAME", filename)
        .replace("${TM_FILENAME_BASE}", base)
        .replace("${TM_FILENAME}", filename)
        .replace("$CURRENT_YEAR", "2026");
    let mut out = String::new();
    let mut stops: Vec<(usize, usize, usize)> = Vec::new();
    let chars: Vec<char> = expanded.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            if chars[i + 1] == '{' {
                if let Some(close_rel) = chars[i + 2..].iter().position(|&c| c == '}') {
                    let inner: String = chars[i + 2..i + 2 + close_rel].iter().collect();
                    let start = out.chars().count();
                    if let Some((num_s, rest)) = inner.split_once(':') {
                        if let Ok(n) = num_s.parse::<usize>() {
                            out.push_str(rest);
                            let end = out.chars().count();
                            stops.push((n, start, end));
                            i += 3 + close_rel;
                            continue;
                        }
                    } else if let Some((num_s, rest)) = inner.split_once('|') {
                        if let Ok(n) = num_s.parse::<usize>() {
                            let first_choice = rest.trim_end_matches('|').split(',').next().unwrap_or("");
                            out.push_str(first_choice);
                            let end = out.chars().count();
                            stops.push((n, start, end));
                            i += 3 + close_rel;
                            continue;
                        }
                    }
                }
            } else if chars[i + 1].is_ascii_digit() {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_digit() { j += 1; }
                let num_s: String = chars[i + 1..j].iter().collect();
                if let Ok(n) = num_s.parse::<usize>() {
                    let pos = out.chars().count();
                    stops.push((n, pos, pos));
                    i = j;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    stops.sort_by_key(|(n, _, _)| if *n == 0 { usize::MAX } else { *n });
    let ranges = stops.into_iter().map(|(_, s, e)| (s, e)).collect();
    (out, ranges)
}

fn sync_linked_html_tag(line: &str, old_line: &str) -> Option<String> {
    let extract_open = |s: &str| -> Option<String> {
        let lt = s.find('<')?;
        let rest = &s[lt + 1..];
        if rest.starts_with('/') || rest.starts_with('!') { return None; }
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if name.is_empty() { None } else { Some(name) }
    };
    let old_tag = extract_open(old_line)?;
    let new_tag = extract_open(line)?;
    if old_tag == new_tag { return None; }
    let old_close = format!("</{old_tag}>");
    if line.contains(&old_close) {
        return Some(line.replacen(&old_close, &format!("</{new_tag}>"), 1));
    }
    None
}

fn strip_jsonc(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped { escaped = false; }
            else if ch == '\\' { escaped = true; }
            else if ch == '"' { in_string = false; }
            continue;
        }
        if ch == '"' { in_string = true; out.push(ch); continue; }
        if ch == '/' && chars.peek() == Some(&'/') {
            for next in chars.by_ref() { if next == '\n' { out.push('\n'); break; } }
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'*') {
            let mut previous = '\0';
            for next in chars.by_ref() {
                if previous == '*' && next == '/' { break; }
                if next == '\n' { out.push('\n'); }
                previous = next;
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn fuzzy_score(query: &str, text: &str) -> Option<usize> {
    if query.is_empty() { return Some(0); }
    let query = query.to_lowercase();
    let text_lower = text.to_lowercase();
    if let Some(index) = text_lower.find(&query) { return Some(index); }
    let text_chars: Vec<char> = text_lower.chars().collect();
    let mut position = 0usize;
    let mut first = None;
    let mut last = None;
    let mut gaps = 0usize;
    for needle in query.chars() {
        let mut found = None;
        for index in position..text_chars.len() {
            if text_chars[index] == needle {
                found = Some(index);
                break;
            }
        }
        let index = found?;
        if first.is_none() { first = Some(index); }
        if let Some(previous) = last { gaps += index.saturating_sub(previous + 1); }
        last = Some(index);
        position = index + 1;
    }
    Some(first.unwrap_or(0) * 4 + gaps + text_chars.len().saturating_sub(query.chars().count()))
}

fn workspace_substitute(text: &str, workspace: &Path) -> String {
    text.replace("${workspaceFolder}", &workspace.to_string_lossy().to_string())
        .replace("${workspaceRoot}", &workspace.to_string_lossy().to_string())
}

fn preserve_case_replacement(original: &str, replacement: &str) -> String {
    if !original.is_empty() && original.chars().all(|ch| !ch.is_alphabetic() || ch.is_uppercase()) {
        return replacement.to_uppercase();
    }
    let mut original_chars = original.chars();
    if original_chars.next().is_some_and(|ch| ch.is_uppercase()) {
        let mut chars = replacement.chars();
        if let Some(first) = chars.next() {
            return first.to_uppercase().collect::<String>() + chars.as_str();
        }
    }
    if original.chars().all(|ch| !ch.is_alphabetic() || ch.is_lowercase()) {
        return replacement.to_lowercase();
    }
    replacement.to_string()
}

impl VSCodeClone {
    fn mark_popup_open(&mut self, ctx: &egui::Context) {
        self.popup_open_frame = ctx.cumulative_frame_nr();
    }

    fn popup_opening_this_frame(&self, ctx: &egui::Context) -> bool {
        self.popup_open_frame == ctx.cumulative_frame_nr()
    }

    pub fn new(workspace: PathBuf) -> Self {
        let original_workspace = workspace.clone();
        let workspace = workspace.canonicalize().unwrap_or(original_workspace);
        let workspace_name = workspace
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "workspace".into());
        let tree = FileNode::read(&workspace);
        let terminal_cwd = workspace.clone();
        let mut expanded = HashSet::new();
        expanded.insert(workspace.clone());
        let (fs_tx, fs_rx) = std::sync::mpsc::channel();
        let mut fs_watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| { let _ = fs_tx.send(event); }).ok();
        if let Some(watcher) = &mut fs_watcher {
            if watcher.watch(&workspace, notify::RecursiveMode::Recursive).is_err() {fs_watcher=None;}
        }
        let mut app = Self {
            workspace,
            workspace_name,
            tree,
            expanded,
            activity: Activity::Explorer,
            sidebar_visible: true,
            zen_mode: false,
            frame_counter: 0,
            zen_fullscreen_request: false,
            centered_layout: false,
            chat_visible: true,
            panel_visible: false,
            info_visible: true,
            workspace_trusted: false,
            trust_dialog_open: false,
            task_picker_open: false,
            tabs: vec![EditorTab::welcome()],
            active_tab: 0,
            open_menu: None,
            menu_selected: 0,
            menu_anchor: 35.0,
            visible_menu_count: 6,
            layout_picker: None,
            chat_focus_request: false,
            popup_open_frame: 0,
            command_palette: false,
            confirm_close: None,
            close_queue: Vec::new(),
            editor_context_menu: None,
            hover_stable_since: None,
            picker: picker::Picker::default(),
            search: search::Search::default(),
            confirm_discard: None,
            confirm_git_sync: false,
            notifications: Vec::new(),
            extension_notifications: Vec::new(),
            extension_progress: HashMap::new(),
            extension_context: HashMap::new(),
            notification_history: Vec::new(),
            output_log: vec!["rust-code workbench started".into()],
            notification_center_open: false,
            command_query: String::new(),
            command_selected: 0,
            recent_commands: Vec::new(),
            extensions_query: String::new(),
            extension_installed: HashMap::from([("rust-lang.rust-analyzer".to_string(), true)]),
            extension_results: Vec::new(),
            extension_icon_pending: HashMap::new(),
            extension_icon_bytes: HashMap::new(),
            extension_icon_textures: HashMap::new(),
            extensions_scroll: 0.0,
            extension_search_rx: None,
            extension_search_query: String::new(),
            extension_installing: HashSet::new(),
            extension_install_rx: None,
            extension_host: ExtensionHostManager::new(config_dir().map(|path| path.join("extensions")).unwrap_or_default()),
            extension_editor_state: None,
            extension_input_box: None,
            extension_quick_pick: None,
            extension_completion_providers: Vec::new(),
            extension_completion_items: Vec::new(),
            extension_completion_request: None,
            extension_completion_position: None,
            extension_completion_sequence: 0,
            extension_hover_providers: Vec::new(),
            extension_hover_text: None,
            extension_hover_request: None,
            extension_hover_position: None,
            extension_code_action_providers: Vec::new(),
            extension_code_action_request: None,
            extension_rename_providers: Vec::new(),
            extension_rename_request: None,
            extension_reference_providers: Vec::new(),
            extension_reference_request: None,
            extension_definition_providers: Vec::new(),
            extension_definition_request: None,
            extension_document_symbol_providers: Vec::new(),
            extension_document_symbol_request: None,
            extension_document_symbol_requested: HashMap::new(),
            extension_format_providers: Vec::new(),
            extension_format_request: None,
            extension_tree_providers: HashSet::new(),
            extension_tree_nodes: HashMap::new(),
            extension_tree_children: HashMap::new(),
            extension_tree_pending: HashMap::new(),
            extension_tree_collapsed_nodes: HashSet::new(),
            extension_tree_collapsed_views: HashSet::new(),
            extension_diagnostics: HashMap::new(),
            extension_status_items: HashMap::new(),
            theme_picker: false,
            theme_before_picker: String::new(),
            preferences: preferences::Preferences::default(),
            custom_settings: HashMap::new(),
            editor_font_size: 14.0,
            editor_line_height: 19.0,
            editor_font_family: "'Droid Sans Mono', 'monospace', monospace".to_string(),
            editor_fonts_installed_for: None,
            editor_font_weight: "normal".to_string(),
            recent_workspaces: Vec::new(),
            find: find::Find::default(),
            untitled_count: 0,
            editor_scroll: 0.0,
            editor_scroll_target: None,
            editor_selection_len: 0,
            editor_selection_start: 0,
            editor_selection_end: 0,
            previous_primary_cursor: 0,
            box_select_anchor: None,
            editor_focused: false,
            fs_watcher,
            fs_watch_rx: fs_rx,
            editor_cursor_restore: false,
            editor_focus_request: false,
            snippet_tabstops: Vec::new(),
            snippet_tabstop_index: 0,
            snippet_advance_pending: false,
            navigation_history: Vec::new(),
            recent_files: Vec::new(),
            closed_files: Vec::new(),
            navigation_index: -1,
            navigating_history: false,
            bottom_tab: 3,
            git_status_cache: String::new(),
            git_branch_cache: String::new(),
            git_ahead: 0,
            git_merging: false,
            git_incoming_commits: Vec::new(),
            git_outgoing_commits: Vec::new(),
            git_graph_cache: Vec::new(),
            git_graph_expanded: true,
            git_has_upstream: false,
            git_behind: 0,
            last_git_fetch: None,
            git_diff_cache: HashMap::new(),
            image_textures: HashMap::new(),
            workspace_tree_signature: None,
            breakpoints: HashMap::new(),
            disabled_breakpoints: HashMap::new(),
            breakpoint_conditions: HashMap::new(),
            breakpoint_condition_edit: None,
            breakpoint_condition_input: String::new(),
            function_breakpoints: Vec::new(),
            function_breakpoint_input_open: false,
            function_breakpoint_input: String::new(),
            launch_configuration_selected: 0,
            last_state_save: std::time::Instant::now(),
            last_file_watch: std::time::Instant::now(),
            ctrl_k_at: None,
            tab_mru: Vec::new(),
            ctrl_tab_switcher: false,
            ctrl_tab_selected: 0,
            git_commit_message: String::new(),
            new_branch_name: String::new(),
            branch_menu_open: false,
            debug_console_input: String::new(),
            git_status_dirty: true,
            blame: status::Blame::default(),
            chat_input: String::new(),
            chat_messages: Vec::new(),
            terminal_cwd,
            terminal_commands: Vec::new(),
            terminal_prompt_row: 0,
            terminal_command_col: 0,
            terminal_recent: Vec::new(),
            terminal_recent_open: false,
            terminal_recent_selected: 0,
            terminal_child: None,
            terminal_master: None,
            terminal_stdin: None,
            terminal_rx: None,
            terminal_parser: std::sync::Arc::new(std::sync::Mutex::new(vt100::Parser::new(24, 100, 1000))),
            terminal_focused: false,
            debug_active: false,
            debug_client: None,
            dap_client: None,
            dap_launch_arguments: None,
            dap_launch_is_attach: false,
            dap_thread_id: None,
            dap_frame_id: None,
            dap_breakpoint_requests: HashSet::new(),
            dap_configuration_done: false,
            debug_start_rx: None,
            debug_stopped: false,
            debug_location: None,
            debug_function: String::new(),
            debug_frames: Vec::new(),
            debug_variables: Vec::new(),
            debug_var_refs: HashMap::new(),
            debug_expanded_vars: HashSet::new(),
            debug_var_children: HashMap::new(),
            debug_var_child_requests: HashMap::new(),
            debug_stack_request: None,
            debug_variables_request: None,
            debug_eval_requests: HashMap::new(),
            debug_watch_requests: HashMap::new(),
            debug_hover_requests: HashMap::new(),
            debug_hover_values: HashMap::new(),
            watch_expressions: Vec::new(),
            watch_values: HashMap::new(),
            watch_input_open: false,
            watch_input: String::new(),
            run_section_expanded: HashMap::new(),
            terminal_size: (24, 100),
            terminal_scrollback: 0,
            terminal_selection: None,
            terminal_menu: None,
            terminal_find_visible: false,
            terminal_find_query: String::new(),
            terminal_find_focus: false,
            terminal_find_match: 0,
            terminal_mouse_left_down: false,
            terminal_mouse_right_down: false,
            terminal_mouse_last_cell: None,
            terminal_sessions: Vec::new(),
            terminal_shell: default_terminal_shell(),
            terminal_profile_menu_open: false,
            terminal_explicitly_closed: false,
            terminal_split: false,
            active_terminal: 0,
            status_save_flash: 0.0,
            last_edit_at: None,
            new_file_name: String::new(),
            creating_file: false,
            task_picker_selected: 0,

            creating_folder: false,
            explorer_menu: None,
            editor_menu: None,
            breadcrumb_file_menu: None,
            peek_definition: None,
            color_picker: None,
            tab_menu: None,
            group_locked: [false;2],




            explorer_clipboard: None,
            folder_dialog_open: false,
            about_open: false,
            folder_path_input: String::new(),
            pending_workspace: None,

            renaming_path: None,
            explorer: explorer::Explorer::default(),
            outline_expanded: false,
            timeline_expanded: false,
            timeline_cache: Vec::new(),
            sidebar_width: SIDEBAR_W,
            chat_width: CHAT_W,
            panel_height: 190.0,
            editor_content_height: 0.,
            right_tab_mru: Vec::new(),
            groups_swapped: false,
            editor_split: false,
            focused_editor_group: 0,
            right_tabs: Vec::new(),
            right_active_tab: 0,
            right_editor_scroll: 0.0,
            right_editor_scroll_target: None,
            logo_texture: None,
            watermark_texture: None,
            settings_query: String::new(),
            settings_scroll: 0.0,
            keybinding_scroll: 0.0,
            keybinding_query: String::new(),
            keybinding_edit: None,
            keybinding_capture: String::new(),
            minimap_enabled: true,
            inlay_hints_enabled: true,
            line_numbers_enabled: true,
            auto_save: false,
            auto_save_mode: "off".to_string(),
            settings_auto_save_menu_open: false,
            auto_save_delay: 1000,
            editor_focused_before: false,
            window_focused_before: false,
            format_on_save: false,
            tab_size: 4,
            insert_spaces: true,
            render_whitespace: false,
            word_wrap: false,
            zoom_level: 0,
            update_state: updater::spawn(),
            lsp: None,
            lsp_language: None,
            lsp_suspended: HashMap::new(),
            lsp_suspended_messages: HashMap::new(),
            lsp_pending_messages: Vec::new(),
            lsp_failed_languages: HashSet::new(),
            lsp_startup: None,
            lsp_startup_language: None,
            lsp_versions: HashMap::new(),
            lsp_completion_request: None,
            lsp_last_completion: None,
            lsp_completions: Vec::new(),
            lsp_completion_edits: HashMap::new(),
            lsp_completion_additional_edits: HashMap::new(),
            lsp_completion_ranges: HashMap::new(),
            lsp_completion_items: HashMap::new(),
            lsp_completion_resolve_request: None,
            lsp_completion_resolved: HashSet::new(),
            lsp_completion_docs: HashMap::new(),
            lsp_completion_details: HashMap::new(),
            lsp_diagnostics: HashMap::new(),
            task_diagnostics: HashMap::new(),
            lsp_hover_request: None,
            lsp_hover_last: None,
            lsp_hover_text: None,
            pending_lsp_hover: None,
            keyboard_hover_until: None,
            lsp_definition_request: None,
            lsp_signature_request: None,
            lsp_signature_last: None,
            lsp_signature_text: None,
            lsp_references_request: None,
            peek_references: None,
            peek_references_pending: false,
            reference_query: String::new(),
            problems_filter: String::new(),
            problems_collapsed: HashSet::new(),
            problems_scroll: 0.0,
            marker_nav_open: false,
            marker_nav_index: 0,
            extensions_collapsed: HashSet::new(),
            output_channel: 0,
            output_scroll: 0.0,
            diff_inline: false,
            diff_hide_unchanged: false,
            snippet_tab_stops: Vec::new(),
            snippet_tab_index: 0,
            ghost_text: None,
            hierarchy_open: false,
            hierarchy_kind: "call".into(),
            hierarchy_symbol: String::new(),
            hierarchy_outgoing: false,
            hierarchy_items: Vec::new(),
            test_items: Vec::new(),
            test_filter: String::new(),
            test_scroll: 0.0,
            tests_discovered: false,
            notebook_scroll: 0.0,
            extension_detail_tab: 0,
            active_extension_detail: None,
            disabled_extensions: HashSet::new(),
            git_branch_picker_open: false,
            git_branch_query: String::new(),
            git_branches: Vec::new(),
            debug_toolbar_offset: Vec2::ZERO,
            copilot_config: crate::copilot::CopilotConfig::load(config_dir()),
            copilot_settings_open: false,
            copilot_device_code: None,
            copilot_auth_rx: None,
            copilot_chat_rx: None,
            copilot_thinking: false,
            chat: chat::Chat::default(),
            welcome_start: None,
            sync_state: crate::sync::SyncState::load(config_dir()),
            accounts_menu_open: false,
            remote_menu_open: false,
            ssh_hosts: Vec::new(),
            inline_chat_open: false,
            inline_chat_input: String::new(),
            inline_chat_rx: None,
            inline_chat_busy: false,
            active_profile: "Default".into(),
            profiles: vec!["Default".into()],
            profile_picker_open: false,
            profile_new_name: String::new(),
            workspace_folders: Vec::new(),
            discovered_ports: Vec::new(),
            manual_ports: Vec::new(),
            port_input: String::new(),
            ports_scanned: false,
            merge_editor_open: false,
            terminal_profile_menu: false,
            screencast_mode: false,
            screencast_last_key: String::new(),
            screencast_until: 0.0,
            screencast_click_pos: None,
            bookmarks: HashMap::new(),
            review_comments: HashMap::new(),
            comment_editor_open: None,
            comment_draft: String::new(),
            scroll_locked: false,
            string_settings: HashMap::new(),
            settings_category: "Commonly Used".into(),
            settings_scope_workspace: false,
            settings_open_dropdown: None,
            mcp_manager: crate::mcp::McpManager::new(),
            editor_split_horizontal: false,
            editor_split_ratio: 0.5,
            rename_symbol_open: false,
            editor_cursor_pos: None,
            rename_symbol_name: String::new(),
            rename_symbol_origin: None,
            rename_symbol_original: String::new(),
            lsp_rename_request: None,
            lsp_format_request: None,
            lsp_code_action_request: None,
            lsp_code_action_last: None,
            lsp_code_actions: Vec::new(),
            lsp_inlay_request: None,
            lsp_inlay_last: None,
            lsp_inlay_hints: HashMap::new(),
            lsp_semantic_request: None,
            lsp_semantic_requested: HashMap::new(),
            lsp_semantic_tokens: HashMap::new(),
            lsp_folding_ranges: HashMap::new(),
            lsp_document_highlights: HashMap::new(),
            lsp_document_highlight_request: None,
            lsp_document_highlight_last: None,
            lsp_folding_request: None,
            lsp_folding_requested: HashMap::new(),
            lsp_symbols_request: None,
            lsp_symbols_requested: HashMap::new(),
            lsp_symbols: HashMap::new(),
            lsp_workspace_symbol_request: None,
            lsp_workspace_symbol_query: String::new(),
            lsp_workspace_symbols: Vec::new(),
            code_action_open: false,
            pending_lsp_signature: None,
            pending_go_definition: false,
            completion_open: false,
            completion_selected: 0,
            completion_explicit: false,
            select_all_pending: false,
            select_word_pending: false,
            select_all_occurrences_pending: false,
            select_next_occurrence_pending: false,
            smart_home_pending: false,
            smart_home_target: 0,
            clipboard_line_mode: false,
            select_line_pending: false,
            select_line_target: None,
            expand_selection_pending: false,
            shrink_selection_pending: false,
            lsp_selection_request: None,
            lsp_selection_ranges: Vec::new(),
            lsp_selection_apply: None,
        };
        // Trust belongs to the workspace state. Read it before loading any
        // workspace options, starting extensions or launching a language server.
        app.load_workspace_state();
        app.load_user_settings();
        if app.string_settings.contains_key("files.exclude") || app.string_settings.contains_key("explorer.sortOrder"){
            app.refresh_files();
        }
        let ext_dir = config_dir().map(|d| d.join("extensions"));
        crate::textmate::load_workspace_grammars(&app.workspace, ext_dir.as_deref());
        app.remember_workspace();
        app.activate_workspace_services();
        let startup = app.str_setting("workbench.startupEditor","welcomePage");
        if startup=="readme" && (app.tabs.is_empty() || app.tabs.iter().all(|t|t.welcome && !t.pinned)) {
            if let Some(readme) = ["README.md","README","readme.md","README.txt"].into_iter()
                .map(|name|app.workspace.join(name)).find(|path|path.is_file()) {
                app.tabs.clear();
                app.open_file(readme);
            }
        }
        if startup != "welcomePage" {
            for (tabs, active) in [(&mut app.tabs,&mut app.active_tab),(&mut app.right_tabs,&mut app.right_active_tab)] {
                let current=tabs.get(*active).map(|t|t.view_id);
                tabs.retain(|tab| !tab.welcome || tab.pinned);
                *active=tabs.iter().position(|t|Some(t.view_id)==current).unwrap_or(0);
            }
            if app.right_tabs.is_empty() {app.editor_split=false;app.focused_editor_group=0;}
        }
        app
    }

    fn activate_workspace_services(&mut self) {
        if !self.workspace_trusted {return;}
        self.extension_host.set_workspace(self.workspace.clone());
        for info in self.extension_host.infos.clone() {
            let enabled = self.extension_installed.get(&info.id).copied().unwrap_or(true);
            if enabled && (info.activation_events.is_empty() || info.activation_events.iter().any(|event| event == "*" || event == "onStartupFinished")) {
                self.extension_host.start(&info);
            }
        }
        let active=if self.focused_editor_group==1 {self.right_tabs.get(self.right_active_tab)}else{self.tabs.get(self.active_tab)};
        if let Some(path)=active.and_then(|tab|tab.path.clone()) { self.activate_language_extensions(&path); }
    }

    fn settings_file() -> Option<PathBuf> {
        config_dir().map(|path| path.join("settings.json"))
    }

    fn str_setting(&self, id: &str, default: &str) -> String {
        self.string_settings.get(id).cloned().unwrap_or_else(|| default.to_string())
    }

    fn num_setting(&self, id: &str, default: f32) -> f32 {
        self.string_settings.get(id).and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(default)
    }

    fn open_user_keybindings_json(&mut self) {
        let Some(file) = keybinding_file() else { return; };
        if let Some(parent) = file.parent() { let _ = fs::create_dir_all(parent); }
        if !file.exists() { let _ = fs::write(&file, "[]\n"); }
        self.open_file(file);
    }

    fn state_file(&self) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
        #[cfg(windows)]
        let state_home = std::env::var_os("LOCALAPPDATA").or_else(||std::env::var_os("APPDATA")).map(PathBuf::from)?;
        #[cfg(not(windows))]
        let state_home = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.workspace.to_string_lossy().hash(&mut hasher);
        Some(state_home.join("rust-code").join(format!("{}.json", hasher.finish())))
    }

    fn load_workspace_state(&mut self) {
        let Some(file) = self.state_file() else { return; };
        let Ok(text) = fs::read_to_string(file) else { return; };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return; };
        self.sidebar_visible = value.get("sidebarVisible").and_then(serde_json::Value::as_bool).unwrap_or(self.sidebar_visible);
        self.chat_visible = value.get("chatVisible").and_then(serde_json::Value::as_bool).unwrap_or(self.chat_visible);
        self.panel_visible = value.get("panelVisible").and_then(serde_json::Value::as_bool).unwrap_or(self.panel_visible);
        self.sidebar_width = value.get("sidebarWidth").and_then(serde_json::Value::as_f64).unwrap_or(self.sidebar_width as f64) as f32;
        self.chat_width = value.get("chatWidth").and_then(serde_json::Value::as_f64).unwrap_or(self.chat_width as f64) as f32;
        if (self.chat_width - 290.0).abs() < f32::EPSILON { self.chat_width = CHAT_W; }
        self.panel_height = value.get("panelHeight").and_then(serde_json::Value::as_f64).unwrap_or(self.panel_height as f64) as f32;
        self.workspace_trusted = value.get("workspaceTrusted").and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.launch_configuration_selected = value.get("launchConfigurationSelected").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
        self.activity = match value.get("activity").and_then(serde_json::Value::as_str).unwrap_or("explorer") {
            "search" => Activity::Search,
            "source-control" => Activity::SourceControl,
            "run" => Activity::Run,
            "extensions" => Activity::Extensions,
            "testing" => Activity::Testing,
            _ => Activity::Explorer,
        };
        if let Some(recent) = value.get("recentFiles").and_then(serde_json::Value::as_array) {
            self.recent_files = recent.iter().filter_map(serde_json::Value::as_str).map(PathBuf::from).filter(|path| path.is_file()).take(20).collect();
        }
        if let Some((tabs,active)) = session::load_group(&value, false) {
            self.tabs = tabs;
            self.active_tab = active;
        }
        if let Some(paths) = value.get("expanded").and_then(serde_json::Value::as_array) {
            self.expanded = paths.iter().filter_map(serde_json::Value::as_str).map(PathBuf::from)
                .filter(|p| p.starts_with(&self.workspace) && p.is_dir()).collect();
        }
        self.info_visible = value.get("infoVisible").and_then(serde_json::Value::as_bool).unwrap_or(true);
        self.recent_commands = value.get("recentCommands").and_then(serde_json::Value::as_array)
            .into_iter().flatten().filter_map(serde_json::Value::as_str).take(10).map(String::from).collect();
        self.editor_split_horizontal = value.get("editorSplitHorizontal").and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.editor_split_ratio = value.get("editorSplitRatio").and_then(serde_json::Value::as_f64).unwrap_or(0.5).clamp(0.15, 0.85) as f32;
        self.centered_layout = value.get("centeredLayout").and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.editor_split = value.get("editorSplit").and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.focused_editor_group = value.get("focusedEditorGroup").and_then(serde_json::Value::as_u64).unwrap_or(0).min(1) as usize;
        if self.editor_split {
            if let Some((tabs,active)) = session::load_group(&value, true) {
                self.right_tabs = tabs;
                self.right_active_tab = active;
            }
            if self.right_tabs.is_empty() {
                self.editor_split = false;
                self.focused_editor_group = 0;
            }
        } else {
            self.focused_editor_group = 0;
        }
        self.untitled_count = self.tabs.iter().chain(&self.right_tabs)
            .filter_map(|t| t.title.strip_prefix("Untitled-")?.parse::<usize>().ok()).max().unwrap_or(0);
        let current = if self.focused_editor_group == 1 { self.right_tabs.get(self.right_active_tab) } else { self.tabs.get(self.active_tab) };
        self.editor_cursor_restore = current.is_some();
        self.editor_focus_request = current.is_some_and(|t| !t.welcome && !t.settings_ui && !t.keybindings_ui);
        if let Some(items) = value.get("functionBreakpoints").and_then(serde_json::Value::as_array) {
            self.function_breakpoints = items.iter().filter_map(serde_json::Value::as_str).map(str::to_string).filter(|name| !name.is_empty()).collect();
        }
        if let Some(items) = value.get("breakpoints").and_then(serde_json::Value::as_array) {
            for item in items {
                let Some(path) = item.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from) else { continue; };
                let lines = item.get("lines").and_then(serde_json::Value::as_array).into_iter().flatten()
                    .filter_map(serde_json::Value::as_u64).map(|line| line as usize).collect::<HashSet<_>>();
                if !lines.is_empty() { self.breakpoints.insert(path, lines); }
            }
        }
        if let Some(items) = value.get("disabledBreakpoints").and_then(serde_json::Value::as_array) {
            for item in items {
                let Some(path) = item.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from) else { continue; };
                let lines = item.get("lines").and_then(serde_json::Value::as_array).into_iter().flatten()
                    .filter_map(serde_json::Value::as_u64).map(|line| line as usize).collect::<HashSet<_>>();
                if !lines.is_empty() { self.disabled_breakpoints.insert(path, lines); }
            }
        }
        if let Some(items) = value.get("breakpointConditions").and_then(serde_json::Value::as_array) {
            for item in items {
                let Some(path) = item.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from) else { continue; };
                let Some(line) = item.get("line").and_then(serde_json::Value::as_u64).map(|line| line as usize) else { continue; };
                let Some(condition) = item.get("condition").and_then(serde_json::Value::as_str) else { continue; };
                if !condition.is_empty() { self.breakpoint_conditions.entry(path).or_default().insert(line, condition.to_string()); }
            }
        }
    }

    fn save_workspace_state(&mut self) {
        let Some(file) = self.state_file() else { return; };
        if let Some(parent) = file.parent() { let _ = fs::create_dir_all(parent); }
        let (files,active_file) = session::save_group(&self.tabs,self.active_tab);
        let (right_files,right_active) = session::save_group(&self.right_tabs,self.right_active_tab);
        let activity = match self.activity {
            Activity::Explorer => "explorer",
            Activity::Search => "search",
            Activity::SourceControl => "source-control",
            Activity::Run => "run",
            Activity::Extensions => "extensions",
            Activity::Testing => "testing",
        };
        let serialize_breakpoints = |breakpoints: &HashMap<PathBuf, HashSet<usize>>| breakpoints.iter().map(|(path, lines)| {
            let mut lines: Vec<_> = lines.iter().copied().collect();
            lines.sort_unstable();
            serde_json::json!({"path": path.to_string_lossy(), "lines": lines})
        }).collect::<Vec<_>>();
        let breakpoints = serialize_breakpoints(&self.breakpoints);
        let disabled_breakpoints = serialize_breakpoints(&self.disabled_breakpoints);
        let breakpoint_conditions = self.breakpoint_conditions.iter().flat_map(|(path, conditions)| {
            conditions.iter().map(|(line, condition)| serde_json::json!({"path": path.to_string_lossy(), "line": line, "condition": condition})).collect::<Vec<_>>()
        }).collect::<Vec<_>>();
        let value = serde_json::json!({
            "version": 2,
            "recentCommands": self.recent_commands,
            "expanded": self.expanded,
            "infoVisible": self.info_visible,
            "sidebarVisible": self.sidebar_visible,
            "chatVisible": self.chat_visible,
            "panelVisible": self.panel_visible,
            "sidebarWidth": self.sidebar_width,
            "chatWidth": self.chat_width,
            "panelHeight": self.panel_height,
            "activity": activity,
            "files": files,
            "recentFiles": self.recent_files.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
            "activeFile": active_file,
            "editorSplit": self.editor_split,
            "editorSplitHorizontal": self.editor_split_horizontal,
            "editorSplitRatio": self.editor_split_ratio,
            "centeredLayout": self.centered_layout,
            "rightFiles": right_files,
            "rightActiveFile": right_active,
            "focusedEditorGroup": self.focused_editor_group,
            "welcomeVisible": self.tabs.iter().any(|tab| tab.welcome),
            "workspaceTrusted": self.workspace_trusted,
            "launchConfigurationSelected": self.launch_configuration_selected,
            "breakpoints": breakpoints,
            "disabledBreakpoints": disabled_breakpoints,
            "breakpointConditions": breakpoint_conditions,
            "functionBreakpoints": self.function_breakpoints,
        });
        if let Ok(data) = serde_json::to_vec_pretty(&value) { let _ = crate::storage::write_private(&file, &data); }
    }

    fn swap_editor_groups(&mut self) {
        self.groups_swapped = !self.groups_swapped;
        std::mem::swap(&mut self.tab_mru, &mut self.right_tab_mru);
        std::mem::swap(&mut self.tabs, &mut self.right_tabs);
        std::mem::swap(&mut self.active_tab, &mut self.right_active_tab);
        std::mem::swap(&mut self.editor_scroll, &mut self.right_editor_scroll);
        std::mem::swap(&mut self.editor_scroll_target, &mut self.right_editor_scroll_target);
    }

    fn record_tab_mru(&mut self) {
        self.tab_mru.retain(|index| *index != self.active_tab);
        self.tab_mru.insert(0, self.active_tab);

    }

    fn ctrl_tab_advance(&mut self, backward: bool) {
        if self.tabs.len() < 2 { return; }
        if !self.ctrl_tab_switcher {
            self.ctrl_tab_switcher = true;
            self.tab_mru.retain(|index| *index < self.tabs.len());
            self.record_tab_mru();
            for index in 0..self.tabs.len() {
                if !self.tab_mru.contains(&index) { self.tab_mru.push(index); }
            }
            self.ctrl_tab_selected = if backward { self.tab_mru.len()-1 } else { 1 };
        } else {
            let len = self.tab_mru.len().min(self.tabs.len());
            if len == 0 { return; }
            self.ctrl_tab_selected = if backward {
                (self.ctrl_tab_selected + len - 1) % len
            } else {
                (self.ctrl_tab_selected + 1) % len
            };
        }
    }

    fn refresh_files(&mut self) {
        let ex_str = self.str_setting("files.exclude", ".git, target, node_modules");
        let excludes: Vec<&str> = ex_str.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let sort_order = self.str_setting("explorer.sortOrder", "default");
        self.tree = FileNode::read_with_options(&self.workspace, &excludes, &sort_order);
        self.git_status_dirty = true;
    }

    fn open_settings(&mut self) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.settings_ui) {
            self.active_tab = index;
        } else {
            self.tabs.push(EditorTab::settings());
            self.active_tab = self.tabs.len() - 1;
        }
    }

    fn open_keybindings(&mut self) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.keybindings_ui) {
            self.active_tab = index;
        } else {
            self.tabs.push(EditorTab::keybindings());
            self.active_tab = self.tabs.len() - 1;
        }
    }

    fn record_navigation(&mut self) {
        if self.navigating_history { return; }
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(path) = tab.path.clone() else { return; };
        let entry = (path, tab.cursor_line, tab.cursor_col);
        if self.navigation_index >= 0 && self.navigation_history.get(self.navigation_index as usize) == Some(&entry) { return; }
        if self.navigation_index + 1 < self.navigation_history.len() as isize {
            self.navigation_history.truncate((self.navigation_index + 1).max(0) as usize);
        }
        self.navigation_history.push(entry);
        self.navigation_index = self.navigation_history.len() as isize - 1;
    }

    fn navigate_history(&mut self, direction: isize) {
        self.record_navigation();
        let target_index = self.navigation_index + direction;
        if target_index < 0 || target_index >= self.navigation_history.len() as isize { return; }
        let Some((path, line, col)) = self.navigation_history.get(target_index as usize).cloned() else { return; };
        self.navigating_history = true;
        self.open_file(path);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.cursor_line = line;
            tab.cursor_col = col;
        }
        self.editor_scroll_target = Some((line as f32 * editor_line_height() - 95.0).max(0.0));
        self.navigating_history = false;
        self.navigation_index = target_index;
    }

    fn apply_extension_edit(&mut self, extension: &str, value: &serde_json::Value) {
        let id = value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let mut success = false;
        if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|tab| !tab.read_only && !tab.welcome && !tab.settings_ui && !tab.keybindings_ui) {
            let original = tab.content.clone();
            let mut edits = Vec::new();
            for operation in value.get("operations").and_then(serde_json::Value::as_array).into_iter().flatten() {
                let replacement = operation.get("value").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                let range = if operation.get("kind").and_then(serde_json::Value::as_str) == Some("insert") {
                    operation.get("position").and_then(json_position).map(|(line, character)| {
                        let byte = byte_index_at_utf16(&original, line, character);
                        (byte, byte)
                    })
                } else {
                    operation.get("range").and_then(|range| {
                        let (start_line, start_character) = json_position(range.get("start")?)?;
                        let (end_line, end_character) = json_position(range.get("end")?)?;
                        Some((byte_index_at_utf16(&original, start_line, start_character), byte_index_at_utf16(&original, end_line, end_character)))
                    })
                };
                if let Some((start, end)) = range.filter(|(start, end)| start <= end && *end <= original.len()) {
                    edits.push((start, end, replacement));
                }
            }
            edits.sort_by(|a, b| b.0.cmp(&a.0));
            for (start, end, replacement) in edits {
                tab.content.replace_range(start..end, &replacement);
            }
            success = true;
        }
        self.extension_host.send_to(extension, &serde_json::json!({"type":"editResult","id":id,"success":success}));
    }

    fn apply_extension_workspace_edit(&mut self, value: &serde_json::Value) {
        let mut touched = false;
        for entry in value.get("entries").and_then(serde_json::Value::as_array).into_iter().flatten() {
            let file = entry.get("file").and_then(serde_json::Value::as_str).unwrap_or_default();
            if file.is_empty() { continue; }
            let path = PathBuf::from(file);
            let path = if path.is_absolute() { path } else { self.workspace.join(path) };
            let tab_index = self.tabs.iter().position(|tab| tab.path.as_ref() == Some(&path));
            let mut text = tab_index.and_then(|index| self.tabs.get(index).map(|tab| tab.content.clone()))
                .or_else(|| fs::read_to_string(&path).ok())
                .unwrap_or_default();
            let original = text.clone();
            let mut edits = Vec::new();
            for operation in entry.get("operations").and_then(serde_json::Value::as_array).into_iter().flatten() {
                let replacement = operation.get("value").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                let range = if operation.get("kind").and_then(serde_json::Value::as_str) == Some("insert") {
                    operation.get("position").and_then(json_position).map(|(line, character)| {
                        let byte = byte_index_at_utf16(&original, line, character);
                        (byte, byte)
                    })
                } else {
                    operation.get("range").and_then(|range| {
                        let (start_line, start_character) = json_position(range.get("start")?)?;
                        let (end_line, end_character) = json_position(range.get("end")?)?;
                        Some((byte_index_at_utf16(&original, start_line, start_character), byte_index_at_utf16(&original, end_line, end_character)))
                    })
                };
                if let Some((start, end)) = range.filter(|(start, end)| start <= end && *end <= original.len()) {
                    edits.push((start, end, replacement));
                }
            }
            edits.sort_by(|a, b| b.0.cmp(&a.0));
            for (start, end, replacement) in edits { text.replace_range(start..end, &replacement); }
            if let Some(index) = tab_index {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.content = text;
                    touched = true;
                }
            } else if fs::write(&path, text).is_ok() {
                touched = true;
            }
        }
        if touched {
            self.extension_editor_state = None;
            self.refresh_files();
        }
    }

    fn sync_extension_editor_state(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(path) = tab.path.clone() else { return; };
        if tab.content.len() > 2 * 1024 * 1024 { return; }
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        tab.content.hash(&mut hasher);
        tab.cursor_line.hash(&mut hasher);
        tab.cursor_col.hash(&mut hasher);
        self.editor_selection_start.hash(&mut hasher);
        self.editor_selection_end.hash(&mut hasher);
        self.editor_selection_len.hash(&mut hasher);
        let hash = hasher.finish();
        if self.extension_editor_state.as_ref() == Some(&(path.clone(), hash)) { return; }
        self.extension_editor_state = Some((path.clone(), hash));
        let language = path_lsp_language(&path).unwrap_or("plaintext");
        let selection_start = self.editor_selection_start.min(self.editor_selection_end);
        let selection_end = self.editor_selection_start.max(self.editor_selection_end);
        let (selection_start_line, selection_start_character) = line_utf16_col_at_char(&tab.content, selection_start);
        let (selection_end_line, selection_end_character) = line_utf16_col_at_char(&tab.content, selection_end);
        self.extension_host.broadcast(&serde_json::json!({
            "type": "activeEditor",
            "file": path.to_string_lossy(),
            "text": tab.content,
            "line": tab.cursor_line,
            "character": tab.cursor_col,
            "selectionStartLine": selection_start_line,
            "selectionStartCharacter": selection_start_character,
            "selectionEndLine": selection_end_line,
            "selectionEndCharacter": selection_end_character,
            "selectionEmpty": self.editor_selection_len == 0,
            "language": language
        }));
    }

    fn request_extension_tree_children(&mut self, extension: &str, view_id: &str, parent: u64) {
        let key = (extension.to_string(), view_id.to_string(), parent);
        if self.extension_tree_children.contains_key(&key) || self.extension_tree_pending.values().any(|value| value == &key) { return; }
        self.extension_completion_sequence += 1;
        let request_id = self.extension_completion_sequence;
        self.extension_tree_pending.insert(request_id, key);
        self.extension_host.send_to(extension, &serde_json::json!({
            "type":"treeChildrenRequest",
            "requestId":request_id,
            "viewId":view_id,
            "nodeId":parent
        }));
    }

    fn activate_extension_tree_view(&mut self, info: &crate::exthost::ExtensionInfo, _view_id: &str) {
        if self.workspace_trusted && self.extension_installed.get(&info.id)!=Some(&false) {
            self.extension_host.start(info);
        }
    }

    fn request_extension_rename(&mut self, path: &Path, line: usize, character: usize, new_name: &str) -> bool {
        let language = path_lsp_language(path).unwrap_or("plaintext").to_string();
        let providers: Vec<(String, u64)> = self.extension_rename_providers.iter()
            .filter(|(_, _, languages)| languages.iter().any(|item| item == "*" || item == &language))
            .map(|(extension, provider, _)| (extension.clone(), *provider))
            .collect();
        if providers.is_empty() { return false; }
        let Some(text) = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path.to_path_buf())).map(|tab| tab.content.clone()) else { return false; };
        self.extension_completion_sequence += 1;
        let request_id = self.extension_completion_sequence;
        self.extension_rename_request = Some(request_id);
        for (extension, provider_id) in providers {
            self.extension_host.send_to(&extension, &serde_json::json!({
                "type":"renameRequest",
                "requestId":request_id,
                "providerId":provider_id,
                "file":path.to_string_lossy(),
                "language":language,
                "text":text,
                "line":line,
                "character":character,
                "newName":new_name
            }));
        }
        true
    }

    fn request_extension_references(&mut self, path: &Path, line: usize, character: usize) -> bool {
        let language = path_lsp_language(path).unwrap_or("plaintext").to_string();
        let providers: Vec<(String, u64)> = self.extension_reference_providers.iter()
            .filter(|(_, _, languages)| languages.iter().any(|item| item == "*" || item == &language))
            .map(|(extension, provider, _)| (extension.clone(), *provider))
            .collect();
        if providers.is_empty() { return false; }
        let Some(text) = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path.to_path_buf())).map(|tab| tab.content.clone()) else { return false; };
        self.extension_completion_sequence += 1;
        let request_id = self.extension_completion_sequence;
        self.extension_reference_request = Some(request_id);
        for (extension, provider_id) in providers {
            self.extension_host.send_to(&extension, &serde_json::json!({
                "type":"referencesRequest",
                "requestId":request_id,
                "providerId":provider_id,
                "file":path.to_string_lossy(),
                "language":language,
                "text":text,
                "line":line,
                "character":character,
                "includeDeclaration":true
            }));
        }
        true
    }

    fn request_extension_definition(&mut self, path: &Path, line: usize, character: usize) -> bool {
        let language = path_lsp_language(path).unwrap_or("plaintext").to_string();
        let providers: Vec<(String, u64)> = self.extension_definition_providers.iter()
            .filter(|(_, _, languages)| languages.iter().any(|item| item == "*" || item == &language))
            .map(|(extension, provider, _)| (extension.clone(), *provider))
            .collect();
        if providers.is_empty() { return false; }
        let Some(text) = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path.to_path_buf())).map(|tab| tab.content.clone()) else { return false; };
        self.extension_completion_sequence += 1;
        let request_id = self.extension_completion_sequence;
        self.extension_definition_request = Some(request_id);
        for (extension, provider_id) in providers {
            self.extension_host.send_to(&extension, &serde_json::json!({
                "type":"definitionRequest",
                "requestId":request_id,
                "providerId":provider_id,
                "file":path.to_string_lossy(),
                "language":language,
                "text":text,
                "line":line,
                "character":character
            }));
        }
        true
    }

    fn request_extension_document_symbols(&mut self, path: &Path) {
        let Some(tab) = self.tabs.get(self.active_tab).filter(|tab| tab.path.as_ref() == Some(&path.to_path_buf())) else { return; };
        let language = path_lsp_language(path).unwrap_or("plaintext").to_string();
        let providers: Vec<(String, u64)> = self.extension_document_symbol_providers.iter()
            .filter(|(_, _, languages)| languages.iter().any(|item| item == "*" || item == &language))
            .map(|(extension, provider, _)| (extension.clone(), *provider))
            .collect();
        if providers.is_empty() || self.extension_document_symbol_request.is_some() { return; }
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        tab.content.hash(&mut hasher);
        let hash = hasher.finish();
        if self.extension_document_symbol_requested.get(path) == Some(&hash) { return; }
        self.extension_completion_sequence += 1;
        let request_id = self.extension_completion_sequence;
        self.extension_document_symbol_request = Some((request_id, path.to_path_buf()));
        for (extension, provider_id) in providers {
            self.extension_host.send_to(&extension, &serde_json::json!({
                "type":"documentSymbolRequest",
                "requestId":request_id,
                "providerId":provider_id,
                "file":path.to_string_lossy(),
                "language":language,
                "text":tab.content
            }));
        }
    }

    fn activate_language_extensions(&mut self, path: &Path) {
        if !self.workspace_trusted {return;}
        let lower = path.file_name().map(|name| name.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let mut languages = Vec::new();
        if lower.ends_with(".rs") { languages.push("rust"); }
        if lower.ends_with(".js") || lower.ends_with(".jsx") || lower.ends_with(".mjs") || lower.ends_with(".cjs") { languages.push("javascript"); }
        if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") { languages.push("typescript"); }
        if lower.ends_with(".tsx") { languages.push("typescriptreact"); }
        if lower.ends_with(".jsx") { languages.push("javascriptreact"); }
        if lower.ends_with(".py") || lower.ends_with(".pyi") { languages.push("python"); }
        if lower.ends_with(".html") || lower.ends_with(".htm") { languages.push("html"); }
        if lower.ends_with(".css") { languages.push("css"); }
        if lower.ends_with(".scss") { languages.push("scss"); }
        if lower.ends_with(".less") { languages.push("less"); }
        if lower.ends_with(".json") || lower.ends_with(".jsonc") { languages.push("json"); }
        if lower.ends_with(".md") || lower.ends_with(".markdown") { languages.push("markdown"); }
        if languages.is_empty() { return; }
        for info in self.extension_host.infos.clone() {
            if !self.extension_installed.get(&info.id).copied().unwrap_or(true) { continue; }
            let activate = info.activation_events.iter().any(|event| {
                event == "onLanguage:*" || event.strip_prefix("onLanguage:").is_some_and(|language| languages.contains(&language))
            });
            if activate { self.extension_host.start(&info); }
        }
    }

    fn open_file(&mut self, path: PathBuf) {
        self.open_editor(path, false);
    }

    fn open_editor(&mut self, path: PathBuf, preview: bool) {
        if self.redirect_to_unlocked_group(&path) {
            let side = self.groups_swapped as usize;
            self.swap_editor_groups();
            self.focused_editor_group=1-side;
            self.open_here(path,preview);
            self.swap_editor_groups();
        } else {
            self.open_here(path, preview);
        }
    }

    fn redirect_to_unlocked_group(&self, path: &Path) -> bool {
        let side = self.groups_swapped as usize;
        self.editor_split && self.group_locked[side] && !self.group_locked[1-side]
            && !self.tabs.iter().any(|t|t.path.as_deref()==Some(path))
    }

    fn open_here(&mut self, path: PathBuf, preview: bool) {
        self.terminal_focused=false;
        self.active_extension_detail=None;
        let preview = preview && self.custom_setting("workbench.editor.enablePreview", true);
        self.activate_language_extensions(&path);
        self.record_navigation();
        self.recent_files.retain(|recent| *recent != path);
        self.recent_files.insert(0, path.clone());
        self.recent_files.truncate(20);
        self.editor_focus_request = true;
        self.editor_cursor_restore = true;
        if let Some(index) = self.tabs.iter().position(|t| t.path.as_ref() == Some(&path) && t.diff_original.is_none()) {
            self.active_tab = index;
            if !preview { self.tabs[index].preview = false; }
            self.record_tab_mru();
            return;
        }
        let mut new_tab = if let Some(other)=self.right_tabs.iter().find(|other|other.path.as_ref()==Some(&path) && other.diff_original.is_none()) {
            let mut copy=other.clone();
            copy.view_id=session::new_editor_id();
            copy.restore_position=true;
            copy.pinned=false;
            copy
        } else {
            let mut file=EditorTab::file(path);
            self.apply_file_association(&mut file);
            file
        };
        new_tab.preview = preview;
        let replace_at = self.tabs.iter().position(|t| t.replaceable() && (preview || t.welcome));
        if let Some(index) = replace_at {
            self.tabs[index] = new_tab;
            self.active_tab = index;
        } else {
            self.tabs.push(new_tab);
            self.active_tab = self.tabs.len() - 1;
        }
        self.record_tab_mru();
        self.editor_scroll = 0.0;
    }

    fn open_working_tree_diff(&mut self, path: PathBuf) {
        let relative = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().to_string();
        let original = crate::quiet_command("git").args(["show", &format!("HEAD:{relative}")]).current_dir(&self.workspace).output()
            .ok().filter(|output| output.status.success()).and_then(|output| String::from_utf8(output.stdout).ok()).unwrap_or_default();
        let current = fs::read_to_string(&path).unwrap_or_default();
        let title = format!("{} (Working Tree)", path.file_name().unwrap_or_default().to_string_lossy());
        if let Some(existing) = self.tabs.iter().position(|tab| tab.diff_original.is_some() && tab.title == title) {
            if let Some(tab) = self.tabs.get_mut(existing) {
                tab.content = current.clone();
                tab.saved = current;
                tab.diff_original = Some(original);
            }
            self.active_tab = existing;
            return;
        }
        self.untitled_count += 1;
        let mut tab = EditorTab::untitled(self.untitled_count);
        tab.title = title;
        tab.content = current.clone();
        tab.saved = current;
        tab.read_only = true;
        tab.diff_original = Some(original);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn draw_notebook_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some(content) = self.tabs.get(self.active_tab).map(|t| t.content.clone()) else { return; };
        let mut nb: serde_json::Value = serde_json::from_str(&content).unwrap_or_else(|_| serde_json::json!({
            "cells": [], "metadata": {}, "nbformat": 4, "nbformat_minor": 5
        }));

        // Top 28px Notebook Toolbar
        let tb = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 28.0));
        p.rect_filled(tb, CornerRadius::ZERO, BG());
        p.line_segment([tb.left_bottom(), tb.right_bottom()], Stroke::new(1.0, BORDER()));
        let mut mutated = false;
        let mut run_cell_idx: Option<usize> = None;
        let mut run_all = false;
        if Self::text_button(ui, Rect::from_min_size(Pos2::new(tb.left() + 10.0, tb.top() + 4.0), Vec2::new(62.0, 20.0)), "+ Code", "nb-add-code", false) {
            if let Some(arr) = nb.get_mut("cells").and_then(|c| c.as_array_mut()) {
                arr.push(serde_json::json!({"cell_type": "code", "execution_count": null, "metadata": {}, "outputs": [], "source": ["print('hello')"]}));
                mutated = true;
            }
        }
        if Self::text_button(ui, Rect::from_min_size(Pos2::new(tb.left() + 78.0, tb.top() + 4.0), Vec2::new(84.0, 20.0)), "+ Markdown", "nb-add-md", false) {
            if let Some(arr) = nb.get_mut("cells").and_then(|c| c.as_array_mut()) {
                arr.push(serde_json::json!({"cell_type": "markdown", "metadata": {}, "source": ["## New Section"]}));
                mutated = true;
            }
        }
        if Self::text_button(ui, Rect::from_min_size(Pos2::new(tb.left() + 168.0, tb.top() + 4.0), Vec2::new(66.0, 20.0)), "Run All", "nb-run-all", true) {
            run_all = true;
        }
        if Self::text_button(ui, Rect::from_min_size(Pos2::new(tb.left() + 240.0, tb.top() + 4.0), Vec2::new(88.0, 20.0)), "Clear Outputs", "nb-clear", false) {
            if let Some(arr) = nb.get_mut("cells").and_then(|c| c.as_array_mut()) {
                for cell in arr.iter_mut() {
                    if let Some(obj) = cell.as_object_mut() {
                        obj.insert("outputs".into(), serde_json::json!([]));
                        obj.insert("execution_count".into(), serde_json::Value::Null);
                    }
                }
                mutated = true;
            }
        }
        p.text(Pos2::new(tb.right() - 14.0, tb.center().y), Align2::RIGHT_CENTER, "Python 3 (ipykernel)", font(11.0), FG_DIM());

        let body = Rect::from_min_max(Pos2::new(rect.left(), tb.bottom()), rect.max);
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 && body.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default())) {
            self.notebook_scroll = (self.notebook_scroll - wheel).max(0.0);
        }
        let bp = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
        let mut y = body.top() + 14.0 - self.notebook_scroll;
        let mut delete_idx: Option<usize> = None;
        let cells_snapshot = nb.get("cells").and_then(|c| c.as_array()).cloned().unwrap_or_default();
        for (idx, cell) in cells_snapshot.iter().enumerate() {
            let ctype = cell.get("cell_type").and_then(|v| v.as_str()).unwrap_or("code");
            let src = match cell.get("source") {
                Some(serde_json::Value::Array(a)) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(""),
                Some(serde_json::Value::String(s)) => s.clone(),
                _ => String::new(),
            };
            let src_lines: Vec<&str> = if src.is_empty() { vec![""] } else { src.lines().collect() };
            let out_lines: Vec<String> = cell.get("outputs").and_then(|o| o.as_array()).map(|arr| {
                arr.iter().flat_map(|o| {
                    o.get("text").and_then(|t| t.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect::<String>())
                        .or_else(|| o.get("text").and_then(|t| t.as_str()).map(|s| s.to_string()))
                        .unwrap_or_default()
                        .lines().map(|s| s.to_string()).collect::<Vec<_>>()
                }).collect()
            }).unwrap_or_default();
            let card_h = (src_lines.len().max(1) as f32 * 18.0 + 22.0) + if out_lines.is_empty() { 0.0 } else { out_lines.len().min(8) as f32 * 16.0 + 18.0 };
            let card = Rect::from_min_size(Pos2::new(body.left() + 56.0, y), Vec2::new((body.width() - 88.0).max(200.0), card_h));
            if card.bottom() >= body.top() && card.top() <= body.bottom() {
                if ctype == "code" {
                    let exec_c = cell.get("execution_count").and_then(|v| v.as_u64()).map(|n| format!("[{n}]")).unwrap_or_else(|| "[ ]".into());
                    let play_r = Rect::from_center_size(Pos2::new(body.left() + 28.0, y + 16.0), Vec2::splat(20.0));
                    if Self::draw_icon_button_sized(ui, play_r, icons::DEBUG_CONTINUE, &format!("nb-run-{idx}"), false, 12.0) {
                        run_cell_idx = Some(idx);
                    }
                    bp.text(Pos2::new(body.left() + 28.0, y + 36.0), Align2::CENTER_CENTER, exec_c, mono(10.0), FG_DIM());
                    bp.rect_filled(card, CornerRadius::same(4), PANEL_ALT());
                    bp.rect_stroke(card, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                    let mut cy = card.top() + 10.0;
                    for line in &src_lines {
                        let job = highlight_job(line, "py");
                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                        bp.galley(Pos2::new(card.left() + 12.0, cy), galley, EDITOR_FG());
                        cy += 18.0;
                    }
                    if !out_lines.is_empty() {
                        let sep_y = card.top() + src_lines.len().max(1) as f32 * 18.0 + 18.0;
                        bp.line_segment([Pos2::new(card.left() + 8.0, sep_y), Pos2::new(card.right() - 8.0, sep_y)], Stroke::new(1.0, BORDER()));
                        let mut oy = sep_y + 8.0;
                        for oline in out_lines.iter().take(8) {
                            bp.text(Pos2::new(card.left() + 12.0, oy), Align2::LEFT_TOP, oline, mono(11.0), FG());
                            oy += 16.0;
                        }
                    }
                } else {
                    bp.rect_filled(card, CornerRadius::same(4), BG());
                    let mut cy = card.top() + 10.0;
                    for line in &src_lines {
                        let is_h = line.starts_with('#');
                        bp.text(Pos2::new(card.left() + 12.0, cy), Align2::LEFT_TOP, line.trim_start_matches('#').trim(), if is_h { bold(14.0) } else { font(12.0) }, FG());
                        cy += 18.0;
                    }
                }
                let del_r = Rect::from_center_size(Pos2::new(card.right() - 14.0, card.top() + 14.0), Vec2::splat(18.0));
                if Self::draw_icon_button_sized(ui, del_r, icons::CLOSE, &format!("nb-del-{idx}"), false, 10.5) {
                    delete_idx = Some(idx);
                }
            }
            y += card_h + 12.0;
        }
        if let Some(di) = delete_idx {
            if let Some(arr) = nb.get_mut("cells").and_then(|c| c.as_array_mut()) {
                if di < arr.len() { arr.remove(di); mutated = true; }
            }
        }
        let to_run: Vec<usize> = if run_all {
            (0..cells_snapshot.len()).collect()
        } else if let Some(ri) = run_cell_idx {
            vec![ri]
        } else { Vec::new() };
        if !to_run.is_empty() {
            if let Some(arr) = nb.get_mut("cells").and_then(|c| c.as_array_mut()) {
                for ri in to_run {
                    if let Some(cell) = arr.get_mut(ri) {
                        if cell.get("cell_type").and_then(|v| v.as_str()) != Some("code") { continue; }
                        let src = match cell.get("source") {
                            Some(serde_json::Value::Array(a)) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(""),
                            Some(serde_json::Value::String(s)) => s.clone(),
                            _ => String::new(),
                        };
                        if let Ok(o) = std::process::Command::new("python3").arg("-c").arg(&src).current_dir(&self.workspace).output() {
                            let text_out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                            let lines_json: Vec<serde_json::Value> = text_out.lines().map(|l| serde_json::json!(format!("{l}\n"))).collect();
                            if let Some(obj) = cell.as_object_mut() {
                                obj.insert("execution_count".into(), serde_json::json!(ri + 1));
                                obj.insert("outputs".into(), serde_json::json!([{"output_type": "stream", "name": "stdout", "text": lines_json}]));
                            }
                            mutated = true;
                        }
                    }
                }
            }
        }
        if mutated {
            if let Ok(pretty) = serde_json::to_string_pretty(&nb) {
                if let Some(tab_mut) = self.tabs.get_mut(self.active_tab) {
                    tab_mut.content = pretty;
                }
            }
        }
    }

    fn draw_extension_detail_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let Some((id, name, version, desc)) = self.active_extension_detail.clone() else { return; };
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let hdr = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 116.0));
        p.rect_filled(hdr, CornerRadius::ZERO, BG());
        p.line_segment([hdr.left_bottom(), hdr.right_bottom()], Stroke::new(1.0, BORDER()));
        let icon_box = Rect::from_min_size(Pos2::new(hdr.left() + 28.0, hdr.top() + 20.0), Vec2::splat(68.0));
        p.rect_filled(icon_box, CornerRadius::same(8), PANEL_ALT());
        p.text(icon_box.center(), Align2::CENTER_CENTER, icons::EXTENSIONS.to_string(), font(32.0), ACCENT());
        p.text(Pos2::new(icon_box.right() + 18.0, hdr.top() + 30.0), Align2::LEFT_CENTER, &name, bold(20.0), FG());
        p.text(Pos2::new(icon_box.right() + 18.0, hdr.top() + 52.0), Align2::LEFT_CENTER, format!("{id}   v{version}"), font(11.5), FG_DIM());
        p.text(Pos2::new(icon_box.right() + 18.0, hdr.top() + 72.0), Align2::LEFT_CENTER, &desc, font(12.0), FG());
        let close_r = Rect::from_center_size(Pos2::new(hdr.right() - 20.0, hdr.top() + 20.0), Vec2::splat(22.0));
        if Self::draw_icon_button_sized(ui, close_r, icons::CLOSE, "ext-detail-close", false, 12.0) {
            self.active_extension_detail = None;
            return;
        }
        let disabled = self.disabled_extensions.contains(&id);
        let toggle_r = Rect::from_min_size(Pos2::new(icon_box.right() + 18.0, hdr.top() + 86.0), Vec2::new(82.0, 22.0));
        if Self::text_button(ui, toggle_r, if disabled { "Enable" } else { "Disable" }, "ext-detail-toggle", true) {
            if disabled { self.disabled_extensions.remove(&id); } else { self.disabled_extensions.insert(id.clone()); }
        }
        // Tabs: Details | Feature Contributions | Changelog
        let tab_bar = Rect::from_min_size(Pos2::new(rect.left(), hdr.bottom()), Vec2::new(rect.width(), 30.0));
        p.line_segment([tab_bar.left_bottom(), tab_bar.right_bottom()], Stroke::new(1.0, BORDER()));
        let tabs = ["Details", "Feature Contributions", "Changelog"];
        let mut tx = tab_bar.left() + 28.0;
        for (i, label) in tabs.iter().enumerate() {
            let tw = label.len() as f32 * 7.2 + 20.0;
            let tr = Rect::from_min_size(Pos2::new(tx, tab_bar.top()), Vec2::new(tw, 30.0));
            let active = self.extension_detail_tab == i;
            p.text(tr.center(), Align2::CENTER_CENTER, *label, font(12.0), if active { FG() } else { FG_DIM() });
            if active {
                p.line_segment([tr.left_bottom() - Vec2::new(0.0, 1.0), tr.right_bottom() - Vec2::new(0.0, 1.0)], Stroke::new(2.0, ACCENT()));
            }
            if Self::hover_response(ui, tr, &format!("ext-detail-tab-{i}")).clicked() { self.extension_detail_tab = i; }
            tx += tw + 8.0;
        }
        let body = Rect::from_min_max(Pos2::new(rect.left() + 28.0, tab_bar.bottom() + 16.0), Pos2::new(rect.right() - 28.0, rect.bottom() - 16.0));
        let content_txt = match self.extension_detail_tab {
            0 => format!("{name} ({id})\n\n{desc}\n\nVersion: {version}\nStatus: {}", if disabled { "Disabled" } else { "Enabled" }),
            1 => format!("Contributed Commands, Views, Languages, and Settings for {id}."),
            _ => format!("## {version}\n- Installed and active in rust-code Extension Host."),
        };
        let galley = ui.fonts_mut(|f| f.layout(content_txt, font(12.5), FG(), body.width()));
        p.galley(body.min, galley, FG());
    }

    fn draw_diff_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(original) = tab.diff_original.clone() else { return; };
        let ext = tab.path.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()).unwrap_or("").to_string();
        let current = tab.content.clone();
        let ignore_trim_ws = self.custom_setting("diffEditor.ignoreTrimWhitespace", true);
        let all_rows = if ignore_trim_ws {
            let orig_trim: String = original.lines().map(str::trim).collect::<Vec<_>>().join("\n");
            let cur_trim: String = current.lines().map(str::trim).collect::<Vec<_>>().join("\n");
            diff_rows(&orig_trim, &cur_trim)
        } else {
            diff_rows(&original, &current)
        };
        let old_lines: Vec<&str> = original.lines().collect();
        let new_lines: Vec<&str> = current.lines().collect();
        let lh = editor_line_height();
        let hunk_starts_all: Vec<usize> = all_rows.iter().enumerate().filter_map(|(i, (lo, ro))| {
            let is_chg = lo.is_none() || ro.is_none();
            let prev_chg = i > 0 && (all_rows[i - 1].0.is_none() || all_rows[i - 1].1.is_none());
            if is_chg && !prev_chg { Some(i) } else { None }
        }).collect();

        // Top 26px Diff Toolbar (VS Code diffEditor actions)
        let toolbar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 26.0));
        p.rect_filled(toolbar, CornerRadius::ZERO, BG());
        p.line_segment([toolbar.left_bottom(), toolbar.right_bottom()], Stroke::new(1.0, BORDER()));
        let change_label = if hunk_starts_all.len() == 1 { "1 change".to_string() } else { format!("{} changes", hunk_starts_all.len()) };
        p.text(toolbar.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, change_label, font(11.0), FG_DIM());

        let mut jump_dir: i32 = 0;
        let inline_btn = Rect::from_min_size(Pos2::new(toolbar.right() - 296.0, toolbar.top() + 3.0), Vec2::new(88.0, 20.0));
        if Self::text_button(ui, inline_btn, if self.diff_inline { "Side by Side" } else { "Inline View" }, "diff-toggle-inline", false) {
            self.diff_inline = !self.diff_inline;
        }
        let fold_btn = Rect::from_min_size(Pos2::new(toolbar.right() - 202.0, toolbar.top() + 3.0), Vec2::new(104.0, 20.0));
        if Self::text_button(ui, fold_btn, if self.diff_hide_unchanged { "Show Unchanged" } else { "Hide Unchanged" }, "diff-toggle-unchanged", false) {
            self.diff_hide_unchanged = !self.diff_hide_unchanged;
        }
        let prev_btn = Rect::from_center_size(Pos2::new(toolbar.right() - 78.0, toolbar.center().y), Vec2::splat(20.0));
        let next_btn = Rect::from_center_size(Pos2::new(toolbar.right() - 54.0, toolbar.center().y), Vec2::splat(20.0));
        let revert_btn = Rect::from_center_size(Pos2::new(toolbar.right() - 26.0, toolbar.center().y), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, prev_btn, icons::ARROW_UP, "diff-prev-hunk", false, 11.5) { jump_dir = -1; }
        if Self::draw_icon_button_sized(ui, next_btn, icons::ARROW_DOWN, "diff-next-hunk", false, 11.5) { jump_dir = 1; }
        if Self::draw_icon_button_sized(ui, revert_btn, icons::DISCARD, "diff-revert-all", false, 11.5) {
            if let Some(tab_mut) = self.tabs.get_mut(self.active_tab) {
                tab_mut.content = original.clone();
                if let Some(path) = tab_mut.path.clone() { let _ = fs::write(&path, &original); }
            }
            self.notify("Reverted file to HEAD");
            return;
        }

        // Build visible display rows (either full or with unchanged runs > 8 collapsed)
        enum DiffItem { Row(Option<usize>, Option<usize>, usize), Collapsed(usize) }
        let mut display_rows: Vec<DiffItem> = Vec::with_capacity(all_rows.len());
        if !self.diff_hide_unchanged {
            for (i, &(lo, ro)) in all_rows.iter().enumerate() { display_rows.push(DiffItem::Row(lo, ro, i)); }
        } else {
            let mut i = 0;
            while i < all_rows.len() {
                if all_rows[i].0.is_some() && all_rows[i].1.is_some() {
                    let start = i;
                    while i < all_rows.len() && all_rows[i].0.is_some() && all_rows[i].1.is_some() { i += 1; }
                    let run = i - start;
                    if run > 8 {
                        for k in start..(start + 3) { display_rows.push(DiffItem::Row(all_rows[k].0, all_rows[k].1, k)); }
                        display_rows.push(DiffItem::Collapsed(run - 6));
                        for k in (i - 3)..i { display_rows.push(DiffItem::Row(all_rows[k].0, all_rows[k].1, k)); }
                    } else {
                        for k in start..i { display_rows.push(DiffItem::Row(all_rows[k].0, all_rows[k].1, k)); }
                    }
                } else {
                    display_rows.push(DiffItem::Row(all_rows[i].0, all_rows[i].1, i));
                    i += 1;
                }
            }
        }

        let body_rect = Rect::from_min_max(Pos2::new(rect.left(), toolbar.bottom()), rect.max);
        let ruler_w = 14.0;
        let content_rect = Rect::from_min_max(body_rect.min, Pos2::new((body_rect.right() - ruler_w).max(body_rect.left() + 100.0), body_rect.bottom()));
        let max_scroll = (display_rows.len() as f32 * lh - content_rect.height() + lh * 2.0).max(0.0);
        let wheel = ui.input(|input| input.smooth_scroll_delta.y);
        if wheel != 0.0 && body_rect.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default())) {
            self.editor_scroll = (self.editor_scroll - wheel).clamp(0.0, max_scroll);
        }
        ui.input(|input| {
            if input.key_pressed(Key::ArrowDown) { self.editor_scroll = (self.editor_scroll + lh).min(max_scroll); }
            if input.key_pressed(Key::ArrowUp) { self.editor_scroll = (self.editor_scroll - lh).max(0.0); }
            if input.key_pressed(Key::PageDown) { self.editor_scroll = (self.editor_scroll + lh * 20.0).min(max_scroll); }
            if input.key_pressed(Key::PageUp) { self.editor_scroll = (self.editor_scroll - lh * 20.0).max(0.0); }
            if input.key_pressed(Key::End) && input.modifiers.ctrl { self.editor_scroll = max_scroll; }
            if input.key_pressed(Key::Home) && input.modifiers.ctrl { self.editor_scroll = 0.0; }
            if input.key_pressed(Key::F5) && input.modifiers.alt {
                jump_dir = if input.modifiers.shift { -1 } else { 1 };
            }
        });
        if jump_dir != 0 {
            let cur_row = (self.editor_scroll / lh).floor().max(0.0) as usize;
            let disp_hunks: Vec<usize> = display_rows.iter().enumerate().filter_map(|(i, item)| {
                let is_chg = matches!(item, DiffItem::Row(None, _, _) | DiffItem::Row(_, None, _));
                let prev_chg = i > 0 && matches!(display_rows[i - 1], DiffItem::Row(None, _, _) | DiffItem::Row(_, None, _));
                if is_chg && !prev_chg { Some(i) } else { None }
            }).collect();
            if !disp_hunks.is_empty() {
                let target = if jump_dir > 0 {
                    disp_hunks.iter().copied().find(|&r| r > cur_row + 1).unwrap_or(disp_hunks[0])
                } else {
                    disp_hunks.iter().rev().copied().find(|&r| r + 1 < cur_row).unwrap_or(*disp_hunks.last().unwrap())
                };
                self.editor_scroll = ((target as f32 * lh) - lh * 2.0).clamp(0.0, max_scroll);
            }
        }
        self.editor_scroll = self.editor_scroll.clamp(0.0, max_scroll);
        let first_row = (self.editor_scroll / lh).floor().max(0.0) as usize;
        let scroll_rem = self.editor_scroll - first_row as f32 * lh;
        let removed_bg = Color32::from_rgba_unmultiplied(0xff, 0x00, 0x00, 32);
        let added_bg = Color32::from_rgba_unmultiplied(0x9b, 0xb9, 0x55, 32);
        let filler = Color32::from_rgb(0x18, 0x19, 0x1a);
        let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));

        if self.diff_inline {
            // Inline (Unified) diff view
            let pane_p = ui.painter().with_clip_rect(content_rect.intersect(ui.clip_rect()));
            let gutter_w = 88.0;
            let mut row_index = first_row;
            let mut y = content_rect.top() - scroll_rem;
            while y < content_rect.bottom() && row_index < display_rows.len() {
                match display_rows[row_index] {
                    DiffItem::Collapsed(count) => {
                        let r = Rect::from_min_size(Pos2::new(content_rect.left(), y), Vec2::new(content_rect.width(), lh));
                        pane_p.rect_filled(r, CornerRadius::ZERO, Color32::from_rgb(0x1e, 0x22, 0x28));
                        pane_p.text(r.center(), Align2::CENTER_CENTER, format!("↕  {count} unchanged lines hidden (click to show all)"), font(10.5), LINK());
                        if Self::hover_response(ui, r, &format!("diff-expand-{row_index}")).clicked() { self.diff_hide_unchanged = false; }
                    }
                    DiffItem::Row(lo, ro, _) => {
                        let is_del = lo.is_some() && ro.is_none();
                        let is_add = lo.is_none() && ro.is_some();
                        if is_del || is_add {
                            pane_p.rect_filled(Rect::from_min_size(Pos2::new(content_rect.left(), y), Vec2::new(content_rect.width(), lh)), CornerRadius::ZERO, if is_del { removed_bg } else { added_bg });
                            let sign_col = if is_del { Color32::from_rgb(0xf4, 0x87, 0x71) } else { Color32::from_rgb(0x73, 0xc9, 0x91) };
                            pane_p.text(Pos2::new(content_rect.left() + gutter_w - 4.0, y + lh * 0.5), Align2::CENTER_CENTER, if is_del { "-" } else { "+" }, mono(11.0), sign_col);
                        }
                        if let Some(li) = lo { pane_p.text(Pos2::new(content_rect.left() + 36.0, y + lh * 0.5), Align2::RIGHT_CENTER, format!("{}", li + 1), mono(11.0), FG_DIM()); }
                        if let Some(ri) = ro { pane_p.text(Pos2::new(content_rect.left() + 74.0, y + lh * 0.5), Align2::RIGHT_CENTER, format!("{}", ri + 1), mono(11.0), FG_DIM()); }
                        let text = if let Some(ri) = ro { new_lines.get(ri).copied().unwrap_or("") } else if let Some(li) = lo { old_lines.get(li).copied().unwrap_or("") } else { "" };
                        let job = highlight_job(text, &ext);
                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                        pane_p.galley(Pos2::new(content_rect.left() + gutter_w + 8.0, y + (lh - galley.size().y) * 0.5), galley, EDITOR_FG());
                    }
                }
                y += lh;
                row_index += 1;
            }
        } else {
            // Side-by-side diff view
            let half = content_rect.width() / 2.0;
            let mid_x = content_rect.left() + half;
            let gutter_w = 52.0;
            for side in 0..2 {
                let pane_left = if side == 0 { content_rect.left() } else { mid_x };
                let pane = Rect::from_min_max(Pos2::new(pane_left, content_rect.top()), Pos2::new(pane_left + half, content_rect.bottom()));
                let pane_p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
                let mut row_index = first_row;
                let mut y = content_rect.top() - scroll_rem;
                while y < content_rect.bottom() && row_index < display_rows.len() {
                    match display_rows[row_index] {
                        DiffItem::Collapsed(count) => {
                            let r = Rect::from_min_size(Pos2::new(pane.left(), y), Vec2::new(pane.width(), lh));
                            pane_p.rect_filled(r, CornerRadius::ZERO, Color32::from_rgb(0x1e, 0x22, 0x28));
                            if side == 0 {
                                pane_p.text(r.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, format!("↕  {count} unchanged lines hidden (click to show)"), font(10.5), LINK());
                            }
                            if Self::hover_response(ui, r, &format!("diff-expand-{side}-{row_index}")).clicked() { self.diff_hide_unchanged = false; }
                        }
                        DiffItem::Row(lo, ro, orig_i) => {
                            let line_opt = if side == 0 { lo } else { ro };
                            let lines = if side == 0 { &old_lines } else { &new_lines };
                            let changed = lo.is_none() || ro.is_none();
                            if let Some(li) = line_opt {
                                if changed {
                                    let bg = if side == 0 { removed_bg } else { added_bg };
                                    pane_p.rect_filled(Rect::from_min_size(Pos2::new(pane.left(), y), Vec2::new(pane.width(), lh)), CornerRadius::ZERO, bg);
                                    let sign = if side == 0 { "-" } else { "+" };
                                    let sign_col = if side == 0 { Color32::from_rgb(0xf4, 0x87, 0x71) } else { Color32::from_rgb(0x73, 0xc9, 0x91) };
                                    pane_p.text(Pos2::new(pane.left() + gutter_w + 1.0, y + lh * 0.5), Align2::CENTER_CENTER, sign, mono(11.0), sign_col);
                                }
                                pane_p.text(Pos2::new(pane.left() + gutter_w - 10.0, y + lh * 0.5), Align2::RIGHT_CENTER, format!("{}", li + 1), mono(11.5), FG_DIM());
                                let text = lines.get(li).copied().unwrap_or("");
                                if changed {
                                    let counterpart: Option<&str> = if side == 0 {
                                        all_rows.get(orig_i + 1).and_then(|(nlo, nro)| if nlo.is_none() { nro.and_then(|ni| new_lines.get(ni).copied()) } else { None })
                                            .or_else(|| orig_i.checked_sub(1).and_then(|pi| all_rows.get(pi)).and_then(|(plo, pro)| if plo.is_none() { pro.and_then(|ni| new_lines.get(ni).copied()) } else { None }))
                                    } else {
                                        orig_i.checked_sub(1).and_then(|pi| all_rows.get(pi)).and_then(|(plo, pro)| if pro.is_none() { plo.and_then(|ni| old_lines.get(ni).copied()) } else { None })
                                            .or_else(|| all_rows.get(orig_i + 1).and_then(|(nlo, nro)| if nro.is_none() { nlo.and_then(|ni| old_lines.get(ni).copied()) } else { None }))
                                    };
                                    if let Some(other) = counterpart {
                                        let a: Vec<char> = text.chars().collect();
                                        let b: Vec<char> = other.chars().collect();
                                        let mut pre = 0;
                                        while pre < a.len() && pre < b.len() && a[pre] == b[pre] { pre += 1; }
                                        let mut suf = 0;
                                        while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] { suf += 1; }
                                        let changed_chars = a.len().saturating_sub(pre + suf);
                                        if changed_chars > 0 {
                                            let hx = pane.left() + gutter_w + 10.0 + pre as f32 * char_w;
                                            let hw = changed_chars as f32 * char_w;
                                            let strong = if side == 0 { Color32::from_rgba_unmultiplied(0xff, 0x00, 0x00, 72) } else { Color32::from_rgba_unmultiplied(0x9b, 0xb9, 0x55, 72) };
                                            pane_p.rect_filled(Rect::from_min_size(Pos2::new(hx, y + 1.0), Vec2::new(hw, lh - 2.0)), CornerRadius::same(2), strong);
                                        }
                                    }
                                }
                                let job = highlight_job(text, &ext);
                                let galley = ui.fonts_mut(|f| f.layout_job(job));
                                pane_p.galley(Pos2::new(pane.left() + gutter_w + 10.0, y + (lh - galley.size().y) * 0.5), galley, EDITOR_FG());
                            } else {
                                pane_p.rect_filled(Rect::from_min_size(Pos2::new(pane.left(), y), Vec2::new(pane.width(), lh)), CornerRadius::ZERO, filler);
                            }
                        }
                    }
                    y += lh;
                    row_index += 1;
                }
            }
            p.line_segment([Pos2::new(mid_x, body_rect.top()), Pos2::new(mid_x, body_rect.bottom())], Stroke::new(1.0, BORDER()));
        }

        // Diff overview ruler on right edge
        let ruler = Rect::from_min_max(Pos2::new(content_rect.right(), body_rect.top()), body_rect.max);
        p.rect_filled(ruler, CornerRadius::ZERO, BG());
        p.line_segment([ruler.left_top(), ruler.left_bottom()], Stroke::new(1.0, BORDER()));
        if !display_rows.is_empty() {
            let total = display_rows.len() as f32;
            for (i, item) in display_rows.iter().enumerate() {
                if let DiffItem::Row(lo, ro, _) = item {
                    if lo.is_none() || ro.is_none() {
                        let ry = ruler.top() + (i as f32 / total) * ruler.height();
                        let rh = (ruler.height() / total).clamp(2.0, 6.0);
                        let col = if ro.is_none() { Color32::from_rgb(0xf4, 0x87, 0x71) } else { Color32::from_rgb(0x73, 0xc9, 0x91) };
                        p.rect_filled(Rect::from_min_size(Pos2::new(ruler.left() + 3.0, ry), Vec2::new(ruler.width() - 6.0, rh)), CornerRadius::ZERO, col);
                    }
                }
            }
            let ruler_resp = Self::hover_response(ui, ruler, "diff-overview-ruler");
            if ruler_resp.clicked() {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    let frac = ((pos.y - ruler.top()) / ruler.height().max(1.0)).clamp(0.0, 1.0);
                    self.editor_scroll = (frac * max_scroll).clamp(0.0, max_scroll);
                }
            }
        }
    }

    fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to { return; }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab = tabs::moved_index(self.active_tab, from, to);
        for index in &mut self.tab_mru { *index = tabs::moved_index(*index, from, to); }
    }

    fn set_breakpoint_state(&mut self, path: PathBuf, line: usize) {
        let lines = self.breakpoints.entry(path.clone()).or_default();
        let enabled = !lines.remove(&line);
        if enabled { lines.insert(line); }
        if lines.is_empty() { self.breakpoints.remove(&path); }
        if !enabled {
            if let Some(disabled) = self.disabled_breakpoints.get_mut(&path) {
                disabled.remove(&line);
                if disabled.is_empty() { self.disabled_breakpoints.remove(&path); }
            }
        }
        if let Some(client) = &mut self.debug_client {
            let file = path.to_string_lossy().to_string();
            if enabled { client.insert_breakpoint(&file, line); } else { client.clear_breakpoint(&file, line); }
        }
        if let Some(client) = &mut self.dap_client {
            let lines: Vec<usize> = self.breakpoints.get(&path).map(|lines| lines.iter().copied().filter(|line| !self.disabled_breakpoints.get(&path).is_some_and(|disabled| disabled.contains(line))).collect()).unwrap_or_default();
            client.set_breakpoints(&path, &lines);
        }
    }

    fn toggle_breakpoint(&mut self) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if let Some(path) = tab.path.clone() {
                let line = tab.cursor_line + 1;
                self.set_breakpoint_state(path, line);
            }
        }
    }

    fn close_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            let dirty = self.tabs[index].dirty() && !self.right_tabs.iter().any(|other|self.tabs[index].same_document(other));
            if dirty {
                self.confirm_close = Some(self.tabs[index].view_id);
                return;
            }
            self.remove_tab(index);
        }
    }

    fn remove_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            if let Some(path) = self.tabs[index].path.clone().filter(|p| !self.right_tabs.iter().any(|t|t.path.as_ref()==Some(p))) {
                let language = path_lsp_language(&path);
                if language.is_some() && language == self.lsp_language.as_deref() {
                    if let Some(lsp) = &mut self.lsp { lsp.did_close(&path); }
                } else if let Some(language) = language {
                    if let Some(lsp) = self.lsp_suspended.get_mut(language) { lsp.did_close(&path); }
                }
                self.lsp_versions.remove(&path);
                self.lsp_diagnostics.remove(&path);
                self.lsp_semantic_tokens.remove(&path);
                self.lsp_folding_ranges.remove(&path);
                self.lsp_document_highlights.remove(&path);
                self.closed_files.push(path);
                if self.closed_files.len() > 30 { self.closed_files.remove(0); }
            }
            self.tabs.remove(index);
            self.tab_mru.retain(|i| *i != index);
            for i in &mut self.tab_mru { if *i>index { *i-=1; } }
            if self.tabs.is_empty() {self.active_tab = 0;}
            else if self.active_tab == index {
                let next=self.tab_mru.first().copied().unwrap_or(index).min(self.tabs.len()-1);
                self.select_tab(next);
            } else if index < self.active_tab {self.active_tab -= 1;}
        }
    }

    fn active_line_range(content: &str, line: usize) -> Option<(usize, usize, String)> {
        let mut start = 0;
        for (index, existing) in content.split_inclusive('\n').enumerate() {
            let end = start + existing.len();
            if index == line {
                let text = existing.trim_end_matches('\n').to_string();
                return Some((start, end, text));
            }
            start = end;
        }
        if line == content.lines().count() && content.ends_with('\n') {
            Some((content.len(), content.len(), String::new()))
        } else { None }
    }

    fn replace_active_line<F>(&mut self, mutate: F) where F: FnOnce(String) -> Option<String> {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome { return; }
        let Some((start, end, line)) = Self::active_line_range(&tab.content, tab.cursor_line) else { return; };
        let had_newline = end > start && tab.content[..end].ends_with('\n');
        if let Some(mut replacement) = mutate(line) {
            if had_newline && !replacement.is_empty() { replacement.push('\n'); }
            tab.content.replace_range(start..end, &replacement);
        }
    }

    fn editor_copy_selection(&mut self, cut: bool) {
        if self.editor_selection_len == 0 { return; }
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        let byte_at = |chars: usize| tab.content.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(tab.content.len());
        let (start, end) = (byte_at(self.editor_selection_start), byte_at(self.editor_selection_end));
        if start >= end || end > tab.content.len() { return; }
        let selected = tab.content[start..end].to_string();
        if let Ok(mut clipboard) = arboard::Clipboard::new() { let _ = clipboard.set_text(selected); }
        self.clipboard_line_mode = false;
        if cut {
            tab.content.replace_range(start..end, "");
            tab.cursor_line = tab.content[..start].matches('\n').count();
            tab.cursor_col = tab.content[..start].rsplit('\n').next().map(|text| text.chars().count()).unwrap_or(0);
        }
    }

    fn editor_paste(&mut self) {
        let Ok(mut clipboard) = arboard::Clipboard::new() else { return; };
        let Ok(text) = clipboard.get_text() else { return; };
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.read_only { return; }
        let byte_at = |chars: usize| tab.content.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(tab.content.len());
        let (mut start, mut end) = if self.editor_selection_len > 0 { (byte_at(self.editor_selection_start), byte_at(self.editor_selection_end)) } else {
            let cursor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
            (cursor, cursor)
        };
        if start > end { std::mem::swap(&mut start, &mut end); }
        tab.content.replace_range(start..end, &text);
        let cursor = start + text.len();
        tab.cursor_line = tab.content[..cursor].matches('\n').count();
        tab.cursor_col = tab.content[..cursor].rsplit('\n').next().map(|text| text.chars().count()).unwrap_or(0);
    }

    fn add_cursor_direction(&mut self, direction: isize) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let mut sources = vec![(tab.cursor_line, tab.cursor_col)];
            sources.extend(tab.extra_cursors.iter().map(|position| line_col_at_char(&tab.content, *position)));
            sources.extend(tab.extra_selections.iter().map(|(_, end)| line_col_at_char(&tab.content, *end)));
            let line_count = editor_line_count(&tab.content);
            let primary_index = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col);
            for (line, col) in sources {
                let target_line = line.saturating_add_signed(direction);
                if target_line >= line_count { continue; }
                let index = char_index_at_line_col(&tab.content, target_line, col);
                if index != primary_index && !tab.extra_cursors.contains(&index) && !tab.extra_selections.iter().any(|(_, end)| *end == index) {
                    tab.extra_cursors.push(index);
                }
            }
            tab.extra_cursors.dedup();
        }
    }

    fn add_cursors_to_top_bottom(&mut self, bottom: bool) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let line = if bottom { editor_line_count(&tab.content).saturating_sub(1) } else { 0 };
            let index = char_index_at_line_col(&tab.content, line, tab.cursor_col);
            let primary = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col);
            if index != primary && !tab.extra_cursors.contains(&index) { tab.extra_cursors.push(index); }
        }
    }

    fn add_cursors_to_line_ends(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let total = tab.content.chars().count();
            let start_line = line_col_at_char(&tab.content, self.editor_selection_start.min(total)).0;
            let end_line = line_col_at_char(&tab.content, self.editor_selection_end.min(total)).0.max(tab.cursor_line);
            for line in start_line..=end_line {
                let len = tab.content.lines().nth(line).map(|line| line.chars().count()).unwrap_or(0);
                let index = char_index_at_line_col(&tab.content, line, len);
                if index != char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col) && !tab.extra_cursors.contains(&index) { tab.extra_cursors.push(index); }
            }
        }
    }

    fn fold_all_regions(&mut self) {
        let lsp_ranges = self.tabs.get(self.active_tab)
            .and_then(|tab| tab.path.as_ref())
            .and_then(|path| self.lsp_folding_ranges.get(path))
            .cloned()
            .unwrap_or_default();
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let lines: Vec<&str> = tab.content.lines().collect();
            for line in 0..lines.len() {
                if folding_region_end(&lines, line, &lsp_ranges).is_some() { tab.folded_lines.insert(line); }
            }
        }
    }

    fn unfold_all_regions(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.folded_lines.clear(); }
    }

    fn transform_selection_case(&mut self, uppercase: bool) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.read_only { return; }
            let mut chars: Vec<char> = tab.content.chars().collect();
            let (start, end) = if self.editor_selection_len > 0 {
                (self.editor_selection_start.min(chars.len()), self.editor_selection_end.min(chars.len()))
            } else if let Some((word_start, word_end, _)) = word_span_at(&tab.content, tab.cursor_line, tab.cursor_col) {
                let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                (line_start + word_start, line_start + word_end)
            } else { return };
            if end <= start { return; }
            for ch in &mut chars[start..end] {
                *ch = if uppercase { ch.to_ascii_uppercase() } else { ch.to_ascii_lowercase() };
            }
            tab.content = chars.into_iter().collect();
        }
    }

    fn join_lines_at_cursor(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.read_only { return; }
            let mut lines: Vec<String> = tab.content.lines().map(str::to_string).collect();
            if tab.cursor_line + 1 >= lines.len() { return; }
            let next = lines.remove(tab.cursor_line + 1);
            lines[tab.cursor_line] = format!("{} {}", lines[tab.cursor_line].trim_end(), next.trim_start());
            tab.content = lines.join("\n");
        }
    }

    fn duplicate_selection_or_line(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.read_only { return; }
            if self.editor_selection_len > 0 {
                let mut chars: Vec<char> = tab.content.chars().collect();
                let start = self.editor_selection_start.min(chars.len());
                let end = self.editor_selection_end.min(chars.len());
                if end > start {
                    let selected: Vec<char> = chars[start..end].to_vec();
                    chars.splice(end..end, selected);
                    tab.content = chars.into_iter().collect();
                }
            } else {
                let mut lines: Vec<String> = tab.content.lines().map(str::to_string).collect();
                if let Some(line) = lines.get(tab.cursor_line).cloned() {
                    lines.insert(tab.cursor_line + 1, line);
                    tab.content = lines.join("\n");
                }
            }
        }
    }

    fn sort_lines(&mut self, ascending: bool) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.read_only { return; }
            let mut lines: Vec<String> = tab.content.lines().map(str::to_string).collect();
            lines.sort_by(|a, b| if ascending { a.cmp(b) } else { b.cmp(a) });
            tab.content = lines.join("\n");
        }
    }

    fn toggle_block_comment(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let total = tab.content.chars().count();
            let mut start = self.editor_selection_start.min(total);
            let mut end = self.editor_selection_end.min(total);
            if start == end {
                let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                start = line_start;
                end = line_start + tab.content.lines().nth(tab.cursor_line).map(|line| line.chars().count()).unwrap_or(0);
            }
            let byte = |text: &str, chars: usize| text.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(text.len());
            let (a, b) = (byte(&tab.content, start), byte(&tab.content, end));
            if a >= b || b > tab.content.len() { return; }
            let selected = tab.content[a..b].to_string();
            let trimmed = selected.trim();
            let extension = Self::syntax_extension_for(tab);
            let (open, close) = if matches!(extension.as_str(), "md" | "html" | "xml") { ("<!--", "-->") } else { ("/*", "*/") };
            if trimmed.starts_with(open) && trimmed.ends_with(close) {
                let inner = trimmed.strip_prefix(open).and_then(|text| text.strip_suffix(close)).unwrap_or(trimmed).trim().to_string();
                tab.content.replace_range(a..b, &inner);
            } else {
                tab.content.replace_range(a..b, &format!("{open} {selected} {close}"));
            }
        }
    }

    fn toggle_active_line_comment(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let extension = Self::syntax_extension_for(tab);
        let prefix = match extension.as_str() {
            "py" | "sh" | "toml" | "yaml" | "yml" => "#",
            _ => "//",
        };
        self.replace_active_line(|line| {
            let indent = line.len() - line.trim_start().len();
            let body = &line[indent..];
            if body.trim().is_empty() { return Some(line); }
            if matches!(extension.as_str(), "html" | "xml" | "svg") {
                if body.trim_start().starts_with("<!--") && body.trim_end().ends_with("-->") {
                    let leading = body.len() - body.trim_start().len();
                    let trailing = body.len() - body.trim_end().len();
                    let inner = &body[leading + 4..body.len() - trailing - 3];
                    let inner = inner.strip_prefix(' ').unwrap_or(inner);
                    let inner = inner.strip_suffix(' ').unwrap_or(inner);
                    return Some(format!("{}{inner}", &line[..indent]));
                }
                return Some(format!("{}<!-- {} -->", &line[..indent], body.trim()));
            }
            if extension == "css" {
                if body.trim_start().starts_with("/*") && body.trim_end().ends_with("*/") {
                    let leading = body.len() - body.trim_start().len();
                    let trailing = body.len() - body.trim_end().len();
                    let inner = &body[leading + 2..body.len() - trailing - 2];
                    let inner = inner.strip_prefix(' ').unwrap_or(inner);
                    let inner = inner.strip_suffix(' ').unwrap_or(inner);
                    return Some(format!("{}{inner}", &line[..indent]));
                }
                return Some(format!("{}/* {} */", &line[..indent], body.trim()));
            }
            if let Some(rest) = body.strip_prefix(prefix) {
                let rest = rest.strip_prefix(' ').unwrap_or(rest);
                Some(format!("{}{rest}", &line[..indent]))
            } else {
                Some(format!("{}{prefix} {body}", &line[..indent]))
            }
        });
    }

    fn selected_editor_text(&self) -> Option<String> {
        if self.editor_selection_len == 0 { return None; }
        let tab = self.tabs.get(self.active_tab)?;
        let byte_at = |chars: usize| tab.content.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(tab.content.len());
        let (start, end) = (byte_at(self.editor_selection_start), byte_at(self.editor_selection_end));
        (start < end && end <= tab.content.len()).then(|| tab.content[start..end].to_string())
    }

    fn copy_active_line_to_clipboard(&mut self, cut: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome || tab.settings_ui || tab.keybindings_ui || tab.read_only { return; }
        let Some((start, end, _)) = Self::active_line_range(&tab.content, tab.cursor_line) else { return; };
        if start >= end || end > tab.content.len() { return; }
        let text = tab.content[start..end].to_string();
        if let Ok(mut clipboard) = arboard::Clipboard::new() { let _ = clipboard.set_text(text); }
        self.clipboard_line_mode = true;
        if cut {
            tab.content.replace_range(start..end, "");
            tab.cursor_line = tab.cursor_line.min(tab.content.lines().count().saturating_sub(1));
            tab.cursor_col = 0;
        }
    }

    fn insert_line_relative(&mut self, below: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome || tab.settings_ui || tab.keybindings_ui || tab.read_only { return; }
        let Some((start, end, line)) = Self::active_line_range(&tab.content, tab.cursor_line) else { return; };
        let indent: String = line.chars().take_while(|ch| matches!(ch,' '|'\t')).collect();
        if below {
            let insert_at = end.saturating_sub(usize::from(end > start && tab.content.as_bytes().get(end.saturating_sub(1)) == Some(&b'\n')));
            tab.content.insert_str(insert_at, &format!("\n{indent}"));
            tab.cursor_line += 1;
        } else {
            tab.content.insert_str(start, &format!("{indent}\n"));
        }
        tab.cursor_col = indent.chars().count();
    }

    fn delete_active_line(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome { return; }
        if let Some((start, end, _)) = Self::active_line_range(&tab.content, tab.cursor_line) {
            tab.content.replace_range(start..end, "");
            let max = tab.content.lines().count().saturating_sub(1);
            tab.cursor_line = tab.cursor_line.min(max);
            tab.cursor_col = 0;
        }
    }

    fn copy_active_line(&mut self, direction: i32) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let line_index = tab.cursor_line;
        let Some((_, _, line)) = Self::active_line_range(&tab.content, line_index) else { return; };
        let insertion = line + "\n";
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome { return; }
        if let Some((start, end, _)) = Self::active_line_range(&tab.content, line_index) {
            let at = if direction > 0 { end } else { start };
            tab.content.insert_str(at, &insertion);
            if direction < 0 { tab.cursor_line += 1; }
        }
    }

    fn move_active_line(&mut self, direction: i32) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome { return; }
        let mut lines: Vec<String> = tab.content.split_inclusive('\n').map(str::to_string).collect();
        if lines.is_empty() { return; }
        let line = tab.cursor_line.min(lines.len() - 1);
        let target = line as i32 + direction;
        if target < 0 || target as usize >= lines.len() { return; }
        lines.swap(line, target as usize);
        tab.content = lines.concat();
        tab.cursor_line = target as usize;
    }


    fn custom_setting(&self, id: &str, default: bool) -> bool {
        *self.custom_settings.get(id).unwrap_or(&default)
    }

    fn workspace_tree_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for path in self.workspace_files() {
            path.hash(&mut hasher);
            if let Ok(metadata) = fs::metadata(&path) {
                metadata.len().hash(&mut hasher);
                if let Ok(modified) = metadata.modified() {
                    if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                        duration.as_secs().hash(&mut hasher);
                        duration.subsec_nanos().hash(&mut hasher);
                    }
                }
            }
        }
        hasher.finish()
    }

    fn watch_workspace_files(&mut self) {
        let mut tree_changed = false;
        let mut changed_paths = Vec::new();
        for tab in self.tabs.iter_mut().chain(&mut self.right_tabs) {
            let Some(path)=tab.path.clone() else {continue};
            let Ok(modified)=fs::metadata(&path).and_then(|m|m.modified()) else {continue};
            if tab.refresh_if_clean(modified) {
                changed_paths.push(path);
                tree_changed = true;
            }
        }
        if self.fs_watcher.is_none() {
            let signature = self.workspace_tree_signature();
            if self.workspace_tree_signature.is_some_and(|old| old != signature) {tree_changed = true;}
            self.workspace_tree_signature = Some(signature);
        }
        for path in changed_paths {
            self.extension_host.broadcast(&serde_json::json!({"type":"fileSystemEvent","kind":"change","file":path.to_string_lossy()}));
        }
        if tree_changed { self.refresh_files(); }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if self.ctrl_k_at.is_some_and(|at| at.elapsed() >= std::time::Duration::from_secs(2)) {
            self.ctrl_k_at = None;
        }
        if self.ctrl_k_at.is_some() {
            if ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL, Key::T)){
                self.ctrl_k_at=None;
                self.show_themes();return;
            }
            let shifted = ctx.input(|i| i.modifiers.shift);
            let modifiers = if shifted { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
            if ctx.input_mut(|i|i.consume_key(modifiers, Key::Enter)) {
                if shifted { self.pin_tab(self.active_tab); }
                else if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.preview=false; }
                self.ctrl_k_at=None;
                return;
            }
            if ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,Key::M)){
                ctx.input_mut(|i|i.events.retain(|event|!matches!(event,egui::Event::Text(t) if t.eq_ignore_ascii_case("m"))));
                self.ctrl_k_at=None;
                self.show_document_picker(picker::DocumentPicker::Language);
                return;
            }
            if ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE, Key::V)) {
                ctx.input_mut(|i|i.events.retain(|e|!matches!(e,egui::Event::Text(t) if t.eq_ignore_ascii_case("v"))));
                self.toggle_markdown_preview(true);
                self.ctrl_k_at=None;
                return;
            }
        }
        let (tab_size,insert_spaces)=self.indentation();
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            let path = file.path().to_path_buf();
            if path.is_file() { self.open_file(path); }
            else if path.is_dir() { self.pending_workspace = Some(path); }
        }
        if self.editor_focused && !self.command_palette && !self.snippet_tabstops.is_empty() {
            let events = ctx.input(|i| i.events.clone());
            for (event_index, event) in events.iter().enumerate() {
                if let egui::Event::Key { key: Key::Tab, pressed: true, repeat: false, modifiers, .. } = event {
                    if modifiers.ctrl || modifiers.alt || modifiers.command { continue; }
                    self.snippet_advance_pending = true;
                    if modifiers.shift && self.snippet_tabstop_index > 0 {
                        self.snippet_tabstop_index = self.snippet_tabstop_index.saturating_sub(2);
                    }
                    ctx.input_mut(|input| {
                        if input.events.get(event_index).is_some() { input.events[event_index] = egui::Event::Text(String::new()); }
                    });
                    break;
                }
            }
        }
        if self.editor_focused && self.snippet_tabstops.is_empty() && !self.completion_open {
            let events = ctx.input(|i| i.events.clone());
            for (event_index, event) in events.iter().enumerate() {
                if let egui::Event::Key { key: Key::Tab, pressed: true, repeat: false, modifiers, .. } = event {
                    if modifiers.ctrl || modifiers.alt || modifiers.command { continue; }
                    let Some(tab)=self.tabs.get(self.active_tab).filter(|t|t.editable()) else {break;};
                    if modifiers.shift || self.editor_selection_len > 0 {
                        self.indent_selection_lines(!modifiers.shift);
                        ctx.input_mut(|input| {input.events.remove(event_index);});
                    } else {
                        let line=tab.content.split('\n').nth(tab.cursor_line).unwrap_or("");
                        let column=indentation::column(line,tab.cursor_col,tab_size);
                        let text=indentation::tab_string(tab_size,insert_spaces,column);
                        ctx.input_mut(|input|input.events[event_index]=egui::Event::Text(text));
                    }
                    break;
                }
            }
        }
        if self.editor_focused && !self.command_palette && self.clipboard_line_mode {
            let events = ctx.input(|i| i.events.clone());
            for (event_index, event) in events.iter().enumerate() {
                if let egui::Event::Paste(text) = event {
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        if !tab.read_only && !tab.welcome && !tab.settings_ui && !tab.keybindings_ui {
                            if let Some((start, _, _)) = Self::active_line_range(&tab.content, tab.cursor_line) {
                                let mut insert = text.clone();
                                if !insert.ends_with('\n') { insert.push('\n'); }
                                tab.content.insert_str(start, &insert);
                                tab.cursor_col = 0;
                                self.clipboard_line_mode = false;
                                ctx.input_mut(|input| {
                                    if input.events.get(event_index).is_some() { input.events[event_index] = egui::Event::Paste(String::new()); }
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }
        if self.editor_focused && !self.command_palette {
            let events = ctx.input(|i| i.events.clone());
            for (event_index, event) in events.iter().enumerate() {
                if let egui::Event::Key { key: Key::Home, pressed: true, repeat: false, modifiers, .. } = event {
                    if modifiers.is_none() {
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            if !tab.read_only && !tab.welcome && !tab.settings_ui && !tab.keybindings_ui {
                                let line = tab.content.lines().nth(tab.cursor_line).unwrap_or("");
                                let first = line.chars().take_while(|ch| ch.is_whitespace() && *ch != '\n').count();
                                self.smart_home_target = if tab.cursor_col == first { 0 } else { first };
                                tab.cursor_col = self.smart_home_target;
                                self.smart_home_pending = true;
                                ctx.input_mut(|input| {
                                    if input.events.get(event_index).is_some() { input.events[event_index] = egui::Event::Text(String::new()); }
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }
        self.smart_typing(ctx);
        let mut save = false;
        let mut save_all = false;
        let mut save_as = false;
        let mut keybindings = false;
        let mut zoom_delta = 0;
        let mut keyboard_hover = false;
        let mut zoom_reset = false;
        let mut chord_k = false;
        let mut chord_text=None;
        let mut chord_clipboard=false;
        let mut palette = false;
        let mut menu_mnemonic: Option<&'static str> = None;
        let mut palette_command_mode = false;
        let mut sidebar = false;
        let mut panel = false;
        let mut close = false;
        let mut workspace_search = None;
        let mut new_file = false;
        let mut new_window = false;
        let mut explorer = false;
        let mut extensions = false;
        let mut settings = false;
        let mut go_line = false;
        let mut tab_number = None;
        let mut source_control = false;
        let mut run_view = false;
        let mut terminal_toggle = false;
        let mut consumed_escape = false;
        let mut bottom_panel_tab = None;
        let mut toggle_comment = false;
        let mut delete_line = false;
        let mut indent_line = false;
        let mut outdent_line = false;
        let mut toggle_word_wrap = false;
        let mut navigate_history = 0isize;
        let mut find_direction = 0isize;
        let mut copy_line: Option<i32> = None;
        let mut move_line: Option<i32> = None;
        let mut next_tab = false;
        let mut previous_tab = false;
        let mut go_definition = false;
        let mut go_implementation = false;
        let mut peek_definition = false;
        let mut format_document = false;
        let mut fold_region = false;
        let mut unfold_region = false;
        let mut find_references = false;
        let mut rename_symbol = false;
        let mut code_action = false;
        let mut breakpoint_toggle = false;
        let mut debug_action = 0u8;
        let mut start_debug = false;
        let mut run_to_cursor = false;
        let mut run_without_debug = false;
        let mut build_task = false;
        let mut workspace_symbols = false;
        let mut select_word = false;
        let mut add_cursor_direction = 0isize;
        let mut select_all_occurrences = false;
        let mut undo_cursor = false;
        let mut clear_cursors = false;
        let mut select_line = false;
        let mut expand_selection = false;
        let mut shrink_selection = false;
        let mut block_comment = false;
        let mut insert_line_below = false;
        let mut insert_line_above = false;
        let mut copy_empty_selection: Option<bool> = None;
        let mut reopen_closed = false;
        let mut trim_whitespace = false;
        let mut markdown_preview = false;
        let mut split_editor = false;
        let mut jump_bracket = false;
        let mut fullscreen = false;
        let mut document_symbols = false;
        let keybinding_rules = user_keybinding_rules();
        let mut custom_commands = Vec::new();
        let editor_owns_keys=!self.terminal_focused;
        let key_events=ctx.input(|input|input.events.clone());
        {
            for event in &key_events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = event {
                    if self.keybinding_edit.is_some() { continue; }
                    if let Some((_, _, _, command, _)) = keybinding_rules.iter().find(|(rule_modifiers, rule_key, chord, _, when)| {
                        let when_matches = keybinding_when_matches(when, self.editor_focused, self.terminal_focused, self.command_palette, self.sidebar_visible, self.panel_visible, &self.extension_context);
                        rule_key == key && when_matches && (!chord || self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2))) && rule_modifiers.ctrl == modifiers.ctrl && rule_modifiers.shift == modifiers.shift && rule_modifiers.alt == modifiers.alt && rule_modifiers.command == modifiers.command
                    }) {
                        if !command.starts_with('-') { custom_commands.push(command.clone()); }
                        self.ctrl_k_at = None;
                        continue;
                    }
                    if self.editor_focused && editor_owns_keys && (modifiers.command || modifiers.ctrl) && !modifiers.alt && matches!(*key, Key::Z | Key::Y) {
                        self.step_history(*key==Key::Y || modifiers.shift);
                        ctx.input_mut(|i| i.events.retain(|e|!matches!(e,egui::Event::Key{key:Key::Z|Key::Y, ..})));
                        continue;
                    }
                    let extension_binding = self.extension_host.infos.iter().filter(|info| self.extension_installed.get(&info.id).copied().unwrap_or(true)).flat_map(|info| info.keybindings.iter()).find_map(|(key_text, command, when)| {
                        let mut parts = key_text.split_whitespace();
                        let first = parts.next().unwrap_or(key_text);
                        let second = parts.next();
                        let chord = second.is_some() && first.eq_ignore_ascii_case("ctrl+k");
                        let effective = if chord { second? } else { key_text.as_str() };
                        let (rule_modifiers, rule_key) = parse_keybinding_key(effective)?;
                        let when_matches = keybinding_when_matches(when, self.editor_focused, self.terminal_focused, self.command_palette, self.sidebar_visible, self.panel_visible, &self.extension_context);
                        (rule_key == *key && when_matches && (!chord || self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2))) && rule_modifiers.ctrl == modifiers.ctrl && rule_modifiers.shift == modifiers.shift && rule_modifiers.alt == modifiers.alt && rule_modifiers.command == modifiers.command).then(|| command.clone())
                    });
                    if let Some(command) = extension_binding {
                        custom_commands.push(command);
                        self.ctrl_k_at = None;
                        continue;
                    }
                    if modifiers.ctrl && *key == Key::K && !modifiers.shift && editor_owns_keys {
                        chord_k = true;
                        self.ctrl_k_at = Some(std::time::Instant::now());
                        continue;
                    }
                    if self.ctrl_k_at.take().is_some() {
                        chord_k=false;
                        match (*key,modifiers.ctrl) {
                            (Key::S,true)=>keybindings=true,
                            (Key::S,false)=>{save_all=true;chord_text=Some("s");}
                            (Key::O,true)=>self.open_folder_picker(),
                            (Key::I,true)=>keyboard_hover=true,
                            (Key::C|Key::U,true)=>{toggle_comment=true;chord_clipboard=true;}
                            (Key::Num0,true)=>self.fold_all_regions(),
                            (Key::J,true)=>self.unfold_all_regions(),
                            (Key::X,true)=>{trim_whitespace=true;chord_clipboard=true;}
                            (Key::W,true)=>self.close_all_editors(),
                            (Key::Z,false)=>{self.toggle_zen_mode();chord_text=Some("z");}
                            (Key::R,true)=>{self.watch_workspace_files();self.refresh_files();self.notify("Workbench reloaded");}
                            (Key::Escape,_)=>{}
                            _=>continue,
                        }
                        continue;
                    }
                    if modifiers.ctrl && modifiers.shift && *key == Key::S {
                        save_as = true;
                    } else if modifiers.ctrl && *key == Key::S {
                        save = true;
                    }
                    if *key == Key::F1 { palette = true; palette_command_mode = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::P { palette = true; palette_command_mode = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::O { self.open_file_picker(); }
                    if *key == Key::R && modifiers.ctrl {self.show_recent();}
                    if modifiers.ctrl && (*key == Key::Plus || *key == Key::Equals) { zoom_delta = 1; }
                    if modifiers.ctrl && *key == Key::Minus { zoom_delta = -1; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Num0 { zoom_reset = true; }
                    else if modifiers.ctrl && *key == Key::Num0 { explorer = true; }
                    if modifiers.alt && !modifiers.shift && !modifiers.ctrl {
                        menu_mnemonic = match key {
                            Key::F => Some("File"),
                            Key::E => Some("Edit"),
                            Key::S => Some("Selection"),
                            Key::V => Some("View"),
                            Key::G => Some("Go"),
                            Key::R => Some("Run"),
                            _ => None,
                        };
                    }
                    if *key == Key::Escape && !modifiers.ctrl && !modifiers.alt && !modifiers.shift { clear_cursors = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::U { undo_cursor = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::P { palette = true; }
                    if modifiers.ctrl && modifiers.alt && *key == Key::I { self.focus_chat(); }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::B {
                        if modifiers.alt { self.chat_visible = !self.chat_visible; } else { sidebar = true; }
                    }
                    if modifiers.ctrl && *key == Key::J { panel = true; }
                    if modifiers.ctrl && modifiers.shift && matches!(*key, Key::Backslash | Key::Pipe) { jump_bracket = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Space {
                        if let Some(tab) = self.tabs.get(self.active_tab) {
                            if let Some(path) = tab.path.clone().filter(|path| path_lsp_language(path).is_some()) { self.pending_lsp_signature = Some((path, tab.cursor_line, tab.cursor_col)); }
                        }
                    }
                    else if modifiers.ctrl && !modifiers.shift && *key == Key::Backslash { split_editor = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::C && self.editor_focused && !self.terminal_focused && self.editor_selection_len == 0 { copy_empty_selection = Some(false); }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::X && self.editor_focused && !self.terminal_focused && self.editor_selection_len == 0 { copy_empty_selection = Some(true); }
                    if modifiers.ctrl && modifiers.shift && *key == Key::W { ctx.send_viewport_cmd(ViewportCommand::Close); }
                    else if modifiers.ctrl && *key == Key::W { close = true; }
                    if modifiers.ctrl && modifiers.shift && matches!(*key,Key::F|Key::H){
                        workspace_search=Some(*key==Key::H);
                        ctx.input_mut(|i|i.events.retain(|e|!matches!(e,egui::Event::Key{key:Key::F|Key::H,..})));
                    }
                    if modifiers.ctrl && modifiers.shift && *key == Key::N { new_window = true; }
                    else if modifiers.ctrl && !modifiers.shift && *key == Key::N { new_file = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::E { explorer = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::X { extensions = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::G { source_control = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::D { run_view = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::D {
                        if self.editor_selection_len > 0 { self.select_next_occurrence_pending = true; } else { select_word = true; }
                    }
                    if modifiers.ctrl && modifiers.shift && *key == Key::L { select_all_occurrences = true; }
                    else if modifiers.ctrl && !modifiers.shift && *key == Key::L { select_line = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::M { bottom_panel_tab = Some(0); }
                    if modifiers.ctrl && modifiers.shift && *key == Key::U { bottom_panel_tab = Some(1); }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Y { bottom_panel_tab = Some(2); }
                    if modifiers.ctrl && modifiers.shift && *key == Key::V { markdown_preview = true; }
                    if modifiers.ctrl && *key == Key::Slash { toggle_comment = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::K { delete_line = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::Enter && self.editor_focused && !self.completion_open && !self.command_palette { insert_line_below = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Enter && self.editor_focused && !self.completion_open && !self.command_palette { insert_line_above = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::CloseBracket { unfold_region = true; }
                    else if modifiers.ctrl && !modifiers.shift && *key == Key::CloseBracket { indent_line = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::OpenBracket { fold_region = true; }
                    else if modifiers.ctrl && !modifiers.shift && *key == Key::OpenBracket { outdent_line = true; }
                    if modifiers.ctrl && modifiers.alt && *key == Key::ArrowDown { add_cursor_direction = 1; }
                    else if modifiers.ctrl && modifiers.alt && *key == Key::ArrowUp { add_cursor_direction = -1; }
                    else if modifiers.alt && modifiers.shift && *key == Key::ArrowDown { copy_line = Some(1); }
                    else if modifiers.alt && modifiers.shift && *key == Key::ArrowUp { copy_line = Some(-1); }
                    if modifiers.alt && modifiers.shift && *key == Key::A { block_comment = true; }
                    if modifiers.alt && !modifiers.shift && *key == Key::Z { toggle_word_wrap = true; }
                    if modifiers.alt && !modifiers.shift && *key == Key::ArrowLeft { navigate_history = -1; }
                    if modifiers.alt && !modifiers.shift && *key == Key::ArrowRight { navigate_history = 1; }
                    if modifiers.alt && modifiers.shift && *key == Key::ArrowRight { expand_selection = true; }
                    if modifiers.alt && modifiers.shift && *key == Key::ArrowLeft { shrink_selection = true; }
                    if modifiers.alt && !modifiers.ctrl && !modifiers.shift && *key == Key::ArrowDown { move_line = Some(1); }
                    if modifiers.alt && !modifiers.ctrl && !modifiers.shift && *key == Key::ArrowUp { move_line = Some(-1); }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Backtick { self.create_terminal(); self.panel_visible = true; self.bottom_tab = 3; }
                    else if modifiers.ctrl && *key == Key::Backtick { terminal_toggle = true; }
                    if modifiers.ctrl && modifiers.shift && (*key == Key::Tab || *key == Key::PageUp) && !self.terminal_focused {
                        if *key == Key::Tab { self.ctrl_tab_advance(true); } else { previous_tab = true; }
                    }
                    if modifiers.ctrl && !modifiers.shift && (*key == Key::Tab || *key == Key::PageDown) && !self.terminal_focused {
                        if *key == Key::Tab { self.ctrl_tab_advance(false); } else { next_tab = true; }
                    }
                    if modifiers.ctrl && *key == Key::Comma { settings = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::G { go_line = true; }
                    if modifiers.ctrl && !modifiers.shift {
                        tab_number = match key {
                            Key::Num1 => Some(0),
                            Key::Num2 => Some(1),
                            Key::Num3 => Some(2),
                            Key::Num4 => Some(3),
                            Key::Num5 => Some(4),
                            Key::Num6 => Some(5),
                            Key::Num7 => Some(6),
                            Key::Num8 => Some(7),
                            Key::Num9 => Some(8),
                            _ => tab_number,
                        };
                    }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::F {
                        if self.terminal_focused && self.panel_visible && self.bottom_tab == 3 {
                            self.terminal_find_visible = true;
                            self.terminal_find_focus = true;
                        } else {
                            self.begin_find(false);
                        }
                    }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::H {self.begin_find(true);}
                    if *key == Key::F3 { find_direction = if modifiers.shift { -1 } else { 1 }; }
                    if modifiers.shift && *key == Key::F12 { find_references = true; }
                    else if modifiers.ctrl && *key == Key::F12 { go_implementation = true; }
                    else if *key == Key::F12 { go_definition = true; }
                    if *key == Key::F2 { rename_symbol = true; }
                    if modifiers.ctrl && *key == Key::F10 { run_to_cursor = true; }
                    else if *key == Key::F10 && self.debug_active { debug_action = 1; }
                    if *key == Key::F11 && !modifiers.shift && self.debug_active { debug_action = 2; }
                    else if *key == Key::F11 && !modifiers.shift { fullscreen = true; }
                    if modifiers.shift && *key == Key::F11 && self.debug_active { debug_action = 3; }
                    if modifiers.shift && *key == Key::F5 && self.debug_active { debug_action = 5; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::F5 && self.debug_active { debug_action = 4; }
                    if modifiers.ctrl && *key == Key::Period { code_action = true; }
                    if *key == Key::F9 { breakpoint_toggle = true; }
                    if *key == Key::F8 && !self.debug_active { self.go_to_problem_marker(!modifiers.shift); }
                    if *key == Key::F5 {
                        if modifiers.ctrl && !modifiers.shift { run_without_debug = true; }
                        else if !modifiers.ctrl && !modifiers.shift && !modifiers.alt { start_debug = true; }
                    }
                    if modifiers.ctrl && modifiers.shift && *key == Key::B { build_task = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::T { reopen_closed = true; }
                    else if modifiers.ctrl && !modifiers.shift && *key == Key::T { workspace_symbols = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::O { document_symbols = true; }
                    if modifiers.alt && modifiers.shift && *key == Key::F { format_document = true; }
                    if *key == Key::Escape {
                        if self.editor_context_menu.is_some() { self.editor_context_menu = None; consumed_escape = true; }
                        else if self.open_menu.is_some() { self.open_menu = None; consumed_escape = true; }
                        else if self.branch_menu_open { self.branch_menu_open = false; consumed_escape = true; }
                        self.editor_menu = None; self.tab_menu = None; self.explorer_menu = None;
                    }
                    if *key == Key::Escape && !consumed_escape && self.command_palette {
                        if self.theme_picker {
                            crate::theme::apply_theme(&self.theme_before_picker.clone());
                            self.theme_picker = false;
                        }
                        self.command_palette = false;
                    }
                }
            }
        }
        // egui's Emacs bindings delete text on Ctrl+H/K/U/W. The workbench
        // owns these keys, including both strokes of a Ctrl+K chord.
        if editor_owns_keys {
            ctx.input_mut(|i|i.events.retain(|event|match event {
                egui::Event::Key {key: Key::H|Key::K|Key::U|Key::W,modifiers,..} if modifiers.ctrl => false,
                egui::Event::Text(text) if chord_text.is_some_and(|key|text.eq_ignore_ascii_case(key))=>false,
                egui::Event::Copy|egui::Event::Cut if chord_clipboard=>false,
                _=>true,
            }));
        }
        for command in custom_commands {
            match command.as_str() {
                "workbench.action.showCommands" => { palette = true; palette_command_mode = true; }
                "workbench.action.quickOpen" => palette = true,
                "workbench.action.gotoLine" => go_line = true,
                "workbench.action.nextEditor" => next_tab = true,
                "workbench.action.previousEditor" => previous_tab = true,
                "workbench.action.files.save" => save = true,
                "workbench.action.files.saveAll" => save_all = true,
                "workbench.action.files.saveAs" => save_as = true,
                "workbench.action.closeActiveEditor" => close = true,
                "workbench.action.closeAllEditors" => self.close_all_editors(),
                "workbench.action.closeOtherEditors" => self.close_other_tabs(),
                "workbench.action.closeEditorsToTheRight" => self.close_tabs_to_right(),
                "workbench.action.customizeLayout" => self.toggle_layout_picker(ctx),
                "workbench.action.toggleSidebarVisibility" => sidebar = true,
                "workbench.action.togglePanel" => panel = true,
                "workbench.action.toggleAuxiliaryBar" => self.chat_visible = !self.chat_visible,
                "workbench.action.splitEditor" => split_editor = true,
                "workbench.action.terminal.toggleTerminal" => terminal_toggle = true,
                "workbench.action.terminal.focus" => { self.panel_visible = true; self.bottom_tab = 3; self.terminal_focused = true; }
                "workbench.action.focusPanel" => self.panel_visible = true,
                "workbench.action.terminal.new" => { self.create_terminal(); self.panel_visible = true; self.bottom_tab = 3; }
                "workbench.action.terminal.clear" => { if let Ok(mut parser) = self.terminal_parser.lock() { parser.process(b"\x1b[2J\x1b[H"); } self.terminal_write_bytes(b"\x0c"); }
                "workbench.action.terminal.restart" => self.restart_terminal(),
                "workbench.action.terminal.kill" => self.kill_active_terminal(),
                "workbench.action.terminal.focusNext" => { let count = self.terminal_sessions.len().max(self.active_terminal + 1); if count > 1 { self.switch_terminal((self.active_terminal + 1) % count); } }
                "workbench.action.terminal.focusPrevious" => { let count = self.terminal_sessions.len().max(self.active_terminal + 1); if count > 1 { self.switch_terminal((self.active_terminal + count - 1) % count); } }
                "workbench.action.terminal.split" => self.terminal_split = !self.terminal_split,
                "workbench.action.toggleStatusbarVisibility" => { let enabled = !self.custom_setting("workbench.statusBar.visible", true); self.custom_settings.insert("workbench.statusBar.visible".into(), enabled); self.save_user_settings(); }
                "workbench.action.zoomIn" => { self.zoom_level = (self.zoom_level + 1).min(8); self.save_user_settings(); }
                "workbench.action.zoomOut" => { self.zoom_level = (self.zoom_level - 1).max(-5); self.save_user_settings(); }
                "workbench.action.zoomReset" => { self.zoom_level = 0; self.save_user_settings(); }
                "workbench.action.gotoSymbol" => document_symbols = true,
                "workbench.action.showAllSymbols" => workspace_symbols = true,
                "editor.action.revealDefinition" => go_definition = true,
                "editor.action.goToImplementation" => go_implementation = true,
                "editor.action.peekDefinition" => peek_definition = true,
                "editor.action.referenceSearch.trigger" => find_references = true,
                "editor.action.rename" => rename_symbol = true,
                "editor.action.quickFix" => code_action = true,
                "editor.action.formatDocument" => format_document = true,
                "editor.action.commentLine" => toggle_comment = true,
                "editor.action.blockComment" => block_comment = true,
                "editor.action.indentLines" => indent_line = true,
                "editor.action.indentationToSpaces" => self.convert_indentation(true),
                "editor.action.indentationToTabs" => self.convert_indentation(false),
                "editor.action.transformToUppercase" => self.transform_selection_case(true),
                "editor.action.transformToLowercase" => self.transform_selection_case(false),
                "editor.action.joinLines" => self.join_lines_at_cursor(),
                "editor.action.duplicateSelection" => self.duplicate_selection_or_line(),
                "editor.action.sortLinesAscending" => self.sort_lines(true),
                "editor.action.sortLinesDescending" => self.sort_lines(false),
                "editor.action.trimTrailingWhitespace" => self.trim_trailing_whitespace(),
                "editor.action.jumpToBracket" => jump_bracket = true,
                "editor.action.triggerSuggest" => { self.completion_open = true; self.completion_explicit = true; self.completion_selected = 0; }
                "editor.action.selectAll" => self.select_all_pending = true,
                "editor.action.clipboardCopyAction" => self.editor_copy_selection(false),
                "editor.action.clipboardCutAction" => self.editor_copy_selection(true),
                "editor.action.clipboardPasteAction" => self.editor_paste(),
                "undo" | "redo" => self.step_history(command=="redo"),
                "editor.action.showHover" => self.keyboard_hover_until = Some(std::time::Instant::now()),
                "editor.action.triggerParameterHints" => {
                    if let Some(tab) = self.tabs.get(self.active_tab) {
                        if let Some(path) = tab.path.clone().filter(|path| path_lsp_language(path).is_some()) {
                            self.pending_lsp_signature = Some((path, tab.cursor_line, tab.cursor_col));
                        }
                    }
                }
                "editor.action.outdentLines" => outdent_line = true,
                "editor.action.deleteLines" => delete_line = true,
                "editor.action.copyLinesDownAction" => copy_line = Some(1),
                "editor.action.copyLinesUpAction" => copy_line = Some(-1),
                "editor.action.moveLinesDownAction" => move_line = Some(1),
                "editor.action.moveLinesUpAction" => move_line = Some(-1),
                "editor.action.startFindAction" => { self.begin_find(false); }
                "editor.action.startFindReplaceAction" => { self.begin_find(true); }
                "editor.action.insertLineAfter" => insert_line_below = true,
                "editor.action.insertLineBefore" => insert_line_above = true,
                "editor.action.addCursorDown" => add_cursor_direction = 1,
                "editor.action.addCursorUp" => add_cursor_direction = -1,
                "editor.action.addSelectionToNextFindMatch" => {
                    if self.editor_selection_len > 0 { self.select_next_occurrence_pending = true; } else { select_word = true; }
                }
                "editor.action.selectHighlights" => select_all_occurrences = true,
                "editor.action.undoCursor" => undo_cursor = true,
                "editor.action.smartSelect.expand" => expand_selection = true,
                "editor.action.smartSelect.shrink" => shrink_selection = true,
                "editor.action.expandLineSelection" => select_line = true,
                "editor.action.fold" => fold_region = true,
                "editor.action.unfold" => unfold_region = true,
                "editor.action.foldAll" => self.fold_all_regions(),
                "editor.action.unfoldAll" => self.unfold_all_regions(),
                "workbench.action.toggleZenMode" => self.toggle_zen_mode(),
                "workbench.action.toggleCenteredLayout" => self.toggle_centered_layout(),
                "workbench.action.toggleFullScreen" => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)))),
                "workbench.action.tasks.build" => build_task = true,
                "workbench.action.debug.start" => start_debug = true,
                "workbench.action.debug.run" => run_without_debug = true,
                "workbench.view.explorer" => { self.activity = Activity::Explorer; self.sidebar_visible = true; }
                "workbench.view.search" => self.show_search(false),
                "workbench.view.scm" => { self.activity = Activity::SourceControl; self.sidebar_visible = true; }
                "workbench.view.debug" => { self.activity = Activity::Run; self.sidebar_visible = true; }
                "workbench.view.extensions" => { self.activity = Activity::Extensions; self.sidebar_visible = true; }
                "workbench.action.openSettings" => settings = true,
                "workbench.action.openGlobalKeybindings" => keybindings = true,
                "workbench.action.newWindow" => new_window = true,
                "workbench.action.newUntitledFile" => new_file = true,
                "workbench.action.reopenClosedEditor" => reopen_closed = true,
                "git.stageAll" => { let _ = crate::quiet_command("git").args(["add", "-A"]).current_dir(&self.workspace).output(); self.git_status_dirty = true; }
                "git.unstageAll" => { let _ = crate::quiet_command("git").arg("reset").current_dir(&self.workspace).output(); self.git_status_dirty = true; }
                "git.stash" => { let _ = crate::quiet_command("git").args(["stash", "push", "-u"]).current_dir(&self.workspace).output(); self.git_status_dirty = true; }
                "git.stashPop" => { let _ = crate::quiet_command("git").args(["stash", "pop"]).current_dir(&self.workspace).output(); self.git_status_dirty = true; }
                "editor.action.toggleTabFocusMode" => {},
                _ => {
                    if !self.extension_host.execute_command(&command) { self.notify(format!("Unsupported keybinding command: {command}")); }
                },
            }
        }
        if select_word { self.select_word_pending = true; }
        if select_line { self.select_line_pending = true; }
        if expand_selection { self.expand_selection_pending = true; }
        if shrink_selection { self.shrink_selection_pending = true; }
        if clear_cursors {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.extra_cursors.clear();
                tab.extra_selections.clear();
            }
        }
        if undo_cursor {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                if tab.extra_selections.pop().is_none() { let _ = tab.extra_cursors.pop(); }
            }
        }
        if add_cursor_direction != 0 { self.add_cursor_direction(add_cursor_direction); }
        if select_all_occurrences { self.select_all_occurrences_pending = true; }
        if save { self.save_active(); }
        if go_definition { self.go_to_definition(); }
        if go_implementation { self.go_to_implementation(); }
        if peek_definition { self.peek_definition_at_cursor(); }
        if fold_region || unfold_region {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                let lines: Vec<&str> = tab.content.lines().collect();
                if let Some(target) = fold_target_line(&lines, tab.cursor_line, &tab.folded_lines) {
                    if fold_region && fold_region_end(&lines, target).is_some() { tab.folded_lines.insert(target); }
                    if unfold_region { tab.folded_lines.remove(&target); }
                }
            }
        }
        if format_document { self.format_active_document(); }
        if find_references { self.find_references(); }
        if rename_symbol { self.open_symbol_rename(); }
        if code_action { self.request_code_actions(); }
        if start_debug {
            if self.debug_active && self.debug_stopped { self.debug_control("continue"); }
            else if !self.debug_active { self.start_debugging(); }
        }
        if run_without_debug { self.run_without_debugging(); }
        if run_to_cursor { self.run_to_cursor(); }
        if build_task { self.run_build_task(); }
        if reopen_closed {
            if let Some(path) = self.closed_files.pop().filter(|path| path.is_file()) { self.open_file(path); }
        }
        if workspace_symbols {self.show_picker("#");}
        if document_symbols {self.show_picker("@");}
        if markdown_preview {
            self.toggle_markdown_preview(false);
        }
        match debug_action {
            1 if self.debug_active => self.debug_control("next"),
            2 if self.debug_active => self.debug_control("step"),
            3 if self.debug_active => self.debug_control("finish"),
            4 if self.debug_active => self.debug_control("restart"),
            5 if self.debug_active => self.debug_control("quit"),
            _ => {}
        }
        if breakpoint_toggle { self.toggle_breakpoint(); }
        if palette { self.show_picker(if palette_command_mode {">"} else {""}); }
        if let Some(menu) = menu_mnemonic { self.open_menu = Some(menu); self.mark_popup_open(ctx); }
        if self.open_menu.is_some() {
            let menu_order = ["File", "Edit", "Selection", "View", "Go", "Run", "..."];
            let mut nav = 0i32;
            ctx.input(|input| {
                if input.key_pressed(Key::ArrowRight) { nav = 1; }
                if input.key_pressed(Key::ArrowLeft) { nav = -1; }
            });
            if nav != 0 {
                if let Some(current) = self.open_menu {
                    if let Some(index) = menu_order.iter().position(|name| *name == current) {
                        let next = (index as i32 + nav).rem_euclid(menu_order.len() as i32) as usize;
                        self.open_menu = Some(menu_order[next]);
                        self.menu_selected = 0;
                        self.mark_popup_open(ctx);
                    }
                }
            }
        }
        if chord_k { self.ctrl_k_at = Some(std::time::Instant::now()); }
        if keybindings { self.open_keybindings(); self.ctrl_k_at = None; }
        if save_all { self.save_all(); self.ctrl_k_at = None; }
        if save_as { self.open_save_as_picker(); }
        if zoom_reset { self.zoom_level = 0; self.save_user_settings(); }
        if zoom_delta != 0 { self.zoom_level = (self.zoom_level + zoom_delta).clamp(-4, 8); self.save_user_settings(); }
        if new_window {
            if let Ok(exe) = std::env::current_exe() { let _ = crate::quiet_command(exe).spawn(); }
        }
        if keyboard_hover {
            if let Some(tab) = self.tabs.get(self.active_tab) {
                if let Some(path) = tab.path.clone().filter(|path| path_lsp_language(path).is_some()) {
                    if self.custom_setting("editor.hover.enabled", true) {
                        let hover_col = word_span_at(&tab.content, tab.cursor_line, tab.cursor_col).map(|(start, _, _)| start + 1).unwrap_or(tab.cursor_col);
                        self.pending_lsp_hover = Some((path, tab.cursor_line, hover_col));
                    }
                    self.keyboard_hover_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(4));
                    self.ctrl_k_at = None;
                }
            }
        }
        if sidebar { self.sidebar_visible = !self.sidebar_visible; }
        if panel { self.panel_visible = !self.panel_visible; }
        if close { let ix = self.active_tab; self.close_tab(ix); }
        if let Some(replacing)=workspace_search {self.show_search(replacing);}
        if new_file {self.new_untitled();}
        if explorer {self.focus_explorer(ctx);}
        if extensions { self.activity = Activity::Extensions; self.sidebar_visible = true; }
        if source_control { self.activity = Activity::SourceControl; self.sidebar_visible = true; }
        if run_view { self.activity = Activity::Run; self.sidebar_visible = true; }
        if terminal_toggle { self.toggle_terminal_panel(); }
        if let Some(tab) = bottom_panel_tab { self.panel_visible = true; self.bottom_tab = tab; }
        if next_tab && !self.tabs.is_empty() {self.select_tab((self.active_tab+1)%self.tabs.len());}
        if previous_tab && !self.tabs.is_empty() {self.select_tab((self.active_tab+self.tabs.len()-1)%self.tabs.len());}
        if self.ctrl_tab_switcher && !ctx.input(|i| i.modifiers.ctrl) {
            self.ctrl_tab_switcher = false;
            if let Some(&index)=self.tab_mru.get(self.ctrl_tab_selected) {self.select_tab(index);}
        }
        self.tab_mru.retain(|index| *index < self.tabs.len());
        if trim_whitespace { self.trim_trailing_whitespace(); }
        if block_comment { self.toggle_block_comment(); }
        if toggle_comment { self.toggle_active_line_comment(); }
        if delete_line { self.delete_active_line(); }
        if insert_line_below { self.insert_line_relative(true); }
        if insert_line_above { self.insert_line_relative(false); }
        if let Some(cut) = copy_empty_selection { self.copy_active_line_to_clipboard(cut); }
        if indent_line { self.indent_selection_lines(true); }
        if outdent_line { self.indent_selection_lines(false); }
        if let Some(direction) = copy_line { self.copy_active_line(direction); }
        if find_direction != 0 {
            if !self.find.visible {self.begin_find(false);}
            self.jump_to_find_match(find_direction);
        }
        if navigate_history != 0 { self.navigate_history(navigate_history); }
        if toggle_word_wrap { self.word_wrap = !self.word_wrap; self.save_user_settings(); }
        if split_editor { self.split_active_editor(); }
        if jump_bracket { self.go_to_bracket(); }
        if fullscreen {
            let enabled = !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(enabled));
        }
        if let Some(direction) = move_line { self.move_active_line(direction); }
        if settings { self.open_settings(); }
        if go_line {self.show_picker(":");}
        if let Some(index) = tab_number {
            if index == 1 && !self.editor_split {self.split_active_editor();}
            if index == 0 || (index == 1 && self.editor_split) {
                self.focused_editor_group = index;
                self.editor_focus_request = true;
                self.terminal_focused = false;
            }
        }
    }

    fn hover_response(ui: &mut Ui, rect: Rect, salt: &str) -> Response {
        ui.interact(rect, ui.scope_id().with(salt), Sense::click())
    }

    fn paint_hover(ui: &Ui, response: &Response, rect: Rect, radius: u8, alpha: u8) {
        let t = ui.ctx().animate_bool(response.id, response.hovered());
        if t > 0.01 {
            ui.painter().rect_filled(rect, CornerRadius::same(radius), overlay_alpha(alpha, t));
        }
    }

    fn draw_icon_button(ui: &mut Ui, rect: Rect, icon: char, salt: &str, active: bool) -> bool {
        Self::draw_icon_button_sized(ui, rect, icon, salt, active, 16.0)
    }

    fn draw_icon_button_sized(ui: &mut Ui, rect: Rect, icon: char, salt: &str, active: bool, size: f32) -> bool {
        let response = Self::hover_response(ui, rect, salt);
        let tooltip = match salt {
            "nav-0" => "Go Back",
            "nav-1" => "Go Forward",
            "layout-0" => "Customize Layout...",
            "reset-layout" => "Restore Defaults",
            "close-layout" => "Close (Escape)",
            "title-agent" => "Open Chat (Ctrl+Alt+I)",
            "layout-1" => "Toggle Primary Side Bar (Ctrl+B)",
            "layout-2" => "Toggle Panel",
            "layout-3" => "Toggle Secondary Side Bar (Ctrl+Alt+B)",
            "panel-maximize" => "Maximize Panel",
            "panel-close" => "Close Panel",
            "terminal-new" => "Create New Terminal",
            "terminal-clear" => "Clear Terminal",
            "replace-next" => "Replace Next",
            "replace-all-editor" => "Replace All",
            _ if salt.starts_with("find-mode-0") => "Match Case",
            _ if salt.starts_with("find-mode-1") => "Match Whole Word",
            _ if salt.starts_with("find-mode-2") => "Use Regular Expression",
            _ => "",
        };
        if !tooltip.is_empty() { response.clone().on_hover_text(tooltip); }
        Self::paint_hover(ui, &response, rect, 4, 0x18);
        if active {
            ui.painter().rect_filled(rect, CornerRadius::same(4), ACTIVE());
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon.to_string(),
            font(size),
            if active { FG() } else { FG_DIM() },
        );
        response.clicked()
    }

    fn text_button(ui: &mut Ui, rect: Rect, label: &str, salt: &str, primary: bool) -> bool {
        let response = Self::hover_response(ui, rect, salt);
        let t = ui.ctx().animate_bool(response.id, response.hovered());
        let sec_bg = Color32::from_rgb(0x31, 0x32, 0x33);
        let sec_hover = Color32::from_rgb(0x3e, 0x3f, 0x41);
        let fill = if primary { mix(BUTTON(), BUTTON_HOVER(), t) } else { mix(sec_bg, sec_hover, t) };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        let border = if primary { fill } else { INPUT_BORDER() };
        ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, border), StrokeKind::Inside);
        let face = match salt { "sign-in" => font(12.0), "chat-card-sign" => font(11.0), "welcome-sign" => bold(13.0), _ => font(11.5) };
        let color = if primary { Color32::WHITE } else { FG() };
        let painter = ui.painter().with_clip_rect(rect);
        painter.text(rect.center()-Vec2::Y, Align2::CENTER_CENTER, label, face, color);
        response.clicked()
    }

    fn draw_root(&mut self, ui: &mut Ui, rect: Rect) {
        let painter = ui.painter().clone();
        let window_focused = ui.input(|i| i.viewport().focused).unwrap_or(true);
        painter.rect_filled(rect, CornerRadius::ZERO, if window_focused { BG() } else { EDITOR_BG() });

        let title_h = if self.zen_mode && self.custom_setting("zenMode.hideActivityBar", true) { 0.0 } else { TITLE_H };
        if title_h > 0.0 { self.draw_titlebar(ui, Rect::from_min_size(rect.min, Vec2::new(rect.width(), TITLE_H))); }
        let mut y = rect.top() + title_h;
        if self.info_visible && !self.workspace_trusted && !self.zen_mode {
            self.draw_info_bar(ui, Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), INFO_H)));
            y += INFO_H;
        }
        let status_visible = self.custom_setting("workbench.statusBar.visible", true) && !self.zen_mode;
        let status_y = if status_visible { rect.bottom() - STATUS_H } else { rect.bottom() };
        let content = Rect::from_min_max(Pos2::new(rect.left(), y), Pos2::new(rect.right(), status_y));
        self.draw_workbench(ui, content);
        if self.editor_split && self.groups_swapped as usize!=self.focused_editor_group { self.swap_editor_groups(); }
        if status_visible { self.draw_statusbar(ui, Rect::from_min_max(Pos2::new(rect.left(), status_y), rect.max)); }
        self.draw_debug_toolbar(ui, content);
        self.draw_menu_overlay(ui, rect);
        self.draw_ctrl_tab_switcher(ui, rect);
        self.draw_editor_context_menu(ui, rect);
        self.draw_confirm_replace_all(ui, rect);
        self.draw_confirm_discard(ui, rect);
        self.draw_confirm_git_sync(ui, rect);
        self.draw_breakpoint_condition_dialog(ui, rect);
        ui.ctx().animate_bool(ui.scope_id().with("folder-dialog"), self.folder_dialog_open);
        ui.ctx().animate_bool(ui.scope_id().with("about-dialog"), self.about_open);
        ui.ctx().animate_bool(ui.scope_id().with("trust-dialog"), self.trust_dialog_open);
        ui.ctx().animate_bool(ui.scope_id().with("keybinding-edit-dialog"), self.keybinding_edit.is_some());
        ui.ctx().animate_bool(ui.scope_id().with("git-sync-dialog"), self.confirm_git_sync);
        ui.ctx().animate_bool(ui.scope_id().with("breakpoint-condition-dialog"), self.breakpoint_condition_edit.is_some());
        self.draw_explorer_menu(ui, rect);
        self.draw_chat_menu(ui, rect);
        self.draw_symbol_rename(ui, rect);
        self.draw_code_actions(ui, rect);
        self.draw_peek_definition(ui, rect);
        self.draw_peek_references(ui, rect);
        self.draw_marker_navigation_widget(ui, rect);
        self.draw_hierarchy_panel(ui, rect);
        self.draw_git_branch_picker(ui, rect);
        self.draw_floating_debug_toolbar(ui, rect);
        self.draw_accounts_menu(ui, rect);
        self.draw_remote_menu(ui, rect);
        self.draw_inline_chat(ui, rect);
        self.draw_profile_picker(ui, rect);
        self.draw_merge_editor(ui, rect);
        self.draw_terminal_profile_menu(ui, rect);
        self.draw_screencast_overlay(ui, rect);
        self.draw_comment_thread_widget(ui, rect);
        self.draw_color_picker(ui, rect);
        self.draw_breadcrumb_file_menu(ui, rect);
        self.draw_tab_menu(ui, rect);
        self.draw_folder_dialog(ui, rect);
        self.draw_keybinding_edit_modal(ui, rect);
        self.draw_about_dialog(ui, rect);
        self.draw_trust_dialog(ui, rect);
        self.draw_confirm_close(ui, rect);
        self.draw_delete_dialog(ui, rect);
        self.draw_task_picker(ui, rect);
        self.draw_extension_ui_requests(ui, rect);
        self.draw_notifications(ui, rect);
        self.draw_notification_center(ui, rect);
        self.draw_command_palette(ui, rect);
        self.draw_layout_picker(ui, rect);
    }

    fn draw_extension_ui_requests(&mut self, ui: &mut Ui, root: Rect) {
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let width = 590.0_f32.min(root.width() - 120.0);
        let x = root.center().x - width / 2.0;
        let y = root.top() + 5.0;
        if let Some((extension, id, prompt, mut value)) = self.extension_input_box.take() {
            let height = if prompt.is_empty() { 62.0 } else { 82.0 };
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
            ui.painter().rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
            ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
            let mut text_y = rect.top() + 10.0;
            if !prompt.is_empty() {
                ui.painter().text(Pos2::new(rect.left() + 10.0, text_y + 8.0), Align2::LEFT_CENTER, &prompt, font(11.0), FG_DIM());
                text_y += 20.0;
            }
            let input = Rect::from_min_size(Pos2::new(rect.left() + 8.0, text_y), Vec2::new(rect.width() - 16.0, 28.0));
            ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(7.0, 4.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                let response = ui.add(egui::TextEdit::singleline(&mut value).frame(Frame::NONE).margin(Margin::ZERO).font(font(12.5)).text_color(FG()).desired_width(input.width()));
                response.request_focus();
            });
            ui.painter().rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
            if enter || escape {
                let result = if enter { serde_json::Value::String(value) } else { serde_json::Value::Null };
                self.extension_host.send_to(&extension, &serde_json::json!({"type":"uiResult","id":id,"value":result}));
            } else {
                self.extension_input_box = Some((extension, id, prompt, value));
            }
            return;
        }
        if let Some((extension, id, items, mut selected)) = self.extension_quick_pick.take() {
            let visible = items.len().min(10);
            let height = 36.0 + visible as f32 * 22.0 + 5.0;
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
            ui.painter().rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
            ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
            if ui.input(|i| i.key_pressed(Key::ArrowDown)) { selected = (selected + 1).min(items.len().saturating_sub(1)); }
            if ui.input(|i| i.key_pressed(Key::ArrowUp)) { selected = selected.saturating_sub(1); }
            let mut chosen = None;
            for (index, item) in items.iter().enumerate().take(10) {
                let row = Rect::from_min_size(Pos2::new(rect.left() + 3.0, rect.top() + 34.0 + index as f32 * 22.0), Vec2::new(rect.width() - 6.0, 22.0));
                if index == selected { ui.painter().rect_filled(row, CornerRadius::ZERO, BUTTON()); }
                let response = Self::hover_response(ui, row, &format!("extension-pick-{index}"));
                if response.hovered() { selected = index; }
                ui.painter().text(row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, item, font(12.0), FG());
                if response.clicked() { chosen = Some(index); }
            }
            ui.painter().text(Pos2::new(rect.left() + 10.0, rect.top() + 17.0), Align2::LEFT_CENTER, "Select an option", font(11.0), FG_DIM());
            if enter { chosen = Some(selected); }
            if escape || chosen.is_some() {
                let result = chosen.map(|index| serde_json::json!(index)).unwrap_or(serde_json::Value::Null);
                self.extension_host.send_to(&extension, &serde_json::json!({"type":"uiResult","id":id,"value":result}));
            } else {
                self.extension_quick_pick = Some((extension, id, items, selected));
            }
        }
    }

    fn draw_debug_toolbar(&mut self, ui: &mut Ui, content: Rect) {
        if !self.debug_active { return; }
        let first = if self.debug_stopped { (icons::DEBUG_CONTINUE, "continue", "continue") } else { (icons::DEBUG_PAUSE, "pause", "pause") };
        let items = [first, (icons::DEBUG_STEP_OVER, "step-over", "next"), (icons::DEBUG_STEP_INTO, "step-into", "step"), (icons::DEBUG_STEP_OUT, "step-out", "finish"), (icons::DEBUG_RESTART, "restart", "restart"), (icons::DEBUG_STOP, "stop", "quit")];
        let width = items.len() as f32 * 31.0 + 8.0;
        let rect = Rect::from_min_size(Pos2::new(content.center().x - width / 2.0, content.top() + 7.0), Vec2::new(width, 29.0));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut command = None;
        for (index, (icon, salt, gdb_command)) in items.iter().enumerate() {
            let button = Rect::from_min_size(Pos2::new(rect.left() + 4.0 + index as f32 * 31.0, rect.top() + 3.0), Vec2::new(28.0, 23.0));
            let response = Self::hover_response(ui, button, &format!("debug-{salt}"));
            Self::paint_hover(ui, &response, button, 4, 0x18);
            let color = if *salt == "stop" { Color32::from_rgb(0xf4, 0x87, 0x71) } else { FG() };
            p.text(button.center(), Align2::CENTER_CENTER, icon.to_string(), font(13.5), color);
            if response.clicked() { command = Some(*gdb_command); }
        }
        if let Some(command) = command { self.debug_control(command); }
    }

    fn toggle_zen_mode(&mut self) {
        self.zen_mode = !self.zen_mode;
        if self.custom_setting("zenMode.fullScreen", true) { self.zen_fullscreen_request = true; }
    }

    fn toggle_centered_layout(&mut self) {
        self.centered_layout = !self.centered_layout;
    }

    fn draw_editor_groups(&mut self, ui: &mut Ui, mut editor_rect: Rect) {
        if (self.centered_layout || (self.zen_mode && self.custom_setting("zenMode.centerLayout", true))) && editor_rect.width() > 1010.0 {
            let content_width = 980.0;
            let left = editor_rect.center().x - content_width * 0.5;
            editor_rect = Rect::from_min_max(Pos2::new(left, editor_rect.top()), Pos2::new(left + content_width, editor_rect.bottom()));
            ui.painter().line_segment([editor_rect.left_top(), editor_rect.left_bottom()], Stroke::new(1.0, BORDER()));
            ui.painter().line_segment([editor_rect.right_top(), editor_rect.right_bottom()], Stroke::new(1.0, BORDER()));
        }
        if self.editor_split {
            let ratio = self.editor_split_ratio.clamp(0.15, 0.85);
            let (first_rect, second_rect, sash_rect, sep_a, sep_b) = if self.editor_split_horizontal {
                let split_y = editor_rect.top() + editor_rect.height() * ratio;
                let top = Rect::from_min_max(editor_rect.min, Pos2::new(editor_rect.right(), split_y));
                let bot = Rect::from_min_max(Pos2::new(editor_rect.left(), split_y), editor_rect.max);
                let sash = Rect::from_min_max(Pos2::new(editor_rect.left(), split_y - 3.0), Pos2::new(editor_rect.right(), split_y + 3.0));
                (top, bot, sash, Pos2::new(editor_rect.left(), split_y), Pos2::new(editor_rect.right(), split_y))
            } else {
                let split_x = editor_rect.left() + editor_rect.width() * ratio;
                let left = Rect::from_min_max(editor_rect.min, Pos2::new(split_x, editor_rect.bottom()));
                let right = Rect::from_min_max(Pos2::new(split_x, editor_rect.top()), editor_rect.max);
                let sash = Rect::from_min_max(Pos2::new(split_x - 3.0, editor_rect.top()), Pos2::new(split_x + 3.0, editor_rect.bottom()));
                (left, right, sash, Pos2::new(split_x, editor_rect.top()), Pos2::new(split_x, editor_rect.bottom()))
            };
            let sash_resp = ui.interact(sash_rect, ui.scope_id().with("editor-split-sash"), Sense::click_and_drag());
            if sash_resp.double_clicked() {self.editor_split_ratio=0.5;}
            if sash_resp.hovered() || sash_resp.dragged() {
                ui.ctx().set_cursor_icon(if self.editor_split_horizontal { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::ResizeHorizontal });
            }
            if sash_resp.dragged() {
                if let Some(pos)=sash_resp.interact_pointer_pos(){
                    self.editor_split_ratio=if self.editor_split_horizontal {
                        ((pos.y-editor_rect.top())/editor_rect.height().max(1.)).clamp(0.15,0.85)
                    } else {
                        ((pos.x-editor_rect.left())/editor_rect.width().max(1.)).clamp(0.15,0.85)
                    };
                }
            }
            let focus_right = self.groups_swapped;
            if focus_right {
                self.swap_editor_groups();
                self.draw_group_clipped(ui, first_rect, 0);
                self.swap_editor_groups();
            } else {
                self.draw_group_clipped(ui, first_rect, 0);
            }
            ui.painter().line_segment([sep_a, sep_b], Stroke::new(1.0, if sash_resp.hovered() || sash_resp.dragged() { ACCENT() } else { BORDER() }));
            if focus_right {
                self.draw_group_clipped(ui, second_rect, 1);
            } else {
                self.swap_editor_groups();
                self.draw_group_clipped(ui, second_rect, 1);
                self.swap_editor_groups();
            }
        } else {
            self.draw_group_clipped(ui, editor_rect, self.focused_editor_group);
        }
    }

    fn draw_activity_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, BG());
        vline(&p, rect, rect.right() - 0.5, HOVER());
        let items = [
            (icons::FILES, Activity::Explorer, "Explorer (Ctrl+Shift+E)"),
            (icons::SEARCH, Activity::Search, "Search (Ctrl+Shift+F)"),
            (icons::SOURCE_CONTROL, Activity::SourceControl, "Source Control (Ctrl+Shift+G)"),
            (icons::RUN, Activity::Run, "Run and Debug (Ctrl+Shift+D)"),
            (icons::EXTENSIONS, Activity::Extensions, "Extensions (Ctrl+Shift+X)"),
            (icons::BEAKER, Activity::Testing, "Testing"),
        ];
        for (i, (icon, activity, tooltip)) in items.iter().enumerate() {
            if *activity == Activity::Testing && self.test_items.is_empty() && self.activity!=Activity::Testing && !self.custom_setting("testing.alwaysShowTestExplorer",false) { continue; }
            let r = Rect::from_min_size(Pos2::new(rect.left() + 8.0, rect.top() + 4.0 + i as f32 * 44.0), Vec2::splat(36.0));
            if r.bottom() > rect.bottom()-84. {break;}
            let active = self.activity == *activity && self.sidebar_visible;
            let response = Self::hover_response(ui, r, &format!("activity-{i}")).on_hover_text(*tooltip);
            let t = ui.ctx().animate_bool(response.id.with("activity-active"), active);
            if t > 0.01 {
                p.rect_filled(r.shrink(2.0), CornerRadius::same(5), mix(BG(), ACTIVE(), t));
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 4.0, r.top() + 1.0), Vec2::new(1.0, r.height() - 2.0)), CornerRadius::ZERO, mix(BG(), HOVER(), t));
            }
            Self::paint_hover(ui, &response, r.shrink(2.0), 7, 0x10);
            p.text(r.center() + Vec2::new(0.0, 0.5), Align2::CENTER_CENTER, icon.to_string(), font(24.0), if active { FG_BRIGHT() } else { FG_DIM() });
            if *activity == Activity::SourceControl {
                let change_count = self.git_status().lines().count();
                if change_count > 0 {
                    let badge = Rect::from_center_size(Pos2::new(r.right() - 7.0, r.bottom() - 7.0), Vec2::new(16.0, 14.0));
                    p.rect_filled(badge, CornerRadius::same(7), ACCENT());
                    p.text(badge.center() + Vec2::new(0.0, -0.5), Align2::CENTER_CENTER, change_count.min(99).to_string(), font(8.5), Color32::WHITE);
                }
            }
            if response.clicked() {
                if self.activity == *activity {
                    self.sidebar_visible = !self.sidebar_visible;
                } else {
                    self.activity = *activity;
                    self.sidebar_visible = true;
                }
                if self.sidebar_visible && self.activity==Activity::Search {self.show_search(false);}
                if self.sidebar_visible && self.activity==Activity::Explorer {self.focus_explorer(ui.ctx());}
                else {self.explorer.focused=false;}
            }
        }
        for (i, icon) in [icons::ACCOUNT, icons::SETTINGS_GEAR].iter().enumerate() {
            let top = rect.bottom() - 84.0 + i as f32 * 44.0;
            let r = Rect::from_min_size(Pos2::new(rect.left() + 8.0, top+1.), Vec2::splat(36.0));
            if Self::draw_icon_button_sized(ui, r, *icon, &format!("activity-bottom-{i}"), false, 24.0) {
                if i == 0 { self.accounts_menu_open = !self.accounts_menu_open; self.remote_menu_open = false; self.mark_popup_open(ui.ctx()); }
                if i == 1 { self.open_menu = Some("gear"); self.accounts_menu_open = false; self.mark_popup_open(ui.ctx()); }
            }
        }
    }

    fn draw_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let radius = if self.str_setting("workbench.sideBar.location", "left") == "right" {
            CornerRadius { nw: FLOATING_PANEL_RADIUS, ne: 0, sw: FLOATING_PANEL_RADIUS, se: 0 }
        } else { CornerRadius { nw: 0, ne: FLOATING_PANEL_RADIUS, sw: 0, se: FLOATING_PANEL_RADIUS } };
        p.rect_filled(rect, radius, BG());
        p.rect_stroke(rect, radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        match self.activity {
            Activity::Explorer => self.draw_explorer(ui, rect),
            Activity::Search => self.draw_search_sidebar(ui, rect),
            Activity::SourceControl => self.draw_source_control_sidebar(ui, rect),
            Activity::Run => self.draw_run_sidebar(ui, rect),
            Activity::Extensions => self.draw_extensions_sidebar(ui, rect),
            Activity::Testing => self.draw_testing_sidebar(ui, rect),
        }
    }

    fn launch_configurations(&self) -> Vec<LaunchConfiguration> {
        let Ok(text) = fs::read_to_string(self.workspace.join(".vscode/launch.json")) else { return Vec::new(); };
        let stripped = strip_jsonc(&text);
        let Some(trailing_commas) = regex::Regex::new(r",\s*([}\]])").ok() else { return Vec::new(); };
        let cleaned = trailing_commas.replace_all(&stripped, "$1");
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&cleaned) else { return Vec::new(); };
        let Some(configurations) = value.get("configurations").and_then(serde_json::Value::as_array) else { return Vec::new(); };
        let mut out = Vec::new();
        for (index, configuration) in configurations.iter().enumerate() {
            let Some(program) = configuration.get("program").or_else(|| configuration.get("runtimeExecutable")).and_then(serde_json::Value::as_str) else { continue; };
            let args = configuration.get("args").and_then(serde_json::Value::as_array)
                .map(|args| args.iter().filter_map(serde_json::Value::as_str).map(|arg| self.substitute_variables(arg)).collect())
                .unwrap_or_default();
            let name = configuration.get("name").and_then(serde_json::Value::as_str).unwrap_or("Debug").to_string();
            let pre_launch = configuration.get("preLaunchTask").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
            let cwd = configuration.get("cwd").and_then(serde_json::Value::as_str).map(|cwd| self.substitute_variables(cwd)).unwrap_or_else(|| self.workspace.to_string_lossy().to_string());
            out.push(LaunchConfiguration {
                name: if name.is_empty() { format!("Configuration {}", index + 1) } else { name },
                program: self.substitute_variables(program),
                args,
                pre_launch,
                cwd,
                kind: configuration.get("type").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
                request: configuration.get("request").and_then(serde_json::Value::as_str).unwrap_or("launch").to_string(),
                raw: configuration.clone(),
            });
        }
        out
    }

    fn create_or_open_launch_json(&mut self) {
        let vscode_dir = self.workspace.join(".vscode");
        let launch_path = vscode_dir.join("launch.json");
        if !launch_path.exists() {
            let _ = fs::create_dir_all(&vscode_dir);
            let target = self.debug_target().unwrap_or_else(|| "target/debug/app".to_string());
            let name = target.rsplit('/').next().unwrap_or("app");
            let launch = serde_json::json!({
                "version": "0.2.0",
                "configurations": [{
                    "name": format!("Debug {name}"),
                    "type": "gdb",
                    "request": "launch",
                    "program": format!("${{workspaceFolder}}/{target}"),
                    "args": [],
                    "cwd": "${workspaceFolder}",
                    "preLaunchTask": "cargo build"
                }]
            });
            let _ = fs::write(&launch_path, format!("{}\n", serde_json::to_string_pretty(&launch).unwrap_or_default()));
        }
        let tasks_path = vscode_dir.join("tasks.json");
        if !tasks_path.exists() {
            let tasks = serde_json::json!({
                "version": "2.0.0",
                "tasks": [{
                    "label": "cargo build",
                    "type": "shell",
                    "command": "cargo build",
                    "group": "build",
                    "problemMatcher": ["$rustc"]
                }]
            });
            let _ = fs::write(&tasks_path, format!("{}\n", serde_json::to_string_pretty(&tasks).unwrap_or_default()));
        }
        self.refresh_files();
        if launch_path.is_file() { self.open_file(launch_path); }
    }

    fn substitute_variables(&self, text: &str) -> String {
        let mut out = workspace_substitute(text, &self.workspace)
            .replace("${workspaceFolderBasename}", &self.workspace_name);
        if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()) {
            let file = path.to_string_lossy().to_string();
            let basename = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let extension = path.extension().map(|value| format!(".{}", value.to_string_lossy())).unwrap_or_default();
            let dirname = path.parent().unwrap_or(&self.workspace).to_string_lossy().to_string();
            let relative = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let relative_dirname = Path::new(&relative).parent().map(|value| value.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            out = out.replace("${fileBasenameNoExtension}", &stem)
                .replace("${fileBasename}", &basename)
                .replace("${fileDirname}", &dirname)
                .replace("${fileExtname}", &extension)
                .replace("${relativeFileDirname}", &relative_dirname)
                .replace("${relativeFile}", &relative)
                .replace("${file}", &file);
        }
        if let Some(tab) = self.tabs.get(self.active_tab) {
            out = out.replace("${lineNumber}", &(tab.cursor_line + 1).to_string())
                .replace("${columnNumber}", &(tab.cursor_col + 1).to_string());
        }
        while let Some(start) = out.find("${env:") {
            let Some(end) = out[start + 6..].find('}').map(|index| start + 6 + index) else { break; };
            let name = out[start + 6..end].to_string();
            let value = std::env::var(&name).unwrap_or_default();
            out.replace_range(start..=end, &value);
        }
        out
    }

    fn launch_configuration(&self) -> Option<LaunchConfiguration> {
        let configurations = self.launch_configurations();
        configurations.get(self.launch_configuration_selected.min(configurations.len().saturating_sub(1))).cloned()
    }

    fn debug_target(&self) -> Option<String> {
        let manifest = fs::read_to_string(self.workspace.join("Cargo.toml")).ok()?;
        let name = manifest.lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("name").and_then(|rest| rest.split_once('=')).and_then(|(_, value)| value.trim().trim_matches('"').split_whitespace().next().map(str::to_string)))?;
        Some(format!("target/debug/{name}"))
    }

    fn debug_command(&self) -> String {
        let launch = self.launch_configuration();
        let Some(target) = launch.as_ref().map(|configuration| configuration.program.clone()).or_else(|| self.debug_target()) else { return "echo No Cargo binary target found".to_string(); };
        let mut args = vec!["gdb".to_string(), "-q".to_string()];
        for (path, lines) in &self.breakpoints {
            let display_path = path.strip_prefix(&self.workspace).unwrap_or(path);
            for line in lines {
                args.push("-ex".to_string());
                args.push(shlex_quote(&format!("break {}:{}", display_path.display(), line)));
            }
        }
        args.push("-ex".to_string());
        args.push(shlex_quote("run"));
        args.push("--args".to_string());
        args.push(shlex_quote(&target));
        let mut pre_launch = String::new();
                let mut cwd = self.workspace.to_string_lossy().to_string();
        if let Some(configuration) = launch {
            args.extend(configuration.args.iter().map(|arg| shlex_quote(arg)));
            pre_launch = configuration.pre_launch;
            cwd = configuration.cwd;
        }
        let build = if pre_launch.is_empty() {
            if self.workspace.join("Cargo.toml").exists() { "cargo build".to_string() } else { String::new() }
        } else {
            self.task_configurations().into_iter().find(|(label, _)| *label == pre_launch).map(|(_, command)| command).unwrap_or_else(|| {
                if self.workspace.join("Cargo.toml").exists() { "cargo build".to_string() } else { String::new() }
            })
        };
        let command = if build.is_empty() { args.join(" ") } else { format!("{} && {}", build, args.join(" ")) };
        format!("cd {} && {}", shlex_quote(&cwd), command)
    }

    fn task_configurations(&self) -> Vec<(String, String)> {
        let Ok(text) = fs::read_to_string(self.workspace.join(".vscode/tasks.json")) else { return self.detected_task_configurations(); };
        let stripped = strip_jsonc(&text);
        let Some(trailing_commas) = regex::Regex::new(r",\s*([}\]])").ok() else { return Vec::new(); };
        let cleaned = trailing_commas.replace_all(&stripped, "$1");
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&cleaned) else { return Vec::new(); };
        let Some(tasks) = value.get("tasks").and_then(serde_json::Value::as_array) else { return Vec::new(); };
        let mut out = Vec::new();
        for (index, task) in tasks.iter().enumerate() {
            let Some(command) = task.get("command").and_then(serde_json::Value::as_str) else { continue; };
            let mut parts = vec![self.substitute_variables(command)];
            if let Some(args) = task.get("args").and_then(serde_json::Value::as_array) {
                parts.extend(args.iter().filter_map(serde_json::Value::as_str).map(|arg| shlex_quote(&self.substitute_variables(arg))));
            }
            let label = task.get("label").and_then(serde_json::Value::as_str).unwrap_or("task").to_string();
            out.push((if label.is_empty() { format!("Task {}", index + 1) } else { label }, parts.join(" ")));
        }
        if self.workspace.join("Cargo.toml").exists() {
            for (name, command) in [("build", "cargo build"), ("check", "cargo check"), ("test", "cargo test"), ("run", "cargo run"), ("clippy", "cargo clippy")] {
                let label = format!("cargo: {name}");
                if !out.iter().any(|(existing, _)| *existing == label) { out.push((label, command.to_string())); }
            }
        }
        if let Ok(text) = fs::read_to_string(self.workspace.join("package.json")) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(scripts) = value.get("scripts").and_then(serde_json::Value::as_object) {
                    for name in scripts.keys() {
                        let label = format!("npm: {name}");
                        if !out.iter().any(|(existing, _)| *existing == label) { out.push((label, format!("npm run {name}"))); }
                    }
                }
            }
        }
        out
    }

    fn detected_task_configurations(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if self.workspace.join("Cargo.toml").exists() {
            for (name, command) in [("build", "cargo build"), ("check", "cargo check"), ("test", "cargo test"), ("run", "cargo run"), ("clippy", "cargo clippy")] {
                out.push((format!("cargo: {name}"), command.to_string()));
            }
        }
        out
    }

    fn run_task_command(&mut self, command: String) {
        if !self.workspace_trusted {
            self.notify("Trust this workspace to run tasks");
            return;
        }
        self.task_diagnostics.clear();
        self.panel_visible = true;
        self.bottom_tab = 3;
        self.terminal_write_line(&command);
    }

    fn task_command(&self, wanted_group: &str) -> Option<String> {
        let text = fs::read_to_string(self.workspace.join(".vscode/tasks.json")).ok()?;
        let stripped = strip_jsonc(&text);
        let trailing_commas = regex::Regex::new(r",\s*([}\]])").ok()?;
        let cleaned = trailing_commas.replace_all(&stripped, "$1");
        let value: serde_json::Value = serde_json::from_str(&cleaned).ok()?;
        let tasks = value.get("tasks").and_then(serde_json::Value::as_array)?;
        let matches_group = |task: &serde_json::Value| {
            match task.get("group") {
                Some(group) if group.as_str() == Some(wanted_group) => true,
                Some(group) => group.get("kind").and_then(serde_json::Value::as_str) == Some(wanted_group),
                None => false,
            }
        };
        let task = tasks.iter().find(|task| {
            matches_group(task) && task.get("group").and_then(|group| group.get("isDefault")).and_then(serde_json::Value::as_bool).unwrap_or(false)
        }).or_else(|| tasks.iter().find(|task| matches_group(task))).or_else(|| tasks.first())?;
        let command = task.get("command").and_then(serde_json::Value::as_str)?;
        let mut parts = vec![self.substitute_variables(command)];
        if let Some(args) = task.get("args").and_then(serde_json::Value::as_array) {
            parts.extend(args.iter().filter_map(serde_json::Value::as_str).map(|arg| shlex_quote(&self.substitute_variables(arg))));
        }
        Some(parts.join(" "))
    }

    fn package_script(&self, name: &str) -> Option<String> {
        let text = fs::read_to_string(self.workspace.join("package.json")).ok()?;
        let value = serde_json::from_str::<serde_json::Value>(&text).ok()?;
        value.get("scripts")?.get(name)?.as_str()?;
        Some(format!("npm run {name}"))
    }

    fn run_test_task(&mut self) {
        if !self.workspace_trusted {
            self.notify("Trust this workspace to run test tasks");
            return;
        }
        self.panel_visible = true;
        self.bottom_tab = 3;
        let command = self.task_command("test")
            .or_else(|| self.workspace.join("Cargo.toml").exists().then(|| "cargo test".to_string()))
            .or_else(|| self.package_script("test"))
            .unwrap_or_else(|| "echo No test task configured".to_string());
        self.terminal_write_line(&command);
    }

    fn run_build_task(&mut self) {
        if !self.workspace_trusted {
            self.notify("Trust this workspace to run build tasks");
            return;
        }
        self.panel_visible = true;
        self.bottom_tab = 3;
        let command = self.task_command("build")
            .or_else(|| self.workspace.join("Cargo.toml").exists().then(|| "cargo build".to_string()))
            .or_else(|| self.package_script("build"))
            .unwrap_or_else(|| "echo No build task configured".to_string());
        self.terminal_write_line(&command);
    }

    fn run_without_debugging(&mut self) {
        if !self.workspace_trusted {
            self.notify("Trust this workspace to run programs");
            return;
        }
        self.panel_visible = true;
        self.bottom_tab = 3;
        let command = if let Some(configuration) = self.launch_configuration() {
            format!("cd {} && {} {}", shlex_quote(&configuration.cwd), shlex_quote(&configuration.program), configuration.args.iter().map(|arg| shlex_quote(arg)).collect::<Vec<_>>().join(" "))
        } else if self.workspace.join("Cargo.toml").exists() {
            "cargo run".to_string()
        } else {
            "echo Nothing to run".to_string()
        };
        self.terminal_write_line(&command);
    }

    fn start_dap_debugging(&mut self, launch: Option<LaunchConfiguration>, program_path: PathBuf, args: Vec<String>, cwd: PathBuf) {
        #[cfg(windows)]
        let python = "python";
        #[cfg(not(windows))]
        let python = "python3";
        let adapter_args = vec!["-m".to_string(), "debugpy.adapter".to_string()];
        let mut client = match crate::dap::DapClient::spawn(python, &adapter_args, &cwd) {
            Ok(client) => client,
            Err(error) => {
                self.notify(format!("Python debugger could not start: {error}"));
                self.output_log.push("Install debugpy with: python3 -m pip install debugpy".into());
                return;
            }
        };
        let mut launch_arguments = launch.as_ref().and_then(|configuration| configuration.raw.as_object().cloned()).map(serde_json::Value::Object).unwrap_or_else(|| serde_json::json!({}));
        if let Some(object) = launch_arguments.as_object_mut() {
            object.insert("program".into(), serde_json::Value::String(program_path.to_string_lossy().to_string()));
            object.insert("args".into(), serde_json::json!(args));
            object.insert("cwd".into(), serde_json::Value::String(cwd.to_string_lossy().to_string()));
            object.entry("console".to_string()).or_insert_with(|| serde_json::Value::String("internalConsole".into()));
            object.entry("justMyCode".to_string()).or_insert_with(|| serde_json::Value::Bool(true));
        }
        self.dap_launch_is_attach = launch.as_ref().is_some_and(|configuration| configuration.request == "attach");
        self.dap_launch_arguments = Some(launch_arguments);
        client.initialize();
        self.dap_client = Some(client);
        self.dap_configuration_done = false;
        self.dap_thread_id = None;
        self.dap_frame_id = None;
        self.debug_active = true;
        self.debug_stopped = false;
        self.panel_visible = true;
        self.bottom_tab = 2;
        self.output_log.push("Starting Python debugger...".into());
    }

    fn start_debugging(&mut self) {
        if !self.workspace_trusted {
            self.notify("Trust this workspace to start debugging");
            return;
        }
        if self.debug_client.is_some() || self.debug_start_rx.is_some() {
            self.notify("A debug session is already active");
            return;
        }
        let launch = self.launch_configuration();
        let program_text = launch.as_ref().map(|configuration| configuration.program.clone()).or_else(|| self.debug_target());
        let Some(program_text) = program_text else {
            self.notify("Nothing to debug: create a launch configuration or Cargo binary target");
            return;
        };
        let cwd = launch.as_ref().map(|configuration| PathBuf::from(&configuration.cwd)).filter(|path| path.is_absolute()).unwrap_or_else(|| self.workspace.clone());
        let args = launch.as_ref().map(|configuration| configuration.args.clone()).unwrap_or_default();
        let pre_launch = launch.as_ref().map(|configuration| configuration.pre_launch.clone()).unwrap_or_default();
        let program_path = {
            let path = PathBuf::from(program_text);
            if path.is_absolute() { path } else { cwd.join(path) }
        };
        let use_dap = launch.as_ref().is_some_and(|configuration| matches!(configuration.kind.as_str(), "python" | "debugpy"))
            || program_path.extension().is_some_and(|extension| extension == "py");
        if use_dap {
            self.start_dap_debugging(launch.clone(), program_path, args, cwd);
            return;
        }
        let disabled_breakpoints = &self.disabled_breakpoints;
        let breakpoint_conditions = &self.breakpoint_conditions;
        let breakpoints = self.breakpoints.iter()
            .flat_map(|(path, lines)| lines.iter().filter(move |line| !disabled_breakpoints.get(path).is_some_and(|disabled| disabled.contains(*line))).map(move |line| {
                (path.to_string_lossy().to_string(), *line, breakpoint_conditions.get(path).and_then(|conditions| conditions.get(line)).cloned().unwrap_or_default())
            }))
            .collect::<Vec<_>>();
        let function_breakpoints = self.function_breakpoints.clone();
        let workspace = self.workspace.clone();
        let cargo_workspace = workspace.join("Cargo.toml").exists() && launch.is_none();
        let task_command = if pre_launch.is_empty() { None } else {
            self.task_configurations().into_iter().find(|(label, _)| *label == pre_launch).map(|(_, command)| command)
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut logs = Vec::new();
            let build = task_command.or_else(|| cargo_workspace.then(|| "cargo build".to_string()));
            if let Some(build) = build {
                logs.push(format!("$ {build}"));
                #[cfg(windows)]
                let mut command = crate::quiet_command("cmd");
                #[cfg(windows)]
                command.args(["/C", &build]);
                #[cfg(not(windows))]
                let mut command = crate::quiet_command("sh");
                #[cfg(not(windows))]
                command.args(["-c", &build]);
                match command.current_dir(&cwd).output() {
                    Ok(output) => {
                        logs.extend(String::from_utf8_lossy(&output.stdout).lines().take(40).map(str::to_string));
                        logs.extend(String::from_utf8_lossy(&output.stderr).lines().take(40).map(str::to_string));
                        if !output.status.success() {
                            let _ = tx.send((Err("build failed; debug session not started".into()), logs));
                            return;
                        }
                    }
                    Err(error) => {
                        let _ = tx.send((Err(format!("build could not be started: {error}")), logs));
                        return;
                    }
                }
            }
            if !program_path.is_file() {
                let _ = tx.send((Err(format!("debug target not found: {}", program_path.display())), logs));
                return;
            }
            let result = GdbMiClient::spawn(&program_path, &args, &cwd, &breakpoints, &function_breakpoints);
            let _ = tx.send((result, logs));
        });
        self.debug_start_rx = Some(rx);
        self.panel_visible = true;
        self.bottom_tab = 2;
        self.output_log.push("Starting debugger...".into());
    }

    fn stop_debugging(&mut self) {
        if let Some(client) = &mut self.debug_client { client.exit(); }
        if let Some(client) = &mut self.dap_client { client.disconnect(); client.kill(); }
        self.debug_client = None;
        self.dap_client = None;
        self.dap_launch_arguments = None;
        self.dap_thread_id = None;
        self.dap_frame_id = None;
        self.dap_breakpoint_requests.clear();
        self.dap_configuration_done = false;
        self.debug_active = false;
        self.debug_stopped = false;
        self.debug_location = None;
        self.debug_function.clear();
        self.debug_frames.clear();
        self.debug_variables.clear();
        self.debug_var_refs.clear();
        self.debug_expanded_vars.clear();
        self.debug_var_children.clear();
        self.debug_var_child_requests.clear();
        self.debug_stack_request = None;
        self.debug_variables_request = None;
        self.debug_eval_requests.clear();
        self.debug_watch_requests.clear();
        self.debug_hover_requests.clear();
        self.debug_hover_values.clear();
        self.watch_values.clear();
    }

    fn run_to_cursor(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(path) = tab.path.clone() else { self.notify("Run to Cursor requires a saved file"); return; };
        let line = tab.cursor_line + 1;
        if let Some(client) = &mut self.debug_client {
            client.run_until(&path.to_string_lossy(), line);
            self.debug_stopped = false;
        } else {
            self.notify("Start debugging before using Run to Cursor");
        }
    }

    fn debug_control(&mut self, action: &str) {
        match action {
            "continue" => {
                if let Some(client) = &mut self.debug_client { client.continue_execution(); }
                if let (Some(client), Some(thread_id)) = (&mut self.dap_client, self.dap_thread_id) { client.continue_execution(thread_id); }
                self.debug_stopped = false;
            }
            "next" => {
                if let Some(client) = &mut self.debug_client { client.next(); }
                if let (Some(client), Some(thread_id)) = (&mut self.dap_client, self.dap_thread_id) { client.next(thread_id); }
                self.debug_stopped = false;
            }
            "step" => {
                if let Some(client) = &mut self.debug_client { client.step(); }
                if let (Some(client), Some(thread_id)) = (&mut self.dap_client, self.dap_thread_id) { client.step_in(thread_id); }
                self.debug_stopped = false;
            }
            "finish" => {
                if let Some(client) = &mut self.debug_client { client.finish(); }
                if let (Some(client), Some(thread_id)) = (&mut self.dap_client, self.dap_thread_id) { client.step_out(thread_id); }
                self.debug_stopped = false;
            }
            "pause" => {
                if let Some(client) = &mut self.debug_client { client.interrupt(); }
                if let (Some(client), Some(thread_id)) = (&mut self.dap_client, self.dap_thread_id) { client.pause(thread_id); }
            }
            "restart" => {
                self.stop_debugging();
                self.start_debugging();
            }
            "quit" => {
                self.output_log.push("Debug session ended.".into());
                self.stop_debugging();
            }
            _ => {}
        }
        if action != "pause" {
            self.debug_hover_values.clear();
        }
    }

    fn open_debug_location(&mut self, path: PathBuf, line: usize) {
        if path.is_file() {
            self.open_file(path);
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.cursor_line = line.saturating_sub(1);
                tab.cursor_col = 0;
            }
            self.editor_scroll_target = Some((line.saturating_sub(1) as f32 * editor_line_height() - 95.0).max(0.0));
        }
    }

    fn poll_dap(&mut self) {
        let Some(client) = &mut self.dap_client else { return; };
        let messages = client.poll();
        let mut open_location = None;
        let mut terminate = false;
        for message in messages {
            match message.get("type").and_then(serde_json::Value::as_str) {
                Some("response") => {
                    let command = message.get("command").and_then(serde_json::Value::as_str).unwrap_or_default();
                    let request_seq = message.get("request_seq").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    if message.get("success").and_then(serde_json::Value::as_bool) == Some(false) {
                        let error = message.get("message").and_then(serde_json::Value::as_str).unwrap_or("debug adapter request failed");
                        self.output_log.push(error.to_string());
                    }
                    match command {
                        "initialize" => {
                            if let Some(arguments) = self.dap_launch_arguments.clone() {
                                if let Some(client) = &mut self.dap_client {
                                    if self.dap_launch_is_attach { client.attach(arguments); } else { client.launch(arguments); }
                                }
                            }
                        }
                        "setBreakpoints" => {
                            self.dap_breakpoint_requests.remove(&request_seq);
                            if self.dap_breakpoint_requests.is_empty() && !self.dap_configuration_done {
                                if let Some(client) = &mut self.dap_client { client.configuration_done(); }
                                self.dap_configuration_done = true;
                            }
                        }
                        "threads" => {
                            if let Some(thread) = message.get("body").and_then(|body| body.get("threads")).and_then(serde_json::Value::as_array).and_then(|threads| threads.first()) {
                                self.dap_thread_id = thread.get("id").and_then(serde_json::Value::as_u64);
                            }
                        }
                        "stackTrace" => {
                            let mut frames = Vec::new();
                            let mut first_frame = None;
                            if let Some(values) = message.get("body").and_then(|body| body.get("stackFrames")).and_then(serde_json::Value::as_array) {
                                for frame in values.iter().take(30) {
                                    let id = frame.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                                    let name = frame.get("name").and_then(serde_json::Value::as_str).unwrap_or("<frame>").to_string();
                                    let line = frame.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                                    let path = frame.get("source").and_then(|source| source.get("path")).and_then(serde_json::Value::as_str).map(PathBuf::from);
                                    if first_frame.is_none() { first_frame = Some((id, path.clone(), line, name.clone())); }
                                    frames.push((id as usize, name, path, line));
                                }
                            }
                            self.debug_frames = frames;
                            if let Some((frame_id, path, line, function)) = first_frame {
                                self.dap_frame_id = Some(frame_id);
                                self.debug_function = function;
                                if let Some(path) = path {
                                    self.debug_location = Some((path.clone(), line));
                                    open_location = Some((path, line));
                                }
                                if let Some(client) = &mut self.dap_client {
                                    client.scopes(frame_id);
                                    for expression in self.watch_expressions.clone() {
                                        let token = client.evaluate(&expression, Some(frame_id));
                                        self.debug_watch_requests.insert(token, expression);
                                    }
                                }
                            }
                        }
                        "scopes" => {
                            if let Some(reference) = message.get("body").and_then(|body| body.get("scopes")).and_then(serde_json::Value::as_array).and_then(|scopes| scopes.first()).and_then(|scope| scope.get("variablesReference")).and_then(serde_json::Value::as_u64) {
                                if let Some(client) = &mut self.dap_client { client.variables(reference); }
                            }
                        }
                        "variables" => {
                            let mut variables = Vec::new();
                            let mut refs = HashMap::new();
                            for variable in message.get("body").and_then(|body| body.get("variables")).and_then(serde_json::Value::as_array).into_iter().flatten().take(100) {
                                let name = variable.get("name").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                                let value = variable.get("value").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                                let vref = variable.get("variablesReference").and_then(serde_json::Value::as_u64).unwrap_or(0);
                                if vref > 0 { refs.insert(name.clone(), vref); }
                                variables.push((name, value));
                            }
                            if let Some(parent_ref) = self.debug_var_child_requests.remove(&request_seq) {
                                self.debug_var_children.insert(parent_ref, variables);
                            } else {
                                self.debug_variables = variables;
                                self.debug_var_refs = refs;
                            }
                        }
                        "evaluate" => {
                            if let Some(result) = message.get("body").and_then(|body| body.get("result")).and_then(serde_json::Value::as_str) {
                                if let Some(expression) = self.debug_watch_requests.remove(&request_seq) {
                                    self.watch_values.insert(expression, result.to_string());
                                } else {
                                    self.output_log.push(result.to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Some("event") => {
                    match message.get("event").and_then(serde_json::Value::as_str) {
                        Some("initialized") => {
                            let mut grouped: HashMap<PathBuf, Vec<usize>> = HashMap::new();
                            for (path, lines) in &self.breakpoints {
                                let enabled: Vec<usize> = lines.iter().copied().filter(|line| !self.disabled_breakpoints.get(path).is_some_and(|disabled| disabled.contains(line))).collect();
                                if !enabled.is_empty() { grouped.insert(path.clone(), enabled); }
                            }
                            if let Some(client) = &mut self.dap_client {
                                if grouped.is_empty() {
                                    client.configuration_done();
                                    self.dap_configuration_done = true;
                                } else {
                                    for (path, lines) in grouped {
                                        let request = client.set_breakpoints(&path, &lines);
                                        self.dap_breakpoint_requests.insert(request);
                                    }
                                }
                            }
                        }
                        Some("stopped") => {
                            self.debug_stopped = true;
                            self.dap_thread_id = message.get("body").and_then(|body| body.get("threadId")).and_then(serde_json::Value::as_u64).or(self.dap_thread_id);
                            if let (Some(client), Some(thread_id)) = (&mut self.dap_client, self.dap_thread_id) { client.stack_trace(thread_id); }
                        }
                        Some("continued") => self.debug_stopped = false,
                        Some("output") => {
                            if let Some(output) = message.get("body").and_then(|body| body.get("output")).and_then(serde_json::Value::as_str) {
                                for line in output.lines().take(10) { self.output_log.push(line.to_string()); }
                            }
                        }
                        Some("terminated") | Some("exited") => terminate = true,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if let Some((path, line)) = open_location { self.open_debug_location(path, line); }
        if terminate {
            self.output_log.push("Debuggee exited.".into());
            self.stop_debugging();
        }
    }

    fn poll_debug(&mut self) {
        if let Some(rx) = &self.debug_start_rx {
            if let Ok((result, logs)) = rx.try_recv() {
                self.output_log.extend(logs);
                match result {
                    Ok(client) => {
                        self.debug_client = Some(client);
                        self.debug_active = true;
                        self.debug_stopped = false;
                        self.activity = Activity::Run;
                        self.sidebar_visible = true;
                        self.notify("Debug session started");
                        self.output_log.push("Debug session started.".into());
                    }
                    Err(error) => {
                        self.output_log.push(error.clone());
                        self.notify(error);
                    }
                }
                self.debug_start_rx = None;
            }
        }
        let mut lines = Vec::new();
        let mut exited = false;
        if let Some(client) = &mut self.debug_client {
            while let Some(line) = client.try_recv() {
                lines.push(line);
                if lines.len() >= 160 { break; }
            }
            exited = !client.is_running();
        }
        for line in lines {
            if let Some(text) = debug::console_text(&line) {
                for output_line in text.lines().take(8) {
                    let output_line = output_line.trim_end();
                    if !output_line.is_empty() && !output_line.starts_with("GNU gdb") && !output_line.starts_with("Reading symbols") {
                        self.output_log.push(output_line.to_string());
                    }
                }
            }
            if let Some((file, line_number, function, reason)) = debug::stopped_location(&line) {
                if reason.starts_with("exited") {
                    self.output_log.push("Debuggee exited.".into());
                    self.stop_debugging();
                    continue;
                }
                self.debug_stopped = true;
                self.debug_function = function;
                if let Some(file) = file {
                    let path = PathBuf::from(file);
                    self.debug_location = Some((path.clone(), line_number));
                    if line_number > 0 { self.open_debug_location(path, line_number); }
                }
                if let Some(client) = &mut self.debug_client {
                    self.debug_stack_request = Some(client.stack_frames());
                    self.debug_variables_request = Some(client.variables());
                    for expression in self.watch_expressions.clone() {
                        let token = client.evaluate(&expression);
                        self.debug_watch_requests.insert(token, expression);
                    }
                }
            }
            let (token, record) = debug::token_and_class(&line);
            if let Some(token) = token {
                if Some(token) == self.debug_stack_request && record.starts_with("^done") {
                    self.debug_frames = debug::parse_frames(record)
                        .into_iter()
                        .map(|(level, function, file, line)| (level, function, file.map(PathBuf::from), line))
                        .collect();
                    self.debug_stack_request = None;
                }
                if Some(token) == self.debug_variables_request && record.starts_with("^done") {
                    self.debug_variables = debug::parse_variables(record);
                    self.debug_variables_request = None;
                }
                if let Some(expression) = self.debug_watch_requests.get(&token).cloned() {
                    if record.starts_with("^done") {
                        let value = debug::result_value(record, "value").unwrap_or_else(|| "<no value>".into());
                        self.watch_values.insert(expression, value);
                    } else if record.starts_with("^error") {
                        let message = debug::result_value(record, "msg").unwrap_or_else(|| "evaluation failed".into());
                        self.watch_values.insert(expression, format!("error: {message}"));
                    }
                    self.debug_watch_requests.remove(&token);
                }
                if let Some(expression) = self.debug_hover_requests.get(&token).cloned() {
                    if record.starts_with("^done") {
                        let value = debug::result_value(record, "value").unwrap_or_else(|| "<no value>".into());
                        self.debug_hover_values.insert(expression, value);
                    } else if record.starts_with("^error") {
                        let message = debug::result_value(record, "msg").unwrap_or_else(|| "evaluation failed".into());
                        self.debug_hover_values.insert(expression, format!("error: {message}"));
                    }
                    self.debug_hover_requests.remove(&token);
                }
                if let Some(expression) = self.debug_eval_requests.get(&token).cloned() {
                    if record.starts_with("^done") {
                        let value = debug::result_value(record, "value").unwrap_or_else(|| "<no value>".into());
                        self.output_log.push(value);
                    } else if record.starts_with("^error") {
                        let message = debug::result_value(record, "msg").unwrap_or_else(|| "evaluation failed".into());
                        self.output_log.push(format!("{expression}: {message}"));
                    }
                    self.debug_eval_requests.remove(&token);
                }
            }
        }
        if exited && self.debug_client.is_some() {
            self.output_log.push("Debugger exited.".into());
            self.stop_debugging();
        }
    }

    fn collect_tree_files(nodes: &[FileNode], out: &mut Vec<PathBuf>) {
        for n in nodes {
            if n.is_dir { Self::collect_tree_files(&n.children, out); } else { out.push(n.path.clone()); }
        }
    }

    fn discover_workspace_tests(&mut self) {
        self.test_items.clear();
        self.tests_discovered = true;
        let mut files = Vec::new();
        Self::collect_tree_files(&self.tree, &mut files);
        for path in files.into_iter().take(150) {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !matches!(ext, "rs" | "py" | "ts" | "tsx" | "js" | "jsx") { continue; }
            let Ok(text) = fs::read_to_string(&path) else { continue; };
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let t = line.trim();
                if ext == "rs" && (t == "#[test]" || t == "#[tokio::test]") {
                    if let Some(next) = lines.get(i + 1) {
                        if let Some(after) = next.trim().split("fn ").nth(1) {
                            let name = after.split('(').next().unwrap_or("").trim().to_string();
                            if !name.is_empty() { self.test_items.push((name, path.clone(), i + 2, 0)); }
                        }
                    }
                } else if ext == "py" && t.starts_with("def test_") {
                    let name = t.trim_start_matches("def ").split('(').next().unwrap_or("").trim().to_string();
                    if !name.is_empty() { self.test_items.push((name, path.clone(), i + 1, 0)); }
                } else if matches!(ext, "ts" | "tsx" | "js" | "jsx") && (t.starts_with("test(") || t.starts_with("it(")) {
                    if let Some(q) = t.split('\'').nth(1).or_else(|| t.split('"').nth(1)) {
                        self.test_items.push((q.to_string(), path.clone(), i + 1, 0));
                    }
                }
            }
        }
    }

    fn run_discovered_tests(&mut self, single_name: Option<String>) {
        if !self.workspace_trusted {self.trust_dialog_open=true;return;}
        let mut command = if self.workspace.join("Cargo.toml").exists() {
            let mut cmd=crate::quiet_command("cargo");
            cmd.arg("test");
            if let Some(name)=single_name.as_ref() { cmd.arg(name).args(["--","--nocapture"]); }
            cmd
        } else if self.workspace.join("package.json").exists() {
            let mut cmd=crate::quiet_command(if cfg!(windows){"npm.cmd"}else{"npm"});
            cmd.arg("test");
            cmd
        } else {
            let mut cmd=crate::quiet_command("pytest");
            if let Some(name)=single_name.as_ref() {cmd.arg("-k").arg(name);}
            cmd
        };
        let out = command.current_dir(&self.workspace).output();
        match out {
            Ok(o) => {
                let combined = format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                for line in combined.lines().take(80) {
                    self.output_log.push(format!("[Test] {line}"));
                }
                let ok = o.status.success();
                for (name, _, _, status) in &mut self.test_items {
                    if single_name.as_ref().is_none_or(|s| s == name) {
                        if combined.contains(&format!("{name} ... ok")) { *status = 1; }
                        else if combined.contains(&format!("{name} ... FAILED")) { *status = -1; }
                        else { *status = if ok { 1 } else { -1 }; }
                    }
                }
                self.notify(if ok { "Tests passed" } else { "Some tests failed — see Output" });
            }
            Err(e) => self.notify(format!("Test run failed: {e}")),
        }
    }

    fn run_vscode_tasks_json(&mut self) {
        let tasks_path = self.workspace.join(".vscode/tasks.json");
        let Ok(raw) = fs::read_to_string(&tasks_path) else {
            self.notify("No .vscode/tasks.json found");
            return;
        };
        let cleaned = strip_jsonc(&raw);
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&cleaned) else {
            self.notify("Failed to parse .vscode/tasks.json");
            return;
        };
        let Some(task) = val.get("tasks").and_then(|t| t.as_array()).and_then(|a| a.first()) else {
            self.notify("No tasks defined in .vscode/tasks.json");
            return;
        };
        let label = task.get("label").and_then(|v| v.as_str()).unwrap_or("Task").to_string();
        let command = task.get("command").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let args: Vec<String> = task.get("args").and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        if command.is_empty() { return; }
        let full = if args.is_empty() { command } else { format!("{} {}", command, args.join(" ")) };
        self.output_log.push(format!("[Tasks] Running {label}: {full}"));
        if let Ok(o) = std::process::Command::new("sh").arg("-lc").arg(&full).current_dir(&self.workspace).output() {
            let combined = format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            self.task_diagnostics.clear();
            for line in combined.lines() {
                if !line.trim().is_empty() { self.output_log.push(format!("[Tasks] {line}")); }
                // Basic problem matcher: file:line:col: error|warning: msg
                let parts: Vec<&str> = line.splitn(4, ':').collect();
                if parts.len() == 4 {
                    if let (Ok(ln), Ok(col)) = (parts[1].trim().parse::<usize>(), parts[2].trim().parse::<usize>()) {
                        let p = self.workspace.join(parts[0].trim());
                        let msg = parts[3].trim().to_string();
                        let sev = if msg.to_lowercase().contains("error") { 1 } else { 2 };
                        self.task_diagnostics.entry(p).or_default().push((ln.saturating_sub(1), col.saturating_sub(1), ln.saturating_sub(1), col, msg, sev));
                    }
                }
            }
            self.notify(if o.status.success() { format!("Task '{label}' succeeded") } else { format!("Task '{label}' finished with errors") });
        }
    }

    fn draw_testing_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        if !self.tests_discovered { self.discover_workspace_tests(); }
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, "Testing", font(11.5), FG());
        let refresh_r = Rect::from_center_size(Pos2::new(rect.right() - 42.0, rect.top() + 18.0), Vec2::splat(20.0));
        let run_all_r = Rect::from_center_size(Pos2::new(rect.right() - 18.0, rect.top() + 18.0), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, refresh_r, icons::REFRESH, "tests-refresh", false, 12.0) { self.discover_workspace_tests(); }
        if Self::draw_icon_button_sized(ui, run_all_r, icons::RUN_ALL, "tests-run-all", false, 12.0) { self.run_discovered_tests(None); }

        let filter_r = Rect::from_min_size(Pos2::new(rect.left() + 12.0, rect.top() + 36.0), Vec2::new((rect.width() - 24.0).max(80.0), 24.0));
        p.rect_filled(filter_r, CornerRadius::same(2), PANEL_ALT());
        p.rect_stroke(filter_r, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        let mut filter_copy = self.test_filter.clone();
        ui.put(filter_r.shrink2(Vec2::new(6.0, 2.0)), egui::TextEdit::singleline(&mut filter_copy).frame(egui::Frame::NONE).font(font(11.5)).text_color(FG()).hint_text("Filter tests..."));
        self.test_filter = filter_copy;

        let list_r = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 68.0), rect.max);
        let q = self.test_filter.to_lowercase();
        let filtered: Vec<(usize, String, PathBuf, usize, i8)> = self.test_items.iter().enumerate()
            .filter(|(_, (n, _, _, _))| q.is_empty() || n.to_lowercase().contains(&q))
            .map(|(i, (n, p, l, s))| (i, n.clone(), p.clone(), *l, *s))
            .collect();
        let max_scroll = (filtered.len() as f32 * 24.0 - list_r.height() + 12.0).max(0.0);
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 && list_r.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default())) {
            self.test_scroll = (self.test_scroll - wheel).clamp(0.0, max_scroll);
        }
        self.test_scroll = self.test_scroll.clamp(0.0, max_scroll);
        let lp = ui.painter().with_clip_rect(list_r.intersect(ui.clip_rect()));
        if filtered.is_empty() {
            lp.text(Pos2::new(list_r.left() + 16.0, list_r.top() + 18.0), Align2::LEFT_CENTER, "No tests discovered in workspace.", font(11.5), FG_DIM());
        } else {
            let mut jump: Option<(PathBuf, usize)> = None;
            let mut run_one: Option<String> = None;
            for (idx, (_, name, path, line_no, status)) in filtered.iter().enumerate() {
                let y = list_r.top() + idx as f32 * 24.0 - self.test_scroll;
                if y + 24.0 < list_r.top() || y > list_r.bottom() { continue; }
                let row = Rect::from_min_size(Pos2::new(list_r.left(), y), Vec2::new(list_r.width(), 24.0));
                let r = Self::hover_response(ui, row, &format!("test-row-{idx}"));
                if r.hovered() { lp.rect_filled(row, CornerRadius::ZERO, HOVER()); }
                let (icon, col) = match *status {
                    1 => (icons::PASS, Color32::from_rgb(0x73, 0xc9, 0x91)),
                    -1 => (icons::ERROR, Color32::from_rgb(0xf4, 0x87, 0x71)),
                    _ => (icons::BEAKER, FG_DIM()),
                };
                lp.text(Pos2::new(row.left() + 16.0, row.center().y), Align2::LEFT_CENTER, icon.to_string(), font(11.5), col);
                let max_ch = ((row.width() - 74.0) / 6.2).max(10.0) as usize;
                let disp = if name.chars().count() > max_ch { format!("{}...", name.chars().take(max_ch.saturating_sub(3)).collect::<String>()) } else { name.clone() };
                lp.text(Pos2::new(row.left() + 34.0, row.center().y), Align2::LEFT_CENTER, disp, font(11.5), FG());
                let play_r = Rect::from_center_size(Pos2::new(row.right() - 16.0, row.center().y), Vec2::splat(18.0));
                if r.hovered() && Self::draw_icon_button_sized(ui, play_r, icons::DEBUG_CONTINUE, &format!("test-run-{idx}"), false, 11.0) {
                    run_one = Some(name.clone());
                } else if r.clicked() {
                    jump = Some((path.clone(), *line_no));
                }
            }
            if let Some(n) = run_one { self.run_discovered_tests(Some(n)); }
            if let Some((path, line_no)) = jump {
                self.open_file(path);
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.cursor_line = line_no.saturating_sub(1);
                    tab.cursor_col = 0;
                    self.editor_scroll_target = Some((tab.cursor_line as f32 * editor_line_height() - 80.0).max(0.0));
                }
            }
        }
    }

    fn draw_run_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, "Run and Debug", font(11.5), FG());
        let configurations = self.launch_configurations();
        if !configurations.is_empty() {
            self.launch_configuration_selected = self.launch_configuration_selected.min(configurations.len() - 1);
            let selector = Rect::from_min_size(Pos2::new(rect.left() + 16.0, rect.top() + 36.0), Vec2::new(rect.width() - 32.0, 23.0));
            let response = Self::hover_response(ui, selector, "launch-configuration-selector");
            p.rect_filled(selector, CornerRadius::same(2), BG());
            p.rect_stroke(selector, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
            Self::paint_hover(ui, &response, selector, 2, 0x10);
            let name = &configurations[self.launch_configuration_selected].name;
            p.text(selector.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, name, font(11.0), FG());
            p.text(selector.right_center() + Vec2::new(-12.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
            if response.clicked() {
                self.launch_configuration_selected = (self.launch_configuration_selected + 1) % configurations.len();
                self.save_workspace_state();
            }
        }
        let button_top = if configurations.is_empty() { rect.top() + 43.0 } else { rect.top() + 65.0 };
        let button = Rect::from_min_size(Pos2::new(rect.left() + 16.0, button_top), Vec2::new(rect.width() - 32.0, 28.0));
        if Self::text_button(ui, button, "Run and Debug", "run-debug", true) {
            self.start_debugging();
        }
        let help_top = if configurations.is_empty() { 91.0 } else { 111.0 };
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + help_top), Align2::LEFT_CENTER, "To customize Run and Debug,", font(11.0), FG_DIM());
        let create_link = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.top() + help_top + 9.0), Vec2::new(150.0, 18.0));
        let create_response = Self::hover_response(ui, create_link, "create-launch-json");
        Self::paint_hover(ui, &create_response, create_link, 2, 0x10);
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + help_top + 17.0), Align2::LEFT_CENTER, "create a launch.json file.", font(11.0), LINK());
        if create_response.clicked() { self.create_or_open_launch_json(); }
        let mut y = rect.top() + 145.0;
        for section in ["Variables", "Watch", "Call Stack", "Breakpoints"] {
            let expanded = self.run_section_expanded.get(section).copied().unwrap_or(true);
            hline(&p, rect, y - 10.0, BORDER());
            let header = Rect::from_min_size(Pos2::new(rect.left(), y - 10.0), Vec2::new(rect.width(), 25.0));
            let response = Self::hover_response(ui, header, &format!("run-section-{section}"));
            Self::paint_hover(ui, &response, header, 0, 0x10);
            if response.clicked() { self.run_section_expanded.insert(section.to_string(), !expanded); }
            p.text(Pos2::new(rect.left() + 17.0, y), Align2::CENTER_CENTER, if expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(10.5), FG_DIM());
            p.text(Pos2::new(rect.left() + 34.0, y), Align2::LEFT_CENTER, section, font(11.5), FG_DIM());
            if section == "Breakpoints" {
                let bp_count = self.breakpoints.values().map(HashSet::len).sum::<usize>() + self.function_breakpoints.len();
                if bp_count > 0 {
                    let badge = bp_count.to_string();
                    let bw = (badge.len() as f32 * 6.5 + 10.0).max(18.0);
                    let br = Rect::from_center_size(Pos2::new(rect.right() - 18.0 - bw * 0.5, y), Vec2::new(bw, 15.0));
                    p.rect_filled(br, CornerRadius::same(8), Color32::from_rgb(0x3a, 0x3d, 0x41));
                    p.text(br.center(), Align2::CENTER_CENTER, badge, font(9.5), FG());
                }
            }
            y += 27.0;
            if expanded {
                match section {
                    "Variables" => {
                        if self.debug_variables.is_empty() {
                            p.text(Pos2::new(rect.left() + 34.0, y + 1.0), Align2::LEFT_CENTER, if self.debug_stopped { "No variables in scope" } else { "Variables are available when paused" }, font(10.5), FG_DIM());
                            y += 21.0;
                        } else {
                            let mut toggle_ref: Option<u64> = None;
                            for (idx, (name, value)) in self.debug_variables.iter().take(14).enumerate() {
                                let vref = self.debug_var_refs.get(name).copied().unwrap_or(0);
                                let row_r = Rect::from_min_size(Pos2::new(rect.left() + 14.0, y - 9.0), Vec2::new(rect.width() - 24.0, 20.0));
                                if vref > 0 {
                                    let is_open = self.debug_expanded_vars.contains(&vref);
                                    p.text(Pos2::new(rect.left() + 20.0, y + 1.0), Align2::LEFT_CENTER, if is_open { "▾" } else { "▸" }, font(10.0), FG_DIM());
                                    if ui.interact(row_r, ui.scope_id().with(("dbg-var", idx, vref)), Sense::click()).clicked() {
                                        toggle_ref = Some(vref);
                                    }
                                }
                                p.text(Pos2::new(rect.left() + 34.0, y + 1.0), Align2::LEFT_CENTER, name, font(11.0), FG());
                                p.text(Pos2::new(rect.right() - 18.0, y + 1.0), Align2::RIGHT_CENTER, value.chars().take(22).collect::<String>(), mono(10.5), FG_DIM());
                                y += 20.0;
                                if vref > 0 && self.debug_expanded_vars.contains(&vref) {
                                    if let Some(children) = self.debug_var_children.get(&vref) {
                                        for (cname, cval) in children.iter().take(12) {
                                            p.text(Pos2::new(rect.left() + 48.0, y + 1.0), Align2::LEFT_CENTER, cname, font(10.5), FG_DIM());
                                            p.text(Pos2::new(rect.right() - 18.0, y + 1.0), Align2::RIGHT_CENTER, cval.chars().take(18).collect::<String>(), mono(10.0), FG_DIM());
                                            y += 18.0;
                                        }
                                    }
                                }
                            }
                            if let Some(vref) = toggle_ref {
                                if !self.debug_expanded_vars.remove(&vref) {
                                    self.debug_expanded_vars.insert(vref);
                                    if let Some(client) = &mut self.dap_client {
                                        let seq = client.variables(vref);
                                        self.debug_var_child_requests.insert(seq, vref);
                                    }
                                }
                            }
                        }
                    }
                    "Watch" => {
                        let add_row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y - 9.0), Vec2::new(rect.width() - 20.0, 20.0));
                        if self.watch_input_open {
                            let input_rect = add_row.shrink2(Vec2::new(22.0, 1.0));
                            p.rect_filled(input_rect, CornerRadius::same(2), BG());
                            let mut submit = false;
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            ui.scope_builder(UiBuilder::new().max_rect(input_rect), |ui| {
                                let response = ui.add(egui::TextEdit::singleline(&mut self.watch_input).frame(Frame::NONE).margin(Margin::ZERO).font(mono(10.5)).text_color(FG()).hint_text("Expression to watch"));
                                ui.memory_mut(|memory| memory.request_focus(response.id));
                                if response.lost_focus() && enter { submit = true; }
                            });
                            if ui.input(|i| i.key_pressed(Key::Escape)) { self.watch_input_open = false; self.watch_input.clear(); }
                            if submit && !self.watch_input.trim().is_empty() {
                                let expression = self.watch_input.trim().to_string();
                                if !self.watch_expressions.contains(&expression) {
                                    if let Some(client) = &mut self.debug_client {
                                        let token = client.evaluate(&expression);
                                        self.debug_watch_requests.insert(token, expression.clone());
                                    } else if let Some(client) = &mut self.dap_client {
                                        let token = client.evaluate(&expression, self.dap_frame_id);
                                        self.debug_watch_requests.insert(token, expression.clone());
                                    }
                                    self.watch_expressions.push(expression);
                                }
                                self.watch_input.clear();
                                self.watch_input_open = false;
                            }
                        } else {
                            let response = Self::hover_response(ui, add_row, "add-watch-expression");
                            Self::paint_hover(ui, &response, add_row, 3, 0x12);
                            p.text(add_row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, "+ Add watch expression", font(10.5), FG_DIM());
                            if response.clicked() { self.watch_input_open = true; }
                        }
                        y += 21.0;
                        let mut remove_watch = None;
                        for (index, expression) in self.watch_expressions.iter().enumerate() {
                            let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y - 9.0), Vec2::new(rect.width() - 20.0, 20.0));
                            let response = Self::hover_response(ui, row, &format!("watch-expression-{index}"));
                            Self::paint_hover(ui, &response, row, 3, 0x10);
                            p.text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, expression.chars().take(24).collect::<String>(), font(11.0), FG());
                            let value = self.watch_values.get(expression).map(String::as_str).unwrap_or("not available");
                            p.text(row.right_center() + Vec2::new(-22.0, 0.0), Align2::RIGHT_CENTER, value.chars().take(18).collect::<String>(), mono(10.5), FG_DIM());
                            let remove = Rect::from_center_size(row.right_center() + Vec2::new(-10.0, 0.0), Vec2::splat(16.0));
                            if Self::draw_icon_button(ui, remove, icons::CLOSE, &format!("remove-watch-{index}"), false) { remove_watch = Some(index); }
                            y += 20.0;
                        }
                        if let Some(index) = remove_watch {
                            let expression = self.watch_expressions.remove(index);
                            self.watch_values.remove(&expression);
                        }
                    }
                    "Call Stack" => {
                        if self.debug_frames.is_empty() {
                            p.text(Pos2::new(rect.left() + 34.0, y + 1.0), Align2::LEFT_CENTER, if self.debug_stopped { "Call stack unavailable" } else { "Call stack is available when paused" }, font(10.5), FG_DIM());
                            y += 21.0;
                        } else {
                            let mut open_frame = None;
                            for (level, function, file, line) in self.debug_frames.iter().take(8) {
                                let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y - 9.0), Vec2::new(rect.width() - 20.0, 20.0));
                                let response = Self::hover_response(ui, row, &format!("debug-frame-{level}"));
                                Self::paint_hover(ui, &response, row, 3, 0x12);
                                p.text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, function.chars().take(24).collect::<String>(), font(11.0), if *level == 0 { FG() } else { FG_DIM() });
                                if let Some(file) = file {
                                    p.text(row.right_center() + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, format!("{}:{line}", file.file_name().unwrap_or_default().to_string_lossy()), font(9.5), FG_DIM());
                                }
                                if response.clicked() { open_frame = file.clone().map(|path| (path, *line, *level)); }
                                y += 20.0;
                            }
                            if let Some((path, line, level)) = open_frame {
                                if let Some(client) = &mut self.debug_client {
                                    client.select_frame(level);
                                    self.debug_stack_request = Some(client.stack_frames());
                                    self.debug_variables_request = Some(client.variables());
                                } else if let Some(client) = &mut self.dap_client {
                                    self.dap_frame_id = Some(level as u64);
                                    client.scopes(level as u64);
                                    for expression in self.watch_expressions.clone() {
                                        let token = client.evaluate(&expression, Some(level as u64));
                                        self.debug_watch_requests.insert(token, expression);
                                    }
                                }
                                self.open_debug_location(path, line);
                            }
                        }
                    }
                    _ => {
                        let add_row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y - 10.0), Vec2::new(rect.width() - 20.0, 21.0));
                        if self.function_breakpoint_input_open {
                            let input_rect = add_row.shrink2(Vec2::new(24.0, 1.0));
                            p.rect_filled(input_rect, CornerRadius::same(2), BG());
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            ui.scope_builder(UiBuilder::new().max_rect(input_rect), |ui| {
                                let response = ui.add(egui::TextEdit::singleline(&mut self.function_breakpoint_input).frame(Frame::NONE).margin(Margin::ZERO).font(mono(10.5)).text_color(FG()).hint_text("Function name"));
                                ui.memory_mut(|memory| memory.request_focus(response.id));
                            });
                            if ui.input(|i| i.key_pressed(Key::Escape)) {
                                self.function_breakpoint_input_open = false;
                                self.function_breakpoint_input.clear();
                            }
                            if enter && !self.function_breakpoint_input.trim().is_empty() {
                                let function = self.function_breakpoint_input.trim().to_string();
                                if !self.function_breakpoints.contains(&function) {
                                    if let Some(client) = &mut self.debug_client { client.insert_function_breakpoint(&function); }
                                    self.function_breakpoints.push(function);
                                    self.save_workspace_state();
                                }
                                self.function_breakpoint_input.clear();
                                self.function_breakpoint_input_open = false;
                            }
                        } else {
                            let response = Self::hover_response(ui, add_row, "add-function-breakpoint");
                            Self::paint_hover(ui, &response, add_row, 3, 0x12);
                            p.text(add_row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, "+ Add function breakpoint", font(10.5), FG_DIM());
                            if response.clicked() { self.function_breakpoint_input_open = true; }
                        }
                        y += 21.0;
                        let mut remove_function_breakpoint = None;
                        for (index, function) in self.function_breakpoints.iter().enumerate() {
                            let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y - 10.0), Vec2::new(rect.width() - 20.0, 21.0));
                            let response = Self::hover_response(ui, row, &format!("function-breakpoint-{index}"));
                            Self::paint_hover(ui, &response, row, 3, 0x12);
                            p.circle_filled(row.left_center() + Vec2::new(15.0, 0.0), 4.0, Color32::from_rgb(0xe5, 0x14, 0x28));
                            p.text(row.left_center() + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, function, mono(10.5), FG());
                            let remove = Rect::from_center_size(row.right_center() + Vec2::new(-12.0, 0.0), Vec2::splat(17.0));
                            if Self::draw_icon_button(ui, remove, icons::CLOSE, &format!("remove-function-breakpoint-{index}"), false) { remove_function_breakpoint = Some(index); }
                            y += 21.0;
                        }
                        if let Some(index) = remove_function_breakpoint {
                            let function = self.function_breakpoints.remove(index);
                            if let Some(client) = &mut self.debug_client { client.clear_function_breakpoint(&function); }
                            self.save_workspace_state();
                        }
                        let mut entries = Vec::new();
                        for (path, lines) in &self.breakpoints {
                            for line in lines { entries.push((path.clone(), *line)); }
                        }
                        entries.sort();
                        let mut remove_breakpoint = None;
                        for (path, line) in entries.into_iter().take(8) {
                            let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y - 10.0), Vec2::new(rect.width() - 20.0, 21.0));
                            let response = Self::hover_response(ui, row, &format!("breakpoint-{path:?}-{line}"));
                            Self::paint_hover(ui, &response, row, 3, 0x12);
                            let disabled = self.disabled_breakpoints.get(&path).is_some_and(|lines| lines.contains(&line));
                            let toggle_rect = Rect::from_center_size(row.left_center() + Vec2::new(15.0, 0.0), Vec2::splat(17.0));
                            let toggle_response = Self::hover_response(ui, toggle_rect, &format!("toggle-breakpoint-{path:?}-{line}"));
                            let color = if disabled { Color32::from_rgb(0x75, 0x76, 0x77) } else { Color32::from_rgb(0xe5, 0x14, 0x28) };
                            if disabled { p.circle_stroke(toggle_rect.center(), 4.0, Stroke::new(1.2, color)); }
                            else { p.circle_filled(toggle_rect.center(), 4.0, color); }
                            if toggle_response.clicked() {
                                let disabled_lines = self.disabled_breakpoints.entry(path.clone()).or_default();
                                if disabled { disabled_lines.remove(&line); } else { disabled_lines.insert(line); }
                                if disabled_lines.is_empty() { self.disabled_breakpoints.remove(&path); }
                                if let Some(client) = &mut self.debug_client {
                                    let file = path.to_string_lossy().to_string();
                                    if disabled {
                                        let condition = self.breakpoint_conditions.get(&path).and_then(|conditions| conditions.get(&line)).map(String::as_str);
                                        client.insert_breakpoint_with_condition(&file, line, condition);
                                    } else { client.clear_breakpoint(&file, line); }
                                }
                                self.save_workspace_state();
                            }
                            let label = format!("{}:{line}", path.file_name().unwrap_or_default().to_string_lossy());
                            let label = self.breakpoint_conditions.get(&path).and_then(|conditions| conditions.get(&line)).map(|condition| format!("{label}  when {condition}")).unwrap_or(label);
                            p.text(row.left_center() + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, label.chars().take(34).collect::<String>(), font(11.0), if disabled { FG_DIM() } else { FG() });
                            if response.secondary_clicked() {
                                self.breakpoint_condition_input = self.breakpoint_conditions.get(&path).and_then(|conditions| conditions.get(&line)).cloned().unwrap_or_default();
                                self.breakpoint_condition_edit = Some((path.clone(), line));
                            }
                            let remove = Rect::from_center_size(row.right_center() + Vec2::new(-12.0, 0.0), Vec2::splat(17.0));
                            let remove_response = Self::hover_response(ui, remove, &format!("remove-breakpoint-{path:?}-{line}"));
                            Self::paint_hover(ui, &remove_response, remove, 3, 0x18);
                            p.text(remove.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(9.5), FG_DIM());
                            if remove_response.clicked() { remove_breakpoint = Some((path.clone(), line)); }
                            else if response.clicked() {
                                self.open_file(path.clone());
                                if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.cursor_line = line.saturating_sub(1); tab.cursor_col = 0; }
                                self.editor_scroll_target = Some((line.saturating_sub(1) as f32 * editor_line_height() - 95.0).max(0.0));
                            }
                            y += 21.0;
                        }
                        if let Some((path, line)) = remove_breakpoint {
                            if let Some(lines) = self.breakpoints.get_mut(&path) {
                                lines.remove(&line);
                                if lines.is_empty() { self.breakpoints.remove(&path); }
                            }
                            if let Some(disabled) = self.disabled_breakpoints.get_mut(&path) {
                                disabled.remove(&line);
                                if disabled.is_empty() { self.disabled_breakpoints.remove(&path); }
                            }
                            if let Some(conditions) = self.breakpoint_conditions.get_mut(&path) {
                                conditions.remove(&line);
                                if conditions.is_empty() { self.breakpoint_conditions.remove(&path); }
                            }
                        }
                    }
                }
            }
        }
    }

    fn refresh_timeline(&mut self){
                let mut command = crate::quiet_command("git");
                command.args(["log", "-8", "--pretty=format:%h%x00%s"]).current_dir(&self.workspace);
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.as_ref()) {
                    if let Ok(relative) = path.strip_prefix(&self.workspace) {
                        command.arg("--").arg(relative);
                    }
                }
                self.timeline_cache = command.output().ok()
                    .filter(|output| output.status.success())
                    .map(|output| String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| {
                        let (hash, subject) = line.split_once('\0')?;
                        Some((hash.to_string(), subject.to_string()))
                    }).collect())
                    .unwrap_or_default();
    }

    fn draw_explorer_details(&mut self,ui:&mut Ui,rect:Rect,outline:Rect,timeline:Rect){
        let p=ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let section_h=28.;
        hline(&p, rect.shrink2(Vec2::new(9.,0.)), outline.top()+0.5, BORDER());
        let header = Rect::from_min_size(outline.min, Vec2::new(rect.width(), section_h));
        let response = Self::hover_response(ui, header, "outline-header");
        Self::paint_hover(ui, &response, header, 0, 0x10);
        if response.clicked() { self.outline_expanded = !self.outline_expanded; }
        p.text(header.left_center() + Vec2::new(19.0, 0.0), Align2::CENTER_CENTER, if self.outline_expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(14.), FG_DIM());
        p.text(header.left_center() + Vec2::new(29.0, 0.0), Align2::LEFT_CENTER, "Outline", bold(12.), FG());
        if self.outline_expanded {
            let active_symbol_document = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()).filter(|path| path_lsp_language(path).is_some());
            if let Some(path) = active_symbol_document.clone() {
                let hash = self.lsp_versions.get(&path).map(|(_, hash)| *hash).unwrap_or(0);
                if hash != 0 && self.lsp_symbols_request.is_none() && self.lsp_symbols_requested.get(&path) != Some(&hash) {
                    if let Some(lsp) = &mut self.lsp {
                        if let Some(id) = lsp.document_symbols(&path) {
                            self.lsp_symbols_request = Some((id, path.clone(), hash));
                        }
                    }
                }
            }
            if let Some(path) = active_symbol_document.clone() { self.request_extension_document_symbols(&path); }
            let semantic_symbols = active_symbol_document.as_ref().and_then(|path| self.lsp_symbols.get(path)).cloned();
            let mut y = header.bottom() + 5.0;
            if let Some(tab) = self.tabs.get(self.active_tab) {
                let mut symbols = Vec::new();
                for (line_index, line) in tab.content.lines().enumerate() {
                    let trimmed = line.trim_start();
                    let is_rs = tab.path.as_ref().and_then(|path| path.extension()).is_some_and(|extension| extension == "rs");
                    let name = if is_rs && ["fn ", "struct ", "enum ", "trait ", "impl ", "const ", "static "].iter().any(|prefix| trimmed.starts_with(prefix) || trimmed.starts_with(&format!("pub {prefix}")) || trimmed.starts_with(&format!("pub(crate) {prefix}"))) {
                        trimmed.trim_start_matches("pub(crate) ").trim_start_matches("pub ").split_whitespace().nth(1).map(|text| text.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect::<String>())
                    } else if trimmed.starts_with('#') {
                        Some(trimmed.trim_start_matches('#').trim().to_string())
                    } else { None };
                    if let Some(name) = name.filter(|name| !name.is_empty()) {
                        let marker = if trimmed.starts_with('#') { "keyword" } else { "method" };
                        symbols.push((line_index, name, marker.to_string(), 0));
                    }
                }
                if let Some(semantic) = semantic_symbols.filter(|semantic| !semantic.is_empty()) {
                    symbols = semantic.into_iter().map(|(line, name, kind, depth)| {
                        let marker = match kind {
                            5 | 23 => "class",
                            6 | 12 => "method",
                            10 | 22 => "enum",
                            11 => "interface",
                            7 | 8 => "module",
                            13 => "constant",
                            14 => "const",
                            9 => "event",
                            25 => "struct",
                            24 => "enum-member",
                            _ => "variable",
                        };
                        (line, name, marker.to_string(), depth)
                    }).collect();
                }
                for (line_index, name, marker, depth) in symbols.into_iter().take(12) {
                    if y + 18.0 > outline.bottom() { break; }
                    let row = Rect::from_min_size(Pos2::new(rect.left() + 7.0, y), Vec2::new(rect.width() - 14.0, 19.0));
                    let response = Self::hover_response(ui, row, &format!("outline-{line_index}-{depth}"));
                    Self::paint_hover(ui, &response, row, 3, 0x12);
                    let indentation = 16.0 + depth as f32 * 14.0;
                    let (glyph, icon_color) = match marker.as_str() {
                        "method" => (icons::SYMBOL_METHOD, Color32::from_rgb(0xbb, 0x88, 0xc3)),
                        "class" => (icons::SYMBOL_CLASS, Color32::from_rgb(0x4e, 0x94, 0xce)),
                        "struct" => (icons::SYMBOL_STRUCT, Color32::from_rgb(0x4e, 0x94, 0xce)),
                        "enum" => (icons::SYMBOL_ENUM, Color32::from_rgb(0xd7, 0x9b, 0x6c)),
                        "enum-member" => (icons::SYMBOL_ENUM_MEMBER, Color32::from_rgb(0xd7, 0x9b, 0x6c)),
                        "interface" => (icons::SYMBOL_INTERFACE, Color32::from_rgb(0x4e, 0x94, 0xce)),
                        "module" => (icons::SYMBOL_MODULE, Color32::from_rgb(0xd4, 0xd4, 0xd4)),
                        "constant" | "const" => (icons::SYMBOL_CONSTANT, Color32::from_rgb(0x4f, 0xc1, 0xb0)),
                        "keyword" => (icons::SYMBOL_KEYWORD, FG_DIM()),
                        _ => (icons::SYMBOL_VARIABLE, Color32::from_rgb(0x9c, 0xdc, 0xfe)),
                    };
                    p.text(row.left_center() + Vec2::new(indentation - 4.0, 0.0), Align2::CENTER_CENTER, glyph.to_string(), font(13.0), icon_color);
                    p.text(row.left_center() + Vec2::new(indentation + 9.0, 0.0), Align2::LEFT_CENTER, name, font(13.0), FG());
                    if response.clicked() {
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.cursor_line = line_index; tab.cursor_col = 0; }
                        self.editor_cursor_restore=true;
                        self.editor_focus_request=true;
                        self.editor_scroll_target = Some((line_index as f32 * editor_line_height() - 95.0).max(0.0));
                    }
                    y += 19.0;
                }
            }
        }
        hline(&p, rect.shrink2(Vec2::new(9.,0.)), timeline.top()+0.5, BORDER());
        let timeline_header = Rect::from_min_size(timeline.min, Vec2::new(rect.width(), section_h));
        let response = Self::hover_response(ui, timeline_header, "timeline-header");
        Self::paint_hover(ui, &response, timeline_header, 0, 0x10);
        if response.clicked() {
            self.timeline_expanded = !self.timeline_expanded;
            if self.timeline_expanded {self.refresh_timeline();}
        }
        p.text(timeline_header.left_center() + Vec2::new(19.0, 0.0), Align2::CENTER_CENTER, if self.timeline_expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(14.), FG_DIM());
        p.text(timeline_header.left_center() + Vec2::new(29.0, 0.0), Align2::LEFT_CENTER, "Timeline", bold(12.), FG());
        if self.timeline_expanded {
            if self.timeline_cache.is_empty() {
                p.text(Pos2::new(rect.left() + 27.0, timeline_header.bottom() + 18.0), Align2::LEFT_CENTER, "No timeline entries", font(10.5), FG_DIM());
            } else {
                let mut open_revision = None;
                for (index, (hash, subject)) in self.timeline_cache.clone().iter().take(5).enumerate() {
                    let y = timeline_header.bottom() + 15.0 + index as f32 * 19.0;
                    if y+9. > timeline.bottom() {break;}
                    let row = Rect::from_min_size(Pos2::new(rect.left() + 12.0, y - 9.0), Vec2::new(rect.width() - 24.0, 18.0));
                    let response = Self::hover_response(ui, row, &format!("timeline-{hash}"));
                    Self::paint_hover(ui, &response, row, 3, 0x10);
                    if response.clicked() { open_revision = Some(hash.clone()); }
                    p.text(Pos2::new(rect.left() + 25.0, y), Align2::CENTER_CENTER, icons::HISTORY.to_string(), font(10.5), FG_DIM());
                    let max_chars = ((rect.width() - 115.0) / 6.2).max(10.0) as usize;
                    let subj_disp = if subject.chars().count() > max_chars {
                        format!("{}...", subject.chars().take(max_chars.saturating_sub(3)).collect::<String>())
                    } else { subject.clone() };
                    p.text(Pos2::new(rect.left() + 41.0, y), Align2::LEFT_CENTER, subj_disp, font(11.0), FG());
                    p.text(Pos2::new(rect.right() - 14.0, y), Align2::RIGHT_CENTER, hash, mono(10.0), FG_DIM());
                }
                if let Some(hash) = open_revision { self.open_timeline_diff(&hash); }
            }
        }
    }


    fn open_timeline_diff(&mut self, hash: &str) {
        let mut command = crate::quiet_command("git");
        command.args(["diff", hash]).current_dir(&self.workspace);
        if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.as_ref()) {
            if let Ok(relative) = path.strip_prefix(&self.workspace) { command.arg("--").arg(relative); }
        }
        let mut diff = command.output().ok().and_then(|output| String::from_utf8(output.stdout).ok()).unwrap_or_default();
        if diff.trim().is_empty() { diff = "No diff available.".into(); }
        self.untitled_count += 1;
        let mut tab = EditorTab::untitled(self.untitled_count);
        tab.title = format!("{} ↔ Working Tree", hash);
        tab.content = diff.clone();
        tab.saved = diff;
        tab.language_override = Some("Diff".into());
        tab.read_only = true;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn open_file_diff(&mut self, left: PathBuf, right: PathBuf, title: Option<String>) {
        let mut diff = crate::quiet_command("diff").args(["-u"]).arg(&left).arg(&right).output()
            .ok().and_then(|output| String::from_utf8(output.stdout).ok()).unwrap_or_default();
        if diff.trim().is_empty() { diff = "No differences.".into(); }
        self.untitled_count += 1;
        let mut tab = EditorTab::untitled(self.untitled_count);
        tab.title = title.unwrap_or_else(|| format!("{} ↔ {}", left.file_name().unwrap_or_default().to_string_lossy(), right.file_name().unwrap_or_default().to_string_lossy()));
        tab.content = diff.clone();
        tab.saved = diff;
        tab.language_override = Some("Diff".into());
        tab.read_only = true;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn git_status(&mut self) -> String {
        if self.git_status_dirty {
            let output = crate::quiet_command("git")
                .arg("-C")
                .arg(&self.workspace)
                .args(["status", "--short"])
                .output();
            self.git_status_cache = match output {
                Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout).to_string(),
                _ => String::new(),
            };
            self.git_branch_cache = crate::quiet_command("git")
                .arg("-C").arg(&self.workspace)
                .args(["branch", "--show-current"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .unwrap_or_default();
            self.git_merging = self.workspace.join(".git/MERGE_HEAD").exists();
            if self.git_merging && self.git_commit_message.trim().is_empty() {
                if let Ok(msg) = fs::read_to_string(self.workspace.join(".git/MERGE_MSG")) {
                    self.git_commit_message = msg.lines().next().unwrap_or("").to_string();
                }
            }
            self.git_has_upstream = crate::quiet_command("git")
                .arg("-C").arg(&self.workspace)
                .args(["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
                .output()
                .is_ok_and(|output| output.status.success());
            let counts = crate::quiet_command("git")
                .arg("-C").arg(&self.workspace)
                .args(["rev-list", "--left-right", "--count", "@{upstream}...HEAD"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .unwrap_or_default();
            let mut parts = counts.split_whitespace();
            self.git_behind = parts.next().and_then(|value| value.parse().ok()).unwrap_or(0);
            self.git_ahead = parts.next().and_then(|value| value.parse().ok()).unwrap_or(0);
            let log_commits = |range: &str| -> Vec<(String, String)> {
                crate::quiet_command("git")
                    .arg("-C").arg(&self.workspace)
                    .args(["log", "--format=%h%x00%s", "-n", "8", range])
                    .output()
                    .ok()
                    .filter(|output| output.status.success())
                    .map(|output| String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| line.split_once('\0').map(|(hash, subject)| (hash.to_string(), subject.to_string()))).collect())
                    .unwrap_or_default()
            };
            self.git_graph_cache.clear();
            self.git_outgoing_commits = if self.git_has_upstream && self.git_ahead > 0 { log_commits("@{upstream}..HEAD") } else { Vec::new() };
            self.git_incoming_commits = if self.git_has_upstream && self.git_behind > 0 { log_commits("HEAD..@{upstream}") } else { Vec::new() };
            self.git_diff_cache.clear();
            if let Ok(diff_output) = crate::quiet_command("git")
                .arg("-C").arg(&self.workspace)
                .args(["diff", "--unified=0", "--"])
                .output()
            {
                let diff = String::from_utf8_lossy(&diff_output.stdout);
                let mut current_path: Option<PathBuf> = None;
                for line in diff.lines() {
                    if let Some(path) = line.strip_prefix("+++ b/") {
                        current_path = Some(PathBuf::from(path));
                    } else if line.starts_with("@@") {
                        let Some(path) = current_path.clone() else { continue; };
                        let Some((_, added)) = line.split_once('+') else { continue; };
                        let added_spec = added.split_whitespace().next().unwrap_or("");
                        let mut parts = added_spec.split(',');
                        let start = parts.next().and_then(|value| value.parse::<usize>().ok()).unwrap_or(0);
                        let count = parts.next().and_then(|value| value.parse::<usize>().ok()).unwrap_or(1);
                        let deleted = line.split_once('-').and_then(|(_, spec)| spec.split_whitespace().next()).unwrap_or("0");
                        let old_count = deleted.split(',').nth(1).and_then(|value| value.parse::<usize>().ok()).unwrap_or(1);
                        if count == 0 {
                            self.git_diff_cache.entry(path).or_default().push((start.saturating_sub(1), '-'));
                        } else {
                            let marker = if old_count == 0 { '+' } else { '~' };
                            for changed in start..start + count { self.git_diff_cache.entry(path.clone()).or_default().push((changed, marker)); }
                        }
                    }
                }
            }
            self.git_status_dirty = false;
        }
        self.git_status_cache.clone()
    }

    fn draw_source_control_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, "Source Control", font(11.5), FG());
        let refresh_r = Rect::from_center_size(Pos2::new(rect.right() - 40.0, rect.top() + 18.0), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, refresh_r, icons::REFRESH, "scm-refresh", false, 12.0) {
            self.git_status_dirty = true;
        }
        let more_r = Rect::from_center_size(Pos2::new(rect.right() - 18.0, rect.top() + 18.0), Vec2::splat(20.0));
        Self::draw_icon_button_sized(ui, more_r, icons::ELLIPSIS, "scm-more", false, 12.0);
        let status = self.git_status();
        let is_git_repo = self.workspace.join(".git").exists() || !self.git_branch_cache.is_empty();
        if !is_git_repo && status.trim().is_empty() {
            p.text(Pos2::new(rect.left() + 16.0, rect.top() + 56.0), Align2::LEFT_CENTER, "No source control providers registered.", font(12.0), FG_DIM());
            return;
        }
        let branch_button = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.top() + 36.0), Vec2::new(rect.width() - 28.0, 22.0));
        let branch_response = Self::hover_response(ui, branch_button, "source-control-branch");
        p.rect_filled(branch_button, CornerRadius::same(2), BG());
        p.rect_stroke(branch_button, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        Self::paint_hover(ui, &branch_response, branch_button, 2, 0x10);
        p.text(branch_button.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, format!("{} {}", icons::SOURCE_CONTROL, self.git_branch_cache), font(10.5), FG());
        p.text(branch_button.right_center() + Vec2::new(-9.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(9.0), FG_DIM());
        if branch_response.clicked() { self.branch_menu_open = !self.branch_menu_open; }
        if self.branch_menu_open {
            if let Ok(output) = crate::quiet_command("git").args(["branch", "--format=%(refname:short)"]).current_dir(&self.workspace).output() {
                let branches = String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect::<Vec<_>>();
                let menu = Rect::from_min_size(branch_button.left_bottom() + Vec2::new(0.0, 2.0), Vec2::new(branch_button.width(), branches.len().min(7) as f32 * 22.0 + 36.0));
                p.rect_filled(menu, CornerRadius::same(3), PANEL_ALT());
                p.rect_stroke(menu, CornerRadius::same(3), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                for (index, branch) in branches.iter().take(7).enumerate() {
                    let row = Rect::from_min_size(Pos2::new(menu.left() + 3.0, menu.top() + 4.0 + index as f32 * 22.0), Vec2::new(menu.width() - 6.0, 21.0));
                    let response = Self::hover_response(ui, row, &format!("branch-{branch}"));
                    Self::paint_hover(ui, &response, row, 2, 0x12);
                    p.text(row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, branch, font(10.5), FG());
                    if response.clicked() {
                        let _ = crate::quiet_command("git").args(["checkout", branch]).current_dir(&self.workspace).output();
                        self.branch_menu_open = false;
                        self.git_status_dirty = true;
                        self.notify(format!("Switched to branch {branch}"));
                    }
                }
                let create_y = menu.top() + 4.0 + branches.len().min(7) as f32 * 22.0 + 3.0;
                let input = Rect::from_min_size(Pos2::new(menu.left() + 5.0, create_y), Vec2::new(menu.width() - 72.0, 21.0));
                p.rect_filled(input, CornerRadius::same(2), BG());
                p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(5.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_branch_name).frame(Frame::NONE).margin(Margin::ZERO).font(font(10.0)).text_color(FG()).hint_text("New branch").desired_width(input.width()));
                });
                let create = Rect::from_min_size(Pos2::new(input.right() + 5.0, create_y), Vec2::new(56.0, 21.0));
                let enter_create = ui.input(|i| i.key_pressed(Key::Enter)) && !self.new_branch_name.trim().is_empty();
                if (Self::text_button(ui, create, "Create", "create-branch", false) || enter_create) && !self.new_branch_name.trim().is_empty() {
                    let branch = self.new_branch_name.trim().to_string();
                    let output = crate::quiet_command("git").args(["checkout", "-b", &branch]).current_dir(&self.workspace).output();
                    if output.is_ok_and(|output| output.status.success()) {
                        self.notify(format!("Created branch {branch}"));
                        self.new_branch_name.clear();
                        self.branch_menu_open = false;
                    } else { self.notify(format!("Could not create branch {branch}")); }
                    self.git_status_dirty = true;
                }
            }
        }
        let input = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.top() + 64.0), Vec2::new(rect.width() - 28.0, 54.0));
        p.rect_filled(input, CornerRadius::same(2), BG());
        p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(8.0, 5.0))).layout(Layout::top_down(Align::Min)), |ui| {
            ui.add(egui::TextEdit::multiline(&mut self.git_commit_message).frame(Frame::NONE).margin(Margin::ZERO).font(font(13.0)).text_color(FG()).hint_text("Message").desired_width(input.width() - 16.0).desired_rows(2));
        });
        let commit_rect = Rect::from_min_size(Pos2::new(input.left(), input.bottom() + 7.0), Vec2::new(input.width(), 24.0));
        let ctrl_enter_commit = ui.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.ctrl && !modifiers.shift)));
        if (Self::text_button(ui, commit_rect, if self.git_merging { "✓ Continue" } else { "Commit" }, "git-commit", true) || ctrl_enter_commit) && !self.git_commit_message.trim().is_empty() {
            let message = self.git_commit_message.trim().to_string();
            let has_staged = self.git_status_cache.lines().any(|line| line.chars().next().is_some_and(|status| status != ' ' && status != '?'));
            if !has_staged {
                if self.custom_setting("git.enableSmartCommit", true) {
                    let _ = crate::quiet_command("git").args(["add", "-A"]).current_dir(&self.workspace).output();
                } else {
                    self.notify("No staged changes to commit (stage changes or enable git.enableSmartCommit)");
                    return;
                }
            }
            if let Ok(output) = crate::quiet_command("git").args(["commit", "-m"]).arg(&message).current_dir(&self.workspace).output() {
                if output.status.success() {
                    self.git_commit_message.clear();
                    self.notify("Commit created");
                } else {
                    let error = String::from_utf8_lossy(&output.stderr).trim().lines().next().unwrap_or("Git commit failed").to_string();
                    self.notify(error);
                }
            }
            self.git_status_dirty = true;
        }
        let changed = status.lines().count();
        p.text(Pos2::new(rect.left() + 16.0, input.bottom() + 47.0), Align2::LEFT_CENTER, "CHANGES", bold(10.5), FG_DIM());
        if changed > 0 {
            let badge_text = changed.to_string();
            let badge_w = (badge_text.len() as f32 * 6.5 + 10.0).max(18.0);
            let badge_r = Rect::from_min_size(Pos2::new(rect.right() - 16.0 - badge_w, input.bottom() + 39.0), Vec2::new(badge_w, 16.0));
            p.rect_filled(badge_r, CornerRadius::same(8), Color32::from_rgb(0x4d, 0x4d, 0x4d));
            p.text(badge_r.center(), Align2::CENTER_CENTER, badge_text, font(10.0), FG_BRIGHT());
        }
        let mut y = input.bottom() + 67.0;
        let mut entries: Vec<(bool, &str)> = Vec::new();
        for line in status.lines() {
            let x_status = line.chars().next().unwrap_or(' ');
            let y_status = line.chars().nth(1).unwrap_or(' ');
            if x_status != ' ' && x_status != '?' { entries.push((true, line)); }
            if y_status != ' ' || x_status == '?' { entries.push((false, line)); }
        }
        let mut current_section = None;
        let has_staged_group = entries.iter().any(|(staged, _)| *staged);
        let has_unstaged_group = entries.iter().any(|(staged, _)| !*staged);
        let single_group = !(has_staged_group && has_unstaged_group);
        for (staged_section, line) in entries.iter().take(24) {
            if current_section != Some(*staged_section) {
                current_section = Some(*staged_section);
                let xy = &line[..2.min(line.len())];
                let conflicted = xy.contains('U') || xy == "AA" || xy == "DD";
                let heading = if conflicted && !*staged_section { "Merge Changes" } else if *staged_section { "Staged Changes" } else { "Changes" };
                let header_visible = !(single_group && heading == "Changes");
                if header_visible { p.text(Pos2::new(rect.left() + 14.0, y), Align2::LEFT_CENTER, heading, font(10.5), FG_DIM()); }
                let all_rect = Rect::from_center_size(Pos2::new(rect.right() - 24.0, y), Vec2::splat(17.0));
                let all_response = Self::hover_response(ui, all_rect, &format!("git-section-all-{staged_section}"));
                if header_visible {
                    Self::paint_hover(ui, &all_response, all_rect, 3, 0x18);
                    p.text(all_rect.center(), Align2::CENTER_CENTER, if *staged_section { "-" } else { "+" }, font(12.0), FG_DIM());
                }
                if all_response.clicked() && header_visible {
                    if *staged_section {
                        let _ = crate::quiet_command("git").args(["reset"]).current_dir(&self.workspace).output();
                    } else {
                        let _ = crate::quiet_command("git").args(["add", "-A"]).current_dir(&self.workspace).output();
                    }
                    self.git_status_dirty = true;
                }
                if !(single_group && heading == "Changes") { y += 19.0; }
            }
            let path_text = line.get(3..).unwrap_or(line).trim();
            if path_text.is_empty() { continue; }
            let row = Rect::from_min_size(Pos2::new(rect.left() + 8.0, y), Vec2::new(rect.width() - 16.0, 21.0));
            let response = Self::hover_response(ui, row, &format!("git-{staged_section}-{line}"));
            Self::paint_hover(ui, &response, row, 3, 0x12);
            let status_color = if line.starts_with(" M") || line.starts_with("M") { Color32::from_rgb(0xd7,0xba,0x7d) } else { Color32::from_rgb(0x7d,0xb5,0x88) };
            let (file_glyph, file_color) = file_icon(path_text);
            p.text(row.left_center() + Vec2::new(14.0, 0.0), Align2::CENTER_CENTER, file_glyph.to_string(), seti_font(12.0), file_color);
            p.text(row.left_center() + Vec2::new(26.0, 0.0), Align2::LEFT_CENTER, path_text.to_string(), font(13.0), FG());
            p.text(row.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, line.chars().take(2).collect::<String>().trim().to_string(), font(10.0), status_color);
            let discard_rect = Rect::from_center_size(row.right_center() + Vec2::new(-52.0, 0.0), Vec2::splat(17.0));
            let discard_response = Self::hover_response(ui, discard_rect, &format!("git-discard-{staged_section}-{line}"));
            Self::paint_hover(ui, &discard_response, discard_rect, 3, 0x18);
            if response.hovered() { p.text(discard_rect.center(), Align2::CENTER_CENTER, icons::DISCARD.to_string(), font(10.5), FG_DIM()); }
            if discard_response.clicked() {
                self.confirm_discard = Some(self.workspace.join(path_text));
            }
            let stage_rect = Rect::from_center_size(row.right_center() + Vec2::new(-32.0, 0.0), Vec2::splat(17.0));
            let stage_response = Self::hover_response(ui, stage_rect, &format!("git-stage-{staged_section}-{line}"));
            Self::paint_hover(ui, &stage_response, stage_rect, 3, 0x18);
            if response.hovered() { p.text(stage_rect.center(), Align2::CENTER_CENTER, if *staged_section { "-" } else { "+" }, font(12.0), FG_DIM()); }
            if stage_response.clicked() {
                let operation = if *staged_section { "reset" } else { "add" };
                let _ = crate::quiet_command("git").arg(operation).arg("--").arg(path_text).current_dir(&self.workspace).output();
                self.git_status_dirty = true;
            } else if response.clicked() {
                let path = self.workspace.join(path_text);
                if path.is_file() { self.open_working_tree_diff(path); }
            }
            y += 21.0;
        }
        for (heading, commits) in [("Outgoing Changes", self.git_outgoing_commits.clone()), ("Incoming Changes", self.git_incoming_commits.clone())] {
            if commits.is_empty() { continue; }
            y += 10.0;
            p.text(Pos2::new(rect.left() + 14.0, y), Align2::LEFT_CENTER, heading, font(10.5), FG_DIM());
            y += 19.0;
            for (hash, subject) in commits.iter().take(8) {
                let row = Rect::from_min_size(Pos2::new(rect.left() + 8.0, y), Vec2::new(rect.width() - 16.0, 21.0));
                let response = Self::hover_response(ui, row, &format!("git-commit-{heading}-{hash}"));
                Self::paint_hover(ui, &response, row, 3, 0x12);
                p.text(row.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, subject, font(13.0), FG());
                p.text(row.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, hash, font(10.0), FG_DIM());
                y += 21.0;
            }
        }
        y += 10.0;
        let graph_header = Rect::from_min_size(Pos2::new(rect.left() + 4.0, y - 10.0), Vec2::new(rect.width() - 8.0, 20.0));
        let graph_response = Self::hover_response(ui, graph_header, "git-graph-header");
        Self::paint_hover(ui, &graph_response, graph_header, 3, 0x10);
        if graph_response.clicked() {
            self.git_graph_expanded = !self.git_graph_expanded;
        }
        p.text(graph_header.left_center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, if self.git_graph_expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(10.0), FG_DIM());
        p.text(graph_header.left_center() + Vec2::new(22.0, 0.0), Align2::LEFT_CENTER, "Graph", font(10.5), FG_DIM());
        if self.git_graph_expanded {
            if self.git_graph_cache.is_empty() {
                self.git_graph_cache = crate::quiet_command("git").args(["log", "-20", "--pretty=format:%h%x00%an%x00%s"]).current_dir(&self.workspace).output().ok()
                    .filter(|output| output.status.success())
                    .map(|output| String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| {
                        let mut parts = line.split('\0');
                        let hash = parts.next()?.to_string();
                        let author = parts.next().unwrap_or("").to_string();
                        let subject = parts.next().unwrap_or("").to_string();
                        Some((hash, author, subject))
                    }).collect())
                    .unwrap_or_default();
            }
            let line_x = rect.left() + 22.0;
            let row_h = 21.0;
            let count = self.git_graph_cache.len().min(10);
            for index in 0..count {
                let Some((hash, _author, subject)) = self.git_graph_cache.get(index).cloned() else { continue; };
                if y + row_h > rect.bottom() - 4.0 { break; }
                let row = Rect::from_min_size(Pos2::new(rect.left() + 8.0, y), Vec2::new(rect.width() - 16.0, row_h));
                let response = Self::hover_response(ui, row, &format!("git-graph-{hash}"));
                Self::paint_hover(ui, &response, row, 3, 0x12);
                if index + 1 < count {
                    p.line_segment([Pos2::new(line_x, row.center().y + 5.0), Pos2::new(line_x, row.center().y + row_h + 5.0)], Stroke::new(1.0, Color32::from_rgb(0x3f, 0x55, 0x66)));
                }
                let dot_color = if index == 0 { Color32::from_rgb(0x4e, 0x94, 0xce) } else { Color32::from_rgb(0x85, 0x88, 0x89) };
                p.circle_filled(Pos2::new(line_x, row.center().y), 3.5, dot_color);
                if index == 0 { p.circle_stroke(Pos2::new(line_x, row.center().y), 5.5, Stroke::new(1.0, dot_color)); }
                let max_subj = (((row.width() - 88.0) / 6.2).max(10.0)) as usize;
                let subj_text = if subject.chars().count() > max_subj {
                    format!("{}…", subject.chars().take(max_subj.saturating_sub(1)).collect::<String>())
                } else {
                    subject
                };
                p.text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, subj_text, font(11.5), FG());
                p.text(row.right_center() + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, hash, mono(9.5), FG_DIM());
                y += row_h;
            }
        }
    }

    fn draw_extensions_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, "Extensions", bold(12.5), FG());
        let input = Rect::from_min_size(Pos2::new(rect.left() + 16.0, rect.top() + 38.0), Vec2::new(rect.width() - 32.0, 25.0));
        p.rect_filled(input, CornerRadius::same(3), PANEL_ALT());
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(8.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.extensions_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(13.0)).text_color(FG()).hint_text("Search Extensions in Marketplace").desired_width(input.width()));
        });
        p.rect_stroke(input, CornerRadius::same(3), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        let filter_r = Rect::from_center_size(Pos2::new(input.right() - 14.0, input.center().y), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, filter_r, icons::FILTER, "ext-filter-btn", false, 12.0) {
            self.extensions_query = if self.extensions_query.trim() == "@installed" { "@popular".into() } else { "@installed".into() };
        }
        let refresh_r = Rect::from_center_size(Pos2::new(rect.right() - 38.0, rect.top() + 18.0), Vec2::splat(22.0));
        if Self::draw_icon_button_sized(ui, refresh_r, icons::REFRESH, "ext-refresh-btn", false, 13.0) {
            self.extension_results.clear();
            self.extension_search_query.clear();
            self.extension_host.refresh();
        }
        p.text(Pos2::new(rect.right() - 18.0, rect.top() + 18.0), Align2::CENTER_CENTER, icons::MORE_ACTIONS.to_string(), font(13.0), FG());
        if let Some((installing_id, rx)) = &self.extension_install_rx {
            if let Ok(result) = rx.try_recv() {
                let installing_id = installing_id.clone();
                self.extension_installing.remove(&installing_id);
                self.extension_install_rx = None;
                match result {
                    Ok(()) => {
                        self.extension_installed.insert(installing_id.clone(), true);
                        self.extension_host.refresh();
                        if let Some(info) = self.extension_host.infos.iter().find(|info| info.id == installing_id).cloned() {
                            if info.activation_events.is_empty() || info.activation_events.iter().any(|event| event == "*" || event == "onStartupFinished") { self.extension_host.start(&info); }
                        }
                        self.save_user_settings();
                        self.notify(format!("{installing_id} installed"));
                    }
                    Err(error) => self.notify(format!("Extension install failed: {error}")),
                }
            }
        }
        let query_text = self.extensions_query.trim().to_string();
        if let Some(rx) = &self.extension_search_rx {
            if let Ok(result) = rx.try_recv() {
                if let Ok(results) = result { self.extension_results = results; }
                self.extension_search_rx = None;
            }
        }
        if query_text.chars().count() >= 2 && query_text != self.extension_search_query && self.extension_search_rx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let query = query_text.clone();
            std::thread::spawn(move || { let _ = tx.send(marketplace_search(&query)); });
            self.extension_search_rx = Some(rx);
            self.extension_search_query = query_text.clone();
        }
        let mut items: Vec<(MarketplaceExtension, bool)> = vec![
            (("Rust Analyzer".into(), "rust-lang.rust-analyzer".into(), "Rust language support".into(), String::new(), 0.0, 0.0, false, String::new(), "rust-lang".into()), true),
        ];
        for installed in installed_extension_metadata() {
            if !items.iter().any(|(item, _)| item.1 == installed.1) {
                items.push((installed, true));
            }
        }
        if query_text.chars().count() >= 2 && !self.extension_results.is_empty() {
            items = self.extension_results.iter().map(|extension| (extension.clone(), extension.1 == "rust-lang.rust-analyzer")).collect();
        } else if query_text.is_empty() {
            if self.activity == Activity::Extensions && self.sidebar_visible && self.extension_results.is_empty() && self.extension_search_rx.is_none() && self.extension_search_query != "@popular" {
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || { let _ = tx.send(marketplace_search("")); });
                self.extension_search_rx = Some(rx);
                self.extension_search_query = "@popular".into();
            }
            if self.extension_search_query == "@popular" && !self.extension_results.is_empty() {
                for extension in self.extension_results.clone() {
                    if !items.iter().any(|(item, _)| item.1 == extension.1) {
                        items.push((extension, false));
                    }
                }
            }
        }
        let query = self.extensions_query.to_lowercase();
        let scroll = self.extensions_scroll;
        let content_height = rect.height() - 78.0;
        let mut total_height = 0.0f32;
        let installed_count = items.iter().filter(|(_, default)| true).count();
        let mut sections: Vec<(&str, Vec<(MarketplaceExtension, bool)>)> = Vec::new();
        let query_lower = query_text.to_lowercase();
        if query_text.is_empty() {
            let installed_items: Vec<(MarketplaceExtension, bool)> = items.iter().filter(|(extension, default)| *self.extension_installed.get(extension.1.as_str()).unwrap_or(default)).cloned().collect();
            let popular_items: Vec<(MarketplaceExtension, bool)> = items.iter().filter(|(extension, default)| !*self.extension_installed.get(extension.1.as_str()).unwrap_or(default)).cloned().collect();
            if !installed_items.is_empty() { sections.push(("Installed", installed_items)); }
            if !popular_items.is_empty() { sections.push(("Popular", popular_items)); }
        } else if query_lower == "@installed" || query_lower == "@enabled" {
            let installed_items: Vec<(MarketplaceExtension, bool)> = items.iter().filter(|(extension, default)| *self.extension_installed.get(extension.1.as_str()).unwrap_or(default)).cloned().collect();
            sections.push(("Installed", installed_items));
        } else if query_lower == "@disabled" {
            let disabled_items: Vec<(MarketplaceExtension, bool)> = items.iter().filter(|(extension, default)| !*self.extension_installed.get(extension.1.as_str()).unwrap_or(default)).cloned().collect();
            sections.push(("Disabled", disabled_items));
        } else if query_lower == "@popular" {
            sections.push(("Popular", items));
        } else {
            sections.push(("", items));
        }
        let _ = installed_count;
        // drain completed icon downloads
        let pending_ids: Vec<String> = self.extension_icon_pending.keys().cloned().collect();
        for icon_id in pending_ids {
            if let Some(rx) = self.extension_icon_pending.get(&icon_id) {
                if let Ok(result) = rx.try_recv() {
                    if let Ok(bytes) = result { self.extension_icon_bytes.insert(icon_id.clone(), bytes); }
                    self.extension_icon_pending.remove(&icon_id);
                }
            }
        }
        let list_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 72.0), rect.max);
        let p = ui.painter().with_clip_rect(list_rect.intersect(ui.clip_rect()));
        let mut y = list_rect.top() + 2.0 - scroll;
        for (section, section_items) in sections {
            let mut collapsed = false;
            if !section.is_empty() {
                collapsed = self.extensions_collapsed.contains(section);
                let hdr = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 22.0));
                if hdr.bottom() > list_rect.top() && hdr.top() < list_rect.bottom() {
                    let hdr_resp = Self::hover_response(ui, hdr, &format!("ext-sec-{section}"));
                    Self::paint_hover(ui, &hdr_resp, hdr, 0, 0x0e);
                    if hdr_resp.clicked() {
                        if collapsed { self.extensions_collapsed.remove(section); } else { self.extensions_collapsed.insert(section.to_string()); }
                    }
                    let chev = if collapsed { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN };
                    p.text(Pos2::new(rect.left() + 14.0, hdr.center().y), Align2::CENTER_CENTER, chev.to_string(), font(11.0), FG());
                    p.text(Pos2::new(rect.left() + 24.0, hdr.center().y), Align2::LEFT_CENTER, section.to_uppercase(), bold(10.5), FG());
                    // Count badge pill (VS Code extensionsViewlet.css)
                    let badge_txt = section_items.len().to_string();
                    let bw = (badge_txt.len() as f32 * 6.5 + 10.0).max(18.0);
                    let br = Rect::from_center_size(Pos2::new(rect.right() - 18.0 - bw * 0.5, hdr.center().y), Vec2::new(bw, 15.0));
                    p.rect_filled(br, CornerRadius::same(8), Color32::from_rgb(0x3a, 0x3d, 0x41));
                    p.text(br.center(), Align2::CENTER_CENTER, badge_txt, font(9.5), FG());
                }
                y += 24.0;
                total_height += 24.0;
            }
            if collapsed { continue; }
            for (extension, default_installed) in section_items {
                let (name, id, description, download_url, installs, rating, verified, icon_url, publisher_display) = extension.clone();
                total_height += 56.0;
                let row = Rect::from_min_size(Pos2::new(rect.left() + 7.0, y), Vec2::new(rect.width() - 14.0, 52.0));
                y += 56.0;
                if row.bottom() < rect.top() + 70.0 || row.top() > rect.bottom() { continue; }
                let installed = *self.extension_installed.get(id.as_str()).unwrap_or(&default_installed);
                if query_text.chars().count() < 2 && !query.is_empty() && !name.to_lowercase().contains(&query) && !id.to_lowercase().contains(&query) { continue; }
                let response = Self::hover_response(ui, row, &format!("extension-{id}"));
                Self::paint_hover(ui, &response, row, 4, 0x12);
                let icon_rect = Rect::from_min_size(row.left_top() + Vec2::new(10.0, 10.0), Vec2::splat(32.0));
                let texture = self.extension_icon_textures.get(&id).cloned();
                if texture.is_none() && !icon_url.is_empty() && !self.extension_icon_pending.contains_key(&id) {
                    if let Some(bytes) = self.extension_icon_bytes.get(&id).cloned() {
                        if let Ok(image) = image::load_from_memory(&bytes) {
                            let rgba = image.to_rgba8();
                            let size = [rgba.width() as usize, rgba.height() as usize];
                            let handle = ui.ctx().load_texture(format!("ext-{id}"), egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), egui::TextureOptions::LINEAR);
                            self.extension_icon_textures.insert(id.clone(), handle);
                        }
                    } else {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let url = icon_url.clone();
                        std::thread::spawn(move || {
                            let result = ureq::get(&url).set("User-Agent", "rust-code").call().map_err(|error| error.to_string()).and_then(|response| {
                                let mut bytes = Vec::new();
                                std::io::Read::read_to_end(&mut std::io::Read::take(&mut response.into_reader(), 2 * 1024 * 1024), &mut bytes).map_err(|error| error.to_string())?;
                                Ok(bytes)
                            });
                            let _ = tx.send(result);
                        });
                        self.extension_icon_pending.insert(id.clone(), rx);
                    }
                }
                if let Some(texture) = texture {
                    p.image(texture.id(), icon_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                } else {
                    p.rect_filled(icon_rect, CornerRadius::same(5), Color32::from_rgb(0x2f, 0x79, 0xa5));
                    p.text(icon_rect.center(), Align2::CENTER_CENTER, icons::EXTENSIONS.to_string(), font(16.0), Color32::WHITE);
                }
                let name_width = ui.fonts_mut(|fonts| fonts.layout_no_wrap(name.clone(), font(13.0), FG()).size().x);
                let max_name_width = row.width() - 53.0 - 70.0;
                let display_name = if name_width > max_name_width {
                    let mut truncated = name.clone();
                    while truncated.len() > 3 && ui.fonts_mut(|fonts| fonts.layout_no_wrap(format!("{truncated}..."), font(13.0), FG()).size().x) > max_name_width { truncated.pop(); }
                    format!("{truncated}...")
                } else { name.clone() };
                p.text(row.left_top() + Vec2::new(53.0, 11.0), Align2::LEFT_CENTER, display_name, font(13.0), FG());
                let desc_width_max = row.width() - 53.0 - 70.0;
                let mut desc = description.clone();
                while desc.len() > 3 && ui.fonts_mut(|fonts| fonts.layout_no_wrap(format!("{desc}..."), font(10.0), FG_DIM()).size().x) > desc_width_max { desc.pop(); }
                if desc != description { desc = format!("{desc}..."); }
                p.text(row.left_top() + Vec2::new(53.0, 25.0), Align2::LEFT_CENTER, desc, font(10.0), FG_DIM());
                let mut stats = String::new();
                if installs > 0.0 {
                    let formatted = if installs >= 1_000_000.0 { format!("{:.1}M", installs / 1_000_000.0) } else if installs >= 1_000.0 { format!("{:.0}K", installs / 1_000.0) } else { format!("{}", installs as u64) };
                    stats = formatted;
                }
                if rating > 0.0 {
                    if stats.is_empty() { stats = format!("\u{2605} {:.1}", rating); } else { stats = format!("{stats}  \u{2605} {:.1}", rating); }
                }
                if !stats.is_empty() {
                    p.text(Pos2::new(row.right() - 8.0, row.top() + 11.0), Align2::RIGHT_CENTER, stats, font(9.0), FG_DIM());
                }
                let publisher_label = if verified { format!("{} {}", icons::VERIFIED, publisher_display) } else { publisher_display.clone() };
                p.text(row.left_top() + Vec2::new(53.0, 40.0), Align2::LEFT_CENTER, publisher_label, font(9.5), if verified { Color32::from_rgb(0x48, 0xa0, 0xc7) } else { FG_DIM() });
                let safe_id: String = id.chars().map(|ch| if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') { ch } else { '_' }).collect();
                let extension_dir = config_dir().map(|path| path.join("extensions").join(&safe_id));
                let can_uninstall = installed && extension_dir.as_ref().is_some_and(|path| path.exists());
                let action = if installed { if can_uninstall { "Uninstall" } else { "Disable" } } else { "Install" };
                let action_rect = Rect::from_min_size(Pos2::new(row.right() - 66.0, row.top() + 28.0), Vec2::new(55.0, 19.0));
                let is_installing = self.extension_installing.contains(id.as_str());
                let mut clicked_action = false;
                if is_installing {
                    p.text(action_rect.center(), Align2::CENTER_CENTER, "Installing", font(9.5), FG_DIM());
                } else if Self::text_button(ui, action_rect, action, &format!("extension-action-{id}"), !installed) {
                    clicked_action = true;
                }
                if clicked_action {
                    if installed {
                        if can_uninstall {
                            if let Some(path) = extension_dir { let _ = fs::remove_dir_all(path); }
                            if let Some(root) = config_dir() { let _ = fs::remove_file(root.join("extensions").join(format!("{safe_id}.vsix"))); }
                            self.notify(format!("{} uninstalled", name));
                        } else {
                            self.notify(format!("{} disabled", name));
                        }
                        self.extension_host.stop(&id);
                        self.extension_installed.insert(id.to_string(), false);
                        self.save_user_settings();
                        if id == "rust-lang.rust-analyzer" {
                            self.lsp = None;
                            self.lsp_startup = None;
                            self.lsp_completions.clear();
                        }
                    } else if !download_url.is_empty() {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let extension_id = id.clone();
                        let url = download_url.clone();
                        std::thread::spawn(move || { let _ = tx.send(install_extension_vsix(&extension_id, &url)); });
                        self.extension_installing.insert(id.clone());
                        self.extension_install_rx = Some((id.clone(), rx));
                        self.notify(format!("Installing {name}"));
                    } else {
                        self.extension_installed.insert(id.to_string(), true);
                        self.notify(format!("{} installed", name));
                        self.save_user_settings();
                    }
                    if id == "rust-lang.rust-analyzer" && !installed {
                        self.lsp_failed_languages.remove("rust");
                    }
                }
                let clicked_details = response.clicked() && !clicked_action && ui.input(|input| input.pointer.interact_pos()).is_none_or(|pos| !action_rect.contains(pos));
                if clicked_details {
                    let title = format!("Extension: {name}");
                    if let Some(index) = self.tabs.iter().position(|tab| tab.title == title) {
                        self.active_tab = index;
                    } else {
                        self.untitled_count += 1;
                        let mut tab = EditorTab::untitled(self.untitled_count);
                        tab.title = title;
                        tab.content = format!("# {name}\n\n`{id}`\n\n{description}\n\n**Status:** {}\n\n**Marketplace:** https://marketplace.visualstudio.com/items?itemName={id}\n", if installed { "Installed" } else { "Not installed" });
                        tab.saved = tab.content.clone();
                        tab.language_override = Some("Markdown".into());
                        tab.read_only = true;
                        self.tabs.push(tab);
                        self.active_tab = self.tabs.len() - 1;
                    }
                }
            }
        }
        let clip = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 70.0), rect.max);
        let _ = clip;
        if rect.contains(ui.input(|input| input.pointer.hover_pos()).unwrap_or_default()) {
            let delta = ui.input(|input| input.smooth_scroll_delta.y);
            if delta != 0.0 {
                let max_scroll = (total_height - content_height).max(0.0);
                self.extensions_scroll = (self.extensions_scroll - delta).clamp(0.0, max_scroll);
            }
        }
    }

    fn draw_simple_sidebar(&mut self, ui: &mut Ui, rect: Rect, title: &str, body: &str) {
        let p = ui.painter().clone();
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, title, bold(12.5), FG());
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 56.0), Align2::LEFT_CENTER, body, font(13.0), FG_DIM());
    }

    fn draw_group_clipped(&mut self,ui:&mut Ui,rect:Rect,group:usize) {
        if rect.width()<16. || rect.height()<16. { return; }
        ui.push_id(("editor-group",group),|ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            self.draw_editor_group(ui,rect,group);
        });
    }

    fn draw_editor_group(&mut self, ui: &mut Ui, rect: Rect, group: usize) {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            if ui.input(|i| i.pointer.any_click()) && rect.contains(pos) {
                self.focused_editor_group = group;
                self.explorer.focused=false;
                self.terminal_focused = false;
            }
        }
        let p = ui.painter().clone();
        let card_radius = CornerRadius::same(FLOATING_PANEL_RADIUS);
        p.rect_filled(rect,card_radius,EDITOR_BG());
        let tab_h = self.draw_tabs(ui,rect);
        let tab=self.tabs.get(self.active_tab);
        let settings_tab = tab.is_some_and(|t| t.settings_ui);
        let keybindings_tab = tab.is_some_and(|t| t.keybindings_ui);
        let breadcrumbs = tab.is_some_and(|t|!t.welcome && !t.settings_ui && !t.keybindings_ui && t.path.is_some())
            && self.custom_setting("breadcrumbs.enabled",true);
        let crumb_rect = Rect::from_min_size(Pos2::new(rect.left()+1.,rect.top()+tab_h),
            Vec2::new(rect.width()-2.,if breadcrumbs{CRUMB_H}else{0.}));
        if breadcrumbs {self.draw_breadcrumbs(ui,crumb_rect);}
        let editor_body=Rect::from_min_max(Pos2::new(rect.left()+1.,crumb_rect.bottom().max(rect.top()+1.)),rect.max-Vec2::splat(1.));
        if !editor_body.is_positive(){return;}
        let mut source_rect=None;
        if self.active_extension_detail.is_some() {
            self.draw_extension_detail_editor(ui, editor_body);
        } else if self.tabs.get(self.active_tab).is_some_and(|tab| tab.webview_html.is_some()) {
            self.draw_webview_tab(ui, editor_body);
        } else if self.tabs.get(self.active_tab).is_some_and(|tab| tab.diff_original.is_some()) {
            self.draw_diff_editor(ui, editor_body);
        } else if self.tabs.get(self.active_tab).is_some_and(|tab| tab.path.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()) == Some("ipynb")) {
            self.draw_notebook_editor(ui, editor_body);
        } else if self.tabs.get(self.active_tab).is_some_and(|tab| tab.image.is_some()) {
            self.draw_image_viewer(ui, editor_body);
        } else if self.tabs.is_empty() {
            self.draw_empty_editor(ui,editor_body);
        } else if self.tabs.get(self.active_tab).map(|t| t.welcome).unwrap_or(false) {
            self.draw_welcome(ui, editor_body);
        } else if settings_tab {
            self.draw_settings_editor(ui, editor_body);
        } else if keybindings_tab {
            self.draw_keybindings_editor(ui, editor_body);
        } else {
            let mode=self.tabs.get(self.active_tab).map(|t|t.markdown_mode).unwrap_or_default();
            if mode==tabs::MarkdownMode::Preview || (mode==tabs::MarkdownMode::Side && editor_body.width()<240.) {
                self.draw_markdown_preview(ui,editor_body);
            } else if mode==tabs::MarkdownMode::Side {
                let half = editor_body.width() * 0.5;
                let left = Rect::from_min_max(editor_body.min, Pos2::new(editor_body.left() + half, editor_body.bottom()));
                let right = Rect::from_min_max(Pos2::new(editor_body.left() + half, editor_body.top()), editor_body.max);
                source_rect=Some(left);
                self.draw_code_editor(ui, left);
                vline(&p, editor_body, right.left(), BORDER());
                self.draw_markdown_preview(ui, right);
            } else if self.tabs.get(self.active_tab).is_some_and(|tab| Self::syntax_extension_for(tab) == "diff" && editor_body.width() > 430.0 && self.custom_setting("diffEditor.renderSideBySide", true)) {
                self.draw_side_by_side_diff(ui, editor_body);
            } else {
                source_rect=Some(editor_body);
                self.draw_code_editor(ui,editor_body);
            }
        }
        if let Some(body)=source_rect {
            self.draw_editor_chrome(ui,body);
            if self.find.visible && group==self.focused_editor_group { self.draw_find_widget(ui,body); }
        }
        p.rect_stroke(rect, card_radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
    }

    fn draw_webview_tab(&mut self, ui: &mut Ui, rect: Rect) {
        let Some((ext_id, view_type, html)) = self.tabs.get(self.active_tab).and_then(|t| t.webview_html.clone()) else { return; };
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let mut y = rect.top() + 20.0;
        let left = rect.left() + 28.0;
        let width = (rect.width() - 56.0).max(120.0);
        // Strip <style> and <script> blocks cleanly
        let clean = regex::Regex::new(r"(?is)<(style|script)[^>]*>.*?</(style|script)>")
            .map(|re| re.replace_all(&html, "").to_string())
            .unwrap_or_else(|_| html.clone());
        let tag_re = regex::Regex::new(r"(?is)<(h1|h2|h3|p|li|button|pre|code|a)[^>]*>(.*?)</(h1|h2|h3|p|li|button|pre|code|a)>").ok();
        let strip_re = regex::Regex::new(r"(?is)<[^>]+>").ok();
        let mut rendered_any = false;
        let mut post_msg: Option<String> = None;
        if let Some(re) = &tag_re {
            for (idx, cap) in re.captures_iter(&clean).enumerate() {
                if y > rect.bottom() - 24.0 { break; }
                let tag = cap.get(1).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
                let inner_raw = cap.get(2).map(|m| m.as_str()).unwrap_or("");
                let inner = strip_re.as_ref().map(|s| s.replace_all(inner_raw, "").to_string()).unwrap_or_else(|| inner_raw.to_string());
                let text = inner.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").trim().to_string();
                if text.is_empty() { continue; }
                rendered_any = true;
                match tag.as_str() {
                    "h1" => {
                        p.text(Pos2::new(left, y), Align2::LEFT_TOP, &text, bold(20.0), FG_BRIGHT());
                        y += 30.0;
                    }
                    "h2" => {
                        p.text(Pos2::new(left, y), Align2::LEFT_TOP, &text, bold(16.0), FG_BRIGHT());
                        y += 25.0;
                    }
                    "h3" => {
                        p.text(Pos2::new(left, y), Align2::LEFT_TOP, &text, bold(14.0), FG());
                        y += 22.0;
                    }
                    "button" => {
                        let btn_w = (text.chars().count() as f32 * 8.0 + 28.0).clamp(80.0, 260.0);
                        let btn_r = Rect::from_min_size(Pos2::new(left, y), Vec2::new(btn_w, 28.0));
                        if Self::text_button(ui, btn_r, &text, &format!("wv-btn-{idx}"), true) {
                            post_msg = Some(text.clone());
                        }
                        y += 36.0;
                    }
                    "pre" | "code" => {
                        let box_r = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, 28.0));
                        p.rect_filled(box_r, CornerRadius::same(4), BG());
                        p.rect_stroke(box_r, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                        p.text(Pos2::new(left + 10.0, y + 7.0), Align2::LEFT_TOP, &text, mono(12.0), SYN_STRING());
                        y += 36.0;
                    }
                    "li" => {
                        p.text(Pos2::new(left + 10.0, y), Align2::LEFT_TOP, format!("• {text}"), font(13.0), FG());
                        y += 20.0;
                    }
                    "a" => {
                        p.text(Pos2::new(left, y), Align2::LEFT_TOP, &text, font(13.0), LINK());
                        y += 20.0;
                    }
                    _ => {
                        let galley = ui.fonts_mut(|f| f.layout(text.clone(), font(13.0), FG(), width));
                        let h = galley.rect.height().max(18.0);
                        p.galley(Pos2::new(left, y), galley, FG());
                        y += h + 8.0;
                    }
                }
            }
        }
        if !rendered_any {
            let plain = strip_re.as_ref().map(|s| s.replace_all(&clean, " ").to_string()).unwrap_or(clean);
            let galley = ui.fonts_mut(|f| f.layout(plain.trim().to_string(), font(13.0), FG(), width));
            p.galley(Pos2::new(left, y), galley, FG());
        }
        if let Some(cmd) = post_msg {
            self.extension_host.send_to(&ext_id, &serde_json::json!({
                "type": "webviewPostMessage",
                "viewType": view_type,
                "message": { "command": cmd }
            }));
            self.notify(format!("Webview action sent: {cmd}"));
        }
    }

    fn draw_image_viewer(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some((path, image)) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone().zip(tab.image.clone())) else { return; };
        let (width, height) = (image.width() as usize, image.height() as usize);
        let texture = self.image_textures.entry(path).or_insert_with(|| {
            let color = egui::ColorImage::from_rgba_unmultiplied([width, height], image.as_raw());
            ui.ctx().load_texture("editor-image", color, egui::TextureOptions::LINEAR)
        }).clone();
        let scale = ((rect.width() - 70.0) / width as f32).min((rect.height() - 90.0) / height as f32).min(1.0).max(0.02);
        let size = Vec2::new(width as f32 * scale, height as f32 * scale);
        let image_rect = Rect::from_center_size(rect.center(), size);
        p.image(texture.id(), image_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(image_rect, CornerRadius::ZERO, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(Pos2::new(rect.center().x, image_rect.bottom() + 23.0), Align2::CENTER_CENTER, format!("{width} × {height}"), font(11.5), FG_DIM());
    }

    fn update_user_keybinding(command: &str, key: Option<String>, previous_key: &str) {
        let Some(path) = keybinding_file() else { return; };
        if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
        let mut entries = fs::read_to_string(&path).ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        entries.retain(|entry| entry.get("command").and_then(|value| value.as_str()) != Some(command));
        let new_key = key.filter(|key| !key.trim().is_empty());
        if new_key.as_deref() != Some(previous_key) && !previous_key.trim().is_empty() {
            entries.push(serde_json::json!({"key": previous_key.trim(), "command": format!("-{command}")}));
        }
        if let Some(key) = new_key {
            entries.push(serde_json::json!({"key": key.trim(), "command": command}));
        }
        if let Ok(text) = serde_json::to_string_pretty(&serde_json::Value::Array(entries)) { let _ = fs::write(path, format!("{text}\n")); }
    }

    fn draw_keybinding_edit_modal(&mut self, ui: &mut Ui, root: Rect) {
        let Some((command, label, previous_key)) = self.keybinding_edit.clone() else { return; };
        let t = ui.ctx().animate_bool(ui.scope_id().with("keybinding-edit-dialog"), true);
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 8.0), Vec2::new(430.0, 178.0) * (0.96 + 0.04 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((60.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(20.0, 27.0), Align2::LEFT_CENTER, format!("Change Keybinding for {label}"), bold(12.5), FG());
        p.text(rect.left_top() + Vec2::new(20.0, 50.0), Align2::LEFT_CENTER, command.chars().take(58).collect::<String>(), font(10.5), FG_DIM());
        let captured = ui.input(|input| {
            input.events.iter().filter_map(|event| {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { return None; };
                if matches!(key, Key::Enter | Key::Escape) { return None; }
                let name = match key {
                    Key::A => "a", Key::B => "b", Key::C => "c", Key::D => "d", Key::E => "e", Key::F => "f", Key::G => "g", Key::H => "h", Key::I => "i", Key::J => "j", Key::K => "k", Key::L => "l", Key::M => "m", Key::N => "n", Key::O => "o", Key::P => "p", Key::Q => "q", Key::R => "r", Key::S => "s", Key::T => "t", Key::U => "u", Key::V => "v", Key::W => "w", Key::X => "x", Key::Y => "y", Key::Z => "z",
                    Key::Num0 => "0", Key::Num1 => "1", Key::Num2 => "2", Key::Num3 => "3", Key::Num4 => "4", Key::Num5 => "5", Key::Num6 => "6", Key::Num7 => "7", Key::Num8 => "8", Key::Num9 => "9",
                    Key::ArrowUp => "up", Key::ArrowDown => "down", Key::ArrowLeft => "left", Key::ArrowRight => "right",
                    Key::OpenBracket => "[", Key::CloseBracket => "]", Key::Slash => "/", Key::Backslash => "\\", Key::Comma => ",", Key::Period => ".", Key::Minus => "-", Key::Equals => "=", Key::Semicolon => ";", Key::Quote => "'", Key::Backtick => "`",
                    Key::F1 => "f1", Key::F2 => "f2", Key::F3 => "f3", Key::F4 => "f4", Key::F5 => "f5", Key::F6 => "f6", Key::F7 => "f7", Key::F8 => "f8", Key::F9 => "f9", Key::F10 => "f10", Key::F11 => "f11", Key::F12 => "f12",
                    _ => return None,
                };
                let mut text = String::new();
                if modifiers.ctrl { text.push_str("ctrl+"); }
                if modifiers.shift { text.push_str("shift+"); }
                if modifiers.alt { text.push_str("alt+"); }
                text.push_str(name);
                Some(text)
            }).next_back()
        });
        if let Some(captured) = captured {
            if self.keybinding_capture == "ctrl+k" && captured != "ctrl+k" { self.keybinding_capture = format!("ctrl+k {captured}"); }
            else { self.keybinding_capture = captured; }
        }
        let input = Rect::from_min_size(rect.left_top() + Vec2::new(20.0, 68.0), Vec2::new(390.0, 30.0));
        p.rect_filled(input, CornerRadius::same(2), BG());
        p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(9.0, 5.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.keybinding_capture).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).hint_text("ctrl+shift+p"));
        });
        let save_rect = Rect::from_min_size(Pos2::new(rect.right() - 94.0, rect.bottom() - 43.0), Vec2::new(74.0, 28.0));
        let remove_rect = Rect::from_min_size(Pos2::new(rect.right() - 178.0, rect.bottom() - 43.0), Vec2::new(74.0, 28.0));
        let cancel_rect = Rect::from_min_size(Pos2::new(rect.right() - 260.0, rect.bottom() - 43.0), Vec2::new(72.0, 28.0));
        if Self::text_button(ui, save_rect, "Save", "save-keybinding", true) || ui.input(|i| i.key_pressed(Key::Enter)) {
            Self::update_user_keybinding(&command, Some(self.keybinding_capture.clone()), &previous_key);
            self.notify("Keybinding saved");
            self.keybinding_edit = None;
        }
        if Self::text_button(ui, remove_rect, "Remove", "remove-keybinding", false) {
            Self::update_user_keybinding(&command, None, &previous_key);
            self.notify("Keybinding removed");
            self.keybinding_edit = None;
        }
        if Self::text_button(ui, cancel_rect, "Cancel", "cancel-keybinding", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.keybinding_edit = None;
        }
    }

    fn draw_keybindings_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let x = rect.left() + 28.0;
        let table_w = (rect.width() - 56.0).max(320.0);
        let search = Rect::from_min_size(Pos2::new(x, rect.top() + 14.0), Vec2::new(table_w, 26.0));
        p.rect_filled(search, CornerRadius::same(2), BG());
        let mut search_focused = false;
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_max(search.min + Vec2::new(9.0, 3.0), Pos2::new(search.right() - 56.0, search.bottom() - 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.keybinding_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(12.0)).text_color(FG()).hint_text("Type to search in keybindings").desired_width((table_w - 68.0).max(100.0)));
            search_focused = r.has_focus();
        });
        p.rect_stroke(search, CornerRadius::same(2), Stroke::new(1.0, if search_focused { ACCENT() } else { INPUT_BORDER() }), StrokeKind::Inside);
        // Inline search icons: Record Keys, Sort by Precedence, Clear
        let rec_r = Rect::from_center_size(Pos2::new(search.right() - 36.0, search.center().y), Vec2::splat(18.0));
        Self::draw_icon_button_sized(ui, rec_r, icons::RECORD, "kb-record", false, 11.5);
        let sort_r = Rect::from_center_size(Pos2::new(search.right() - 16.0, search.center().y), Vec2::splat(18.0));
        Self::draw_icon_button_sized(ui, sort_r, icons::SORT_PRECEDENCE, "kb-sort", false, 11.5);
        let mut rows: Vec<(String, String, String)> = vec![
            ("workbench.action.showCommands".to_string(), "Show All Commands".to_string(), "Ctrl+Shift+P".to_string()),
            ("workbench.action.quickOpen".to_string(), "Go to File...".to_string(), "Ctrl+P".to_string()),
            ("workbench.action.openGlobalKeybindings".to_string(), "Open Keyboard Shortcuts".to_string(), "Ctrl+K Ctrl+S".to_string()),
            ("workbench.action.files.save".to_string(), "Save".to_string(), "Ctrl+S".to_string()),
            ("workbench.action.files.saveAll".to_string(), "Save All".to_string(), "Ctrl+K S".to_string()),
            ("workbench.action.closeActiveEditor".to_string(), "Close Editor".to_string(), "Ctrl+W".to_string()),
            ("workbench.action.toggleSidebarVisibility".to_string(), "Toggle Primary Side Bar".to_string(), "Ctrl+B".to_string()),
            ("workbench.action.togglePanel".to_string(), "Toggle Panel".to_string(), "Ctrl+J".to_string()),
            ("workbench.action.splitEditor".to_string(), "Split Editor".to_string(), "Ctrl+\\".to_string()),
            ("workbench.action.terminal.toggleTerminal".to_string(), "Toggle Terminal".to_string(), "Ctrl+`".to_string()),
            ("workbench.action.gotoSymbol".to_string(), "Go to Symbol in Editor...".to_string(), "Ctrl+Shift+O".to_string()),
            ("workbench.action.showAllSymbols".to_string(), "Go to Symbol in Workspace...".to_string(), "Ctrl+T".to_string()),
            ("editor.action.revealDefinition".to_string(), "Go to Definition".to_string(), "F12".to_string()),
            ("editor.action.referenceSearch.trigger".to_string(), "Find All References".to_string(), "Shift+F12".to_string()),
            ("editor.action.rename".to_string(), "Rename Symbol".to_string(), "F2".to_string()),
            ("editor.action.quickFix".to_string(), "Quick Fix...".to_string(), "Ctrl+.".to_string()),
            ("editor.action.formatDocument".to_string(), "Format Document".to_string(), "Shift+Alt+F".to_string()),
            ("editor.action.commentLine".to_string(), "Toggle Line Comment".to_string(), "Ctrl+/".to_string()),
            ("editor.action.deleteLines".to_string(), "Delete Line".to_string(), "Ctrl+Shift+K".to_string()),
            ("editor.action.copyLinesDownAction".to_string(), "Copy Line Down".to_string(), "Shift+Alt+Down".to_string()),
            ("editor.action.copyLinesUpAction".to_string(), "Copy Line Up".to_string(), "Shift+Alt+Up".to_string()),
            ("editor.action.addCursorDown".to_string(), "Add Cursor Below".to_string(), "Ctrl+Alt+Down".to_string()),
            ("editor.action.addCursorUp".to_string(), "Add Cursor Above".to_string(), "Ctrl+Alt+Up".to_string()),
            ("editor.action.addSelectionToNextFindMatch".to_string(), "Add Selection To Next Find Match".to_string(), "Ctrl+D".to_string()),
            ("editor.action.selectHighlights".to_string(), "Select All Occurrences of Find Match".to_string(), "Ctrl+Shift+L".to_string()),
            ("editor.action.undoCursor".to_string(), "Undo Cursor".to_string(), "Ctrl+U".to_string()),
            ("editor.action.moveLinesDownAction".to_string(), "Move Line Down".to_string(), "Alt+Down".to_string()),
            ("editor.action.moveLinesUpAction".to_string(), "Move Line Up".to_string(), "Alt+Up".to_string()),
            ("editor.action.indentationToSpaces".to_string(), "Convert Indentation to Spaces".to_string(), "".to_string()),
            ("editor.action.indentationToTabs".to_string(), "Convert Indentation to Tabs".to_string(), "".to_string()),
            ("editor.action.transformToUppercase".to_string(), "Transform to Uppercase".to_string(), "".to_string()),
            ("editor.action.transformToLowercase".to_string(), "Transform to Lowercase".to_string(), "".to_string()),
            ("editor.action.joinLines".to_string(), "Join Lines".to_string(), "".to_string()),
            ("editor.action.duplicateSelection".to_string(), "Duplicate Selection".to_string(), "".to_string()),
            ("editor.action.sortLinesAscending".to_string(), "Sort Lines Ascending".to_string(), "".to_string()),
            ("editor.action.sortLinesDescending".to_string(), "Sort Lines Descending".to_string(), "".to_string()),
            ("editor.action.trimTrailingWhitespace".to_string(), "Trim Trailing Whitespace".to_string(), "".to_string()),
            ("editor.action.jumpToBracket".to_string(), "Go to Bracket".to_string(), "Ctrl+Shift+\\".to_string()),
            ("editor.action.triggerSuggest".to_string(), "Trigger Suggest".to_string(), "Ctrl+Space".to_string()),
            ("editor.action.triggerParameterHints".to_string(), "Trigger Parameter Hints".to_string(), "Ctrl+Shift+Space".to_string()),
            ("editor.action.showHover".to_string(), "Show Hover".to_string(), "Ctrl+K Ctrl+I".to_string()),
            ("editor.action.selectAll".to_string(), "Select All".to_string(), "Ctrl+A".to_string()),
            ("editor.action.clipboardCopyAction".to_string(), "Copy".to_string(), "Ctrl+C".to_string()),
            ("editor.action.clipboardCutAction".to_string(), "Cut".to_string(), "Ctrl+X".to_string()),
            ("editor.action.clipboardPasteAction".to_string(), "Paste".to_string(), "Ctrl+V".to_string()),
            ("workbench.action.quickOpen".to_string(), "Go to File...".to_string(), "Ctrl+P".to_string()),
            ("workbench.action.showCommands".to_string(), "Show All Commands".to_string(), "Ctrl+Shift+P".to_string()),
            ("editor.action.startFindAction".to_string(), "Find".to_string(), "Ctrl+F".to_string()),
            ("editor.action.startFindReplaceAction".to_string(), "Replace".to_string(), "Ctrl+H".to_string()),
            ("editor.action.goToImplementation".to_string(), "Go to Implementation".to_string(), "Ctrl+F12".to_string()),
            ("editor.action.peekDefinition".to_string(), "Peek Definition".to_string(), "Alt+F12".to_string()),
            ("editor.action.smartSelect.expand".to_string(), "Expand Selection".to_string(), "Shift+Alt+Right".to_string()),
            ("editor.action.smartSelect.shrink".to_string(), "Shrink Selection".to_string(), "Shift+Alt+Left".to_string()),
            ("editor.action.fold".to_string(), "Fold".to_string(), "Ctrl+Shift+[".to_string()),
            ("editor.action.unfold".to_string(), "Unfold".to_string(), "Ctrl+Shift+]".to_string()),
            ("editor.action.foldAll".to_string(), "Fold All".to_string(), "Ctrl+K Ctrl+0".to_string()),
            ("editor.action.unfoldAll".to_string(), "Unfold All".to_string(), "Ctrl+K Ctrl+J".to_string()),
            ("workbench.action.toggleZenMode".to_string(), "Toggle Zen Mode".to_string(), "Ctrl+K Z".to_string()),
            ("workbench.action.tasks.build".to_string(), "Run Build Task".to_string(), "Ctrl+Shift+B".to_string()),
            ("workbench.action.debug.start".to_string(), "Start Debugging".to_string(), "F5".to_string()),
        ];
        if let Some(path) = keybinding_file() {
            if let Ok(text) = fs::read_to_string(path) {
                if let Ok(serde_json::Value::Array(entries)) = serde_json::from_str::<serde_json::Value>(&text) {
                    for entry in entries.iter().rev() {
                        let Some(command) = entry.get("command").and_then(|value| value.as_str()) else { continue; };
                        let Some(key) = entry.get("key").and_then(|value| value.as_str()) else { continue; };
                        if command.starts_with('-') { continue; }
                        let label = rows.iter().find(|(id, _, _)| id == command).map(|(_, label, _)| label.clone()).unwrap_or_else(|| "User keybinding".to_string());
                        rows.insert(0, (command.to_string(), label, key.to_string()));
                    }
                }
            }
        }
        if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos))) {
            self.keybinding_scroll = (self.keybinding_scroll - ui.input(|i| i.smooth_scroll_delta.y)).max(0.0);
        }
        let query = self.keybinding_query.to_lowercase();
        for (id, label, key) in [
            ("editor.action.inlineSuggest.commit", "Accept Inline Completion", "Ctrl+/"),
            ("editor.action.inlineSuggest.accept", "Accept Inline Suggestion", "Tab"),
            ("editor.action.inlineSuggest.acceptAlternative", "Accept Inline Suggestion Alternative Action", "Shift+Tab"),
            ("editor.action.inlineSuggest.acceptNextWord", "Accept Next Word Of Inline Suggestion", "Ctrl+RightArrow"),
            ("editor.action.accessibleDiffViewer.next", "Accessible Diff Viewer: Go to Next Difference", "F7"),
            ("editor.action.accessibleDiffViewer.prev", "Accessible Diff Viewer: Go to Previous Difference", "Shift+F7"),
            ("editor.action.insertCursorAbove.alt", "Add Cursor Above", "Shift+Alt+UpArrow"),
            ("editor.action.insertCursorBelow.alt", "Add Cursor Below", "Shift+Alt+DownArrow"),
            ("editor.action.addCursorsToLineEnds", "Add Cursors to Line Ends", "Shift+Alt+I"),
            ("editor.action.addCommentLine", "Add Line Comment", "Ctrl+K Ctrl+C"),
            ("editor.action.announceCursorPosition", "Announce Cursor Position", ""),
            ("editor.action.autoFix", "Auto Fix...", "Shift+Alt+."),
            ("editor.action.autoFix.all", "Auto Fix...", "Ctrl+Shift+."),
            ("editor.action.selectNextFindMatch", "Add Selection To Next Find Match", "Ctrl+D"),
            ("workbench.action.files.newUntitledFile", "File: New Text File", "Ctrl+N"),
            ("workbench.action.files.openFile", "File: Open File...", "Ctrl+O"),
            ("workbench.action.files.openFolder", "File: Open Folder...", "Ctrl+K Ctrl+O"),
            ("workbench.action.files.saveAs", "File: Save As...", "Ctrl+Shift+S"),
            ("workbench.action.closeAllEditors", "View: Close All Editors", "Ctrl+K Ctrl+W"),
            ("workbench.action.openRecent", "File: Open Recent...", "Ctrl+R"),
            ("workbench.action.revertAndCloseActiveEditor", "File: Revert File", ""),
            ("workbench.action.showCommands", "View: Command Palette...", "Ctrl+Shift+P"),
            ("workbench.action.toggleActivityBarVisibility", "View: Toggle Appearance", ""),
            ("workbench.action.toggleZenMode", "View: Toggle Zen Mode", "Ctrl+K Z"),
            ("workbench.action.toggleMinimap", "View: Toggle Minimap", ""),
            ("workbench.action.toggleWordWrap", "View: Toggle Word Wrap", "Alt+Z"),
            ("workbench.action.zoomIn", "View: Zoom In", "Ctrl+="),
            ("workbench.action.zoomOut", "View: Zoom Out", "Ctrl+-"),
            ("workbench.action.zoomReset", "View: Reset Zoom", "Ctrl+Numpad0"),
            ("workbench.action.navigateBack", "Go Back", "Alt+Left"),
            ("workbench.action.navigateForward", "Go Forward", "Alt+Right"),
            ("workbench.action.nextEditor", "View: Open Next Editor", "Ctrl+PageDown"),
            ("workbench.action.previousEditor", "View: Open Previous Editor", "Ctrl+PageUp"),
            ("workbench.action.reopenClosedEditor", "View: Reopen Closed Editor", "Ctrl+Shift+T"),
            ("workbench.action.quickOpen", "Go to File...", "Ctrl+P"),
            ("workbench.action.gotoLine", "Go to Line/Column...", "Ctrl+G"),
            ("editor.action.revealDefinition", "Go to Definition", "F12"),
            ("editor.action.goToReferences", "Go to References", "Shift+F12"),
            ("editor.action.rename", "Rename Symbol", "F2"),
            ("editor.action.formatDocument", "Format Document", "Shift+Alt+F"),
            ("editor.action.commentLine", "Toggle Line Comment", "Ctrl+/"),
            ("editor.action.blockComment", "Toggle Block Comment", "Shift+Alt+A"),
            ("editor.action.clipboardCopyAction", "Copy", "Ctrl+C"),
            ("editor.action.clipboardCutAction", "Cut", "Ctrl+X"),
            ("editor.action.clipboardPasteAction", "Paste", "Ctrl+V"),
            ("editor.action.selectAll", "Select All", "Ctrl+A"),
            ("actions.find", "Find", "Ctrl+F"),
            ("editor.action.startFindReplaceAction", "Replace", "Ctrl+H"),
            ("editor.action.nextMatchFindAction", "Find Next", "F3"),
            ("editor.action.previousMatchFindAction", "Find Previous", "Shift+F3"),
            ("editor.action.selectHighlights", "Select All Occurrences of Find Match", "Alt+Enter"),
            ("editor.action.changeAll", "Change All Occurrences", "Ctrl+F2"),
            ("editor.action.indentationToSpaces", "Convert Indentation to Spaces", ""),
            ("editor.action.foldAll", "Fold All", "Ctrl+K Ctrl+0"),
            ("editor.action.unfoldAll", "Unfold All", "Ctrl+K Ctrl+J"),
            ("editor.action.foldLevel2", "Fold Level 2", "Ctrl+K Ctrl+2"),
            ("editor.action.foldLevel3", "Fold Level 3", "Ctrl+K Ctrl+3"),
            ("editor.action.gotoLine", "Go to Line/Column...", "Ctrl+G"),
            ("workbench.action.terminal.new", "Terminal: Create New Terminal", "Ctrl+Shift+`"),
            ("workbench.action.terminal.toggleTerminal", "View: Toggle Terminal", "Ctrl+`"),
            ("workbench.action.terminal.clear", "Terminal: Clear", ""),
            ("workbench.action.terminal.kill", "Terminal: Kill the Active Terminal Instance", ""),
            ("workbench.action.terminal.split", "Terminal: Split Terminal", "Ctrl+Shift+5"),
            ("workbench.action.terminal.focusNext", "Terminal: Focus Next Terminal", "Ctrl+PageDown"),
            ("workbench.action.terminal.focusPrevious", "Terminal: Focus Previous Terminal", "Ctrl+PageUp"),
            ("git.commit", "Git: Commit", ""),
            ("git.push", "Git: Push", ""),
            ("git.pull", "Git: Pull", ""),
            ("git.fetch", "Git: Fetch", ""),
            ("git.sync", "Git: Sync", ""),
            ("git.stageAll", "Git: Stage All Changes", ""),
            ("git.unstageAll", "Git: Unstage All Changes", ""),
            ("git.stash", "Git: Stash", ""),
            ("git.stashPop", "Git: Pop Stash", ""),
            ("git.openChange", "Git: Open Changes", ""),
            ("workbench.action.debug.start", "Run: Start Debugging", "F5"),
            ("workbench.action.debug.stop", "Run: Stop Debugging", "Shift+F5"),
            ("workbench.action.debug.restart", "Run: Restart Debugging", "Ctrl+Shift+F5"),
            ("workbench.action.debug.continue", "Run: Continue", "F5"),
            ("workbench.action.debug.stepOver", "Run: Step Over", "F10"),
            ("workbench.action.debug.stepInto", "Run: Step Into", "F11"),
            ("workbench.action.debug.stepOut", "Run: Step Out", "Shift+F11"),
            ("editor.debug.action.toggleBreakpoint", "Debug: Toggle Breakpoint", "F9"),
            ("workbench.action.tasks.runTask", "Tasks: Run Task", ""),
            ("workbench.action.tasks.build", "Tasks: Run Build Task", "Ctrl+Shift+B"),
            ("markdown.showPreview", "Markdown: Open Preview", "Ctrl+Shift+V"),
            ("markdown.showPreviewToSide", "Markdown: Open Preview to the Side", "Ctrl+K V"),
            ("workbench.action.openSettings", "Preferences: Open Settings", "Ctrl+,"),
            ("workbench.action.openGlobalKeybindings", "Preferences: Open Keyboard Shortcuts", "Ctrl+K Ctrl+S"),
            ("workbench.action.selectTheme", "Preferences: Color Theme", "Ctrl+K Ctrl+T"),
            ("workbench.action.editor.changeLanguageMode", "Change Language Mode", "Ctrl+K M"),
            ("editor.action.insertCursorAbove", "Add Cursor Above", "Ctrl+Alt+Up"),
            ("editor.action.copyLinesDownAction", "Copy Line Down", "Shift+Alt+Down"),
            ("editor.action.copyLinesUpAction", "Copy Line Up", "Shift+Alt+Up"),
            ("editor.action.moveLinesDownAction", "Move Line Down", "Alt+Down"),
            ("editor.action.moveLinesUpAction", "Move Line Up", "Alt+Up"),
            ("editor.action.deleteLines", "Delete Line", "Ctrl+Shift+K"),
            ("editor.action.joinLines", "Join Lines", ""),
            ("editor.action.transformToUppercase", "Transform to Uppercase", ""),
            ("editor.action.transformToLowercase", "Transform to Lowercase", ""),
            ("editor.action.trimTrailingWhitespace", "Trim Trailing Whitespace", "Ctrl+K Ctrl+X"),
            ("editor.action.smartSelect.expand", "Expand Selection", "Shift+Alt+Right"),
            ("editor.action.smartSelect.shrink", "Shrink Selection", "Shift+Alt+Left"),
            ("editor.action.triggerSuggest", "Trigger Suggest", "Ctrl+Space"),
            ("editor.action.triggerParameterHints", "Trigger Parameter Hints", "Ctrl+Shift+Space"),
            ("editor.action.showHover", "Show Hover", "Ctrl+K Ctrl+I"),
            ("editor.action.quickFix", "Quick Fix...", "Ctrl+."),
            ("editor.action.goToImplementation", "Go to Implementation", "Ctrl+F12"),
            ("editor.action.peekDefinition", "Peek Definition", "Alt+F12"),
            ("editor.action.goToTypeDefinition", "Go to Type Definition", ""),
            ("editor.action.inPlaceReplace.down", "Replace with Previous Value", ""),
            ("workbench.action.splitEditor", "View: Split Editor", "Ctrl+\\"),
            ("workbench.action.splitEditorDown", "View: Split Editor Down", ""),
            ("workbench.action.focusFirstEditorGroup", "View: Focus First Editor Group", "Ctrl+1"),
            ("workbench.action.focusSecondEditorGroup", "View: Focus Second Editor Group", "Ctrl+2"),
            ("workbench.action.showAllSymbols", "Go to Symbol in Workspace...", "Ctrl+T"),
            ("workbench.action.showAllEditors", "View: Show All Editors", ""),
            ("workbench.action.output.toggleOutput", "View: Toggle Output", "Ctrl+K Ctrl+H"),
            ("workbench.view.debug", "View: Show Run and Debug", "Ctrl+Shift+D"),
            ("workbench.view.explorer", "View: Show Explorer", "Ctrl+Shift+E"),
            ("workbench.view.search", "View: Show Search", "Ctrl+Shift+F"),
            ("workbench.view.scm", "View: Show Source Control", "Ctrl+Shift+G"),
            ("workbench.view.extensions", "View: Show Extensions", "Ctrl+Shift+X"),
            ("workbench.action.toggleSidebarVisibility", "View: Toggle Primary Side Bar", "Ctrl+B"),
            ("workbench.action.togglePanel", "View: Toggle Panel", "Ctrl+J"),
            ("workbench.action.toggleAuxiliaryBar", "View: Toggle Secondary Side Bar", "Ctrl+Alt+B"),
            ("workbench.action.toggleFullScreen", "View: Toggle Full Screen", "F11"),
        ] {
            let id_string = id.to_string();
            if !rows.iter().any(|(_, existing, _)| existing == label) {
                rows.push((id_string, label.to_string(), key.to_string()));
            }
        }
        rows.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        rows.dedup_by(|a, b| a.0 == b.0 && a.2 == b.2);
        let header_y = rect.top() + 54.0;
        let content_x = x + 12.0;
        let kb_x = x + table_w * 0.42;
        let when_x = x + table_w * 0.67;
        let src_x = x + table_w * 0.88;
        p.text(Pos2::new(content_x, header_y), Align2::LEFT_CENTER, "Command", bold(11.0), FG_DIM());
        p.text(Pos2::new(kb_x, header_y), Align2::LEFT_CENTER, "Keybinding", bold(11.0), FG_DIM());
        p.text(Pos2::new(when_x, header_y), Align2::LEFT_CENTER, "When", bold(11.0), FG_DIM());
        p.text(Pos2::new(src_x, header_y), Align2::LEFT_CENTER, "Source", bold(11.0), FG_DIM());
        p.line_segment([Pos2::new(x, header_y + 12.0), Pos2::new(x + table_w, header_y + 12.0)], Stroke::new(1.0, BORDER()));
        let body_rect = Rect::from_min_max(Pos2::new(rect.left(), header_y + 14.0), rect.max);
        let p = ui.painter().with_clip_rect(body_rect.intersect(ui.clip_rect()));
        let row_h = 24.0;
        let mut y = body_rect.top() + 12.0 - self.keybinding_scroll;
        let mut visible_idx = 0usize;
        for (id, command, binding) in rows {
            if !query.is_empty() && !command.to_lowercase().contains(&query) && !id.contains(&query) && !binding.to_lowercase().contains(&query) { continue; }
            if y - row_h * 0.5 > rect.bottom() { break; }
            if y + row_h * 0.5 < body_rect.top() {
                y += row_h;
                visible_idx += 1;
                continue;
            }
            let row = Rect::from_min_size(Pos2::new(x, y - row_h * 0.5), Vec2::new(table_w, row_h));
            if visible_idx % 2 == 1 {
                p.rect_filled(row, CornerRadius::ZERO, Color32::from_white_alpha(5));
            }
            let response = Self::hover_response(ui, row, &format!("keybinding-{id}-{visible_idx}"));
            Self::paint_hover(ui, &response, row, 0, 0x12);
            if response.clicked() {
                self.keybinding_edit = Some((id.clone(), command.clone(), binding.clone()));
                self.keybinding_capture = binding.clone();
            }
            let is_user = binding.starts_with("user:");
            let binding = binding.strip_prefix("user:").unwrap_or(&binding).to_string();
            let max_cmd_chars = ((kb_x - content_x - 12.0) / 6.2).max(12.0) as usize;
            let cmd_label = if command.chars().count() > max_cmd_chars {
                format!("{}…", command.chars().take(max_cmd_chars.saturating_sub(1)).collect::<String>())
            } else {
                command.clone()
            };
            p.text(Pos2::new(content_x, y), Align2::LEFT_CENTER, cmd_label, font(11.5), FG());
            let mut cap_x = kb_x;
            if !binding.is_empty() {
                let chords: Vec<&str> = binding.split(' ').filter(|s| !s.is_empty()).collect();
                for (ci, chord) in chords.iter().enumerate() {
                    if ci > 0 { cap_x += 6.0; }
                    let tokens: Vec<&str> = chord.split('+').filter(|t| !t.is_empty()).collect();
                    for (ti, token) in tokens.iter().enumerate() {
                        let label = match *token {
                            "Ctrl" => "Ctrl", "Shift" => "Shift", "Alt" => "Alt",
                            "Up" => "UpArrow", "Down" => "DownArrow", "Left" => "LeftArrow", "Right" => "RightArrow",
                            other => other,
                        };
                        let width = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font(10.0), FG_DIM()).size().x) + 10.0;
                        if cap_x + width < when_x - 8.0 {
                            let cap = Rect::from_min_size(Pos2::new(cap_x, y - 8.0), Vec2::new(width, 16.0));
                            p.rect_filled(cap, CornerRadius::same(3), Color32::from_rgb(0x2d, 0x2e, 0x30));
                            p.rect_stroke(cap, CornerRadius::same(3), Stroke::new(1.0, Color32::from_rgb(0x45, 0x46, 0x48)), StrokeKind::Inside);
                            p.text(cap.center(), Align2::CENTER_CENTER, label, font(10.0), FG());
                        }
                        cap_x += width + 11.0;
                        if ti + 1 < tokens.len() && cap_x < when_x - 10.0 {
                            p.text(Pos2::new(cap_x - 8.0, y), Align2::LEFT_CENTER, "+", font(9.5), FG_DIM());
                        }
                    }
                }
            }
            let when = if id.starts_with("editor.action") { "editorTextFocus" } else { "" };
            p.text(Pos2::new(when_x, y), Align2::LEFT_CENTER, when, mono(10.5), FG_DIM());
            p.text(Pos2::new(src_x, y), Align2::LEFT_CENTER, if is_user { "User" } else { "Default" }, font(11.0), FG_DIM());
            y += row_h;
            visible_idx += 1;
        }
    }

    fn draw_settings_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let x = rect.left() + 32.0;
        p.text(Pos2::new(x, rect.top() + 26.0), Align2::LEFT_CENTER, "Settings", bold(18.0), FG());
        let search = Rect::from_min_size(Pos2::new(x, rect.top() + 48.0), Vec2::new((rect.width() - 64.0).max(200.0), 26.0));
        p.rect_filled(search, CornerRadius::same(2), BG());
        p.rect_stroke(search, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(search.shrink2(Vec2::new(9.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.set_clip_rect(search.intersect(ui.clip_rect()));
            ui.add(egui::TextEdit::singleline(&mut self.settings_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(12.0)).text_color(FG()).hint_text("Search settings").desired_width((search.width() - 48.0).max(100.0)));
        });
        // Filter & clear icons inside right side of Settings search bar
        p.text(Pos2::new(search.right() - 16.0, search.center().y), Align2::CENTER_CENTER, icons::FILTER.to_string(), font(12.0), FG_DIM());
        if !self.settings_query.is_empty() {
            let clear_rect = Rect::from_center_size(Pos2::new(search.right() - 34.0, search.center().y), Vec2::new(18.0, 18.0));
            let clear_resp = Self::hover_response(ui, clear_rect, "settings-search-clear");
            Self::paint_hover(ui, &clear_resp, clear_rect, 2, 0x16);
            p.text(clear_rect.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(11.0), FG_DIM());
            if clear_resp.clicked() { self.settings_query.clear(); }
        }
        if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos))) {
            self.settings_scroll = (self.settings_scroll - ui.input(|i| i.smooth_scroll_delta.y)).max(0.0);
        }
        let tabs_y = rect.top() + 88.0;
        let user_tab = Rect::from_min_size(Pos2::new(x - 4.0, tabs_y - 10.0), Vec2::new(36.0, 22.0));
        let ws_tab = Rect::from_min_size(Pos2::new(x + 40.0, tabs_y - 10.0), Vec2::new(68.0, 22.0));
        if Self::hover_response(ui, user_tab, "settings-tab-user").clicked() { self.settings_scope_workspace = false; }
        if Self::hover_response(ui, ws_tab, "settings-tab-ws").clicked() { self.settings_scope_workspace = true; }
        p.text(Pos2::new(x, tabs_y), Align2::LEFT_CENTER, "User", if !self.settings_scope_workspace { bold(11.5) } else { font(11.5) }, if !self.settings_scope_workspace { FG() } else { FG_DIM() });
        p.text(Pos2::new(x + 44.0, tabs_y), Align2::LEFT_CENTER, "Workspace", if self.settings_scope_workspace { bold(11.5) } else { font(11.5) }, if self.settings_scope_workspace { FG() } else { FG_DIM() });
        let ul_x0 = if self.settings_scope_workspace { x + 44.0 } else { x };
        let ul_x1 = if self.settings_scope_workspace { x + 104.0 } else { x + 28.0 };
        p.line_segment([Pos2::new(ul_x0, tabs_y + 11.0), Pos2::new(ul_x1, tabs_y + 11.0)], Stroke::new(1.5, ACCENT()));
        p.line_segment([Pos2::new(x, tabs_y + 12.0), Pos2::new(search.right(), tabs_y + 12.0)], Stroke::new(1.0, BORDER()));
        let backup = Rect::from_min_size(Pos2::new((search.right() - 158.0).max(x + 120.0), tabs_y - 10.0), Vec2::new(158.0, 22.0));
        if Self::text_button(ui, backup, "Backup and Sync Settings", "settings-backup-sync", true) {
            self.run_settings_sync_push();
        }
        let body_rect = Rect::from_min_max(Pos2::new(rect.left(), tabs_y + 14.0), rect.max);
        let p = ui.painter().with_clip_rect(body_rect.intersect(ui.clip_rect()));
        let toc_y = body_rect.top() + 18.0;
        let categories = ["Commonly Used", "Text Editor", "Workbench", "Window", "Chat", "Features", "Application", "Security", "Extensions"];
        for (index, category) in categories.iter().enumerate() {
            let cy = toc_y + index as f32 * 23.0;
            let cat_r = Rect::from_min_size(Pos2::new(x - 6.0, cy - 10.0), Vec2::new(160.0, 21.0));
            let cat_resp = Self::hover_response(ui, cat_r, &format!("settings-cat-{category}"));
            let active = self.settings_category == *category;
            if active {
                p.rect_filled(cat_r, CornerRadius::same(3), ACTIVE());
            } else {
                Self::paint_hover(ui, &cat_resp, cat_r, 3, 0x10);
            }
            let label = if index == 0 { category.to_string() } else { format!("{}  {}", icons::CHEVRON_RIGHT, category) };
            p.text(Pos2::new(x, cy), Align2::LEFT_CENTER, label, if active { bold(11.5) } else { font(11.5) }, if active { FG() } else { FG_DIM() });
            if cat_resp.clicked() {
                self.settings_category = category.to_string();
                self.settings_scroll = 0.0;
            }
        }
        let content_x = (rect.left() + 196.0).min(rect.right() - 220.0);
        let content_w = (rect.right() - content_x - 32.0).max(160.0);
        let mut y = body_rect.top() + 12.0 - self.settings_scroll;
        let query = self.settings_query.to_lowercase();
        if query.is_empty() {
            p.text(Pos2::new(content_x, y + 12.0), Align2::LEFT_CENTER, self.settings_category.clone(), bold(20.0), FG());
            y += 38.0;
        }
        // (category, id, label, description)
        let rows: &[(&str, &str, &str, &str)] = &[
            ("Text Editor", "editor.fontSize", "Editor: Font Size", "Controls the font size in pixels."),
            ("Text Editor", "editor.formatOnSave", "Editor: Format On Save", "Format a file on save. A formatter must be available."),
            ("Text Editor", "files.autoSave", "Files: Auto Save", "Controls auto save of editors that have unsaved changes."),
            ("Text Editor", "editor.defaultFormatter", "Editor: Default Formatter", "Defines a default formatter which takes precedence over all other formatter settings."),
            ("Text Editor", "editor.fontFamily", "Editor: Font Family", "Controls the font family."),
            ("Text Editor", "editor.fontWeight", "Editor: Font Weight", "Controls the font weight. Accepts normal, bold, or numeric weights."),
            ("Text Editor", "editor.lineHeight", "Editor: Line Height", "Controls the line height in pixels. Use 0 for the computed default."),
            ("Text Editor", "editor.tabSize", "Editor: Tab Size", "The number of spaces a tab is equal to."),
            ("Text Editor", "editor.insertSpaces", "Editor: Insert Spaces", "Insert spaces when pressing Tab."),
            ("Text Editor", "editor.lineNumbers", "Editor: Line Numbers", "Controls the display of line numbers (on, off, relative)."),
            ("Text Editor", "editor.cursorStyle", "Editor: Cursor Style", "Controls the cursor style (line, block, underline)."),
            ("Text Editor", "editor.cursorBlinking", "Editor: Cursor Blinking", "Control the cursor animation style (blink, smooth, solid)."),
            ("Text Editor", "editor.rulers", "Editor: Rulers", "Render vertical rulers after a certain number of monospace characters (e.g. 80, 120)."),
            ("Text Editor", "editor.minimap.enabled", "Editor: Minimap Enabled", "Controls whether the minimap is shown."),
            ("Text Editor", "editor.minimap.side", "Editor: Minimap Side", "Controls the side where to render the minimap (right, left)."),
            ("Text Editor", "editor.renderWhitespace", "Editor: Render Whitespace", "Controls how the editor should render whitespace characters."),
            ("Text Editor", "editor.renderControlCharacters", "Editor: Render Control Characters", "Controls whether the editor should render control characters."),
            ("Text Editor", "editor.wordWrap", "Editor: Word Wrap", "Controls how lines should wrap."),
            ("Text Editor", "editor.wordWrapColumn", "Editor: Word Wrap Column", "Controls the wrapping column of the editor when word wrap is enabled."),
            ("Text Editor", "editor.scrollBeyondLastLine", "Editor: Scroll Beyond Last Line", "Controls whether the editor will scroll beyond the last line."),
            ("Text Editor", "editor.smoothScrolling", "Editor: Smooth Scrolling", "Controls whether the editor scrolls with an animation."),
            ("Text Editor", "editor.stickyScroll.enabled", "Editor: Sticky Scroll Enabled", "Shows the nested current scopes during the scroll at the top of the editor."),
            ("Text Editor", "editor.autoClosingBrackets", "Editor: Auto Closing Brackets", "Controls whether the editor should automatically close brackets after the user adds an opening bracket."),
            ("Text Editor", "editor.bracketPairColorization.enabled", "Editor: Bracket Pair Colorization", "Controls whether bracket pair colorization is enabled or not."),
            ("Text Editor", "editor.guides.indentation", "Editor: Guides: Indentation", "Controls whether the editor should render indent guides."),
            ("Text Editor", "editor.guides.bracketPairs", "Editor: Guides: Bracket Pairs", "Controls whether bracket pair guides are enabled or not."),
            ("Text Editor", "editor.codeLens", "Editor: Code Lens", "Controls whether the editor shows CodeLens."),
            ("Text Editor", "editor.inlayHints.enabled", "Editor: Inlay Hints Enabled", "Enables the inlay hints in the editor."),
            ("Text Editor", "editor.inlineSuggest.enabled", "Editor: Inline Suggest Enabled", "Controls whether to automatically show inline ghost-text suggestions."),
            ("Text Editor", "editor.linkedEditing", "Editor: Linked Editing", "Controls whether the editor has linked editing enabled for HTML/XML tags."),
            ("Text Editor", "editor.unicodeHighlight.invisibleCharacters", "Editor: Unicode Highlight: Invisible Characters", "Controls whether characters that just reserve space or have no width at all are highlighted."),
            ("Text Editor", "editor.suggest.showWords", "Editor: Suggest: Show Words", "Include words from the document in suggestions."),
            ("Text Editor", "editor.quickSuggestions", "Editor: Quick Suggestions", "Controls whether suggestions should automatically show up while typing."),
            ("Text Editor", "editor.hover.enabled", "Editor: Hover Enabled", "Controls whether the hover is shown."),
            ("Text Editor", "editor.parameterHints.enabled", "Editor: Parameter Hints Enabled", "Enables a pop-up that shows parameter documentation and type information as you type."),
            ("Text Editor", "editor.renderLineHighlight", "Editor: Render Line Highlight", "Controls how the editor should render the current line highlight."),
            ("Text Editor", "editor.folding", "Editor: Folding", "Controls whether the editor has code folding enabled."),
            ("Text Editor", "editor.occurrencesHighlight", "Editor: Occurrences Highlight", "Controls whether the editor should highlight semantic symbol occurrences."),
            ("Text Editor", "editor.detectIndentation", "Editor: Detect Indentation", "Controls whether tabSize and insertSpaces will be automatically detected when a file is opened."),
            ("Text Editor", "editor.selectionHighlight", "Editor: Selection Highlight", "Controls whether the editor should highlight matches similar to the selection."),
            ("Text Editor", "editor.links", "Editor: Links", "Controls whether the editor should detect links and make them clickable."),
            ("Text Editor", "editor.colorDecorators", "Editor: Color Decorators", "Controls whether the editor should render the inline color decorators and color picker."),
            ("Text Editor", "diffEditor.renderSideBySide", "Diff Editor: Render Side By Side", "Controls whether the diff editor shows the diff side by side or inline."),
            ("Text Editor", "diffEditor.ignoreTrimWhitespace", "Diff Editor: Ignore Trim Whitespace", "When enabled, the diff editor ignores changes in leading or trailing whitespace."),
            ("Text Editor", "diffEditor.hideUnchangedRegions.enabled", "Diff Editor: Hide Unchanged Regions", "Controls whether to show collapsed unchanged regions in diff editor."),
            ("Workbench", "workbench.colorTheme", "Workbench: Color Theme", "Specifies the color theme used in the workbench."),
            ("Workbench", "workbench.sideBar.location", "Workbench: Side Bar Location", "Controls the location of the primary side bar (left or right)."),
            ("Workbench", "workbench.activityBar.location", "Workbench: Activity Bar Location", "Controls the location of the Activity Bar (default or hidden)."),
            ("Workbench", "workbench.statusBar.visible", "Workbench: Status Bar Visible", "Controls the visibility of the status bar at the bottom of the workbench."),
            ("Workbench", "workbench.editor.showTabs", "Workbench: Editor: Show Tabs", "Controls whether opened editors should show as tabs (multiple, single, none)."),
            ("Workbench", "workbench.editor.enablePreview", "Workbench: Editor: Enable Preview", "Controls whether opened editors show as preview editors."),
            ("Workbench", "workbench.startupEditor", "Workbench: Startup Editor", "Controls which editor is shown at startup (welcomePage, none, readme)."),
            ("Workbench", "workbench.tree.renderIndentGuides", "Workbench: Tree Indent Guides", "Controls whether the tree should render indent guides."),
            ("Workbench", "breadcrumbs.enabled", "Breadcrumbs: Enabled", "Enable/disable navigation breadcrumbs."),
            ("Window", "window.zoomLevel", "Window: Zoom Level", "Adjust the default zoom level for all windows (-4 to 8)."),
            ("Window", "window.menuBarVisibility", "Window: Menu Bar Visibility", "Control the visibility of the menu bar (classic, compact, hidden)."),
            ("Chat", "chat.agent.enabled", "Chat: Agent Enabled", "Enable the AI Chat & Copilot panel in the secondary sidebar."),
            ("Chat", "chat.inlineChat.enabled", "Chat: Inline Chat Enabled", "Enable Ctrl+I inline editor chat."),
            ("Features", "files.autoSaveDelay", "Files: Auto Save Delay", "Controls the delay in ms after which an editor with unsaved changes is saved automatically."),
            ("Features", "files.eol", "Files: Eol", "The default end of line character (LF or CRLF)."),
            ("Features", "files.encoding", "Files: Encoding", "The default character set encoding to use when reading and writing files."),
            ("Features", "files.exclude", "Files: Exclude", "Comma-separated folder/file names to exclude from Explorer (e.g. .git, target, node_modules)."),
            ("Features", "files.trimTrailingWhitespace", "Files: Trim Trailing Whitespace", "When enabled, will trim trailing whitespace when saving a file."),
            ("Features", "files.insertFinalNewline", "Files: Insert Final Newline", "When enabled, insert a final newline at the end of the file when saving it."),
            ("Features", "files.trimFinalNewlines", "Files: Trim Final Newlines", "When enabled, will trim all new lines after the final new line at the end of the file when saving it."),
            ("Features", "explorer.compactFolders", "Explorer: Compact Folders", "Controls whether the explorer should render folders in a compact form."),
            ("Features", "explorer.confirmDelete", "Explorer: Confirm Delete", "Controls whether the explorer should ask for confirmation when deleting a file."),
            ("Features", "explorer.sortOrder", "Explorer: Sort Order", "Controls sorting order of files and folders in the explorer (default, mixed, filesFirst, type)."),
            ("Features", "search.smartCase", "Search: Smart Case", "Search case-insensitively if the pattern is all lowercase, otherwise, search case-sensitively."),
            ("Features", "search.followSymlinks", "Search: Follow Symlinks", "Controls whether to follow symlinks while searching."),
            ("Features", "terminal.integrated.fontSize", "Terminal: Integrated: Font Size", "Controls the font size in pixels of the terminal."),
            ("Features", "terminal.integrated.cursorStyle", "Terminal: Integrated: Cursor Style", "Controls the style of terminal cursor (block, line, underline)."),
            ("Features", "terminal.integrated.cursorBlinking", "Terminal: Integrated: Cursor Blinking", "Controls whether the terminal cursor blinks."),
            ("Features", "terminal.integrated.scrollback", "Terminal: Integrated: Scrollback", "Controls the maximum amount of lines the terminal keeps in its buffer."),
            ("Features", "terminal.integrated.shellIntegration.enabled", "Terminal: Integrated: Shell Integration", "Determines whether or not shell integration command status dots are shown."),
            ("Features", "git.autofetch", "Git: Autofetch", "Periodically fetch changes from your remotes."),
            ("Features", "git.confirmSync", "Git: Confirm Sync", "Confirm before synchronizing Git repositories."),
            ("Features", "git.enableSmartCommit", "Git: Enable Smart Commit", "Commit all changes when there are no staged changes."),
            ("Features", "git.decorations.enabled", "Git: Decorations Enabled", "Controls whether Git contributes colors and badges to the Explorer and editor gutter."),
            ("Features", "debug.inlineValues", "Debug: Inline Values", "Show variable values inline in editor while debugging."),
            ("Application", "telemetry.telemetryLevel", "Telemetry: Telemetry Level", "Controls usage data sent to telemetry (off, crash, error, all)."),
            ("Security", "security.workspace.trust.enabled", "Security: Workspace Trust Enabled", "Controls whether or not Workspace Trust is enabled within rust-code."),
            ("Extensions", "extensions.autoUpdate", "Extensions: Auto Update", "Controls automatic updating of extensions."),
        ];
        let enum_options = |id: &str| -> Option<(&'static str, &'static [&'static str])> {
            match id {
                "editor.lineNumbers" => Some(("on", &["on", "off", "relative"])),
                "editor.cursorStyle" => Some(("line", &["line", "block", "underline"])),
                "editor.cursorBlinking" => Some(("blink", &["blink", "smooth", "solid"])),
                "editor.minimap.side" => Some(("right", &["right", "left"])),
                "workbench.sideBar.location" => Some(("left", &["left", "right"])),
                "workbench.activityBar.location" => Some(("default", &["default", "hidden"])),
                "workbench.editor.showTabs" => Some(("multiple", &["multiple", "single", "none"])),
                "workbench.startupEditor" => Some(("welcomePage", &["welcomePage", "none", "readme"])),
                "window.menuBarVisibility" => Some(("classic", &["classic", "compact", "hidden"])),
                "files.eol" => Some(("LF", &["LF", "CRLF"])),
                "files.encoding" => Some(("utf8", &["utf8", "utf16le", "latin1"])),
                "explorer.sortOrder" => Some(("default", &["default", "mixed", "filesFirst", "type"])),
                "terminal.integrated.cursorStyle" => Some(("block", &["block", "line", "underline"])),
                "telemetry.telemetryLevel" => Some(("off", &["off", "crash", "error", "all"])),
                _ => None,
            }
        };
        for &(cat, id, label, description) in rows {
            if query.is_empty() && self.settings_category != "Commonly Used" && cat != self.settings_category {
                continue;
            }
            if !query.is_empty() && !label.to_lowercase().contains(&query) && !id.to_lowercase().contains(&query) && !description.to_lowercase().contains(&query) {
                continue;
            }
            let is_text = matches!(id, "editor.fontFamily" | "editor.fontWeight" | "editor.rulers" | "files.exclude");
            let is_num = matches!(id, "editor.tabSize" | "files.autoSaveDelay" | "editor.fontSize" | "editor.lineHeight" | "editor.wordWrapColumn" | "window.zoomLevel" | "terminal.integrated.fontSize" | "terminal.integrated.scrollback");
            let is_enum = enum_options(id).is_some() || matches!(id, "workbench.colorTheme" | "editor.defaultFormatter" | "files.autoSave");
            let is_checkbox = !(is_text || is_num || is_enum);
            let desc_x_offset = if is_checkbox { 25.0 } else { 0.0 };
            let desc_galley = ui.fonts_mut(|f| f.layout(description.to_string(), font(11.0), FG_DIM(), (content_w - desc_x_offset - 12.0).max(120.0)));
            let desc_h = desc_galley.size().y.max(15.0);
            let row_h = if is_checkbox { (30.0 + desc_h + 14.0).max(58.0) } else { 30.0 + desc_h + 38.0 };
            let row = Rect::from_min_size(Pos2::new(content_x, y), Vec2::new(content_w, row_h));
            if row.bottom() < body_rect.top() || row.top() > body_rect.bottom() {
                y += row_h + 4.0;
                continue;
            }
            let response = Self::hover_response(ui, row, &format!("setting-{id}"));
            Self::paint_hover(ui, &response, row, 3, 0x10);
            if let Some((cat_lbl, name)) = label.split_once(": ") {
                let cat_text = format!("{cat_lbl}: ");
                let cat_w = ui.fonts_mut(|f| f.layout_no_wrap(cat_text.clone(), font(12.0), FG_DIM()).size().x);
                p.text(row.left_top() + Vec2::new(0.0, 12.0), Align2::LEFT_CENTER, cat_text, font(12.0), FG_DIM());
                p.text(row.left_top() + Vec2::new(cat_w, 12.0), Align2::LEFT_CENTER, name, bold(12.0), FG());
            } else {
                p.text(row.left_top() + Vec2::new(0.0, 12.0), Align2::LEFT_CENTER, label, bold(12.0), FG());
            }
            p.galley(row.left_top() + Vec2::new(desc_x_offset, 24.0), desc_galley, FG_DIM());
            let ctrl_top = row.top() + 28.0 + desc_h;
            if is_text {
                let input_rect = Rect::from_min_size(Pos2::new(row.left(), ctrl_top), Vec2::new(row.width().min(420.0), 23.0));
                p.rect_filled(input_rect, CornerRadius::same(2), BG());
                p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                let mut value = match id {
                    "editor.fontFamily" => self.editor_font_family.clone(),
                    "editor.fontWeight" => self.editor_font_weight.clone(),
                    "editor.rulers" => self.str_setting("editor.rulers", ""),
                    _ => self.str_setting("files.exclude", ".git, target, node_modules"),
                };
                let resp = ui.scope_builder(UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut value).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.0)).text_color(FG()).desired_width(390.0))
                }).inner;
                if resp.changed() {
                    match id {
                        "editor.fontFamily" => {
                            self.editor_font_family = value;
                            set_editor_font_family(select_editor_font_family(&self.editor_font_family));
                            self.editor_fonts_installed_for = None;
                        }
                        "editor.fontWeight" => {
                            self.editor_font_weight = value;
                            set_editor_font_weight(parse_editor_font_weight(&self.editor_font_weight));
                        }
                        _ => {
                            self.string_settings.insert(id.to_string(), value);
                            if id == "files.exclude" { self.refresh_files(); }
                        }
                    }
                    self.save_selected_settings();
                }
            } else if is_num {
                let input_rect = Rect::from_min_size(Pos2::new(row.left(), ctrl_top), Vec2::new(120.0, 23.0));
                p.rect_filled(input_rect, CornerRadius::same(2), BG());
                p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                let mut value = match id {
                    "editor.tabSize" => self.tab_size.to_string(),
                    "files.autoSaveDelay" => self.auto_save_delay.to_string(),
                    "editor.fontSize" => format!("{}", self.editor_font_size),
                    "editor.lineHeight" => format!("{}", self.editor_line_height),
                    "window.zoomLevel" => format!("{}", self.zoom_level),
                    "editor.wordWrapColumn" => self.str_setting(id, "80"),
                    "terminal.integrated.fontSize" => self.str_setting(id, "13"),
                    _ => self.str_setting(id, "1000"),
                };
                let resp = ui.scope_builder(UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut value).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.0)).text_color(FG()).desired_width(96.0))
                }).inner;
                if resp.changed() {
                    match id {
                        "editor.fontSize" => if let Ok(n) = value.trim().parse::<f32>() { self.editor_font_size = n.clamp(6.0, 72.0); set_editor_typography(self.editor_font_size, self.editor_line_height); }
                        "editor.lineHeight" => if let Ok(n) = value.trim().parse::<f32>() { self.editor_line_height = if n == 0.0 { 19.0 } else { n.clamp(8.0, 120.0) }; set_editor_typography(self.editor_font_size, self.editor_line_height); }
                        "editor.tabSize" => if let Ok(n) = value.trim().parse::<usize>() { self.tab_size = n.clamp(1, 16); }
                        "files.autoSaveDelay" => if let Ok(n) = value.trim().parse::<u64>() { self.auto_save_delay = n.clamp(0, 60_000); }
                        "window.zoomLevel" => if let Ok(n) = value.trim().parse::<i32>() { self.zoom_level = n.clamp(-4, 8); }
                        _ => { self.string_settings.insert(id.to_string(), value); }
                    }
                    self.save_selected_settings();
                }
            } else if id == "workbench.colorTheme" {
                let theme_rect = Rect::from_min_size(Pos2::new(row.left(), ctrl_top), Vec2::new(240.0, 23.0));
                let theme_response = Self::hover_response(ui, theme_rect, "settings-color-theme");
                p.rect_filled(theme_rect, CornerRadius::same(2), BG());
                p.rect_stroke(theme_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                Self::paint_hover(ui, &theme_response, theme_rect, 2, 0x10);
                p.text(theme_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, crate::theme::current_theme_name("2026 Dark"), font(11.0), FG());
                p.text(theme_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
                if theme_response.clicked() {
                    self.show_themes();
                }
            } else if id == "editor.defaultFormatter" {
                let fmt_rect = Rect::from_min_size(Pos2::new(row.left(), ctrl_top), Vec2::new(240.0, 23.0));
                p.rect_filled(fmt_rect, CornerRadius::same(2), BG());
                p.rect_stroke(fmt_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                p.text(fmt_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, "LSP / Built-in", font(11.0), FG());
                p.text(fmt_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
            } else if id == "files.autoSave" {
                let mode_rect = Rect::from_min_size(Pos2::new(row.left(), ctrl_top), Vec2::new(240.0, 23.0));
                let mode_response = Self::hover_response(ui, mode_rect, "settings-auto-save-mode");
                p.rect_filled(mode_rect, CornerRadius::same(2), BG());
                p.rect_stroke(mode_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                Self::paint_hover(ui, &mode_response, mode_rect, 2, 0x10);
                p.text(mode_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, self.auto_save_mode.clone(), font(11.0), FG());
                p.text(mode_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
                if mode_response.clicked() { self.settings_auto_save_menu_open = !self.settings_auto_save_menu_open; if self.settings_auto_save_menu_open { self.mark_popup_open(ui.ctx()); } }
                if self.settings_auto_save_menu_open {
                    let modes = ["off", "afterDelay", "onFocusChange", "onWindowChange"];
                    let menu = Rect::from_min_size(mode_rect.left_bottom() + Vec2::new(0.0, 3.0), Vec2::new(mode_rect.width(), modes.len() as f32 * 23.0 + 6.0));
                    p.rect_filled(menu, CornerRadius::same(3), PANEL_ALT());
                    p.rect_stroke(menu, CornerRadius::same(3), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                    for (index, mode) in modes.iter().enumerate() {
                        let item = Rect::from_min_size(Pos2::new(menu.left() + 3.0, menu.top() + 3.0 + index as f32 * 23.0), Vec2::new(menu.width() - 6.0, 22.0));
                        let item_response = Self::hover_response(ui, item, &format!("settings-auto-save-{mode}"));
                        Self::paint_hover(ui, &item_response, item, 2, 0x14);
                        p.text(item.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, *mode, font(10.5), if self.auto_save_mode == *mode { FG() } else { FG_DIM() });
                        if item_response.clicked() {
                            self.auto_save_mode = mode.to_string();
                            self.auto_save = self.auto_save_mode != "off";
                            self.settings_auto_save_menu_open = false;
                            self.save_selected_settings();
                        }
                    }
                }
            } else if let Some((default_val, opts)) = enum_options(id) {
                let current_val = self.str_setting(id, default_val);
                let dd_rect = Rect::from_min_size(Pos2::new(row.left(), ctrl_top), Vec2::new(240.0, 23.0));
                let dd_resp = Self::hover_response(ui, dd_rect, &format!("settings-dd-{id}"));
                p.rect_filled(dd_rect, CornerRadius::same(2), BG());
                p.rect_stroke(dd_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                Self::paint_hover(ui, &dd_resp, dd_rect, 2, 0x10);
                p.text(dd_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, current_val.clone(), font(11.0), FG());
                p.text(dd_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
                if dd_resp.clicked() {
                    if self.settings_open_dropdown.as_deref() == Some(id) {
                        self.settings_open_dropdown = None;
                    } else {
                        self.settings_open_dropdown = Some(id.to_string());
                    }
                }
                if self.settings_open_dropdown.as_deref() == Some(id) {
                    let menu = Rect::from_min_size(dd_rect.left_bottom() + Vec2::new(0.0, 3.0), Vec2::new(dd_rect.width(), opts.len() as f32 * 23.0 + 6.0));
                    let mp = ui.painter().with_clip_rect(menu.expand(4.0));
                    mp.rect_filled(menu, CornerRadius::same(3), PANEL_ALT());
                    mp.rect_stroke(menu, CornerRadius::same(3), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                    for (idx, opt) in opts.iter().enumerate() {
                        let item = Rect::from_min_size(Pos2::new(menu.left() + 3.0, menu.top() + 3.0 + idx as f32 * 23.0), Vec2::new(menu.width() - 6.0, 22.0));
                        let ir = Self::hover_response(ui, item, &format!("settings-dd-{id}-{opt}"));
                        if ir.hovered() { mp.rect_filled(item, CornerRadius::same(2), HOVER()); }
                        mp.text(item.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, *opt, font(10.5), if current_val == *opt { FG() } else { FG_DIM() });
                        if ir.clicked() {
                            self.string_settings.insert(id.to_string(), opt.to_string());
                            if id == "editor.lineNumbers" { self.line_numbers_enabled = *opt != "off"; }
                            if id == "explorer.sortOrder" { self.refresh_files(); }
                            self.settings_open_dropdown = None;
                            self.save_selected_settings();
                        }
                    }
                }
            } else {
                let checked = match id {
                    "editor.insertSpaces" => self.insert_spaces,
                    "editor.minimap.enabled" => self.minimap_enabled,
                    "editor.formatOnSave" => self.format_on_save,
                    "editor.renderWhitespace" => self.render_whitespace,
                    "editor.wordWrap" => self.word_wrap,
                    "editor.inlayHints.enabled" => self.inlay_hints_enabled,
                    _ => *self.custom_settings.get(id).unwrap_or(&true),
                };
                let check_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 24.0), Vec2::new(17.0, 17.0));
                p.rect_filled(check_rect, CornerRadius::same(3), if checked { ACCENT() } else { BG() });
                p.rect_stroke(check_rect, CornerRadius::same(3), Stroke::new(1.0, if checked { ACCENT() } else { INPUT_BORDER() }), StrokeKind::Inside);
                if checked { p.text(check_rect.center(), Align2::CENTER_CENTER, icons::CHECK.to_string(), font(10.0), Color32::WHITE); }
                if response.clicked() {
                    match id {
                        "editor.insertSpaces" => self.insert_spaces = !self.insert_spaces,
                        "editor.minimap.enabled" => self.minimap_enabled = !self.minimap_enabled,
                        "editor.formatOnSave" => self.format_on_save = !self.format_on_save,
                        "editor.renderWhitespace" => self.render_whitespace = !self.render_whitespace,
                        "editor.wordWrap" => self.word_wrap = !self.word_wrap,
                        "editor.inlayHints.enabled" => self.inlay_hints_enabled = !self.inlay_hints_enabled,
                        _ => {
                            let enabled = !*self.custom_settings.get(id).unwrap_or(&true);
                            self.custom_settings.insert(id.to_string(), enabled);
                            if id == "chat.agent.enabled" { self.chat_visible = enabled; }
                        }
                    }
                    self.save_selected_settings();
                }
            }
            y += row_h + 4.0;
        }
    }

    fn paint_markdown_inline(p: &egui::Painter, pos: Pos2, text: &str, size: f32) {
        let mut x = pos.x;
        for (text, bold_text, italic_text, code, url, strike) in markdown_inline_segments(text) {
            let font = if code { mono(size - 0.5) } else if bold_text { bold(size) } else if italic_text { italic(size) } else { font(size) };
            let color = if code { Color32::from_rgb(0xa5, 0xd6, 0xff) } else if url.is_some() { LINK() } else { EDITOR_FG() };
            let width = p.layout_no_wrap(text.clone(), font.clone(), color).size().x;
            if code {
                p.rect_filled(Rect::from_min_size(Pos2::new(x - 1.0, pos.y - size * 0.63), Vec2::new(width + 3.0, size + 5.0)), CornerRadius::same(2), Color32::from_rgb(0x1b, 0x1c, 0x1d));
            }
            p.text(Pos2::new(x, pos.y), Align2::LEFT_CENTER, text.clone(), font, color);
            if strike {
                p.line_segment([Pos2::new(x, pos.y), Pos2::new(x + width, pos.y)], Stroke::new(1.0, EDITOR_FG()));
            }
            if let Some(link) = url {
                let segment_rect = Rect::from_min_size(Pos2::new(x, pos.y - size * 0.6), Vec2::new(width, size + 4.0));
                p.line_segment([Pos2::new(x, pos.y + size * 0.55), Pos2::new(x + width, pos.y + size * 0.55)], Stroke::new(0.8, LINK()));
                let clicked = p.ctx().input(|input| input.pointer.primary_clicked() && input.pointer.interact_pos().is_some_and(|pointer| segment_rect.contains(pointer)));
                if clicked {
                    #[cfg(windows)]
                    let _ = crate::quiet_command("cmd").args(["/C", "start", "", &link]).spawn();
                    #[cfg(target_os = "macos")]
                    let _ = crate::quiet_command("open").arg(&link).spawn();
                    #[cfg(all(unix, not(target_os = "macos")))]
                    let _ = crate::quiet_command("xdg-open").arg(&link).spawn();
                }
            }
            x += width;
        }
    }

    fn draw_markdown_preview(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let mut y = rect.top() + 22.0 - self.editor_scroll;
        let x = rect.left() + 34.0;
        let mut in_code = false;
        let mut paragraph = String::new();
        let mut flush_paragraph = |p: &egui::Painter, paragraph: &mut String, y: &mut f32| {
            if paragraph.trim().is_empty() { return; }
            let max_chars = ((rect.width() - 74.0) / 6.4).max(20.0) as usize;
            for part in wrap_text(paragraph.trim(), max_chars) {
                if *y > rect.bottom() - 20.0 { break; }
                Self::paint_markdown_inline(&p, Pos2::new(x, *y), &part, 12.0);
                *y += 18.0;
            }
            paragraph.clear();
            *y += 3.0;
        };
        for line in tab.content.lines() {
            if y > rect.bottom() - 20.0 { break; }
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                in_code = !in_code;
                y += 4.0;
                continue;
            }
            if in_code {
                let code_rect = Rect::from_min_size(Pos2::new(x - 7.0, y - 9.0), Vec2::new(rect.width() - 68.0, 20.0));
                p.rect_filled(code_rect, CornerRadius::same(3), Color32::from_rgb(0x1b,0x1c,0x1d));
                p.text(Pos2::new(x, y), Align2::LEFT_CENTER, line, mono(11.0), Color32::from_rgb(0xa5,0xd6,0xff));
                y += 20.0;
                continue;
            }
            if trimmed.is_empty() {
                flush_paragraph(&p, &mut paragraph, &mut y);
                y += 8.0;
            } else if let Some(text) = trimmed.strip_prefix("# ") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                Self::paint_markdown_inline(&p, Pos2::new(x, y + 3.0), text, 19.0);
                y += 32.0;
                p.line_segment([Pos2::new(x, y - 6.0), Pos2::new(rect.right() - 35.0, y - 6.0)], Stroke::new(1.0, BORDER()));
                y += 4.0;
            } else if let Some(text) = trimmed.strip_prefix("## ") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                Self::paint_markdown_inline(&p, Pos2::new(x, y + 2.0), text, 15.5);
                y += 27.0;
            } else if let Some(text) = trimmed.strip_prefix("### ") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                Self::paint_markdown_inline(&p, Pos2::new(x, y + 1.0), text, 13.5);
                y += 24.0;
            } else if trimmed.starts_with('>') {
                flush_paragraph(&p, &mut paragraph, &mut y);
                p.line_segment([Pos2::new(x - 10.0, y - 9.0), Pos2::new(x - 10.0, y + 9.0)], Stroke::new(2.0, ACCENT()));
                Self::paint_markdown_inline(&p, Pos2::new(x, y), trimmed.trim_start_matches('>').trim(), 12.0);
                y += 22.0;
            } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                p.circle_filled(Pos2::new(x + 4.0, y), 2.0, FG_DIM());
                Self::paint_markdown_inline(&p, Pos2::new(x + 14.0, y), &trimmed[2..], 12.0);
                y += 20.0;
            } else if trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && trimmed.contains(". ") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                let split = trimmed.find(". ").unwrap();
                p.text(Pos2::new(x, y), Align2::LEFT_CENTER, &trimmed[..split + 1], font(12.0), FG_DIM());
                Self::paint_markdown_inline(&p, Pos2::new(x + 24.0, y), &trimmed[split + 2..], 12.0);
                y += 20.0;
            } else if trimmed.starts_with("---") {
                flush_paragraph(&p, &mut paragraph, &mut y);
                p.line_segment([Pos2::new(x, y), Pos2::new(rect.right() - 35.0, y)], Stroke::new(1.0, BORDER()));
                y += 18.0;
            } else {
                if !paragraph.is_empty() { paragraph.push(' '); }
                paragraph.push_str(trimmed);
            }
        }
        flush_paragraph(&p, &mut paragraph, &mut y);
    }

    fn draw_side_by_side_diff(&mut self, ui: &mut Ui, rect: Rect) {
        let mut p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let rows = aligned_diff_rows(&tab.content);
        let half = rect.width() * 0.5;
        let left = Rect::from_min_max(rect.min, Pos2::new(rect.left() + half, rect.bottom()));
        let right = Rect::from_min_max(Pos2::new(left.right(), rect.top()), rect.max);
        vline(&p, rect, left.right(), BORDER());
        p.set_clip_rect(rect);
        let first = (self.editor_scroll / editor_line_height()).floor().max(0.0) as usize;
        let visible = (rect.height() / editor_line_height()).ceil() as usize + 2;
        for (index, (old_number, old_text, new_number, new_text, kind)) in rows.iter().skip(first).take(visible).enumerate() {
            let line_index = first + index;
            let y = rect.top() + line_index as f32 * editor_line_height() - self.editor_scroll + editor_line_height() * 0.5;
            let row_rect = Rect::from_min_size(Pos2::new(rect.left(), y - editor_line_height() * 0.5), Vec2::new(rect.width(), editor_line_height()));
            if matches!(kind, '-' | '~') {
                p.rect_filled(Rect::from_min_max(row_rect.min, Pos2::new(left.right(), row_rect.bottom())), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x8b, 0x2c, 0x2c, 38));
            }
            if matches!(kind, '+' | '~') {
                p.rect_filled(Rect::from_min_max(Pos2::new(left.right(), row_rect.top()), row_rect.max), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x2d, 0x6f, 0x43, 38));
            }
            for (side, number, text) in [(left, *old_number, old_text), (right, *new_number, new_text)] {
                let gutter = 42.0;
                if let Some(number) = number {
                    p.text(Pos2::new(side.left() + gutter - 9.0, y), Align2::RIGHT_CENTER, number.to_string(), mono(11.5), FG_DIM());
                }
                if !text.is_empty() {
                    p.text(Pos2::new(side.left() + gutter + 8.0, y), Align2::LEFT_CENTER, text.chars().take((side.width() / 7.0) as usize).collect::<String>(), mono(13.0), EDITOR_FG());
                }
            }
        }
    }

    fn draw_code_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let (tab_size,_)=self.indentation();
        let mut p = ui.painter().clone();
        if ui.input(|i| i.pointer.secondary_pressed()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if rect.contains(pos) && self.editor_context_menu.is_none() && self.tab_menu.is_none() && !self.command_palette {
                    self.editor_context_menu = Some(pos);
                    self.mark_popup_open(ui.ctx());
                }
            }
        }
        p.set_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let focused_group=self.groups_swapped as usize==self.focused_editor_group;
        if focused_group && self.find.visible {self.prepare_find();}
        let mut rect=rect;
        if focused_group && self.find.visible && rect.height()>145. {
            // Leave room for the find widget above the first line.
            rect.min.y+=(32.-self.editor_scroll).max(0.);
        }
        let chrome=self.editor_layout(rect);
        let text_rect=chrome.text;
        let gutter_w=text_rect.left()-rect.left();
        let text_left=text_rect.left();
        let text_right=text_rect.right();
        if ui.input(|i| i.modifiers.alt && !i.modifiers.ctrl && i.pointer.primary_clicked()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if text_rect.contains(pos) {
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        let primary_index = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col);
                        if !tab.extra_cursors.contains(&primary_index) {
                            tab.extra_cursors.push(primary_index);
                        }
                    }
                }
            }
        }

        let line_count = self.tabs.get(self.active_tab).map(|t| editor_line_count(&t.content)).unwrap_or(1);
        let cursor_line = self.tabs.get(self.active_tab).map(|t| t.cursor_line).unwrap_or(0);
        let cursor_col = self.tabs.get(self.active_tab).map(|t| t.cursor_col).unwrap_or(0);
        let overlay_folding_enabled = self.custom_setting("editor.folding", true);
        let active_lsp_folds = self.tabs.get(self.active_tab)
            .and_then(|tab| tab.path.as_ref())
            .and_then(|path| self.lsp_folding_ranges.get(path))
            .cloned()
            .unwrap_or_default();
        let (overlay_folds, cursor_visual_line) = self.tabs.get(self.active_tab).map(|tab| {
            let lines: Vec<&str> = tab.content.lines().collect();
            let hidden = if overlay_folding_enabled { folded_hidden_lines_with_ranges(&lines, &tab.folded_lines, &active_lsp_folds) } else { HashSet::new() };
            let visual_cursor = tab.cursor_line.saturating_sub(hidden.iter().filter(|line| **line < tab.cursor_line).count());
            (tab.folded_lines.clone(), visual_cursor)
        }).unwrap_or_default();
        if cursor_line < line_count {
            let hl_mode = self.str_setting("editor.renderLineHighlight", "line");
            let y = rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll;
            if hl_mode == "line" || hl_mode == "all" {
                p.rect_filled(Rect::from_min_size(Pos2::new(text_left, y), Vec2::new(text_right - text_left, editor_line_height())), CornerRadius::ZERO, LINE_HIGHLIGHT());
            }
            if hl_mode == "gutter" || hl_mode == "all" {
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new((text_left - rect.left()).max(0.0), editor_line_height())), CornerRadius::ZERO, LINE_HIGHLIGHT());
            }
        }
        // Inline Git Merge Conflict decorations & Accept Current / Incoming / Both actions
        if let Some(tab_content) = self.tabs.get(self.active_tab).map(|t| t.content.clone()) {
            let lines_mc: Vec<&str> = tab_content.lines().collect();
            let mut conflicts: Vec<(usize, usize, usize)> = Vec::new();
            let mut ci = 0;
            while ci < lines_mc.len() {
                if lines_mc[ci].starts_with("<<<<<<<") {
                    if let Some(sep_off) = lines_mc[ci + 1..].iter().position(|l| l.starts_with("=======")) {
                        let sep = ci + 1 + sep_off;
                        if let Some(end_off) = lines_mc[sep + 1..].iter().position(|l| l.starts_with(">>>>>>>")) {
                            let end = sep + 1 + end_off;
                            conflicts.push((ci, sep, end));
                            ci = end + 1;
                            continue;
                        }
                    }
                }
                ci += 1;
            }
            let mut resolve_action: Option<(usize, usize, usize, u8)> = None;
            let lh_mc = editor_line_height();
            for &(start, sep, end) in &conflicts {
                for line_i in start..=end {
                    let y = rect.top() + line_i as f32 * lh_mc - self.editor_scroll;
                    if y + lh_mc < rect.top() || y > rect.bottom() { continue; }
                    let bg = if line_i == start { Color32::from_rgba_unmultiplied(64, 200, 174, 88) }
                        else if line_i < sep { Color32::from_rgba_unmultiplied(64, 200, 174, 34) }
                        else if line_i == sep { Color32::from_rgba_unmultiplied(128, 128, 128, 40) }
                        else if line_i < end { Color32::from_rgba_unmultiplied(64, 166, 255, 34) }
                        else { Color32::from_rgba_unmultiplied(64, 166, 255, 88) };
                    p.rect_filled(Rect::from_min_size(Pos2::new(text_left, y), Vec2::new(text_right - text_left, lh_mc)), CornerRadius::ZERO, bg);
                }
                let action_y = rect.top() + start as f32 * lh_mc - self.editor_scroll;
                if action_y + lh_mc >= rect.top() && action_y <= rect.bottom() {
                    let actions = [("Accept Current", 0u8, 92.0), ("Accept Incoming", 1u8, 98.0), ("Accept Both", 2u8, 76.0)];
                    let mut ax = (rect.right() - 390.0).max(text_left + 180.0);
                    for (label, mode, w) in actions {
                        let ar = Rect::from_min_size(Pos2::new(ax, action_y + 1.0), Vec2::new(w, lh_mc - 2.0));
                        let aresp = Self::hover_response(ui, ar, &format!("mc-{start}-{mode}"));
                        p.rect_filled(ar, CornerRadius::same(3), if aresp.hovered() { ACTIVE() } else { PANEL_ALT() });
                        p.text(ar.center(), Align2::CENTER_CENTER, label, font(10.0), LINK());
                        if aresp.clicked() { resolve_action = Some((start, sep, end, mode)); }
                        ax += w + 6.0;
                    }
                }
            }
            if let Some((start, sep, end, mode)) = resolve_action {
                let mut new_lines: Vec<String> = Vec::new();
                for l in &lines_mc[..start] { new_lines.push((*l).to_string()); }
                match mode {
                    0 => for l in &lines_mc[start + 1..sep] { new_lines.push((*l).to_string()); },
                    1 => for l in &lines_mc[sep + 1..end] { new_lines.push((*l).to_string()); },
                    _ => {
                        for l in &lines_mc[start + 1..sep] { new_lines.push((*l).to_string()); }
                        for l in &lines_mc[sep + 1..end] { new_lines.push((*l).to_string()); }
                    }
                }
                for l in &lines_mc[end + 1..] { new_lines.push((*l).to_string()); }
                if let Some(tab_mut) = self.tabs.get_mut(self.active_tab) {
                    tab_mut.content = new_lines.join("\n");
                }
            }
        }
        let first_line = (self.editor_scroll / editor_line_height()).floor().max(0.0) as usize;
        let inlay_path = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()).filter(|path| path_lsp_language(path).is_some());
        if let Some(path) = inlay_path.clone() {
            let start_line = first_line / 20 * 20;
            let key = (path.clone(), start_line);
            if self.inlay_hints_enabled && self.lsp_inlay_request.is_none() && self.lsp_inlay_last.as_ref() != Some(&key) {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.inlay_hints(&path, start_line, (start_line + 80).min(line_count)) {
                        self.lsp_inlay_request = Some(id);
                        self.lsp_inlay_last = Some(key);
                    }
                }
            }
        }
        let visible_inlay_hints = inlay_path.as_ref().and_then(|path| self.lsp_inlay_hints.get(path)).cloned().unwrap_or_default();
        if let Some(path) = inlay_path.clone() {
            let hash = self.lsp_versions.get(&path).map(|(_, hash)| *hash).unwrap_or(0);
            if hash != 0 && self.lsp_semantic_request.is_none() && self.lsp_semantic_requested.get(&path) != Some(&hash) {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.semantic_tokens(&path) {
                        self.lsp_semantic_request = Some((id, path.clone(), hash));
                    }
                }
            }
        }
        if let Some(path) = inlay_path.clone() {
            let hash = self.lsp_versions.get(&path).map(|(_, hash)| *hash).unwrap_or(0);
            if hash != 0 && self.lsp_folding_request.is_none() && self.lsp_folding_requested.get(&path) != Some(&hash) {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.folding_ranges(&path) {
                        self.lsp_folding_request = Some((id, path.clone(), hash));
                    }
                }
            }
        }
        if let Some(path) = inlay_path.clone() {
            let hash = self.lsp_versions.get(&path).map(|(_, hash)| *hash).unwrap_or(0);
            let key = (path.clone(), cursor_line, cursor_col, hash);
            if hash != 0 && self.lsp_document_highlight_request.is_none() && self.lsp_document_highlight_last.as_ref() != Some(&key) {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.document_highlight(&path, cursor_line, cursor_col) {
                        self.lsp_document_highlight_request = Some((id, path, cursor_line, cursor_col));
                        self.lsp_document_highlight_last = Some(key);
                    }
                }
            }
        }
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if let Some(path) = tab.path.clone().filter(|path| path_lsp_language(path).is_some()) {
                let hash = self.lsp_versions.get(&path).map(|(_, hash)| *hash).unwrap_or(0);
                let key = (path.clone(), cursor_line, cursor_col, hash);
                let has_diagnostic = self.active_diagnostics().into_iter().any(|(start_line, _, end_line, _, _, _)| cursor_line >= start_line && cursor_line <= end_line);
                if !has_diagnostic && !self.lsp_code_actions.is_empty() { self.lsp_code_actions.clear(); }
                if has_diagnostic && self.lsp_code_action_request.is_none() && self.lsp_code_action_last.as_ref() != Some(&key) {
                    let diagnostics = self.active_diagnostics().into_iter().filter(|diagnostic| diagnostic.0 == cursor_line).map(|(start_line, start_col, end_line, end_col, message, severity)| {
                        serde_json::json!({"range": {"start": {"line": start_line, "character": start_col}, "end": {"line": end_line, "character": end_col}}, "message": message, "severity": severity})
                    }).collect();
                    if let Some(lsp) = &mut self.lsp {
                        if let Some(id) = lsp.code_action(&path, cursor_line, cursor_col, diagnostics) {
                            self.lsp_code_action_request = Some(id);
                            self.lsp_code_action_last = Some(key);
                        }
                    }
                }
            }
        }
        let diff_marks = self.tabs.get(self.active_tab)
            .and_then(|tab| tab.path.as_ref().and_then(|path| path.strip_prefix(&self.workspace).ok()).and_then(|relative| self.git_diff_cache.get(relative)))
            .cloned()
            .unwrap_or_default();
        let line_scroll_remainder = self.editor_scroll - first_line as f32 * editor_line_height();
        let indent_char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
        let editor_lines: Vec<&str> = self.tabs.get(self.active_tab).map(|tab| tab.content.lines().collect()).unwrap_or_default();
        let bracket_pair_colorization = self.custom_setting("editor.bracketPairColorization.enabled", true);
        let code = self.tabs.get(self.active_tab).map(|tab| tab.syntax.get(&tab.content,&Self::syntax_extension_for(tab),bracket_pair_colorization));
        let bracket_match = if self.custom_setting("editor.matchBrackets", true) {
            code.as_ref().and_then(|doc|doc.matching_bracket(cursor_line,cursor_col))
        } else {None};
        let hidden_editor_lines = if overlay_folding_enabled { folded_hidden_lines(&editor_lines, &overlay_folds) } else { HashSet::new() };
        let visible_editor_lines: Vec<usize> = (0..line_count).filter(|line| !hidden_editor_lines.contains(line)).collect();
        let cursor_word = self.tabs.get(self.active_tab).map(|tab| word_at(&tab.content, tab.cursor_line, tab.cursor_col)).unwrap_or_default();
        let selection_highlight = if self.custom_setting("editor.selectionHighlight", true) { self.selected_editor_text().filter(|text| !text.contains('\n') && !text.trim().is_empty()) } else { None };
        let view_id=self.tabs.get(self.active_tab).map_or(0,|t|t.view_id);
        let active_file = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone());
        let debug_line = if self.debug_active && self.debug_stopped {
            self.debug_location.as_ref().and_then(|(path, line)| {
                (active_file.as_ref() == Some(path) && *line > 0).then_some(line - 1)
            })
        } else { None };
        let clicked_editor_link = if self.custom_setting("editor.links", true) && ui.input(|i| i.modifiers.ctrl && i.pointer.primary_clicked()) {
            ui.input(|i| i.pointer.interact_pos()).and_then(|pos| {
                if !text_rect.contains(pos) { return None; }
                let line = ((pos.y - rect.top() + self.editor_scroll) / editor_line_height()).floor().max(0.0) as usize;
                let col = ((pos.x - text_rect.left()) / indent_char_w).floor().max(0.0) as usize;
                visible_editor_lines.get(line).and_then(|logical| editor_lines.get(*logical)).and_then(|text| {
                    url_spans(text).into_iter().find(|(start, end, _)| col >= *start && col < *end).map(|(_, _, url)| url)
                })
            })
        } else { None };
        let mut toggle_breakpoint = None;
        let mut line_number_select = None;
        let mut color_picker_click = None;
        let mut toggle_fold_line = None;
        let mut ghost_accept: Option<(usize, String)> = None;
        for visual_line in 0..((rect.height() / editor_line_height()) as usize + 2) {
            let visual_index = first_line + visual_line;
            let Some(line) = visible_editor_lines.get(visual_index).copied() else { break; };
            let y = rect.top() + visual_line as f32 * editor_line_height() - line_scroll_remainder + editor_line_height() * 0.5;
            let active = line == cursor_line;
            // Inline Completions (Ghost Text) on active cursor line
            if active && !self.completion_open && self.custom_setting("editor.inlineSuggest.enabled", true) {
                if let Some(line_str) = editor_lines.get(line) {
                    let line_chars = line_str.chars().count();
                    if cursor_col == line_chars && line_str.trim().len() >= 5 {
                        let need_refresh = self.ghost_text.as_ref().map(|(gl, gc, _)| *gl != line || *gc != cursor_col).unwrap_or(true);
                        if need_refresh {
                            let trimmed_prefix = line_str.trim_start();
                            let found = editor_lines.iter().enumerate()
                                .filter(|(i, _)| *i != line)
                                .find_map(|(_, other)| {
                                    let ot = other.trim_start();
                                    if ot.len() > trimmed_prefix.len() && ot.starts_with(trimmed_prefix) {
                                        Some(ot[trimmed_prefix.len()..].to_string())
                                    } else { None }
                                });
                            self.ghost_text = found.map(|s| (line, cursor_col, s));
                        }
                    } else if self.ghost_text.as_ref().is_some_and(|(gl, gc, _)| *gl != line || *gc != cursor_col) {
                        self.ghost_text = None;
                    }
                    if let Some((gl, gc, ghost)) = self.ghost_text.clone() {
                        if gl == line && gc == cursor_col && !ghost.is_empty() {
                            let gx = text_rect.left() + cursor_col as f32 * indent_char_w;
                            p.text(Pos2::new(gx, y), Align2::LEFT_CENTER, &ghost, editor_mono(), Color32::from_rgba_unmultiplied(0x9a, 0x9c, 0xa0, 128));
                            let accept_full = ui.input(|i| i.key_pressed(Key::Tab) && !i.modifiers.shift && !i.modifiers.ctrl);
                            let accept_word = ui.input(|i| i.key_pressed(Key::ArrowRight) && i.modifiers.ctrl);
                            let dismiss = ui.input(|i| i.key_pressed(Key::Escape));
                            if dismiss {
                                self.ghost_text = None;
                            } else if accept_full || accept_word {
                                let insert = if accept_full {
                                    ghost.clone()
                                } else {
                                    let mut end = 0;
                                    for (idx, ch) in ghost.char_indices() {
                                        if idx > 0 && !ch.is_alphanumeric() && ch != '_' { break; }
                                        end = idx + ch.len_utf8();
                                    }
                                    ghost[..end.max(1).min(ghost.len())].to_string()
                                };
                                ghost_accept = Some((line, insert));
                                self.ghost_text = None;
                            }
                        }
                    }
                }
            }
            // Unicode Highlighter (VS Code unicodeHighlighter contrib): highlight invisible/ambiguous chars
            if let Some(line_str) = editor_lines.get(line) {
                if self.custom_setting("editor.unicodeHighlight.invisibleCharacters", true) {
                for (col_idx, ch) in line_str.chars().enumerate() {
                    let suspicious = matches!(ch,
                        '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200F}' | '\u{2028}'..='\u{202F}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{3000}'
                    );
                    if suspicious {
                        let ux = text_rect.left() + col_idx as f32 * indent_char_w;
                        let ur = Rect::from_min_size(Pos2::new(ux, y - editor_line_height() * 0.5 + 1.0), Vec2::new(indent_char_w.max(6.0), editor_line_height() - 2.0));
                        p.rect_filled(ur, CornerRadius::same(1), Color32::from_rgba_unmultiplied(0xd7, 0xba, 0x7d, 42));
                        p.rect_stroke(ur, CornerRadius::same(1), Stroke::new(1.0, Color32::from_rgb(0xd7, 0xba, 0x7d)), StrokeKind::Inside);
                    }
                }
                }
                // Debug inline variable values on paused line (VS Code debug.inlineValues)
                if Some(line) == debug_line && !self.debug_variables.is_empty() && self.custom_setting("debug.inlineValues", true) {
                    let inline_vals: Vec<String> = self.debug_variables.iter()
                        .filter(|(k, _)| line_str.contains(k.as_str()))
                        .take(4)
                        .map(|(k, v)| format!("{k} = {}", v.chars().take(24).collect::<String>()))
                        .collect();
                    if !inline_vals.is_empty() {
                        let end_x = text_rect.left() + (line_str.chars().count() as f32 + 2.0) * indent_char_w;
                        let label = inline_vals.join(", ");
                        let pill = Rect::from_min_size(Pos2::new(end_x, y - 8.0), Vec2::new((label.len() as f32 * 6.5 + 10.0).min(280.0), 16.0));
                        p.rect_filled(pill, CornerRadius::same(3), Color32::from_rgba_unmultiplied(0x2d, 0x3b, 0x45, 190));
                        p.text(pill.left_center() + Vec2::new(5.0, 0.0), Align2::LEFT_CENTER, label, mono(10.5), Color32::from_rgb(0x9c, 0xdc, 0xfe));
                    }
                }
            }
            let gutter_hit = Rect::from_min_size(Pos2::new(rect.left(), y - editor_line_height() * 0.5), Vec2::new(24.0, editor_line_height()));
            let gutter_response = ui.interact(gutter_hit, ui.scope_id().with(("breakpoint", line)), Sense::click());
            if gutter_response.clicked() && active_file.is_some() { toggle_breakpoint = Some(line + 1); }
            if gutter_response.secondary_clicked() {
                if let Some(path) = active_file.clone() {
                    if self.breakpoints.get(&path).is_some_and(|lines| lines.contains(&(line + 1))) {
                        self.breakpoint_condition_input = self.breakpoint_conditions.get(&path).and_then(|conditions| conditions.get(&(line + 1))).cloned().unwrap_or_default();
                        self.breakpoint_condition_edit = Some((path, line + 1));
                    }
                }
            }
            let number_hit = Rect::from_min_size(Pos2::new(rect.left() + 24.0, y - editor_line_height() * 0.5), Vec2::new(28.0, editor_line_height()));
            if ui.interact(number_hit, ui.scope_id().with(("line-number", line)), Sense::click()).clicked() { line_number_select = Some(line); }
            if active_file.as_ref().and_then(|path| self.breakpoints.get(path)).is_some_and(|lines| lines.contains(&(line + 1))) {
                let disabled = active_file.as_ref().and_then(|path| self.disabled_breakpoints.get(path)).is_some_and(|lines| lines.contains(&(line + 1)));
                let center = Pos2::new(rect.left() + 10.5, y);
                if !disabled { p.circle_filled(center, 3.7, Color32::from_rgb(0xe5, 0x14, 0x28)); }
                p.circle_stroke(center, 3.7, Stroke::new(0.8, if disabled { Color32::from_rgb(0x75, 0x76, 0x77) } else { Color32::from_rgb(0x8f, 0x24, 0x2d) }));
            }
            if active_file.as_ref().and_then(|path| self.bookmarks.get(path)).is_some_and(|lines| lines.contains(&line)) {
                let bm = Rect::from_center_size(Pos2::new(rect.left() + 18.0, y), Vec2::new(7.0, 10.0));
                p.rect_filled(bm, CornerRadius::same(1), Color32::from_rgb(0x00, 0x78, 0xd4));
            }
            if let Some(ref path) = active_file {
                if self.review_comments.contains_key(&(path.clone(), line)) {
                    let cm_r = Rect::from_center_size(Pos2::new(rect.left() + 18.0, y), Vec2::splat(13.0));
                    p.text(cm_r.center(), Align2::CENTER_CENTER, icons::COMMENT_DISCUSSION.to_string(), font(10.5), Color32::from_rgb(0x40, 0xa6, 0xff));
                    if Self::hover_response(ui, cm_r, &format!("gutter-comment-{line}")).clicked() {
                        self.comment_editor_open = Some((path.clone(), line));
                        self.comment_draft.clear();
                    }
                }
            }
            if line == cursor_line && !self.lsp_code_actions.is_empty() {
                let bulb_rect = Rect::from_center_size(Pos2::new(rect.left() + 54.0, y), Vec2::splat(17.0));
                let bulb_response = ui.interact(bulb_rect, ui.scope_id().with("code-action-lightbulb"), Sense::click());
                p.text(bulb_rect.center(), Align2::CENTER_CENTER, icons::LIGHTBULB.to_string(), font(11.5), Color32::from_rgb(0xe5, 0xba, 0x7d));
                if bulb_response.clicked() { self.code_action_open = true; }
            }
            if self.custom_setting("git.decorations.enabled", true) {
                if let Some((_, marker)) = diff_marks.iter().find(|(changed, marker)| (*marker == '-' && *changed == line) || (*marker != '-' && *changed == line + 1)) {
                    let color = match *marker {
                        '+' => Color32::from_rgb(0x4d, 0x78, 0x37),
                        '~' => Color32::from_rgb(0x2d, 0x6f, 0x9f),
                        _ => Color32::from_rgb(0x9d, 0x3b, 0x36),
                    };
                    p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 2.0, y - editor_line_height() * 0.5), Vec2::new(2.0, editor_line_height())), CornerRadius::ZERO, color);
                }
            }
            if Some(line) == debug_line {
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 24.0, y - editor_line_height() * 0.5), Vec2::new(rect.width() - 24.0, editor_line_height())), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xd7, 0xba, 0x55, 24));
                p.text(Pos2::new(rect.left() + 32.0, y), Align2::CENTER_CENTER, icons::DEBUG_STACKFRAME_ACTIVE.to_string(), font(10.5), Color32::from_rgb(0xd7, 0xba, 0x55));
            }
            if self.custom_setting("editor.guides.indentation", true) {
                let indent_cols = |index: usize| -> Option<usize> {
                    let text = editor_lines.get(index)?;
                    if text.trim().is_empty() { return None; }
                    let mut cols = 0usize;
                    for ch in text.chars() {
                        if ch == ' ' { cols += 1; } else if ch == '\t' { cols += tab_size; } else { break; }
                    }
                    Some(cols)
                };
                let mut effective = indent_cols(line);
                if effective.is_none() {
                    let before = (0..line).rev().find_map(|index| indent_cols(index));
                    let after = (line + 1..editor_lines.len().min(line + 30)).find_map(|index| indent_cols(index));
                    effective = match (before, after) { (Some(a), Some(b)) => Some(a.min(b)), (Some(a), None) => Some(a), (None, Some(b)) => Some(b), _ => None };
                }
                if let Some(cols) = effective {
                    if cols >= tab_size {
                        let tab_w = indent_char_w * tab_size as f32;
                        let guides = p.with_clip_rect(text_rect.intersect(p.clip_rect()));
                        for level in 0..cols / tab_size {
                            let x = (text_left + level as f32 * tab_w).round();
                            if x >= text_rect.right() {break;}
                            let shade = if EDITOR_BG().r()>140 {Color32::from_black_alpha(29)} else {Color32::from_white_alpha(37)};
                            guides.rect_filled(Rect::from_min_size(Pos2::new(x,y-editor_line_height()*0.5),Vec2::new(1.,editor_line_height())),0,shade);
                        }
                    }
                }
            }
            let ln_mode = self.str_setting("editor.lineNumbers", if self.line_numbers_enabled { "on" } else { "off" });
            if ln_mode != "off" {
                let display_num = if ln_mode == "relative" && line != cursor_line {
                    line.abs_diff(cursor_line)
                } else {
                    line + 1
                };
                p.text(Pos2::new(chrome.gutter.right() - 27.0, y - 1.0), Align2::RIGHT_CENTER, display_num.to_string(), editor_mono(), if active { EDITOR_FG() } else { FG_DIM() });
            }
            if active {
                let cursor_style = self.str_setting("editor.cursorStyle", "line");
                if cursor_style == "block" || cursor_style == "underline" {
                    let cx = text_rect.left() + (cursor_col as f32) * indent_char_w;
                    let cy_top = y - editor_line_height() * 0.5;
                    if cursor_style == "block" {
                        p.rect_filled(Rect::from_min_size(Pos2::new(cx, cy_top), Vec2::new(indent_char_w.max(7.0), editor_line_height())), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xae, 0xaf, 0xad, 110));
                    } else {
                        p.rect_filled(Rect::from_min_size(Pos2::new(cx, cy_top + editor_line_height() - 2.0), Vec2::new(indent_char_w.max(7.0), 2.0)), CornerRadius::ZERO, Color32::from_rgb(0xae, 0xaf, 0xad));
                    }
                }
            }
            // Render vertical column rulers from editor.rulers (e.g. "80, 120")
            let rulers_str = self.str_setting("editor.rulers", "");
            if !rulers_str.trim().is_empty() {
                for part in rulers_str.split(',') {
                    if let Ok(col) = part.trim().parse::<usize>() {
                        if col > 0 {
                            let rx = text_rect.left() + (col as f32) * indent_char_w;
                            if rx > text_rect.left() && rx < rect.right() {
                                p.line_segment([Pos2::new(rx, y - editor_line_height() * 0.5), Pos2::new(rx, y + editor_line_height() * 0.5)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)));
                            }
                        }
                    }
                }
            }
            if overlay_folding_enabled {
                if let Some(end) = folding_region_end(&editor_lines, line, &active_lsp_folds) {
                    let folded = overlay_folds.contains(&line);
                    let row_hovered = ui.input(|input| input.pointer.hover_pos()).is_some_and(|pos| pos.y >= y - editor_line_height() * 0.5 && pos.y < y + editor_line_height() * 0.5 && pos.x >= rect.left() && pos.x < text_left);
                    let fold_rect = Rect::from_center_size(Pos2::new(rect.left() + 57.0, y), Vec2::new(13.0, editor_line_height()));
                    let fold_response = ui.interact(fold_rect, ui.scope_id().with(("fold-line", line)), Sense::click());
                    if fold_response.clicked() { toggle_fold_line = Some((line, folded)); }
                    if folded || row_hovered {
                        p.text(fold_rect.center() + Vec2::new(0.0, -0.5), Align2::CENTER_CENTER, if folded { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN }.to_string(), font(9.0), FG_DIM());
                        if folded {
                            let hidden_count = end.saturating_sub(line + 1);
                            if hidden_count > 0 {
                                p.text(Pos2::new(text_left + 4.0, y), Align2::LEFT_CENTER, "⋯", mono(12.0), FG_DIM());
                            }
                        }
                    }
                }
            }
            if let Some(text) = editor_lines.get(line) {
                if let Some((al, ac, bl, bc)) = bracket_match {
                    for (bl_line, bl_col) in [(al, ac), (bl, bc)] {
                        if bl_line == line {
                            let bx = text_left + indentation::column(text, bl_col, tab_size) as f32 * indent_char_w;
                            let brect = Rect::from_min_size(Pos2::new(bx, y - editor_line_height() * 0.5 + 2.5), Vec2::new(indent_char_w, editor_line_height() - 5.0));
                            p.rect_filled(brect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x5a, 0x5d, 0x5e, 60));
                            p.rect_stroke(brect, CornerRadius::ZERO, Stroke::new(1.0, Color32::from_rgb(0x5a, 0x5d, 0x5e)), StrokeKind::Inside);
                        }
                    }
                }
                self.find.highlights(&p.with_clip_rect(text_rect),view_id,line,text,text_left,y,indent_char_w,tab_size);
                if self.custom_setting("editor.colorDecorators", true) {
                    for (column, _, color) in hex_color_spans(text) {
                        let x = text_left + column as f32 * indent_char_w - 11.0;
                        let swatch = Rect::from_center_size(Pos2::new(x, y), Vec2::new(10.0, 10.0));
                        p.rect_filled(swatch, CornerRadius::same(2), color);
                        p.rect_stroke(swatch, CornerRadius::same(2), Stroke::new(0.7, BORDER()), StrokeKind::Inside);
                        let swatch_response = ui.interact(swatch, ui.scope_id().with(("color-swatch", line, column)), Sense::click());
                        if swatch_response.clicked() { color_picker_click = Some((line, column, color, swatch.center())); }
                    }
                }
                if self.custom_setting("editor.links", true) {
                    for (start, end, _) in url_spans(text) {
                        let x = text_left + start as f32 * indent_char_w;
                        let width = (end - start) as f32 * indent_char_w;
                        let link_y = y + 7.0;
                        p.line_segment([Pos2::new(x, link_y), Pos2::new(x + width, link_y)], Stroke::new(1.0, LINK()));
                    }
                }
                if self.custom_setting("editor.guides.bracketPairs", false) {
                    let spaces = text.chars().take_while(|ch| *ch == ' ').count();
                    for indent in (tab_size..=spaces).step_by(tab_size.max(1)) {
                        let x = text_left + indent as f32 * indent_char_w;
                        p.line_segment([Pos2::new(x, y - editor_line_height() * 0.5 + 2.0), Pos2::new(x, y + editor_line_height() * 0.5 - 2.0)], Stroke::new(1.0, Color32::from_rgb(0x2a, 0x2b, 0x2c)));
                    }
                }
                if self.render_whitespace {
                    for (column, ch) in text.chars().enumerate().take(180) {
                        if ch == ' ' || ch == '\t' {
                            let x = text_left + column as f32 * indent_char_w + indent_char_w * 0.5;
                            if ch == ' ' { p.circle_filled(Pos2::new(x, y), 0.8, Color32::from_rgb(0x4b, 0x4d, 0x4e)); }
                            else { p.line_segment([Pos2::new(x - 3.0, y), Pos2::new(x + 3.0, y)], Stroke::new(1.0, Color32::from_rgb(0x4b, 0x4d, 0x4e))); }
                        }
                    }
                }
                if self.custom_setting("editor.renderControlCharacters", false) {
                    for (column, ch) in text.chars().enumerate().take(180) {
                        if ch.is_control() && ch != '\t' && ch != '\n' && ch != '\r' {
                            let x = text_left + column as f32 * indent_char_w;
                            let cr = Rect::from_min_size(Pos2::new(x, y - editor_line_height() * 0.4), Vec2::new(indent_char_w.max(7.0), editor_line_height() * 0.8));
                            p.rect_stroke(cr, CornerRadius::same(2), Stroke::new(1.0, Color32::from_rgb(0xd1, 0x86, 0x16)), StrokeKind::Inside);
                        }
                    }
                }
                if let Some(selected) = selection_highlight.as_ref().filter(|selected| selected.len() > 1) {
                    for (byte_index, _) in text.match_indices(selected) {
                        let column = text[..byte_index].chars().count();
                        let x = text_left + column as f32 * indent_char_w;
                        let occurrence_rect = Rect::from_min_size(Pos2::new(x, y - editor_line_height() * 0.5 + 2.0), Vec2::new(selected.chars().count() as f32 * indent_char_w, editor_line_height() - 4.0));
                        p.rect_filled(occurrence_rect, CornerRadius::same(2), Color32::from_rgba_unmultiplied(0x52, 0x5a, 0x66, 46));
                    }
                }
                let semantic_occurrences = active_file.as_ref()
                    .and_then(|path| self.lsp_document_highlights.get(path))
                    .map(|ranges| ranges.iter().filter(|(range_line, _, _)| *range_line == line).copied().collect::<Vec<_>>())
                    .unwrap_or_default();
                if !semantic_occurrences.is_empty() && self.custom_setting("editor.occurrencesHighlight", true) {
                    for (_, col, len) in semantic_occurrences {
                        let x = text_left + col as f32 * indent_char_w;
                        let occurrence_rect = Rect::from_min_size(Pos2::new(x, y - editor_line_height() * 0.5 + 2.0), Vec2::new(len as f32 * indent_char_w, editor_line_height() - 4.0));
                        p.rect_filled(occurrence_rect, CornerRadius::same(2), Color32::from_rgba_unmultiplied(0x62, 0x62, 0x62, 48));
                        p.rect_stroke(occurrence_rect, CornerRadius::same(2), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x82, 0x82, 0x82, 54)), StrokeKind::Inside);
                    }
                } else if focused_group && self.editor_focused && cursor_word.len() > 1 && self.custom_setting("editor.occurrencesHighlight", true) {
                    for (byte_index, _) in text.match_indices(&cursor_word) {
                        let before = text[..byte_index].chars().last();
                        let after = text[byte_index + cursor_word.len()..].chars().next();
                        let word_char = |ch: Option<char>| ch.map(|ch| ch.is_alphanumeric() || ch == '_').unwrap_or(false);
                        if word_char(before) || word_char(after) { continue; }
                        let column = text[..byte_index].chars().count();
                        let x = text_left + column as f32 * indent_char_w;
                        let occurrence_rect = Rect::from_min_size(Pos2::new(x, y - editor_line_height() * 0.5 + 2.0), Vec2::new(cursor_word.chars().count() as f32 * indent_char_w, editor_line_height() - 4.0));
                        p.rect_filled(occurrence_rect, CornerRadius::same(2), Color32::from_rgba_unmultiplied(0x62, 0x62, 0x62, 48));
                        p.rect_stroke(occurrence_rect, CornerRadius::same(2), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x82, 0x82, 0x82, 54)), StrokeKind::Inside);
                    }
                }
            }
        }

        if let Some((line, col, color, pos)) = color_picker_click {
            self.color_picker = Some((line, col, color, pos));
        }
        if let Some(url) = clicked_editor_link.clone() {
            #[cfg(windows)]
            let _ = crate::quiet_command("cmd").args(["/C", "start", "", &url]).spawn();
            #[cfg(target_os = "macos")]
            let _ = crate::quiet_command("open").arg(&url).spawn();
            #[cfg(all(unix, not(target_os = "macos")))]
            let _ = crate::quiet_command("xdg-open").arg(&url).spawn();
        }
        if first_line > 0 && self.custom_setting("editor.stickyScroll.enabled", true) {
            let target = visible_editor_lines.get(first_line).copied().unwrap_or(first_line);
            let mut sticky_lines: Vec<usize> = Vec::new();
            if let Some(path) = active_file.as_ref() {
                if let Some(symbols) = self.lsp_symbols.get(path) {
                    let mut depth_limit = usize::MAX;
                    for (line, _, _, depth) in symbols.iter().rev() {
                        if *line <= target && *depth < depth_limit {
                            let enclosed = sticky_lines.last().map(|_| true).unwrap_or(true);
                            if enclosed {
                                sticky_lines.push(*line);
                                depth_limit = *depth;
                                if *depth == 0 { break; }
                            }
                        }
                        if sticky_lines.len() >= 5 { break; }
                    }
                    sticky_lines.reverse();
                }
            }
            if sticky_lines.is_empty() {
                let indent_of = |i: usize| -> Option<usize> {
                    let line = editor_lines.get(i)?;
                    if line.trim().is_empty() { return None; }
                    Some(line.len() - line.trim_start().len())
                };
                let mut min_indent = indent_of(target).unwrap_or(0);
                if min_indent > 0 {
                    let mut i = target;
                    while i > 0 && sticky_lines.len() < 5 {
                        i -= 1;
                        if let Some(ind) = indent_of(i) {
                            if ind < min_indent {
                                sticky_lines.push(i);
                                min_indent = ind;
                                if ind == 0 { break; }
                            }
                        }
                    }
                    sticky_lines.reverse();
                }
            }
            for (pos, symbol_line) in sticky_lines.iter().enumerate() {
                let sticky_rect = Rect::from_min_size(Pos2::new(text_left, rect.top() + pos as f32 * editor_line_height()), Vec2::new(text_rect.width(), editor_line_height()));
                p.rect_filled(sticky_rect, CornerRadius::ZERO, EDITOR_BG());
                if pos + 1 == sticky_lines.len() {
                    p.line_segment([sticky_rect.left_bottom(), sticky_rect.right_bottom()], Stroke::new(1.0, BORDER()));
                }
                if let Some(text) = editor_lines.get(*symbol_line) {
                    p.text(sticky_rect.left_center() + Vec2::new(0.0, 0.5), Align2::LEFT_CENTER, text.chars().take(118).collect::<String>(), editor_mono(), EDITOR_FG());
                }
                let hit = ui.interact(sticky_rect, ui.scope_id().with(("sticky-scroll", pos)), Sense::click());
                if hit.clicked() {
                    self.editor_scroll_target = visual_line_index(*symbol_line, &hidden_editor_lines).map(|visual| visual as f32 * editor_line_height());
                }
            }
        }

        if let Some((gline, insert)) = ghost_accept {
            if let Some(tab_mut) = self.tabs.get_mut(self.active_tab) {
                let mut lines_v: Vec<String> = tab_mut.content.lines().map(|s| s.to_string()).collect();
                if let Some(l) = lines_v.get_mut(gline) {
                    l.push_str(&insert);
                    tab_mut.cursor_col += insert.chars().count();
                }
                tab_mut.content = lines_v.join("\n");
            }
        }
        if let Some((line, folded)) = toggle_fold_line {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                if folded { tab.folded_lines.remove(&line); } else { tab.folded_lines.insert(line); }
            }
        }

        if let Some(line) = line_number_select {
            self.select_line_target = Some(line);
            self.select_line_pending = true;
        }
        if let (Some(path), Some(line)) = (active_file, toggle_breakpoint) {
            self.set_breakpoint_state(path, line);
        }

        let mut show_code_actions = false;
        {
            let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
            let cursor_line = self.tabs.get(self.active_tab).map(|tab| tab.cursor_line).unwrap_or(0);
            let cursor_col_chars = self.tabs.get(self.active_tab).map(|tab| tab.cursor_col).unwrap_or(0);
            self.editor_cursor_pos = Some(Pos2::new(text_left + cursor_col_chars as f32 * char_w, rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll));
            let diagnostic_lines: HashSet<usize> = self.active_diagnostics().iter().map(|diagnostic| diagnostic.0).collect();
            if diagnostic_lines.contains(&cursor_line) {
                let y = rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll + editor_line_height() * 0.5;
                if y > rect.top() && y < rect.bottom() {
                    let bulb = Rect::from_center_size(Pos2::new(text_left - 8.0, y), Vec2::splat(15.0));
                    let response = Self::hover_response(ui, bulb, "diagnostic-lightbulb");
                    p.text(bulb.center(), Align2::CENTER_CENTER, icons::LIGHTBULB.to_string(), font(11.0), Color32::from_rgb(0xe5, 0xba, 0x7d));
                    if response.clicked() { show_code_actions = true; }
                }
            }
            for (line, col, end_line, end_col, _, severity) in self.active_diagnostics() {
                if end_line != line { continue; }
                let Some(visual_line) = visual_line_index(line, &hidden_editor_lines) else { continue; };
                let width = ((end_col.saturating_sub(col)).max(1) as f32 * char_w).max(12.0);
                let x = text_left + col as f32 * char_w;
                let y = rect.top() + (visual_line + 1) as f32 * editor_line_height() - self.editor_scroll - 4.0;
                let color = if severity == 1 { Color32::from_rgb(0xf4, 0x87, 0x71) } else { Color32::from_rgb(0xe5, 0xba, 0x7d) };
                if y > rect.top() && y < rect.bottom() {
                    let segments = (width / 4.0).ceil() as usize;
                    for segment in 0..segments {
                        let sx = x + segment as f32 * 4.0;
                        if sx + 4.0 > x + width { break; }
                        p.line_segment([Pos2::new(sx, y), Pos2::new(sx + 2.0, y + 2.0)], Stroke::new(1.2, color));
                        p.line_segment([Pos2::new(sx + 2.0, y + 2.0), Pos2::new(sx + 4.0, y)], Stroke::new(1.2, color));
                    }
                }
            }
        }
        if show_code_actions { self.request_code_actions(); }
        let scroll_past_end=self.custom_setting("editor.scrollBeyondLastLine", true);
        let end_padding=if scroll_past_end {(text_rect.height()-editor_line_height()*3.).max(0.)}else{0.};
        let scroll_target = self.editor_scroll_target.take().map(|target| {
            let max_y = (line_count as f32 * editor_line_height() + end_padding - text_rect.height()).max(0.);
            let target=if self.word_wrap {target.max(0.)}else{target.clamp(0.,max_y)};
            if self.custom_setting("editor.smoothScrolling", false) {
                let next = self.editor_scroll + (target - self.editor_scroll) * 0.32;
                if (target - next).abs() > 0.8 {
                    self.editor_scroll_target = Some(target);
                    ui.ctx().request_repaint();
                    next
                } else { target }
            } else { target }
        });
        let completion_context = self.tabs.get(self.active_tab).and_then(|tab| {
            if !focused_group || self.command_palette || self.tab_menu.is_some() || self.editor_context_menu.is_some() || self.breadcrumb_file_menu.is_some() || self.find.focus.is_some() || self.chat_focus_request || !self.editor_focused {return None;}
            if tab.welcome || tab.settings_ui || tab.keybindings_ui { return None; }
            let extension = Self::syntax_extension_for(tab);
            let cursor_byte = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
            let (prefix_start, prefix) = completion_prefix(&tab.content, cursor_byte);
            Some((extension, tab.content.clone(), cursor_byte, prefix_start, prefix, tab.cursor_line, tab.cursor_col))
        });
        let mut completion_popup: Option<(Vec<(String, &'static str)>, Pos2, usize, usize)> = None;
        let mut completion_apply: Option<(usize, usize, String)> = None;
        if self.command_palette {
            self.completion_open = false;
            self.completion_explicit = false;
        }
        if let Some((extension, content, cursor_byte, prefix_start, prefix, cursor_line, cursor_col)) = completion_context {
            let typed_identifier = ui.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Text(text) if text.chars().last().is_some_and(|ch| ch.is_alphanumeric() || ch == '_'))));
            let typed_member_access = ui.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Text(text) if text.ends_with('.'))));
            if typed_member_access {
                self.completion_open = true;
                self.completion_explicit = true;
                self.completion_selected = 0;
            } else if typed_identifier && !prefix.is_empty() && self.custom_setting("editor.quickSuggestions", true) {
                self.completion_open = true;
                self.completion_explicit = false;
            }
            let ctrl_space_pressed = ui.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Key { key: Key::Space, pressed: true, modifiers, .. } if modifiers.ctrl && !modifiers.shift && !modifiers.alt)));
            if ctrl_space_pressed {
                self.completion_open = true;
                self.completion_explicit = true;
                self.completion_selected = 0;
            }
            let mut items = completion_items(&content, &prefix, &extension, self.custom_setting("editor.suggest.showWords", true));
            for (label, kind) in self.lsp_completions.iter().rev() {
                if fuzzy_completion_match(label, &prefix) {
                    if let Some(position) = items.iter().position(|(existing, _)| existing == label) { items.remove(position); }
                    items.insert(0, (label.clone(), kind));
                }
            }
            for (label, kind) in self.extension_completion_items.iter().rev() {
                if fuzzy_completion_match(label, &prefix) {
                    if let Some(position) = items.iter().position(|(existing, _)| existing == label) { items.remove(position); }
                    items.insert(0, (label.clone(), kind));
                }
            }
            items.sort_by_key(|(label, _)| completion_rank(label, &prefix));
            items.truncate(12);
            if self.completion_open {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()).filter(|path| path_lsp_language(path).is_some()) {
                    let position = (path.clone(), cursor_line, cursor_col);
                    let already_requested = self.lsp_last_completion.as_ref().is_some_and(|(p, l, c)| (p.clone(), *l, *c) == position);
                    if !already_requested {
                        if let Some(lsp) = &mut self.lsp {
                            if let Some(id) = lsp.completion(&path, cursor_line, cursor_col) {
                                if std::env::var_os("RUST_CODE_LSP_LOG").is_some() { eprintln!("lsp completion request {id} at {cursor_line}:{cursor_col}"); }
                                self.lsp_completion_request = Some((id, path.clone(), cursor_line, cursor_col));
                                self.lsp_last_completion = Some((path, cursor_line, cursor_col));
                            }
                        }
                    }
                }
            }
            if self.completion_open {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()) {
                    let position = (path.clone(), cursor_line, cursor_col);
                    if self.extension_completion_position.as_ref() != Some(&position) {
                        let language = path_lsp_language(&path).unwrap_or("plaintext").to_string();
                        let providers: Vec<(String, u64)> = self.extension_completion_providers.iter()
                            .filter(|(_, _, languages)| languages.iter().any(|language_pattern| language_pattern == "*" || language_pattern == &language))
                            .map(|(extension, provider, _)| (extension.clone(), *provider))
                            .collect();
                        if !providers.is_empty() {
                            self.extension_completion_sequence += 1;
                            let request_id = self.extension_completion_sequence;
                            self.extension_completion_request = Some(request_id);
                            self.extension_completion_position = Some(position);
                            self.extension_completion_items.clear();
                            for (extension, provider_id) in providers {
                                self.extension_host.send_to(&extension, &serde_json::json!({
                                    "type":"completionRequest",
                                    "requestId":request_id,
                                    "providerId":provider_id,
                                    "file":path.to_string_lossy(),
                                    "language":language,
                                    "text":content,
                                    "line":cursor_line,
                                    "character":cursor_col,
                                    "offset":cursor_byte,
                                    "triggerKind":if self.completion_explicit {1} else {2}
                                }));
                            }
                        }
                    }
                }
            }
            if self.completion_open && !self.completion_explicit && (prefix.is_empty() || items.is_empty()) { self.completion_open = false; }
            if self.completion_open && !items.is_empty() {
                if self.completion_selected >= items.len() { self.completion_selected = 0; }
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.completion_open = false;
                    self.completion_explicit = false;
                } else {
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown)) {
                        self.completion_selected = (self.completion_selected + 1) % items.len();
                    }
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)) {
                        self.completion_selected = (self.completion_selected + items.len() - 1) % items.len();
                    }
                    let enter_pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
                    if enter_pressed {
                        ui.input_mut(|i| i.events.retain(|event| !matches!(event, egui::Event::Text(text) if text == "\n" || text == "\r")));
                    }
                    if enter_pressed || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab)) {
                        completion_apply = Some((prefix_start, cursor_byte, items[self.completion_selected].0.clone()));
                        self.completion_open = false;
                        self.completion_explicit = false;
                    }
                    let selected_label = items.get(self.completion_selected).map(|(label, _)| label.clone());
                    if let Some(label) = selected_label {
                        if !self.lsp_completion_docs.contains_key(&label) && !self.lsp_completion_resolved.contains(&label) && self.lsp_completion_resolve_request.is_none() {
                            if let Some(item) = self.lsp_completion_items.get(&label).cloned() {
                                if let Some(lsp) = &mut self.lsp {
                                    if let Some(id) = lsp.completion_item_resolve(item) {
                                        self.lsp_completion_resolve_request = Some((id, label));
                                    }
                                }
                            }
                        }
                    }
                    let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    let x = (text_left + cursor_col as f32 * char_w).min(rect.right() - 285.0).max(rect.left() + 8.0);
                    let y = rect.top() + (cursor_visual_line + 1) as f32 * editor_line_height() - self.editor_scroll + 3.0;
                    let max_y = rect.bottom() - (items.len() as f32 * 22.0 + 10.0);
                    completion_popup = Some((items, Pos2::new(x, y.min(max_y)), prefix_start, cursor_byte));
                }
            }
        }
        let parameter_hints_enabled = self.custom_setting("editor.parameterHints.enabled", true);
        let semantic_highlighting = self.custom_setting("editor.semanticHighlighting.enabled", true);
        let folding_enabled = self.custom_setting("editor.folding", true);
        let linked_editing_on = self.custom_setting("editor.linkedEditing", true);
        let word_wrap_col = self.num_setting("editor.wordWrapColumn", 80.0).clamp(20.0, 400.0);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let extension = Self::syntax_extension_for(tab);
            let cache = tab.syntax.clone();
            let semantic_tokens = tab.path.as_ref()
                .filter(|path| semantic_highlighting && self.lsp_versions.get(*path).is_some_and(|(_,hash)|self.lsp_semantic_requested.get(*path)==Some(hash)))
                .and_then(|path| self.lsp_semantic_tokens.get(path)).map_or(&[][..], Vec::as_slice);
            let word_wrap = self.word_wrap;
            let folded_lines = tab.folded_lines.clone();
            tab.viewport_height=text_rect.height();
            let visual_rows = if folding_enabled {
                let layout_lines: Vec<&str> = tab.content.lines().collect();
                editor_line_count(&tab.content).saturating_sub(folded_hidden_lines_with_ranges(&layout_lines, &folded_lines, &active_lsp_folds).len()).max(1)
            } else { line_count };
            let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                let syntax = cache.get(buf.as_str(), &extension, bracket_pair_colorization);
                let mut job = syntax.layout(semantic_tokens);
                if folding_enabled && !folded_lines.is_empty() {
                    let layout_lines: Vec<&str> = buf.as_str().lines().collect();
                    let mut folded_lines = folded_lines.clone();
                if !active_lsp_folds.is_empty() {
                    folded_lines.retain(|line| active_lsp_folds.iter().any(|(start, _)| start == line) || fold_region_end(&layout_lines, *line).is_some());
                }
                apply_folding_to_layout(&mut job, buf.as_str(), &layout_lines, &folded_lines, &active_lsp_folds);
                }
                indentation::apply_tab_stops(&mut job,tab_size);
                job.wrap.max_width = if word_wrap {
                    let col_w = word_wrap_col * ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    wrap_width.min(col_w.max(120.0))
                } else { f32::INFINITY };
                ui.fonts_mut(|f| f.layout_job(job))
            };
            ui.scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)), |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt(("editor-text-scroll", tab.view_id))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if let Some(offset) = scroll_target { scroll_area = scroll_area.vertical_scroll_offset(offset); }
                let content_before_edit = tab.content.clone();
                let restore_cursor_position = if tab.restore_position || (focused_group && self.editor_cursor_restore) { Some((tab.cursor_line, tab.cursor_col)) } else { None };
                let primary_before_edit = self.previous_primary_cursor;
                let scroll_output = scroll_area.show(ui, |ui| {
                        egui::TextEdit::multiline(&mut tab.content)
                            .lock_focus(true)
                            .id(ui.scope_id().with(("editor-input",tab.view_id)))
                            .interactive(!tab.read_only && !self.command_palette && !self.trust_dialog_open && !self.search.modal() && self.confirm_close.is_none() && self.layout_picker.is_none() && self.editor_context_menu.is_none() && self.tab_menu.is_none() && self.breadcrumb_file_menu.is_none() && !self.inline_chat_open && !(self.terminal_focused && self.panel_visible && self.bottom_tab == 3))
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .font(editor_mono())
                            .text_color(EDITOR_FG())
                            .desired_width(text_rect.width())
                            .desired_rows(1)
                            .min_size(Vec2::new(0.,(visual_rows as f32*editor_line_height()+end_padding).max(text_rect.height())))
                            .layouter(&mut layouter)
                            .show(ui)
                    });
                self.editor_scroll = scroll_output.state.clamped_offset().y;
                self.editor_content_height = scroll_output.content_size.y;
                if let Some(goal)=self.editor_scroll_target.as_mut() {
                    *goal=goal.min((self.editor_content_height-text_rect.height()).max(0.));
                }
                let mut output = scroll_output.inner;
                if output.response.changed() { self.last_edit_at = Some(std::time::Instant::now()); tab.preview = false; }
                if output.response.clicked() && ui.input(|i| i.modifiers.ctrl) && clicked_editor_link.is_none() { self.pending_go_definition = true; }

                if output.response.clicked() && !ui.input(|i| i.modifiers.ctrl || i.modifiers.alt) {
                    tab.extra_cursors.clear();
                    tab.extra_selections.clear();
                }
                let mut replicated_primary_shift = 0isize;
                if let Some(cursor) = output.cursor_range {
                    if output.response.changed() && !self.snippet_tabstops.is_empty() && self.snippet_tabstop_index < self.snippet_tabstops.len() {
                        let cursor_index = cursor.primary.index.0;
                        let current_index = self.snippet_tabstop_index;
                        let (old_start, old_len) = self.snippet_tabstops[current_index];
                        if cursor_index >= old_start {
                            let new_len = cursor_index - old_start;
                            let delta = new_len as isize - old_len as isize;
                            self.snippet_tabstops[current_index].1 = new_len;
                            if delta != 0 {
                                let old_end = old_start + old_len;
                                for (stop_index, (start, _)) in self.snippet_tabstops.clone().iter().enumerate() {
                                    if stop_index != current_index && *start >= old_end {
                                        self.snippet_tabstops[stop_index].0 = self.snippet_tabstops[stop_index].0.saturating_add_signed(delta);
                                    }
                                }
                            }
                        }
                    }
                    let [selection_start, selection_end] = cursor.sorted_cursors();
                    if focused_group {
                        self.editor_selection_len = selection_end.index.0.saturating_sub(selection_start.index.0);
                        self.editor_selection_start = selection_start.index.0;
                        self.editor_selection_end = selection_end.index.0;
                    }
                    let ccursor = cursor.primary;
                    let before = tab.content.chars().take(ccursor.index.0).collect::<String>();
                    tab.cursor_line = before.matches('\n').count();
                    tab.cursor_col = before.rsplit('\n').next().map(|s| s.chars().count()).unwrap_or(0);
                    let mut primary_after_edit = ccursor.index.0;
                    if output.response.clicked() && ui.input(|i| i.modifiers.alt) {
                        if primary_after_edit != self.previous_primary_cursor && !tab.extra_cursors.contains(&primary_after_edit) {
                            tab.extra_cursors.push(primary_after_edit);
                            tab.extra_cursors.sort_unstable();
                            tab.extra_cursors.dedup();
                        }
                        primary_after_edit = self.previous_primary_cursor;
                        let mut state = output.state.clone();
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(primary_after_edit))));
                        state.store(ui.ctx(), output.response.id);
                    }
                    if output.response.changed() {
                        if linked_editing_on && tab.extra_cursors.is_empty() && tab.extra_selections.is_empty() &&
                            matches!(Self::syntax_extension_for(tab).as_str(),"html"|"xml"|"svg"|"jsx"|"tsx"|"vue"|"svelte") {
                            let old_line = content_before_edit.split('\n').nth(tab.cursor_line);
                            let new_line = tab.content.split('\n').nth(tab.cursor_line);
                            if let Some((old,new)) = old_line.zip(new_line) {
                                if let Some(synced) = sync_linked_html_tag(new,old) {
                                    let start=byte_index_at(&tab.content,tab.cursor_line,0);
                                    tab.content.replace_range(start..start+new.len(),&synced);
                                }
                            }
                        }
                        tab.pairs.changed(&content_before_edit,&tab.content);
                    }
                    if output.response.changed() && (!tab.extra_cursors.is_empty() || !tab.extra_selections.is_empty()) {
                        let (diff_start, old_end, new_end) = char_diff_range(&content_before_edit, &tab.content);
                        let inserted: String = tab.content.chars().skip(diff_start).take(new_end.saturating_sub(diff_start)).collect();
                        let removed_len = old_end.saturating_sub(diff_start);
                        let primary_delta = new_end as isize - old_end as isize;
                        let backward_delete = inserted.is_empty() && primary_before_edit >= old_end;
                        let mut targets: Vec<(usize, usize, bool)> = Vec::new();
                        targets.extend(tab.extra_selections.iter().map(|(start, end)| (*start, *end, true)));
                        targets.extend(tab.extra_cursors.iter().map(|position| (*position, *position, false)));
                        targets.sort_by_key(|(start, _, _)| usize::MAX.saturating_sub(*start));
                        let mut rewritten = tab.content.clone();
                        let mut next_selections = Vec::new();
                        let mut next_cursors = Vec::new();
                        let mut primary_shift = 0isize;
                        for (mut start, mut end, had_selection) in targets {
                            let adjust = |position: usize| {
                                if position >= old_end { position.saturating_add_signed(primary_delta) } else { position }
                            };
                            start = adjust(start);
                            end = adjust(end);
                            let (edit_start, edit_end) = if had_selection || !inserted.is_empty() {
                                (start, end)
                            } else if backward_delete {
                                (start.saturating_sub(removed_len), start)
                            } else {
                                (start, start.saturating_add(removed_len))
                            };
                            let before_len = rewritten.chars().count();
                            rewritten = replace_char_range(&rewritten, edit_start.min(before_len), edit_end.min(before_len), &inserted);
                            let delta = inserted.chars().count() as isize - edit_end.saturating_sub(edit_start) as isize;
                            if edit_start < primary_after_edit { primary_shift += delta; }
                            let cursor_position = edit_start + inserted.chars().count();
                            if had_selection {
                                next_selections.push((edit_start, cursor_position));
                            } else {
                                next_cursors.push(cursor_position);
                            }
                        }
                        tab.content = rewritten;
                        tab.extra_selections = next_selections;
                        tab.extra_cursors = next_cursors;
                        if primary_shift != 0 {
                            replicated_primary_shift = primary_shift;
                            let shifted = primary_after_edit.saturating_add_signed(primary_shift);
                            let mut state = output.state.clone();
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(shifted))));
                            state.store(ui.ctx(), output.response.id);
                        }
                    } else if !output.response.changed() && primary_after_edit != self.previous_primary_cursor {
                        let (old_line, old_col) = line_col_at_char(&content_before_edit, self.previous_primary_cursor);
                        let (new_line, new_col) = line_col_at_char(&tab.content, primary_after_edit);
                        let line_delta = new_line as isize - old_line as isize;
                        let col_delta = new_col as isize - old_col as isize;
                        let move_position = |position: usize| {
                            let (line, col) = line_col_at_char(&content_before_edit, position);
                            let target_line = line.saturating_add_signed(line_delta).min(tab.content.lines().count().saturating_sub(1));
                            let target_col = col.saturating_add_signed(col_delta);
                            char_index_at_line_col(&tab.content, target_line, target_col)
                        };
                        for position in &mut tab.extra_cursors { *position = move_position(*position); }
                        for (start, end) in &mut tab.extra_selections {
                            *start = move_position(*start);
                            *end = move_position(*end);
                        }
                    }
                    self.previous_primary_cursor = primary_after_edit.saturating_add_signed(replicated_primary_shift);
                }
                let box_modifiers = ui.input(|i| i.modifiers.shift && i.modifiers.alt);
                if box_modifiers && ui.input(|i| i.pointer.primary_pressed()) {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()).filter(|pos| text_rect.contains(*pos)) {
                        let row = ((pos.y - rect.top() + self.editor_scroll) / editor_line_height()).floor().max(0.0) as usize;
                        let col = ((pos.x - rect.left() - gutter_w) / indent_char_w).round().max(0.0) as usize;
                        if let Some(line) = visible_editor_lines.get(row).copied() { self.box_select_anchor = Some((line, col)); }
                    }
                }
                if let Some(anchor) = self.box_select_anchor {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()).filter(|pos| box_modifiers) {
                        let row = ((pos.y - rect.top() + self.editor_scroll) / editor_line_height()).floor().max(0.0) as usize;
                        let col = ((pos.x - rect.left() - gutter_w) / indent_char_w).round().max(0.0) as usize;
                        if let Some(current_line) = visible_editor_lines.get(row.min(visible_editor_lines.len().saturating_sub(1))).copied() {
                            let (line_a, line_b) = if anchor.0 <= current_line { (anchor.0, current_line) } else { (current_line, anchor.0) };
                            let (col_a, col_b) = if anchor.1 <= col { (anchor.1, col) } else { (col, anchor.1) };
                            let mut ranges = Vec::new();
                            for line in line_a..=line_b {
                                if hidden_editor_lines.contains(&line) { continue; }
                                let start = char_index_at_line_col(&tab.content, line, col_a);
                                let end = char_index_at_line_col(&tab.content, line, col_b);
                                ranges.push((line, start, end));
                            }
                            if !ranges.is_empty() {
                                let primary_line = current_line;
                                let primary = ranges.iter().copied().find(|(line, _, _)| *line == primary_line).or_else(|| ranges.last().copied());
                                if let Some((_, primary_start, primary_end)) = primary {
                                    tab.extra_cursors.clear();
                                    tab.extra_selections.clear();
                                    for (line, start, end) in &ranges {
                                        if Some(*line) == Some(primary_line) { continue; }
                                        if start == end { tab.extra_cursors.push(*start); } else { tab.extra_selections.push((*start, *end)); }
                                    }
                                    let mut state = output.state.clone();
                                    state.cursor.set_char_range(Some(if primary_start == primary_end {
                                        egui::text::CCursorRange::one(egui::text::CCursor::new(primary_start))
                                    } else {
                                        egui::text::CCursorRange::two(egui::text::CCursor::new(primary_start), egui::text::CCursor::new(primary_end))
                                    }));
                                    state.store(ui.ctx(), output.response.id);
                                    self.previous_primary_cursor = primary_end;
                                }
                            }
                        }
                    }
                    if ui.input(|i| i.pointer.primary_released()) || !box_modifiers { self.box_select_anchor = None; }
                }
                if let Some((start,end))=tab.selection_request.take() {
                    (tab.cursor_line,tab.cursor_col)=line_col_at_char(&tab.content,end);
                    tab.restore_position=false;
                    if focused_group {
                        self.editor_cursor_restore=false;
                        self.editor_selection_start=start.min(end);
                        self.editor_selection_end=start.max(end);
                        self.editor_selection_len=start.abs_diff(end);
                        self.previous_primary_cursor=end;
                    }
                    let mut state=output.state.clone();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start),egui::text::CCursor::new(end))));
                    state.store(ui.ctx(),output.response.id);
                    ui.ctx().request_repaint();
                } else if let Some((restore_line, restore_col)) = restore_cursor_position {
                    let line_start: usize = tab.content.lines().take(restore_line).map(|line| line.chars().count() + 1).sum();
                    let cursor_index = line_start + restore_col;
                    let mut state = output.state.clone();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor_index))));
                    state.store(ui.ctx(), output.response.id);
                    tab.cursor_line = restore_line;
                    tab.cursor_col = restore_col;
                    self.previous_primary_cursor = cursor_index;
                    tab.restore_position=false;
                    if focused_group {self.editor_cursor_restore = false;}
                }
                if !tab.extra_cursors.is_empty() || !tab.extra_selections.is_empty() {
                    let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    let paint_cursor = |position: usize| {
                        let (line, col) = line_col_at_char(&tab.content, position);
                        if let Some(visual) = visual_line_index(line, &hidden_editor_lines) {
                            let x = text_left + col as f32 * char_w;
                            let y = rect.top() + visual as f32 * editor_line_height() - self.editor_scroll;
                            if y >= rect.top() - editor_line_height() && y <= rect.bottom() {
                                p.line_segment([Pos2::new(x, y + 2.0), Pos2::new(x, y + editor_line_height() - 2.0)], Stroke::new(1.2, EDITOR_FG()));
                            }
                        }
                    };
                    for position in &tab.extra_cursors { paint_cursor(*position); }
                    for (start, end) in tab.extra_selections.clone() {
                        let (start_line, start_col) = line_col_at_char(&tab.content, start);
                        let (end_line, end_col) = line_col_at_char(&tab.content, end);
                        for line in start_line..=end_line.max(start_line) {
                            let line_len = tab.content.lines().nth(line).map(|line| line.chars().count()).unwrap_or(0);
                            let from = if line == start_line { start_col } else { 0 };
                            let to = if line == end_line { end_col } else { line_len };
                            if to <= from { continue; }
                            if let Some(visual) = visual_line_index(line, &hidden_editor_lines) {
                                let x = text_left + from as f32 * char_w;
                                let y = rect.top() + visual as f32 * editor_line_height() - self.editor_scroll + 2.0;
                                p.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new((to - from) as f32 * char_w, editor_line_height() - 4.0)), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x39, 0x94, 0xbc, 58));
                            }
                        }
                        paint_cursor(end);
                    }
                }
                for (hint_line, hint_col, hint_text) in visible_inlay_hints.iter().take(if self.inlay_hints_enabled { 80 } else { 0 }) {
                    let Some(visual_hint_line) = visual_line_index(*hint_line, &hidden_editor_lines) else { continue; };
                    let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    let x = text_left + *hint_col as f32 * char_w + 2.0;
                    if x + char_w > rect.right() - 107.0 { continue; }
                    let y = rect.top() + visual_hint_line as f32 * editor_line_height() - self.editor_scroll + editor_line_height() * 0.5;
                    if y > rect.top() && y < rect.bottom() {
                        p.text(Pos2::new(x, y), Align2::LEFT_CENTER, hint_text, font(10.5), Color32::from_rgb(0x8a, 0x8e, 0x91));
                    }
                }
                if self.debug_stopped && !self.debug_variables.is_empty() {
                    let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    let first_visible = first_line;
                    let last_visible = (first_line + (rect.height() / editor_line_height()) as usize + 3).min(tab.content.lines().count());
                    let mut lines_with_values = HashSet::new();
                    for (line_index, text) in tab.content.lines().enumerate().take(last_visible).skip(first_visible) {
                        if hidden_editor_lines.contains(&line_index) || lines_with_values.contains(&line_index) { continue; }
                        let mut best: Option<(usize, usize, &str)> = None;
                        for (name, value) in &self.debug_variables {
                            if name.len() < 2 { continue; }
                            for (start, _) in text.match_indices(name) {
                                let before = text[..start].chars().last().is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
                                let after_index = start + name.len();
                                let after = text[after_index..].chars().next().is_none_or(|ch| !ch.is_alphanumeric() && ch != '_');
                                if before && after && best.is_none_or(|(best_start, _, _)| start < best_start) {
                                    best = Some((start, after_index, value));
                                }
                            }
                        }
                        if let Some((_, end, value)) = best {
                            let Some(visual_line) = visual_line_index(line_index, &hidden_editor_lines) else { continue; };
                            let x = text_left + end as f32 * char_w + 13.0;
                            let y = rect.top() + visual_line as f32 * editor_line_height() - self.editor_scroll + editor_line_height() * 0.5;
                            if x < rect.right() - 100.0 && y > rect.top() && y < rect.bottom() {
                                p.text(Pos2::new(x, y), Align2::LEFT_CENTER, format!(" = {}", value.chars().take(28).collect::<String>()), mono(10.5), Color32::from_rgb(0x7f, 0x87, 0x8e));
                                lines_with_values.insert(line_index);
                            }
                        }
                    }
                }
                if completion_popup.is_none() && parameter_hints_enabled && output.response.has_focus() && rect.width()>110. {
                    if let Some(doc)=&code {
                        if let Some((callee,active_arg))=doc.call_at(tab.cursor_line,tab.cursor_col) {
                            let mut display = completion_documentation(callee).map(|(signature, documentation)| (signature.to_string(), format!("argument {active_arg} — {documentation}")));
                            if tab.path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
                                if let Some(path) = tab.path.clone() {
                                    let key = (path, tab.cursor_line, tab.cursor_col);
                                    if let Some((cached_path, cached_line, cached_col, signature, info)) = &self.lsp_signature_text {
                                        if (cached_path.clone(), *cached_line, *cached_col) == key {
                                            display = Some((signature.clone(), info.clone()));
                                        }
                                    }
                                    if self.lsp_signature_last.as_ref().is_none_or(|last| *last != key) {
                                        if parameter_hints_enabled {
                                            self.pending_lsp_signature = Some(key);
                                        }
                                    }
                                }
                            }
                            if let Some((signature, documentation)) = display {
                                let ext = Self::syntax_extension_for(&tab);
                                let width = 440.0_f32.min(rect.width() - 32.0);
                                let sig_job = highlight_job(&signature.chars().take(90).collect::<String>(), &ext);
                                let sig_galley = ui.fonts_mut(|f| f.layout_job(sig_job));
                                let doc_galley = if documentation.trim().is_empty() {
                                    None
                                } else {
                                    Some(ui.fonts_mut(|f| f.layout(documentation.clone(), font(11.0), FG_DIM(), width - 22.0)))
                                };
                                let sig_h = sig_galley.size().y.max(18.0) + 12.0;
                                let doc_h = doc_galley.as_ref().map(|g| g.size().y + 12.0).unwrap_or(0.0);
                                let height = (sig_h + doc_h).min(180.0);
                                let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                                let x = (text_left + tab.cursor_col as f32 * char_w - 24.0).clamp(rect.left() + 8.0, rect.right() - width - 8.0);
                                let y = (rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll - height - 4.0).max(rect.top() + 4.0);
                                let tip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
                                p.rect_filled(tip.translate(Vec2::new(0.0, 3.0)), CornerRadius::same(4), Color32::from_black_alpha(95));
                                p.rect_filled(tip, CornerRadius::same(4), PANEL_ALT());
                                p.rect_stroke(tip, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                                let tp = ui.painter().with_clip_rect(tip.shrink(2.0));
                                tp.galley(tip.left_top() + Vec2::new(10.0, 6.0), sig_galley, EDITOR_FG());
                                if let Some(dg) = doc_galley {
                                    let div_y = tip.top() + sig_h;
                                    tp.line_segment([Pos2::new(tip.left() + 1.0, div_y), Pos2::new(tip.right() - 1.0, div_y)], Stroke::new(1.0, BORDER()));
                                    tp.galley(Pos2::new(tip.left() + 10.0, div_y + 6.0), dg, FG_DIM());
                                }
                            }
                        }
                    }
                }
                if completion_popup.is_none() {
                    let keyboard_hover_pos = self.keyboard_hover_until.filter(|until| until.elapsed() < std::time::Duration::from_secs(4)).map(|_| {
                        let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                        Pos2::new(
                            text_left + tab.cursor_col as f32 * char_w,
                            rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll + editor_line_height() * 0.5,
                        )
                    });
                    if keyboard_hover_pos.is_none() { self.keyboard_hover_until = None; }
                    if let Some(hover_pos) = output.response.hover_pos().or_else(|| ui.ctx().input(|input| input.pointer.hover_pos()).filter(|pos| rect.contains(*pos))).or(keyboard_hover_pos) {
                        let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                        let hover_visual_line = ((hover_pos.y - rect.top() + self.editor_scroll) / editor_line_height()).floor().max(0.0) as usize;
                        let hover_line = visible_editor_lines.get(hover_visual_line).copied().unwrap_or(hover_visual_line);
                        let hover_col = ((hover_pos.x - rect.left() - gutter_w) / char_w).floor().max(0.0) as usize;
                        if let Some((word_start, word_end, word)) = word_span_at(&tab.content, hover_line, hover_col) {
                            if ui.input(|i| i.modifiers.ctrl) && !word.is_empty() && tab.path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
                                let char_w2 = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                                let x1 = text_left + word_start as f32 * char_w2;
                                let x2 = text_left + word_end as f32 * char_w2;
                                let underline_y = rect.top() + hover_visual_line as f32 * editor_line_height() - self.editor_scroll + editor_line_height() - 5.0;
                                if underline_y > rect.top() && underline_y < rect.bottom() && x2 < rect.right() - 107.0 {
                                    p.line_segment([Pos2::new(x1, underline_y), Pos2::new(x2, underline_y)], Stroke::new(1.0, Color32::from_rgb(0x4e, 0x94, 0xce)));
                                }
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                if ui.input(|i| i.pointer.primary_clicked()) {
                                    tab.cursor_line = hover_line;
                                    tab.cursor_col = word_start + 1;
                                    self.pending_go_definition = true;
                                }
                            }
                            let mut hover_lines = None;
                            if self.debug_active && self.debug_stopped {
                                if let Some(value) = self.debug_hover_values.get(&word) {
                                    hover_lines = Some(vec![format!("{word}: {value}")]);
                                } else if !self.debug_hover_requests.values().any(|expression| expression == &word) {
                                    if let Some(client) = &mut self.debug_client {
                                        let token = client.evaluate(&word);
                                        self.debug_hover_requests.insert(token, word.clone());
                                    }
                                }
                            }
                            if tab.path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
                                if let Some(path) = tab.path.clone() {
                                    let key = (path, hover_line, word_start + 1);
                                    if let Some((cached_path, cached_line, cached_col, text)) = &self.lsp_hover_text {
                                        if (cached_path.clone(), *cached_line, *cached_col) == key {
                                            hover_lines = Some(text.lines().map(str::to_string).collect::<Vec<_>>());
                                        }
                                    }
                                    if hover_lines.is_none() && self.lsp_hover_last.as_ref().is_none_or(|last| *last != key) {
                                        if std::env::var_os("RUST_CODE_LSP_LOG").is_some() { eprintln!("hover detect {hover_line}:{hover_col} word {word} key {}:{}", key.1, key.2); }
                                        self.pending_lsp_hover = Some(key);
                                    }
                                }
                            }
                            if hover_lines.is_none() {
                                if let Some(path) = tab.path.clone() {
                                    let key = (path.clone(), hover_line, word_start + 1);
                                    if let Some((cached_path, cached_line, cached_col, text)) = &self.extension_hover_text {
                                        if (cached_path.clone(), *cached_line, *cached_col) == key {
                                            hover_lines = Some(text.lines().map(str::to_string).collect::<Vec<_>>());
                                        }
                                    }
                                    if hover_lines.is_none() && self.extension_hover_position.as_ref() != Some(&key) {
                                        let language = path_lsp_language(&path).unwrap_or("plaintext").to_string();
                                        let providers: Vec<(String, u64)> = self.extension_hover_providers.iter()
                                            .filter(|(_, _, languages)| languages.iter().any(|language_pattern| language_pattern == "*" || language_pattern == &language))
                                            .map(|(extension, provider, _)| (extension.clone(), *provider))
                                            .collect();
                                        if !providers.is_empty() {
                                            self.extension_completion_sequence += 1;
                                            let request_id = self.extension_completion_sequence;
                                            self.extension_hover_request = Some(request_id);
                                            self.extension_hover_position = Some(key);
                                            for (extension, provider_id) in providers {
                                                self.extension_host.send_to(&extension, &serde_json::json!({
                                                    "type":"hoverRequest",
                                                    "requestId":request_id,
                                                    "providerId":provider_id,
                                                    "file":path.to_string_lossy(),
                                                    "language":language,
                                                    "text":tab.content,
                                                    "line":hover_line,
                                                    "character":word_start + 1
                                                }));
                                            }
                                        }
                                    }
                                }
                            }
                            if hover_lines.is_none() {
                                if let Some((signature, documentation)) = completion_documentation(&word) {
                                    hover_lines = Some(vec![signature.to_string(), documentation.to_string()]);
                                }
                            }
                            let hover_key = (hover_line, word_start);
                            let keyboard_hover = keyboard_hover_pos.is_some();
                            if !keyboard_hover {
                                match &self.hover_stable_since {
                                    Some((key, at)) if *key == hover_key && at.elapsed().as_millis() >= 300 => {}
                                    Some((key, _)) if *key == hover_key => {
                                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
                                        hover_lines = None;
                                    }
                                    _ => {
                                        self.hover_stable_since = Some((hover_key, std::time::Instant::now()));
                                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(320));
                                        hover_lines = None;
                                    }
                                }
                            }
                            if let Some(lines) = hover_lines {
                                if std::env::var_os("RUST_CODE_LSP_LOG").is_some() { eprintln!("hover render {} lines at {hover_pos:?}", lines.len()); }
                                let ext = Self::syntax_extension_for(&tab);
                                let width = 440.0_f32.min((rect.width() - 32.0).max(260.0));
                                let sig_text = lines.first().cloned().unwrap_or_default();
                                let doc_text = if lines.len() > 1 { lines[1..].iter().take(8).cloned().collect::<Vec<_>>().join("\n") } else { String::new() };
                                let sig_job = highlight_job(&sig_text.chars().take(90).collect::<String>(), &ext);
                                let sig_galley = ui.fonts_mut(|f| f.layout_job(sig_job));
                                let doc_galley = if doc_text.trim().is_empty() {
                                    None
                                } else {
                                    Some(ui.fonts_mut(|f| f.layout(doc_text, font(11.0), FG_DIM(), width - 22.0)))
                                };
                                let sig_h = sig_galley.size().y.max(18.0) + 12.0;
                                let doc_h = doc_galley.as_ref().map(|g| g.size().y + 12.0).unwrap_or(0.0);
                                let height = (sig_h + doc_h).clamp(32.0, 220.0);
                                let x = (hover_pos.x + 9.0).clamp(rect.left() + 8.0, (rect.right() - width - 8.0).max(rect.left() + 8.0));
                                let y = if hover_pos.y - height - 10.0 >= rect.top() + 4.0 {
                                    hover_pos.y - height - 10.0
                                } else {
                                    (hover_pos.y + 16.0).min(rect.bottom() - height - 8.0)
                                };
                                let tip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
                                p.rect_filled(tip.translate(Vec2::new(0.0, 3.0)), CornerRadius::same(4), Color32::from_black_alpha(95));
                                p.rect_filled(tip, CornerRadius::same(4), PANEL_ALT());
                                p.rect_stroke(tip, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                                let tp = ui.painter().with_clip_rect(tip.shrink(2.0));
                                tp.galley(tip.left_top() + Vec2::new(10.0, 6.0), sig_galley, EDITOR_FG());
                                if let Some(dg) = doc_galley {
                                    let div_y = tip.top() + sig_h;
                                    tp.line_segment([Pos2::new(tip.left() + 1.0, div_y), Pos2::new(tip.right() - 1.0, div_y)], Stroke::new(1.0, BORDER()));
                                    tp.galley(Pos2::new(tip.left() + 10.0, div_y + 6.0), dg, FG_DIM());
                                }
                            }
                        }
                    }
                }
                if let Some((items, pos, popup_prefix_start, popup_cursor_byte)) = &completion_popup {
                    let width = 360.0_f32.min((rect.width() - 40.0).max(240.0));
                    let height = items.len() as f32 * 22.0 + 6.0;
                    let popup_x = pos.x.min(rect.right() - width - 16.0).max(rect.left() + 8.0);
                    let popup = Rect::from_min_size(Pos2::new(popup_x, pos.y), Vec2::new(width, height));
                    p.rect_filled(popup.expand(1.5).translate(Vec2::new(0.0, 2.0)), CornerRadius::same(5), Color32::from_black_alpha(75));
                    p.rect_filled(popup, CornerRadius::same(4), PANEL_ALT());
                    p.rect_stroke(popup, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                    for (index, (item, kind)) in items.iter().enumerate() {
                        let row = Rect::from_min_size(Pos2::new(popup.left() + 2.0, popup.top() + 3.0 + index as f32 * 22.0), Vec2::new(width - 4.0, 22.0));
                        let selected = index == self.completion_selected;
                        if selected { p.rect_filled(row, CornerRadius::same(2), Color32::from_rgb(0x04, 0x39, 0x5e)); }
                        let response = Self::hover_response(ui, row, &format!("completion-{index}"));
                        if response.hovered() && !selected { p.rect_filled(row, CornerRadius::same(2), Color32::from_white_alpha(8)); }
                        let color = match *kind {
                            "keyword" => Color32::from_rgb(0xc5, 0x86, 0xc0),
                            "method" | "function" | "constructor" => Color32::from_rgb(0xbb, 0x88, 0xc3),
                            "class" | "interface" | "struct" | "type-parameter" => Color32::from_rgb(0x4e, 0x94, 0xce),
                            "enum" | "enum-member" => Color32::from_rgb(0xd7, 0x9b, 0x6c),
                            "constant" => Color32::from_rgb(0x4f, 0xc1, 0xb0),
                            "value" | "variable" | "field" | "property" => Color32::from_rgb(0x9c, 0xdc, 0xfe),
                            "snippet" => Color32::from_rgb(0xd4, 0xd4, 0xd4),
                            _ => Color32::from_rgb(0x9c, 0xdc, 0xfe),
                        };
                        let glyph = match *kind {
                            "keyword" => icons::SYMBOL_KEYWORD,
                            "method" | "function" | "constructor" => icons::SYMBOL_METHOD,
                            "value" | "variable" => icons::SYMBOL_VARIABLE,
                            "class" => icons::SYMBOL_CLASS,
                            "interface" => icons::SYMBOL_INTERFACE,
                            "field" => icons::SYMBOL_FIELD,
                            "property" => icons::SYMBOL_PROPERTY,
                            "enum" => icons::SYMBOL_ENUM,
                            "enum-member" => icons::SYMBOL_ENUM_MEMBER,
                            "constant" => icons::SYMBOL_CONSTANT,
                            "struct" => icons::SYMBOL_STRUCT,
                            "module" => icons::SYMBOL_MODULE,
                            _ => icons::SYMBOL_SNIPPET,
                        };
                        p.text(row.left_center() + Vec2::new(12.0, 0.0), Align2::CENTER_CENTER, glyph.to_string(), font(13.0), color);
                        p.text(row.left_center() + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, item, mono(11.5), if selected { Color32::WHITE } else { EDITOR_FG() });
                        let detail_text = self.lsp_completion_details.get(item).cloned().unwrap_or_default();
                        let detail_text = if detail_text.len() > 30 { format!("{}…", detail_text.chars().take(29).collect::<String>()) } else { detail_text };
                        p.text(row.right_center() + Vec2::new(-9.0, 0.0), Align2::RIGHT_CENTER, detail_text, font(10.0), if selected { Color32::from_white_alpha(200) } else { FG_DIM() });
                        if response.clicked() {
                            completion_apply = Some((*popup_prefix_start, *popup_cursor_byte, item.clone()));
                            self.completion_open = false;
                            self.completion_explicit = false;
                        }
                    }
                    if let Some((item, _)) = items.get(self.completion_selected) {
                        let documentation = self.lsp_completion_docs.get(item).cloned()
                            .or_else(|| completion_documentation(item).map(|(signature, documentation)| format!("{signature}\n{documentation}")));
                        if let Some(documentation) = documentation.filter(|text| !text.is_empty()) {
                            let lines: Vec<String> = documentation.lines().map(str::to_string).collect();
                            let doc_width = 300.0;
                            let doc_height = 20.0 + lines.len().min(8) as f32 * 16.0;
                            let doc_x = if popup.right() + 4.0 + doc_width <= rect.right() - 8.0 {
                                Some(popup.right() + 4.0)
                            } else if popup.left() - 4.0 - doc_width >= rect.left() + 8.0 {
                                Some(popup.left() - 4.0 - doc_width)
                            } else {
                                None
                            };
                            if let Some(doc_x) = doc_x {
                                let doc_rect = Rect::from_min_size(Pos2::new(doc_x, popup.top()), Vec2::new(doc_width, doc_height));
                                p.rect_filled(doc_rect.expand(1.5).translate(Vec2::new(0.0, 2.0)), CornerRadius::same(5), Color32::from_black_alpha(75));
                                p.rect_filled(doc_rect, CornerRadius::same(4), PANEL_ALT());
                                p.rect_stroke(doc_rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                                for (line_index, line) in lines.iter().take(8).enumerate() {
                                    p.text(doc_rect.left_top() + Vec2::new(10.0, 13.0 + line_index as f32 * 16.0), Align2::LEFT_CENTER, line.chars().take(52).collect::<String>(), if line_index == 0 { mono(10.5) } else { font(10.0) }, if line_index == 0 { EDITOR_FG() } else { FG_DIM() });
                                }
                            }
                        }
                    }
                }
                if self.select_all_pending {
                    let len = tab.content.chars().count();
                    let range = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(len));
                    let mut state = output.state.clone();
                    state.cursor.set_char_range(Some(range));
                    state.store(ui.ctx(), output.response.id);
                    self.select_all_pending = false;
                }
                if focused_group && self.editor_focus_request {
                    output.response.request_focus();
                    self.editor_focus_request = false;
                }
                if focused_group { self.editor_focused = output.response.has_focus(); }
                if self.smart_home_pending {
                    let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                    let mut state = output.state.clone();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(line_start + self.smart_home_target))));
                    state.store(ui.ctx(), output.response.id);
                    tab.cursor_col = self.smart_home_target;
                    self.smart_home_pending = false;
                }
                if self.select_next_occurrence_pending {
                    if self.editor_selection_len > 0 {
                        let byte_at = |chars: usize| tab.content.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(tab.content.len());
                        let start_byte = byte_at(self.editor_selection_start);
                        let end_byte = byte_at(self.editor_selection_end);
                        if start_byte < end_byte && end_byte <= tab.content.len() {
                            let needle = &tab.content[start_byte..end_byte];
                            let len_chars = needle.chars().count();
                            let used: Vec<usize> = tab.extra_selections.iter().map(|(start, _)| *start).chain(std::iter::once(self.editor_selection_start)).collect();
                            let matches: Vec<usize> = tab.content.match_indices(needle).map(|(byte, _)| byte).collect();
                            let found = matches.iter().copied().find(|byte| *byte > start_byte && !used.contains(&tab.content[..*byte].chars().count()))
                                .or_else(|| matches.iter().copied().find(|byte| !used.contains(&tab.content[..*byte].chars().count())));
                            if let Some(found_byte) = found {
                                let start_char = tab.content[..found_byte].chars().count();
                                if start_char != self.editor_selection_start {
                                    let current = (self.editor_selection_start, self.editor_selection_end);
                                    if !tab.extra_selections.contains(&current) { tab.extra_selections.push(current); }
                                }
                                let mut state = output.state.clone();
                                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start_char), egui::text::CCursor::new(start_char + len_chars))));
                                state.store(ui.ctx(), output.response.id);
                                self.previous_primary_cursor = start_char + len_chars;
                            }
                        }
                    }
                    self.select_next_occurrence_pending = false;
                }
                if self.select_all_occurrences_pending {
                    if self.editor_selection_len > 0 {
                        let byte_at = |chars: usize| tab.content.char_indices().nth(chars).map(|(index, _)| index).unwrap_or(tab.content.len());
                        let start_byte = byte_at(self.editor_selection_start);
                        let end_byte = byte_at(self.editor_selection_end);
                        if start_byte < end_byte && end_byte <= tab.content.len() {
                            let needle = tab.content[start_byte..end_byte].to_string();
                            let mut ranges = Vec::new();
                            for (byte, _) in tab.content.match_indices(&needle) {
                                let start = tab.content[..byte].chars().count();
                                ranges.push((start, start + needle.chars().count()));
                            }
                            if ranges.len() > 1 {
                                let primary = ranges.pop().unwrap();
                                tab.extra_selections = ranges;
                                let mut state = output.state.clone();
                                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(primary.0), egui::text::CCursor::new(primary.1))));
                                state.store(ui.ctx(), output.response.id);
                                self.previous_primary_cursor = primary.1;
                            }
                        }
                    }
                    self.select_all_occurrences_pending = false;
                }
                if self.snippet_advance_pending {
                    if !self.snippet_tabstops.is_empty() {
                        self.snippet_tabstop_index += 1;
                        if self.snippet_tabstop_index >= self.snippet_tabstops.len() {
                            self.snippet_tabstops.clear();
                            self.snippet_tabstop_index = 0;
                        } else if let Some((start_char, len)) = self.snippet_tabstops.get(self.snippet_tabstop_index).copied() {
                            let mut state = output.state.clone();
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start_char), egui::text::CCursor::new(start_char + len))));
                            state.store(ui.ctx(), output.response.id);
                        }
                    }
                    self.snippet_advance_pending = false;
                }
                let mut waiting_for_selection_ranges = false;
                if self.expand_selection_pending || self.shrink_selection_pending {
                    if let Some(path) = tab.path.clone().filter(|path| path_lsp_language(path).is_some()) {
                        if self.lsp_selection_request.as_ref().is_some_and(|(_, request_path, _)| *request_path == path) {
                            waiting_for_selection_ranges = true;
                        } else if self.lsp_selection_ranges.is_empty() {
                            let expand = self.expand_selection_pending;
                            if let Some(lsp) = &mut self.lsp {
                                if let Some(id) = lsp.selection_ranges(&path, tab.cursor_line, tab.cursor_col) {
                                    self.lsp_selection_request = Some((id, path, expand));
                                    waiting_for_selection_ranges = true;
                                }
                            }
                        }
                    }
                }
                if let Some(expand) = self.lsp_selection_apply.take() {
                    if !self.lsp_selection_ranges.is_empty() {
                        let current_start = self.editor_selection_start;
                        let current_end = self.editor_selection_end;
                        let current_len = current_end.saturating_sub(current_start);
                        let selected = if expand {
                            self.lsp_selection_ranges.iter().copied().find(|(start, end)| {
                                end.saturating_sub(*start) > current_len && *start <= current_start && *end >= current_end
                            }).or_else(|| self.lsp_selection_ranges.last().copied())
                        } else {
                            self.lsp_selection_ranges.iter().copied().rev().find(|(start, end)| {
                                end.saturating_sub(*start) < current_len && *start >= current_start && *end <= current_end
                            }).or_else(|| self.lsp_selection_ranges.first().copied())
                        };
                        if let Some((start, end)) = selected.filter(|(start, end)| end > start) {
                            let mut state = output.state.clone();
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start), egui::text::CCursor::new(end))));
                            state.store(ui.ctx(), output.response.id);
                            self.expand_selection_pending = false;
                            self.shrink_selection_pending = false;
                        }
                        self.lsp_selection_ranges.clear();
                    }
                }
                if (self.expand_selection_pending || self.shrink_selection_pending) && !waiting_for_selection_ranges {
                    let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                    let line_len = tab.content.lines().nth(tab.cursor_line).map(|line| line.chars().count()).unwrap_or(0);
                    let total_len = tab.content.chars().count();
                    let selection_len = self.editor_selection_len;
                    let range = if self.expand_selection_pending {
                        if selection_len == 0 {
                            word_span_at(&tab.content, tab.cursor_line, tab.cursor_col).map(|(start, end, _)| (line_start + start, line_start + end))
                        } else if selection_len < line_len {
                            Some((line_start, line_start + line_len))
                        } else {
                            Some((0, total_len))
                        }
                    } else if selection_len >= total_len {
                        Some((line_start, line_start + line_len))
                    } else if selection_len > 0 {
                        word_span_at(&tab.content, tab.cursor_line, tab.cursor_col).map(|(start, end, _)| (line_start + start, line_start + end))
                    } else { None };
                    if let Some((start, end)) = range.filter(|(start, end)| end > start) {
                        let mut state = output.state.clone();
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start), egui::text::CCursor::new(end))));
                        state.store(ui.ctx(), output.response.id);
                    }
                    self.expand_selection_pending = false;
                    self.shrink_selection_pending = false;
                }
                if self.select_line_pending {
                    let line_count = tab.content.lines().count();
                    let target_line = self.select_line_target.take().unwrap_or(tab.cursor_line);
                    if target_line < line_count {
                        tab.cursor_line = target_line;
                        tab.cursor_col = 0;
                        let line_start: usize = tab.content.lines().take(target_line).map(|line| line.chars().count() + 1).sum();
                        let line_len = tab.content.lines().nth(target_line).map(|line| line.chars().count() + 1).unwrap_or(0);
                        let range = egui::text::CCursorRange::two(egui::text::CCursor::new(line_start), egui::text::CCursor::new(line_start + line_len));
                        let mut state = output.state.clone();
                        state.cursor.set_char_range(Some(range));
                        state.store(ui.ctx(), output.response.id);
                    }
                    self.select_line_pending = false;
                }
                if self.select_word_pending {
                    if let Some((start_col, end_col, _)) = word_span_at(&tab.content, tab.cursor_line, tab.cursor_col) {
                        let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                        let range = egui::text::CCursorRange::two(egui::text::CCursor::new(line_start + start_col), egui::text::CCursor::new(line_start + end_col));
                        let mut state = output.state.clone();
                        state.cursor.set_char_range(Some(range));
                        state.store(ui.ctx(), output.response.id);
                    }
                    self.select_word_pending = false;
                }
                if let Some((start, end, item)) = completion_apply {
                    let additional_edits = self.lsp_completion_additional_edits.get(&item).cloned().unwrap_or_default();
                    let lsp_range = self.lsp_completion_ranges.get(&item).copied();
                    let raw_item = self.lsp_completion_edits.get(&item).cloned().unwrap_or(item);
                    let (item, snippet_cursor, snippet_stops) = expand_lsp_snippet(&raw_item);
                    let (start, end) = lsp_range.map(|(sl, sc, el, ec)| (byte_index_at(&tab.content, sl, sc), byte_index_at(&tab.content, el, ec))).unwrap_or((start, end));
                    if start <= end && end <= tab.content.len() {
                        tab.content.replace_range(start..end, &item);
                        let mut positioned_edits = additional_edits.into_iter().map(|(sl, sc, el, ec, text)| {
                            (byte_index_at(&tab.content, sl, sc), byte_index_at(&tab.content, el, ec), text)
                        }).collect::<Vec<_>>();
                        positioned_edits.sort_by_key(|(start, _, _)| usize::MAX.saturating_sub(*start));
                        let mut cursor_shift = 0isize;
                        for (edit_start, edit_end, text) in positioned_edits {
                            if edit_start <= edit_end && edit_end <= tab.content.len() {
                                if edit_start <= start { cursor_shift += text.len() as isize - (edit_end - edit_start) as isize; }
                                tab.content.replace_range(edit_start..edit_end, &text);
                            }
                        }
                        let new_byte = (start + snippet_cursor.unwrap_or(item.len())).saturating_add_signed(cursor_shift).min(tab.content.len());
                        let new_char = tab.content[..new_byte].chars().count();
                        let before = &tab.content[..new_byte];
                        tab.cursor_line = before.matches('\n').count();
                        tab.cursor_col = before.rsplit('\n').next().map(|s| s.chars().count()).unwrap_or(0);
                        self.snippet_tabstops = snippet_stops.iter().filter_map(|(_, byte_start, byte_len)| {
                            let global_byte = (start + byte_start).saturating_add_signed(cursor_shift).min(tab.content.len());
                            let end_byte = (byte_start + byte_len).min(item.len());
                            if *byte_start <= end_byte && item.is_char_boundary(*byte_start) && item.is_char_boundary(end_byte) {
                                let start_char = tab.content[..global_byte].chars().count();
                                Some((start_char, item[*byte_start..end_byte].chars().count()))
                            } else { None }
                        }).collect();
                        self.snippet_tabstop_index = 0;
                        output.state.cursor.set_char_range(if let Some((start_char, len)) = self.snippet_tabstops.first().copied() {
                            Some(egui::text::CCursorRange::two(egui::text::CCursor::new(start_char), egui::text::CCursor::new(start_char + len)))
                        } else {
                            Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_char)))
                        });
                        output.state.store(ui.ctx(), output.response.id);
                    }
                }
            });
        }
        if let Some((path, line, col)) = self.pending_lsp_signature.take() {
            if self.lsp_signature_last.as_ref().is_none_or(|last| *last != (path.clone(), line, col)) {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.signature_help(&path, line, col) {
                        self.lsp_signature_request = Some((id, path.clone(), line, col));
                        self.lsp_signature_last = Some((path, line, col));
                    }
                }
            }
        }
        if let Some((path, line, col)) = self.pending_lsp_hover.take() {
            if self.lsp_hover_last.as_ref().is_none_or(|last| *last != (path.clone(), line, col)) {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.hover(&path, line, col) {
                        if std::env::var_os("RUST_CODE_LSP_LOG").is_some() { eprintln!("lsp hover request {id} at {line}:{col}"); }
                        self.lsp_hover_request = Some((id, path.clone(), line, col));
                        self.lsp_hover_last = Some((path, line, col));
                    }
                }
            }
        }
        if self.pending_go_definition {
            self.pending_go_definition = false;
            self.go_to_definition();
        }
        let conflict_resolution = self.tabs.get(self.active_tab).and_then(|tab| {
            let blocks = conflict_blocks(&tab.content);
            if blocks.is_empty() { return None; }
            let block = blocks.iter().copied().find(|(start, _, end)| tab.cursor_line >= *start && tab.cursor_line <= *end).unwrap_or(blocks[0]);
            Some((blocks.len(), block))
        });
        if let Some((count, block)) = conflict_resolution {
            let bar_w = 385.0;
            let bar_h = 24.0;
            let bar_rect = Rect::from_min_size(Pos2::new(rect.right() - bar_w - 18.0, rect.top() + 6.0), Vec2::new(bar_w, bar_h));
            p.rect_filled(bar_rect, CornerRadius::same(4), PANEL_ALT());
            p.rect_stroke(bar_rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), egui::StrokeKind::Inside);
            let mut mode = None;
            ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(format!("{count} conflict{}", if count == 1 { "" } else { "s" })).size(11.0).color(FG_DIM()));
                    ui.add_space(4.0);
                    for (label, value) in [("Accept Current", "current"), ("Accept Incoming", "incoming"), ("Accept Both", "both")] {
                        let response = ui.add(egui::Button::new(egui::RichText::new(label).size(11.0).color(ACCENT())).fill(Color32::TRANSPARENT).stroke(Stroke::NONE));
                        if response.clicked() { mode = Some(value); }
                        if response.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
                    }
                });
            });
            if let Some(mode) = mode {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.content = resolve_conflict(&tab.content.clone(), block, mode);
                    self.extension_editor_state = None;
                }
            }
        }
    }

    fn active_diagnostics(&self) -> Vec<(usize, usize, usize, usize, String, u64)> {
        let Some(tab) = self.tabs.get(self.active_tab) else { return Vec::new(); };
        let ext=Self::syntax_extension_for(tab);
        let document=tab.syntax.get(&tab.content,&ext,self.custom_setting("editor.bracketPairColorization.enabled",true));
        let mut diagnostics: Vec<_>=document.diagnostics.iter()
            .map(|(line,col,message)| (*line,*col,*line,col+1,message.clone(),1))
            .collect();
        if let Some(path) = &tab.path {
            for source in [&self.lsp_diagnostics, &self.task_diagnostics, &self.extension_diagnostics] {
                if let Some(found) = source.get(path) {
                    for diagnostic in found {
                        if !diagnostics.iter().any(|existing| existing.0 == diagnostic.0 && existing.1 == diagnostic.1 && existing.4 == diagnostic.4) {
                            diagnostics.push(diagnostic.clone());
                        }
                    }
                }
            }
        }
        diagnostics
    }

    fn clear_lsp_session_state(&mut self) {
        self.lsp_completion_request = None;
        self.lsp_last_completion = None;
        self.lsp_completions.clear();
        self.lsp_completion_edits.clear();
        self.lsp_completion_additional_edits.clear();
        self.lsp_completion_ranges.clear();
        self.lsp_completion_items.clear();
        self.lsp_completion_resolve_request = None;
        self.lsp_completion_resolved.clear();
        self.lsp_completion_docs.clear();
        self.lsp_diagnostics.clear();
        self.lsp_hover_request = None;
        self.lsp_hover_last = None;
        self.lsp_hover_text = None;
        self.pending_lsp_hover = None;
        self.lsp_definition_request = None;
        self.lsp_signature_request = None;
        self.lsp_signature_last = None;
        self.lsp_signature_text = None;
        self.lsp_references_request = None;
        self.lsp_rename_request = None;
        self.lsp_format_request = None;
        self.lsp_code_action_request = None;
        self.lsp_code_actions.clear();
        self.lsp_inlay_request = None;
        self.lsp_inlay_last = None;
        self.lsp_semantic_request = None;
        self.lsp_document_highlight_request = None;
        self.lsp_document_highlight_last = None;
        self.lsp_folding_request = None;
        self.lsp_symbols_request = None;
        self.lsp_workspace_symbol_request = None;
        self.lsp_workspace_symbols.clear();
        self.pending_lsp_signature = None;
        self.lsp_selection_request = None;
        self.lsp_selection_ranges.clear();
        self.lsp_selection_apply = None;
    }

    fn ensure_active_lsp_language(&mut self) {
        let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()) else { return; };
        let Some(language) = path_lsp_language(&path) else { return; };
        if !self.workspace_trusted || (language=="rust" && self.extension_installed.get("rust-lang.rust-analyzer")==Some(&false)) {return;}
        if self.lsp_failed_languages.contains(language) { return; }
        if self.lsp_language.as_deref() == Some(language) || self.lsp_startup_language.as_deref() == Some(language) { return; }
        if let Some(client) = self.lsp.take() {
            if let Some(old_language) = self.lsp_language.take() {
                self.lsp_suspended.insert(old_language, client);
            }
        }
        self.lsp_startup = None;
        self.lsp_startup_language = None;
        self.clear_lsp_session_state();
        if let Some(client) = self.lsp_suspended.remove(language) {
            self.lsp_pending_messages = self.lsp_suspended_messages.remove(language).unwrap_or_default();
            self.lsp = Some(client);
            self.lsp_language = Some(language.to_string());
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let workspace = self.workspace.clone();
        let language_owned = language.to_string();
        std::thread::spawn(move || { let _ = tx.send(spawn_language_server(&workspace, &language_owned)); });
        self.lsp_startup = Some(rx);
        self.lsp_startup_language = Some(language.to_string());
    }

    fn poll_lsp(&mut self) {
        self.ensure_active_lsp_language();
        if let Some(rx) = &self.lsp_startup {
            if let Ok(result) = rx.try_recv() {
                if std::env::var_os("RUST_CODE_LSP_LOG").is_some() {
                    eprintln!("lsp startup: {}", result.as_ref().map(|_| "ok").unwrap_or_else(|error| error.as_str()));
                }
                let startup_language = self.lsp_startup_language.take();
                match result {
                    Ok(client) => {
                        let desired_language = self.tabs.get(self.active_tab)
                            .and_then(|tab| tab.path.as_ref())
                            .and_then(|path| path_lsp_language(path));
                        if startup_language.as_deref() == desired_language {
                            if let Some(previous) = self.lsp.take() {
                                if let Some(previous_language) = self.lsp_language.take() {
                                    self.lsp_suspended.insert(previous_language, previous);
                                }
                            }
                            self.lsp = Some(client);
                            self.lsp_language = startup_language;
                        } else if let Some(language) = startup_language {
                            self.lsp_suspended.insert(language, client);
                        }
                    }
                    Err(_) => {
                        if let Some(language) = startup_language { self.lsp_failed_languages.insert(language); }
                    }
                }
                self.lsp_startup = None;
            }
        }
        use std::hash::{Hash, Hasher};
        let all_documents: Vec<(String, PathBuf, String)> = self.tabs.iter()
            .filter_map(|tab| {
                let path = tab.path.clone()?;
                let language = path_lsp_language(&path)?.to_string();
                Some((language, path, tab.content.clone()))
            })
            .collect();
        let sync_documents = |lsp: &mut LspClient, versions: &mut HashMap<PathBuf, (u64, u64)>, language: &str, documents: &[(String, PathBuf, String)]| {
            for (_, path, text) in documents.iter().filter(|(document_language, _, _)| document_language == language) {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                text.hash(&mut hasher);
                let hash = hasher.finish();
                let entry = versions.entry(path.clone()).or_insert((0, 0));
                if entry.0 == 0 {
                    entry.0 = 1;
                    entry.1 = hash;
                    lsp.did_open(path, text);
                } else if entry.1 != hash {
                    entry.0 += 1;
                    entry.1 = hash;
                    lsp.did_change(path, text, entry.0);
                }
            }
        };
        if let Some(language) = self.lsp_language.clone() {
            if let Some(lsp) = &mut self.lsp { sync_documents(lsp, &mut self.lsp_versions, &language, &all_documents); }
        }
        for (language, lsp) in self.lsp_suspended.iter_mut() {
            sync_documents(lsp, &mut self.lsp_versions, language, &all_documents);
        }
        if self.lsp_definition_request.as_ref().is_some_and(|(_, started)| started.elapsed() > std::time::Duration::from_millis(1200)) {
            self.lsp_definition_request = None;
            self.fallback_go_to_definition();
        }
        for (language, client) in self.lsp_suspended.iter_mut() {
            for message in client.poll() {
                if let Some((path, diagnostics)) = lsp_publish_diagnostics(&message) {
                    self.lsp_diagnostics.insert(path, diagnostics);
                } else if message.get("method").is_none() || message.get("id").is_some() {
                    self.lsp_suspended_messages.entry(language.clone()).or_default().push(message);
                }
            }
        }
        if self.lsp.is_none() { return; }
        let token_types = self.lsp.as_ref().map(|lsp| lsp.token_types.clone()).unwrap_or_default();
        let mut messages = std::mem::take(&mut self.lsp_pending_messages);
        messages.extend(self.lsp.as_mut().map(|lsp| lsp.poll()).unwrap_or_default());
        for message in messages {
            if std::env::var_os("RUST_CODE_LSP_LOG").is_some() {
                eprintln!("lsp message: {}", serde_json::to_string(&message).unwrap_or_default().chars().take(500).collect::<String>());
            }
            if message.get("method").and_then(serde_json::Value::as_str) == Some("workspace/applyEdit") {
                let applied = message.get("params").and_then(|params| params.get("edit")).is_some_and(|edit| self.apply_rename_workspace_edit(edit));
                if let Some(request_id) = message.get("id").and_then(serde_json::Value::as_u64) {
                    if let Some(lsp) = &mut self.lsp { let _ = lsp.respond(request_id, serde_json::json!({"applied": applied})); }
                }
                continue;
            }
            if let Some((path, diagnostics)) = lsp_publish_diagnostics(&message) {
                self.lsp_diagnostics.insert(path, diagnostics);
            }
            let id = message.get("id").and_then(serde_json::Value::as_u64);
            if message.get("method").is_some() {
                if let Some(id) = id {
                    if let Some(lsp) = &mut self.lsp { let _ = lsp.respond(id, serde_json::Value::Null); }
                }
            }
            if let Some((request_id, requested_label)) = self.lsp_completion_resolve_request.clone() {
                if id == Some(request_id) {
                    if let Some(item) = message.get("result").filter(|result| !result.is_null()) {
                        let label = item.get("label").and_then(serde_json::Value::as_str).unwrap_or(&requested_label).to_string();
                        let documentation = item.get("documentation").cloned().unwrap_or(serde_json::Value::Null);
                        let documentation = plain_hover_text(&lsp_markup_text(&documentation));
                        let detail = item.get("detail").and_then(serde_json::Value::as_str).unwrap_or("");
                        let text = if documentation.is_empty() { detail.to_string() } else if detail.is_empty() { documentation } else { format!("{detail}\n{documentation}") };
                        if !text.is_empty() { self.lsp_completion_docs.insert(label.clone(), text); }
                        if !detail.is_empty() { self.lsp_completion_details.insert(label.clone(), detail.to_string()); }
                        if let Some(insert_text) = item.get("textEdit").and_then(|edit| edit.get("newText")).and_then(serde_json::Value::as_str).or_else(|| item.get("insertText").and_then(serde_json::Value::as_str)) {
                            self.lsp_completion_edits.insert(label.clone(), insert_text.to_string());
                        }
                        let mut item_additional_edits = Vec::new();
                        for edit in item.get("additionalTextEdits").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let Some(range) = edit.get("range") else { continue; };
                            let Some(new_text) = edit.get("newText").and_then(serde_json::Value::as_str) else { continue; };
                            let start = range.get("start").cloned().unwrap_or_default();
                            let end = range.get("end").cloned().unwrap_or_default();
                            item_additional_edits.push((
                                start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                new_text.to_string(),
                            ));
                        }
                        if !item_additional_edits.is_empty() { self.lsp_completion_additional_edits.insert(label.clone(), item_additional_edits); }
                        self.lsp_completion_resolved.insert(label);
                    } else {
                        self.lsp_completion_resolved.insert(requested_label);
                    }
                    self.lsp_completion_resolve_request = None;
                }
            }
            if let Some((request_id, _, _, _)) = self.lsp_completion_request {
                if id == Some(request_id) {
                    let mut items = Vec::new();
                    let mut edits = HashMap::new();
                    let mut additional_edits = HashMap::new();
                    let mut completion_ranges = HashMap::new();
                    let mut completion_items = HashMap::new();
                    let mut docs = HashMap::new();
                    let result = message.get("result").cloned().unwrap_or(serde_json::Value::Null);
                    let list = if result.is_array() { result.as_array().cloned().unwrap_or_default() } else { result.get("items").and_then(serde_json::Value::as_array).cloned().unwrap_or_default() };
                    for item in list {
                        let Some(label) = item.get("label").and_then(serde_json::Value::as_str) else { continue; };
                        let kind = match item.get("kind").and_then(serde_json::Value::as_u64).unwrap_or(6) {
                            2 => "method",
                            3 => "function",
                            4 => "constructor",
                            5 => "field",
                            6 => "variable",
                            7 => "class",
                            8 => "interface",
                            9 => "module",
                            10 => "property",
                            12 => "value",
                            13 => "enum",
                            14 => "keyword",
                            15 => "snippet",
                            17 => "file",
                            20 => "enum-member",
                            21 => "constant",
                            22 => "struct",
                            23 => "event",
                            24 => "operator",
                            25 => "type-parameter",
                            _ => "symbol",
                        };
                        let insert_text = item.get("textEdit").and_then(|edit| edit.get("newText")).and_then(serde_json::Value::as_str)
                            .or_else(|| item.get("insertText").and_then(serde_json::Value::as_str))
                            .unwrap_or(label);
                        completion_items.insert(label.to_string(), item.clone());
                        if let Some(detail) = item.get("detail").and_then(serde_json::Value::as_str) {
                            self.lsp_completion_details.insert(label.to_string(), detail.to_string());
                        }
                        edits.insert(label.to_string(), insert_text.to_string());
                        if let Some(edit) = item.get("textEdit") {
                            let range_value = edit.get("range").or_else(|| edit.get("insert"));
                            if let Some(range) = range_value {
                                let start = range.get("start").cloned().unwrap_or_default();
                                let end = range.get("end").cloned().unwrap_or_default();
                                completion_ranges.insert(label.to_string(), (
                                    start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                    start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                    end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                    end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                ));
                            }
                        }
                        let mut item_additional_edits = Vec::new();
                        for edit in item.get("additionalTextEdits").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let Some(range) = edit.get("range") else { continue; };
                            let Some(new_text) = edit.get("newText").and_then(serde_json::Value::as_str) else { continue; };
                            let start = range.get("start").cloned().unwrap_or_default();
                            let end = range.get("end").cloned().unwrap_or_default();
                            item_additional_edits.push((
                                start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                new_text.to_string(),
                            ));
                        }
                        if !item_additional_edits.is_empty() { additional_edits.insert(label.to_string(), item_additional_edits); }
                        let documentation = item.get("documentation").cloned().unwrap_or(serde_json::Value::Null);
                        let documentation = plain_hover_text(&lsp_markup_text(&documentation));
                        let detail = item.get("detail").and_then(serde_json::Value::as_str).unwrap_or("");
                        let text = if documentation.is_empty() { detail.to_string() } else if detail.is_empty() { documentation } else { format!("{detail}
{documentation}") };
                        if !text.is_empty() { docs.insert(label.to_string(), text); }
                        items.push((label.to_string(), kind));
                        if items.len() >= 30 { break; }
                    }
                    if items.is_empty() && message.get("error").is_none() {
                        // rust-analyzer returns null/empty while the workspace is still indexing;
                        // clearing the position cache lets the open completion popup retry instead of sticking empty.
                        self.lsp_last_completion = None;
                    }
                    self.lsp_completions = items;
                    self.lsp_completion_edits = edits;
                    self.lsp_completion_additional_edits = additional_edits;
                    self.lsp_completion_ranges = completion_ranges;
                    self.lsp_completion_items = completion_items;
                    self.lsp_completion_docs = docs;
                    self.lsp_completion_request = None;
                }
            }
            if let Some((request_id, path, line, col)) = self.lsp_hover_request.clone() {
                if id == Some(request_id) {
                    if message.get("error").is_some() {
                        self.lsp_hover_last = None;
                        self.lsp_hover_text = None;
                    } else {
                        let result = message.get("result").cloned().unwrap_or(serde_json::Value::Null);
                        let contents = result.get("contents").cloned().unwrap_or(serde_json::Value::Null);
                        let text = plain_hover_text(&lsp_markup_text(&contents));
                        let empty = text.is_empty();
                        if std::env::var_os("RUST_CODE_LSP_LOG").is_some() { eprintln!("hover response {line}:{col} empty={empty}"); }
                        self.lsp_hover_text = if empty { None } else { Some((path, line, col, text)) };
                        if empty { self.lsp_hover_last = None; }
                    }
                    self.lsp_hover_request = None;
                }
            }
            if let Some((request_id, path, line, col)) = self.lsp_signature_request.clone() {
                if id == Some(request_id) {
                    if message.get("error").is_some() {
                        self.lsp_signature_last = None;
                        self.lsp_signature_text = None;
                    } else {
                        let result = message.get("result").cloned().unwrap_or(serde_json::Value::Null);
                        let signatures = result.get("signatures").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
                        let active = result.get("activeSignature").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        if let Some(signature) = signatures.get(active).or_else(|| signatures.first()) {
                            let label = signature.get("label").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                            let docs = plain_hover_text(&lsp_markup_text(&signature.get("documentation").cloned().unwrap_or(serde_json::Value::Null)));
                            let parameter = result.get("activeParameter").or_else(|| signature.get("activeParameter")).and_then(serde_json::Value::as_u64).unwrap_or(0) + 1;
                            let info = if docs.is_empty() { format!("parameter {parameter}") } else { format!("parameter {parameter} — {}", docs.lines().next().unwrap_or("")) };
                            self.lsp_signature_text = if label.is_empty() { None } else { Some((path, line, col, label, info)) };
                        } else {
                            self.lsp_signature_text = None;
                            self.lsp_signature_last = None;
                        }
                    }
                    self.lsp_signature_request = None;
                }
            }
            if let Some((request_id, query)) = self.lsp_workspace_symbol_request.clone() {
                if id == Some(request_id) {
                    let mut symbols = Vec::new();
                    for symbol in message.get("result").and_then(serde_json::Value::as_array).into_iter().flatten() {
                        let Some(name) = symbol.get("name").and_then(serde_json::Value::as_str) else { continue; };
                        let Some(uri) = symbol.get("location").and_then(|location| location.get("uri")).and_then(serde_json::Value::as_str) else { continue; };
                        let Some(path) = path_from_file_uri(uri) else { continue; };
                        let start = symbol.get("location").and_then(|location| location.get("range")).and_then(|range| range.get("start")).cloned().unwrap_or_default();
                        let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let kind = symbol.get("kind").and_then(serde_json::Value::as_u64).unwrap_or(13);
                        symbols.push((name.to_string(), path, line, col, kind));
                        if symbols.len() >= 30 { break; }
                    }
                    self.lsp_workspace_symbols = symbols;
                    self.picker.dirty = true;
                    self.lsp_workspace_symbol_query = query;
                    self.lsp_workspace_symbol_request = None;
                }
            }
            if let Some((request_id, path, hash)) = self.lsp_symbols_request.clone() {
                if id == Some(request_id) {
                    let mut symbols = Vec::new();
                    if let Some(result) = message.get("result").and_then(serde_json::Value::as_array) {
                        if result.first().is_some_and(|symbol| symbol.get("location").is_some()) {
                            for symbol in result {
                                let name = symbol.get("name").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                                let kind = symbol.get("kind").and_then(serde_json::Value::as_u64).unwrap_or(13);
                                let line = symbol.get("location").and_then(|location| location.get("range")).and_then(|range| range.get("start")).and_then(|start| start.get("line")).and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                                if !name.is_empty() { symbols.push((line, name, kind, 0)); }
                            }
                        } else {
                            flatten_document_symbols(result, 0, &mut symbols);
                        }
                    }
                    symbols.sort_by_key(|(line, _, _, _)| *line);
                    self.lsp_symbols.insert(path.clone(), symbols);
                    self.picker.dirty = true;
                    self.lsp_symbols_requested.insert(path, hash);
                    self.lsp_symbols_request = None;
                }
            }
            if let Some((request_id, path, hash)) = self.lsp_semantic_request.clone() {
                if id == Some(request_id) {
                    let mut tokens = Vec::new();
                    let data = message.get("result").and_then(|result| result.get("data")).and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
                    let mut line = 0usize;
                    let mut col = 0usize;
                    for chunk in data.chunks_exact(5) {
                        let delta_line = chunk[0].as_u64().unwrap_or(0) as usize;
                        let delta_start = chunk[1].as_u64().unwrap_or(0) as usize;
                        let length = chunk[2].as_u64().unwrap_or(0) as usize;
                        let type_index = chunk[3].as_u64().unwrap_or(0) as usize;
                        line = line.saturating_add(delta_line);
                        col = if delta_line == 0 { col.saturating_add(delta_start) } else { delta_start };
                        let kind = token_types.get(type_index).cloned().unwrap_or_default();
                        tokens.push((line, col, length, kind));
                    }
                    self.lsp_semantic_tokens.insert(path.clone(), tokens);
                    self.lsp_semantic_requested.insert(path, hash);
                    self.lsp_semantic_request = None;
                }
            }
            if let Some((request_id, path, _, _)) = self.lsp_document_highlight_request.clone() {
                if id == Some(request_id) {
                    let mut highlights = Vec::new();
                    for highlight in message.get("result").and_then(serde_json::Value::as_array).into_iter().flatten() {
                        let Some(range) = highlight.get("range") else { continue; };
                        let start = range.get("start").cloned().unwrap_or_default();
                        let end = range.get("end").cloned().unwrap_or_default();
                        let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let end_col = end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let end_line = end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        if end_line == line && end_col > col { highlights.push((line, col, end_col - col)); }
                    }
                    self.lsp_document_highlights.insert(path, highlights);
                    self.lsp_document_highlight_request = None;
                }
            }
            if let Some((request_id, path, hash)) = self.lsp_folding_request.clone() {
                if id == Some(request_id) {
                    let mut ranges = Vec::new();
                    for range in message.get("result").and_then(serde_json::Value::as_array).into_iter().flatten() {
                        let start = range.get("startLine").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let end = range.get("endLine").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        if end > start { ranges.push((start, end + 1)); }
                    }
                    ranges.sort_unstable();
                    ranges.dedup();
                    self.lsp_folding_ranges.insert(path.clone(), ranges);
                    self.lsp_folding_requested.insert(path, hash);
                    self.lsp_folding_request = None;
                }
            }
            if self.lsp_inlay_request.is_some() && self.lsp_inlay_request == id {
                if message.get("error").is_some() { self.lsp_inlay_last = None; }
                if message.get("error").is_none() {
                if let Some((_, path, _, _)) = self.lsp_inlay_last.clone().map(|(path, start)| ((), path, start, 0)) {
                    let mut hints = Vec::new();
                    for hint in message.get("result").and_then(serde_json::Value::as_array).into_iter().flatten() {
                        let position = hint.get("position").cloned().unwrap_or_default();
                        let line = position.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let col = position.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        let label = hint.get("label").cloned().unwrap_or(serde_json::Value::Null);
                        let text = if let Some(text) = label.as_str() { text.to_string() } else { label.as_array().map(|parts| parts.iter().filter_map(|part| part.get("value").and_then(serde_json::Value::as_str)).collect::<String>()).unwrap_or_default() };
                        if !text.is_empty() { hints.push((line, col, text)); }
                    }
                    if std::env::var_os("RUST_CODE_LSP_LOG").is_some() { eprintln!("stored {} inlay hints for {:?}", hints.len(), path); }
                    self.lsp_inlay_hints.insert(path, hints);
                }
                }
                self.lsp_inlay_request = None;
            }
            if self.lsp_code_action_request.is_some() && self.lsp_code_action_request == id {
                let mut actions = Vec::new();
                for action in message.get("result").and_then(serde_json::Value::as_array).into_iter().flatten() {
                    let Some(title) = action.get("title").and_then(serde_json::Value::as_str) else { continue; };
                    if let Some(edit) = action.get("edit") {
                        actions.push((title.to_string(), serde_json::json!({"edit": edit.clone()})));
                    } else if let Some(command) = action.get("command") {
                        actions.push((title.to_string(), serde_json::json!({"command": command.clone()})));
                    }
                    if actions.len() >= 8 { break; }
                }
                for action in actions {
                    if !self.lsp_code_actions.iter().any(|(title, _)| title == &action.0) { self.lsp_code_actions.push(action); }
                }
                self.lsp_code_action_request = None;
            }
            if self.lsp_rename_request.is_some() && self.lsp_rename_request == id {
                if message.get("error").is_none() {
                    let result = message.get("result").cloned().unwrap_or(serde_json::Value::Null);
                    self.apply_rename_workspace_edit(&result);
                }
                self.lsp_rename_request = None;
            }
            if let Some((request_id, path, expand)) = self.lsp_selection_request.clone() {
                if id == Some(request_id) {
                    let mut positions = Vec::new();
                    if let Some(first) = message.get("result").and_then(serde_json::Value::as_array).and_then(|items| items.first()) {
                        flatten_selection_ranges(first, &mut positions);
                    }
                    let mut ranges = Vec::new();
                    if let Some(tab) = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path)) {
                        for (start_line, start_col, end_line, end_col) in positions {
                            let start_byte = byte_index_at(&tab.content, start_line, start_col);
                            let end_byte = byte_index_at(&tab.content, end_line, end_col);
                            if end_byte > start_byte {
                                ranges.push((tab.content[..start_byte].chars().count(), tab.content[..end_byte].chars().count()));
                            }
                        }
                    }
                    ranges.sort_by_key(|(start, end)| end - start);
                    ranges.dedup();
                    self.lsp_selection_ranges = ranges;
                    self.lsp_selection_apply = Some(expand);
                    self.lsp_selection_request = None;
                }
            }
            if let Some((request_id, path)) = self.lsp_format_request.clone() {
                if id == Some(request_id) {
                    let edits = message.get("result").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.path.as_ref() == Some(&path)) {
                        let mut replacements = Vec::new();
                        for edit in &edits {
                            let Some(range) = edit.get("range") else { continue; };
                            let Some(new_text) = edit.get("newText").and_then(serde_json::Value::as_str) else { continue; };
                            let start = range.get("start").cloned().unwrap_or_default();
                            let end = range.get("end").cloned().unwrap_or_default();
                            let start_byte = byte_index_at(&tab.content,
                                start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize);
                            let end_byte = byte_index_at(&tab.content,
                                end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                                end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize);
                            replacements.push((start_byte, end_byte, new_text.to_string()));
                        }
                        replacements.sort_by_key(|(start, _, _)| usize::MAX.saturating_sub(*start));
                        for (start, end, new_text) in replacements {
                            if start <= end && end <= tab.content.len() { tab.content.replace_range(start..end, &new_text); }
                        }
                    }
                    self.lsp_format_request = None;
                }
            }
            if self.lsp_references_request.is_some() && self.lsp_references_request == id {
                let mut results = Vec::new();
                for location in message.get("result").and_then(serde_json::Value::as_array).into_iter().flatten() {
                    let Some(uri) = location.get("uri").and_then(serde_json::Value::as_str) else { continue; };
                    let Some(path) = path_from_file_uri(uri) else { continue; };
                    let start = location.get("range").and_then(|range| range.get("start")).cloned().unwrap_or_default();
                    let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                    let line_text = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path))
                        .and_then(|tab| tab.content.lines().nth(line).map(str::to_string))
                        .or_else(|| fs::read_to_string(&path).ok().and_then(|content| content.lines().nth(line).map(str::to_string)))
                        .unwrap_or_default();
                    results.push((path, line + 1, line_text));
                }
                results.sort();
                results.dedup();
                if self.peek_references_pending {
                    self.peek_references_pending = false;
                    let word = self.reference_query.clone();
                    if results.is_empty() {
                        self.peek_references = Some((word, Vec::new()));
                    } else {
                        self.peek_references = Some((word, results));
                    }
                } else {
                    self.peek_references = Some((self.reference_query.clone(), results));
                }
                self.lsp_references_request = None;
            }
            if let Some((request_id, _)) = self.lsp_definition_request {
                if id == Some(request_id) {
                    self.lsp_definition_request = None;
                    let result = message.get("result").cloned().unwrap_or(serde_json::Value::Null);
                    let first = if result.is_array() { result.as_array().and_then(|items| items.first()).cloned().unwrap_or(serde_json::Value::Null) } else { result };
                    let uri = first.get("targetUri").or_else(|| first.get("uri")).and_then(serde_json::Value::as_str);
                    let range = first.get("targetSelectionRange").or_else(|| first.get("range")).cloned().unwrap_or(serde_json::Value::Null);
                    if let Some(path) = uri.and_then(path_from_file_uri) {
                        if path.is_file() {
                            let start = range.get("start").cloned().unwrap_or_default();
                            let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                            let col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                            self.open_file(path);
                            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                                tab.cursor_line = line;
                                tab.cursor_col = col;
                            }
                            self.editor_scroll_target = Some((line as f32 * editor_line_height() - 95.0).max(0.0));
                        } else { self.fallback_go_to_definition(); }
                    } else { self.fallback_go_to_definition(); }
                }
            }
        }
    }

    fn capture_terminal(&mut self) -> StoredTerminal {
        StoredTerminal {
            child: self.terminal_child.take(),
            master: self.terminal_master.take(),
            stdin: self.terminal_stdin.take(),
            rx: self.terminal_rx.take(),
            parser: self.terminal_parser.clone(),
            cwd: self.terminal_cwd.clone(),
            size: self.terminal_size,
            scrollback: self.terminal_scrollback,
            commands: std::mem::take(&mut self.terminal_commands),
            shell: self.terminal_shell.clone(),
        }
    }

    fn clear_active_terminal_state(&mut self) {
        self.terminal_child = None;
        self.terminal_master = None;
        self.terminal_stdin = None;
        self.terminal_rx = None;
        let (rows, cols) = self.terminal_size;
        let scrollback = self.num_setting("terminal.integrated.scrollback", 1000.0).clamp(100.0, 50_000.0) as usize;
        self.terminal_parser = std::sync::Arc::new(std::sync::Mutex::new(vt100::Parser::new(rows.max(1), cols.max(1), scrollback)));
        self.terminal_scrollback = 0;
        self.terminal_cwd = self.workspace.clone();
        self.terminal_shell = default_terminal_shell();
    }

    fn store_active_terminal(&mut self) {
        if self.terminal_sessions.len() <= self.active_terminal {
            self.terminal_sessions.resize_with(self.active_terminal + 1, || None);
        }
        if self.terminal_child.is_some() || self.terminal_stdin.is_some() || self.terminal_rx.is_some() {
            self.terminal_sessions[self.active_terminal] = Some(self.capture_terminal());
        } else {
            self.terminal_sessions[self.active_terminal] = None;
        }
    }

    fn restore_terminal(&mut self, mut stored: StoredTerminal) {
        self.terminal_commands = std::mem::take(&mut stored.commands);
        self.terminal_child = stored.child;
        self.terminal_master = stored.master;
        self.terminal_stdin = stored.stdin;
        self.terminal_rx = stored.rx;
        self.terminal_parser = stored.parser;
        self.terminal_cwd = stored.cwd;
        self.terminal_size = stored.size;
        self.terminal_scrollback = stored.scrollback;
        if let Ok(mut parser) = self.terminal_parser.lock() { parser.set_scrollback(self.terminal_scrollback); }
        self.terminal_shell = stored.shell;
    }

    fn create_terminal(&mut self) {
        let shell = default_terminal_shell();
        self.create_terminal_with_shell(shell);
    }

    fn create_terminal_with_shell(&mut self, shell: String) {
        self.create_terminal_at(shell,self.workspace.clone());
    }

    fn create_terminal_at(&mut self, shell: String, cwd:PathBuf) {
        self.terminal_explicitly_closed = false;
        self.terminal_focused = true;
        self.store_active_terminal();
        self.clear_active_terminal_state();
        self.terminal_shell = shell;
        self.terminal_cwd = cwd;
        self.active_terminal = self.terminal_sessions.len();
        self.terminal_sessions.push(None);
        self.ensure_terminal();
    }

    fn switch_terminal(&mut self, index: usize) {
        if index == self.active_terminal || index >= self.terminal_sessions.len().max(self.active_terminal + 1) { return; }
        self.store_active_terminal();
        self.clear_active_terminal_state();
        self.active_terminal = index;
        if let Some(stored) = self.terminal_sessions.get_mut(index).and_then(Option::take) {
            self.restore_terminal(stored);
        }
        self.terminal_focused = true;
        self.ensure_terminal();
    }

    fn kill_terminal_at(&mut self, index: usize) {
        if index == self.active_terminal {
            self.kill_active_terminal();
            return;
        }
        if index >= self.terminal_sessions.len() { return; }
        if let Some(mut stored) = self.terminal_sessions.get_mut(index).and_then(Option::take) {
            if let Some(child) = &mut stored.child { let _ = child.kill(); }
        }
        self.terminal_sessions.remove(index);
        if self.active_terminal > index { self.active_terminal -= 1; }
    }

    fn kill_active_terminal(&mut self) {
        if let Some(child) = &mut self.terminal_child { let _ = child.kill(); }
        self.clear_active_terminal_state();
        if self.active_terminal < self.terminal_sessions.len() {
            self.terminal_sessions.remove(self.active_terminal);
        }
        if self.terminal_sessions.is_empty() {
            self.active_terminal = 0;
            self.terminal_explicitly_closed = true;
            return;
        }
        self.active_terminal = self.active_terminal.min(self.terminal_sessions.len() - 1);
        if let Some(stored) = self.terminal_sessions.get_mut(self.active_terminal).and_then(Option::take) {
            self.restore_terminal(stored);
        }
        self.ensure_terminal();
    }

    fn ensure_terminal(&mut self) {
        if self.terminal_explicitly_closed { return; }
        if let Some(child) = &mut self.terminal_child {
            if matches!(child.try_wait(), Ok(Some(_))) {
                self.terminal_child = None;
                self.terminal_master = None;
                self.terminal_stdin = None;
                self.terminal_rx = None;
            }
        }
        if self.terminal_child.is_some() { return; }
        let (rows, cols) = self.terminal_size;
        let pty_system = portable_pty::native_pty_system();
        let pair = match pty_system.openpty(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }) {
            Ok(pair) => pair,
            Err(error) => {
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    parser.process(format!("failed to open terminal: {error}\r\n").as_bytes());
                }
                return;
            }
        };
        let shell = self.terminal_shell.clone();
        let shell_name = shell.rsplit('/').next().unwrap_or("").to_string();
        let mut command = portable_pty::CommandBuilder::new(&shell);
        #[cfg(not(windows))]
        if shell_name == "bash" {
            let dir = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")).join("rust-code");
            let _ = std::fs::create_dir_all(&dir);
            let script = dir.join("shell-integration.sh");
            let _ = std::fs::write(&script, "# rust-code shell integration (VS Code-style OSC 633)\n[ -f /etc/bash.bashrc ] && . /etc/bash.bashrc\n[ -f \"$HOME/.bashrc\" ] && . \"$HOME/.bashrc\"\n__rcc_si_prompt() {\n    local status=$?\n    printf '\\033]633;D;%s\\007' \"$status\"\n    printf '\\033]633;P;Cwd=%s\\007' \"$PWD\"\n    printf '\\033]633;A\\007'\n}\nPROMPT_COMMAND=__rcc_si_prompt\nPS0='\\033]633;C\\007'\nPS1=\"${PS1}\\[\\033]633;B\\007\\]\"\n");
            command.arg("--init-file");
            command.arg(&script);
        }
        command.cwd(&self.terminal_cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        #[cfg(not(windows))]
        command.env("PROMPT_COMMAND", "printf '\\033]1337;CurrentDir=%s\\007' \"$PWD\"");
        let child = match pair.slave.spawn_command(command) {
            Ok(child) => child,
            Err(error) => {
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    parser.process(format!("failed to start terminal: {error}\r\n").as_bytes());
                }
                return;
            }
        };
        let reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    parser.process(format!("failed to read terminal: {error}\r\n").as_bytes());
                }
                return;
            }
        };
        let writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    parser.process(format!("failed to write terminal: {error}\r\n").as_bytes());
                }
                return;
            }
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = reader;
            let mut buffer = [0u8; 8192];
            loop {
                match std::io::Read::read(&mut reader, &mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        if tx.send(buffer[..read].to_vec()).is_err() { break; }
                    }
                    Err(_) => break,
                }
            }
        });
        self.terminal_stdin = Some(writer);
        self.terminal_master = Some(pair.master);
        self.terminal_child = Some(child);
        self.terminal_rx = Some(rx);
    }

    fn scan_terminal_task_problems(&mut self) {
        let (rows, cols) = self.terminal_size;
        let Ok(parser) = self.terminal_parser.lock() else { return; };
        let screen = parser.screen();
        let lines: Vec<String> = (0..rows).map(|row| terminal_line_text(screen, row, cols).trim_end().to_string()).collect();
        drop(parser);
        for (row, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            let Some(location) = trimmed.strip_prefix("--> ") else { continue; };
            let mut parts = location.rsplitn(3, ':');
            let (Some(column), Some(line_number), Some(file)) = (parts.next(), parts.next(), parts.next()) else { continue; };
            let (Ok(line_number), Ok(column)) = (line_number.trim().parse::<usize>(), column.trim().parse::<usize>()) else { continue; };
            let mut message = None;
            let mut severity = 1;
            for previous in lines.iter().take(row).rev().take(3) {
                let previous = previous.trim_start();
                if previous.starts_with("error") {
                    severity = 1;
                    message = Some(previous.to_string());
                    break;
                }
                if previous.starts_with("warning") {
                    severity = 2;
                    message = Some(previous.to_string());
                    break;
                }
            }
            let Some(message) = message else { continue; };
            let file_path = PathBuf::from(file.trim());
            let path = if file_path.is_absolute() { file_path } else { self.workspace.join(file_path) };
            let line_index = line_number.saturating_sub(1);
            let col_index = column.saturating_sub(1);
            let diagnostic = (line_index, col_index, line_index, col_index + 1, format!("task: {message}"), severity);
            let entries = self.task_diagnostics.entry(path).or_default();
            if !entries.contains(&diagnostic) { entries.push(diagnostic); }
        }
        for line in &lines {
            let trimmed = line.trim_start();
            let mut parts = trimmed.splitn(5, ':');
            let (Some(file), Some(line_number), Some(column), Some(kind), Some(message)) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else { continue; };
            let kind = kind.trim();
            let severity = if kind.starts_with("error") || kind == "fatal error" { 1 } else if kind.starts_with("warning") { 2 } else { continue; };
            let (Ok(line_number), Ok(column)) = (line_number.trim().parse::<usize>(), column.trim().parse::<usize>()) else { continue; };
            if file.trim().is_empty() { continue; }
            let file_path = PathBuf::from(file.trim());
            let path = if file_path.is_absolute() { file_path } else { self.workspace.join(file_path) };
            let line_index = line_number.saturating_sub(1);
            let col_index = column.saturating_sub(1);
            let diagnostic = (line_index, col_index, line_index, col_index + 1, format!("task: {kind}:{}", message.trim()), severity);
            let entries = self.task_diagnostics.entry(path).or_default();
            if !entries.contains(&diagnostic) { entries.push(diagnostic); }
        }
    }

    fn poll_terminal(&mut self) {
        if self.bottom_tab == 3 && self.panel_visible { self.ensure_terminal(); }
        for stored in self.terminal_sessions.iter_mut().flatten() {
            let mut output = Vec::new();
            if let Some(rx) = &stored.rx {
                while let Ok(chunk) = rx.try_recv() { output.extend_from_slice(&chunk); }
            }
            if !output.is_empty() {
                if let Ok(mut parser) = stored.parser.lock() { parser.process(&output); }
            }
        }
        if let Some(rx) = &self.terminal_rx {
            let mut output = Vec::new();
            while let Ok(chunk) = rx.try_recv() { output.extend_from_slice(&chunk); }
            if !output.is_empty() {
                let marker = b"\x1b]1337;CurrentDir=";
                let mut scan = 0usize;
                while scan + marker.len() < output.len() {
                    let Some(relative) = output[scan..].windows(marker.len()).position(|window| window == marker) else { break; };
                    let start = scan + relative + marker.len();
                    let end = output[start..].iter().position(|byte| *byte == 7).map(|position| start + position).unwrap_or(output.len());
                    if let Ok(path) = std::str::from_utf8(&output[start..end]) {
                        let path = PathBuf::from(path);
                        if path.is_dir() { self.terminal_cwd = path; }
                    }
                    scan = end.saturating_add(1).min(output.len());
                }
                let marker633 = b"\x1b]633;";
                let mut segment: Vec<u8> = Vec::with_capacity(output.len());
                let mut scan_cursor = 0usize;
                let mut cwd_update: Option<PathBuf> = None;
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    while scan_cursor < output.len() {
                        if output[scan_cursor..].starts_with(marker633) {
                            let seq_start = scan_cursor + marker633.len();
                            if let Some(end) = output[seq_start..].iter().position(|byte| *byte == 7).map(|position| seq_start + position) {
                                if !segment.is_empty() {
                                    parser.process(&segment);
                                    segment.clear();
                                }
                                let payload = &output[seq_start..end];
                                let kind = payload.first().copied().unwrap_or(0);
                                let (row, _) = parser.screen().cursor_position();
                                match kind {
                                    b'A' => {
                                        self.terminal_prompt_row = row;
                                        self.terminal_commands.retain(|(r, _, _)| *r <= row + 1);
                                    }
                                    b'B' => {
                                        let (_, col) = parser.screen().cursor_position();
                                        self.terminal_command_col = col;
                                    }
                                    b'C' => {
                                        let anchor = if self.terminal_prompt_row <= row { self.terminal_prompt_row } else { row };
                                        let cols = parser.screen().size().1;
                                        let line = terminal_line_text(parser.screen(), anchor, cols);
                                        let text: String = line.chars().skip(self.terminal_command_col as usize).collect();
                                        let text = text.trim().to_string();
                                        if !text.is_empty() && self.terminal_recent.last() != Some(&text) {
                                            self.terminal_recent.retain(|entry| entry != &text);
                                            self.terminal_recent.push(text);
                                            if self.terminal_recent.len() > 50 { self.terminal_recent.remove(0); }
                                        }
                                        let prefix: String = line.chars().take(40).collect();
                                        self.terminal_commands.push((anchor, i32::MIN, prefix));
                                        if self.terminal_commands.len() > 200 { self.terminal_commands.remove(0); }
                                    }
                                    b'D' => {
                                        let code = if payload.len() > 2 {
                                            std::str::from_utf8(&payload[2..]).ok().and_then(|text| text.trim().parse::<i32>().ok()).unwrap_or(0)
                                        } else { 0 };
                                        if let Some(last) = self.terminal_commands.last_mut() { last.1 = code; }
                                    }
                                    b'P' => {
                                        if let Some(path) = std::str::from_utf8(payload).ok().and_then(|text| text.strip_prefix("P;Cwd=")) {
                                            let path = PathBuf::from(path);
                                            if path.is_dir() { cwd_update = Some(path); }
                                        }
                                    }
                                    _ => {}
                                }
                                scan_cursor = end + 1;
                                continue;
                            }
                        }
                        segment.push(output[scan_cursor]);
                        scan_cursor += 1;
                    }
                    if !segment.is_empty() { parser.process(&segment); }
                    self.terminal_scrollback = 0;
                    parser.set_scrollback(0);
                }
                if let Some(path) = cwd_update { self.terminal_cwd = path; }
                self.scan_terminal_task_problems();
            }
        }
    }

    fn resize_terminal(&mut self, rows: u16, cols: u16) {
        if rows == 0 || cols == 0 || self.terminal_size == (rows, cols) { return; }
        self.terminal_size = (rows, cols);
        if let Ok(mut parser) = self.terminal_parser.lock() { parser.set_size(rows, cols); }
        if let Some(master) = &self.terminal_master {
            let _ = master.resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }
    }

    fn restart_terminal(&mut self) {
        if let Some(child) = &mut self.terminal_child { let _ = child.kill(); }
        self.terminal_child = None;
        self.terminal_master = None;
        self.terminal_stdin = None;
        self.terminal_rx = None;
        let (rows, cols) = self.terminal_size;
        let scrollback = self.num_setting("terminal.integrated.scrollback", 1000.0).clamp(100.0, 50_000.0) as usize;
        self.terminal_parser = std::sync::Arc::new(std::sync::Mutex::new(vt100::Parser::new(rows.max(1), cols.max(1), scrollback)));
        self.terminal_scrollback = 0;
        self.ensure_terminal();
    }

    fn terminal_paste_text(&mut self, text: &str) {
        let bracketed = self.terminal_parser.lock().ok().map(|parser| parser.screen().bracketed_paste()).unwrap_or(false);
        let mut bytes = Vec::new();
        if bracketed { bytes.extend_from_slice(b"\x1b[200~"); }
        bytes.extend_from_slice(text.as_bytes());
        if bracketed { bytes.extend_from_slice(b"\x1b[201~"); }
        self.terminal_write_bytes(&bytes);
    }

    fn terminal_write_bytes(&mut self, bytes: &[u8]) {
        self.ensure_terminal();
        if let Some(stdin) = &mut self.terminal_stdin {
            use std::io::Write;
            if stdin.write_all(bytes).is_err() {
                self.terminal_child = None;
                self.terminal_master = None;
                self.terminal_stdin = None;
                self.terminal_rx = None;
            } else {
                let _ = stdin.flush();
            }
        }
    }

    fn terminal_write_line(&mut self, command: &str) {
        let bytes = format!("{command}\r").into_bytes();
        self.terminal_write_bytes(&bytes);
    }

    fn terminal_select_all(&mut self) {
        let rows = self.terminal_size.0 as usize;
        let cols = self.terminal_size.1 as usize;
        if rows > 0 && cols > 0 { self.terminal_selection = Some(((0, 0), (rows - 1, cols - 1))); }
    }

    fn terminal_selected_text(&self) -> Option<String> {
        let ((start_row, start_col), (end_row, end_col)) = self.terminal_selection?;
        let parser = self.terminal_parser.lock().ok()?;
        let screen = parser.screen();
        let mut out = String::new();
        for row in start_row..=end_row {
            let first_col = if row == start_row { start_col } else { 0 };
            let last_col = if row == end_row { end_col } else { 200 };
            let mut line = String::new();
            for col in first_col..=last_col {
                if row > u16::MAX as usize || col > u16::MAX as usize { break; }
                if let Some(cell) = screen.cell(row as u16, col as u16) {
                    let contents = cell.contents();
                    if contents.is_empty() { line.push(' '); } else { line.push_str(&contents); }
                }
            }
            out.push_str(line.trim_end());
            if row != end_row { out.push('\n'); }
        }
        Some(out)
    }

    fn handle_terminal_input(&mut self, ui: &mut Ui, body: Rect) {
        let response = ui.interact(body, ui.scope_id().with("terminal-input-area"), Sense::click_and_drag());
        let grid_pos = |pos: Pos2| {
            let col = ((pos.x - body.left() - 12.0) / ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'))).floor().max(0.0) as usize;
            let row = ((pos.y - body.top() - 5.0) / 17.0).floor().max(0.0) as usize;
            (row, col)
        };
        if response.clicked() && ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
            if let Some(pos) = response.interact_pointer_pos() {
                let (row, col) = grid_pos(pos);
                let line_text = self.terminal_parser.lock().ok().map(|p| {
                    let screen = p.screen();
                    let (_, cols) = screen.size();
                    (0..cols).map(|c| screen.cell(row as u16, c).map(|cell| {
                        let s = cell.contents();
                        if s.is_empty() { " ".to_string() } else { s }
                    }).unwrap_or_else(|| " ".into())).collect::<String>()
                }).unwrap_or_default();
                let chars: Vec<char> = line_text.chars().collect();
                if col < chars.len() && !chars[col].is_whitespace() {
                    let mut s = col;
                    while s > 0 && !chars[s - 1].is_whitespace() { s -= 1; }
                    let mut e = col;
                    while e < chars.len() && !chars[e].is_whitespace() { e += 1; }
                    let token: String = chars[s..e].iter().collect::<String>()
                        .trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | ';')).to_string();
                    if token.starts_with("http://") || token.starts_with("https://") {
                        let _ = crate::quiet_command(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(&token).spawn();
                        self.notify(format!("Opened link: {token}"));
                    } else if !token.is_empty() {
                        let parts: Vec<&str> = token.split(':').collect();
                        let candidate = PathBuf::from(parts[0]);
                        let resolved = if candidate.is_file() { Some(candidate) } else {
                            let ws = self.workspace.join(parts[0]);
                            if ws.is_file() { Some(ws) } else { None }
                        };
                        if let Some(file_path) = resolved {
                            self.open_file(file_path);
                            if let Some(line_num) = parts.get(1).and_then(|n| n.parse::<usize>().ok()) {
                                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                                    tab.cursor_line = line_num.saturating_sub(1);
                                    tab.cursor_col = parts.get(2).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
                                }
                            }
                            self.notify(format!("Opened {token}"));
                        }
                    }
                }
            }
        }
        let (mouse_mode, mouse_encoding) = self.terminal_parser.lock().ok().map(|parser| {
            (parser.screen().mouse_protocol_mode(), parser.screen().mouse_protocol_encoding())
        }).unwrap_or((vt100::MouseProtocolMode::None, vt100::MouseProtocolEncoding::Default));
        let mouse_reporting = mouse_mode != vt100::MouseProtocolMode::None && !ui.input(|i| i.modifiers.shift);
        if mouse_reporting {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()).filter(|pos| body.contains(*pos)) {
                let (row, col) = grid_pos(pos);
                let left_down = ui.input(|i| i.pointer.primary_down());
                let right_down = ui.input(|i| i.pointer.secondary_down());
                if left_down != self.terminal_mouse_left_down {
                    let release = !left_down;
                    if !release || mouse_mode != vt100::MouseProtocolMode::Press {
                        let bytes = terminal_mouse_sequence(mouse_mode, mouse_encoding, 0, row, col, release);
                        self.terminal_write_bytes(&bytes);
                    }
                    self.terminal_mouse_left_down = left_down;
                }
                if right_down != self.terminal_mouse_right_down {
                    let release = !right_down;
                    if !release || mouse_mode != vt100::MouseProtocolMode::Press {
                        let bytes = terminal_mouse_sequence(mouse_mode, mouse_encoding, 2, row, col, release);
                        self.terminal_write_bytes(&bytes);
                    }
                    self.terminal_mouse_right_down = right_down;
                }
                let motion_enabled = matches!(mouse_mode, vt100::MouseProtocolMode::AnyMotion) || (matches!(mouse_mode, vt100::MouseProtocolMode::ButtonMotion) && (left_down || right_down));
                if motion_enabled && self.terminal_mouse_last_cell != Some((row, col)) {
                    let button = if left_down || right_down { 32 } else { 35 };
                    let bytes = terminal_mouse_sequence(mouse_mode, mouse_encoding, button, row, col, false);
                    self.terminal_write_bytes(&bytes);
                    self.terminal_mouse_last_cell = Some((row, col));
                }
                let delta = ui.input(|i| i.smooth_scroll_delta.y);
                if delta != 0.0 {
                    let button = if delta > 0.0 { 64 } else { 65 };
                    let bytes = terminal_mouse_sequence(mouse_mode, mouse_encoding, button, row, col, false);
                    self.terminal_write_bytes(&bytes);
                }
            }
        }
        if !mouse_reporting && (response.double_clicked() || response.triple_clicked()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let (row, col) = grid_pos(pos);
                let cols = ((body.width() - 24.0) / 7.0).floor().max(1.0) as u16;
                if row <= u16::MAX as usize {
                    if let Ok(parser) = self.terminal_parser.lock() {
                        let line = terminal_line_text(parser.screen(), row as u16, cols);
                        let chars: Vec<char> = line.chars().collect();
                        if response.triple_clicked() {
                            self.terminal_selection = Some(((row, 0), (row, chars.len().saturating_sub(1))));
                        } else if col < chars.len() {
                            let word_char = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '\\');
                            let mut start = col;
                            let mut end = col;
                            while start > 0 && chars.get(start - 1).is_some_and(|ch| word_char(*ch)) { start -= 1; }
                            while end + 1 < chars.len() && chars.get(end + 1).is_some_and(|ch| word_char(*ch)) { end += 1; }
                            if chars.get(col).is_some_and(|ch| word_char(*ch)) { self.terminal_selection = Some(((row, start), (row, end))); }
                        }
                    }
                }
            }
        }
        if !mouse_reporting && response.drag_started() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let pos = grid_pos(pos);
                self.terminal_selection = Some((pos, pos));
            }
        }
        if !mouse_reporting && response.dragged() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let pos = grid_pos(pos);
                if let Some((start, _)) = self.terminal_selection { self.terminal_selection = Some((start, pos)); }
            }
        }
        if !mouse_reporting && response.drag_stopped() {
            if let Some((start, end)) = self.terminal_selection {
                if start == end { self.terminal_selection = None; }
                else if (start.0, start.1) > (end.0, end.1) { self.terminal_selection = Some((end, start)); }
            }
        }
        if response.clicked() { self.terminal_focused = true; }
        if response.secondary_clicked() {
            self.terminal_focused = true;
            self.terminal_menu = ui.input(|i| i.pointer.interact_pos());
        }
        if response.hovered() && !mouse_reporting {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0.0 {
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    let max = parser.screen().scrollback();
                    let amount = (delta.abs() / 16.0).ceil().max(1.0) as usize;
                    if delta > 0.0 { self.terminal_scrollback = (self.terminal_scrollback + amount).min(max); }
                    else { self.terminal_scrollback = self.terminal_scrollback.saturating_sub(amount); }
                    parser.set_scrollback(self.terminal_scrollback);
                }
            }
        }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if !body.contains(pos) { self.terminal_focused = false; }
            }
        }
        if !self.terminal_focused || self.terminal_find_visible { return; }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers { ctrl: true, alt: true, ..Default::default() }, Key::R)) {
            self.terminal_recent_open = !self.terminal_recent_open;
            self.terminal_recent_selected = 0;
            return;
        }
        if self.terminal_recent_open {
            let mut events = ui.input_mut(|i| std::mem::take(&mut i.events));
            let mut picked = None;
            let mut close = false;
            let count = self.terminal_recent.len().min(12);
            events.retain(|event| {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = event {
                    {
                        match key {
                            Key::ArrowDown => { if count > 0 { self.terminal_recent_selected = (self.terminal_recent_selected + 1).min(count - 1); } return false; }
                            Key::ArrowUp => { self.terminal_recent_selected = self.terminal_recent_selected.saturating_sub(1); return false; }
                            Key::Enter => {
                                if count > 0 {
                                    let index = self.terminal_recent.len() - 1 - self.terminal_recent_selected.min(self.terminal_recent.len().saturating_sub(1));
                                    picked = self.terminal_recent.get(index).cloned();
                                }
                                close = true;
                                return false;
                            }
                            Key::Escape => { close = true; return false; }
                            _ => {}
                        }
                    }
                    let _ = modifiers;
                }
                !matches!(event, egui::Event::Text(_))
            });
            ui.input_mut(|i| i.events = events);
            if let Some(command) = picked { self.terminal_write_bytes(command.as_bytes()); }
            if close { self.terminal_recent_open = false; }
            return;
        }
        let events = ui.input(|i| i.events.clone());
        let (bracketed_paste, application_cursor) = self.terminal_parser.lock().ok().map(|parser| (parser.screen().bracketed_paste(), parser.screen().application_cursor())).unwrap_or((false, false));
        let mut bytes = Vec::new();
        for event in events {
            match event {
                egui::Event::Text(text) => bytes.extend_from_slice(text.as_bytes()),
                egui::Event::Paste(text) => {
                    if bracketed_paste { bytes.extend_from_slice(b"[200~"); }
                    bytes.extend_from_slice(text.as_bytes());
                    if bracketed_paste { bytes.extend_from_slice(b"[201~"); }
                }
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    if modifiers.shift && !modifiers.ctrl && matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End) {
                        if let Ok(parser) = self.terminal_parser.lock() {
                            let (cursor_row, cursor_col) = parser.screen().cursor_position();
                            let cursor = (cursor_row as usize, cursor_col as usize);
                            let (_, mut end) = self.terminal_selection.unwrap_or((cursor, cursor));
                            match key {
                                Key::ArrowLeft => end.1 = end.1.saturating_sub(1),
                                Key::ArrowRight => end.1 += 1,
                                Key::ArrowUp => end.0 = end.0.saturating_sub(1),
                                Key::ArrowDown => end.0 += 1,
                                Key::Home => end.1 = 0,
                                Key::End => end.1 += 80,
                                _ => {}
                            }
                            let start = self.terminal_selection.map(|(start, _)| start).unwrap_or(cursor);
                            self.terminal_selection = if (start.0, start.1) <= (end.0, end.1) { Some((start, end)) } else { Some((end, start)) };
                        }
                        continue;
                    }
                    if modifiers.ctrl {
                        if !modifiers.shift && key == Key::PageDown {
                            let count = self.terminal_sessions.len().max(self.active_terminal + 1);
                            if count > 1 { self.switch_terminal((self.active_terminal + 1) % count); }
                            continue;
                        }
                        if !modifiers.shift && key == Key::PageUp {
                            let count = self.terminal_sessions.len().max(self.active_terminal + 1);
                            if count > 1 { self.switch_terminal((self.active_terminal + count - 1) % count); }
                            continue;
                        }
                        match key {
                            Key::A if modifiers.shift => self.terminal_select_all(),
                            Key::C => {
                                let selected = self.terminal_selected_text().filter(|text| !text.is_empty());
                                if let Some(text) = selected {
                                    ui.ctx().copy_text(text);
                                } else if !modifiers.shift {
                                    bytes.push(3);
                                }
                            }
                            Key::D => bytes.push(4),
                            Key::L => bytes.extend_from_slice(b"\x0c"),
                            Key::ArrowLeft => bytes.extend_from_slice(b"\x1b[1;5D"),
                            Key::ArrowRight => bytes.extend_from_slice(b"\x1b[1;5C"),
                            Key::ArrowUp => bytes.extend_from_slice(b"\x1b[1;5A"),
                            Key::ArrowDown => bytes.extend_from_slice(b"\x1b[1;5B"),
                            Key::Backspace => bytes.push(0x17),
                            Key::ArrowLeft => bytes.extend_from_slice(b"\x1b[1;5D"),
                            Key::ArrowRight => bytes.extend_from_slice(b"\x1b[1;5C"),
                            Key::ArrowUp => bytes.extend_from_slice(b"\x1b[1;5A"),
                            Key::ArrowDown => bytes.extend_from_slice(b"\x1b[1;5B"),
                            Key::Delete => bytes.extend_from_slice(b"\x1b[3;5~"),
                            Key::Insert => {
                                let copied = self.terminal_selected_text().filter(|text| !text.is_empty()).or_else(|| {
                                    self.terminal_parser.lock().ok().map(|parser| parser.screen().contents())
                                });
                                if let Some(text) = copied { ui.ctx().copy_text(text); }
                            }
                            Key::V => {
                                if let Ok(mut clipboard) = arboard::Clipboard::new() {
                                    if let Ok(text) = clipboard.get_text() {
                                        if bracketed_paste { bytes.extend_from_slice(b"[200~"); }
                                        bytes.extend_from_slice(text.as_bytes());
                                        if bracketed_paste { bytes.extend_from_slice(b"[201~"); }
                                    }
                                }
                            }
                            _ => {}
                        }
                    } else {
                        if modifiers.alt {
                            match key {
                                Key::ArrowLeft => bytes.extend_from_slice(b"\x1b[1;3D"),
                                Key::ArrowRight => bytes.extend_from_slice(b"\x1b[1;3C"),
                                Key::ArrowUp => bytes.extend_from_slice(b"\x1b[1;3A"),
                                Key::ArrowDown => bytes.extend_from_slice(b"\x1b[1;3B"),
                                Key::Backspace => bytes.extend_from_slice(b"\x1b\x7f"),
                                _ => {}
                            }
                            if !bytes.is_empty() { continue; }
                        }
                        match key {
                            Key::Enter => bytes.push(b'\r'),
                            Key::Backspace => bytes.push(0x7f),
                            Key::Tab => bytes.push(b'\t'),
                            Key::ArrowUp => bytes.extend_from_slice(if application_cursor { b"\x1bOA".as_slice() } else { b"\x1b[A".as_slice() }),
                            Key::ArrowDown => bytes.extend_from_slice(if application_cursor { b"\x1bOB".as_slice() } else { b"\x1b[B".as_slice() }),
                            Key::ArrowRight => bytes.extend_from_slice(if application_cursor { b"\x1bOC".as_slice() } else { b"\x1b[C".as_slice() }),
                            Key::ArrowLeft => bytes.extend_from_slice(if application_cursor { b"\x1bOD".as_slice() } else { b"\x1b[D".as_slice() }),
                            Key::Home => bytes.extend_from_slice(if application_cursor { b"\x1bOH".as_slice() } else { b"\x1b[H".as_slice() }),
                            Key::End => bytes.extend_from_slice(if application_cursor { b"\x1bOF".as_slice() } else { b"\x1b[F".as_slice() }),
                            Key::Insert if modifiers.shift => {
                                if let Ok(mut clipboard) = arboard::Clipboard::new() {
                                    if let Ok(text) = clipboard.get_text() { self.terminal_paste_text(&text); }
                                }
                            }
                            Key::Delete => bytes.extend_from_slice(b"\x1b[3~"),
                            Key::PageUp => bytes.extend_from_slice(b"\x1b[5~"),
                            Key::PageDown => bytes.extend_from_slice(b"\x1b[6~"),
                            Key::Escape => bytes.push(0x1b),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if !bytes.is_empty() { self.terminal_write_bytes(&bytes); }
    }

    fn draw_terminal_menu(&mut self, ui: &mut Ui, body: Rect) {
        let Some(pos) = self.terminal_menu else { return; };
        let entries = [("Copy", "copy"), ("Select All", "select-all"), ("Paste", "paste"), ("Find", "find"), ("Clear", "clear"), ("Restart Terminal", "restart"), ("Split Terminal", "split"), ("Kill Terminal", "kill")];
        let width = 170.0;
        let height = entries.len() as f32 * 24.0 + 9.0;
        let menu = Rect::from_min_size(Pos2::new(pos.x.min(body.right() - width - 4.0), pos.y.min(body.bottom() - height - 4.0)), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(menu, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(menu, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut action = None;
        for (index, (label, id)) in entries.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(menu.left() + 3.0, menu.top() + 4.0 + index as f32 * 24.0), Vec2::new(menu.width() - 6.0, 23.0));
            let response = Self::hover_response(ui, row, &format!("terminal-menu-{id}"));
            Self::paint_hover(ui, &response, row, 3, 0x16);
            p.text(row.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, *label, font(11.0), FG());
            if response.clicked() { action = Some(*id); }
        }
        if let Some(action) = action {
            match action {
                "copy" => {
                    if let Some(text) = self.terminal_selected_text().filter(|text| !text.is_empty()) { ui.ctx().copy_text(text); }
                }
                "select-all" => self.terminal_select_all(),
                "paste" => {
                    if let Ok(mut clipboard) = arboard::Clipboard::new() {
                        if let Ok(text) = clipboard.get_text() { self.terminal_paste_text(&text); }
                    }
                }
                "find" => {
                    self.terminal_find_visible = true;
                    self.terminal_find_focus = true;
                }
                "clear" => {
                    if let Ok(mut parser) = self.terminal_parser.lock() { parser.process(b"\x1b[2J\x1b[H"); }
                    self.terminal_write_bytes(b"\x0c");
                }
                "restart" => self.restart_terminal(),
                "split" => {
                    if self.terminal_sessions.iter().filter(|stored| stored.is_some()).count() == 0 && self.terminal_sessions.len() <= 1 {
                        self.create_terminal();
                        self.terminal_split = true;
                    } else { self.terminal_split = !self.terminal_split; }
                }
                "kill" => self.kill_active_terminal(),
                _ => {}
            }
            self.terminal_menu = None;
        } else if ui.input(|i| i.key_pressed(Key::Escape)) { self.terminal_menu = None; }
        else if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !menu.contains(pointer) { self.terminal_menu = None; }
            }
        }
    }

    fn draw_bottom_panel(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let card_radius = CornerRadius::same(FLOATING_PANEL_RADIUS);
        p.rect_filled(rect, card_radius, BG());
        p.rect_stroke(rect, card_radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let total_problems: usize = [&self.lsp_diagnostics, &self.task_diagnostics, &self.extension_diagnostics]
            .iter()
            .flat_map(|m| m.values())
            .map(|v| v.len())
            .sum();
        let tabs = ["Problems", "Output", "Debug Console", "Terminal", "Ports"];
        let mut x = rect.left() + 18.0;
        let mut clicked_tab = None;
        for (i, label) in tabs.iter().enumerate() {
            let text_w = ui.fonts_mut(|f| f.layout_no_wrap((*label).to_string(), font(11.0), FG()).size().x);
            let badge_text = if i == 0 && total_problems > 0 { Some(total_problems.to_string()) } else { None };
            let badge_w = badge_text.as_ref().map(|t| (t.len() as f32 * 6.0 + 10.0).max(18.0) + 6.0).unwrap_or(0.0);
            let width = text_w + badge_w + 10.0;
            let rr = Rect::from_min_size(Pos2::new(x - 6.0, rect.top() + 6.0), Vec2::new(width + 6.0, 29.0));
            let response = Self::hover_response(ui, rr, &format!("bottom-tab-{label}"));
            if response.clicked() { clicked_tab = Some(i); }
            let active = i == self.bottom_tab;
            p.text(Pos2::new(x, rect.top() + 19.0), Align2::LEFT_CENTER, *label, font(11.0), if active { FG() } else { FG_DIM() });
            if let Some(bt) = badge_text {
                let bw = (bt.len() as f32 * 6.0 + 10.0).max(18.0);
                let br = Rect::from_center_size(Pos2::new(x + text_w + 5.0 + bw * 0.5, rect.top() + 19.0), Vec2::new(bw, 16.0));
                p.rect_filled(br, CornerRadius::same(8), Color32::from_rgb(0x4d, 0x4d, 0x4d));
                p.text(br.center(), Align2::CENTER_CENTER, bt, font(9.5), FG_BRIGHT());
            }
            if active {
                p.line_segment([Pos2::new(x - 2.0, rect.top() + 34.0), Pos2::new(x + text_w + badge_w + 2.0, rect.top() + 34.0)], Stroke::new(1.0, ACCENT()));
            }
            x += width + 12.0;
        }
        if let Some(tab) = clicked_tab { self.bottom_tab = tab; }
        if self.bottom_tab == 0 {
            let filter_w = 210.0_f32.min((rect.right() - x - 120.0).max(0.0));
            if filter_w >= 80.0 {
                let filter_rect = Rect::from_min_size(Pos2::new(rect.right() - 108.0 - filter_w, rect.top() + 8.0), Vec2::new(filter_w, 22.0));
                p.rect_filled(filter_rect, CornerRadius::same(3), PANEL_ALT());
                p.rect_stroke(filter_rect, CornerRadius::same(3), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                ui.scope_builder(UiBuilder::new().max_rect(filter_rect.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.problems_filter).frame(Frame::NONE).margin(Margin::ZERO).font(font(10.5)).text_color(FG()).hint_text("Filter (e.g. text, **/*.rs)"));
                });
            }
            let collapse_rect = Rect::from_center_size(Pos2::new(rect.right() - 83.0, rect.top() + 19.0), Vec2::splat(24.0));
            if Self::draw_icon_button(ui, collapse_rect, icons::COLLAPSE_ALL, "problems-collapse-all", false) {
                for diagnostics in [&self.lsp_diagnostics, &self.task_diagnostics, &self.extension_diagnostics] {
                    for path in diagnostics.keys() { self.problems_collapsed.insert(path.clone()); }
                }
            }
        }
        if self.bottom_tab == 3 {
            let new_terminal = Rect::from_center_size(Pos2::new(rect.right() - 164.0, rect.top() + 19.0), Vec2::splat(24.0));
            let new_response = ui.interact(new_terminal, ui.scope_id().with("terminal-new-hit"), Sense::click());
            if Self::draw_icon_button(ui, new_terminal, icons::ADD, "terminal-new", false) { self.create_terminal(); }
            if new_response.secondary_clicked() { self.terminal_profile_menu_open = !self.terminal_profile_menu_open; }
            let profile_button = Rect::from_center_size(Pos2::new(rect.right() - 136.0, rect.top() + 19.0), Vec2::splat(24.0));
            if Self::draw_icon_button(ui, profile_button, icons::CHEVRON_DOWN, "terminal-profile-open", false) { self.terminal_profile_menu_open = !self.terminal_profile_menu_open; }
            if self.terminal_profile_menu_open {
                let profiles = available_terminal_profiles();
                let menu = Rect::from_min_size(Pos2::new(new_terminal.left() - 110.0, rect.top() + 39.0), Vec2::new(170.0, profiles.len() as f32 * 24.0 + 9.0));
                p.rect_filled(menu, CornerRadius::same(4), PANEL_ALT());
                p.rect_stroke(menu, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                for (index, shell) in profiles.iter().enumerate() {
                    let row = Rect::from_min_size(Pos2::new(menu.left() + 3.0, menu.top() + 4.0 + index as f32 * 24.0), Vec2::new(menu.width() - 6.0, 23.0));
                    let response = Self::hover_response(ui, row, &format!("terminal-profile-{shell}"));
                    Self::paint_hover(ui, &response, row, 3, 0x16);
                    p.text(row.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, terminal_shell_name(shell), font(11.0), FG());
                    if response.clicked() {
                        self.create_terminal_with_shell(shell.clone());
                        self.terminal_profile_menu_open = false;
                    }
                }
                if ui.input(|i| i.key_pressed(Key::Escape)) { self.terminal_profile_menu_open = false; }
            }
            let split_terminal = Rect::from_center_size(Pos2::new(rect.right() - 106.0, rect.top() + 19.0), Vec2::splat(24.0));
            if Self::draw_icon_button(ui, split_terminal, icons::SPLIT_HORIZONTAL, "terminal-split", self.terminal_split) {
                if self.terminal_sessions.iter().filter(|stored| stored.is_some()).count() == 0 && self.terminal_sessions.len() <= 1 {
                    self.create_terminal();
                    self.terminal_split = true;
                } else {
                    self.terminal_split = !self.terminal_split;
                }
            }
            let clear_terminal = Rect::from_center_size(Pos2::new(rect.right() - 76.0, rect.top() + 19.0), Vec2::splat(24.0));
            if Self::draw_icon_button(ui, clear_terminal, icons::CLEAR_ALL, "terminal-clear", false) {
                if let Ok(mut parser) = self.terminal_parser.lock() { parser.process(b"\x1b[2J\x1b[H"); }
                self.terminal_write_bytes(b"\x0c");
            }
        }
        let chevron_rect = Rect::from_center_size(Pos2::new(rect.right() - 53.0, rect.top() + 19.0), Vec2::splat(24.0));
        if Self::draw_icon_button(ui, chevron_rect, icons::CHEVRON_UP, "panel-maximize", false) {
            self.panel_height = if self.panel_height > 240.0 { 170.0 } else { 320.0 };
        }
        let close_rect = Rect::from_center_size(Pos2::new(rect.right() - 23.0, rect.top() + 19.0), Vec2::splat(24.0));
        if Self::draw_icon_button(ui, close_rect, icons::CLOSE, "panel-close", false) {
            self.panel_visible = false;
        }
        let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 38.0), rect.max);
        if self.bottom_tab == 3 {
            let terminal_count = self.terminal_sessions.len();
            let terminal_list_width = if terminal_count <= 1 { 34.0 } else { 148.0_f32.min(body.width() * 0.28) };
            let terminal_body = Rect::from_min_max(body.min, Pos2::new(body.right() - terminal_list_width, body.bottom()));
            let other_index = if self.terminal_split {
                (0..self.terminal_sessions.len()).find(|index| *index != self.active_terminal && self.terminal_sessions.get(*index).is_some_and(|stored| stored.is_some()))
            } else { None };
            let (active_terminal_body, inactive_terminal_body) = if let Some(other) = other_index {
                let half = terminal_body.width() * 0.5;
                let active_rect = Rect::from_min_max(terminal_body.min, Pos2::new(terminal_body.left() + half, terminal_body.bottom()));
                let other_rect = Rect::from_min_max(Pos2::new(active_rect.right() + 1.0, terminal_body.top()), terminal_body.max);
                let hit = ui.interact(other_rect, ui.scope_id().with(("terminal-split-focus", other)), Sense::click());
                if hit.clicked() { self.switch_terminal(other); }
                (active_rect, Some(other_rect))
            } else { (terminal_body, None) };
            let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
            let row_h = 17.0;
            let rows = ((active_terminal_body.height() - 9.0) / row_h).floor().max(1.0) as u16;
            let cols = ((active_terminal_body.width() - 24.0) / char_w).floor().max(1.0) as u16;
            self.resize_terminal(rows, cols);
            self.handle_terminal_input(ui, active_terminal_body);
            if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| active_terminal_body.contains(pos))) {
                let scroll_lines = (ui.input(|i| i.smooth_scroll_delta.y) / 18.0).round() as isize;
                if scroll_lines != 0 {
                    if let Ok(mut parser) = self.terminal_parser.lock() {
                        let current = parser.screen().scrollback();
                        let next = if scroll_lines > 0 { current + scroll_lines as usize } else { current.saturating_sub((-scroll_lines) as usize) };
                        parser.set_scrollback(next);
                    }
                }
            }
            if let Some(other_rect) = inactive_terminal_body {
                vline(&p, terminal_body, other_rect.left() - 0.5, BORDER());
                if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| other_rect.contains(pos))) {
                    let scroll_lines = (ui.input(|i| i.smooth_scroll_delta.y) / 18.0).round() as isize;
                    if scroll_lines != 0 {
                        if let Some(stored) = other_index.and_then(|index| self.terminal_sessions.get_mut(index)).and_then(|stored| stored.as_mut()) {
                            if let Ok(mut parser) = stored.parser.lock() {
                                let current = parser.screen().scrollback();
                                let next = if scroll_lines > 0 { current + scroll_lines as usize } else { current.saturating_sub((-scroll_lines) as usize) };
                                parser.set_scrollback(next);
                            }
                        }
                    }
                }
            }
            if ui.input(|i| i.modifiers.ctrl && i.pointer.primary_clicked()) {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()).filter(|pos| active_terminal_body.contains(*pos)) {
                    let row = ((pos.y - active_terminal_body.top() - 5.0) / 17.0).floor().max(0.0) as u16;
                    let col = ((pos.x - active_terminal_body.left() - 12.0) / 7.0).floor().max(0.0) as usize;
                    let cols = ((active_terminal_body.width() - 24.0) / 7.0).floor().max(1.0) as u16;
                    let line_text = self.terminal_parser.lock().ok().map(|parser| terminal_line_text(parser.screen(), row, cols)).unwrap_or_default();
                    let url = url_spans(&line_text).into_iter().find(|(start, end, _)| col >= *start && col < *end).map(|(_, _, url)| url);
                    if let Some(url) = url {
                        #[cfg(windows)]
                        let _ = crate::quiet_command("cmd").args(["/C", "start", "", &url]).spawn();
                        #[cfg(target_os = "macos")]
                        let _ = crate::quiet_command("open").arg(&url).spawn();
                        #[cfg(all(unix, not(target_os = "macos")))]
                        let _ = crate::quiet_command("xdg-open").arg(&url).spawn();
                    } else {
                        let mut file_target = None;
                        let chars: Vec<char> = line_text.chars().collect();
                        if col < chars.len().max(1) {
                            let mut start = col.min(chars.len().saturating_sub(1));
                            let mut end = start;
                            while start > 0 && !chars[start - 1].is_whitespace() { start -= 1; }
                            while end < chars.len() && !chars[end].is_whitespace() { end += 1; }
                            let token: String = chars[start..end].iter().collect();
                            let token = token.trim_matches(|ch| matches!(ch, '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';'));
                            let mut parts = token.split(':');
                            let file_part = parts.next().unwrap_or("");
                            let line_number = parts.next().and_then(|part| part.parse::<usize>().ok());
                            if !file_part.is_empty() && (file_part.contains('/') || file_part.contains('.')) {
                                let path = PathBuf::from(file_part);
                                let path = if path.is_absolute() { path } else if self.terminal_cwd.join(&path).exists() { self.terminal_cwd.join(&path) } else { self.workspace.join(&path) };
                                if path.is_file() { file_target = Some((path, line_number)); }
                            }
                        }
                        if let Some((path, line_number)) = file_target {
                            self.open_file(path);
                            if let Some(line_number) = line_number {
                                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                                    tab.cursor_line = line_number.saturating_sub(1);
                                    tab.cursor_col = 0;
                                }
                                self.editor_scroll_target = Some((line_number.saturating_sub(1) as f32 * editor_line_height() - 95.0).max(0.0));
                            }
                        }
                    }
                }
            }
            let cursor_blinking = self.custom_setting("terminal.integrated.cursorBlinking", true);
            {
                let cols = ((active_terminal_body.width() - 24.0) / 7.0).floor().max(1.0) as u16;
                let parser = self.terminal_parser.clone();
                let mut verified = Vec::new();
                if let Ok(parser) = parser.lock() {
                    let rows_total = parser.screen().size().0;
                    for entry in self.terminal_commands.iter_mut() {
                        if entry.2.trim().is_empty() { continue; }
                        let needle = entry.2.trim_end().to_string();
                        let mut found = None;
                        for delta in 0..=8u16 {
                            let Some(row) = entry.0.checked_sub(delta) else { break; };
                            let line = terminal_line_text(parser.screen(), row, cols);
                            if line.trim_end().starts_with(&needle) { found = Some(row); break; }
                        }
                        if let Some(row) = found {
                            entry.0 = row;
                            if row < rows_total { verified.push(entry.clone()); }
                        }
                    }
                }
                self.terminal_commands.retain(|entry| verified.iter().any(|v| v.0 == entry.0 && v.2 == entry.2));
                let term_font_size = self.num_setting("terminal.integrated.fontSize", 13.0).clamp(9.0, 28.0);
                let term_cursor_style = self.str_setting("terminal.integrated.cursorStyle", "block");
                let terminal_char_w = ui.fonts_mut(|f| f.glyph_width(&mono(term_font_size), 'm'));
                let shell_int = self.custom_setting("terminal.integrated.shellIntegration.enabled", true);
                let empty_cmds: Vec<(u16, i32, String)> = Vec::new();
                let cmds_ref = if shell_int { &self.terminal_commands } else { &empty_cmds };
                paint_terminal_surface(&p, terminal_char_w, term_font_size, &term_cursor_style, &self.terminal_parser, active_terminal_body, self.terminal_focused, cursor_blinking, self.terminal_selection, self.terminal_find_visible.then_some((self.terminal_find_query.as_str(), self.terminal_find_match)), cmds_ref);
                if let Ok(mut parser) = self.terminal_parser.lock() {
                    let saved = parser.screen().scrollback();
                    parser.set_scrollback(usize::MAX / 2);
                    let total = parser.screen().scrollback();
                    parser.set_scrollback(saved);
                    if total > 0 {
                        let rows = ((active_terminal_body.height() - 9.0) / 17.0).floor().max(1.0) as usize;
                        let visible_frac = rows as f32 / (rows + total) as f32;
                        let track_h = active_terminal_body.height() - 4.0;
                        let thumb_h = (track_h * visible_frac).max(14.0);
                        let scroll_frac = if total > 0 { 1.0 - saved as f32 / total as f32 } else { 1.0 };
                        let thumb_y = active_terminal_body.top() + 2.0 + (track_h - thumb_h) * scroll_frac;
                        let thumb = Rect::from_min_size(Pos2::new(active_terminal_body.right() - 7.0, thumb_y), Vec2::new(5.0, thumb_h));
                        p.rect_filled(thumb, CornerRadius::same(2), Color32::from_rgba_unmultiplied(168, 169, 170, 100));
                    }
                }
            }
            if self.terminal_find_visible {
                let find_rect = Rect::from_min_size(Pos2::new(active_terminal_body.right() - 310.0, active_terminal_body.top() + 4.0), Vec2::new(300.0, 29.0));
                p.rect_filled(find_rect, CornerRadius::same(4), PANEL_ALT());
                p.rect_stroke(find_rect, CornerRadius::same(4), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
                let input = Rect::from_min_size(Pos2::new(find_rect.left() + 7.0, find_rect.top() + 4.0), Vec2::new(150.0, 21.0));
                let edit = egui::TextEdit::singleline(&mut self.terminal_find_query)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .font(mono(10.5))
                    .text_color(FG())
                    .hint_text("Find")
                    .desired_width(input.width());
                let output = ui.scope_builder(UiBuilder::new().max_rect(input).layout(Layout::left_to_right(Align::Center)), |ui| ui.add(edit)).inner;
                if self.terminal_find_focus {
                    ui.memory_mut(|memory| memory.request_focus(output.id));
                    self.terminal_find_focus = false;
                }
                let match_count = if let Ok(parser) = self.terminal_parser.lock() {
                    terminal_find_count(parser.screen(), rows, cols, &self.terminal_find_query)
                } else { 0 };
                if match_count == 0 { self.terminal_find_match = 0; }
                else if self.terminal_find_match >= match_count { self.terminal_find_match %= match_count; }
                let label = if self.terminal_find_query.is_empty() { String::new() } else if match_count == 0 { "No results".to_string() } else { format!("{} of {}", self.terminal_find_match + 1, match_count) };
                p.text(Pos2::new(find_rect.left() + 164.0, find_rect.center().y), Align2::LEFT_CENTER, label, font(9.5), FG_DIM());
                let previous = Rect::from_center_size(Pos2::new(find_rect.right() - 78.0, find_rect.center().y), Vec2::splat(22.0));
                let next = Rect::from_center_size(Pos2::new(find_rect.right() - 52.0, find_rect.center().y), Vec2::splat(22.0));
                let close = Rect::from_center_size(Pos2::new(find_rect.right() - 21.0, find_rect.center().y), Vec2::splat(22.0));
                let mut direction = 0isize;
                if Self::draw_icon_button(ui, previous, icons::CHEVRON_UP, "terminal-find-previous", false) { direction = -1; }
                if Self::draw_icon_button(ui, next, icons::CHEVRON_DOWN, "terminal-find-next", false) { direction = 1; }
                if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::F3)) {
                    direction = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                }
                if direction != 0 && match_count > 0 {
                    self.terminal_find_match = (self.terminal_find_match + match_count + if direction < 0 { match_count - 1 } else { 1 }) % match_count;
                }
                if Self::draw_icon_button(ui, close, icons::CLOSE, "terminal-find-close", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.terminal_find_visible = false;
                }
                ui.ctx().request_repaint();
            }
            self.draw_terminal_menu(ui, terminal_body);
            if self.terminal_recent_open {
                let entries: Vec<String> = self.terminal_recent.iter().rev().take(12).cloned().collect();
                let width = (terminal_body.width() - 200.0).clamp(300.0, 620.0);
                let row_h2 = 22.0;
                let height = entries.len().max(1) as f32 * row_h2 + 34.0;
                let x = terminal_body.left() + (terminal_body.width() - width) / 2.0;
                let popup = Rect::from_min_size(Pos2::new(x, terminal_body.top() + 2.0), Vec2::new(width, height));
                p.rect_filled(popup, CornerRadius::same(5), PANEL_ALT());
                p.rect_stroke(popup, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                p.text(popup.left_top() + Vec2::new(12.0, 16.0), Align2::LEFT_CENTER, "Select a command to run", font(11.0), FG_DIM());
                let mut chosen = None;
                for (index, command) in entries.iter().enumerate() {
                    let row = Rect::from_min_size(Pos2::new(popup.left() + 4.0, popup.top() + 28.0 + index as f32 * row_h2), Vec2::new(popup.width() - 8.0, row_h2 - 1.0));
                    let response = Self::hover_response(ui, row, &format!("terminal-recent-{index}"));
                    if index == self.terminal_recent_selected {
                        p.rect_filled(row, CornerRadius::same(3), ACTIVE());
                    } else {
                        Self::paint_hover(ui, &response, row, 3, 0x12);
                        if response.hovered() { self.terminal_recent_selected = index; }
                    }
                    if response.clicked() { chosen = Some(command.clone()); }
                    p.text(row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, command.chars().take(90).collect::<String>(), mono(11.0), FG());
                }
                if entries.is_empty() {
                    p.text(popup.left_top() + Vec2::new(12.0, 42.0), Align2::LEFT_CENTER, "No recently used commands", font(11.0), FG_DIM());
                }
                if let Some(command) = chosen {
                    self.terminal_write_bytes(command.as_bytes());
                    self.terminal_recent_open = false;
                }
                if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        if !popup.contains(pos) { self.terminal_recent_open = false; }
                    }
                }
            }
            if let (Some(other), Some(other_rect)) = (other_index, inactive_terminal_body) {
                let term_font_size = self.num_setting("terminal.integrated.fontSize", 13.0).clamp(9.0, 28.0);
                let term_cursor_style = self.str_setting("terminal.integrated.cursorStyle", "block");
                if let Some(stored) = self.terminal_sessions.get_mut(other).and_then(|stored| stored.as_mut()) {
                    let rows = ((other_rect.height() - 9.0) / row_h).floor().max(1.0) as u16;
                    let cols = ((other_rect.width() - 24.0) / char_w).floor().max(1.0) as u16;
                    if rows > 0 && cols > 0 && stored.size != (rows, cols) {
                        stored.size = (rows, cols);
                        if let Ok(mut parser) = stored.parser.lock() { parser.set_size(rows, cols); }
                        if let Some(master) = &stored.master {
                            let _ = master.resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
                        }
                    }
                    let inactive_char_w = ui.fonts_mut(|f| f.glyph_width(&mono(term_font_size), 'm'));
                    paint_terminal_surface(&p, inactive_char_w, term_font_size, &term_cursor_style, &stored.parser, other_rect, false, cursor_blinking, None, None, &stored.commands);
                }
            }
            let list = Rect::from_min_max(Pos2::new(body.right() - terminal_list_width, body.top()), body.max);
            p.rect_filled(list, CornerRadius::ZERO, PANEL_ALT());
            vline(&p, list, list.left() + 0.5, BORDER());
            let count = if self.terminal_explicitly_closed { 0 } else { self.terminal_sessions.len().max(self.active_terminal + 1).max(1) };
            if count == 0 { p.text(list.left_top() + Vec2::new(14.0, 20.0), Align2::LEFT_CENTER, "No terminals", font(10.5), FG_DIM()); }
            let mut switch_to = None;
            let mut kill_terminal = None;
            for index in 0..count {
                let row = Rect::from_min_size(Pos2::new(list.left() + 4.0, list.top() + 6.0 + index as f32 * 25.0), Vec2::new(list.width() - 8.0, 23.0));
                let response = Self::hover_response(ui, row, &format!("terminal-session-{index}"));
                if index == self.active_terminal {
                    p.rect_filled(row, CornerRadius::same(3), ACTIVE());
                } else {
                    Self::paint_hover(ui, &response, row, 3, 0x12);
                }
                let shell = if index == self.active_terminal {
                    self.terminal_shell.clone()
                } else {
                    self.terminal_sessions.get(index).and_then(|stored| stored.as_ref()).map(|stored| stored.shell.clone()).unwrap_or_else(default_terminal_shell)
                };
                let shell_name = terminal_shell_name(&shell);
                let title = if index == self.active_terminal {
                    self.terminal_parser.lock().ok().map(|parser| parser.screen().title().to_string())
                } else {
                    self.terminal_sessions.get(index).and_then(|stored| stored.as_ref()).and_then(|stored| stored.parser.lock().ok().map(|parser| parser.screen().title().to_string()))
                }.unwrap_or_default();
                let label = if title.trim().is_empty() { shell_name } else { title };
                let row_fg = if index == self.active_terminal { FG() } else { FG_DIM() };
                let narrow_list = list.width() < 60.0;
                if narrow_list {
                    p.text(row.center(), Align2::CENTER_CENTER, icons::TERMINAL.to_string(), font(11.0), row_fg);
                } else {
                    p.text(row.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, icons::TERMINAL.to_string(), font(11.0), row_fg);
                    p.text(row.left_center() + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, label.chars().take(24).collect::<String>(), font(11.0), row_fg);
                }
                if response.clicked() { switch_to = Some(index); }
                let kill = Rect::from_center_size(row.right_center() + Vec2::new(-13.0, 0.0), Vec2::splat(18.0));
                let kill_response = Self::hover_response(ui, kill, &format!("terminal-kill-{index}"));
                Self::paint_hover(ui, &kill_response, kill, 3, 0x18);
                if response.hovered() || kill_response.hovered() || index == self.active_terminal { p.text(kill.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(10.0), FG_DIM()); }
                if kill_response.clicked() { kill_terminal = Some(index); }
            }
            if let Some(index) = kill_terminal { self.kill_terminal_at(index); }
            else if let Some(index) = switch_to { self.switch_terminal(index); }
        } else {
            let input_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 28.0), rect.max);
            let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 38.0), Pos2::new(rect.right(), input_rect.top()));
            if self.bottom_tab == 2 {
                let input_body = input_rect.shrink2(Vec2::new(12.0, 4.0));
                p.rect_filled(input_rect, CornerRadius::ZERO, BG());
                p.text(input_body.left_center() + Vec2::new(2.0, 0.0), Align2::LEFT_CENTER, ">", mono(11.5), FG_DIM());
                let mut submit = false;
                let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_max(input_body.left_top() + Vec2::new(16.0, 0.0), input_body.max)), |ui| {
                    let response = ui.add(egui::TextEdit::singleline(&mut self.debug_console_input).frame(Frame::NONE).margin(Margin::ZERO).font(mono(11.5)).text_color(FG()).hint_text("Evaluate expression"));
                    if response.lost_focus() && enter_pressed { submit = true; }
                });
                if submit && !self.debug_console_input.trim().is_empty() {
                    let expression = self.debug_console_input.trim().to_string();
                    self.output_log.push(format!("> {expression}"));
                    if let Some(client) = &mut self.debug_client {
                        let token = client.evaluate(&expression);
                        self.debug_eval_requests.insert(token, expression);
                    } else if let Some(client) = &mut self.dap_client {
                        client.evaluate(&expression, self.dap_frame_id);
                    } else { self.output_log.push("No active debug session.".into()); }
                    self.debug_console_input.clear();
                }
            }
            if self.bottom_tab == 0 {
                let problems_body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 38.0), rect.max);
                let filter_q = self.problems_filter.trim().to_lowercase();
                let mut grouped: std::collections::BTreeMap<PathBuf, Vec<(usize, usize, String, u64)>> = std::collections::BTreeMap::new();
                for diagnostics in [&self.lsp_diagnostics, &self.task_diagnostics, &self.extension_diagnostics] {
                    for (path, diagnostics) in diagnostics {
                        let rel_lower = path.strip_prefix(&self.workspace).unwrap_or(path).to_string_lossy().to_lowercase();
                        for (line, col, _, _, message, severity) in diagnostics {
                            if !filter_q.is_empty() && !message.to_lowercase().contains(&filter_q) && !rel_lower.contains(&filter_q) {
                                continue;
                            }
                            grouped.entry(path.clone()).or_default().push((*line, *col, message.clone(), *severity));
                        }
                    }
                }
                for list in grouped.values_mut() { list.sort_by_key(|(line, col, _, _)| (*line, *col)); }
                if grouped.is_empty() {
                    let empty_msg = if filter_q.is_empty() {
                        "No problems have been detected in the workspace."
                    } else {
                        "No results found with provided filter criteria."
                    };
                    p.text(problems_body.left_top() + Vec2::new(18.0, 8.0), Align2::LEFT_TOP, empty_msg, font(11.5), FG_DIM());
                } else {
                    let mut total_h = 8.0f32;
                    for (path, items) in &grouped {
                        total_h += 22.0;
                        if !self.problems_collapsed.contains(path) {
                            total_h += items.len() as f32 * 21.0;
                        }
                    }
                    let max_scroll = (total_h - problems_body.height()).max(0.0);
                    if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| problems_body.contains(pos))) {
                        let delta = ui.input(|i| i.smooth_scroll_delta.y);
                        if delta.abs() > 0.0 { self.problems_scroll -= delta; }
                    }
                    self.problems_scroll = self.problems_scroll.clamp(0.0, max_scroll);
                    let pp = ui.painter().with_clip_rect(problems_body.intersect(ui.clip_rect()));
                    let mut y = problems_body.top() + 4.0 - self.problems_scroll;
                    let mut open_problem = None;
                    let mut toggle_file = None;
                    for (path, items) in &grouped {
                        let header = Rect::from_min_size(Pos2::new(problems_body.left() + 6.0, y), Vec2::new(problems_body.width() - 12.0, 22.0));
                        let collapsed = self.problems_collapsed.contains(path);
                        if header.bottom() >= problems_body.top() && header.top() <= problems_body.bottom() {
                            let hresp = Self::hover_response(ui, header.intersect(problems_body), &format!("problem-file-{path:?}"));
                            Self::paint_hover(ui, &hresp, header, 3, 0x10);
                            if hresp.clicked() { toggle_file = Some(path.clone()); }
                            pp.text(header.left_center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, if collapsed { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN }.to_string(), font(10.0), FG_DIM());
                            let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                            let (ficon, fcolor) = file_icon(&name);
                            pp.text(header.left_center() + Vec2::new(24.0, 0.0), Align2::CENTER_CENTER, ficon.to_string(), seti_font(14.0), fcolor);
                            pp.text(header.left_center() + Vec2::new(38.0, 0.0), Align2::LEFT_CENTER, name.clone(), bold(11.5), FG());
                            let name_w = ui.fonts_mut(|f| f.layout_no_wrap(name, bold(11.5), FG()).size().x);
                            let parent = path.parent().map(|par| par.strip_prefix(&self.workspace).unwrap_or(par).to_string_lossy().to_string()).unwrap_or_default();
                            let mut badge_x = header.left() + 38.0 + name_w + 8.0;
                            if !parent.is_empty() && parent != "." {
                                pp.text(Pos2::new(badge_x, header.center().y), Align2::LEFT_CENTER, parent.clone(), font(10.5), FG_DIM());
                                badge_x += ui.fonts_mut(|f| f.layout_no_wrap(parent, font(10.5), FG_DIM()).size().x) + 8.0;
                            }
                            let ctext = items.len().to_string();
                            let bw = (ctext.len() as f32 * 6.0 + 10.0).max(18.0);
                            let br = Rect::from_center_size(Pos2::new(badge_x + bw * 0.5, header.center().y), Vec2::new(bw, 15.0));
                            pp.rect_filled(br, CornerRadius::same(7), Color32::from_rgb(0x4d, 0x4d, 0x4d));
                            pp.text(br.center(), Align2::CENTER_CENTER, ctext, font(9.5), FG_BRIGHT());
                        }
                        y += 22.0;
                        if collapsed { continue; }
                        for (idx, (line, col, message, severity)) in items.iter().enumerate() {
                            let row = Rect::from_min_size(Pos2::new(problems_body.left() + 6.0, y), Vec2::new(problems_body.width() - 12.0, 21.0));
                            if row.bottom() >= problems_body.top() && row.top() <= problems_body.bottom() {
                                let response = Self::hover_response(ui, row.intersect(problems_body), &format!("problem-{path:?}-{idx}"));
                                Self::paint_hover(ui, &response, row, 2, 0x10);
                                let color = if *severity == 1 { Color32::from_rgb(0xf1, 0x4c, 0x4c) } else { Color32::from_rgb(0xcc, 0xa7, 0x00) };
                                pp.text(row.left_center() + Vec2::new(34.0, 0.0), Align2::CENTER_CENTER, if *severity == 1 { icons::ERROR } else { icons::WARNING }.to_string(), font(12.0), color);
                                let loc = format!("[Ln {}, Col {}]", line + 1, col + 1);
                                let max_chars = (((row.width() - 165.0) / 6.5).max(16.0)) as usize;
                                let msg_text = if message.chars().count() > max_chars {
                                    format!("{}…", message.chars().take(max_chars.saturating_sub(1)).collect::<String>())
                                } else { message.clone() };
                                pp.text(row.left_center() + Vec2::new(50.0, 0.0), Align2::LEFT_CENTER, msg_text.clone(), font(11.5), FG());
                                let msg_w = ui.fonts_mut(|f| f.layout_no_wrap(msg_text, font(11.5), FG()).size().x);
                                pp.text(Pos2::new((row.left() + 50.0 + msg_w + 8.0).min(row.right() - 88.0), row.center().y), Align2::LEFT_CENTER, loc, font(10.5), FG_DIM());
                                if response.clicked() { open_problem = Some((path.clone(), *line, *col)); }
                            }
                            y += 21.0;
                        }
                    }
                    if let Some(file) = toggle_file {
                        if self.problems_collapsed.contains(&file) { self.problems_collapsed.remove(&file); }
                        else { self.problems_collapsed.insert(file); }
                    }
                    if let Some((path, line, col)) = open_problem {
                        self.open_file(path);
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            tab.cursor_line = line;
                            tab.cursor_col = col;
                        }
                        self.editor_scroll_target = Some((line as f32 * editor_line_height() - 95.0).max(0.0));
                    }
                }
            } else if self.bottom_tab == 1 {
                // Output panel: channel selector + clear button + clipped scrollable monospace log
                let channels = ["All", "Tasks", "Extension Host", "Git", "Language Server"];
                let sel_ch = self.output_channel % channels.len();
                let ch_rect = Rect::from_min_size(Pos2::new(rect.right() - 230.0, rect.top() + 7.0), Vec2::new(138.0, 20.0));
                let ch_resp = Self::hover_response(ui, ch_rect, "output-channel-select");
                p.rect_filled(ch_rect, CornerRadius::same(3), PANEL_ALT());
                p.rect_stroke(ch_rect, CornerRadius::same(3), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                p.text(ch_rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, channels[sel_ch], font(10.5), FG());
                p.text(ch_rect.right_center() + Vec2::new(-10.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
                if ch_resp.clicked() { self.output_channel = (self.output_channel + 1) % channels.len(); }
                let clear_r = Rect::from_center_size(Pos2::new(rect.right() - 74.0, rect.top() + 17.0), Vec2::splat(20.0));
                if Self::draw_icon_button_sized(ui, clear_r, icons::CLEAR_ALL, "output-clear-btn", false, 12.0) {
                    self.output_log.clear();
                }
                let filtered: Vec<&String> = self.output_log.iter().filter(|line| {
                    let l = line.to_lowercase();
                    match sel_ch {
                        1 => l.contains("task") || l.contains("cargo") || l.contains("build"),
                        2 => l.contains("ext") || l.contains("plugin"),
                        3 => l.contains("git") || l.contains("commit") || l.contains("branch"),
                        4 => l.contains("lsp") || l.contains("analyzer") || l.contains("diagnostic"),
                        _ => true,
                    }
                }).collect();
                let op = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
                if filtered.is_empty() {
                    op.text(body.left_top() + Vec2::new(18.0, 12.0), Align2::LEFT_TOP, format!("No output in \"{}\" channel.", channels[sel_ch]), font(11.5), FG_DIM());
                } else {
                    let line_h = 18.0;
                    let total_h = filtered.len() as f32 * line_h + 12.0;
                    let max_scroll = (total_h - body.height()).max(0.0);
                    if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| body.contains(pos))) {
                        let d = ui.input(|i| i.smooth_scroll_delta.y);
                        if d.abs() > 0.0 { self.output_scroll -= d; }
                    }
                    self.output_scroll = self.output_scroll.clamp(0.0, max_scroll);
                    let mut y = body.top() + 6.0 - self.output_scroll;
                    for (idx, line) in filtered.iter().enumerate() {
                        if y + line_h >= body.top() && y <= body.bottom() {
                            op.text(Pos2::new(body.left() + 34.0, y + line_h * 0.5), Align2::RIGHT_CENTER, format!("{}", idx + 1), mono(10.5), FG_DISABLED());
                            let low = line.to_lowercase();
                            let col = if low.contains("error") || low.contains("failed") {
                                Color32::from_rgb(0xf4, 0x87, 0x71)
                            } else if low.contains("warn") {
                                Color32::from_rgb(0xcc, 0xa7, 0x00)
                            } else { FG() };
                            op.text(Pos2::new(body.left() + 44.0, y + line_h * 0.5), Align2::LEFT_CENTER, line.as_str(), mono(11.5), col);
                        }
                        y += line_h;
                    }
                }
            } else if self.bottom_tab == 2 {
                let dp = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
                if self.output_log.is_empty() {
                    let msg = if self.debug_active { "Debug session is active. Evaluate expressions below." } else { "Start a debug session to evaluate expressions." };
                    dp.text(body.left_top() + Vec2::new(18.0, 12.0), Align2::LEFT_TOP, msg, mono(11.5), FG_DIM());
                } else {
                    let mut y = body.top() + 8.0;
                    for line in self.output_log.iter().rev().take(12).rev() {
                        dp.text(Pos2::new(body.left() + 18.0, y), Align2::LEFT_TOP, line.as_str(), mono(11.5), FG());
                        y += 18.0;
                    }
                }
            } else {
                // Live Ports view (VS Code ports contrib)
                if !self.ports_scanned {
                    self.scan_listening_ports();
                }
                let pp = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
                // Top toolbar: Forward a Port input + button + Refresh
                let inp_r = Rect::from_min_size(body.left_top() + Vec2::new(14.0, 6.0), Vec2::new(120.0, 24.0));
                pp.rect_filled(inp_r, CornerRadius::same(4), EDITOR_BG());
                pp.rect_stroke(inp_r, CornerRadius::same(4), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                let mut p_in = self.port_input.clone();
                ui.put(inp_r.shrink2(Vec2::new(5.0, 2.0)), egui::TextEdit::singleline(&mut p_in).frame(Frame::NONE).font(font(11.0)).text_color(FG()).hint_text("Port (e.g. 3000)"));
                self.port_input = p_in;
                let add_btn = Rect::from_min_size(Pos2::new(inp_r.right() + 8.0, inp_r.top()), Vec2::new(104.0, 24.0));
                if Self::text_button(ui, add_btn, "Forward a Port", "ports-forward-btn", true) {
                    if let Ok(port) = self.port_input.trim().parse::<u16>() {
                        if !self.manual_ports.contains(&port) {
                            self.manual_ports.push(port);
                        }
                        self.port_input.clear();
                        self.notify(format!("Forwarded localhost:{port}"));
                    } else {
                        self.notify("Enter a valid port number (1-65535)");
                    }
                }
                let ref_btn = Rect::from_min_size(Pos2::new(add_btn.right() + 8.0, inp_r.top()), Vec2::new(72.0, 24.0));
                if Self::text_button(ui, ref_btn, "Refresh", "ports-refresh-btn", false) {
                    self.scan_listening_ports();
                }
                // Table header
                let mut y = body.top() + 38.0;
                pp.text(Pos2::new(body.left() + 18.0, y), Align2::LEFT_CENTER, "Port", bold(11.0), FG_DIM());
                pp.text(Pos2::new(body.left() + 100.0, y), Align2::LEFT_CENTER, "Forwarded Address", bold(11.0), FG_DIM());
                pp.text(Pos2::new(body.left() + 300.0, y), Align2::LEFT_CENTER, "Running Process", bold(11.0), FG_DIM());
                pp.text(Pos2::new(body.left() + 500.0, y), Align2::LEFT_CENTER, "Actions", bold(11.0), FG_DIM());
                pp.line_segment([Pos2::new(body.left() + 14.0, y + 10.0), Pos2::new(body.right() - 14.0, y + 10.0)], Stroke::new(1.0, BORDER()));
                y += 22.0;
                let mut rows: Vec<(u16, String, String, bool)> = self.discovered_ports.iter().map(|(p, a, proc)| (*p, a.clone(), proc.clone(), false)).collect();
                for &mp in &self.manual_ports {
                    if !rows.iter().any(|r| r.0 == mp) {
                        rows.push((mp, format!("http://localhost:{mp}"), "Manual Forward".into(), true));
                    }
                }
                if rows.is_empty() {
                    pp.text(Pos2::new(body.left() + 18.0, y + 6.0), Align2::LEFT_CENTER, "No listening or forwarded ports detected.", font(11.5), FG_DIM());
                } else {
                    let mut remove_port: Option<u16> = None;
                    for (idx, (port, addr, proc_name, is_manual)) in rows.iter().take(8).enumerate() {
                        if y > body.bottom() - 14.0 { break; }
                        let row_r = Rect::from_min_size(Pos2::new(body.left() + 12.0, y - 10.0), Vec2::new(body.width() - 24.0, 22.0));
                        let r = Self::hover_response(ui, row_r, &format!("port-row-{idx}"));
                        if r.hovered() { pp.rect_filled(row_r, CornerRadius::same(3), HOVER()); }
                        pp.circle_filled(Pos2::new(body.left() + 22.0, y), 3.5, Color32::from_rgb(0x4e, 0xc9, 0x70));
                        pp.text(Pos2::new(body.left() + 32.0, y), Align2::LEFT_CENTER, port.to_string(), mono(11.5), FG());
                        pp.text(Pos2::new(body.left() + 100.0, y), Align2::LEFT_CENTER, addr, mono(11.0), LINK());
                        pp.text(Pos2::new(body.left() + 300.0, y), Align2::LEFT_CENTER, proc_name, font(11.0), FG_DIM());
                        let open_r = Rect::from_min_size(Pos2::new(body.left() + 500.0, y - 9.0), Vec2::new(52.0, 18.0));
                        if Self::text_button(ui, open_r, "Open", &format!("port-open-{idx}"), false) {
                            let _ = crate::quiet_command("xdg-open").arg(addr).spawn();
                            self.notify(format!("Opened {addr}"));
                        }
                        let copy_r = Rect::from_min_size(Pos2::new(open_r.right() + 6.0, y - 9.0), Vec2::new(50.0, 18.0));
                        if Self::text_button(ui, copy_r, "Copy", &format!("port-copy-{idx}"), false) {
                            ui.ctx().copy_text(addr.clone());
                            self.notify(format!("Copied {addr}"));
                        }
                        if *is_manual {
                            let stop_r = Rect::from_min_size(Pos2::new(copy_r.right() + 6.0, y - 9.0), Vec2::new(48.0, 18.0));
                            if Self::text_button(ui, stop_r, "Stop", &format!("port-stop-{idx}"), false) {
                                remove_port = Some(*port);
                            }
                        }
                        y += 24.0;
                    }
                    if let Some(rp) = remove_port {
                        self.manual_ports.retain(|&p| p != rp);
                    }
                }
            }
        }
    }

    fn scan_listening_ports(&mut self) {
        self.ports_scanned = true;
        self.discovered_ports.clear();
        let Ok(out) = std::process::Command::new("ss").args(["-tlnp"]).output() else { return; };
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 4 { continue; }
            let local = parts[3];
            let Some(port_s) = local.rsplit(':').next() else { continue; };
            let Ok(port) = port_s.parse::<u16>() else { continue; };
            if self.discovered_ports.iter().any(|(p, _, _)| *p == port) { continue; }
            let proc_name = line.split("users:((\"").nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("listening")
                .to_string();
            self.discovered_ports.push((port, format!("http://localhost:{port}"), proc_name));
        }
        self.discovered_ports.sort_by_key(|(p, _, _)| *p);
    }

    fn draw_menu_overlay(&mut self, ui: &mut Ui, root: Rect) {
        let Some(menu) = self.open_menu else { return; };
        let overflow: Vec<_> = titlebar::MENUS.iter().skip(self.visible_menu_count).map(|&name| (name, "")).collect();
        let menus: &[(&str, &str)] = match menu {
            "..." => &overflow,
            "Help" => &[("Welcome", ""), ("Keyboard Shortcuts", "Ctrl+K Ctrl+S"), ("-", ""), ("About", "")],
            "File" => &[("New Text File", "Ctrl+N"), ("New File...", ""), ("New Window", "Ctrl+Shift+N"), ("New Window with Profile", ">"), ("Open File...", "Ctrl+O"), ("Open Folder...", "Ctrl+K Ctrl+O"), ("Open Workspace from File...", ""), ("Open Recent", ">"), ("-", ""), ("Add Folder to Workspace...", ""), ("Save Workspace As...", ""), ("Duplicate Workspace", ""), ("-", ""), ("Save", "Ctrl+S"), ("Save As...", "Ctrl+Shift+S"), ("Save All", ""), ("-", ""), ("Share", ">"), ("Auto Save", ""), ("Preferences", ">"), ("-", ""), ("Revert File", ""), ("Close Editor", "Ctrl+W"), ("Close Folder", "Ctrl+K F"), ("Close Window", "Alt+F4"), ("-", ""), ("Exit", "Ctrl+Q")],
            "Edit" => &[("Undo", "Ctrl+Z"), ("Redo", "Ctrl+Y"), ("-", ""), ("Cut", "Ctrl+X"), ("Copy", "Ctrl+C"), ("Paste", "Ctrl+V"), ("-", ""), ("Find", "Ctrl+F"), ("Replace", "Ctrl+H"), ("-", ""), ("Find in Files", "Ctrl+Shift+F"), ("Replace in Files", "Ctrl+Shift+H"), ("-", ""), ("Toggle Line Comment", "Ctrl+/"), ("Toggle Block Comment", "Ctrl+Shift+A"), ("Emmet: Expand Abbreviation", "Tab")],
            "Selection" => &[("Select All", "Ctrl+A"), ("Expand Selection", "Shift+Alt+RightArrow"), ("Shrink Selection", "Shift+Alt+LeftArrow"), ("-", ""), ("Copy Line Up", "Ctrl+Shift+Alt+UpArrow"), ("Copy Line Down", "Ctrl+Shift+Alt+DownArrow"), ("Move Line Up", "Alt+UpArrow"), ("Move Line Down", "Alt+DownArrow"), ("Duplicate Selection", ""), ("-", ""), ("Add Cursor Above", "Shift+Alt+UpArrow"), ("Add Cursor Below", "Shift+Alt+DownArrow"), ("Add Cursors to Line Ends", "Shift+Alt+I"), ("Add Next Occurrence", "Ctrl+D"), ("Add Previous Occurrence", ""), ("Select All Occurrences", "Ctrl+Shift+L"), ("-", ""), ("Switch to Ctrl+Click for Multi-Cursor", ""), ("Column Selection Mode", "")],
            "View" => &[("Command Palette...", "Ctrl+Shift+P"), ("Open View...", ""), ("Appearance", ">"), ("Editor Layout", ">"), ("-", ""), ("Explorer", "Ctrl+Shift+E"), ("Search", "Ctrl+Shift+F"), ("Source Control", "Ctrl+Shift+G"), ("Run", "Ctrl+Shift+D"), ("Extensions", "Ctrl+Shift+X"), ("-", ""), ("Chat", "Ctrl+Alt+I"), ("Browser", ""), ("-", ""), ("Problems", "Ctrl+Shift+M"), ("Output", "Ctrl+Shift+U"), ("Debug Console", "Ctrl+Shift+Y"), ("Terminal", "Ctrl+`"), ("-", ""), ("Word Wrap", "Alt+Z")],
            "Go" => &[("Back", "Alt+LeftArrow"), ("Forward", "Alt+RightArrow"), ("Last Edit Location", "Ctrl+K Ctrl+Q"), ("-", ""), ("Switch Editor", ">"), ("Switch Group", ">"), ("-", ""), ("Go to File...", "Ctrl+P"), ("Go to Symbol in Workspace...", "Ctrl+T"), ("-", ""), ("Go to Symbol in Editor...", "Ctrl+Shift+O"), ("Go to Definition", "F12"), ("Go to Declaration", ""), ("Go to Type Definition", ""), ("Go to Implementations", ""), ("Go to References", "Shift+F12"), ("-", ""), ("Go to Line/Column...", "Ctrl+G"), ("Go to Bracket", "Ctrl+Shift+\\"), ("-", ""), ("Next Problem", "F8"), ("Previous Problem", "Shift+F8"), ("-", ""), ("Next Change", ""), ("Previous Change", "")],
            "Run" => &[("Start Debugging", "F5"), ("Run Without Debugging", "Ctrl+F5"), ("Stop Debugging", "Shift+F5"), ("Restart Debugging", "Ctrl+Shift+F5"), ("-", ""), ("Open Configurations", ""), ("Add Configuration...", ""), ("-", ""), ("Step Over", "F10"), ("Step Into", "F11"), ("Step Out", "Shift+F11"), ("Continue", "F5"), ("-", ""), ("Toggle Breakpoint", "F9"), ("New Breakpoint", ">"), ("-", ""), ("Enable All Breakpoints", ""), ("Disable All Breakpoints", ""), ("Remove All Breakpoints", ""), ("-", ""), ("Install Additional Debuggers...", "")],
            "gear" => &[("Profiles", ">"), ("Settings", "Ctrl+,"), ("Extensions", "Ctrl+Shift+X"), ("Keyboard Shortcuts", "Ctrl+K Ctrl+S"), ("-", ""), ("Settings Sync is On", ""), ("Check for Updates...", "")],
            "Terminal" => &[("New Terminal", "Ctrl+Shift+`"), ("Run Build Task...", "Ctrl+Shift+B"), ("Toggle Panel", "Ctrl+J")],
            _ => &[("Command Palette...", "Ctrl+Shift+P"), ("Settings", ""), ("About", "")],
        };
        let x = if menu == "gear" {
            if self.str_setting("workbench.sideBar.location", "left") == "right" { root.right()-258.0 } else { root.left()+6.0 }
        } else { self.menu_anchor };
        let y = if menu == "gear" { root.bottom() - 172.0 } else { root.top() + TITLE_H };
        let width = 250.0;
        let height = menus.iter().map(|(label, _)| if *label == "-" { 11.0 } else { 23.0 }).sum::<f32>() + 12.0;
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut clicked_action = None;
        let mut submenu_host: Option<(&str, Rect)> = None;
        let actionable: usize = menus.iter().filter(|(label, _)| *label != "-").count();
        let mut activated = false;
        ui.input(|input| {
            if input.key_pressed(Key::ArrowDown) { self.menu_selected = (self.menu_selected + 1) % actionable.max(1); }
            if input.key_pressed(Key::ArrowUp) { self.menu_selected = (self.menu_selected + actionable.max(1) - 1) % actionable.max(1); }
            if input.key_pressed(Key::Enter) { activated = true; }
        });
        let mut action_index = 0usize;
        let mut item_y = rect.top() + 6.0;
        for (label, keys) in menus.iter() {
            let row_h = if *label == "-" { 11.0 } else { 23.0 };
            let rr = Rect::from_min_size(Pos2::new(rect.left() + 5.0, item_y), Vec2::new(width - 10.0, row_h));
            item_y += row_h;
            if *label == "-" {
                p.line_segment([Pos2::new(rr.left() + 10.0, rr.center().y), Pos2::new(rr.right() - 10.0, rr.center().y)], Stroke::new(1.0, BORDER()));
                continue;
            }
            let response = Self::hover_response(ui, rr, &format!("menu-item-{label}"));
            Self::paint_hover(ui, &response, rr, 3, 0x16);
            let this_index = action_index;
            action_index += 1;
            if this_index == self.menu_selected {
                p.rect_filled(rr, CornerRadius::same(3), Color32::from_white_alpha(0x16));
                if activated { clicked_action = Some((*label).to_string()); activated = false; }
            }
            let auto_save_on = *label == "Auto Save" && self.auto_save;
            if auto_save_on { p.text(rr.left_center() + Vec2::new(2.0, 0.0), Align2::LEFT_CENTER, icons::CHECK.to_string(), font(10.0), FG()); }
            let disabled = match *label {
                "Save" | "Save As..." | "Revert File" | "Close Editor" => self.tabs.is_empty(),
                "Save All" => !self.tabs.iter().any(|tab| !tab.welcome && tab.content != tab.saved),
                _ => false,
            };
            p.text(rr.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, *label, font(11.5), if disabled { FG_DIM() } else { FG() });
            if disabled && response.clicked() { clicked_action = None; continue; }
            if *keys == ">" {
                p.text(rr.right_center() + Vec2::new(-12.0, 0.0), Align2::RIGHT_CENTER, icons::CHEVRON_RIGHT.to_string(), font(10.0), FG_DIM());
                let sub_item_count: usize = match *label {
                    "Open Recent" => 2 + self.recent_files.len().min(8),
                    "Preferences" => 8, "Appearance" => 13, "Editor Layout" => 7,
                    "Switch Editor" | "Switch Group" | "Share" | "New Window with Profile" => 1,
                    "New Breakpoint" => 4, _ => 0,
                };
                if sub_item_count > 0 {
                    let sep_count: usize = match *label { "Open Recent" => 1, "Preferences" => 2, "Appearance" => 2, "Editor Layout" => 2, _ => 0 };
                    let sub_h = (sub_item_count - sep_count) as f32 * 23.0 + sep_count as f32 * 11.0 + 12.0;
                    let sub_rect_test = Rect::from_min_size(Pos2::new(rect.right() - 2.0, rr.top() - 6.0), Vec2::new(230.0, sub_h));
                    let in_flyout = ui.input(|i| i.pointer.interact_pos().is_some_and(|pp| sub_rect_test.contains(pp)));
                    if response.hovered() || in_flyout { submenu_host = Some((*label, rr)); }
                }
            }
            else if !keys.is_empty() { p.text(rr.right_center() + Vec2::new(-12.0, 0.0), Align2::RIGHT_CENTER, *keys, font(10.5), FG_DIM()); }
            if response.clicked() && *keys != ">" { clicked_action = Some((*label).to_string()); }
        }
        if let Some((submenu_label, host_row)) = submenu_host {
            let items: Vec<String> = match submenu_label {
                "Open Recent" => {
                    let mut out = vec!["Reopen Closed Editor".to_string(), "-".to_string()];
                    for path in self.recent_files.iter().take(8) {
                        out.push(path.file_name().unwrap_or_default().to_string_lossy().to_string());
                    }
                    out
                }
                "Preferences" => ["Settings", "Keyboard Shortcuts", "User Snippets", "-", "Color Theme", "File Icon Theme", "-", "Settings Sync"].iter().map(|s| s.to_string()).collect(),
                "Appearance" => ["Customize Layout...", "Toggle Full Screen", "Toggle Zen Mode", "-", "Toggle Menu Bar", "Toggle Primary Side Bar", "Toggle Secondary Side Bar", "Toggle Panel", "Toggle Status Bar", "-", "Zoom In", "Zoom Out", "Reset Zoom"].iter().map(|s| s.to_string()).collect(),
                "Editor Layout" => ["Split Editor Right", "Split Editor Down", "-", "Single Editor", "Two Columns", "-", "Close Editor Group"].iter().map(|s| s.to_string()).collect(),
                "Switch Editor" | "Switch Group" => vec!["Editor Group 1".to_string()],
                "New Breakpoint" => ["Line Breakpoint", "Conditional Breakpoint", "Logpoint", "Function Breakpoint"].iter().map(|s| s.to_string()).collect(),
                "Share" => vec!["Copy Link".to_string()],
                "New Window with Profile" => vec!["Default".to_string()],
                _ => Vec::new(),
            };
            if !items.is_empty() {
                let sub_w = 230.0;
                let sub_h = items.iter().map(|i| if i == "-" { 11.0 } else { 23.0 }).sum::<f32>() + 12.0;
                let sub_rect = Rect::from_min_size(Pos2::new(rect.right() - 2.0, host_row.top() - 6.0), Vec2::new(sub_w, sub_h));
                p.rect_filled(sub_rect, CornerRadius::same(4), PANEL_ALT());
                p.rect_stroke(sub_rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                let mut sy = sub_rect.top() + 6.0;
                for item in &items {
                    let row_h = if item == "-" { 11.0 } else { 23.0 };
                    let sr = Rect::from_min_size(Pos2::new(sub_rect.left() + 5.0, sy), Vec2::new(sub_w - 10.0, row_h));
                    sy += row_h;
                    if item == "-" {
                        p.line_segment([Pos2::new(sr.left() + 10.0, sr.center().y), Pos2::new(sr.right() - 10.0, sr.center().y)], Stroke::new(1.0, BORDER()));
                        continue;
                    }
                    let sub_response = Self::hover_response(ui, sr, &format!("submenu-item-{submenu_label}-{item}"));
                    Self::paint_hover(ui, &sub_response, sr, 3, 0x16);
                    p.text(sr.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, item, font(11.5), FG());
                    if sub_response.clicked() { clicked_action = Some(item.clone()); }
                }
            }
        }
        if let Some(action) = clicked_action {
            if menu == "..." {
                self.open_menu = titlebar::MENUS.iter().copied().find(|item| *item == action);
                self.menu_selected = 0;
                self.mark_popup_open(ui.ctx());
                return;
            }
            match action.as_str() {
                "Save" => self.save_active(),
                "Save All" => self.save_all(),
                "Save As..." => self.open_save_as_picker(),
                "Command Palette..." => self.show_picker(">"),
                "Toggle Side Bar" => self.sidebar_visible = !self.sidebar_visible,
                "Explorer" => { self.activity = Activity::Explorer; self.sidebar_visible = true; }
                "Search" => self.show_search(false),
                "Source Control" => { self.activity = Activity::SourceControl; self.sidebar_visible = true; }
                "Run" => { self.activity = Activity::Run; self.sidebar_visible = true; }
                "Extensions" => { self.activity = Activity::Extensions; self.sidebar_visible = true; }
                "Open View..." | "Browser" => { }
                "Problems" => { self.panel_visible = true; self.bottom_tab = 0; }
                "Output" => { self.panel_visible = true; self.bottom_tab = 1; }
                "Debug Console" => { self.panel_visible = true; self.bottom_tab = 2; }
                "Terminal" => { self.panel_visible = true; self.bottom_tab = 3; }
                "Toggle Panel" => self.panel_visible = !self.panel_visible,
                "Close Editor" => { let ix = self.active_tab; self.close_tab(ix); }
                "Reopen Closed Editor" => {
                    if let Some(path) = self.closed_files.pop().filter(|path| path.is_file()) { self.open_file(path); }
                }
                "Auto Save" => {
                    self.auto_save = !self.auto_save;
                    self.auto_save_mode = if self.auto_save { "afterDelay" } else { "off" }.to_string();
                    self.save_user_settings();
                }
                "Revert File" => {
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.content = tab.saved.clone(); }
                }
                "Exit" | "Close Window" => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                "Search" => self.show_search(false),
                "Find" => { self.begin_find(false); }
                "Find in Files" => self.show_search(false),
                "Replace in Files" => self.show_search(true),
                "Toggle Block Comment" => self.toggle_block_comment(),
                "Emmet: Expand Abbreviation" => self.expand_emmet_abbreviation(),
                "References: Show Call Hierarchy" => self.open_hierarchy("call"),
                "References: Show Type Hierarchy" => self.open_hierarchy("type"),
                "Tasks: Run Build Task" | "Tasks: Run Task" => self.run_vscode_tasks_json(),
                "Testing: Focus on Test Explorer View" => { self.activity = Activity::Testing; self.sidebar_visible = true; self.discover_workspace_tests(); }
                "Testing: Run All Tests" => { self.activity = Activity::Testing; self.sidebar_visible = true; self.run_discovered_tests(None); }
                "Git: Checkout to..." | "Git: Create Branch..." => self.open_git_branch_picker(),
                "Git: Stash" => {
                    let ok = std::process::Command::new("git").args(["stash", "push"]).current_dir(&self.workspace).status().is_ok_and(|s| s.success());
                    self.notify(if ok { "Stashed working changes" } else { "Git stash failed" });
                    self.refresh_files();
                }
                "Git: Pop Stash" => {
                    let ok = std::process::Command::new("git").args(["stash", "pop"]).current_dir(&self.workspace).status().is_ok_and(|s| s.success());
                    self.notify(if ok { "Popped latest stash" } else { "Git stash pop failed" });
                    self.refresh_files();
                }
                "Settings Sync: Turn On..." | "Settings Sync: Sync Now" => self.run_settings_sync_push(),
                "Settings Sync: Pull from Cloud" => self.run_settings_sync_pull(),
                "Remote-SSH: Connect to Host..." => { self.load_ssh_hosts(); self.remote_menu_open = true; }
                "Editor Inline Chat: Start" => { self.inline_chat_open = true; self.inline_chat_input.clear(); }
                "Profiles" | "Profiles: Switch Profile..." | "Profiles: Create Profile..." | "New Window with Profile" => {
                    self.load_profiles_list();
                    self.profile_picker_open = true;
                    self.profile_new_name.clear();
                }
                "Settings Sync is On" => self.run_settings_sync_push(),
                "Add Folder to Workspace..." => self.add_folder_to_workspace(),
                "Save Workspace As..." => self.save_workspace_as(),
                "Open Workspace from File..." => self.open_workspace_file(),
                "Merge Editor: Open 3-Way Merge Editor" => { self.merge_editor_open = true; }
                "Terminal: Select Default Profile" | "Terminal: Create New Terminal (With Profile)" => { self.terminal_profile_menu = true; }
                "Developer: Toggle Screencast Mode" => {
                    self.screencast_mode = !self.screencast_mode;
                    self.notify(if self.screencast_mode { "Screencast Mode enabled" } else { "Screencast Mode disabled" });
                }
                "Snippets: Configure User Snippets" => self.open_user_snippets_file(),
                "Replace" => { self.begin_find(true); }
                "Undo" | "Redo" => self.step_history(action=="Redo"),
                "Extensions" => { self.activity = Activity::Extensions; self.sidebar_visible = true; }
                "New Text File" => self.new_untitled(),
                "New Window" => {
                    if let Ok(exe) = std::env::current_exe() { let _ = crate::quiet_command(exe).spawn(); }
                }
                "Open File..." => self.open_file_picker(),
                "Open Folder..." => self.open_folder_picker(),
                "Open Recent..." => self.show_recent(),
                "New File..." => self.show_new_file(),
                "Settings" => self.open_settings(),
                "About" => self.about_open = true,
                "Keyboard Shortcuts" => self.open_keybindings(),
                "Chat" => self.chat_visible = !self.chat_visible,
                "Terminal" => { self.panel_visible = true; self.bottom_tab = 3; }
                "New Terminal" => { self.panel_visible = true; self.bottom_tab = 3; self.create_terminal(); }
                "Welcome" => self.show_welcome(),
                "Word Wrap" => { self.word_wrap = !self.word_wrap; self.save_user_settings(); }
                "Minimap" => { self.minimap_enabled = !self.minimap_enabled; self.save_user_settings(); }
                "Split Editor" => self.split_active_editor(),
                "Zoom In" => { self.zoom_level = (self.zoom_level + 1).clamp(-4, 8); self.save_user_settings(); }
                "Zoom Out" => { self.zoom_level = (self.zoom_level - 1).clamp(-4, 8); self.save_user_settings(); }
                "Reset Zoom" => { self.zoom_level = 0; self.save_user_settings(); }
                "Toggle Full Screen" => ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(!ui.input(|i| i.viewport().fullscreen.unwrap_or(false)))),
                "Copy Line Down" => self.copy_active_line(1),
                "Copy Line Up" => self.copy_active_line(-1),
                "Move Line Down" => self.move_active_line(1),
                "Move Line Up" => self.move_active_line(-1),
                "Toggle Line Comment" => self.toggle_active_line_comment(),
                "Select All" => self.select_all_pending = true,
                "Expand Selection" => self.expand_selection_pending = true,
                "Shrink Selection" => self.shrink_selection_pending = true,
                "Add Cursor Above" => self.add_cursor_direction(-1),
                "Add Cursor Below" => self.add_cursor_direction(1),
                "Select All Occurrences" => self.select_all_occurrences_pending = true,
                "Duplicate Selection" => self.duplicate_selection_or_line(),
                "Add Next Occurrence" => { if self.editor_selection_len > 0 { self.select_next_occurrence_pending = true; } }
                "Add Previous Occurrence" | "Switch to Ctrl+Click for Multi-Cursor" | "Column Selection Mode" => { }
                "Add Cursors to Line Ends" => self.add_cursors_to_line_ends(),
                "Copy" => self.editor_copy_selection(false),
                "Cut" => self.editor_copy_selection(true),
                "Paste" => self.editor_paste(),
                "Back" => self.navigate_history(-1),
                "Forward" => self.navigate_history(1),
                "Go to File..." => self.show_picker(""),
                "Go to Symbol in Editor..." => self.show_picker("@"),
                "Go to Symbol in Workspace..." => self.show_picker("#"),
                "Go to Definition" => self.go_to_definition(),
                "Go to References" => self.find_references(),
                "Go to Declaration" | "Go to Type Definition" | "Go to Implementations" => self.go_to_definition(),
                "Go to Line/Column..." => self.show_picker(":"),
                "Go to Bracket" => self.go_to_bracket(),
                "Next Problem" => self.go_to_problem_marker(false),
                "Previous Problem" => self.go_to_problem_marker(true),
                "Last Edit Location" | "Switch Editor" | "Switch Group" | "Next Change" | "Previous Change" => { }
                "Start Debugging" => self.start_debugging(),
                "Run Without Debugging" => self.run_without_debugging(),
                "Run Build Task..." => self.run_build_task(),
                "Step Over" => self.debug_control("next"),
                "Step Into" => self.debug_control("step"),
                "Step Out" => self.debug_control("finish"),
                "Restart Debugging" => self.debug_control("restart"),
                "Run to Cursor" => self.run_to_cursor(),
                "Stop Debugging" => self.debug_control("quit"),
                "Continue" => self.debug_control("continue"),
                "Open Configurations" | "Add Configuration..." => { let launch = self.workspace.join(".vscode").join("launch.json"); if launch.is_file() { self.open_file(launch); } }
                "Enable All Breakpoints" => self.disabled_breakpoints.clear(),
                "Disable All Breakpoints" => { let all: Vec<(PathBuf, Vec<usize>)> = self.breakpoints.iter().map(|(p, lines)| (p.clone(), lines.iter().copied().collect())).collect(); for (p, lines) in all { self.disabled_breakpoints.insert(p, lines.into_iter().collect()); } }
                "Remove All Breakpoints" => { self.breakpoints.clear(); self.disabled_breakpoints.clear(); }
                "New Breakpoint" | "Install Additional Debuggers..." => { }
                "Toggle Breakpoint" => self.toggle_breakpoint(),
                "Settings" => self.open_settings(),
                "Keyboard Shortcuts" => self.open_keybindings(),
                "Color Theme" => self.show_themes(),
                "User Snippets" | "File Icon Theme" | "Settings Sync" | "Copy Link" | "Default" | "Editor Group 1" => { }
                "Toggle Zen Mode" => self.zen_mode = !self.zen_mode,
                "Toggle Menu Bar" => self.apply_layout_action(customize::LayoutAction::Menu, ui.ctx()),
                "Customize Layout..." => self.toggle_layout_picker(ui.ctx()),
                "Toggle Secondary Side Bar" => self.chat_visible = !self.chat_visible,
                "Toggle Primary Side Bar" => self.sidebar_visible = !self.sidebar_visible,
                "Toggle Status Bar" => self.apply_layout_action(customize::LayoutAction::Status, ui.ctx()),
                "Zoom In" => { self.zoom_level += 1; }
                "Zoom Out" => { self.zoom_level -= 1; }
                "Reset Zoom" => { self.zoom_level = 0; }
                "Split Editor Right" => { self.editor_split_horizontal = false; self.split_active_editor(); }
                "Split Editor Down" => { self.editor_split_horizontal = true; self.split_active_editor(); }
                "Single Editor" => self.editor_split = false,
                "Two Columns" => {self.editor_split_horizontal = false; if !self.editor_split { self.split_active_editor(); }}
                "Close Editor Group" => self.close_editor_group(),
                "Reopen Closed Editor" => { if let Some(path) = self.closed_files.pop().filter(|path| path.is_file()) { self.open_file(path); } }
                "Line Breakpoint" => self.toggle_breakpoint(),
                "Conditional Breakpoint" | "Logpoint" | "Function Breakpoint" => self.toggle_breakpoint(),
                other => {
                    if let Some(path) = self.recent_files.iter().find(|path| path.file_name().unwrap_or_default().to_string_lossy() == other).cloned() {
                        self.open_file(path);
                    }
                }
            }
            self.open_menu = None;
        }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pos) && !self.popup_opening_this_frame(ui.ctx()) { self.open_menu = None; }
            }
        }
    }

    fn request_code_actions(&mut self) {
        let Some((content, path, line, col)) = self.tabs.get(self.active_tab).map(|tab| (tab.content.clone(), tab.path.clone(), tab.cursor_line, tab.cursor_col)) else { return; };
        let Some(path) = path else { return; };
        let diagnostics = self.active_diagnostics().into_iter().filter(|diagnostic| diagnostic.0 == line).map(|(start_line, start_col, end_line, end_col, message, severity)| {
            serde_json::json!({"range": {"start": {"line": start_line, "character": start_col}, "end": {"line": end_line, "character": end_col}}, "message": message, "severity": severity})
        }).collect::<Vec<_>>();
        let mut requested = false;
        if path_lsp_language(&path).is_some() {
            if let Some(lsp) = &mut self.lsp {
                if let Some(id) = lsp.code_action(&path, line, col, diagnostics.clone()) {
                    self.lsp_code_action_request = Some(id);
                    requested = true;
                }
            }
        }
        let language = path_lsp_language(&path).unwrap_or("plaintext").to_string();
        let providers: Vec<(String, u64)> = self.extension_code_action_providers.iter()
            .filter(|(_, _, languages)| languages.iter().any(|item| item == "*" || item == &language))
            .map(|(extension, provider, _)| (extension.clone(), *provider))
            .collect();
        if !providers.is_empty() {
            self.extension_completion_sequence += 1;
            let request_id = self.extension_completion_sequence;
            self.extension_code_action_request = Some(request_id);
            for (extension, provider_id) in providers {
                self.extension_host.send_to(&extension, &serde_json::json!({
                    "type":"codeActionRequest",
                    "requestId":request_id,
                    "providerId":provider_id,
                    "file":path.to_string_lossy(),
                    "language":language,
                    "text":content,
                    "line":line,
                    "character":col,
                    "range":{"start":{"line":line,"character":col},"end":{"line":line,"character":col}},
                    "diagnostics":diagnostics,
                    "triggerKind":1
                }));
            }
            requested = true;
        }
        if requested {
            self.lsp_code_actions.clear();
            self.code_action_open = true;
        }
    }

    fn draw_code_actions(&mut self, ui: &mut Ui, rect: Rect) {
        if !self.code_action_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.code_action_open = false; return; }
        let width = 390.0;
        let height = (self.lsp_code_actions.len().max(1) as f32 * 24.0 + 12.0).min(220.0);
        let popup = Rect::from_min_size(Pos2::new(rect.center().x - width / 2.0, rect.top() + 150.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(popup, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(popup, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        if self.lsp_code_actions.is_empty() {
            p.text(popup.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, "Loading code actions...", font(11.5), FG_DIM());
            return;
        }
        let mut apply_index = None;
        for (index, (title, _)) in self.lsp_code_actions.iter().enumerate().take(8) {
            let row = Rect::from_min_size(Pos2::new(popup.left() + 3.0, popup.top() + 5.0 + index as f32 * 24.0), Vec2::new(width - 6.0, 24.0));
            let response = Self::hover_response(ui, row, &format!("code-action-{index}"));
            Self::paint_hover(ui, &response, row, 3, 0x14);
            p.text(row.left_center() + Vec2::new(13.0, 0.0), Align2::CENTER_CENTER, icons::LIGHTBULB.to_string(), font(12.0), Color32::from_rgb(0xe5, 0xba, 0x7d));
            p.text(row.left_center() + Vec2::new(30.0, 0.0), Align2::LEFT_CENTER, title.chars().take(55).collect::<String>(), font(11.5), FG());
            if response.clicked() || (index == 0 && ui.input(|i| i.key_pressed(Key::Enter))) { apply_index = Some(index); }
        }
        if let Some(index) = apply_index {
            if let Some((_, payload)) = self.lsp_code_actions.get(index).cloned() {
                if let Some(entries) = payload.get("editEntries") {
                    self.apply_extension_workspace_edit(&serde_json::json!({"entries":entries.clone()}));
                } else if let Some(command) = payload.get("extensionCommand").and_then(serde_json::Value::as_str) {
                    self.extension_host.execute_command(command);
                } else if let Some(edit) = payload.get("edit") {
                    self.apply_rename_workspace_edit(edit);
                } else if let Some(command) = payload.get("command") {
                    let name = command.get("command").and_then(serde_json::Value::as_str).unwrap_or("");
                    let arguments = command.get("arguments").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
                    if !name.is_empty() {
                        if let Some(lsp) = &mut self.lsp { let _ = lsp.execute_command(name, arguments); }
                    }
                }
            }
            self.code_action_open = false;
        }
    }

    fn language_for(tab: &EditorTab) -> String {
        if let Some(language) = &tab.language_override { return language.clone(); }
        match Self::syntax_extension_for(tab).as_str() {
            "rs" => "Rust",
            "md" | "markdown" => "Markdown",
            "py" | "pyi" => "Python",
            "js" | "mjs" | "cjs" => "JavaScript",
            "jsx" => "JavaScript React",
            "ts" | "mts" | "cts" => "TypeScript",
            "tsx" => "TypeScript React",
            "json" => "JSON",
            "jsonc" => "JSON with Comments",
            "toml" => "TOML",
            "yaml" | "yml" => "YAML",
            "html" | "htm" => "HTML",
            "xml" | "svg" => "XML",
            "css" => "CSS",
            "scss" => "SCSS",
            "less" => "Less",
            "c" | "h" => "C",
            "cpp" | "cc" | "cxx" | "hpp" => "C++",
            "cs" => "C#",
            "go" => "Go",
            "java" => "Java",
            "sh" | "bash" | "zsh" => "Shell Script",
            "sql" => "SQL",
            "lua" => "Lua",
            "php" | "phtml" => "PHP",
            "diff" | "patch" => "Diff",
            _ => "Plain Text",
        }.to_string()
    }

    fn syntax_extension_for(tab: &EditorTab) -> String {
        if let Some(language) = &tab.language_override {
            return match language.as_str() {
                "Rust" => "rs",
                "Markdown" => "md",
                "Python" => "py",
                "JavaScript" => "js",
                "TypeScript" => "ts",
                "JSON" => "json",
                "TOML" => "toml",
                "YAML" => "yaml",
                "HTML" => "html",
                "XML" => "xml",
                "CSS" => "css",
                "SCSS" => "scss",
                "Less" => "less",
                "C" => "c",
                "C++" => "cpp",
                "C#" => "cs",
                "Go" => "go",
                "Java" => "java",
                "Shell Script" => "sh",
                "SQL" => "sql",
                "Lua" => "lua",
                "PHP" => "php",
                "JavaScript React" => "jsx",
                "TypeScript React" => "tsx",
                "JSON with Comments" => "jsonc",
                "Diff" => "diff",
                _ => "txt",
            }.to_string();
        }
        let Some(path)=tab.path.as_deref() else {return String::new();};
        let name=path.file_name().and_then(|s|s.to_str()).unwrap_or_default();
        if matches!(name, "tsconfig.json" | "jsconfig.json" | "keybindings.json" | "settings.json" | "launch.json" | "tasks.json" | "extensions.json") {
            return "jsonc".into();
        }
        path.extension().map(|ext|ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
    }

    fn open_symbol_rename(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let word = word_at(&tab.content, tab.cursor_line, tab.cursor_col);
        if word.is_empty() { return; }
        self.rename_symbol_original = word.clone();
        self.rename_symbol_name = word;
        self.rename_symbol_origin = tab.path.clone().map(|path| (path, tab.cursor_line, tab.cursor_col));
        self.rename_symbol_open = self.rename_symbol_origin.is_some();
    }

    fn draw_symbol_rename(&mut self, ui: &mut Ui, root: Rect) {
        if !self.rename_symbol_open { return; }
        let _ = root;
        let name_len = self.rename_symbol_name.chars().count().max(8) as f32;
        let width = (name_len * 7.8 + 34.0).clamp(120.0, 420.0);
        let anchor = self.editor_cursor_pos.unwrap_or(Pos2::new(root.center().x, root.top() + 150.0));
        let x = (anchor.x - 6.0).min(root.right() - width - 20.0).max(root.left() + 10.0);
        let y = anchor.y + 21.0;
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, 27.0));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(3), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let input = Rect::from_min_size(rect.left_top() + Vec2::new(4.0, 2.0), Vec2::new(width - 8.0, 23.0));
        let confirmed = ui.input(|i| i.key_pressed(Key::Enter));
        let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(7.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let output = ui.add(egui::TextEdit::singleline(&mut self.rename_symbol_name).frame(Frame::NONE).margin(Margin::ZERO).font(mono(11.5)).text_color(FG()).desired_width(input.width() - 14.0).id_salt("symbol-rename-input"));
            if !output.has_focus() { output.request_focus(); }
        });
        if cancelled { self.rename_symbol_open = false; return; }
        if confirmed && !self.rename_symbol_name.trim().is_empty() {
            if let Some((path, line, col)) = self.rename_symbol_origin.clone() {
                let rename_target = self.rename_symbol_name.trim().to_string();
                if self.request_extension_rename(&path, line, col, &rename_target) {
                    self.rename_symbol_open = false;
                    return;
                }
                let has_lsp = path_lsp_language(&path).is_some();
                if has_lsp {
                    if let Some(lsp) = &mut self.lsp {
                        if let Some(id) = lsp.rename(&path, line, col, self.rename_symbol_name.trim()) {
                            self.lsp_rename_request = Some(id);
                        }
                    }
                } else if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.path.as_ref() == Some(&path)) {
                    let pattern = format!(r"\b{}\b", regex::escape(&self.rename_symbol_original));
                    if let Ok(re) = regex::Regex::new(&pattern) {
                        tab.content = re.replace_all(&tab.content, self.rename_symbol_name.trim()).to_string();
                    }
                }
            }
            self.rename_symbol_open = false;
        }
    }

    fn apply_rename_workspace_edit(&mut self, edit: &serde_json::Value) -> bool {
        let mut grouped: HashMap<PathBuf, Vec<serde_json::Value>> = HashMap::new();
        if let Some(changes) = edit.get("changes").and_then(serde_json::Value::as_object) {
            for (uri, edits) in changes {
                if let Some(path) = path_from_file_uri(uri) {
                    grouped.entry(path).or_default().extend(edits.as_array().cloned().unwrap_or_default());
                }
            }
        }
        let mut file_operations = Vec::new();
        for change in edit.get("documentChanges").and_then(serde_json::Value::as_array).into_iter().flatten() {
            if let Some(uri) = change.get("textDocument").and_then(|document| document.get("uri")).and_then(serde_json::Value::as_str) {
                if let Some(path) = path_from_file_uri(uri) {
                    grouped.entry(path).or_default().extend(change.get("edits").and_then(serde_json::Value::as_array).cloned().unwrap_or_default());
                }
                continue;
            }
            let kind = change.get("kind").and_then(serde_json::Value::as_str).unwrap_or("");
            match kind {
                "create" => {
                    if let Some(path) = change.get("uri").and_then(serde_json::Value::as_str).and_then(path_from_file_uri) {
                        file_operations.push(("create", path.clone(), path));
                    }
                }
                "rename" => {
                    if let (Some(old_uri), Some(new_uri)) = (change.get("oldUri").and_then(serde_json::Value::as_str), change.get("newUri").and_then(serde_json::Value::as_str)) {
                        if let (Some(old_path), Some(new_path)) = (path_from_file_uri(old_uri), path_from_file_uri(new_uri)) {
                            file_operations.push(("rename", old_path, new_path));
                        }
                    }
                }
                "delete" => {
                    if let Some(path) = change.get("uri").and_then(serde_json::Value::as_str).and_then(path_from_file_uri) {
                        file_operations.push(("delete", path.clone(), path));
                    }
                }
                _ => {}
            }
        }
        if grouped.is_empty() && file_operations.is_empty() { return false; }
        for (operation, source, target) in file_operations {
            match operation {
                "create" => {
                    if let Some(parent) = target.parent() { let _ = fs::create_dir_all(parent); }
                    if !target.exists() && fs::write(&target, "").is_err() { return false; }
                }
                "rename" => {
                    if let Some(parent) = target.parent() { let _ = fs::create_dir_all(parent); }
                    if fs::rename(&source, &target).is_err() { return false; }
                    for tab in &mut self.tabs {
                        if tab.path.as_ref() == Some(&source) {
                            tab.path = Some(target.clone());
                            tab.title = target.file_name().unwrap_or_default().to_string_lossy().to_string();
                        }
                    }
                }
                "delete" => {
                    if source.is_file() && fs::remove_file(&source).is_err() { return false; }
                    if let Some(index) = self.tabs.iter().position(|tab| tab.path.as_ref() == Some(&source)) { self.close_tab(index); }
                }
                _ => {}
            }
        }
        for (path, mut edits) in grouped {
            let mut content = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path)).map(|tab| tab.content.clone())
                .or_else(|| fs::read_to_string(&path).ok()).unwrap_or_default();
            edits.sort_by_key(|text_edit| {
                let start = text_edit.get("range").and_then(|range| range.get("start")).cloned().unwrap_or_default();
                (usize::MAX - start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize,
                 usize::MAX - start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize)
            });
            for text_edit in edits {
                let range = text_edit.get("range").cloned().unwrap_or_default();
                let start = range.get("start").cloned().unwrap_or_default();
                let end = range.get("end").cloned().unwrap_or_default();
                let start_line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                let start_col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                let end_line = end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(start_line as u64) as usize;
                let end_col = end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(start_col as u64) as usize;
                let start_byte = byte_index_at(&content, start_line, start_col);
                let end_byte = byte_index_at(&content, end_line, end_col);
                let new_text = text_edit.get("newText").and_then(serde_json::Value::as_str).unwrap_or("");
                if start_byte <= end_byte && end_byte <= content.len() {
                    content.replace_range(start_byte..end_byte, new_text);
                }
            }
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.path.as_ref() == Some(&path)) {
                tab.content = content;
            } else if fs::write(&path, content).is_err() {
                return false;
            }
        }
        true
    }

    fn draw_color_picker(&mut self, ui: &mut Ui, root: Rect) {
        let Some((target_line, target_col, current, pos)) = self.color_picker else { return; };
        let colors = [
            Color32::from_rgb(0xff, 0x00, 0x00), Color32::from_rgb(0xff, 0x80, 0x00), Color32::from_rgb(0xff, 0xff, 0x00), Color32::from_rgb(0x00, 0x80, 0x00),
            Color32::from_rgb(0x00, 0xff, 0xff), Color32::from_rgb(0x00, 0x80, 0xff), Color32::from_rgb(0x80, 0x00, 0xff), Color32::from_rgb(0xff, 0x00, 0xff),
            Color32::from_rgb(0xff, 0xff, 0xff), Color32::from_rgb(0xaa, 0xaa, 0xaa), Color32::from_rgb(0x00, 0x00, 0x00), Color32::from_rgb(0x8b, 0x45, 0x13),
        ];
        let rect = Rect::from_min_size(Pos2::new(pos.x.min(root.right() - 190.0), pos.y.min(root.bottom() - 112.0)), Vec2::new(182.0, 104.0));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(12.0, 18.0), Align2::LEFT_CENTER, "Color Picker", bold(11.0), FG());
        p.rect_filled(Rect::from_min_size(rect.right_top() + Vec2::new(-46.0, 10.0), Vec2::new(32.0, 16.0)), CornerRadius::same(2), current);
        let mut chosen = None;
        for (index, color) in colors.iter().enumerate() {
            let x = rect.left() + 14.0 + (index % 6) as f32 * 27.0;
            let y = rect.top() + 42.0 + (index / 6) as f32 * 27.0;
            let swatch = Rect::from_min_size(Pos2::new(x, y), Vec2::new(22.0, 22.0));
            let response = Self::hover_response(ui, swatch, &format!("color-choice-{index}"));
            Self::paint_hover(ui, &response, swatch, 3, 0x20);
            p.rect_filled(swatch.shrink(2.0), CornerRadius::same(2), *color);
            if response.clicked() { chosen = Some(*color); }
        }
        if let Some(color) = chosen {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                let start = byte_index_at(&tab.content, target_line, target_col);
                let span_len = tab.content.lines().nth(target_line)
                    .and_then(|line| hex_color_spans(line).into_iter().find(|(column, _, _)| *column == target_col))
                    .map(|(_, length, _)| length)
                    .unwrap_or(7);
                let end = (start + span_len).min(tab.content.len());
                if start <= end && end <= tab.content.len() {
                    let rgb = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
                    tab.content.replace_range(start..end, &rgb);
                    self.last_edit_at = Some(std::time::Instant::now());
                }
            }
            self.color_picker = None;
        } else if ui.input(|i| i.key_pressed(Key::Escape)) { self.color_picker = None; }
        else if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) { self.color_picker = None; }
            }
        }
    }

    fn draw_breakpoint_condition_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let Some((path, line)) = self.breakpoint_condition_edit.clone() else { return; };
        let t = ui.ctx().animate_bool(ui.scope_id().with("breakpoint-condition-dialog"), true);
        let width = 420.0 * (0.94 + 0.06 * t);
        let height = 145.0 * (0.94 + 0.06 * t);
        let dialog = Rect::from_center_size(root.center(), Vec2::new(width, height));
        ui.painter().rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((90.0 * t) as u8));
        let p = ui.painter().clone();
        p.rect_filled(dialog, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(dialog, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(dialog.left_top() + Vec2::new(18.0, 27.0), Align2::LEFT_CENTER, "Edit Breakpoint Condition", bold(13.0), FG());
        p.text(dialog.left_top() + Vec2::new(18.0, 49.0), Align2::LEFT_CENTER, format!("{}:{line}", path.file_name().unwrap_or_default().to_string_lossy()), font(11.0), FG_DIM());
        let input_rect = Rect::from_min_size(Pos2::new(dialog.left() + 17.0, dialog.top() + 63.0), Vec2::new(dialog.width() - 34.0, 26.0));
        p.rect_filled(input_rect, CornerRadius::same(3), BG());
        p.rect_stroke(input_rect, CornerRadius::same(3), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        ui.scope_builder(UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(7.0, 3.0))), |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut self.breakpoint_condition_input).frame(Frame::NONE).margin(Margin::ZERO).font(mono(11.5)).text_color(FG()).hint_text("Condition (empty for unconditional)"));
            ui.memory_mut(|memory| memory.request_focus(response.id));
        });
        let cancel = Rect::from_min_size(Pos2::new(dialog.right() - 172.0, dialog.bottom() - 39.0), Vec2::new(74.0, 25.0));
        let save = Rect::from_min_size(Pos2::new(dialog.right() - 91.0, dialog.bottom() - 39.0), Vec2::new(74.0, 25.0));
        let cancel_clicked = Self::text_button(ui, cancel, "Cancel", "breakpoint-condition-cancel", false);
        let save_clicked = Self::text_button(ui, save, "Save", "breakpoint-condition-save", true);
        if ui.input(|i| i.key_pressed(Key::Escape)) || cancel_clicked {
            self.breakpoint_condition_edit = None;
        } else if enter || save_clicked {
            let condition = self.breakpoint_condition_input.trim().to_string();
            if condition.is_empty() {
                if let Some(conditions) = self.breakpoint_conditions.get_mut(&path) {
                    conditions.remove(&line);
                    if conditions.is_empty() { self.breakpoint_conditions.remove(&path); }
                }
            } else {
                self.breakpoint_conditions.entry(path.clone()).or_default().insert(line, condition.clone());
            }
            if let Some(client) = &mut self.debug_client {
                let file = path.to_string_lossy().to_string();
                client.clear_breakpoint(&file, line);
                client.insert_breakpoint_with_condition(&file, line, if condition.is_empty() { None } else { Some(condition.as_str()) });
            }
            self.save_workspace_state();
            self.breakpoint_condition_edit = None;
        }
    }

    fn open_file_picker(&mut self) {
        let start = self.workspace.clone();
        if let Some(path) = rfd::FileDialog::new().set_directory(&start).pick_file() {
            self.open_file(path);
        }
    }

    fn open_folder_picker(&mut self) {
        let start = self.workspace.clone();
        if let Some(path) = rfd::FileDialog::new().set_directory(&start).pick_folder() {
            if path.is_dir() { self.pending_workspace = Some(path); }
        }
    }

    fn notify(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.notification_history.push(message.clone());
        self.output_log.push(message.clone());
        self.output_log.truncate(200);
        self.notification_history.truncate(30);
        self.notifications.push((message, std::time::Instant::now()));
        self.notifications.truncate(4);
    }

    fn draw_task_picker(&mut self, ui: &mut Ui, root: Rect) {
        if !self.task_picker_open { return; }
        let tasks = self.task_configurations();
        let width = 430.0;
        let height = 42.0 + tasks.len().max(1) as f32 * 24.0;
        let rect = Rect::from_min_size(Pos2::new(root.center().x - width / 2.0, root.top() + 8.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(14.0, 18.0), Align2::LEFT_CENTER, "Select the task to run", bold(11.5), FG());
        let mut selected = None;
        let count = tasks.len().min(10);
        if count > 0 {
            self.task_picker_selected = self.task_picker_selected.min(count - 1);
            if ui.input(|i| i.key_pressed(Key::ArrowDown)) { self.task_picker_selected = (self.task_picker_selected + 1) % count; }
            if ui.input(|i| i.key_pressed(Key::ArrowUp)) { self.task_picker_selected = (self.task_picker_selected + count - 1) % count; }
            if ui.input(|i| i.key_pressed(Key::Enter)) { selected = Some(tasks[self.task_picker_selected].1.clone()); }
        }
        if tasks.is_empty() {
            p.text(rect.left_top() + Vec2::new(14.0, 48.0), Align2::LEFT_CENTER, "No tasks detected", font(11.0), FG_DIM());
        }
        for (index, (label, command)) in tasks.iter().take(10).enumerate() {
            let row = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 32.0 + index as f32 * 24.0), Vec2::new(width - 8.0, 23.0));
            let response = Self::hover_response(ui, row, &format!("task-picker-{index}"));
            if index == self.task_picker_selected { p.rect_filled(row, CornerRadius::same(3), Color32::from_rgb(0x04, 0x3f, 0x5e)); }
            else { Self::paint_hover(ui, &response, row, 3, 0x14); }
            p.text(row.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, label, font(11.5), FG());
            p.text(row.right_center() + Vec2::new(-12.0, 0.0), Align2::RIGHT_CENTER, command.chars().take(28).collect::<String>(), font(9.5), FG_DIM());
            if response.clicked() { selected = Some(command.clone()); }
        }
        if let Some(command) = selected {
            self.run_task_command(command);
            self.task_picker_open = false;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.task_picker_open = false; }
    }

    fn draw_notification_center(&mut self, ui: &mut Ui, root: Rect) {
        if !self.notification_center_open { return; }
        let width = 450.0_f32.min(root.width() - 24.0);
        let empty = self.notification_history.is_empty();
        let row_h = 34.0;
        let visible_rows = self.notification_history.len().min(7);
        let height = if empty { 35.0 } else { 35.0 + visible_rows as f32 * row_h };
        let rect = Rect::from_min_size(Pos2::new(root.right() - width - 7.0, root.bottom() - height - 29.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        // Drop shadow matching VS Code notifications-center
        p.rect_filled(rect.expand(2.0).translate(Vec2::new(0.0, 2.0)), CornerRadius::same(5), Color32::from_black_alpha(85));
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let header_rect = Rect::from_min_size(rect.min, Vec2::new(width, 35.0));
        let title = if empty { "NO NEW NOTIFICATIONS" } else { "NOTIFICATIONS" };
        p.text(header_rect.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, title, font(11.0), FG());
        // Right toolbar icons: Clear All (when non-empty), Do Not Disturb (bell-slash), Hide (chevron-down)
        let hide_r = Rect::from_center_size(header_rect.right_center() + Vec2::new(-16.0, 0.0), Vec2::splat(22.0));
        if Self::draw_icon_button_sized(ui, hide_r, icons::CHEVRON_DOWN, "notif-hide", false, 12.5) {
            self.notification_center_open = false;
        }
        let dnd_r = Rect::from_center_size(header_rect.right_center() + Vec2::new(-40.0, 0.0), Vec2::splat(22.0));
        Self::draw_icon_button_sized(ui, dnd_r, icons::BELL_SLASH, "notif-dnd", false, 12.5);
        if !empty {
            let clear_r = Rect::from_center_size(header_rect.right_center() + Vec2::new(-64.0, 0.0), Vec2::splat(22.0));
            if Self::draw_icon_button_sized(ui, clear_r, icons::CLEAR_ALL, "clear-notifications", false, 12.5) {
                self.notification_history.clear();
                self.notifications.clear();
            }
            p.line_segment([Pos2::new(rect.left() + 1.0, header_rect.bottom()), Pos2::new(rect.right() - 1.0, header_rect.bottom())], Stroke::new(1.0, BORDER()));
            let mut dismiss_idx: Option<usize> = None;
            let total = self.notification_history.len();
            for (vi, (orig_idx, message)) in self.notification_history.iter().enumerate().rev().take(7).enumerate() {
                let rr = Rect::from_min_size(Pos2::new(rect.left() + 1.0, header_rect.bottom() + vi as f32 * row_h), Vec2::new(width - 2.0, row_h));
                if vi > 0 {
                    p.line_segment([Pos2::new(rr.left(), rr.top()), Pos2::new(rr.right(), rr.top())], Stroke::new(1.0, BORDER()));
                }
                p.text(rr.left_center() + Vec2::new(14.0, 0.0), Align2::CENTER_CENTER, icons::INFO.to_string(), font(13.0), ACCENT());
                p.text(rr.left_center() + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, message.chars().take(58).collect::<String>(), font(11.5), FG());
                let xr = Rect::from_center_size(rr.right_center() + Vec2::new(-16.0, 0.0), Vec2::splat(20.0));
                if Self::draw_icon_button_sized(ui, xr, icons::CLOSE, &format!("notif-dismiss-{vi}-{total}"), false, 11.0) {
                    dismiss_idx = Some(orig_idx);
                }
            }
            if let Some(idx) = dismiss_idx {
                self.notification_history.remove(idx);
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.notification_center_open = false; }
    }

    fn draw_extension_tree_views(&mut self, ui: &mut Ui, rect: Rect, p: &egui::Painter, y: &mut f32) {
        let views: Vec<(crate::exthost::ExtensionInfo, String, String)> = self.extension_host.infos.iter()
            .filter(|info| self.extension_installed.get(&info.id).copied().unwrap_or(true))
            .flat_map(|info| info.tree_views.iter().map(|(view_id, name, _)| (info.clone(), view_id.clone(), name.clone())).collect::<Vec<_>>())
            .collect();
        for (info, view_id, name) in views {
            if *y > rect.bottom() - 34.0 { break; }
            self.activate_extension_tree_view(&info, &view_id);
            let key = (info.id.clone(), view_id.clone());
            let header = Rect::from_min_size(Pos2::new(rect.left() + 6.0, *y), Vec2::new(rect.width() - 12.0, 22.0));
            let response = Self::hover_response(ui, header, &format!("extension-tree-view-{}-{}", info.id, view_id));
            Self::paint_hover(ui, &response, header, 3, 0x10);
            let collapsed_view = self.extension_tree_collapsed_views.contains(&key);
            p.text(header.left_center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, if collapsed_view { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN }.to_string(), font(10.0), FG_DIM());
            p.text(header.left_center() + Vec2::new(26.0, 0.0), Align2::LEFT_CENTER, name.to_uppercase(), bold(10.0), FG_DIM());
            if response.clicked() {
                if collapsed_view { self.extension_tree_collapsed_views.remove(&key); } else { self.extension_tree_collapsed_views.insert(key.clone()); }
            }
            *y += 22.0;
            if collapsed_view { continue; }
            if self.extension_tree_providers.contains(&key) {
                self.request_extension_tree_children(&info.id, &view_id, 0);
                let mut rows = Vec::new();
                collect_extension_tree_rows(&self.extension_tree_nodes, &self.extension_tree_children, &self.extension_tree_collapsed_nodes, &info.id, &view_id, 0, 0, &mut rows);
                if rows.is_empty() {
                    p.text(Pos2::new(rect.left() + 30.0, *y + 10.0), Align2::LEFT_CENTER, "Loading...", font(11.0), FG_DIM());
                    *y += 22.0;
                }
                for (node_id, depth, node) in rows {
                    if *y > rect.bottom() - 30.0 { break; }
                    let row = Rect::from_min_size(Pos2::new(rect.left() + 7.0, *y), Vec2::new(rect.width() - 15.0, 22.0));
                    let response = Self::hover_response(ui, row, &format!("extension-tree-row-{}-{}-{}", info.id, view_id, node_id));
                    Self::paint_hover(ui, &response, row, 4, 0x14);
                    let indent = 22.0 + depth as f32 * 14.0;
                    if node.collapsible != 0 {
                        let node_key = (info.id.clone(), view_id.clone(), node_id);
                        let collapsed = self.extension_tree_collapsed_nodes.contains(&node_key);
                        p.text(Pos2::new(row.left() + indent, row.center().y), Align2::CENTER_CENTER, if collapsed { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN }.to_string(), font(10.0), FG_DIM());
                    }
                    let icon = if node.icon.is_empty() { if node.collapsible == 0 { icons::FILE } else { icons::FOLDER } } else { codicon_markup(&format!("$({})", node.icon)).chars().next().unwrap_or(icons::FILE) };
                    p.text(Pos2::new(row.left() + indent + 13.0, row.center().y), Align2::CENTER_CENTER, icon.to_string(), font(11.0), FG_DIM());
                    p.text(Pos2::new(row.left() + indent + 28.0, row.center().y), Align2::LEFT_CENTER, node.label.clone(), font(11.5), FG());
                    if !node.description.is_empty() {
                        p.text(row.right_center() + Vec2::new(-9.0, 0.0), Align2::RIGHT_CENTER, node.description.chars().take(18).collect::<String>(), font(10.0), FG_DIM());
                    }
                    if response.clicked() {
                        let node_key = (info.id.clone(), view_id.clone(), node_id);
                        if node.collapsible != 0 {
                            if self.extension_tree_collapsed_nodes.contains(&node_key) {
                                self.extension_tree_collapsed_nodes.remove(&node_key);
                                self.request_extension_tree_children(&info.id, &view_id, node_id);
                            } else {
                                self.extension_tree_collapsed_nodes.insert(node_key);
                            }
                        }
                        if !node.command.is_empty() {
                            self.extension_host.send_to(&info.id, &serde_json::json!({"type":"executeTreeCommand","command":node.command,"nodeId":node_id}));
                        }
                    }
                    *y += 22.0;
                }
            }
            *y += 6.0;
        }
    }

    fn draw_notifications(&mut self, ui: &mut Ui, root: Rect) {
        self.notifications.retain(|(_, at)| at.elapsed() < std::time::Duration::from_secs(5));
        self.extension_notifications.retain(|(_, _, _, _, at)| at.elapsed() < std::time::Duration::from_secs(8));
        if !self.notifications.is_empty() || !self.extension_notifications.is_empty() { ui.ctx().request_repaint(); }
        let p = ui.painter().clone();
        let mut close_index = None;
        fn faded(color: Color32, opacity: f32) -> Color32 {
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (color.a() as f32 * opacity).round() as u8)
        }
        for (index, (message, at)) in self.notifications.iter().enumerate() {
            let elapsed = at.elapsed().as_secs_f32();
            let enter = (elapsed / 0.18).clamp(0.0, 1.0);
            let exit = ((5.0 - elapsed) / 0.35).clamp(0.0, 1.0);
            let opacity = enter * exit;
            let width = 285.0;
            let height = 48.0;
            let slide = (1.0 - enter) * 26.0;
            let rect = Rect::from_min_size(Pos2::new(root.right() - width - 18.0 + slide, root.bottom() - 42.0 - (index + 1) as f32 * 56.0), Vec2::new(width, height));
            p.rect_filled(rect, CornerRadius::same(5), faded(PANEL_ALT(), opacity));
            p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, faded(BORDER(), opacity)), StrokeKind::Inside);
            p.text(rect.left_center() + Vec2::new(14.0, -9.0), Align2::LEFT_CENTER, message.chars().take(48).collect::<String>(), font(11.0), faded(FG(), opacity));
            p.text(rect.left_center() + Vec2::new(14.0, 10.0), Align2::LEFT_CENTER, "rust-code", font(9.5), faded(FG_DIM(), opacity));
            let close = Rect::from_center_size(rect.right_center() + Vec2::new(-15.0, -11.0), Vec2::splat(18.0));
            let response = Self::hover_response(ui, close, &format!("notification-close-{index}"));
            if opacity > 0.95 { Self::paint_hover(ui, &response, close, 3, 0x18); }
            p.text(close.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(10.0), faded(FG_DIM(), opacity));
            if response.clicked() { close_index = Some(index); }
        }
        if let Some(index) = close_index { self.notifications.remove(index); }
        let mut notification_action: Option<(usize, Option<usize>)> = None;
        let base_index = self.notifications.len();
        for (index, (_, _, message, items, at)) in self.extension_notifications.iter().enumerate() {
            let elapsed = at.elapsed().as_secs_f32();
            let enter = (elapsed / 0.18).clamp(0.0, 1.0);
            let exit = ((8.0 - elapsed) / 0.35).clamp(0.0, 1.0);
            let opacity = enter * exit;
            let width = 330.0;
            let height = 74.0;
            let slide = (1.0 - enter) * 26.0;
            let rect = Rect::from_min_size(Pos2::new(root.right() - width - 18.0 + slide, root.bottom() - 42.0 - (base_index + index + 1) as f32 * 82.0), Vec2::new(width, height));
            p.rect_filled(rect, CornerRadius::same(5), faded(PANEL_ALT(), opacity));
            p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, faded(BORDER(), opacity)), StrokeKind::Inside);
            p.text(rect.left_top() + Vec2::new(14.0, 18.0), Align2::LEFT_CENTER, message.chars().take(54).collect::<String>(), font(11.0), faded(FG(), opacity));
            let mut button_x = rect.left() + 12.0;
            for (item_index, item) in items.iter().take(3).enumerate() {
                let width = item.chars().count() as f32 * 6.2 + 18.0;
                let button = Rect::from_min_size(Pos2::new(button_x, rect.bottom() - 31.0), Vec2::new(width, 21.0));
                let response = Self::hover_response(ui, button, &format!("extension-notification-{index}-{item_index}"));
                if opacity > 0.95 { Self::paint_hover(ui, &response, button, 3, 0x18); }
                p.rect_stroke(button, CornerRadius::same(3), Stroke::new(1.0, faded(BORDER(), opacity)), StrokeKind::Inside);
                p.text(button.center(), Align2::CENTER_CENTER, item, font(9.8), faded(FG(), opacity));
                if response.clicked() { notification_action = Some((index, Some(item_index))); }
                button_x += width + 7.0;
            }
            let close = Rect::from_center_size(rect.right_top() + Vec2::new(-15.0, 15.0), Vec2::splat(18.0));
            let response = Self::hover_response(ui, close, &format!("extension-notification-close-{index}"));
            if opacity > 0.95 { Self::paint_hover(ui, &response, close, 3, 0x18); }
            p.text(close.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(10.0), faded(FG_DIM(), opacity));
            if response.clicked() { notification_action = Some((index, None)); }
        }
        if let Some((index, item_index)) = notification_action {
            if let Some((extension, id, _, _, _)) = self.extension_notifications.get(index).cloned() {
                let result = item_index.map(|index| serde_json::json!(index)).unwrap_or(serde_json::Value::Null);
                self.extension_host.send_to(&extension, &serde_json::json!({"type":"uiResult","id":id,"value":result}));
            }
            self.extension_notifications.remove(index);
        }
        if !self.extension_progress.is_empty() {
            let width = 300.0;
            let height = 48.0;
            let top = root.bottom() - 42.0 - (self.notifications.len() + self.extension_notifications.len()) as f32 * 82.0 - 60.0;
            let rect = Rect::from_min_size(Pos2::new(root.right() - width - 18.0, top), Vec2::new(width, height));
            p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
            p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
            let mut y = rect.top() + 17.0;
            for (_, title, message) in self.extension_progress.values().take(2) {
                let label = if message.is_empty() { title.clone() } else { format!("{title}: {message}") };
                p.text(rect.left_center() + Vec2::new(14.0, y - rect.center().y), Align2::LEFT_CENTER, format!("{} {}", icons::SYNC, label.chars().take(48).collect::<String>()), font(10.5), FG());
                y += 17.0;
            }
        }
    }

    fn draw_about_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let t = ui.ctx().animate_bool(ui.scope_id().with("about-dialog"), self.about_open);
        if t <= 0.01 { return; }
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 8.0), Vec2::new(410.0, 250.0) * (0.96 + 0.04 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((70.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(Pos2::new(rect.center().x, rect.top() + 45.0), Align2::CENTER_CENTER, icons::VSCODE.to_string(), font(42.0), ACCENT());
        p.text(Pos2::new(rect.center().x, rect.top() + 91.0), Align2::CENTER_CENTER, "rust-code", bold(17.0), FG_BRIGHT());
        let version = option_env!("RUST_CODE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        let lines = [
            format!("Version: {version}"),
            format!("OS: {} {} {}", std::env::consts::OS, std::env::consts::ARCH, std::env::consts::FAMILY),
            "UI: egui/eframe (Rust)".to_string(),
            "A work-in-progress Visual Studio Code-compatible workbench".to_string(),
        ];
        for (index, line) in lines.iter().enumerate() {
            p.text(Pos2::new(rect.center().x, rect.top() + 126.0 + index as f32 * 20.0), Align2::CENTER_CENTER, line, font(11.0), if index == 3 { FG_DIM() } else { FG() });
        }
        let close = Rect::from_center_size(rect.right_top() + Vec2::new(-22.0, 22.0), Vec2::splat(28.0));
        if Self::draw_icon_button(ui, close, icons::CLOSE, "about-close", false) || ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
            self.about_open = false;
        }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pos) { self.about_open = false; }
            }
        }
    }

    fn draw_trust_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let t = ui.ctx().animate_bool(ui.scope_id().with("trust-dialog"), self.trust_dialog_open);
        if t <= 0.01 { return; }
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 9.0), Vec2::new(510.0, 205.0) * (0.965 + 0.035 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((70.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(22.0, 30.0), Align2::LEFT_CENTER, "Do you trust the authors of the files in this folder?", bold(13.0), FG());
        p.text(rect.left_top() + Vec2::new(22.0, 65.0), Align2::LEFT_CENTER, self.workspace.to_string_lossy().chars().take(72).collect::<String>(), font(11.5), FG_DIM());
        p.text(rect.left_top() + Vec2::new(22.0, 98.0), Align2::LEFT_CENTER, "Trusting this workspace enables all rust-code features, including", font(11.5), FG());
        p.text(rect.left_top() + Vec2::new(22.0, 118.0), Align2::LEFT_CENTER, "tasks, debugging, terminal commands, and language intelligence.", font(11.5), FG());
        let trust = Rect::from_min_size(Pos2::new(rect.right() - 180.0, rect.bottom() - 47.0), Vec2::new(78.0, 29.0));
        let cancel = Rect::from_min_size(Pos2::new(rect.right() - 91.0, rect.bottom() - 47.0), Vec2::new(70.0, 29.0));
        if Self::text_button(ui, trust, "Trust", "trust-workspace", true) {
            self.workspace_trusted = true;
            self.load_user_settings();
            self.activate_workspace_services();
            self.info_visible = false;
            self.trust_dialog_open = false;
            self.notify("Workspace trusted");
            self.save_workspace_state();
        }
        if Self::text_button(ui, cancel, "Cancel", "trust-cancel", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.trust_dialog_open = false;
        }
    }

    fn draw_folder_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let t = ui.ctx().animate_bool(ui.scope_id().with("folder-dialog"), self.folder_dialog_open);
        if t <= 0.01 { return; }
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 8.0), Vec2::new(500.0, 132.0) * (0.96 + 0.04 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((60.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(20.0, 26.0), Align2::LEFT_CENTER, "Open Folder", bold(12.5), FG());
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        let escape_pressed = ui.input(|i| i.key_pressed(Key::Escape));
        let input = Rect::from_min_size(Pos2::new(rect.left() + 20.0, rect.top() + 46.0), Vec2::new(rect.width() - 40.0, 27.0));
        p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(8.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let out = ui.add(egui::TextEdit::singleline(&mut self.folder_path_input).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).hint_text("/path/to/folder").desired_width(input.width()));
            ui.memory_mut(|memory| memory.request_focus(out.id));
        });
        let open_rect = Rect::from_min_size(Pos2::new(rect.right() - 98.0, rect.bottom() - 42.0), Vec2::new(78.0, 28.0));
        let confirmed = Self::text_button(ui, open_rect, "Open", "open-folder-confirm", true) || enter_pressed;
        if confirmed {
            let path = PathBuf::from(self.folder_path_input.trim());
            if path.is_dir() { self.pending_workspace = Some(path); }
            self.folder_dialog_open = false;
        }
        if escape_pressed { self.folder_dialog_open = false; }
    }

    fn start_git_sync(&mut self) {
        let workspace = self.workspace.clone();
        std::thread::spawn(move || {
            let _ = crate::quiet_command("git").args(["pull", "--ff-only"]).current_dir(&workspace).output();
            let _ = crate::quiet_command("git").arg("push").current_dir(&workspace).output();
        });
        self.notify("Git sync started");
    }

    fn draw_confirm_git_sync(&mut self, ui: &mut Ui, root: Rect) {
        let t = ui.ctx().animate_bool(ui.scope_id().with("git-sync-dialog"), self.confirm_git_sync);
        if t <= 0.01 { return; }
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 8.0), Vec2::new(430.0, 145.0) * (0.965 + 0.035 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((60.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(20.0, 26.0), Align2::LEFT_CENTER, "Synchronize with the remote repository?", bold(12.5), FG());
        p.text(rect.left_top() + Vec2::new(20.0, 49.0), Align2::LEFT_CENTER, format!("This will pull {} incoming and push {} outgoing commits.", self.git_behind, self.git_ahead), font(11.5), FG_DIM());
        let sync_rect = Rect::from_min_size(Pos2::new(rect.right() - 96.0, rect.bottom() - 42.0), Vec2::new(80.0, 28.0));
        let cancel_rect = Rect::from_min_size(Pos2::new(rect.right() - 176.0, rect.bottom() - 42.0), Vec2::new(70.0, 28.0));
        if Self::text_button(ui, sync_rect, "Sync", "confirm-git-sync", true) || ui.input(|i| i.key_pressed(Key::Enter)) {
            self.start_git_sync();
            self.confirm_git_sync = false;
        }
        if Self::text_button(ui, cancel_rect, "Cancel", "cancel-git-sync", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_git_sync = false;
        }
    }

    fn draw_confirm_discard(&mut self, ui: &mut Ui, root: Rect) {
        let Some(path) = self.confirm_discard.clone() else { return; };
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let rect = Rect::from_center_size(root.center(), Vec2::new(450.0, 145.0));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha(60));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(20.0, 26.0), Align2::LEFT_CENTER, format!("Are you sure you want to discard changes in {name}?"), bold(12.5), FG());
        p.text(rect.left_top() + Vec2::new(20.0, 49.0), Align2::LEFT_CENTER, "This action is irreversible.", font(11.5), FG_DIM());
        let discard_rect = Rect::from_min_size(Pos2::new(rect.right() - 106.0, rect.bottom() - 42.0), Vec2::new(90.0, 28.0));
        let cancel_rect = Rect::from_min_size(Pos2::new(rect.right() - 186.0, rect.bottom() - 42.0), Vec2::new(70.0, 28.0));
        if Self::text_button(ui, discard_rect, "Discard", "discard-confirm", true) || ui.input(|i| i.key_pressed(Key::Enter)) {
            let relative = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().to_string();
            let tracked = crate::quiet_command("git").args(["ls-files", "--", &relative]).current_dir(&self.workspace).output()
                .map(|output| !output.stdout.is_empty()).unwrap_or(false);
            if tracked {
                let _ = crate::quiet_command("git").args(["checkout", "--", &relative]).current_dir(&self.workspace).output();
            } else {
                let _ = fs::remove_file(&path);
            }
            self.git_status_dirty = true;
            self.confirm_discard = None;
        }
        if Self::text_button(ui, cancel_rect, "Cancel", "discard-cancel", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_discard = None;
        }
    }

    fn format_active_document(&mut self) {
        if !self.tabs.get(self.active_tab).is_some_and(EditorTab::editable){return;}
        let (tab_size,insert_spaces)=self.indentation();
        if let Some((path, language, content)) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone().and_then(|path| path_lsp_language(&path).map(|language| (path, language.to_string(), tab.content.clone())))) {
            if let Some((extension, provider_id)) = self.extension_format_providers.iter()
                .filter(|(_, _, languages)| languages.iter().any(|language_pattern| language_pattern == "*" || language_pattern == &language))
                .map(|(extension, provider, _)| (extension.clone(), *provider))
                .next() {
                self.extension_completion_sequence += 1;
                let request_id = self.extension_completion_sequence;
                self.extension_format_request = Some((request_id, path.clone()));
                self.extension_host.send_to(&extension, &serde_json::json!({
                    "type":"formattingRequest",
                    "requestId":request_id,
                    "providerId":provider_id,
                    "file":path.to_string_lossy(),
                    "language":language,
                    "text":content,
                    "tabSize":tab_size,
                    "insertSpaces":insert_spaces
                }));
                return;
            }
        }
        if let Some((path, language)) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone().and_then(|path| path_lsp_language(&path).map(|language| (path, language)))) {
            if matches!(language, "typescript" | "html" | "css" | "markdown") {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.formatting(&path, tab_size, insert_spaces) {
                        self.lsp_format_request = Some((id, path));
                    }
                }
                return;
            }
        }
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        let extension = tab.path.as_ref().and_then(|path| path.extension()).map(|extension| extension.to_string_lossy().to_string()).unwrap_or_default();
        if tab.welcome || tab.settings_ui || tab.keybindings_ui { return; }
        if extension == "json" {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&tab.content) {
                if let Ok(mut formatted) = serde_json::to_string_pretty(&value) {
                    formatted.push('\n');
                    tab.content = formatted;
                }
            }
            return;
        }
        if !self.workspace_trusted {self.trust_dialog_open=true;return;}
        let formatter: Option<(&str, Vec<&str>)> = match extension.as_str() {
            "rs" => Some(("rustfmt", vec!["--emit", "stdout"])),
            "py" => Some(("black", vec!["-q", "-"])),
            _ => None,
        };
        let Some((program, args)) = formatter else { return; };
        let mut command = crate::quiet_command(program);
        let Ok(mut child) = command
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn() else {
            if extension == "py" {
                let Ok(mut fallback) = crate::quiet_command("autopep8")
                    .arg("-")
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .spawn() else { return; };
                if let Some(mut stdin) = fallback.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(tab.content.as_bytes());
                }
                if let Ok(output) = fallback.wait_with_output() {
                    if output.status.success() {
                        if let Ok(formatted) = String::from_utf8(output.stdout) { tab.content = formatted; }
                    }
                }
            }
            return;
        };
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(tab.content.as_bytes());
        }
        if let Ok(output) = child.wait_with_output() {
            if output.status.success() {
                if let Ok(formatted) = String::from_utf8(output.stdout) {
                    tab.content = formatted;
                }
            }
        }
    }

    fn go_to_definition(&mut self) {
        let definition_position = self.tabs.get(self.active_tab).and_then(|tab| {
            tab.path.clone().and_then(|path| {
                let language = path_lsp_language(&path).unwrap_or("plaintext");
                let has_provider = path_lsp_language(&path).is_some() || self.extension_definition_providers.iter().any(|(_, _, languages)| languages.iter().any(|item| item == "*" || item == language));
                has_provider.then_some((path, tab.cursor_line, tab.cursor_col))
            })
        });
        if let Some((path, line, col)) = definition_position {
            if self.request_extension_definition(&path, line, col) { return; }
            if let Some(lsp) = &mut self.lsp {
                if let Some(id) = lsp.definition(&path, line, col) {
                    self.lsp_definition_request = Some((id, std::time::Instant::now()));
                    return;
                }
            }
        }
        self.fallback_go_to_definition();
    }

    fn go_to_implementation(&mut self) {
        let position = self.tabs.get(self.active_tab).and_then(|tab| {
            if tab.path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
                tab.path.clone().map(|path| (path, tab.cursor_line, tab.cursor_col))
            } else { None }
        });
        if let Some((path, line, col)) = position {
            if let Some(lsp) = &mut self.lsp {
                if let Some(id) = lsp.implementation(&path, line, col) {
                    self.lsp_definition_request = Some((id, std::time::Instant::now()));
                    return;
                }
            }
        }
    }

    fn go_to_type_definition(&mut self) {
        let position = self.tabs.get(self.active_tab).and_then(|tab| {
            if tab.path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
                tab.path.clone().map(|path| (path, tab.cursor_line, tab.cursor_col))
            } else { None }
        });
        if let Some((path, line, col)) = position {
            if let Some(lsp) = &mut self.lsp {
                if let Some(id) = lsp.type_definition(&path, line, col) {
                    self.lsp_definition_request = Some((id, std::time::Instant::now()));
                    return;
                }
            }
        }
    }

    fn go_to_bracket(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let syntax = tab.syntax.get(&tab.content,&Self::syntax_extension_for(tab),self.custom_setting("editor.bracketPairColorization.enabled", true));
        if let Some((_,_,line,col))=syntax.matching_bracket(tab.cursor_line,tab.cursor_col) {
            self.goto_address(picker::Address::from_scalar(&tab.content,line,col));
        }
    }

    fn expand_emmet_abbreviation(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        let line_idx = tab.cursor_line;
        let mut lines: Vec<String> = tab.content.split('\n').map(|s| s.to_string()).collect();
        if line_idx >= lines.len() { return; }
        let line = &lines[line_idx];
        let chars: Vec<char> = line.chars().collect();
        let col = tab.cursor_col.min(chars.len());
        let mut start = col;
        while start > 0 && !chars[start - 1].is_whitespace() { start -= 1; }
        let abbr: String = chars[start..col].iter().collect();
        if abbr.is_empty() { return; }
        let expanded = if abbr == "!" {
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"UTF-8\">\n  <title>Document</title>\n</head>\n<body>\n  \n</body>\n</html>".to_string()
        } else {
            fn render_emmet(expr: &str) -> String {
                if let Some((parent, child)) = expr.split_once('>') {
                    let inner = render_emmet(child);
                    return wrap_emmet_tag(parent, &inner);
                }
                if let Some((base, mult)) = expr.rsplit_once('*') {
                    if let Ok(n) = mult.parse::<usize>() {
                        let count = n.clamp(1, 20);
                        return (0..count).map(|_| wrap_emmet_tag(base, "")).collect::<Vec<_>>().join("\n");
                    }
                }
                wrap_emmet_tag(expr, "")
            }
            fn wrap_emmet_tag(token: &str, inner: &str) -> String {
                let mut tag = String::new();
                let mut id = String::new();
                let mut classes: Vec<String> = Vec::new();
                let mut mode = 0u8; // 0=tag, 1=id, 2=class
                let mut cur = String::new();
                for ch in token.chars() {
                    if ch == '#' || ch == '.' {
                        match mode {
                            0 => tag = cur.clone(),
                            1 => id = cur.clone(),
                            _ => if !cur.is_empty() { classes.push(cur.clone()); }
                        }
                        cur.clear();
                        mode = if ch == '#' { 1 } else { 2 };
                    } else {
                        cur.push(ch);
                    }
                }
                match mode {
                    0 => tag = cur,
                    1 => id = cur,
                    _ => if !cur.is_empty() { classes.push(cur); }
                }
                if tag.is_empty() { tag = "div".to_string(); }
                let mut attrs = String::new();
                if !id.is_empty() { attrs.push_str(&format!(" id=\"{id}\"")); }
                if !classes.is_empty() { attrs.push_str(&format!(" class=\"{}\"", classes.join(" "))); }
                if matches!(tag.as_str(), "img" | "input" | "br" | "hr" | "meta" | "link") {
                    format!("<{tag}{attrs}>")
                } else {
                    format!("<{tag}{attrs}>{inner}</{tag}>")
                }
            }
            render_emmet(&abbr)
        };
        let prefix: String = chars[..start].iter().collect();
        let suffix: String = chars[col..].iter().collect();
        lines[line_idx] = format!("{prefix}{expanded}{suffix}");
        tab.content = lines.join("\n");
        tab.cursor_col = start + expanded.chars().count();
    }

    fn go_to_problem_marker(&mut self, forward: bool) {
        let mut diagnostics = self.active_diagnostics();
        if diagnostics.is_empty() { self.marker_nav_open = false; self.notify("No problems detected"); return; }
        diagnostics.sort_by_key(|(line, col, _, _, _, _)| (*line, *col));
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        let next_idx = if self.marker_nav_open {
            if forward {
                (self.marker_nav_index + 1) % diagnostics.len()
            } else {
                if self.marker_nav_index == 0 { diagnostics.len() - 1 } else { self.marker_nav_index - 1 }
            }
        } else {
            let cursor = (tab.cursor_line, tab.cursor_col);
            if forward {
                diagnostics.iter().position(|(l, c, _, _, _, _)| (*l, *c) > cursor).unwrap_or(0)
            } else {
                diagnostics.iter().rposition(|(l, c, _, _, _, _)| (*l, *c) < cursor).unwrap_or(diagnostics.len() - 1)
            }
        };
        self.marker_nav_index = next_idx;
        self.marker_nav_open = true;
        let (target_line, target_col, _, _, _, _) = diagnostics[next_idx];
        tab.cursor_line = target_line;
        tab.cursor_col = target_col;
        self.editor_scroll_target = Some((target_line as f32 * editor_line_height() - 95.0).max(0.0));
    }

    fn run_settings_sync_push(&mut self) {
        let Some(dir) = config_dir() else { self.notify("Config directory unavailable"); return; };
        self.save_user_settings();
        match crate::sync::push_settings_sync(dir, &self.copilot_config.github_token, &mut self.sync_state) {
            Ok(msg) => self.notify(msg),
            Err(e) => self.notify(e),
        }
    }

    fn run_settings_sync_pull(&mut self) {
        let Some(dir) = config_dir() else { self.notify("Config directory unavailable"); return; };
        match crate::sync::pull_settings_sync(dir, &self.copilot_config.github_token, &mut self.sync_state) {
            Ok(msg) => {
                self.load_user_settings();
                self.notify(msg);
            }
            Err(e) => self.notify(e),
        }
    }

    fn load_ssh_hosts(&mut self) {
        self.ssh_hosts.clear();
        let home = std::env::var("HOME").unwrap_or_default();
        if let Ok(text) = fs::read_to_string(PathBuf::from(home).join(".ssh/config")) {
            for line in text.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("Host ").or_else(|| t.strip_prefix("host ")) {
                    for host in rest.split_whitespace() {
                        if !host.contains('*') && !host.contains('?') && !self.ssh_hosts.contains(&host.to_string()) {
                            self.ssh_hosts.push(host.to_string());
                        }
                    }
                }
            }
        }
    }

    fn draw_accounts_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.accounts_menu_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.accounts_menu_open = false; return; }
        let menu = Rect::from_min_size(Pos2::new(root.left() + 48.0, root.bottom() - 210.0), Vec2::new(260.0, 160.0));
        let p = ui.painter().with_clip_rect(menu.expand(10.0));
        p.rect_filled(menu.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(130));
        p.rect_filled(menu, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(menu, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let acct_label = if !self.copilot_config.github_user.is_empty() {
            format!("@{} (GitHub)", self.copilot_config.github_user)
        } else {
            "Sign in with GitHub...".into()
        };
        let sync_label = if self.sync_state.enabled { "Settings Sync is On — Sync Now" } else { "Turn on Settings Sync..." };
        let items = [
            acct_label,
            sync_label.into(),
            "Pull Settings from Cloud".into(),
            "Configure Copilot / AI Models...".into(),
            "Sign Out".into(),
        ];
        let mut y = menu.top() + 8.0;
        let mut chosen: Option<usize> = None;
        for (i, label) in items.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(menu.left() + 6.0, y), Vec2::new(menu.width() - 12.0, 26.0));
            let r = Self::hover_response(ui, row, &format!("acct-menu-{i}"));
            if r.hovered() { p.rect_filled(row, CornerRadius::same(4), HOVER()); }
            p.text(Pos2::new(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, label, font(11.5), FG());
            if r.clicked() { chosen = Some(i); }
            y += 28.0;
        }
        if let Some(idx) = chosen {
            self.accounts_menu_open = false;
            match idx {
                0 => self.start_copilot_sign_in(ui.ctx()),
                1 => self.run_settings_sync_push(),
                2 => self.run_settings_sync_pull(),
                3 => { self.chat_visible = true; self.copilot_settings_open = true; }
                4 => {
                    self.copilot_config.github_token.clear();
                    self.copilot_config.github_user.clear();
                    if let Err(err) = self.copilot_config.save(config_dir()) {
                        self.notify(format!("Could not remove saved credentials ({err})."));
                    }
                    self.notify("Signed out of GitHub");
                }
                _ => {}
            }
        }
    }

    fn draw_remote_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.remote_menu_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.remote_menu_open = false; return; }
        let has_devcontainer = self.workspace.join(".devcontainer/devcontainer.json").exists() || self.workspace.join(".devcontainer.json").exists();
        let rows = 4 + self.ssh_hosts.len().min(6);
        let h = 38.0 + (rows as f32) * 28.0 + 12.0;
        let box_r = Rect::from_min_size(Pos2::new(root.center().x - 240.0, root.top() + 38.0), Vec2::new(480.0, h));
        let p = ui.painter().with_clip_rect(box_r.expand(10.0));
        p.rect_filled(box_r.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(130));
        p.rect_filled(box_r, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(Pos2::new(box_r.left() + 14.0, box_r.top() + 18.0), Align2::LEFT_CENTER, "Open a Remote Window", bold(12.0), FG());
        let mut y = box_r.top() + 36.0;
        let dc_label = if has_devcontainer { "Dev Containers: Reopen in Container (.devcontainer detected)" } else { "Dev Containers: Add Dev Container Configuration..." };
        let r0 = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(box_r.width() - 16.0, 26.0));
        let resp0 = Self::hover_response(ui, r0, "remote-dc");
        if resp0.hovered() { p.rect_filled(r0, CornerRadius::same(4), HOVER()); }
        p.text(Pos2::new(r0.left() + 10.0, r0.center().y), Align2::LEFT_CENTER, dc_label, font(11.5), FG());
        if resp0.clicked() {
            self.remote_menu_open = false;
            self.panel_visible = true;
            self.bottom_tab = 3;
            let cmd = if has_devcontainer { "devcontainer up --workspace-folder .\n" } else { "mkdir -p .devcontainer && echo '{\"name\":\"Dev Container\",\"image\":\"mcr.microsoft.com/devcontainers/base:ubuntu\"}' > .devcontainer/devcontainer.json\n" };
            self.terminal_write_bytes(cmd.as_bytes());
            self.notify("Dev Container command sent to Terminal");
        }
        y += 28.0;
        // GitHub Codespaces
        let r_cs = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(box_r.width() - 16.0, 26.0));
        let resp_cs = Self::hover_response(ui, r_cs, "remote-codespaces");
        if resp_cs.hovered() { p.rect_filled(r_cs, CornerRadius::same(4), HOVER()); }
        p.text(Pos2::new(r_cs.left() + 10.0, r_cs.center().y), Align2::LEFT_CENTER, "Codespaces: Connect to GitHub Codespace (gh codespace ssh)", font(11.5), FG());
        if resp_cs.clicked() {
            self.remote_menu_open = false;
            self.panel_visible = true;
            self.bottom_tab = 3;
            self.terminal_write_bytes(b"gh codespace ssh\n");
            self.notify("Launching GitHub Codespaces picker in Terminal");
        }
        y += 28.0;
        // Remote Tunnels
        let r_tun = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(box_r.width() - 16.0, 26.0));
        let resp_tun = Self::hover_response(ui, r_tun, "remote-tunnels");
        if resp_tun.hovered() { p.rect_filled(r_tun, CornerRadius::same(4), HOVER()); }
        p.text(Pos2::new(r_tun.left() + 10.0, r_tun.center().y), Align2::LEFT_CENTER, "Remote-Tunnels: Turn on Remote Tunnel Access...", font(11.5), FG());
        if resp_tun.clicked() {
            self.remote_menu_open = false;
            self.panel_visible = true;
            self.bottom_tab = 3;
            self.terminal_write_bytes(b"code tunnel\n");
            self.notify("Starting Remote Tunnel in Terminal");
        }
        y += 28.0;
        let r1 = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(box_r.width() - 16.0, 26.0));
        let resp1 = Self::hover_response(ui, r1, "remote-ssh-new");
        if resp1.hovered() { p.rect_filled(r1, CornerRadius::same(4), HOVER()); }
        p.text(Pos2::new(r1.left() + 10.0, r1.center().y), Align2::LEFT_CENTER, "Remote-SSH: Open SSH Terminal...", font(11.5), LINK());
        if resp1.clicked() {
            self.remote_menu_open = false;
            self.panel_visible = true;
            self.bottom_tab = 3;
            self.terminal_write_bytes(b"ssh ");
        }
        y += 28.0;
        let hosts = self.ssh_hosts.clone();
        for (i, host) in hosts.iter().take(6).enumerate() {
            let rh = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(box_r.width() - 16.0, 26.0));
            let resph = Self::hover_response(ui, rh, &format!("remote-ssh-host-{i}"));
            if resph.hovered() { p.rect_filled(rh, CornerRadius::same(4), HOVER()); }
            p.text(Pos2::new(rh.left() + 10.0, rh.center().y), Align2::LEFT_CENTER, format!("Remote-SSH: Connect to {host}"), font(11.5), FG());
            if resph.clicked() {
                self.remote_menu_open = false;
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.terminal_write_bytes(format!("ssh {host}\n").as_bytes());
                self.notify(format!("Connecting via SSH to {host}"));
            }
            y += 28.0;
        }
    }

    fn draw_inline_chat(&mut self, ui: &mut Ui, root: Rect) {
        if !self.custom_setting("chat.inlineChat.enabled", true) { return; }
        if ui.input(|i| (i.modifiers.ctrl || i.modifiers.command) && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(Key::I)) {
            self.inline_chat_open = !self.inline_chat_open;
            self.inline_chat_input.clear();
        }
        if let Some(rx) = &self.inline_chat_rx {
            if let Ok(res) = rx.try_recv() {
                self.inline_chat_rx = None;
                self.inline_chat_busy = false;
                match res {
                    Ok(reply) => {
                        let code = if let Some(s) = reply.split("```").nth(1) {
                            s.lines().skip(1).collect::<Vec<_>>().join("\n")
                        } else {
                            reply
                        };
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            let mut lines: Vec<String> = tab.content.lines().map(String::from).collect();
                            let ins = tab.cursor_line.min(lines.len());
                            lines.insert(ins, code);
                            tab.content = lines.join("\n");
                        }
                        self.inline_chat_open = false;
                        self.notify("Applied Inline Chat edit");
                    }
                    Err(e) => self.notify(e),
                }
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if !self.inline_chat_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.inline_chat_open = false; return; }
        let w = 480.0_f32.min(root.width() - 40.0);
        let box_r = Rect::from_min_size(Pos2::new(root.center().x - w * 0.5, root.top() + 110.0), Vec2::new(w, 42.0));
        let p = ui.painter().with_clip_rect(box_r.expand(10.0));
        p.rect_filled(box_r.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(140));
        p.rect_filled(box_r, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let inp = Rect::from_min_size(Pos2::new(box_r.left() + 10.0, box_r.top() + 8.0), Vec2::new(w - 92.0, 26.0));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let mut q = self.inline_chat_input.clone();
        ui.put(inp, egui::TextEdit::singleline(&mut q).frame(Frame::NONE).font(font(12.0)).text_color(FG()).hint_text(if self.inline_chat_busy { "Generating..." } else { "Ask Copilot to edit or generate code at cursor (Enter)..." }));
        self.inline_chat_input = q;
        let run_r = Rect::from_min_size(Pos2::new(box_r.right() - 74.0, box_r.top() + 8.0), Vec2::new(64.0, 26.0));
        let clicked = Self::text_button(ui, run_r, if self.inline_chat_busy { "..." } else { "Apply" }, "inline-chat-apply", true);
        if (clicked || enter) && !self.inline_chat_busy && !self.inline_chat_input.trim().is_empty() {
            if !self.copilot_config.is_configured() {
                self.notify("Sign in to Copilot or configure a model in Chat first");
                self.chat_visible = true;
                self.copilot_settings_open = true;
            } else {
                let cfg = self.copilot_config.clone();
                let prompt = format!("Return ONLY the raw code to insert (no explanation): {}", self.inline_chat_input.trim());
                let file_ctx = self.file_context();
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || { let _ = tx.send(crate::copilot::send_chat_completion(&cfg, &[("You".into(), prompt)], file_ctx)); });
                self.inline_chat_rx = Some(rx);
                self.inline_chat_busy = true;
            }
        }
    }

    fn load_profiles_list(&mut self) {
        let Some(dir) = config_dir() else { return; };
        let pfile = dir.join("profiles.json");
        if let Ok(raw) = fs::read_to_string(&pfile) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(act) = v.get("active").and_then(|x| x.as_str()) {
                    self.active_profile = act.to_string();
                }
                if let Some(arr) = v.get("profiles").and_then(|x| x.as_array()) {
                    let list: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(String::from)).collect();
                    if !list.is_empty() { self.profiles = list; }
                }
            }
        }
        if !self.profiles.iter().any(|p| p == "Default") {
            self.profiles.insert(0, "Default".into());
        }
    }

    fn save_profiles_list(&self) {
        let Some(dir) = config_dir() else { return; };
        let _ = fs::create_dir_all(&dir);
        let val = serde_json::json!({ "active": self.active_profile, "profiles": self.profiles });
        let _ = fs::write(dir.join("profiles.json"), serde_json::to_string_pretty(&val).unwrap_or_default());
    }

    fn switch_profile(&mut self, name: &str) {
        let Some(dir) = config_dir() else { return; };
        let pdir = dir.join("profiles");
        let _ = fs::create_dir_all(pdir.join(&self.active_profile));
        let _ = fs::create_dir_all(pdir.join(name));
        self.save_user_settings();
        if let Ok(cur) = fs::read_to_string(dir.join("settings.json")) {
            let _ = fs::write(pdir.join(&self.active_profile).join("settings.json"), cur);
        }
        if let Ok(target) = fs::read_to_string(pdir.join(name).join("settings.json")) {
            let _ = fs::write(dir.join("settings.json"), target);
        }
        self.active_profile = name.to_string();
        if !self.profiles.iter().any(|p| p == name) {
            self.profiles.push(name.to_string());
        }
        self.save_profiles_list();
        self.load_user_settings();
        self.notify(format!("Switched to profile '{name}'"));
    }

    fn draw_profile_picker(&mut self, ui: &mut Ui, root: Rect) {
        if !self.profile_picker_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.profile_picker_open = false; return; }
        let w = 420.0;
        let h = (112.0 + (self.profiles.len().min(8) as f32) * 28.0).min(380.0);
        let box_r = Rect::from_min_size(Pos2::new(root.center().x - w * 0.5, root.top() + 48.0), Vec2::new(w, h));
        let p = ui.painter().with_clip_rect(box_r.expand(10.0));
        p.rect_filled(box_r.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(140));
        p.rect_filled(box_r, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(Pos2::new(box_r.left() + 14.0, box_r.top() + 18.0), Align2::LEFT_CENTER, format!("Profiles — Active: {}", self.active_profile), bold(12.0), FG());
        let inp = Rect::from_min_size(Pos2::new(box_r.left() + 12.0, box_r.top() + 34.0), Vec2::new(w - 104.0, 26.0));
        p.rect_filled(inp, CornerRadius::same(4), EDITOR_BG());
        p.rect_stroke(inp, CornerRadius::same(4), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let mut new_name = self.profile_new_name.clone();
        ui.put(inp.shrink2(Vec2::new(6.0, 3.0)), egui::TextEdit::singleline(&mut new_name).frame(Frame::NONE).font(font(11.5)).text_color(FG()).hint_text("New profile name..."));
        self.profile_new_name = new_name;
        let create_r = Rect::from_min_size(Pos2::new(box_r.right() - 84.0, box_r.top() + 34.0), Vec2::new(72.0, 26.0));
        if (Self::text_button(ui, create_r, "Create", "prof-create", true) || enter) && !self.profile_new_name.trim().is_empty() {
            let nm = self.profile_new_name.trim().to_string();
            self.profile_new_name.clear();
            self.switch_profile(&nm);
            self.profile_picker_open = false;
            return;
        }
        let mut y = box_r.top() + 70.0;
        let list = self.profiles.clone();
        let mut switch_to: Option<String> = None;
        let mut delete_name: Option<String> = None;
        for (i, prof) in list.iter().take(8).enumerate() {
            let row = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(w - 16.0, 26.0));
            let is_act = *prof == self.active_profile;
            let del_r = Rect::from_min_size(Pos2::new(row.right() - 26.0, row.top() + 3.0), Vec2::new(22.0, 20.0));
            let del_clicked = prof != "Default" && Self::hover_response(ui, del_r, &format!("prof-del-{i}")).clicked();
            let r = Self::hover_response(ui, row, &format!("prof-row-{i}"));
            if r.hovered() || is_act { p.rect_filled(row, CornerRadius::same(4), if is_act { ACTIVE() } else { HOVER() }); }
            p.text(Pos2::new(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, if is_act { format!("✓ {prof}") } else { prof.clone() }, font(11.5), if is_act { Color32::WHITE } else { FG() });
            if prof != "Default" {
                p.text(del_r.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(11.0), FG_DIM());
            }
            if del_clicked { delete_name = Some(prof.clone()); } else if r.clicked() { switch_to = Some(prof.clone()); }
            y += 28.0;
        }
        if let Some(dn) = delete_name {
            self.profiles.retain(|x| x != &dn);
            if self.active_profile == dn { self.switch_profile("Default"); } else { self.save_profiles_list(); }
            self.notify(format!("Deleted profile '{dn}'"));
        } else if let Some(st) = switch_to {
            self.switch_profile(&st);
            self.profile_picker_open = false;
        }
    }

    fn add_folder_to_workspace(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            if folder != self.workspace && !self.workspace_folders.contains(&folder) {
                self.workspace_folders.push(folder.clone());
                let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("folder").to_string();
                let children = FileNode::read(&folder);
                self.tree.push(FileNode { name: format!("[Workspace] {name}"), path: folder.clone(), is_dir: true, children });
                self.notify(format!("Added folder '{}' to workspace", folder.display()));
            }
        }
    }

    fn save_workspace_as(&mut self) {
        if let Some(dest) = rfd::FileDialog::new().set_file_name("workspace.code-workspace").add_filter("VS Code Workspace", &["code-workspace"]).save_file() {
            let mut folders = vec![serde_json::json!({ "path": self.workspace.to_string_lossy() })];
            for f in &self.workspace_folders {
                folders.push(serde_json::json!({ "path": f.to_string_lossy() }));
            }
            let doc = serde_json::json!({ "folders": folders, "settings": {} });
            match fs::write(&dest, serde_json::to_string_pretty(&doc).unwrap_or_default()) {
                Ok(_) => self.notify(format!("Saved workspace to {}", dest.display())),
                Err(e) => self.notify(format!("Failed to save workspace: {e}")),
            }
        }
    }

    fn open_workspace_file(&mut self) {
        if let Some(src) = rfd::FileDialog::new().add_filter("VS Code Workspace", &["code-workspace"]).pick_file() {
            if let Ok(raw) = fs::read_to_string(&src) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(arr) = v.get("folders").and_then(|x| x.as_array()) {
                        let base = src.parent().unwrap_or(Path::new("."));
                        let mut paths: Vec<PathBuf> = Vec::new();
                        for item in arr {
                            if let Some(ps) = item.get("path").and_then(|x| x.as_str()) {
                                let p = PathBuf::from(ps);
                                let abs = if p.is_absolute() { p } else { base.join(p) };
                                if abs.is_dir() { paths.push(abs); }
                            }
                        }
                        if let Some(first) = paths.first().cloned() {
                            self.workspace = first;
                            self.workspace_folders = paths.into_iter().skip(1).collect();
                            self.refresh_files();
                            for extra in self.workspace_folders.clone() {
                                let name = extra.file_name().and_then(|n| n.to_str()).unwrap_or("folder").to_string();
                                let children = FileNode::read(&extra);
                                self.tree.push(FileNode { name: format!("[Workspace] {name}"), path: extra, is_dir: true, children });
                            }
                            self.notify(format!("Opened workspace {}", src.file_name().and_then(|n| n.to_str()).unwrap_or("")));
                        }
                    }
                }
            }
        }
    }

    fn draw_merge_editor(&mut self, ui: &mut Ui, root: Rect) {
        // Show floating "Resolve in Merge Editor" button if active file has conflict markers
        let has_conflicts = self.tabs.get(self.active_tab).is_some_and(|t| t.content.contains("<<<<<<<") && t.content.contains("=======") && t.content.contains(">>>>>>>"));
        if has_conflicts && !self.merge_editor_open {
            let btn = Rect::from_min_size(Pos2::new(root.right() - 480.0, root.bottom() - 64.0), Vec2::new(168.0, 28.0));
            if Self::text_button(ui, btn, "Resolve in Merge Editor", "open-merge-editor-btn", true) {
                self.merge_editor_open = true;
            }
        }
        if !self.merge_editor_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.merge_editor_open = false; return; }
        let area = Rect::from_min_max(Pos2::new(root.left() + 60.0, root.top() + 50.0), Pos2::new(root.right() - 60.0, root.bottom() - 44.0));
        let p = ui.painter().with_clip_rect(area.expand(6.0));
        p.rect_filled(area.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(150));
        p.rect_filled(area, CornerRadius::same(6), EDITOR_BG());
        p.rect_stroke(area, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);

        // Header bar
        let hdr = Rect::from_min_size(area.min, Vec2::new(area.width(), 36.0));
        p.rect_filled(hdr, CornerRadius::ZERO, PANEL_ALT());
        p.line_segment([hdr.left_bottom(), hdr.right_bottom()], Stroke::new(1.0, BORDER()));
        let content = self.tabs.get(self.active_tab).map(|t| t.content.clone()).unwrap_or_default();
        let title = self.tabs.get(self.active_tab).map(|t| t.title.clone()).unwrap_or_else(|| "Merge Editor".into());
        let mut current_lines: Vec<String> = Vec::new();
        let mut incoming_lines: Vec<String> = Vec::new();
        let mut conflict_count = 0usize;
        let mut mode = 0u8; // 0=normal, 1=current, 2=incoming
        for line in content.lines() {
            if line.starts_with("<<<<<<<") { mode = 1; conflict_count += 1; continue; }
            if line.starts_with("=======") && mode == 1 { mode = 2; continue; }
            if line.starts_with(">>>>>>>") && mode == 2 { mode = 0; continue; }
            match mode {
                0 => { current_lines.push(line.to_string()); incoming_lines.push(line.to_string()); }
                1 => current_lines.push(line.to_string()),
                2 => incoming_lines.push(line.to_string()),
                _ => {}
            }
        }
        p.text(Pos2::new(hdr.left() + 14.0, hdr.center().y), Align2::LEFT_CENTER, format!("3-Way Merge Editor — {title}  ({conflict_count} conflicts)"), bold(12.0), FG());
        let close_r = Rect::from_min_size(Pos2::new(hdr.right() - 70.0, hdr.top() + 6.0), Vec2::new(60.0, 24.0));
        if Self::text_button(ui, close_r, "Close", "merge-close", false) { self.merge_editor_open = false; return; }
        let complete_r = Rect::from_min_size(Pos2::new(close_r.left() - 126.0, hdr.top() + 6.0), Vec2::new(118.0, 24.0));
        if Self::text_button(ui, complete_r, "Complete Merge", "merge-complete", true) {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                let live_result = tab.content.clone();
                if let Some(path) = tab.path.clone() {
                    let _ = fs::write(&path, &live_result);
                    tab.saved = live_result;
                    let _ = std::process::Command::new("git").args(["add", &path.to_string_lossy()]).current_dir(&self.workspace).status();
                    self.notify("Merge completed (saved edited Result) and staged with git add");
                }
            }
            self.merge_editor_open = false;
            return;
        }
        let both_r = Rect::from_min_size(Pos2::new(complete_r.left() - 126.0, hdr.top() + 6.0), Vec2::new(118.0, 24.0));
        if Self::text_button(ui, both_r, "Accept Both", "merge-both", false) {
            let merged: String = content.lines().filter(|l| !l.starts_with("<<<<<<<") && !l.starts_with("=======") && !l.starts_with(">>>>>>>")).collect::<Vec<_>>().join("\n");
            if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.content = merged; }
            self.notify("Accepted both changes");
        }
        let cur_r = Rect::from_min_size(Pos2::new(both_r.left() - 122.0, hdr.top() + 6.0), Vec2::new(114.0, 24.0));
        if Self::text_button(ui, cur_r, "Accept Current", "merge-cur", false) {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.content = current_lines.join("\n"); }
            self.notify("Accepted Current (Ours)");
        }
        let inc_r = Rect::from_min_size(Pos2::new(cur_r.left() - 126.0, hdr.top() + 6.0), Vec2::new(118.0, 24.0));
        if Self::text_button(ui, inc_r, "Accept Incoming", "merge-inc", false) {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.content = incoming_lines.join("\n"); }
            self.notify("Accepted Incoming (Theirs)");
        }

        // 3 panes: Top-Left Incoming, Top-Right Current, Bottom Result
        let body = Rect::from_min_max(Pos2::new(area.left(), hdr.bottom()), area.max);
        let mid_y = body.top() + body.height() * 0.52;
        let mid_x = body.center().x;
        let inc_pane = Rect::from_min_max(body.min, Pos2::new(mid_x, mid_y));
        let cur_pane = Rect::from_min_max(Pos2::new(mid_x, body.top()), Pos2::new(body.right(), mid_y));
        let res_pane = Rect::from_min_max(Pos2::new(body.left(), mid_y), body.max);
        p.line_segment([Pos2::new(mid_x, body.top()), Pos2::new(mid_x, mid_y)], Stroke::new(1.0, BORDER()));
        p.line_segment([Pos2::new(body.left(), mid_y), Pos2::new(body.right(), mid_y)], Stroke::new(1.0, BORDER()));

        let draw_pane = |pane: Rect, label: &str, accent: Color32, lines: &[String]| {
            let pp = ui.painter().with_clip_rect(pane);
            pp.rect_filled(Rect::from_min_size(pane.min, Vec2::new(pane.width(), 22.0)), CornerRadius::ZERO, PANEL_ALT());
            pp.text(Pos2::new(pane.left() + 10.0, pane.top() + 11.0), Align2::LEFT_CENTER, label, bold(10.5), accent);
            let mut y = pane.top() + 28.0;
            for (i, line) in lines.iter().enumerate() {
                if y > pane.bottom() - 12.0 { break; }
                pp.text(Pos2::new(pane.left() + 8.0, y), Align2::LEFT_TOP, format!("{:>3}  {line}", i + 1), mono(11.5), FG());
                y += 17.0;
            }
        };
        draw_pane(inc_pane, "Incoming (Theirs)", Color32::from_rgb(0x40, 0xa6, 0xff), &incoming_lines);
        draw_pane(cur_pane, "Current (Ours)", Color32::from_rgb(0x40, 0xc8, 0xae), &current_lines);
        {
            let pp = ui.painter().with_clip_rect(res_pane);
            pp.rect_filled(Rect::from_min_size(res_pane.min, Vec2::new(res_pane.width(), 22.0)), CornerRadius::ZERO, PANEL_ALT());
            pp.text(Pos2::new(res_pane.left() + 10.0, res_pane.top() + 11.0), Align2::LEFT_CENTER, "Result (Editable)", bold(10.5), FG());
            let edit_r = Rect::from_min_max(Pos2::new(res_pane.left() + 6.0, res_pane.top() + 24.0), Pos2::new(res_pane.right() - 6.0, res_pane.bottom() - 6.0));
            let mut editable = content;
            ui.scope_builder(egui::UiBuilder::new().max_rect(edit_r), |ui| {
                egui::ScrollArea::vertical().id_salt("merge-result-scroll").show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut editable)
                            .frame(Frame::NONE)
                            .font(mono(11.5))
                            .text_color(FG())
                            .desired_width(edit_r.width() - 8.0),
                    );
                });
            });
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                if tab.content != editable {
                    tab.content = editable;
                }
            }
        }
    }

    fn draw_terminal_profile_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.terminal_profile_menu { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.terminal_profile_menu = false; return; }
        let profiles = [
            ("bash", "/bin/bash", "GNU Bash shell"),
            ("sh", "/bin/sh", "POSIX shell"),
            ("python3", "python3", "Python 3 Interactive REPL"),
            ("node", "node", "Node.js Interactive REPL"),
        ];
        let w = 360.0;
        let h = 40.0 + (profiles.len() as f32) * 28.0 + 10.0;
        let box_r = Rect::from_min_size(Pos2::new(root.center().x - w * 0.5, root.top() + 48.0), Vec2::new(w, h));
        let p = ui.painter().with_clip_rect(box_r.expand(10.0));
        p.rect_filled(box_r.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(140));
        p.rect_filled(box_r, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(Pos2::new(box_r.left() + 14.0, box_r.top() + 18.0), Align2::LEFT_CENTER, "Select Terminal Profile", bold(12.0), FG());
        let mut y = box_r.top() + 36.0;
        for (i, (name, cmd, desc)) in profiles.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, y), Vec2::new(w - 16.0, 26.0));
            let r = Self::hover_response(ui, row, &format!("term-prof-{i}"));
            if r.hovered() { p.rect_filled(row, CornerRadius::same(4), HOVER()); }
            p.text(Pos2::new(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, *name, bold(11.5), FG());
            p.text(Pos2::new(row.left() + 90.0, row.center().y), Align2::LEFT_CENTER, *desc, font(11.0), FG_DIM());
            if r.clicked() {
                self.terminal_profile_menu = false;
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.terminal_write_bytes(format!("{cmd}\n").as_bytes());
                self.notify(format!("Launched terminal profile: {name}"));
            }
            y += 28.0;
        }
    }

    fn open_user_snippets_file(&mut self) {
        let Some(dir) = config_dir() else { self.notify("Config directory unavailable"); return; };
        let snip_dir = dir.join("snippets");
        let _ = fs::create_dir_all(&snip_dir);
        let path = snip_dir.join("global.code-snippets");
        if !path.exists() {
            let template = "{\n\t\"Print to console\": {\n\t\t\"prefix\": \"log\",\n\t\t\"body\": [\n\t\t\t\"console.log('$1');\",\n\t\t\t\"$2\"\n\t\t],\n\t\t\"description\": \"Log output to console\"\n\t}\n}\n";
            let _ = fs::write(&path, template);
        }
        self.open_file(path);
        self.notify("Opened global.code-snippets");
    }

    fn draw_screencast_overlay(&mut self, ui: &mut Ui, root: Rect) {
        if !self.screencast_mode { return; }
        let now = ui.input(|i| i.time);
        ui.input(|i| {
            if i.pointer.primary_clicked() {
                if let Some(pos) = i.pointer.interact_pos() {
                    self.screencast_click_pos = Some((pos, now + 0.55));
                }
            }
            for ev in &i.events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                    let mut parts: Vec<&str> = Vec::new();
                    if modifiers.ctrl { parts.push("Ctrl"); }
                    if modifiers.shift { parts.push("Shift"); }
                    if modifiers.alt { parts.push("Alt"); }
                    let kname = key.name();
                    parts.push(kname);
                    self.screencast_last_key = parts.join(" + ");
                    self.screencast_until = now + 1.4;
                }
            }
        });
        let p = ui.painter().with_clip_rect(root);
        if let Some((pos, until)) = self.screencast_click_pos {
            if now < until {
                let frac = ((until - now) / 0.55) as f32;
                let radius = 10.0 + (1.0 - frac) * 18.0;
                p.circle_stroke(pos, radius, Stroke::new(2.0, Color32::from_rgba_unmultiplied(0xff, 0x52, 0x52, (frac * 220.0) as u8)));
                ui.ctx().request_repaint();
            } else {
                self.screencast_click_pos = None;
            }
        }
        if !self.screencast_last_key.is_empty() && now < self.screencast_until {
            let text = self.screencast_last_key.clone();
            let w = (text.len() as f32 * 13.0 + 36.0).max(110.0);
            let pill = Rect::from_center_size(Pos2::new(root.center().x, root.bottom() - 88.0), Vec2::new(w, 42.0));
            p.rect_filled(pill, CornerRadius::same(6), Color32::from_rgba_unmultiplied(20, 20, 22, 225));
            p.rect_stroke(pill, CornerRadius::same(6), Stroke::new(1.0, Color32::from_rgb(0x45, 0x45, 0x48)), StrokeKind::Inside);
            p.text(pill.center(), Align2::CENTER_CENTER, text, bold(18.0), Color32::WHITE);
            ui.ctx().request_repaint();
        }
    }

    fn record_local_history_snapshot(path: &Path, content: &str) {
        let Some(dir) = config_dir() else { return; };
        let key = path.to_string_lossy().replace(['/', '\\', ':', ' '], "_");
        let hist_dir = dir.join("local-history").join(&key);
        let _ = fs::create_dir_all(&hist_dir);
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let snap = hist_dir.join(format!("{ts}.snap"));
        let _ = fs::write(snap, content);
    }

    fn open_local_history_for_active(&mut self) {
        let Some(path) = self.tabs.get(self.active_tab).and_then(|t| t.path.clone()) else {
            self.notify("Open a saved file to view Local History");
            return;
        };
        let Some(dir) = config_dir() else { return; };
        let key = path.to_string_lossy().replace(['/', '\\', ':', ' '], "_");
        let hist_dir = dir.join("local-history").join(&key);
        let mut entries: Vec<PathBuf> = fs::read_dir(&hist_dir).ok().into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        entries.reverse();
        if entries.is_empty() {
            Self::record_local_history_snapshot(&path, &self.tabs[self.active_tab].content);
            self.notify("Created initial Local History snapshot; save file to record more versions");
            return;
        }
        let mut out = format!("# Local History — {}\n\nSnapshots stored in `{}`:\n\n", path.display(), hist_dir.display());
        for (i, snap) in entries.iter().take(25).enumerate() {
            let size = fs::metadata(snap).map(|m| m.len()).unwrap_or(0);
            let name = snap.file_name().and_then(|n| n.to_str()).unwrap_or("snapshot");
            out.push_str(&format!("{:>2}. `{}` ({} bytes) — {}\n", i + 1, name, size, snap.display()));
        }
        if let Some(latest) = entries.first() {
            if let Ok(text) = fs::read_to_string(latest) {
                out.push_str("\n---\n# Latest Snapshot Preview\n\n");
                out.push_str(&text.chars().take(4000).collect::<String>());
            }
        }
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = format!("Local History: {}", path.file_name().and_then(|n| n.to_str()).unwrap_or("file"));
        tab.content = out;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn restore_latest_local_history_for_active(&mut self) {
        let Some(path) = self.tabs.get(self.active_tab).and_then(|t| t.path.clone()) else {
            self.notify("Open a saved file to restore Local History");
            return;
        };
        let Some(dir) = config_dir() else { return; };
        let key = path.to_string_lossy().replace(['/', '\\', ':', ' '], "_");
        let hist_dir = dir.join("local-history").join(&key);
        let mut entries: Vec<PathBuf> = fs::read_dir(&hist_dir).ok().into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        entries.reverse();
        if let Some(latest) = entries.first() {
            if let Ok(text) = fs::read_to_string(latest) {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.content = text.clone();
                    tab.saved = text.clone();
                }
                let _ = fs::write(&path, &text);
                self.notify(format!("Restored {} from Local History snapshot", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
                return;
            }
        }
        self.notify("No Local History snapshot found for active file");
    }

    fn open_mcp_workspace_config(&mut self) {
        let vscode_dir = self.workspace.join(".vscode");
        let _ = fs::create_dir_all(&vscode_dir);
        let mcp_path = vscode_dir.join("mcp.json");
        if !mcp_path.exists() {
            let tpl = "{\n  \"servers\": {\n    \"filesystem\": {\n      \"type\": \"stdio\",\n      \"command\": \"npx\",\n      \"args\": [\"-y\", \"@modelcontextprotocol/server-filesystem\", \".\"]\n    }\n  }\n}\n";
            let _ = fs::write(&mcp_path, tpl);
        }
        self.open_file(mcp_path);
        self.notify("Opened .vscode/mcp.json");
    }

    fn open_mcp_servers_view(&mut self) {
        if !self.workspace_trusted {self.trust_dialog_open=true;return;}
        let (started, failed) = self.mcp_manager.start_all(&self.workspace);
        let tools = self.mcp_manager.all_tools();
        let mut out = format!("# Model Context Protocol (MCP) Servers\n\nRunning: **{started}** | Failed: **{failed}** | Discovered Tools: **{}**\n\nInvoke any tool in Copilot Chat with `/mcp <server> <tool> {{\"arg\": \"val\"}}`.\n\n", tools.len());
        if self.mcp_manager.clients.is_empty() && self.mcp_manager.last_errors.is_empty() {
            out.push_str("No `.vscode/mcp.json` servers configured.\nRun **MCP: Open Workspace Configuration (.vscode/mcp.json)** to configure MCP servers.\n");
        } else {
            for (name, client) in &self.mcp_manager.clients {
                if let Ok(c) = client.lock() {
                    out.push_str(&format!("## {name} (`{}`) — Connected ({})\n", c.config.command, c.server_info));
                    for t in &c.tools {
                        out.push_str(&format!("- `{}` — {}\n", t.name, t.description));
                    }
                    out.push('\n');
                }
            }
            for (name, err) in &self.mcp_manager.last_errors {
                out.push_str(&format!("## {name} — Error\n- {err}\n\n"));
            }
        }
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "MCP Servers".into();
        tab.content = out;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn open_multi_diff_editor(&mut self) {
        let out = std::process::Command::new("git")
            .args(["diff", "HEAD"])
            .current_dir(&self.workspace)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let body = if out.trim().is_empty() {
            "# Multi-Diff Editor\n\nWorking tree is clean — no uncommitted changes against HEAD.\n".to_string()
        } else {
            out
        };
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "All Changes (Multi-Diff)".into();
        tab.content = body;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn open_issue_reporter(&mut self) {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let exts = self.extension_host.infos.len();
        let report = format!(
            "# Issue Report — rust-code\n\n## System Info\n- **App**: rust-code v0.1.0 (Native Rust / egui)\n- **OS / Arch**: {os} ({arch})\n- **Active Profile**: {}\n- **Installed Extensions**: {exts}\n- **Open Tabs**: {}\n- **Workspace**: {}\n\n## Steps to Reproduce\n1. \n2. \n\n## Expected Behavior\n\n## Actual Behavior\n",
            self.active_profile, self.tabs.len(), self.workspace.display()
        );
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "Issue Reporter".into();
        tab.content = report;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        self.notify("Opened Issue Reporter diagnostics tab");
    }

    fn open_startup_performance(&mut self) {
        let pid = std::process::id();
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let rss_line = status.lines().find(|l| l.starts_with("VmRSS:")).unwrap_or("VmRSS: unknown");
        let threads_line = status.lines().find(|l| l.starts_with("Threads:")).unwrap_or("Threads: unknown");
        let exe = std::env::current_exe().ok();
        let bin_mb = exe.as_ref().and_then(|p| fs::metadata(p).ok()).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
        let report = format!(
            "# Startup Performance — rust-code\n\n| Metric | Value |\n|---|---|\n| Process ID | {pid} |\n| Executable Size | {bin_mb:.1} MB |\n| Resident Memory | {rss_line} |\n| OS Threads | {threads_line} |\n| Loaded Extensions | {} |\n| Open Editor Tabs | {} |\n| Workspace Folders | {} |\n",
            self.extension_host.infos.len(), self.tabs.len(), self.workspace_folders.len().max(1)
        );
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "Startup Performance".into();
        tab.content = report;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn open_external_terminal(&mut self) {
        let candidates = ["x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "xterm"];
        for term in candidates {
            if std::process::Command::new(term).current_dir(&self.workspace).spawn().is_ok() {
                self.notify(format!("Launched external terminal ({term})"));
                return;
            }
        }
        self.notify("No external terminal emulator found on PATH");
    }

    fn copy_github_permalink(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(path) = tab.path.clone() else { self.notify("Open a tracked file to copy a GitHub Permalink"); return; };
        let line = tab.cursor_line + 1;
        let remote = std::process::Command::new("git").args(["remote", "get-url", "origin"]).current_dir(&self.workspace).output().ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let sha = std::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&self.workspace).output().ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        if remote.is_empty() || sha.is_empty() {
            self.notify("Not inside a Git repository with an origin remote");
            return;
        }
        let base = remote
            .trim_end_matches(".git")
            .replace("git@github.com:", "https://github.com/");
        let rel = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let url = format!("{base}/blob/{sha}/{rel}#L{line}");
        if let Ok(mut cb) = arboard::Clipboard::new() { let _ = cb.set_text(url.clone()); }
        self.notify(format!("Copied GitHub Permalink: {url}"));
    }

    fn store_cloud_changes(&mut self) {
        let Some(dir) = config_dir() else { return; };
        let patch_dir = dir.join("edit-sessions");
        let _ = fs::create_dir_all(&patch_dir);
        let diff = std::process::Command::new("git").args(["diff"]).current_dir(&self.workspace).output().ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        if diff.trim().is_empty() {
            self.notify("No unstaged working changes to store");
            return;
        }
        let patch_file = patch_dir.join("latest.patch");
        let _ = fs::write(&patch_file, &diff);
        self.notify(format!("Stored working changes ({} bytes) to edit session", diff.len()));
    }

    fn resume_cloud_changes(&mut self) {
        let Some(dir) = config_dir() else { return; };
        let patch_file = dir.join("edit-sessions").join("latest.patch");
        if !patch_file.exists() {
            self.notify("No stored edit session found");
            return;
        }
        let ok = std::process::Command::new("git").args(["apply"]).arg(&patch_file).current_dir(&self.workspace).status().is_ok_and(|s| s.success());
        self.notify(if ok { "Resumed working changes from stored edit session" } else { "Failed to apply stored edit session patch" });
        self.refresh_files();
    }

    fn open_interactive_window(&mut self) {
        let nb_path = self.workspace.join(".rustcode-interactive.ipynb");
        if !nb_path.exists() {
            let tpl = "{\n \"cells\": [\n  {\n   \"cell_type\": \"code\",\n   \"execution_count\": null,\n   \"metadata\": {},\n   \"outputs\": [],\n   \"source\": [\"print('Hello from rust-code Interactive Window!')\\n\"]\n  }\n ],\n \"metadata\": {},\n \"nbformat\": 4,\n \"nbformat_minor\": 5\n}\n";
            let _ = fs::write(&nb_path, tpl);
        }
        self.open_file(nb_path);
        self.notify("Opened Interactive Window (Python REPL)");
    }

    fn open_default_keybindings_json(&mut self) {
        let json = "[\n  { \"key\": \"ctrl+shift+p\", \"command\": \"workbench.action.showCommands\" },\n  { \"key\": \"ctrl+p\", \"command\": \"workbench.action.quickOpen\" },\n  { \"key\": \"ctrl+s\", \"command\": \"workbench.action.files.save\" },\n  { \"key\": \"ctrl+f\", \"command\": \"actions.find\" },\n  { \"key\": \"ctrl+h\", \"command\": \"editor.action.startFindReplaceAction\" },\n  { \"key\": \"ctrl+i\", \"command\": \"inlineChat.start\" },\n  { \"key\": \"ctrl+`\", \"command\": \"workbench.action.terminal.toggleTerminal\" },\n  { \"key\": \"ctrl+b\", \"command\": \"workbench.action.toggleSidebarVisibility\" },\n  { \"key\": \"ctrl+j\", \"command\": \"workbench.action.togglePanel\" },\n  { \"key\": \"ctrl+,\", \"command\": \"workbench.action.openSettings\" },\n  { \"key\": \"f12\", \"command\": \"editor.action.revealDefinition\" },\n  { \"key\": \"f2\", \"command\": \"editor.action.rename\" },\n  { \"key\": \"f8\", \"command\": \"editor.action.marker.nextInFiles\" },\n  { \"key\": \"ctrl+alt+k\", \"command\": \"bookmarks.toggle\" }\n]\n";
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "Default Keybindings (JSON)".into();
        tab.content = json.into();
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn open_process_explorer(&mut self) {
        let my_pid = std::process::id();
        let mut out = String::from("# Process Explorer — rust-code\n\n");
        out.push_str(&format!("{:<8} {:<8} {:<8} {:<10} {}\n", "PID", "PPID", "CPU %", "RSS (MB)", "Process"));
        out.push_str(&format!("{}\n", "-".repeat(64)));
        if let Ok(res) = std::process::Command::new("ps").args(["-eo", "pid,ppid,%cpu,rss,comm", "--no-headers"]).output() {
            let text = String::from_utf8_lossy(&res.stdout);
            for line in text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() < 5 { continue; }
                let pid = parts[0].parse::<u32>().unwrap_or(0);
                let ppid = parts[1].parse::<u32>().unwrap_or(0);
                let comm = parts[4..].join(" ");
                if pid == my_pid || ppid == my_pid || comm.contains("rust-code") || comm.contains("rust-analyzer") || comm.contains("node") {
                    let rss_mb = parts[3].parse::<f64>().unwrap_or(0.0) / 1024.0;
                    out.push_str(&format!("{:<8} {:<8} {:<8} {:<10.1} {}\n", parts[0], parts[1], parts[2], rss_mb, comm));
                }
            }
        }
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        tab.title = "Process Explorer".into();
        tab.content = out;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn toggle_bookmark_at_cursor(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(path) = tab.path.clone() else { return; };
        let line = tab.cursor_line;
        let list = self.bookmarks.entry(path).or_default();
        if let Some(pos) = list.iter().position(|&l| l == line) {
            list.remove(pos);
            self.notify(format!("Removed bookmark at line {}", line + 1));
        } else {
            list.push(line);
            list.sort_unstable();
            self.notify(format!("Added bookmark at line {}", line + 1));
        }
    }

    fn jump_next_bookmark(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        let Some(path) = tab.path.clone() else { return; };
        let Some(list) = self.bookmarks.get(&path) else { self.notify("No bookmarks in this file"); return; };
        if list.is_empty() { self.notify("No bookmarks in this file"); return; }
        let next = list.iter().copied().find(|&l| l > tab.cursor_line).unwrap_or(list[0]);
        tab.cursor_line = next;
        tab.cursor_col = 0;
        self.editor_scroll_target = Some((next as f32 * editor_line_height() - 95.0).max(0.0));
    }

    fn draw_comment_thread_widget(&mut self, ui: &mut Ui, root: Rect) {
        if ui.input(|i| i.modifiers.ctrl && i.modifiers.alt && i.key_pressed(Key::K)) {
            self.toggle_bookmark_at_cursor();
        }
        let Some((path, line)) = self.comment_editor_open.clone() else { return; };
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.comment_editor_open = None; return; }
        let existing = self.review_comments.get(&(path.clone(), line)).cloned().unwrap_or_default();
        let w = 440.0;
        let h = 124.0 + (existing.len().min(4) as f32) * 34.0;
        let box_r = Rect::from_min_size(Pos2::new(root.center().x - w * 0.5, root.top() + 96.0), Vec2::new(w, h));
        let p = ui.painter().with_clip_rect(box_r.expand(10.0));
        p.rect_filled(box_r.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(140));
        p.rect_filled(box_r, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        p.text(Pos2::new(box_r.left() + 14.0, box_r.top() + 18.0), Align2::LEFT_CENTER, format!("Review Comment — {fname}:{}", line + 1), bold(12.0), FG());
        let mut y = box_r.top() + 36.0;
        for (author, body) in existing.iter().take(4) {
            p.text(Pos2::new(box_r.left() + 14.0, y), Align2::LEFT_TOP, format!("{author}:"), bold(10.5), LINK());
            p.text(Pos2::new(box_r.left() + 14.0, y + 14.0), Align2::LEFT_TOP, body, font(11.0), FG());
            y += 34.0;
        }
        let inp = Rect::from_min_size(Pos2::new(box_r.left() + 12.0, y + 4.0), Vec2::new(w - 24.0, 34.0));
        p.rect_filled(inp, CornerRadius::same(4), EDITOR_BG());
        p.rect_stroke(inp, CornerRadius::same(4), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        let mut draft = self.comment_draft.clone();
        ui.put(inp.shrink2(Vec2::new(6.0, 4.0)), egui::TextEdit::singleline(&mut draft).frame(Frame::NONE).font(font(11.5)).text_color(FG()).hint_text("Leave a review comment..."));
        self.comment_draft = draft;
        let btn_y = inp.bottom() + 10.0;
        let add_r = Rect::from_min_size(Pos2::new(box_r.left() + 12.0, btn_y), Vec2::new(112.0, 26.0));
        if Self::text_button(ui, add_r, "Add Comment", "comment-submit", true) && !self.comment_draft.trim().is_empty() {
            let author = if !self.copilot_config.github_user.is_empty() { format!("@{}", self.copilot_config.github_user) } else { "You".into() };
            self.review_comments.entry((path.clone(), line)).or_default().push((author, self.comment_draft.trim().to_string()));
            self.comment_draft.clear();
            self.notify("Added review comment");
        }
        let res_r = Rect::from_min_size(Pos2::new(add_r.right() + 8.0, btn_y), Vec2::new(114.0, 26.0));
        if Self::text_button(ui, res_r, "Resolve Thread", "comment-resolve", false) {
            self.review_comments.remove(&(path, line));
            self.comment_editor_open = None;
            self.notify("Resolved comment thread");
            return;
        }
        let cls_r = Rect::from_min_size(Pos2::new(box_r.right() - 72.0, btn_y), Vec2::new(60.0, 26.0));
        if Self::text_button(ui, cls_r, "Close", "comment-close", false) {
            self.comment_editor_open = None;
        }
    }

    fn open_git_branch_picker(&mut self) {
        self.git_branch_picker_open = true;
        self.git_branch_query.clear();
        self.git_branches.clear();
        if let Ok(o) = std::process::Command::new("git").args(["branch", "--format=%(refname:short)"]).current_dir(&self.workspace).output() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let b = line.trim();
                if !b.is_empty() { self.git_branches.push(b.to_string()); }
            }
        }
    }

    fn draw_git_branch_picker(&mut self, ui: &mut Ui, root: Rect) {
        if !self.git_branch_picker_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.git_branch_picker_open = false; return; }
        let w = 520.0_f32.min(root.width() - 40.0);
        let q = self.git_branch_query.trim().to_string();
        let matches: Vec<String> = self.git_branches.iter().filter(|b| q.is_empty() || b.to_lowercase().contains(&q.to_lowercase())).cloned().collect();
        let rows = matches.len().min(10) + usize::from(!q.is_empty() && !matches.iter().any(|b| b == &q));
        let h = 42.0 + (rows.max(1) as f32) * 26.0 + 10.0;
        let box_r = Rect::from_min_size(Pos2::new(root.center().x - w * 0.5, root.top() + 38.0), Vec2::new(w, h));
        let p = ui.painter().with_clip_rect(box_r.expand(12.0));
        p.rect_filled(box_r.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(6), Color32::from_black_alpha(130));
        p.rect_filled(box_r, CornerRadius::same(6), PANEL_ALT());
        p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let input_r = Rect::from_min_size(Pos2::new(box_r.left() + 8.0, box_r.top() + 8.0), Vec2::new(w - 16.0, 26.0));
        p.rect_filled(input_r, CornerRadius::same(3), EDITOR_BG());
        p.rect_stroke(input_r, CornerRadius::same(3), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let mut q_edit = self.git_branch_query.clone();
        ui.put(input_r.shrink2(Vec2::new(6.0, 2.0)), egui::TextEdit::singleline(&mut q_edit).frame(egui::Frame::NONE).font(font(12.0)).text_color(FG()).hint_text("Select a branch to checkout or type a new branch name..."));
        self.git_branch_query = q_edit;

        let mut y = input_r.bottom() + 6.0;
        let mut checkout_target: Option<(String, bool)> = None;
        if !q.is_empty() && !matches.iter().any(|b| b == &q) {
            let row = Rect::from_min_size(Pos2::new(box_r.left() + 6.0, y), Vec2::new(w - 12.0, 24.0));
            let r = Self::hover_response(ui, row, "git-branch-create");
            if r.hovered() { p.rect_filled(row, CornerRadius::same(3), ACTIVE()); }
            p.text(Pos2::new(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, format!("+ Create new branch '{q}'"), font(11.5), LINK());
            if r.clicked() { checkout_target = Some((q.clone(), true)); }
            y += 26.0;
        }
        for (i, b) in matches.iter().take(10).enumerate() {
            let row = Rect::from_min_size(Pos2::new(box_r.left() + 6.0, y), Vec2::new(w - 12.0, 24.0));
            let r = Self::hover_response(ui, row, &format!("git-branch-{i}"));
            if r.hovered() { p.rect_filled(row, CornerRadius::same(3), HOVER()); }
            p.text(Pos2::new(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, format!("{}  {b}", icons::SOURCE_CONTROL), font(11.5), FG());
            if r.clicked() { checkout_target = Some((b.clone(), false)); }
            y += 26.0;
        }
        if let Some((branch, create)) = checkout_target {
            let args = if create { vec!["checkout", "-b", branch.as_str()] } else { vec!["checkout", branch.as_str()] };
            let ok = std::process::Command::new("git").args(&args).current_dir(&self.workspace).status().is_ok_and(|s| s.success());
            self.notify(if ok { format!("Switched to branch '{branch}'") } else { format!("Failed to checkout '{branch}'") });
            self.git_branch_picker_open = false;
            self.refresh_files();
        }
    }

    fn draw_floating_debug_toolbar(&mut self, ui: &mut Ui, root: Rect) {
        if !self.debug_active { return; }
        let bar_size = Vec2::new(212.0, 30.0);
        let base = Pos2::new(root.center().x - bar_size.x * 0.5, root.top() + 40.0) + self.debug_toolbar_offset;
        let bar = Rect::from_min_size(base, bar_size);
        let p = ui.painter().with_clip_rect(bar.expand(10.0));
        p.rect_filled(bar.translate(Vec2::new(0.0, 3.0)), CornerRadius::same(5), Color32::from_black_alpha(120));
        p.rect_filled(bar, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(bar, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let grip = Rect::from_min_size(bar.min, Vec2::new(18.0, bar.height()));
        let drag = ui.interact(grip, ui.scope_id().with("debug-toolbar-drag"), Sense::drag());
        if drag.dragged() { self.debug_toolbar_offset += drag.drag_delta(); }
        p.text(grip.center(), Align2::CENTER_CENTER, "⋮⋮", font(11.0), FG_DIM());
        let btns = [
            (if self.debug_stopped { icons::DEBUG_CONTINUE } else { icons::DEBUG_PAUSE }, "dbg-tb-cont"),
            (icons::DEBUG_STEP_OVER, "dbg-tb-over"),
            (icons::DEBUG_STEP_INTO, "dbg-tb-into"),
            (icons::DEBUG_STEP_OUT, "dbg-tb-out"),
            (icons::DEBUG_RESTART, "dbg-tb-restart"),
            (icons::DEBUG_STOP, "dbg-tb-stop"),
        ];
        let mut bx = grip.right() + 4.0;
        for (idx, (icon, id)) in btns.iter().enumerate() {
            let br = Rect::from_min_size(Pos2::new(bx, bar.top() + 3.0), Vec2::new(28.0, 24.0));
            if Self::draw_icon_button_sized(ui, br, *icon, id, false, 13.0) {
                match idx {
                    0 => self.debug_control(if self.debug_stopped { "continue" } else { "pause" }),
                    1 => self.debug_control("next"),
                    2 => self.debug_control("step"),
                    3 => self.debug_control("finish"),
                    4 => self.debug_control("restart"),
                    _ => self.debug_control("stop"),
                }
            }
            bx += 30.0;
        }
    }

    fn open_hierarchy(&mut self, kind: &str) {
        let sym = self.tabs.get(self.active_tab)
            .map(|t| word_at(&t.content, t.cursor_line, t.cursor_col))
            .unwrap_or_default();
        if sym.is_empty() {
            self.notify("Place cursor on a symbol to inspect hierarchy");
            return;
        }
        self.hierarchy_kind = kind.to_string();
        self.hierarchy_symbol = sym.clone();
        self.hierarchy_open = true;
        self.refresh_hierarchy();
    }

    fn refresh_hierarchy(&mut self) {
        self.hierarchy_items.clear();
        let sym = self.hierarchy_symbol.clone();
        if sym.is_empty() { return; }
        let mut files = Vec::new();
        Self::collect_tree_files(&self.tree, &mut files);
        if files.is_empty() {
            if let Some(p) = self.tabs.get(self.active_tab).and_then(|t| t.path.clone()) { files.push(p); }
        }
        for path in files.into_iter().take(120) {
            let Ok(text) = fs::read_to_string(&path) else { continue; };
            for (li, line) in text.lines().enumerate() {
                let matched = if self.hierarchy_kind == "type" {
                    if self.hierarchy_outgoing {
                        line.contains(&format!("impl ")) && line.contains(&format!(" for {sym}"))
                            || line.contains(&format!("extends {sym}")) || line.contains(&format!("implements {sym}"))
                    } else {
                        line.contains(&format!("struct {sym}")) || line.contains(&format!("trait {sym}"))
                            || line.contains(&format!("class {sym}")) || line.contains(&format!("interface {sym}"))
                            || line.contains(&format!("impl {sym}"))
                    }
                } else if self.hierarchy_outgoing {
                    line.contains(&format!("{sym}(")) || line.contains(&format!(".{sym}("))
                } else {
                    line.contains(&format!("{sym}(")) && !line.trim_start().starts_with("fn ") && !line.trim_start().starts_with("pub fn ")
                };
                if matched {
                    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    self.hierarchy_items.push((fname, path.clone(), li + 1, line.trim().chars().take(72).collect()));
                    if self.hierarchy_items.len() >= 40 { return; }
                }
            }
        }
    }

    fn draw_hierarchy_panel(&mut self, ui: &mut Ui, root: Rect) {
        if !self.hierarchy_open { return; }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.hierarchy_open = false; return; }
        let w = 520.0_f32.min(root.width() - 80.0);
        let h = 260.0_f32.min(root.height() - 140.0);
        let box_rect = Rect::from_center_size(root.center() + Vec2::new(40.0, -30.0), Vec2::new(w, h));
        let p = ui.painter().with_clip_rect(box_rect.expand(12.0));
        p.rect_filled(box_rect.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(4), Color32::from_black_alpha(120));
        p.rect_filled(box_rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(box_rect, CornerRadius::same(4), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let hdr = Rect::from_min_size(box_rect.min, Vec2::new(w, 28.0));
        p.rect_filled(hdr, CornerRadius::ZERO, BG());
        p.line_segment([hdr.left_bottom(), hdr.right_bottom()], Stroke::new(1.0, BORDER()));
        let title = if self.hierarchy_kind == "type" {
            format!("Type Hierarchy: {} ({})", self.hierarchy_symbol, self.hierarchy_items.len())
        } else {
            format!("Call Hierarchy: {} ({})", self.hierarchy_symbol, self.hierarchy_items.len())
        };
        p.text(hdr.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, title, bold(11.5), FG());
        let mode_lbl = if self.hierarchy_kind == "type" {
            if self.hierarchy_outgoing { "Subtypes" } else { "Supertypes" }
        } else if self.hierarchy_outgoing { "Outgoing" } else { "Incoming" };
        let toggle_r = Rect::from_min_size(Pos2::new(hdr.right() - 108.0, hdr.top() + 4.0), Vec2::new(76.0, 20.0));
        if Self::text_button(ui, toggle_r, mode_lbl, "hierarchy-toggle", false) {
            self.hierarchy_outgoing = !self.hierarchy_outgoing;
            self.refresh_hierarchy();
        }
        let close_r = Rect::from_center_size(Pos2::new(hdr.right() - 16.0, hdr.center().y), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, close_r, icons::CLOSE, "hierarchy-close", false, 11.5) {
            self.hierarchy_open = false;
            return;
        }
        let body = Rect::from_min_max(Pos2::new(box_rect.left() + 4.0, hdr.bottom() + 4.0), Pos2::new(box_rect.right() - 4.0, box_rect.bottom() - 4.0));
        let bp = ui.painter().with_clip_rect(body);
        if self.hierarchy_items.is_empty() {
            bp.text(body.left_top() + Vec2::new(10.0, 14.0), Align2::LEFT_CENTER, "No hierarchy results found.", font(11.5), FG_DIM());
        } else {
            let mut jump: Option<(PathBuf, usize)> = None;
            for (idx, (fname, path, line_no, preview)) in self.hierarchy_items.iter().take(10).enumerate() {
                let row = Rect::from_min_size(Pos2::new(body.left(), body.top() + idx as f32 * 22.0), Vec2::new(body.width(), 22.0));
                let r = Self::hover_response(ui, row, &format!("hier-row-{idx}"));
                if r.hovered() { bp.rect_filled(row, CornerRadius::same(2), HOVER()); }
                bp.text(Pos2::new(row.left() + 8.0, row.center().y), Align2::LEFT_CENTER, format!("{fname}:{line_no}"), mono(10.5), LINK());
                bp.text(Pos2::new(row.left() + 145.0, row.center().y), Align2::LEFT_CENTER, preview, mono(10.5), FG());
                if r.clicked() { jump = Some((path.clone(), *line_no)); }
            }
            if let Some((path, line_no)) = jump {
                self.open_file(path);
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.cursor_line = line_no.saturating_sub(1);
                    tab.cursor_col = 0;
                    self.editor_scroll_target = Some((tab.cursor_line as f32 * editor_line_height() - 80.0).max(0.0));
                }
                self.hierarchy_open = false;
            }
        }
    }

    fn draw_marker_navigation_widget(&mut self, ui: &mut Ui, root: Rect) {
        if !self.marker_nav_open { return; }
        let mut diagnostics = self.active_diagnostics();
        if diagnostics.is_empty() { self.marker_nav_open = false; return; }
        diagnostics.sort_by_key(|(line, col, _, _, _, _)| (*line, *col));
        let idx = self.marker_nav_index.min(diagnostics.len() - 1);
        let (line, col, _, _, message, severity) = diagnostics[idx].clone();
        let accent = match severity {
            1 => Color32::from_rgb(0xf1, 0x4c, 0x4c),
            2 => Color32::from_rgb(0xcc, 0xa7, 0x00),
            _ => Color32::from_rgb(0x37, 0x94, 0xff),
        };
        let header_bg = match severity {
            1 => Color32::from_rgb(0x2d, 0x1c, 0x1e),
            2 => Color32::from_rgb(0x2d, 0x28, 0x1a),
            _ => Color32::from_rgb(0x1a, 0x26, 0x33),
        };
        let left_offset = ACTIVITY_W + if self.sidebar_visible { self.sidebar_width } else { 0.0 };
        let right_offset = if self.chat_visible { self.chat_width } else { 0.0 };
        let ed_left = root.left() + left_offset;
        let ed_right = (root.right() - right_offset).max(ed_left + 320.0);
        let width = (ed_right - ed_left - 48.0).clamp(320.0, 680.0);
        let x = (ed_left + 24.0).min(root.right() - width - 12.0).max(root.left() + 12.0);
        let y = (self.editor_cursor_pos.map(|p| p.y + editor_line_height() + 4.0).unwrap_or(root.top() + 140.0))
            .clamp(root.top() + 60.0, root.bottom() - 120.0);
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, 94.0));
        let p = ui.painter().with_clip_rect(root);
        p.rect_filled(rect.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(4), Color32::from_black_alpha(110));
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 26.0));
        p.rect_filled(header, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, header_bg);
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, accent), StrokeKind::Inside);
        let icon = if severity == 1 { icons::ERROR } else if severity == 2 { icons::WARNING } else { icons::INFO };
        p.text(header.left_center() + Vec2::new(12.0, 0.0), Align2::CENTER_CENTER, icon.to_string(), font(12.5), accent);
        let filename = self.tabs.get(self.active_tab).map(|t| t.title.clone()).unwrap_or_default();
        p.text(header.left_center() + Vec2::new(26.0, 0.0), Align2::LEFT_CENTER, format!("{filename} ({}, {})", line + 1, col + 1), bold(11.5), FG());
        p.text(header.right_center() + Vec2::new(-84.0, 0.0), Align2::RIGHT_CENTER, format!("{} of {}", idx + 1, diagnostics.len()), font(10.5), FG_DIM());
        let prev_r = Rect::from_center_size(header.right_center() + Vec2::new(-58.0, 0.0), Vec2::splat(20.0));
        let next_r = Rect::from_center_size(header.right_center() + Vec2::new(-36.0, 0.0), Vec2::splat(20.0));
        let close_r = Rect::from_center_size(header.right_center() + Vec2::new(-14.0, 0.0), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, prev_r, icons::ARROW_UP, "marker-nav-prev", false, 11.5) {
            self.go_to_problem_marker(false);
        }
        if Self::draw_icon_button_sized(ui, next_r, icons::ARROW_DOWN, "marker-nav-next", false, 11.5) {
            self.go_to_problem_marker(true);
        }
        if Self::draw_icon_button_sized(ui, close_r, icons::CLOSE, "marker-nav-close", false, 11.5) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.marker_nav_open = false;
        }
        let body = Rect::from_min_max(Pos2::new(rect.left() + 14.0, header.bottom() + 8.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 24.0));
        let galley = ui.fonts_mut(|f| f.layout(message, font(11.5), FG(), body.width().max(120.0)));
        p.with_clip_rect(body).galley(body.left_top(), galley, FG());
        let qf_rect = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.bottom() - 22.0), Vec2::new(82.0, 18.0));
        let qf_resp = Self::hover_response(ui, qf_rect, "marker-nav-quickfix");
        p.text(qf_rect.left_center(), Align2::LEFT_CENTER, "Quick Fix...", font(11.0), LINK());
        if qf_resp.hovered() {
            p.line_segment([Pos2::new(qf_rect.left(), qf_rect.bottom() - 2.0), Pos2::new(qf_rect.left() + 62.0, qf_rect.bottom() - 2.0)], Stroke::new(1.0, LINK()));
        }
        if qf_resp.clicked() {
            self.marker_nav_open = false;
            self.code_action_open = true;
        }
    }

    fn find_references(&mut self) {
        let Some((content, path, line, col)) = self.tabs.get(self.active_tab).map(|tab| (tab.content.clone(), tab.path.clone(), tab.cursor_line, tab.cursor_col)) else { return; };
        let word = word_at(&content, line, col);
        if word.is_empty() { return; }
        self.reference_query = word.clone();
        self.peek_references = None;
        self.peek_references_pending = true;
        if let Some(path) = path.clone() {
            if self.request_extension_references(&path, line, col) { return; }
        }
        if path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
            if let (Some(lsp_path), Some(lsp)) = (path.clone(), self.lsp.as_mut()) {
                if let Some(id) = lsp.references(&lsp_path, line, col) {
                    self.lsp_references_request = Some(id);
                    return;
                }
            }
        }
        if self.peek_references_pending {
            self.peek_references_pending = false;
            let mut results = Vec::new();
            for file in self.workspace_files() {
                if results.len() >= 100 { break; }
                let text = if path.as_ref() == Some(&file) { content.clone() } else { fs::read_to_string(&file).unwrap_or_default() };
                for (line_index, line_text) in text.lines().enumerate() {
                    if line_text.split(|ch: char| !ch.is_alphanumeric() && ch != '_').any(|part| part == word) {
                        results.push((file.clone(), line_index + 1, line_text.to_string()));
                    }
                }
            }
            self.peek_references = Some((word, results));
        }
    }

    fn peek_definition_at_cursor(&mut self) {
        let Some((word, current_path)) = self.tabs.get(self.active_tab).and_then(|tab| {
            let word = word_at(&tab.content, tab.cursor_line, tab.cursor_col);
            if word.is_empty() { None } else { Some((word, tab.path.clone())) }
        }) else { return; };
        let mut candidates = Vec::new();
        if let Some(path) = current_path { candidates.push(path); }
        for path in self.workspace_files() {
            if !candidates.contains(&path) { candidates.push(path); }
        }
        let patterns = [format!("fn {word}"), format!("struct {word}"), format!("enum {word}"), format!("trait {word}"), format!("const {word}"), format!("static {word}"), format!("let {word}")];
        for path in candidates {
            let Ok(content) = fs::read_to_string(&path) else { continue; };
            for (line_index, line) in content.lines().enumerate() {
                if patterns.iter().any(|pattern| line.contains(pattern)) {
                    let start = line_index.saturating_sub(4);
                    let preview = content.lines().skip(start).take(11).map(str::to_string).collect();
                    self.peek_definition = Some((path, line_index, preview));
                    return;
                }
            }
        }
    }

    fn draw_peek_definition(&mut self, ui: &mut Ui, root: Rect) {
        let Some((path, target_line, preview)) = self.peek_definition.clone() else { return; };
        let width = 650.0_f32.min(root.width() - 180.0);
        let height = 265.0;
        let rect = Rect::from_min_size(Pos2::new(root.center().x - width * 0.5, root.top() + 105.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), Color32::from_rgb(0x1e, 0x1f, 0x20));
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let relative = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().to_string();
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 29.0));
        let header_response = Self::hover_response(ui, header, "peek-header");
        p.text(header.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, format!("{}:{}", relative, target_line + 1), font(11.5), LINK());
        let close = Rect::from_center_size(header.right_center() + Vec2::new(-17.0, 0.0), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, close, icons::CLOSE, "peek-close", false, 11.0) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.peek_definition = None;
            return;
        }
        if header_response.clicked() {
            self.open_file(path.clone());
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.cursor_line = target_line;
                tab.cursor_col = 0;
            }
            self.editor_scroll_target = Some((target_line as f32 * editor_line_height() - 95.0).max(0.0));
            self.peek_definition = None;
            return;
        }
        let first_line = target_line.saturating_sub(4);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        for (index, line) in preview.iter().enumerate() {
            let source_line = first_line + index;
            let y = rect.top() + 44.0 + index as f32 * 19.0;
            if source_line == target_line {
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 4.0, y - 9.0), Vec2::new(rect.width() - 8.0, 19.0)), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x39, 0x94, 0xbc, 30));
            }
            p.text(Pos2::new(rect.left() + 43.0, y), Align2::RIGHT_CENTER, (source_line + 1).to_string(), mono(10.5), FG_DIM());
            let clipped: String = line.chars().take(92).collect();
            let job = highlight_job(&clipped, ext);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(Pos2::new(rect.left() + 58.0, y - galley.size().y * 0.5), galley, EDITOR_FG());
        }
    }

    fn draw_peek_references(&mut self, ui: &mut Ui, root: Rect) {
        let Some((word, results)) = self.peek_references.clone() else { return; };
        let width = 650.0_f32.min(root.width() - 180.0);
        let row_count = results.len().min(9).max(1) as f32;
        let height = 44.0 + row_count * 21.0 + 10.0;
        let anchor_y = self.editor_cursor_pos.map(|pos| pos.y + 22.0).unwrap_or(root.top() + 105.0);
        let top_y = anchor_y.min(root.bottom() - height - 10.0).max(root.top() + 40.0);
        let rect = Rect::from_min_size(Pos2::new(root.center().x - width * 0.5, top_y), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), Color32::from_rgb(0x1e, 0x1f, 0x20));
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 29.0));
        let title = if results.is_empty() { format!("No references found for '{word}'") } else { format!("{} references to '{word}'", results.len()) };
        p.text(header.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, title, font(11.5), if results.is_empty() { FG() } else { LINK() });
        let close = Rect::from_center_size(header.right_center() + Vec2::new(-17.0, 0.0), Vec2::splat(20.0));
        if Self::draw_icon_button_sized(ui, close, icons::CLOSE, "peek-refs-close", false, 11.0) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.peek_references = None;
            return;
        }
        if ui.input(|i| i.pointer.any_click()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) { self.peek_references = None; return; }
            }
        }
        let mut jump: Option<(PathBuf, usize)> = None;
        for (index, (path, line_no, line)) in results.iter().take(9).enumerate() {
            let y = rect.top() + 40.0 + index as f32 * 21.0;
            let row = Rect::from_min_size(Pos2::new(rect.left() + 4.0, y - 9.5), Vec2::new(rect.width() - 8.0, 20.0));
            let response = Self::hover_response(ui, row, &format!("peek-ref-{index}"));
            Self::paint_hover(ui, &response, row, 3, 0x14);
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            let (icon, color) = file_icon(&name);
            p.text(Pos2::new(rect.left() + 20.0, y), Align2::CENTER_CENTER, icon.to_string(), seti_font(12.0), color);
            p.text(Pos2::new(rect.left() + 34.0, y), Align2::LEFT_CENTER, format!("{name}:{line_no}"), mono(10.5), LINK());
            p.text(Pos2::new(rect.left() + 165.0, y), Align2::LEFT_CENTER, line.trim().chars().take(60).collect::<String>(), mono(11.0), EDITOR_FG());
            if response.clicked() { jump = Some((path.clone(), *line_no)); }
        }
        if let Some((path, line_no)) = jump {
            self.open_file(path);
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.cursor_line = line_no.saturating_sub(1);
                tab.cursor_col = 0;
            }
            self.editor_scroll_target = Some((line_no.saturating_sub(1) as f32 * editor_line_height() - 95.0).max(0.0));
            self.peek_references = None;
        }
    }

    fn fallback_go_to_definition(&mut self) {
        let Some((word, current_path)) = self.tabs.get(self.active_tab).and_then(|tab| {
            let word = word_at(&tab.content, tab.cursor_line, tab.cursor_col);
            if word.is_empty() { None } else { Some((word, tab.path.clone())) }
        }) else { return; };
        let mut candidates = Vec::new();
        if let Some(path) = current_path { candidates.push(path); }
        for path in self.workspace_files() {
            if !candidates.contains(&path) { candidates.push(path); }
        }
        let patterns = [format!("fn {word}"), format!("struct {word}"), format!("enum {word}"), format!("trait {word}"), format!("const {word}"), format!("static {word}"), format!("let {word}")];
        for path in candidates {
            let Ok(content) = fs::read_to_string(&path) else { continue; };
            for (line_index, line) in content.lines().enumerate() {
                if patterns.iter().any(|pattern| line.contains(pattern)) {
                    let col = line.find(&word).unwrap_or(0);
                    self.open_file(path);
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        tab.cursor_line = line_index;
                        tab.cursor_col = col;
                    }
                    self.editor_scroll_target = Some((line_index as f32 * editor_line_height() - 95.0).max(0.0));
                    return;
                }
            }
        }
    }

    fn workspace_files(&self) -> Vec<PathBuf> {
        let mut out=Vec::new();
        Self::collect_tree_files(&self.tree,&mut out);
        out
    }

    fn draw_ctrl_tab_switcher(&mut self, ui: &mut Ui, root: Rect) {
        if !self.ctrl_tab_switcher || self.tabs.len() < 2 { return; }
        let p = ui.painter().clone();
        let order: Vec<usize> = if self.tab_mru.iter().filter(|index| **index < self.tabs.len()).count() >= 2 {
            self.tab_mru.iter().copied().filter(|index| *index < self.tabs.len()).collect()
        } else {
            (0..self.tabs.len()).collect()
        };
        let rows = order.len().min(12);
        let width = 380.0;
        let height = rows as f32 * 24.0 + 10.0;
        let popup = Rect::from_center_size(root.center(), Vec2::new(width, height));
        p.rect_filled(popup, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(popup, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        for (position, tab_index) in order.iter().take(12).enumerate() {
            let Some(tab) = self.tabs.get(*tab_index) else { continue; };
            let row = Rect::from_min_size(Pos2::new(popup.left() + 4.0, popup.top() + 5.0 + position as f32 * 24.0), Vec2::new(width - 8.0, 24.0));
            if position == self.ctrl_tab_selected {
                p.rect_filled(row, CornerRadius::same(3), BUTTON());
            }
            let (icon, icon_color, icon_font) = if tab.welcome { (icons::VSCODE, FG_DIM(), font(13.0)) } else { let (i, c) = file_icon(&tab.title); (i, c, seti_font(15.0)) };
            p.text(row.left_center() + Vec2::new(14.0, 0.0), Align2::CENTER_CENTER, icon.to_string(), icon_font, icon_color);
            p.text(row.left_center() + Vec2::new(30.0, 0.0), Align2::LEFT_CENTER, tab.title.clone(), font(11.5), FG());
            if let Some(path) = &tab.path {
                let dir = path.parent().and_then(|parent| parent.strip_prefix(&self.workspace).ok()).map(|parent| parent.to_string_lossy().to_string()).unwrap_or_default();
                if !dir.is_empty() { p.text(row.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, dir, font(10.0), FG_DIM()); }
            }
        }
    }

}

fn hex_color_spans(line: &str) -> Vec<(usize, usize, Color32)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    for index in 0..chars.len() {
        if chars[index] != '#' { continue; }
        let length = chars.iter().skip(index + 1).take_while(|ch| ch.is_ascii_hexdigit()).take(9).count();
        if !matches!(length, 3 | 4 | 6 | 8) { continue; }
        let hex: String = chars[index + 1..index + 1 + length].iter().collect();
        let (r, g, b, a) = match length {
            3 | 4 => {
                let value = u32::from_str_radix(&hex[..3], 16).unwrap_or(0);
                let r = (((value >> 8) & 0xf) * 17) as u8;
                let g = (((value >> 4) & 0xf) * 17) as u8;
                let b = ((value & 0xf) * 17) as u8;
                let a = if length == 4 { (u32::from_str_radix(&hex[3..4], 16).unwrap_or(15) * 17) as u8 } else { 255 };
                (r, g, b, a)
            }
            _ => {
                let value = u32::from_str_radix(&hex[..6], 16).unwrap_or(0);
                let a = if length == 8 { u32::from_str_radix(&hex[6..8], 16).unwrap_or(255) as u8 } else { 255 };
                (((value >> 16) & 0xff) as u8, ((value >> 8) & 0xff) as u8, (value & 0xff) as u8, a)
            }
        };
        out.push((index, length + 1, Color32::from_rgba_unmultiplied(r, g, b, a)));
    }
    let lower = line.to_lowercase();
    for function in ["rgba(", "rgb("] {
        let mut search = 0usize;
        while let Some(relative) = lower.get(search..).and_then(|rest| rest.find(function)) {
            let byte_start = search + relative;
            let start = line[..byte_start].chars().count();
            let content_start = byte_start + function.len();
            let Some(relative_end) = lower.get(content_start..).and_then(|rest| rest.find(')')) else { break; };
            let byte_end = content_start + relative_end;
            let inner = &line[content_start..byte_end];
            let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
            if parts.len() >= 3 {
                let component = |part: &str| -> Option<u8> {
                    if let Some(percent) = part.strip_suffix('%') {
                        percent.parse::<f32>().ok().map(|value| (value.clamp(0.0, 100.0) * 2.55).round() as u8)
                    } else {
                        part.parse::<f32>().ok().map(|value| value.clamp(0.0, 255.0).round() as u8)
                    }
                };
                if let (Some(r), Some(g), Some(b)) = (component(parts[0]), component(parts[1]), component(parts[2])) {
                    let a = parts.get(3).and_then(|part| part.parse::<f32>().ok()).map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8).unwrap_or(255);
                    let length = line[byte_start..=byte_end].chars().count();
                    out.push((start, length, Color32::from_rgba_unmultiplied(r, g, b, a)));
                }
            }
            search = byte_end + 1;
        }
    }
    out.sort_by_key(|(start, _, _)| *start);
    out
}

fn url_spans(line: &str) -> Vec<(usize, usize, String)> {
    let mut spans = Vec::new();
    let mut search_from = 0usize;
    for token in line.split_whitespace() {
        let Some(relative) = line.get(search_from..).and_then(|rest| rest.find(token)) else { continue; };
        let byte_start = search_from + relative;
        search_from = byte_start + token.len();
        let trimmed = token.trim_end_matches([')', ']', '}', ',', ';', '.', '"', '\'']);
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let start = line[..byte_start].chars().count();
            spans.push((start, start + trimmed.chars().count(), trimmed.to_string()));
        }
    }
    spans
}

fn aligned_diff_rows(text: &str) -> Vec<(Option<usize>, String, Option<usize>, String, char)> {
    let mut rows = Vec::new();
    let mut old_line = 0usize;
    let mut new_line = 0usize;
    let mut pending_old: Vec<(usize, String)> = Vec::new();
    let mut pending_new: Vec<(usize, String)> = Vec::new();
    let mut flush = |rows: &mut Vec<(Option<usize>, String, Option<usize>, String, char)>, pending_old: &mut Vec<(usize, String)>, pending_new: &mut Vec<(usize, String)>| {
        let count = pending_old.len().max(pending_new.len());
        for index in 0..count {
            let old = pending_old.get(index).cloned();
            let new = pending_new.get(index).cloned();
            let kind = if old.is_some() && new.is_some() { '~' } else if old.is_some() { '-' } else { '+' };
            rows.push((old.as_ref().map(|(line, _)| *line), old.as_ref().map(|(_, text)| text.clone()).unwrap_or_default(), new.as_ref().map(|(line, _)| *line), new.as_ref().map(|(_, text)| text.clone()).unwrap_or_default(), kind));
        }
        pending_old.clear();
        pending_new.clear();
    };
    for line in text.lines() {
        if line.starts_with("@@") {
            flush(&mut rows, &mut pending_old, &mut pending_new);
            let mut parts = line.split_whitespace();
            let old_spec = parts.nth(1).unwrap_or("-0");
            let new_spec = parts.next().unwrap_or("+0");
            old_line = old_spec.trim_start_matches('-').split(',').next().and_then(|value| value.parse().ok()).unwrap_or(0);
            new_line = new_spec.trim_start_matches('+').split(',').next().and_then(|value| value.parse().ok()).unwrap_or(0);
        } else if line.starts_with("diff ") || line.starts_with("index ") || line.starts_with("---") || line.starts_with("+++") {
            continue;
        } else if let Some(text_line) = line.strip_prefix('-') {
            pending_old.push((old_line, text_line.to_string()));
            old_line += 1;
        } else if let Some(text_line) = line.strip_prefix('+') {
            pending_new.push((new_line, text_line.to_string()));
            new_line += 1;
        } else if !line.trim().is_empty() {
            flush(&mut rows, &mut pending_old, &mut pending_new);
            let text_line = line.strip_prefix(' ').unwrap_or(line);
            rows.push((Some(old_line), text_line.to_string(), Some(new_line), text_line.to_string(), ' '));
            old_line += 1;
            new_line += 1;
        }
    }
    flush(&mut rows, &mut pending_old, &mut pending_new);
    rows
}

fn markdown_inline_segments(text: &str) -> Vec<(String, bool, bool, bool, Option<String>, bool)> {
    let mut segments = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut consumed = false;
        if let Some(after_open) = rest.strip_prefix('[') {
            if let Some(close) = after_open.find("](") {
                let label = &after_open[..close];
                let tail = &after_open[close + 2..];
                if let Some(url_end) = tail.find(')') {
                    let url = &tail[..url_end];
                    if !label.is_empty() && (url.starts_with("http://") || url.starts_with("https://")) {
                        segments.push((label.to_string(), false, false, false, Some(url.to_string()), false));
                        rest = &tail[url_end + 1..];
                        consumed = true;
                    }
                }
            }
        }
        if !consumed {
            for marker in ["**", "`", "*", "~~"] {
                if let Some(after_open) = rest.strip_prefix(marker) {
                    if let Some(end) = after_open.find(marker) {
                        if end > 0 {
                            let content = &after_open[..end];
                            segments.push((content.to_string(), marker == "**", marker == "*", marker == "`", None, marker == "~~"));
                            rest = &after_open[end + marker.len()..];
                            consumed = true;
                            break;
                        }
                    }
                }
            }
        }
        if consumed { continue; }
        if matches!(rest.chars().next(), Some('*' | '`' | '[' | '~')) {
            let ch_len = rest.chars().next().unwrap().len_utf8();
            segments.push((rest[..ch_len].to_string(), false, false, false, None, false));
            rest = &rest[ch_len..];
            continue;
        }
        let next_special = rest.char_indices().find(|(_, ch)| matches!(ch, '*' | '`' | '[' | '~')).map(|(index, _)| index).unwrap_or(rest.len());
        let end = if next_special == 0 { rest.len() } else { next_special };
        if end == 0 { break; }
        segments.push((rest[..end].to_string(), false, false, false, None, false));
        rest = &rest[end..];
    }
    segments
}

fn markdown_plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '[' => {
                let mut label = String::new();
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == ']' { closed = true; break; }
                    label.push(c);
                }
                if closed {
                    if chars.peek() == Some(&'(') {
                        let mut depth = 0;
                        for c in chars.by_ref() {
                            if c == '(' { depth += 1; }
                            if c == ')' {
                                depth -= 1;
                                if depth == 0 { break; }
                            }
                        }
                    }
                    out.push_str(&label);
                } else {
                    out.push('[');
                    out.push_str(&label);
                }
            }
            '*' | '_' | '`' => {}
            '\\' => { if let Some(c) = chars.next() { out.push(c); } }
            _ => out.push(ch),
        }
    }
    out
}

fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && current.len() + word.len() + 1 > width {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() { current.push(' '); }
        current.push_str(word);
    }
    if !current.is_empty() { lines.push(current); }
    if lines.is_empty() { lines.push(String::new()); }
    lines
}

fn shlex_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn fallback_symbol_at(content: &str, cursor_line: usize) -> Option<String> {
    let mut result = None;
    for (line, text) in content.lines().enumerate().take(cursor_line + 1) {
        let trimmed = text.trim_start();
        let name = ["fn ", "pub fn ", "def ", "class ", "function ", "export function ", "struct ", "pub struct ", "enum ", "pub enum ", "trait ", "pub trait ", "impl "]
            .iter().find_map(|prefix| trimmed.strip_prefix(prefix))
            .map(|name| name.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect::<String>());
        if let Some(name) = name.filter(|name| !name.is_empty()) { result = Some((line, name)); }
    }
    result.map(|(_, name)| name)
}

fn first_heading(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') { return trimmed.trim_start_matches('#').trim().to_string(); }
        if !trimmed.is_empty() { return trimmed.chars().take(40).collect(); }
    }
    "Untitled".into()
}

impl eframe::App for VSCodeClone {
    fn on_exit(&mut self) {
        self.save_workspace_state();
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if std::env::var_os("RUST_CODE_FONT_METRICS").is_some() && self.frame_counter == 2 {
            root_ui.ctx().fonts_mut(|f| {
                let id = editor_mono();
                eprintln!("font-metrics size={} m_width={} x_height-ish={}", id.size, f.glyph_width(&id, 'm'), f.glyph_width(&id, 'x'));
            });
        }
        self.frame_counter += 1;
        if std::env::var_os("RUST_CODE_FPS_LOG").is_some() && self.frame_counter % 60 == 0 { eprintln!("frame {}", self.frame_counter); }
        if self.zen_fullscreen_request {
            self.zen_fullscreen_request = false;
            let target = self.zen_mode;
            if root_ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false)) != target {
                root_ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(target));
            }
        }
        if self.extension_results.is_empty() && self.extension_search_rx.is_none() && self.extension_search_query != "@popular" {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || { let _ = tx.send(marketplace_search("")); });
            self.extension_search_rx = Some(rx);
            self.extension_search_query = "@popular".into();
        }
        {
            let workspace_name = self.workspace.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            let (tab_name, dirty) = self.tabs.get(self.active_tab).map(|tab| (tab.title.clone(), tab.content != tab.saved)).unwrap_or_default();
            let title = if tab_name.is_empty() {
                format!("{workspace_name} - Visual Studio Code")
            } else {
                format!("{}{} - {} - Visual Studio Code", if dirty { "\u{25cf} " } else { "" }, tab_name, workspace_name)
            };
            root_ui.ctx().send_viewport_cmd(ViewportCommand::Title(title));
        }
        let mut filesystem_changed = false;
        let mut changed_paths: Vec<PathBuf> = Vec::new();
        while let Ok(event) = self.fs_watch_rx.try_recv() {
            if let Ok(event) = event {
                if matches!(event.kind,notify::EventKind::Access(_)) {continue;}
                for path in &event.paths {
                    let relative = path.strip_prefix(&self.workspace).unwrap_or(path);
                    if !relative.components().any(|component| matches!(component.as_os_str().to_str(), Some(".git" | "target" | "node_modules"))) {
                        filesystem_changed = true;
                        if !changed_paths.contains(path) { changed_paths.push(path.clone()); }
                    }
                }
            }
        }
        for path in changed_paths {
            for tab in self.tabs.iter_mut().chain(self.right_tabs.iter_mut()) {
                if tab.path.as_ref()==Some(&path) {
                    if let Ok(modified)=fs::metadata(&path).and_then(|metadata| metadata.modified()) {
                        tab.refresh_if_clean(modified);
                    }
                }
            }
        }
        if filesystem_changed { self.search.invalidate(); self.refresh_files(); self.git_status_dirty = true; }
        if self.workspace_trusted && self.custom_setting("git.autofetch", false) && self.last_git_fetch.map_or(true, |time| time.elapsed() > std::time::Duration::from_secs(300)) {
            self.last_git_fetch = Some(std::time::Instant::now());
            let workspace = self.workspace.clone();
            std::thread::spawn(move || {
                let _ = crate::quiet_command("git").args(["fetch", "--all", "--prune"]).current_dir(workspace).output();
            });
        }
        let ctx = root_ui.ctx().clone();
        let ctx = &ctx;
        ctx.set_zoom_factor(1.0 + self.zoom_level as f32 * 0.1);
        if self.editor_fonts_installed_for.as_deref() != Some(self.editor_font_family.as_str()) {
            if let Some(family) = select_editor_font_family(&self.editor_font_family) {
                install_editor_font_family(ctx, &family);
            }
            self.editor_fonts_installed_for = Some(self.editor_font_family.clone());
        }
        if let Some(path) = self.pending_workspace.take() {
            self.save_workspace_state();
            *self = VSCodeClone::new(path);
        }
        let focus_right = self.editor_split && self.focused_editor_group == 1;
        if focus_right { self.swap_editor_groups(); }
        self.record_editor_frame(false);
        let typing=ctx.input(|i| i.events.iter().any(|e|matches!(e,egui::Event::Text(_) | egui::Event::Key {key:Key::Backspace | Key::Delete,pressed:true,..})));
        self.poll_chat(ctx);
        if self.layout_picker.is_some() {
            self.layout_keys(ctx);
        } else {
            if !self.command_palette && !self.trust_dialog_open && self.confirm_close.is_none() && self.tab_menu.is_none() && self.editor_context_menu.is_none() && self.breadcrumb_file_menu.is_none() && !self.search_keys(ctx) && !self.chat_keys(ctx) && !self.find_keys(ctx) && !self.explorer_keys(ctx) {self.handle_keys(ctx);}
        }
        self.poll_terminal();
        self.poll_lsp();
        self.poll_debug();
        self.poll_dap();
        for event in self.extension_host.poll() {
            let kind = event.value.get("type").and_then(serde_json::Value::as_str).unwrap_or("");
            match kind {
                "message" => {
                    let message = event.value.get("message").and_then(serde_json::Value::as_str).unwrap_or("Extension message").to_string();
                    let items = event.value.get("items").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64);
                    if let Some(id) = id.filter(|_| !items.is_empty()) {
                        self.extension_notifications.push((event.extension.clone(), id, message, items, std::time::Instant::now()));
                    } else {
                        self.notify(message);
                    }
                }
                "webviewHtml" => {
                    let view_type = event.value.get("viewType").and_then(serde_json::Value::as_str).unwrap_or("webview").to_string();
                    let title = event.value.get("title").and_then(serde_json::Value::as_str).unwrap_or("Webview").to_string();
                    let html = event.value.get("html").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                    if let Some(idx) = self.tabs.iter().position(|t| t.webview_html.as_ref().is_some_and(|(e, vt, _)| e == &event.extension && vt == &view_type)) {
                        self.tabs[idx].title = title;
                        self.tabs[idx].webview_html = Some((event.extension.clone(), view_type, html));
                        self.active_tab = idx;
                    } else {
                        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
                        tab.title = title;
                        tab.read_only = true;
                        tab.webview_html = Some((event.extension.clone(), view_type, html));
                        self.tabs.push(tab);
                        self.active_tab = self.tabs.len() - 1;
                    }
                }
                "outputLog" => {
                    let channel = event.value.get("channel").and_then(serde_json::Value::as_str).unwrap_or("Extension");
                    let text = event.value.get("text").and_then(serde_json::Value::as_str).unwrap_or("").trim_end();
                    if !text.is_empty() {
                        self.output_log.push(format!("[{channel}] {text}"));
                    }
                }
                "progressStart" => {
                    if let Some(id) = event.value.get("id").and_then(serde_json::Value::as_u64) {
                        let title = event.value.get("title").and_then(serde_json::Value::as_str).unwrap_or("Extension progress").to_string();
                        self.extension_progress.insert(id, (event.extension.clone(), title, String::new()));
                    }
                }
                "progressReport" => {
                    if let Some(id) = event.value.get("id").and_then(serde_json::Value::as_u64) {
                        if let Some((_, _, message)) = self.extension_progress.get_mut(&id) {
                            *message = event.value.get("message").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                        }
                    }
                }
                "progressEnd" => {
                    if let Some(id) = event.value.get("id").and_then(serde_json::Value::as_u64) {
                        self.extension_progress.remove(&id);
                    }
                }
                "output" => {
                    let name = event.value.get("name").and_then(serde_json::Value::as_str).unwrap_or("Extension");
                    let message = event.value.get("message").and_then(serde_json::Value::as_str).unwrap_or_default();
                    self.output_log.push(format!("[{name}] {message}"));
                }
                "outputChannelShow" => {
                    self.panel_visible = true;
                    self.bottom_tab = 1;
                }
                "terminal" => {
                    self.panel_visible = true;
                    self.bottom_tab = 3;
                    self.create_terminal();
                }
                "terminalText" => {
                    let message = event.value.get("message").and_then(serde_json::Value::as_str).unwrap_or_default();
                    self.terminal_write_bytes(message.as_bytes());
                    self.terminal_write_bytes(b"\n");
                }
                "clipboardWrite" => {
                    let text = event.value.get("text").and_then(serde_json::Value::as_str).unwrap_or_default();
                    if let Ok(mut clipboard) = arboard::Clipboard::new() { let _ = clipboard.set_text(text); }
                }
                "clipboardRead" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let text = arboard::Clipboard::new().ok().and_then(|mut clipboard| clipboard.get_text().ok()).unwrap_or_default();
                    self.extension_host.send_to(&event.extension, &serde_json::json!({"type":"clipboardResult","id":id,"text":text}));
                }
                "registerCompletionProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_completion_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterCompletionProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_completion_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "statusBarItem" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let key = format!("{}:{id}", event.extension);
                    let text = event.value.get("text").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    let tooltip = event.value.get("tooltip").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    let command = event.value.get("command").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    let visible = event.value.get("visible").and_then(serde_json::Value::as_bool).unwrap_or(false);
                    self.extension_status_items.insert(key, (text, tooltip, visible, command));
                }
                "statusBarItemDisposed" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_status_items.remove(&format!("{}:{id}", event.extension));
                }
                "diagnosticsSet" => {
                    let file = event.value.get("file").and_then(serde_json::Value::as_str).unwrap_or_default();
                    if !file.is_empty() {
                        let path = PathBuf::from(file);
                        let mut diagnostics = Vec::new();
                        for diagnostic in event.value.get("diagnostics").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let range = diagnostic.get("range").cloned().unwrap_or_default();
                            let start = range.get("start").cloned().unwrap_or_default();
                            let end = range.get("end").cloned().unwrap_or_default();
                            let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                            let col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                            let end_line = end.get("line").and_then(serde_json::Value::as_u64).unwrap_or(line as u64) as usize;
                            let end_col = end.get("character").and_then(serde_json::Value::as_u64).unwrap_or(col as u64 + 1) as usize;
                            let message = diagnostic.get("message").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                            let severity = match diagnostic.get("severity").and_then(serde_json::Value::as_u64).unwrap_or(0) { 0 => 1, 1 => 2, 2 => 3, _ => 4 };
                            diagnostics.push((line, col, end_line, end_col, message, severity));
                        }
                        if diagnostics.is_empty() { self.extension_diagnostics.remove(&path); } else { self.extension_diagnostics.insert(path, diagnostics); }
                    }
                }
                "diagnosticsClear" => self.extension_diagnostics.clear(),
                "registerTreeProvider" => {
                    let view_id = event.value.get("viewId").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    if !view_id.is_empty() {
                        self.extension_tree_providers.insert((event.extension.clone(), view_id.clone()));
                        self.request_extension_tree_children(&event.extension, &view_id, 0);
                    }
                }
                "unregisterTreeProvider" => {
                    let view_id = event.value.get("viewId").and_then(serde_json::Value::as_str).unwrap_or_default();
                    self.extension_tree_providers.remove(&(event.extension.clone(), view_id.to_string()));
                }
                "treeDataChanged" => {
                    let view_id = event.value.get("viewId").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    let keys: Vec<_> = self.extension_tree_nodes.keys().filter(|(extension, view, _)| extension == &event.extension && view == &view_id).cloned().collect();
                    for key in keys { self.extension_tree_nodes.remove(&key); }
                    let child_keys: Vec<_> = self.extension_tree_children.keys().filter(|(extension, view, _)| extension == &event.extension && view == &view_id).cloned().collect();
                    for key in child_keys { self.extension_tree_children.remove(&key); }
                    if !view_id.is_empty() { self.request_extension_tree_children(&event.extension, &view_id, 0); }
                }
                "treeChildrenResult" => {
                    let request_id = event.value.get("requestId").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    if let Some((extension, view_id, parent)) = self.extension_tree_pending.remove(&request_id) {
                        let mut child_ids = Vec::new();
                        for item in event.value.get("items").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let id = item.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                            if id == 0 { continue; }
                            let node = ExtensionTreeNode {
                                parent,
                                label: item.get("label").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
                                description: item.get("description").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
                                collapsible: item.get("collapsibleState").and_then(serde_json::Value::as_u64).unwrap_or(0),
                                command: item.get("command").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
                                icon: item.get("icon").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
                            };
                            let collapsed_by_default = node.collapsible == 1;
                            self.extension_tree_nodes.insert((extension.clone(), view_id.clone(), id), node);
                            if collapsed_by_default { self.extension_tree_collapsed_nodes.insert((extension.clone(), view_id.clone(), id)); }
                            child_ids.push(id);
                        }
                        self.extension_tree_children.insert((extension, view_id, parent), child_ids);
                    }
                }
                "registerCodeActionProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_code_action_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterCodeActionProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_code_action_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "codeActionResult" => {
                    if Some(event.value.get("requestId").and_then(serde_json::Value::as_u64).unwrap_or(0)) == self.extension_code_action_request {
                        self.extension_code_action_request = None;
                        for action in event.value.get("actions").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let title = action.get("title").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                            if title.is_empty() || self.lsp_code_actions.iter().any(|(existing, _)| existing == &title) { continue; }
                            let entries = action.get("entries").cloned().unwrap_or(serde_json::Value::Null);
                            let command = action.get("command").and_then(|command| command.get("command")).and_then(serde_json::Value::as_str).unwrap_or_default();
                            self.lsp_code_actions.push((title, serde_json::json!({"editEntries":entries,"extensionCommand":command})));
                        }
                    }
                }
                "registerRenameProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_rename_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterRenameProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_rename_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "renameResult" => {
                    if Some(event.value.get("requestId").and_then(serde_json::Value::as_u64).unwrap_or(0)) == self.extension_rename_request {
                        self.extension_rename_request = None;
                        self.apply_extension_workspace_edit(&event.value);
                    }
                }
                "registerReferenceProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_reference_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterReferenceProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_reference_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "referencesResult" => {
                    if Some(event.value.get("requestId").and_then(serde_json::Value::as_u64).unwrap_or(0)) == self.extension_reference_request {
                        self.extension_reference_request = None;
                        let mut results = Vec::new();
                        for location in event.value.get("locations").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let file = location.get("file").and_then(serde_json::Value::as_str).unwrap_or_default();
                            let path = PathBuf::from(file);
                            let range = location.get("range").cloned().unwrap_or_default();
                            let start = range.get("start").cloned().unwrap_or_default();
                            let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                            let preview = fs::read_to_string(&path).ok().and_then(|text| text.lines().nth(line).map(str::to_string)).unwrap_or_default();
                            results.push((path, line + 1, preview));
                        }
                        self.peek_references_pending=false;
                        self.peek_references = Some((self.reference_query.clone(), results));
                    }
                }
                "registerDefinitionProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_definition_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterDefinitionProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_definition_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "definitionResult" => {
                    if Some(event.value.get("requestId").and_then(serde_json::Value::as_u64).unwrap_or(0)) == self.extension_definition_request {
                        self.extension_definition_request = None;
                        if let Some(location) = event.value.get("locations").and_then(serde_json::Value::as_array).and_then(|items| items.first()) {
                            let file = location.get("file").and_then(serde_json::Value::as_str).unwrap_or_default();
                            let path = PathBuf::from(file);
                            if path.is_file() {
                                let range = location.get("selectionRange").or_else(|| location.get("range")).cloned().unwrap_or_default();
                                let start = range.get("start").cloned().unwrap_or_default();
                                let line = start.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                                let col = start.get("character").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                                self.open_file(path);
                                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                                    tab.cursor_line = line;
                                    tab.cursor_col = col;
                                }
                                self.editor_scroll_target = Some((line as f32 * editor_line_height() - 95.0).max(0.0));
                            } else { self.fallback_go_to_definition(); }
                        } else { self.fallback_go_to_definition(); }
                    }
                }
                "registerDocumentSymbolProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_document_symbol_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterDocumentSymbolProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_document_symbol_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "documentSymbolResult" => {
                    if let Some((request_id, path)) = self.extension_document_symbol_request.clone() {
                        if event.value.get("requestId").and_then(serde_json::Value::as_u64) == Some(request_id) {
                            let mut symbols = Vec::new();
                            if let Some(result) = event.value.get("symbols").and_then(serde_json::Value::as_array) {
                                flatten_document_symbols(result, 0, &mut symbols);
                            }
                            if !symbols.is_empty() {
                                symbols.sort_by_key(|(line, _, _, _)| *line);
                                use std::hash::{Hash, Hasher};
                                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                                self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&path)).map(|tab| tab.content.hash(&mut hasher));
                                self.lsp_symbols.insert(path.clone(), symbols);
                                self.picker.dirty = true;
                                self.extension_document_symbol_requested.insert(path, hasher.finish());
                            }
                            self.extension_document_symbol_request = None;
                        }
                    }
                }
                "registerFormattingProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_format_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterFormattingProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_format_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "formattingResult" => {
                    if let Some((request_id, path)) = self.extension_format_request.clone() {
                        if event.value.get("requestId").and_then(serde_json::Value::as_u64) == Some(request_id) {
                            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.path.as_ref() == Some(&path)) {
                                let original = tab.content.clone();
                                let mut edits = Vec::new();
                                for edit in event.value.get("edits").and_then(serde_json::Value::as_array).into_iter().flatten() {
                                    let Some(range) = edit.get("range") else { continue; };
                                    let Some((start_line, start_character)) = range.get("start").and_then(json_position) else { continue; };
                                    let Some((end_line, end_character)) = range.get("end").and_then(json_position) else { continue; };
                                    let start = byte_index_at_utf16(&original, start_line, start_character);
                                    let end = byte_index_at_utf16(&original, end_line, end_character);
                                    let text = edit.get("newText").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                                    if start <= end && end <= original.len() { edits.push((start, end, text)); }
                                }
                                edits.sort_by(|a, b| b.0.cmp(&a.0));
                                for (start, end, text) in edits { tab.content.replace_range(start..end, &text); }
                            }
                            self.extension_format_request = None;
                        }
                    }
                }
                "registerHoverProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let languages = event.value.get("languages").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_hover_providers.push((event.extension.clone(), id, languages));
                }
                "unregisterHoverProvider" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    self.extension_hover_providers.retain(|(extension, provider, _)| !(extension == &event.extension && *provider == id));
                }
                "hoverResult" => {
                    if self.extension_hover_request == event.value.get("requestId").and_then(serde_json::Value::as_u64) {
                        if let Some((path, line, col)) = self.extension_hover_position.clone() {
                            let text = event.value.get("contents").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                            if !text.trim().is_empty() { self.extension_hover_text = Some((path, line, col, text)); }
                        }
                        self.extension_hover_request = None;
                    }
                }
                "completionResult" => {
                    if self.extension_completion_request == event.value.get("requestId").and_then(serde_json::Value::as_u64) {
                        for item in event.value.get("items").and_then(serde_json::Value::as_array).into_iter().flatten() {
                            let label = item.get("insertText").and_then(serde_json::Value::as_str).or_else(|| item.get("label").and_then(serde_json::Value::as_str)).unwrap_or_default();
                            if label.is_empty() || self.extension_completion_items.iter().any(|(existing, _)| existing == label) { continue; }
                            let kind = extension_completion_kind(item.get("kind").and_then(serde_json::Value::as_u64).unwrap_or(0));
                            self.extension_completion_items.push((label.to_string(), kind));
                        }
                    }
                }
                "inputBox" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let prompt = event.value.get("prompt").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                    let value = event.value.get("value").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    self.extension_input_box = Some((event.extension.clone(), id, prompt, value));
                }
                "quickPick" => {
                    let id = event.value.get("id").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let items = event.value.get("items").and_then(serde_json::Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.extension_quick_pick = Some((event.extension.clone(), id, items, 0));
                }
                "contextChanged" => {
                    let key = event.value.get("key").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                    if !key.is_empty() {
                        if event.value.get("value").is_some_and(|value| value.is_null()) { self.extension_context.remove(&key); }
                        else if let Some(value) = event.value.get("value") { self.extension_context.insert(key, value.clone()); }
                    }
                }
                "configurationChanged" => self.load_user_settings(),
                "editActive" => self.apply_extension_edit(&event.extension, &event.value),
                "workspaceEdit" => self.apply_extension_workspace_edit(&event.value),
                "saveActive" => self.save_active(),
                "openExternal" => {
                    let uri = event.value.get("uri").and_then(serde_json::Value::as_str).unwrap_or_default();
                    if !uri.is_empty() {
                        #[cfg(target_os = "windows")]
                        let mut command = crate::quiet_command("cmd");
                        #[cfg(target_os = "windows")]
                        command.args(["/c", "start", "", uri]);
                        #[cfg(not(target_os = "windows"))]
                        let mut command = crate::quiet_command("xdg-open");
                        #[cfg(not(target_os = "windows"))]
                        command.arg(uri);
                        let _ = command.spawn();
                    }
                }
                "openFile" => {
                    let file = event.value.get("file").and_then(serde_json::Value::as_str).unwrap_or_default();
                    if !file.is_empty() {
                        let path = PathBuf::from(file);
                        self.open_file(if path.is_absolute() { path } else { self.workspace.join(path) });
                    }
                }
                "executeCommand" => {
                    let command = event.value.get("command").and_then(serde_json::Value::as_str).unwrap_or_default();
                    let first_arg = event.value.get("args").and_then(serde_json::Value::as_array).and_then(|args| args.first());
                    match command {
                        "vscode.diff" => {
                            let args = event.value.get("args").and_then(serde_json::Value::as_array);
                            let uri = |index: usize| args.and_then(|args| args.get(index)).and_then(|arg| arg.get("fsPath").or_else(|| arg.get("path")).and_then(serde_json::Value::as_str).or_else(|| arg.as_str())).unwrap_or_default();
                            let (left, right) = (uri(0), uri(1));
                            if !left.is_empty() && !right.is_empty() {
                                let title = args.and_then(|args| args.get(2)).and_then(serde_json::Value::as_str).map(str::to_string);
                                self.open_file_diff(PathBuf::from(left), PathBuf::from(right), title);
                            }
                        }
                        "vscode.open" | "vscode.openWith" => {
                            let file = first_arg.and_then(|arg| arg.get("fsPath").or_else(|| arg.get("path")).and_then(serde_json::Value::as_str).or_else(|| arg.as_str())).unwrap_or_default();
                            if !file.is_empty() {
                                let path = PathBuf::from(file);
                                self.open_file(if path.is_absolute() { path } else { self.workspace.join(path) });
                            }
                        }
                        "workbench.action.files.save" => self.save_active(),
                        "workbench.action.files.saveAll" => self.save_all(),
                        "editor.action.formatDocument" => self.format_active_document(),
                        "workbench.action.terminal.new" => { self.panel_visible = true; self.bottom_tab = 3; self.create_terminal(); }
                        _ if !command.is_empty() => { self.extension_host.execute_command(command); }
                        _ => {}
                    }
                }
                "error" => {
                    let message = event.value.get("message").and_then(serde_json::Value::as_str).unwrap_or("extension host error");
                    self.output_log.push(format!("[{}] {message}", event.extension));
                    self.notify(format!("Extension error in {}: {}", event.extension, message.lines().next().unwrap_or("unknown error")));
                }
                _ => {}
            }
        }
        self.status_save_flash = (self.status_save_flash - ctx.input(|i| i.stable_dt)).max(0.0);
        egui::CentralPanel::default().frame(Frame::NONE).show(root_ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let rect = ui.max_rect();
            self.draw_root(ui, rect);
        });
        let focus_lost = self.editor_focused_before && !self.editor_focused;
        let window_focused = ctx.input(|i| i.focused);
        let window_focus_lost = self.window_focused_before && !window_focused;
        let delayed_save = self.auto_save_mode == "afterDelay" && self.last_edit_at.is_some_and(|at| at.elapsed() >= std::time::Duration::from_millis(self.auto_save_delay));
        let focus_save = (self.auto_save_mode == "onFocusChange" && focus_lost) || (self.auto_save_mode == "onWindowChange" && window_focus_lost);
        if delayed_save || focus_save {self.save_dirty(true);}
        self.editor_focused_before = self.editor_focused;
        self.window_focused_before = window_focused;
        self.record_editor_frame(typing);
        if self.groups_swapped { self.swap_editor_groups(); }
        self.sync_split_editor_documents();
        self.sync_extension_editor_state();
        if self.last_file_watch.elapsed() > std::time::Duration::from_millis(1500) {
            self.watch_workspace_files();
            self.last_file_watch = std::time::Instant::now();
        }
        if self.last_state_save.elapsed() > std::time::Duration::from_secs(2) {
            self.save_workspace_state();
            self.last_state_save = std::time::Instant::now();
        }
        let needs_fast_tick = self.debug_active
            || !self.notifications.is_empty()
            || !self.extension_notifications.is_empty()
            || (self.panel_visible && self.bottom_tab == 3);
        let tick_ms = if needs_fast_tick { 160 } else { 600 };
        ctx.request_repaint_after(std::time::Duration::from_millis(tick_ms));
    }
}

fn semantic_token_color(kind: &str) -> Color32 {
    match kind {
        "keyword" | "controlFlow" => SYN_KEYWORD(),
        "string" | "charLiteral" => SYN_STRING(),
        "comment" => SYN_COMMENT(),
        "struct" | "enum" | "type" | "typeAlias" | "builtinType" | "namespace" | "module" => Color32::from_rgb(0x4e, 0xc9, 0xb0),
        "function" | "method" | "macro" | "attribute" => SYN_FUNCTION(),
        "number" => if current_palette()==THEME_2026_DARK {Color32::from_rgb(181,206,168)} else {SYN_NUMBER()},
        "enumMember" => Color32::from_rgb(0x79, 0xc0, 0xff),
        "property" => Color32::from_rgb(0xc9, 0xd1, 0xd9),
        "selfKeyword" | "selfType" => SYN_KEYWORD(),
        "parameter" => Color32::from_rgb(0xff, 0xa7, 0x57),
        "variable" => SYN_VARIABLE(),
        "punctuation" | "operator" => Color32::from_rgb(0xd4, 0xd4, 0xd4),
        _ => EDITOR_FG(),
    }
}

fn markdown_inline_spans(content: &str) -> Vec<(usize, usize, bool, bool, bool)> {
    fn collect(content: &str, start: usize, end: usize, bold: bool, italic: bool, strike: bool, depth: usize, spans: &mut Vec<(usize, usize, bool, bool, bool)>) {
        if depth > 8 { return; }
        let delimiters: [(&str, bool, bool, bool); 5] = [("**", true, false, false), ("__", true, false, false), ("~~", false, false, true), ("*", false, true, false), ("_", false, true, false)];
        let mut cursor = start;
        while cursor < end {
            let mut opener = None;
            for (delimiter, add_bold, add_italic, add_strike) in delimiters {
                if cursor + delimiter.len() <= end && content[cursor..end].starts_with(delimiter) {
                    opener = Some((delimiter, add_bold, add_italic, add_strike));
                    break;
                }
            }
            let Some((delimiter, add_bold, add_italic, add_strike)) = opener else {
                cursor += content[cursor..end].chars().next().unwrap().len_utf8();
                continue;
            };
            let inner_start = cursor + delimiter.len();
            if inner_start >= end { break; }
            let Some(close_rel) = content[inner_start..end].find(delimiter) else {
                cursor = inner_start;
                continue;
            };
            let close = inner_start + close_rel;
            if close == inner_start {
                cursor = inner_start;
                continue;
            }
            let span_end = close + delimiter.len();
            let next_bold = bold || add_bold;
            let next_italic = italic || add_italic;
            let next_strike = strike || add_strike;
            spans.push((cursor, span_end, next_bold, next_italic, next_strike));
            collect(content, inner_start, close, next_bold, next_italic, next_strike, depth + 1, spans);
            cursor = span_end;
        }
    }
    let mut spans = Vec::new();
    collect(content, 0, content.len(), false, false, false, 0, &mut spans);
    spans.sort_unstable_by_key(|(start, end, _, _, _)| (*start, usize::MAX - (*end - *start)));
    spans
}

#[cfg(test)]
mod markdown_style_tests {
    use super::{conflict_blocks, diff_rows, markdown_inline_spans, resolve_conflict};

    #[test]
    fn diff_rows_aligns_identical_and_changed_lines() {
        let rows = diff_rows("a
b
c
", "a
x
c
");
        assert_eq!(rows[0], (Some(0), Some(0)));
        assert!(rows.contains(&(Some(1), None)));
        assert!(rows.contains(&(None, Some(1))));
        assert_eq!(rows.last().copied(), Some((Some(2), Some(2))));
    }

    #[test]
    fn diff_rows_pure_insertion() {
        let rows = diff_rows("a
", "a
b
");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1], (None, Some(1)));
    }

    #[test]
    fn diff_rows_pure_deletion() {
        let rows = diff_rows("a
b
", "a
");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1], (Some(1), None));
    }

    #[test]
    fn highlights_unicode_without_cutting_characters_or_dropping_source() {
        let text="☕ café **محتوى** _λ_ <a href=\"📚\">宇</a> 日本語\n\tα≤β\n";
        for language in ["md","rs","css","html","py","js","json","diff","txt"] {
            let job=super::highlight_job(text,language);
            let output:String=job.sections.iter().map(|section|&job.text[section.byte_range.start.0..section.byte_range.end.0]).collect();
            assert_eq!(output,text,"{language}");
        }
        assert_eq!(super::completion_rank("İFile","fi").0,1);
    }

    #[test]
    fn parses_inline_markdown_styles() {
        let spans = markdown_inline_spans("Normal **bold** *italic* ~~strike~~");
        assert!(spans.iter().any(|(a, b, bold, _, _)| *bold && &"Normal **bold** *italic* ~~strike~~"[*a..*b] == "**bold**"));
        assert!(spans.iter().any(|(a, b, _, italic, _)| *italic && &"Normal **bold** *italic* ~~strike~~"[*a..*b] == "*italic*"));
        assert!(spans.iter().any(|(a, b, _, _, strike)| *strike && &"Normal **bold** *italic* ~~strike~~"[*a..*b] == "~~strike~~"));
    }

    #[test]
    fn nested_inline_styles_accumulate() {
        let text = "**bold *italic* text**";
        let spans = markdown_inline_spans(text);
        assert!(spans.iter().any(|(a, b, bold, italic, _)| *bold && *italic && &text[*a..*b] == "*italic*"));
    }
    #[test]
    fn conflict_blocks_parsed_and_resolved() {
        let text = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\nz\n";
        let blocks = conflict_blocks(text);
        assert_eq!(blocks, vec![(1, 3, 5)]);
        assert_eq!(resolve_conflict(text, blocks[0], "current"), "a\nours\nz\n");
        assert_eq!(resolve_conflict(text, blocks[0], "incoming"), "a\ntheirs\nz\n");
        assert_eq!(resolve_conflict(text, blocks[0], "both"), "a\nours\ntheirs\nz\n");
    }
}

