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
        mono(editor_font_size())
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
        if editor_font_family_available(family) { return Some(family.to_string()); }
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
        if path.is_empty() { None } else { fs::read(path).ok() }
    }
    #[cfg(windows)]
    {
        let normalized = family.to_ascii_lowercase();
        let (regular, bold_name) = if normalized.contains("consolas") { ("consola.ttf", "consolab.ttf") }
            else if normalized.contains("cascadia") { ("CascadiaMono.ttf", "CascadiaMono.ttf") }
            else if normalized.contains("courier") { ("cour.ttf", "courbd.ttf") }
            else if normalized.contains("lucida") { ("lucon.ttf", "lucon.ttf") }
            else { ("consola.ttf", "consolab.ttf") };
        fs::read(format!(r"C:\Windows\Fonts\{}", if bold { bold_name } else { regular })).ok()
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
    for (line, text) in text.lines().enumerate() {
        let len = text.chars().count();
        if target <= index + len { return (line, target.saturating_sub(index)); }
        index += len + 1;
    }
    let line = text.lines().count().saturating_sub(1);
    (line, text.lines().last().map(|line| line.chars().count()).unwrap_or(0))
}

fn char_index_at_line_col(text: &str, target_line: usize, target_col: usize) -> usize {
    let mut index = 0usize;
    for (line, text) in text.lines().enumerate() {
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

fn paint_terminal_surface(p: &egui::Painter, char_w: f32, parser: &std::sync::Arc<std::sync::Mutex<vt100::Parser>>, rect: Rect, focused: bool, blinking: bool, selection: Option<((usize, usize), (usize, usize))>, find: Option<(&str, usize)>, commands: &[(u16, i32, String)]) {
    let row_h = 17.0;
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
                    p.text(cell_rect.left_top() + Vec2::new(0.0, 1.0), Align2::LEFT_TOP, contents, editor_mono(), fg);
                    if cell.underline() {
                        p.line_segment([cell_rect.left_bottom() + Vec2::new(0.0, -2.0), cell_rect.right_bottom() + Vec2::new(0.0, -2.0)], Stroke::new(1.0, fg));
                    }
                }
            }
        }
        for row in 0..rows {
            let line = terminal_line_text(screen, row, cols);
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
                    let cursor_rect = Rect::from_min_size(origin + Vec2::new(cursor_col as f32 * char_w, cursor_row as f32 * row_h + 1.0), Vec2::new(char_w, row_h - 2.0));
                    if focused {
                        p.rect_filled(cursor_rect, CornerRadius::ZERO, Color32::from_white_alpha(72));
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
        let mut nodes = Vec::new();
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name == "target" || name == "node_modules" {
                    continue;
                }
                let is_dir = path.is_dir();
                let children = if is_dir { Self::read(&path) } else { Vec::new() };
                nodes.push(FileNode { path, name, is_dir, children });
            }
        }
        nodes.sort_by(|a, b| match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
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
    language_override: Option<String>,
    crlf: bool,
    encoding: FileEncoding,
    modified_time: Option<std::time::SystemTime>,
    cursor_line: usize,
    cursor_col: usize,
    folded_lines: HashSet<usize>,
    extra_cursors: Vec<usize>,
    extra_selections: Vec<(usize, usize)>,
    image: Option<image::RgbaImage>,
    diff_original: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileEncoding { Utf8, Utf8Bom, Utf16Le, Utf16Be }

fn decode_file_text(bytes: &[u8]) -> (String, FileEncoding) {
    if bytes.starts_with(&[0xff, 0xfe]) {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        return (String::from_utf16_lossy(&units), FileEncoding::Utf16Le);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
        return (String::from_utf16_lossy(&units), FileEncoding::Utf16Be);
    }
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) { return (String::from_utf8_lossy(&bytes[3..]).to_string(), FileEncoding::Utf8Bom); }
    (String::from_utf8_lossy(bytes).to_string(), FileEncoding::Utf8)
}

fn decode_file_text_as(bytes: &[u8], encoding: FileEncoding) -> String {
    match encoding {
        FileEncoding::Utf8 => String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).to_string(),
        FileEncoding::Utf8Bom => String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).to_string(),
        FileEncoding::Utf16Le => {
            let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
            let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        FileEncoding::Utf16Be => {
            let bytes = bytes.strip_prefix(&[0xfe, 0xff]).unwrap_or(bytes);
            let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
            String::from_utf16_lossy(&units)
        }
    }
}

fn encoding_state_name(encoding: FileEncoding) -> &'static str {
    match encoding {
        FileEncoding::Utf8 => "utf8",
        FileEncoding::Utf8Bom => "utf8bom",
        FileEncoding::Utf16Le => "utf16le",
        FileEncoding::Utf16Be => "utf16be",
    }
}

fn encoding_from_state_name(name: &str) -> Option<FileEncoding> {
    match name {
        "utf8" => Some(FileEncoding::Utf8),
        "utf8bom" => Some(FileEncoding::Utf8Bom),
        "utf16le" => Some(FileEncoding::Utf16Le),
        "utf16be" => Some(FileEncoding::Utf16Be),
        _ => None,
    }
}

impl EditorTab {
    fn welcome() -> Self {
        Self {
            title: "Welcome".into(),
            path: None,
            content: String::new(),
            saved: String::new(),
            welcome: true,
            settings_ui: false,
            keybindings_ui: false,
            read_only: false,
            pinned: false,
            preview: false,
            language_override: None,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
        }
    }

    fn file(path: PathBuf) -> Self {
        let is_image = matches!(path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase).as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "ico"));
        let image_data = if is_image { image::open(&path).ok().map(|image| image.to_rgba8()) } else { None };
        let raw_bytes = if image_data.is_some() { Vec::new() } else { fs::read(&path).unwrap_or_default() };
        let is_binary = raw_bytes.iter().take(8192).any(|byte| *byte == 0) && !raw_bytes.starts_with(&[0xff, 0xfe]) && !raw_bytes.starts_with(&[0xfe, 0xff]);
        let (decoded_content, encoding) = if image_data.is_some() {
            (String::new(), FileEncoding::Utf8)
        } else if is_binary {
            ("The file is not displayed in the text editor because it is either binary or uses an unsupported text encoding.".to_string(), FileEncoding::Utf8)
        } else {
            decode_file_text(&raw_bytes)
        };
        let raw_content = decoded_content;
        let crlf = raw_content.contains("\r\n");
        let content = raw_content.replace("\r\n", "\n");
        let title = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        Self {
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
            language_override: None,
            crlf,
            encoding,
            modified_time: fs::metadata(&path).and_then(|metadata| metadata.modified()).ok(),
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: image_data,
            diff_original: None,
        }
    }

    fn untitled(index: usize) -> Self {
        Self {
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
            language_override: None,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
        }
    }

    fn settings() -> Self {
        Self {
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
            language_override: None,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
        }
    }

    fn keybindings() -> Self {
        Self {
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
            language_override: None,
            crlf: false,
            encoding: FileEncoding::Utf8,
            modified_time: None,
            cursor_line: 0,
            cursor_col: 0,
            folded_lines: HashSet::new(),
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            image: None,
            diff_original: None,
        }
    }

    fn dirty(&self) -> bool {
        !self.welcome && self.content != self.saved
    }
}


fn detect_indentation(content: &str, fallback_size: usize) -> (usize, bool) {
    let mut tab_lines = 0usize;
    let mut widths = [0usize; 9];
    for line in content.lines().filter(|line| !line.trim().is_empty()) {
        if line.starts_with('\t') { tab_lines += 1; continue; }
        let spaces = line.chars().take_while(|ch| *ch == ' ').count();
        if spaces > 0 { widths[spaces.min(8)] += 1; }
    }
    let space_lines: usize = widths.iter().sum();
    if tab_lines > space_lines / 2 && tab_lines > 0 { return (fallback_size, false); }
    let two = widths[2] + widths[6];
    let four = widths[4] + widths[8];
    if two > four && two > 0 { (2, true) } else if four > 0 { (4, true) } else { (fallback_size, true) }
}

fn encoded_line_endings(content: &str, crlf: bool) -> String {
    if crlf { content.replace('\n', "\r\n") } else { content.to_string() }
}

fn encode_file_text(content: &str, crlf: bool, encoding: FileEncoding) -> Vec<u8> {
    let text = encoded_line_endings(content, crlf);
    match encoding {
        FileEncoding::Utf8 => text.into_bytes(),
        FileEncoding::Utf8Bom => [vec![0xef, 0xbb, 0xbf], text.into_bytes()].concat(),
        FileEncoding::Utf16Le => [vec![0xff, 0xfe], text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat(),
        FileEncoding::Utf16Be => [vec![0xfe, 0xff], text.encode_utf16().flat_map(u16::to_be_bytes).collect()].concat(),
    }
}

fn matching_bracket(content: &str, line: usize, col: usize) -> Option<(usize, usize, usize, usize)> {
    let lines: Vec<&str> = content.lines().collect();
    let text_at = |l: usize, c: usize| -> Option<char> { lines.get(l)?.chars().nth(c) };
    let is_open = |c: char| matches!(c, '(' | '[' | '{');
    let is_close = |c: char| matches!(c, ')' | ']' | '}');
    let pair = |c: char| -> char { match c { '(' => ')', '[' => ']', '{' => '}', ')' => '(', ']' => '[', '}' => '{', _ => ' ' } };
    let mut start: Option<(usize, usize, char, bool)> = None;
    if let Some(ch) = text_at(line, col) {
        if is_open(ch) || is_close(ch) { start = Some((line, col, ch, is_open(ch))); }
    }
    if start.is_none() && col > 0 {
        if let Some(ch) = text_at(line, col - 1) {
            if is_open(ch) || is_close(ch) { start = Some((line, col - 1, ch, is_open(ch))); }
        }
    }
    let (sl, sc, ch, forward) = start?;
    let target = pair(ch);
    let mut depth = 0i32;
    if forward {
        for l in sl..lines.len() {
            let chars: Vec<char> = lines[l].chars().collect();
            let from = if l == sl { sc + 1 } else { 0 };
            for c in from..chars.len() {
                let cc = chars[c];
                if cc == ch { depth += 1; }
                if cc == target {
                    if depth == 0 { return Some((sl, sc, l, c)); }
                    depth -= 1;
                }
            }
        }
    } else {
        let mut l = sl as isize;
        while l >= 0 {
            let chars: Vec<char> = lines[l as usize].chars().collect();
            let mut c = (if l == sl as isize { sc as isize - 1 } else { chars.len() as isize - 1 });
            while c >= 0 {
                let cc = chars[c as usize];
                if cc == ch { depth += 1; }
                if cc == target {
                    if depth == 0 { return Some((sl, sc, l as usize, c as usize)); }
                    depth -= 1;
                }
                c -= 1;
            }
            l -= 1;
        }
    }
    None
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
    let before = &text[..byte_index.min(text.len())];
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
        index > 0 && ch.is_uppercase() && label_lower[index..].starts_with(&prefix_lower)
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


fn simple_diagnostics(text: &str) -> Vec<(usize, usize, String)> {
    let mut stack: Vec<(char, usize, usize)> = Vec::new();
    let mut out = Vec::new();
    let mut line = 0;
    let mut col = 0;
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if ch == '\n' { line += 1; col = 0; escaped = false; continue; }
        if in_string {
            if escaped { escaped = false; } else if ch == '\\' { escaped = true; } else if ch == '"' { in_string = false; }
        } else if ch == '"' { in_string = true; }
        else if matches!(ch, '(' | '[' | '{') { stack.push((ch, line, col)); }
        else if matches!(ch, ')' | ']' | '}') {
            let expected = match ch { ')' => '(', ']' => '[', _ => '{' };
            if stack.last().is_some_and(|(open, _, _)| *open == expected) { stack.pop(); }
            else { out.push((line, col, format!("unmatched closing delimiter `{ch}`"))); }
        }
        col += 1;
    }
    for (open, line, col) in stack { out.push((line, col, format!("unclosed delimiter `{open}`"))); }
    out
}


fn path_from_file_uri(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?;
    let bytes = encoded.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&encoded[index + 1..index + 3], 16) {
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

fn glob_pattern_match(patterns: &str, path: &str) -> bool {
    let path = path.replace('\\', "/");
    patterns.split(',').map(str::trim).filter(|pattern| !pattern.is_empty()).any(|pattern| {
        let mut regex = String::new();
        for ch in pattern.chars() {
            match ch {
                '*' => regex.push_str(".*"),
                '?' => regex.push('.'),
                ch => regex.push_str(&regex::escape(&ch.to_string())),
            }
        }
        regex::Regex::new(&format!("(^|/){regex}$")).is_ok_and(|re| re.is_match(&path))
    })
}

fn collect_rows(nodes: &[FileNode], expanded: &HashSet<PathBuf>, depth: usize, out: &mut Vec<Row>) {
    for node in nodes {
        out.push(Row {
            path: node.path.clone(),
            name: node.name.clone(),
            is_dir: node.is_dir,
            depth,
        });
        if node.is_dir && expanded.contains(&node.path) {
            collect_rows(&node.children, expanded, depth + 1, out);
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
    language_menu_selected: usize,
    tabs: Vec<EditorTab>,
    active_tab: usize,
    open_menu: Option<&'static str>,
    popup_open_frame: u64,
    command_palette: bool,
    confirm_close: Option<usize>,
    editor_context_menu: Option<Pos2>,
    hover_stable_since: Option<((usize, usize), std::time::Instant)>,
    palette_open_time: Option<std::time::Instant>,
    confirm_replace_all: bool,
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
    search_query: String,
    search_replace_open: bool,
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
    custom_settings: HashMap<String, bool>,
    editor_font_size: f32,
    editor_line_height: f32,
    editor_font_family: String,
    editor_fonts_installed_for: Option<String>,
    editor_font_weight: String,
    recent_workspaces: Vec<PathBuf>,
    search_case_sensitive: bool,
    search_whole_word: bool,
    search_regex: bool,
    search_focus: bool,
    search_replace_focus: bool,
    search_include: String,
    search_exclude: String,
    replace_query: String,
    find_visible: bool,
    find_replace_open: bool,
    find_case_sensitive: bool,
    find_preserve_case: bool,
    find_whole_word: bool,
    find_regex: bool,
    find_query: String,
    find_needs_focus: bool,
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
    auto_close_backtrack: usize,
    overtype_forward: usize,
    snippet_tabstops: Vec<(usize, usize)>,
    snippet_tabstop_index: usize,
    snippet_advance_pending: bool,
    navigation_history: Vec<(PathBuf, usize, usize)>,
    recent_files: Vec<PathBuf>,
    closed_files: Vec<PathBuf>,
    navigation_index: isize,
    navigating_history: bool,
    find_match_index: usize,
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
    git_blame_cache: Option<((PathBuf, usize), String)>,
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
    tab_menu: Option<(usize, Pos2)>,
    breadcrumb_file_menu: Option<Pos2>,
    language_menu_open: bool,
    encoding_menu_open: bool,
    eol_menu_open: bool,
    indentation_menu_open: bool,
    explorer_clipboard: Option<(PathBuf, bool)>,
    folder_dialog_open: bool,
    about_open: bool,
    folder_path_input: String,
    pending_workspace: Option<PathBuf>,

    renaming_path: Option<PathBuf>,
    rename_name: String,
    outline_expanded: bool,
    timeline_expanded: bool,
    timeline_cache: Vec<(String, String)>,
    sidebar_width: f32,
    chat_width: f32,
    panel_height: f32,
    preview_visible: bool,
    editor_split: bool,
    focused_editor_group: usize,
    right_tabs: Vec<EditorTab>,
    right_active_tab: usize,
    right_editor_scroll: f32,
    right_editor_scroll_target: Option<f32>,
    logo_texture: Option<egui::TextureHandle>,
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
    palette_open_before: bool,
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
    reference_results: Option<Vec<(PathBuf, usize, String)>>,
    search_collapsed: HashSet<PathBuf>,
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
    jump_bracket_pending: bool,
    expand_selection_pending: bool,
    shrink_selection_pending: bool,
    lsp_selection_request: Option<(u64, PathBuf, bool)>,
    lsp_selection_ranges: Vec<(usize, usize)>,
    lsp_selection_apply: Option<bool>,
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

fn expand_find_replacement(caps: &regex::Captures, template: &str, preserve_case: bool) -> String {
    let mut replacement = String::new();
    caps.expand(template, &mut replacement);
    if preserve_case { preserve_case_replacement(caps.get(0).map(|m| m.as_str()).unwrap_or_default(), &replacement) } else { replacement }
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
        let (lsp_tx, lsp_rx) = std::sync::mpsc::channel();
        let lsp_workspace = workspace.clone();
        std::thread::spawn(move || { let _ = lsp_tx.send(LspClient::spawn(&lsp_workspace)); });
        let (fs_tx, fs_rx) = std::sync::mpsc::channel();
        let mut fs_watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| { let _ = fs_tx.send(event); }).ok();
        if let Some(watcher) = &mut fs_watcher {
            let _ = watcher.watch(&workspace, notify::RecursiveMode::Recursive);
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
            workspace_trusted: true,
            trust_dialog_open: false,
            task_picker_open: false,
            tabs: vec![EditorTab::welcome()],
            active_tab: 0,
            open_menu: None,
            popup_open_frame: 0,
            command_palette: false,
            confirm_close: None,
            editor_context_menu: None,
            hover_stable_since: None,
            palette_open_time: None,
            confirm_replace_all: false,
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
            search_query: String::new(),
            search_replace_open: false,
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
            custom_settings: HashMap::new(),
            editor_font_size: 14.0,
            editor_line_height: 19.0,
            editor_font_family: "'Droid Sans Mono', 'monospace', monospace".to_string(),
            editor_fonts_installed_for: None,
            editor_font_weight: "normal".to_string(),
            recent_workspaces: Vec::new(),
            search_case_sensitive: false,
            search_whole_word: false,
            search_regex: false,
            search_focus: false,
            search_replace_focus: false,
            search_include: String::new(),
            search_exclude: String::new(),
            replace_query: String::new(),
            find_visible: false,
            find_replace_open: false,
            find_case_sensitive: false,
            find_preserve_case: false,
            find_whole_word: false,
            find_regex: false,
            find_query: String::new(),
            find_needs_focus: false,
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
            auto_close_backtrack: 0,
            overtype_forward: 0,
            snippet_tabstops: Vec::new(),
            snippet_tabstop_index: 0,
            snippet_advance_pending: false,
            navigation_history: Vec::new(),
            recent_files: Vec::new(),
            closed_files: Vec::new(),
            navigation_index: -1,
            navigating_history: false,
            find_match_index: 0,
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
            git_blame_cache: None,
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
            language_menu_selected: 0,
            creating_folder: false,
            explorer_menu: None,
            editor_menu: None,
            breadcrumb_file_menu: None,
            peek_definition: None,
            color_picker: None,
            tab_menu: None,
            language_menu_open: false,
            encoding_menu_open: false,
            eol_menu_open: false,
            indentation_menu_open: false,
            explorer_clipboard: None,
            folder_dialog_open: false,
            about_open: false,
            folder_path_input: String::new(),
            pending_workspace: None,

            renaming_path: None,
            rename_name: String::new(),
            outline_expanded: false,
            timeline_expanded: false,
            timeline_cache: Vec::new(),
            sidebar_width: SIDEBAR_W,
            chat_width: CHAT_W,
            panel_height: 190.0,
            preview_visible: false,
            editor_split: false,
            focused_editor_group: 0,
            right_tabs: Vec::new(),
            right_active_tab: 0,
            right_editor_scroll: 0.0,
            right_editor_scroll_target: None,
            logo_texture: None,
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
            palette_open_before: false,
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
            lsp_startup: Some(lsp_rx),
            lsp_startup_language: Some("rust".into()),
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
            reference_results: None,
            search_collapsed: HashSet::new(),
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
            jump_bracket_pending: false,
            expand_selection_pending: false,
            shrink_selection_pending: false,
            lsp_selection_request: None,
            lsp_selection_ranges: Vec::new(),
            lsp_selection_apply: None,
        };
        app.load_user_settings();
        if app.extension_installed.get("rust-lang.rust-analyzer") == Some(&false) {
            app.lsp_startup = None;
        }
        app.extension_host.set_workspace(app.workspace.clone());
        let startup_extensions = app.extension_host.infos.clone();
        for info in startup_extensions {
            let enabled = app.extension_installed.get(&info.id).copied().unwrap_or(true);
            if enabled && info.activation_events.iter().any(|event| event == "*" || event == "onStartupFinished") {
                app.extension_host.start(&info);
            }
        }
        app.remember_workspace();
        app.save_user_settings();
        app.load_workspace_state();
        app
    }

    fn settings_file() -> Option<PathBuf> {
        config_dir().map(|path| path.join("settings.json"))
    }

    fn remember_workspace(&mut self) {
        let workspace = self.workspace.clone();
        self.recent_workspaces.retain(|path| path != &workspace);
        self.recent_workspaces.insert(0, workspace);
        self.recent_workspaces.truncate(8);
    }

    fn load_user_settings(&mut self) {
        let Some(file) = Self::settings_file() else { return; };
        let Ok(text) = fs::read_to_string(file) else { return; };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&strip_jsonc(&text)) else { return; };
        if let Some(theme) = value.get("workbench.colorTheme").and_then(serde_json::Value::as_str) {
            crate::theme::apply_theme(theme);
        }
        self.minimap_enabled = value.get("editor.minimap.enabled").and_then(serde_json::Value::as_bool).unwrap_or(self.minimap_enabled);
        self.inlay_hints_enabled = value.get("editor.inlayHints.enabled").and_then(serde_json::Value::as_bool).unwrap_or(self.inlay_hints_enabled);
        self.line_numbers_enabled = value.get("editor.lineNumbers").and_then(serde_json::Value::as_str).map(|value| value != "off").unwrap_or(self.line_numbers_enabled);
        self.auto_save_mode = value.get("files.autoSave").and_then(serde_json::Value::as_str).unwrap_or(if self.auto_save { "afterDelay" } else { "off" }).to_string();
        self.auto_save = self.auto_save_mode != "off";
        self.auto_save_delay = value.get("files.autoSaveDelay").and_then(serde_json::Value::as_u64).unwrap_or(self.auto_save_delay);
        self.format_on_save = value.get("editor.formatOnSave").and_then(serde_json::Value::as_bool).unwrap_or(self.format_on_save);
        self.tab_size = value.get("editor.tabSize").and_then(serde_json::Value::as_u64).unwrap_or(self.tab_size as u64).clamp(1, 16) as usize;
        self.insert_spaces = value.get("editor.insertSpaces").and_then(serde_json::Value::as_bool).unwrap_or(self.insert_spaces);
        self.render_whitespace = value.get("editor.renderWhitespace").and_then(serde_json::Value::as_str).map(|value| value != "none").unwrap_or(self.render_whitespace);
        self.word_wrap = value.get("editor.wordWrap").and_then(serde_json::Value::as_str).map(|value| value != "off").unwrap_or(self.word_wrap);
        self.zoom_level = value.get("window.zoomLevel").and_then(serde_json::Value::as_i64).unwrap_or(self.zoom_level as i64) as i32;
        self.editor_font_size = value.get("editor.fontSize").and_then(serde_json::Value::as_f64).map(|size| size as f32).unwrap_or(self.editor_font_size).clamp(6.0, 72.0);
        self.editor_line_height = value.get("editor.lineHeight").and_then(serde_json::Value::as_f64).map(|height| if height == 0.0 { 19.0 } else { height as f32 }).unwrap_or(self.editor_line_height).clamp(8.0, 120.0);
        self.editor_font_family = value.get("editor.fontFamily").and_then(serde_json::Value::as_str).unwrap_or(&self.editor_font_family).to_string();
        set_editor_font_family(select_editor_font_family(&self.editor_font_family));
        self.editor_font_weight = value.get("editor.fontWeight").map(|weight| weight.as_str().map(str::to_string).or_else(|| weight.as_u64().map(|number| number.to_string())).unwrap_or_else(|| self.editor_font_weight.clone())).unwrap_or_else(|| self.editor_font_weight.clone());
        set_editor_font_weight(parse_editor_font_weight(&self.editor_font_weight));
        set_editor_typography(self.editor_font_size, self.editor_line_height);
        if let Some(recent) = value.get("workbench.recentWorkspaces").and_then(serde_json::Value::as_array) {
            self.recent_workspaces = recent.iter().filter_map(serde_json::Value::as_str).map(PathBuf::from).collect();
        }
        if let Some(installed) = value.get("extensions.installed").and_then(serde_json::Value::as_object) {
            for (id, enabled) in installed {
                if let Some(enabled) = enabled.as_bool() { self.extension_installed.insert(id.clone(), enabled); }
            }
        }
        if let Some(custom) = value.get("rustCode.customSettings").and_then(serde_json::Value::as_object) {
            for (id, enabled) in custom {
                if let Some(enabled) = enabled.as_bool() { self.custom_settings.insert(id.clone(), enabled); }
            }
        }
    }

    fn save_user_settings(&self) {
        let Some(file) = Self::settings_file() else { return; };
        if let Some(parent) = file.parent() { let _ = fs::create_dir_all(parent); }
        let mut root = serde_json::Map::new();
        root.insert("editor.minimap.enabled".into(), serde_json::json!(self.minimap_enabled));
        root.insert("editor.inlayHints.enabled".into(), serde_json::json!(self.inlay_hints_enabled));
        root.insert("editor.lineNumbers".into(), serde_json::json!(if self.line_numbers_enabled { "on" } else { "off" }));
        root.insert("files.autoSave".into(), serde_json::json!(self.auto_save_mode));
        root.insert("files.autoSaveDelay".into(), serde_json::json!(self.auto_save_delay));
        root.insert("editor.formatOnSave".into(), serde_json::json!(self.format_on_save));
        root.insert("editor.tabSize".into(), serde_json::json!(self.tab_size));
        root.insert("editor.insertSpaces".into(), serde_json::json!(self.insert_spaces));
        root.insert("editor.renderWhitespace".into(), serde_json::json!(if self.render_whitespace { "all" } else { "none" }));
        root.insert("editor.wordWrap".into(), serde_json::json!(if self.word_wrap { "on" } else { "off" }));
        root.insert("editor.fontSize".into(), serde_json::json!(self.editor_font_size));
        root.insert("editor.lineHeight".into(), serde_json::json!(self.editor_line_height));
        root.insert("editor.fontFamily".into(), serde_json::json!(self.editor_font_family));
        root.insert("editor.fontWeight".into(), serde_json::json!(self.editor_font_weight));
        root.insert("workbench.colorTheme".into(), serde_json::json!(crate::theme::current_theme_name("2026 Dark")));
        root.insert("window.zoomLevel".into(), serde_json::json!(self.zoom_level));
        root.insert("extensions.installed".into(), serde_json::json!(self.extension_installed));
        root.insert("rustCode.customSettings".into(), serde_json::json!(self.custom_settings));
        root.insert("workbench.recentWorkspaces".into(), serde_json::json!(self.recent_workspaces.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>()));
        if let Ok(text) = serde_json::to_string_pretty(&serde_json::Value::Object(root)) { let _ = fs::write(file, text); }
    }

    fn open_user_settings_json(&mut self) {
        let Some(file) = Self::settings_file() else { return; };
        if !file.exists() { self.save_user_settings(); }
        self.open_file(file);
    }

    fn open_user_keybindings_json(&mut self) {
        let Some(file) = keybinding_file() else { return; };
        if let Some(parent) = file.parent() { let _ = fs::create_dir_all(parent); }
        if !file.exists() { let _ = fs::write(&file, "[]\n"); }
        self.open_file(file);
    }

    fn state_file(&self) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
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
            _ => Activity::Explorer,
        };
        if let Some(recent) = value.get("recentFiles").and_then(serde_json::Value::as_array) {
            self.recent_files = recent.iter().filter_map(serde_json::Value::as_str).map(PathBuf::from).filter(|path| path.is_file()).take(20).collect();
        }
        if let Some(files) = value.get("files").and_then(serde_json::Value::as_array) {
            let mut opened = false;
            for file in files {
                let path_text = file.as_str().map(str::to_string)
                    .or_else(|| file.get("path").and_then(serde_json::Value::as_str).map(str::to_string));
                let Some(path_text) = path_text else { continue; };
                let path = PathBuf::from(path_text);
                if path.is_file() {
                    self.open_file(path);
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        tab.cursor_line = file.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        tab.cursor_col = file.get("col").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                        tab.language_override = file.get("language").and_then(serde_json::Value::as_str).map(str::to_string);
                        tab.crlf = file.get("crlf").and_then(serde_json::Value::as_bool).unwrap_or(tab.crlf);
                        if let Some(encoding) = file.get("encoding").and_then(serde_json::Value::as_str).and_then(encoding_from_state_name) { tab.encoding = encoding; }
                        tab.folded_lines = file.get("foldedLines").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_u64).map(|line| line as usize).collect();
                        tab.folded_lines = file.get("foldedLines").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_u64).map(|line| line as usize).collect();
                        if let Some(content) = file.get("unsavedContent").and_then(serde_json::Value::as_str) {
                            tab.content = content.replace("\r\n", "\n");
                            tab.saved = fs::read_to_string(tab.path.as_ref().unwrap()).unwrap_or_default().replace("\r\n", "\n");
                        }
                    }
                    opened = true;
                }
            }
            if opened {
                self.tabs.retain(|tab| !tab.welcome);
                let active = value.get("activeFile").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                let welcome_visible = value.get("welcomeVisible").and_then(serde_json::Value::as_bool).unwrap_or(false);
                if welcome_visible { self.tabs.insert(0, EditorTab::welcome()); }
                self.active_tab = (active + usize::from(welcome_visible)).min(self.tabs.len().saturating_sub(1));
            }
        }
        self.editor_split = value.get("editorSplit").and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.focused_editor_group = value.get("focusedEditorGroup").and_then(serde_json::Value::as_u64).unwrap_or(0).min(1) as usize;
        if self.editor_split {
            if let Some(files) = value.get("rightFiles").and_then(serde_json::Value::as_array) {
                self.right_tabs.clear();
                for file in files {
                    let Some(path_text) = file.get("path").and_then(serde_json::Value::as_str) else { continue; };
                    let path = PathBuf::from(path_text);
                    if !path.is_file() { continue; }
                    let mut tab = EditorTab::file(path);
                    tab.cursor_line = file.get("line").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                    tab.cursor_col = file.get("col").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                    tab.language_override = file.get("language").and_then(serde_json::Value::as_str).map(str::to_string);
                    tab.crlf = file.get("crlf").and_then(serde_json::Value::as_bool).unwrap_or(tab.crlf);
                    if let Some(encoding) = file.get("encoding").and_then(serde_json::Value::as_str).and_then(encoding_from_state_name) { tab.encoding = encoding; }
                    if let Some(content) = file.get("unsavedContent").and_then(serde_json::Value::as_str) {
                        tab.content = content.replace("\r\n", "\n");
                        tab.saved = fs::read_to_string(tab.path.as_ref().unwrap()).unwrap_or_default().replace("\r\n", "\n");
                    }
                    self.right_tabs.push(tab);
                }
                self.right_active_tab = value.get("rightActiveFile").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize;
                self.right_active_tab = self.right_active_tab.min(self.right_tabs.len().saturating_sub(1));
            }
            if self.right_tabs.is_empty() && !self.tabs.is_empty() {
                self.right_tabs = self.tabs.clone();
                self.right_active_tab = self.active_tab;
            }
        }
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
        let files: Vec<serde_json::Value> = self.tabs.iter().filter_map(|tab| tab.path.as_ref().map(|path| serde_json::json!({
            "path": path.to_string_lossy(),
            "line": tab.cursor_line,
            "col": tab.cursor_col,
            "language": tab.language_override,
            "crlf": tab.crlf,
            "encoding": encoding_state_name(tab.encoding),
            "foldedLines": tab.folded_lines.iter().copied().collect::<Vec<_>>(),
            "unsavedContent": tab.dirty().then_some(tab.content.as_str()),
        }))).collect();
        let activity = match self.activity {
            Activity::Explorer => "explorer",
            Activity::Search => "search",
            Activity::SourceControl => "source-control",
            Activity::Run => "run",
            Activity::Extensions => "extensions",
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
        let active_file = self.tabs.get(self.active_tab)
            .and_then(|tab| tab.path.as_ref())
            .and_then(|active| files.iter().position(|file| file.get("path").and_then(serde_json::Value::as_str) == Some(active.to_string_lossy().as_ref())))
            .unwrap_or(0);
        let right_files: Vec<serde_json::Value> = self.right_tabs.iter().filter_map(|tab| tab.path.as_ref().map(|path| serde_json::json!({
            "path": path.to_string_lossy(),
            "line": tab.cursor_line,
            "col": tab.cursor_col,
            "language": tab.language_override,
            "crlf": tab.crlf,
            "encoding": encoding_state_name(tab.encoding),
            "unsavedContent": tab.dirty().then_some(tab.content.as_str()),
        }))).collect();
        let value = serde_json::json!({
            "version": 1,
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
            "rightFiles": right_files,
            "rightActiveFile": self.right_active_tab,
            "focusedEditorGroup": self.focused_editor_group,
            "welcomeVisible": self.tabs.iter().any(|tab| tab.welcome),
            "workspaceTrusted": self.workspace_trusted,
            "launchConfigurationSelected": self.launch_configuration_selected,
            "breakpoints": breakpoints,
            "disabledBreakpoints": disabled_breakpoints,
            "breakpointConditions": breakpoint_conditions,
            "functionBreakpoints": self.function_breakpoints,
        });
        if let Ok(text) = serde_json::to_string_pretty(&value) { let _ = fs::write(file, text); }
    }

    fn sync_split_editor_documents(&mut self) {
        if !self.editor_split { return; }
        for left_index in 0..self.tabs.len() {
            for right_index in 0..self.right_tabs.len() {
                let same_document = self.tabs[left_index].path.is_some()
                    && self.tabs[left_index].path == self.right_tabs[right_index].path;
                if !same_document { continue; }
                let (content, saved) = if self.focused_editor_group == 1 {
                    (self.right_tabs[right_index].content.clone(), self.right_tabs[right_index].saved.clone())
                } else {
                    (self.tabs[left_index].content.clone(), self.tabs[left_index].saved.clone())
                };
                self.tabs[left_index].content = content.clone();
                self.tabs[left_index].saved = saved.clone();
                self.right_tabs[right_index].content = content;
                self.right_tabs[right_index].saved = saved;
            }
        }
    }

    fn swap_editor_groups(&mut self) {
        std::mem::swap(&mut self.tabs, &mut self.right_tabs);
        std::mem::swap(&mut self.active_tab, &mut self.right_active_tab);
        std::mem::swap(&mut self.editor_scroll, &mut self.right_editor_scroll);
        std::mem::swap(&mut self.editor_scroll_target, &mut self.right_editor_scroll_target);
    }

    fn record_tab_mru(&mut self) {
        self.tab_mru.retain(|index| *index != self.active_tab);
        self.tab_mru.insert(0, self.active_tab);
        self.tab_mru.truncate(30);
    }

    fn ctrl_tab_advance(&mut self, backward: bool) {
        if self.tabs.len() < 2 { return; }
        if !self.ctrl_tab_switcher {
            self.ctrl_tab_switcher = true;
            if self.tab_mru.iter().filter(|index| **index < self.tabs.len()).count() < 2 {
                self.tab_mru = (0..self.tabs.len()).collect();
                if let Some(position) = self.tab_mru.iter().position(|index| *index == self.active_tab) {
                    self.tab_mru.remove(position);
                    self.tab_mru.insert(0, self.active_tab);
                }
            } else {
                self.tab_mru.retain(|index| *index < self.tabs.len());
                if let Some(position) = self.tab_mru.iter().position(|index| *index == self.active_tab) {
                    self.tab_mru.remove(position);
                    self.tab_mru.insert(0, self.active_tab);
                }
            }
            self.ctrl_tab_selected = 1.min(self.tab_mru.len().saturating_sub(1));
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

    fn toggle_editor_split(&mut self) {
        self.editor_split = !self.editor_split;
        if self.editor_split {
            if self.right_tabs.is_empty() {
                self.right_tabs = self.tabs.clone();
                self.right_active_tab = self.active_tab;
                self.right_editor_scroll = self.editor_scroll;
                self.right_editor_scroll_target = self.editor_scroll_target;
            }
        } else {
            self.focused_editor_group = 0;
        }
    }

    fn refresh_files(&mut self) {
        self.tree = FileNode::read(&self.workspace);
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

    fn activate_extension_tree_view(&mut self, info: &crate::exthost::ExtensionInfo, view_id: &str) {
        let activation = true; // Contributed views implicitly activate their extension in VS Code.
        if activation { self.extension_host.start(info); }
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
        self.activate_language_extensions(&path);
        self.record_navigation();
        self.recent_files.retain(|recent| *recent != path);
        self.recent_files.insert(0, path.clone());
        self.recent_files.truncate(20);
        self.editor_focus_request = true;
        self.editor_cursor_restore = true;
        if let Some(index) = self.tabs.iter().position(|t| t.path.as_ref() == Some(&path)) {
            self.active_tab = index;
            return;
        }
        let new_tab = EditorTab::file(path);
        let replace_at = self.tabs.iter().position(|t| t.preview && !t.pinned && t.content == t.saved);
        if let Some(index) = replace_at {
            self.tabs[index] = new_tab;
            self.active_tab = index;
        } else {
            self.tabs.push(new_tab);
            self.active_tab = self.tabs.len() - 1;
        }
        if self.custom_setting("editor.detectIndentation", true) {
            let (size, spaces) = detect_indentation(&self.tabs[self.active_tab].content, self.tab_size);
            self.tab_size = size;
            self.insert_spaces = spaces;
        }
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

    fn draw_diff_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let Some(original) = tab.diff_original.clone() else { return; };
        let current = tab.content.clone();
        let rows = diff_rows(&original, &current);
        let old_lines: Vec<&str> = original.lines().collect();
        let new_lines: Vec<&str> = current.lines().collect();
        let lh = editor_line_height();
        let half = rect.width() / 2.0;
        let mid_x = rect.left() + half;
        let first_row = (self.editor_scroll / lh).floor().max(0.0) as usize;
        let scroll_rem = self.editor_scroll - first_row as f32 * lh;
        let wheel = ui.input(|input| input.smooth_scroll_delta.y);
        if wheel != 0.0 && rect.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default())) {
            self.editor_scroll = (self.editor_scroll - wheel).max(0.0);
        }
        ui.input(|input| {
            if input.key_pressed(Key::ArrowDown) { self.editor_scroll += lh; }
            if input.key_pressed(Key::ArrowUp) { self.editor_scroll = (self.editor_scroll - lh).max(0.0); }
            if input.key_pressed(Key::PageDown) { self.editor_scroll += lh * 20.0; }
            if input.key_pressed(Key::PageUp) { self.editor_scroll = (self.editor_scroll - lh * 20.0).max(0.0); }
            if input.key_pressed(Key::End) && input.modifiers.ctrl { self.editor_scroll = rows.len() as f32 * lh; }
            if input.key_pressed(Key::Home) && input.modifiers.ctrl { self.editor_scroll = 0.0; }
        });
        let mono_f = mono(12.5);
        let removed_bg = Color32::from_rgba_unmultiplied(0x8b, 0x34, 0x36, 45);
        let added_bg = Color32::from_rgba_unmultiplied(0x2e, 0x5a, 0x35, 45);
        let filler = Color32::from_rgb(0x18, 0x19, 0x1a);
        let gutter_w = 52.0;
        let body_top = rect.top();
        for side in 0..2 {
            let pane_left = if side == 0 { rect.left() } else { mid_x };
            let pane = Rect::from_min_max(Pos2::new(pane_left, body_top), Pos2::new(pane_left + half, rect.bottom()));
            let mut row_index = first_row;
            let mut y = body_top - scroll_rem;
            while y < rect.bottom() && row_index < rows.len() {
                let (lo, ro) = rows[row_index];
                let line_opt = if side == 0 { lo } else { ro };
                let num_opt = if side == 0 { lo } else { ro };
                let lines = if side == 0 { &old_lines } else { &new_lines };
                if let Some(li) = num_opt {
                    p.text(Pos2::new(pane.left() + gutter_w - 8.0, y + lh / 2.0), Align2::RIGHT_CENTER, format!("{}", li + 1), mono(11.0), FG_DIM());
                }
                if let Some(li) = line_opt {
                    let changed = if side == 0 { rows[row_index].1.is_none() || rows[row_index].0.is_none() } else { rows[row_index].0.is_none() || rows[row_index].1.is_none() };
                    if changed {
                        let bg = if side == 0 { removed_bg } else { added_bg };
                        p.rect_filled(Rect::from_min_size(Pos2::new(pane.left(), y), Vec2::new(pane.width(), lh)), CornerRadius::ZERO, bg);
                    }
                    let text = lines.get(li).copied().unwrap_or("");
                    p.text(Pos2::new(pane.left() + gutter_w + 8.0, y + lh / 2.0), Align2::LEFT_CENTER, text, mono_f.clone(), EDITOR_FG());
                    if changed {
                        // intra-line highlight: compare with adjacent counterpart row
                        let counterpart: Option<&str> = if side == 0 {
                            rows.get(row_index + 1).and_then(|(nlo, nro)| if nlo.is_none() { nro.and_then(|ni| new_lines.get(ni).copied()) } else { None })
                                .or_else(|| row_index.checked_sub(1).and_then(|pi| rows.get(pi)).and_then(|(plo, pro)| if plo.is_none() { pro.and_then(|ni| new_lines.get(ni).copied()) } else { None }))
                        } else {
                            row_index.checked_sub(1).and_then(|pi| rows.get(pi)).and_then(|(plo, pro)| if pro.is_none() { plo.and_then(|ni| old_lines.get(ni).copied()) } else { None })
                                .or_else(|| rows.get(row_index + 1).and_then(|(nlo, nro)| if nro.is_none() { nlo.and_then(|ni| old_lines.get(ni).copied()) } else { None }))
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
                                let char_w = ui.fonts_mut(|f| f.glyph_width(&mono_f, 'm'));
                                let hx = pane.left() + gutter_w + 8.0 + pre as f32 * char_w;
                                let hw = changed_chars as f32 * char_w;
                                let strong = if side == 0 { Color32::from_rgba_unmultiplied(0x9b, 0x3c, 0x3e, 90) } else { Color32::from_rgba_unmultiplied(0x3c, 0x7a, 0x46, 90) };
                                p.rect_filled(Rect::from_min_size(Pos2::new(hx, y + 1.0), Vec2::new(hw, lh - 2.0)), CornerRadius::ZERO, strong);
                                p.text(Pos2::new(pane.left() + gutter_w + 8.0, y + lh / 2.0), Align2::LEFT_CENTER, text, mono_f.clone(), EDITOR_FG());
                            }
                        }
                    }
                } else {
                    p.rect_filled(Rect::from_min_size(Pos2::new(pane.left(), y), Vec2::new(pane.width(), lh)), CornerRadius::ZERO, filler);
                }
                y += lh;
                row_index += 1;
            }
        }
        p.line_segment([Pos2::new(mid_x, rect.top()), Pos2::new(mid_x, rect.bottom())], Stroke::new(1.0, BORDER()));
    }

    fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to { return; }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if self.active_tab == from {
            self.active_tab = to;
        } else if from < self.active_tab && to >= self.active_tab {
            self.active_tab -= 1;
        } else if from > self.active_tab && to <= self.active_tab {
            self.active_tab += 1;
        }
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
            let dirty = !self.tabs[index].welcome && self.tabs[index].content != self.tabs[index].saved;
            if dirty {
                self.confirm_close = Some(index);
                return;
            }
            self.remove_tab(index);
        }
    }

    fn close_other_tabs(&mut self) {
        let active = self.active_tab;
        let active_key = self.tabs.get(active).map(|tab| (tab.path.clone(), tab.title.clone()));
        for index in (0..self.tabs.len()).rev() {
            if index != active && !self.tabs[index].pinned && (self.tabs[index].welcome || self.tabs[index].content == self.tabs[index].saved) {
                self.tabs.remove(index);
            }
        }
        if self.tabs.is_empty() { self.active_tab = 0; }
        else if let Some((path, title)) = active_key {
            self.active_tab = self.tabs.iter().position(|tab| tab.path == path && tab.title == title).unwrap_or(0);
        }
        if let Some(dirty) = self.tabs.iter().position(|tab| !tab.welcome && !tab.settings_ui && !tab.keybindings_ui && tab.content != tab.saved) {
            self.confirm_close = Some(dirty);
        }
    }

    fn close_all_editors(&mut self) {
        self.tabs.retain(|tab| tab.pinned || (!tab.welcome && tab.content != tab.saved));
        self.right_tabs.retain(|tab| tab.pinned || (!tab.welcome && tab.content != tab.saved));
        if self.right_tabs.is_empty() || self.tabs.is_empty() {
            if self.tabs.is_empty() && !self.right_tabs.is_empty() {
                std::mem::swap(&mut self.tabs, &mut self.right_tabs);
                self.active_tab = self.right_active_tab;
            }
            self.right_tabs.clear();
            self.editor_split = false;
        }
        if self.tabs.is_empty() { self.active_tab = 0; }
        else { self.active_tab = self.active_tab.min(self.tabs.len() - 1); }
        if let Some(dirty) = self.tabs.iter().position(|tab| !tab.welcome && !tab.settings_ui && !tab.keybindings_ui && tab.content != tab.saved) {
            self.confirm_close = Some(dirty);
        }
    }

    fn close_tabs_to_right(&mut self) {
        let active = self.active_tab;
        for index in (active + 1..self.tabs.len()).rev() {
            if !self.tabs[index].pinned && (self.tabs[index].welcome || self.tabs[index].content == self.tabs[index].saved) {
                self.tabs.remove(index);
            }
        }
    }

    fn remove_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            if let Some(path) = self.tabs[index].path.clone() {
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
                self.closed_files.truncate(30);
            }
            self.tabs.remove(index);
            if self.tabs.is_empty() {
                self.active_tab = 0;
            } else if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len() - 1;
            } else if index < self.active_tab {
                self.active_tab -= 1;
            }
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

    fn convert_indentation(&mut self, to_spaces: bool) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let trailing_newline = tab.content.ends_with('\n');
            let converted: Vec<String> = tab.content.lines().map(|line| {
                let indent_len = line.chars().take_while(|ch| matches!(ch, ' ' | '\t')).count();
                let indent: String = line.chars().take(indent_len).collect();
                let rest: String = line.chars().skip(indent_len).collect();
                let converted_indent = if to_spaces {
                    indent.chars().flat_map(|ch| if ch == '\t' { vec![' '; self.tab_size] } else { vec![ch] }).collect()
                } else {
                    let spaces = indent.chars().count();
                    format!("{}{}", "\t".repeat(spaces / self.tab_size), " ".repeat(spaces % self.tab_size))
                };
                format!("{converted_indent}{rest}")
            }).collect();
            tab.content = converted.join("\n");
            if trailing_newline && !tab.content.is_empty() { tab.content.push('\n'); }
            self.insert_spaces = to_spaces;
            self.save_user_settings();
        }
    }

    fn trim_trailing_whitespace(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.content = tab.content.lines().map(|line| line.trim_end()).collect::<Vec<_>>().join("\n");
            if tab.saved.ends_with('\n') && !tab.content.is_empty() { tab.content.push('\n'); }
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

    fn indent_active_line(&mut self, indent: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome || tab.settings_ui || tab.keybindings_ui { return; }
        let Some((start, _, line)) = Self::active_line_range(&tab.content, tab.cursor_line) else { return; };
        if indent {
            tab.content.insert_str(start, &" ".repeat(self.tab_size));
            tab.cursor_col += self.tab_size;
        } else {
            let removable = line.chars().take(self.tab_size).take_while(|ch| *ch == ' ').count();
            if removable > 0 {
                tab.content.replace_range(start..start + removable, "");
                tab.cursor_col = tab.cursor_col.saturating_sub(removable);
            } else if line.starts_with('\t') {
                tab.content.replace_range(start..start + 1, "");
                tab.cursor_col = tab.cursor_col.saturating_sub(1);
            }
        }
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

    fn indent_selection_lines(&mut self, indent: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome || tab.settings_ui || tab.keybindings_ui || tab.read_only { return; }
        let line_of_char = |target: usize| {
            let mut line = 0usize;
            for (index, ch) in tab.content.chars().enumerate() {
                if index >= target { break; }
                if ch == '\n' { line += 1; }
            }
            line
        };
        let start_line = if self.editor_selection_len > 0 { line_of_char(self.editor_selection_start) } else { tab.cursor_line };
        let mut end_line = if self.editor_selection_len > 0 { line_of_char(self.editor_selection_end) } else { tab.cursor_line };
        if end_line > start_line {
            let end_col = tab.content.lines().nth(end_line).map(|_| {
                let line_start_chars: usize = tab.content.lines().take(end_line).map(|line| line.chars().count() + 1).sum();
                self.editor_selection_end.saturating_sub(line_start_chars)
            }).unwrap_or(0);
            if end_col == 0 { end_line -= 1; }
        }
        for line_index in (start_line..=end_line).rev() {
            let Some((start, _, line)) = Self::active_line_range(&tab.content, line_index) else { continue; };
            if indent {
                tab.content.insert_str(start, &" ".repeat(self.tab_size));
                if line_index == tab.cursor_line { tab.cursor_col += self.tab_size; }
            } else {
                let removable = line.chars().take(self.tab_size).take_while(|ch| *ch == ' ').count();
                if removable > 0 {
                    tab.content.replace_range(start..start + removable, "");
                    if line_index == tab.cursor_line { tab.cursor_col = tab.cursor_col.saturating_sub(removable); }
                } else if line.starts_with('\t') {
                    tab.content.replace_range(start..start + 1, "");
                    if line_index == tab.cursor_line { tab.cursor_col = tab.cursor_col.saturating_sub(1); }
                }
            }
        }
    }

    fn insert_line_relative(&mut self, below: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        if tab.welcome || tab.settings_ui || tab.keybindings_ui || tab.read_only { return; }
        let Some((start, end, line)) = Self::active_line_range(&tab.content, tab.cursor_line) else { return; };
        let indent: String = line.chars().take_while(|ch| *ch == ' ').collect();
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


    fn save_all(&mut self) {
        let mut saved_documents = Vec::new();
        for tab in &mut self.tabs {
            if !tab.welcome && tab.content != tab.saved {
                if let Some(path) = &tab.path {
                    if fs::write(path, encode_file_text(&tab.content, tab.crlf, tab.encoding)).is_ok() {
                        tab.saved = tab.content.clone();
                        saved_documents.push((path.clone(), tab.content.clone(), path_lsp_language(path).unwrap_or("plaintext")));
                    }
                }
            }
        }
        for (path, text, language) in saved_documents {
            self.extension_host.broadcast(&serde_json::json!({"type":"documentSaved","file":path.to_string_lossy(),"text":text,"language":language}));
        }
        self.status_save_flash = 1.0;
    }

    fn custom_setting(&self, id: &str, default: bool) -> bool {
        *self.custom_settings.get(id).unwrap_or(&default)
    }

    fn save_active(&mut self) {
        let settings_file = Self::settings_file();
        let mut settings_changed = false;
        if self.format_on_save { self.format_active_document(); }
        if self.insert_spaces {
            let spaces = " ".repeat(self.tab_size);
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                if tab.content.contains('\t') {
                    tab.content = tab.content.replace('\t', &spaces);
                    tab.saved = tab.saved.replace('\t', &spaces);
                }
            }
        }
        self.git_status_dirty = true;
        let trim_trailing = self.custom_setting("files.trimTrailingWhitespace", false);
        let insert_final = self.custom_setting("files.insertFinalNewline", true);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.path.is_none() && !tab.welcome {
                let path = self.workspace.join(format!("{}.txt", tab.title));
                tab.path = Some(path);
                tab.title = tab.path.as_ref().unwrap().file_name().unwrap_or_default().to_string_lossy().to_string();
            }
            if trim_trailing {
                tab.content = tab.content.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
                if tab.saved.ends_with('\n') || tab.content.ends_with('\n') { tab.content.push('\n'); }
            }
            if insert_final && !tab.content.is_empty() && !tab.content.ends_with('\n') {
                tab.content.push('\n');
            }
            if let Some(path) = tab.path.clone() {
                if fs::write(&path, encode_file_text(&tab.content, tab.crlf, tab.encoding)).is_ok() {
                    tab.saved = tab.content.clone();
                    tab.modified_time = fs::metadata(&path).and_then(|metadata| metadata.modified()).ok();
                    self.status_save_flash = 1.0;
                    settings_changed = settings_file.as_ref().is_some_and(|settings| settings == &path);
                    let language = path_lsp_language(&path).unwrap_or("plaintext");
                    let text = tab.content.clone();
                    let file = path.to_string_lossy().to_string();
                    self.extension_host.broadcast(&serde_json::json!({"type":"documentSaved","file":file,"text":text,"language":language}));
                    self.refresh_files();
                }
            }
        }
        if settings_changed { self.load_user_settings(); }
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
        for tab in &mut self.tabs {
            let Some(path) = tab.path.clone() else { continue; };
            let Ok(metadata) = fs::metadata(&path) else { continue; };
            let Ok(modified) = metadata.modified() else { continue; };
            if tab.modified_time == Some(modified) { continue; }
            let clean = tab.content == tab.saved;
            if clean {
                if let Ok(raw_content) = fs::read_to_string(&path) {
                    tab.crlf = raw_content.contains("\r\n");
                    let content = raw_content.replace("\r\n", "\n");
                    tab.content = content.clone();
                    tab.saved = content;
                    tab.extra_cursors.clear();
                    tab.extra_selections.clear();
                }
            }
            tab.modified_time = Some(modified);
            changed_paths.push(path.clone());
            tree_changed = true;
        }
        let signature = self.workspace_tree_signature();
        if self.workspace_tree_signature.is_some_and(|old| old != signature) { tree_changed = true; }
        self.workspace_tree_signature = Some(signature);
        for path in changed_paths {
            self.extension_host.broadcast(&serde_json::json!({"type":"fileSystemEvent","kind":"change","file":path.to_string_lossy()}));
        }
        if tree_changed { self.refresh_files(); }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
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
                        self.snippet_tabstop_index -= 2;
                    }
                    ctx.input_mut(|input| {
                        if input.events.get(event_index).is_some() { input.events[event_index] = egui::Event::Text(String::new()); }
                    });
                    break;
                }
            }
        }
        if self.editor_focused && self.snippet_tabstops.is_empty() {
            let events = ctx.input(|i| i.events.clone());
            for (event_index, event) in events.iter().enumerate() {
                if let egui::Event::Key { key: Key::Tab, pressed: true, repeat: false, modifiers, .. } = event {
                    if modifiers.ctrl || modifiers.alt || modifiers.command { continue; }
                    if modifiers.shift || self.editor_selection_len > 0 {
                        self.indent_selection_lines(!modifiers.shift);
                        ctx.input_mut(|input| {
                            if input.events.get(event_index).is_some() { input.events[event_index] = egui::Event::Text(String::new()); }
                        });
                        break;
                    }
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
        let mut suppress_backspace = None;
        if self.editor_focused && !self.command_palette {
            let events = ctx.input(|i| i.events.clone());
            for (event_index, event) in events.iter().enumerate() {
                if let egui::Event::Key { key: Key::Backspace, pressed: true, repeat: false, modifiers, .. } = event {
                    if !modifiers.is_none() || suppress_backspace.is_some() { continue; }
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        if tab.read_only || tab.welcome || tab.settings_ui || tab.keybindings_ui || self.editor_selection_len > 0 { continue; }
                        let cursor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
                        let bytes = tab.content.as_bytes();
                        if cursor > 0 && cursor < bytes.len() {
                            let pair = matches!((bytes[cursor - 1], bytes[cursor]), (b'(', b')') | (b'[', b']') | (b'{', b'}') | (b'\'', b'\'') | (b'"', b'"'));
                            if pair {
                                tab.content.replace_range(cursor - 1..cursor + 1, "");
                                let before_cursor = cursor - 1;
                                tab.cursor_line = tab.content[..before_cursor].matches('\n').count();
                                tab.cursor_col = tab.content[..before_cursor].rsplit('\n').next().map(|text| text.chars().count()).unwrap_or(0);
                                suppress_backspace = Some(event_index);
                            }
                        }
                    }
                }
            }
        }
        if let Some(event_index) = suppress_backspace {
            ctx.input_mut(|input| {
                if input.events.get(event_index).is_some() { input.events[event_index] = egui::Event::Text(String::new()); }
            });
        }
        let mut replacement_text: Option<(usize, String)> = None;
        if self.editor_focused && !self.command_palette {
            let events = ctx.input(|i| i.events.clone());
            if let Some(tab) = self.tabs.get(self.active_tab) {
                if !tab.read_only && !tab.welcome && !tab.settings_ui && !tab.keybindings_ui {
                    for (event_index, event) in events.iter().enumerate() {
                        if let egui::Event::Text(text) = event {
                            let mut chars = text.chars();
                            if let Some(ch) = chars.next() {
                                if chars.next().is_none() && replacement_text.is_none() {
                                    let mut close = match ch { '(' => ')', '[' => ']', '{' => '}', '"' => '"', '\'' if matches!(Self::syntax_extension_for(tab).as_str(), "py" | "js" | "ts" | "css") => '\'', _ => '\0' };
                                    let mut insertion = close;
                                    if ch == '*' && matches!(Self::syntax_extension_for(tab).as_str(), "rs" | "js" | "ts" | "json" | "toml" | "css" | "c" | "cpp" | "h") {
                                        let cursor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
                                        if cursor > 0 && tab.content.as_bytes().get(cursor - 1) == Some(&b'/') {
                                            close = '/';
                                            insertion = '*';
                                        }
                                    }
                                    if close != '\0' {
                                        if self.editor_selection_len > 0 {
                                            let selected: String = tab.content.chars().skip(self.editor_selection_start).take(self.editor_selection_len).collect();
                                            replacement_text = Some((event_index, if insertion == '*' { format!("{ch}{selected}*/") } else { format!("{ch}{selected}{close}") }));
                                        } else {
                                            replacement_text = Some((event_index, if insertion == '*' { format!("{ch}*/") } else { format!("{ch}{close}") }));
                                            self.auto_close_backtrack = 1;
                                        }
                                    } else if matches!(ch, ')' | ']' | '}' | '"') && self.editor_selection_len == 0 {
                                        let cursor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
                                        if tab.content.as_bytes().get(cursor) == Some(&(ch as u8)) {
                                            replacement_text = Some((event_index, String::new()));
                                            self.overtype_forward = 1;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some((event_index, text)) = replacement_text {
            ctx.input_mut(|input| {
                if let Some(egui::Event::Text(target)) = input.events.get_mut(event_index) { *target = text; }
            });
        }
        let mut enter_edit: Option<(usize, String)> = None;
        if self.editor_focused && !self.command_palette && !self.completion_open {
            if let Some(tab) = self.tabs.get(self.active_tab) {
                if !tab.read_only && !tab.welcome && !tab.settings_ui && !tab.keybindings_ui {
                    let events = ctx.input(|i| i.events.clone());
                    for (event_index, event) in events.iter().enumerate() {
                        if let egui::Event::Key { key: Key::Enter, pressed: true, repeat: false, modifiers, .. } = event {
                            if modifiers.is_none() && enter_edit.is_none() {
                                let line = tab.content.lines().nth(tab.cursor_line).unwrap_or("");
                                let base_indent: String = line.chars().take_while(|ch| *ch == ' ').collect();
                                let mut indent = base_indent.clone();
                                let before: String = line.chars().take(tab.cursor_col).collect();
                                let opener = before.trim_end().chars().last().filter(|ch| matches!(ch, '{' | '[' | '('));
                                if opener.is_some() {
                                    indent.extend(std::iter::repeat(' ').take(self.tab_size));
                                }
                                let cursor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
                                let next = tab.content.as_bytes().get(cursor).copied().unwrap_or(0) as char;
                                let closes = matches!((opener.unwrap_or('\0'), next), ('{', '}') | ('[', ']') | ('(', ')'));
                                if closes {
                                    enter_edit = Some((event_index, format!("\n{indent}\n{base_indent}")));
                                    self.auto_close_backtrack = base_indent.chars().count() + 1;
                                } else {
                                    enter_edit = Some((event_index, format!("\n{indent}")));
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some((event_index, text)) = enter_edit {
            ctx.input_mut(|input| {
                if input.events.get(event_index).is_some() {
                    input.events[event_index] = egui::Event::Text(text);
                }
            });
        }
        let mut save = false;
        let mut save_all = false;
        let mut save_as = false;
        let mut keybindings = false;
        let mut zoom_delta = 0;
        let mut keyboard_hover = false;
        let mut zoom_reset = false;
        let mut chord_k = false;
        let mut swallow_chord_text = false;
        let mut palette = false;
        let mut menu_mnemonic: Option<&'static str> = None;
        let mut palette_command_mode = false;
        let mut sidebar = false;
        let mut panel = false;
        let mut close = false;
        let mut find = false;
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
        let mut fullscreen = false;
        let mut document_symbols = false;
        let keybinding_rules = user_keybinding_rules();
        let mut custom_commands = Vec::new();
        ctx.input(|input| {
            for event in &input.events {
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
                    if modifiers.ctrl && *key == Key::K && !modifiers.shift { chord_k = true; self.ctrl_k_at = Some(std::time::Instant::now()); }
                    if *key == Key::Enter && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.pinned = !tab.pinned; }
                        self.ctrl_k_at = None;
                    }
                    if *key == Key::S && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        if modifiers.ctrl { keybindings = true; } else { save_all = true; }
                    } else if modifiers.ctrl && modifiers.shift && *key == Key::S {
                        save_as = true;
                    } else if modifiers.ctrl && *key == Key::S {
                        save = true;
                    }
                    if *key == Key::F1 { palette = true; palette_command_mode = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::P { palette = true; palette_command_mode = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::O {
                        if self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) { self.open_folder_picker(); self.ctrl_k_at = None; }
                        else { self.open_file_picker(); }
                    }
                    if *key == Key::I && modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        keyboard_hover = true;
                    }
                    if *key == Key::M && !modifiers.shift && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        self.language_menu_open = true;
                        self.ctrl_k_at = None;
                    }
                    if (*key == Key::C || *key == Key::U) && modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        toggle_comment = true;
                    }
                    if *key == Key::Num0 && modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        self.fold_all_regions();
                        self.ctrl_k_at = None;
                    }
                    if *key == Key::J && modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        self.unfold_all_regions();
                        self.ctrl_k_at = None;
                    }
                    if *key == Key::X && modifiers.ctrl && !modifiers.shift && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        trim_whitespace = true;
                    }
                    if *key == Key::W && modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        self.close_all_editors();
                        self.ctrl_k_at = None;
                        swallow_chord_text = true;
                    }
                    if *key == Key::Z && !modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        self.toggle_zen_mode();
                        self.ctrl_k_at = None;
                        swallow_chord_text = true;
                    }
                    if *key == Key::R && modifiers.ctrl && self.ctrl_k_at.is_none() {
                        self.command_palette = true;
                        self.command_query.clear();
                        self.command_selected = 0;
                    }
                    if *key == Key::R && modifiers.ctrl && self.ctrl_k_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
                        self.watch_workspace_files();
                        self.refresh_files();
                        self.notify("Workbench reloaded");
                        self.ctrl_k_at = None;
                    }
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
                    if modifiers.ctrl && modifiers.alt && *key == Key::I { self.chat_visible = !self.chat_visible; }
                    if modifiers.ctrl && *key == Key::B { sidebar = true; }
                    if modifiers.ctrl && *key == Key::J { panel = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Backslash { self.jump_bracket_pending = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::Space {
                        if let Some(tab) = self.tabs.get(self.active_tab) {
                            if let Some(path) = tab.path.clone().filter(|path| path_lsp_language(path).is_some()) { self.pending_lsp_signature = Some((path, tab.cursor_line, tab.cursor_col)); }
                        }
                    }
                    else if modifiers.ctrl && *key == Key::Backslash { split_editor = true; }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::C && self.editor_focused && !self.terminal_focused && self.editor_selection_len == 0 { copy_empty_selection = Some(false); }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::X && self.editor_focused && !self.terminal_focused && self.editor_selection_len == 0 { copy_empty_selection = Some(true); }
                    if modifiers.ctrl && modifiers.shift && *key == Key::W { ctx.send_viewport_cmd(ViewportCommand::Close); }
                    else if modifiers.ctrl && *key == Key::W { close = true; }
                    if modifiers.ctrl && modifiers.shift && *key == Key::F {
                        find = true;
                        self.search_focus = true;
                        if let Some(text) = self.selected_editor_text() { self.search_query = text; }
                    }
                    if modifiers.ctrl && modifiers.shift && *key == Key::H { find = true; self.search_replace_focus = true; }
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
                            self.find_visible = true;
                            self.find_needs_focus = true;
                            if let Some(text) = self.selected_editor_text() {
                                self.find_query = text;
                                self.find_match_index = 0;
                            } else if let Some(tab) = self.tabs.get(self.active_tab) {
                                let word = word_at(&tab.content, tab.cursor_line, tab.cursor_col);
                                if !word.is_empty() { self.find_query = word; self.find_match_index = 0; }
                            }
                        }
                    }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::H { self.find_visible = true; self.find_replace_open = true; self.find_needs_focus = true; }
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
                        else if self.indentation_menu_open { self.indentation_menu_open = false; consumed_escape = true; }
                        else if self.encoding_menu_open { self.encoding_menu_open = false; consumed_escape = true; }
                        else if self.eol_menu_open { self.eol_menu_open = false; consumed_escape = true; }
                        else if self.language_menu_open { self.language_menu_open = false; consumed_escape = true; }
                        else if self.branch_menu_open { self.branch_menu_open = false; consumed_escape = true; }
                        self.editor_menu = None; self.tab_menu = None; self.explorer_menu = None;
                    }
                    if *key == Key::Escape && !consumed_escape && self.find_visible { self.find_visible = false; consumed_escape = true; }
                    else if *key == Key::Escape && !consumed_escape && self.command_palette {
                        if self.theme_picker {
                            crate::theme::apply_theme(&self.theme_before_picker.clone());
                            self.theme_picker = false;
                        }
                        self.command_palette = false;
                    }
                }
            }
        });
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
                "workbench.action.toggleSidebarVisibility" => sidebar = true,
                "workbench.action.togglePanel" => panel = true,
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
                "editor.action.jumpToBracket" => self.jump_bracket_pending = true,
                "editor.action.triggerSuggest" => { self.completion_open = true; self.completion_explicit = true; self.completion_selected = 0; }
                "editor.action.selectAll" => self.select_all_pending = true,
                "editor.action.clipboardCopyAction" => self.editor_copy_selection(false),
                "editor.action.clipboardCutAction" => self.editor_copy_selection(true),
                "editor.action.clipboardPasteAction" => self.editor_paste(),
                "undo" | "redo" => {
                    let undo = command == "undo";
                    ctx.input_mut(|input| input.events.push(egui::Event::Key { key: if undo { Key::Z } else { Key::Y }, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::CTRL }));
                }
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
                "editor.action.startFindAction" => { self.find_visible = true; self.find_needs_focus = true; }
                "editor.action.startFindReplaceAction" => { self.find_visible = true; self.find_replace_open = true; self.find_needs_focus = true; }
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
                "workbench.view.search" => { self.activity = Activity::Search; self.sidebar_visible = true; }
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
        if workspace_symbols {
            self.command_palette = true;
            self.command_query = "#".into();
            self.command_selected = 0;
        }
        if document_symbols {
            self.command_palette = true;
            self.command_query = "@".into();
            self.command_selected = 0;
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
        if palette {
            self.command_palette = !self.command_palette;
            self.command_selected = 0;
            self.command_query = if palette_command_mode { ">".into() } else { String::new() };
        }
        if let Some(menu) = menu_mnemonic { self.open_menu = Some(menu); self.mark_popup_open(ctx); }
        if chord_k { self.ctrl_k_at = Some(std::time::Instant::now()); }
        if swallow_chord_text {
            ctx.input_mut(|i| i.events.retain(|event| !matches!(event, egui::Event::Text(text) if text.len() == 1 && !text.chars().next().unwrap().is_control())));
        }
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
        if find { self.activity = Activity::Search; self.sidebar_visible = true; }
        if new_file {
            self.untitled_count += 1;
            self.tabs.push(EditorTab::untitled(self.untitled_count));
            self.active_tab = self.tabs.len() - 1;
        }
        if explorer { self.activity = Activity::Explorer; self.sidebar_visible = true; }
        if extensions { self.activity = Activity::Extensions; self.sidebar_visible = true; }
        if source_control { self.activity = Activity::SourceControl; self.sidebar_visible = true; }
        if run_view { self.activity = Activity::Run; self.sidebar_visible = true; }
        if terminal_toggle {
            self.panel_visible = !self.panel_visible;
            self.bottom_tab = 3;
            self.terminal_focused = self.panel_visible;
            if self.panel_visible { self.terminal_explicitly_closed = false; }
        }
        if let Some(tab) = bottom_panel_tab { self.panel_visible = true; self.bottom_tab = tab; }
        if next_tab && !self.tabs.is_empty() { self.active_tab = (self.active_tab + 1) % self.tabs.len(); self.record_tab_mru(); }
        if previous_tab && !self.tabs.is_empty() { self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len(); self.record_tab_mru(); }
        if self.ctrl_tab_switcher && !ctx.input(|i| i.modifiers.ctrl) {
            let target = self.ctrl_tab_selected;
            self.ctrl_tab_switcher = false;
            if target < self.tabs.len() && target != self.active_tab {
                self.active_tab = target;
                self.record_tab_mru();
                self.editor_focus_request = true;
            }
        }
        self.tab_mru.retain(|index| *index < self.tabs.len());
        if trim_whitespace { self.trim_trailing_whitespace(); }
        if block_comment { self.toggle_block_comment(); }
        if toggle_comment { self.toggle_active_line_comment(); }
        if delete_line { self.delete_active_line(); }
        if insert_line_below { self.insert_line_relative(true); }
        if insert_line_above { self.insert_line_relative(false); }
        if let Some(cut) = copy_empty_selection { self.copy_active_line_to_clipboard(cut); }
        if indent_line { self.indent_active_line(true); }
        if outdent_line { self.indent_active_line(false); }
        if let Some(direction) = copy_line { self.copy_active_line(direction); }
        if find_direction != 0 && self.find_visible { self.jump_to_find_match(find_direction); }
        if navigate_history != 0 { self.navigate_history(navigate_history); }
        if toggle_word_wrap { self.word_wrap = !self.word_wrap; self.save_user_settings(); }
        if split_editor { self.toggle_editor_split(); }
        if fullscreen {
            let enabled = !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(enabled));
        }
        if let Some(direction) = move_line { self.move_active_line(direction); }
        if settings { self.open_settings(); }
        if go_line { self.command_palette = true; self.command_query = ":".into(); self.command_selected = 0; }
        if let Some(index) = tab_number {
            if index == 0 { self.focused_editor_group = 0; }
            if index == 1 && self.editor_split { self.focused_editor_group = 1; }
        }
    }

    fn hover_response(ui: &mut Ui, rect: Rect, salt: &str) -> Response {
        ui.interact(rect, ui.id().with(salt), Sense::click())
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
            "layout-1" => "Toggle Primary Side Bar",
            "layout-2" => "Toggle Panel",
            "layout-3" => "Toggle Chat",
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
        let fill = if primary { mix(BUTTON(), BUTTON_HOVER(), t) } else { mix(PANEL_ALT(), HOVER(), t) };
        ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
        if !primary {
            ui.painter().rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        }
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font(11.5), if primary { Color32::WHITE } else { FG() });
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
        if status_visible { self.draw_statusbar(ui, Rect::from_min_max(Pos2::new(rect.left(), status_y), rect.max)); }
        self.draw_debug_toolbar(ui, content);
        self.draw_menu_overlay(ui, rect);
        self.draw_command_palette(ui, rect);
        self.draw_ctrl_tab_switcher(ui, rect);
        self.draw_editor_context_menu(ui, rect);
        self.draw_confirm_close(ui, rect);
        self.draw_confirm_replace_all(ui, rect);
        self.draw_confirm_discard(ui, rect);
        self.draw_confirm_git_sync(ui, rect);
        self.draw_breakpoint_condition_dialog(ui, rect);
        ui.ctx().animate_bool(ui.id().with("rename-dialog"), self.renaming_path.is_some());
        ui.ctx().animate_bool(ui.id().with("folder-dialog"), self.folder_dialog_open);
        ui.ctx().animate_bool(ui.id().with("about-dialog"), self.about_open);
        ui.ctx().animate_bool(ui.id().with("trust-dialog"), self.trust_dialog_open);
        ui.ctx().animate_bool(ui.id().with("keybinding-edit-dialog"), self.keybinding_edit.is_some());
        ui.ctx().animate_bool(ui.id().with("replace-all-dialog"), self.confirm_replace_all);
        ui.ctx().animate_bool(ui.id().with("git-sync-dialog"), self.confirm_git_sync);
        ui.ctx().animate_bool(ui.id().with("breakpoint-condition-dialog"), self.breakpoint_condition_edit.is_some());
        self.draw_rename_dialog(ui, rect);
        self.draw_symbol_rename(ui, rect);
        self.draw_code_actions(ui, rect);
        self.draw_peek_definition(ui, rect);
        self.draw_color_picker(ui, rect);
        self.draw_breadcrumb_file_menu(ui, rect);
        self.draw_tab_menu(ui, rect);
        self.draw_folder_dialog(ui, rect);
        self.draw_keybinding_edit_modal(ui, rect);
        self.draw_about_dialog(ui, rect);
        self.draw_trust_dialog(ui, rect);
        self.draw_language_menu(ui, rect);
        self.draw_encoding_menu(ui, rect);
        self.draw_eol_menu(ui, rect);
        self.draw_indentation_menu(ui, rect);
        self.draw_task_picker(ui, rect);
        self.draw_extension_ui_requests(ui, rect);
        self.draw_notifications(ui, rect);
        self.draw_notification_center(ui, rect);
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

    fn draw_titlebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let focused = ui.input(|i| i.viewport().focused).unwrap_or(true);
        p.rect_filled(rect, CornerRadius::ZERO, if focused { BG() } else { EDITOR_BG() });

        let drag = ui.interact(rect, ui.id().with("title-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!ui.input(|i| i.viewport().maximized.unwrap_or(false))));
        }

        let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(17.0));
        if self.logo_texture.is_none() {
            if let Ok(image) = image::load_from_memory(CODE_ICON_PNG) {
                let rgba = image.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                self.logo_texture = Some(ui.ctx().load_texture(
                    "vscode-logo",
                    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        if let Some(texture) = &self.logo_texture {
            p.image(
                texture.id(),
                icon_rect,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        let menus = ["File", "Edit", "Selection", "View", "Go", "Run", "..."];
        let menu_centers = [54.0, 94.0, 152.0, 213.0, 253.0, 291.0, 331.0];
        for (menu_index, name) in menus.iter().enumerate() {
            let width = match *name { "Selection" => 58.0, "File" | "Edit" | "View" => 38.0, "Go" | "Run" => 34.0, _ => 26.0 };
            let item = Rect::from_center_size(Pos2::new(rect.left() + menu_centers[menu_index], rect.center().y), Vec2::new(width, rect.height()));
            let response = Self::hover_response(ui, item, &format!("menu-{name}"));
            let open = self.open_menu == Some(name);
            if response.hovered() || open {
                p.rect_filled(item.shrink2(Vec2::new(2.0, 5.0)), CornerRadius::same(4), HOVER());
            }
            p.text(Pos2::new(item.center().x, item.center().y - 1.5), Align2::CENTER_CENTER, name, font(11.5), if open { FG() } else { FG_DIM() });
            if response.clicked() {
                self.open_menu = if open { None } else { Some(name) };
                if self.open_menu.is_some() { self.mark_popup_open(ui.ctx()); }
            }
        }

        // VS Code's command center is a wide, left-aligned breadcrumb field.
        // At 1440px its outer border is exactly x472..1019, y6..29.
        let center_left = rect.left() + 472.0;
        let center_right = (rect.right() - 420.0).max(center_left + 260.0);
        let center_rect = Rect::from_min_max(
            Pos2::new(center_left, rect.top() + 6.0),
            Pos2::new(center_right, rect.top() + 30.0),
        );
        p.rect_filled(center_rect, CornerRadius::same(5), BG());
        p.rect_stroke(center_rect, CornerRadius::same(5), Stroke::new(1.0, Color32::from_rgb(0x2e, 0x30, 0x31)), StrokeKind::Inside);
        let cc = ui.interact(center_rect, ui.id().with("command-center"), Sense::click());
        if cc.clicked() {
            self.command_palette = true;
            self.command_selected = 0;
        }
        let mut title_x = center_rect.left() + 12.0;
        for ch in self.workspace_name.chars() {
            p.text(Pos2::new(title_x, center_rect.center().y - 1.5), Align2::LEFT_CENTER, ch.to_string(), font(11.5), FG_DIM());
            title_x += ui.fonts_mut(|f| f.glyph_width(&font(11.5), ch)) + 0.82;
        }
        p.line_segment(
            [center_rect.right_center() + Vec2::new(-57.0, -7.0), center_rect.right_center() + Vec2::new(-57.0, 7.0)],
            Stroke::new(1.0, Color32::from_rgb(0x2e, 0x30, 0x31)),
        );
        p.text(center_rect.right_center() + Vec2::new(-36.0, 0.0), Align2::CENTER_CENTER, icons::CHAT_SPARKLE.to_string(), font(14.0), FG_DIM());
        p.text(center_rect.right_center() + Vec2::new(-14.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
        for (i, icon) in [icons::ARROW_LEFT, icons::ARROW_RIGHT].iter().enumerate() {
            let center = Pos2::new(center_rect.left() - 46.0 + i as f32 * 22.0, rect.center().y);
            let r = Rect::from_center_size(center, Vec2::splat(20.0));
            if Self::draw_icon_button(ui, r, *icon, &format!("nav-{i}"), false) {
                self.navigate_history(if i == 0 { -1 } else { 1 });
            }
        }

        let controls_w = 32.0 * 3.0;
        let right = rect.right() - controls_w;
        // Sign-in button and the small agent/code action before it.
        let sign_rect = Rect::from_min_size(Pos2::new(rect.left() + 1052.0, rect.top() + 7.0), Vec2::new(59.0, 22.0));
        if Self::text_button(ui, sign_rect, "Sign In", "sign-in", true) {
            self.command_palette = true;
        }
        p.text(Pos2::new(sign_rect.left() - 18.0, rect.center().y), Align2::CENTER_CENTER, icons::VSCODE.to_string(), font(14.0), FG_DIM());

        let layout_icons = [icons::LAYOUT, icons::LAYOUT_SIDEBAR_LEFT, icons::LAYOUT_PANEL, icons::LAYOUT_SIDEBAR_RIGHT];
        for (i, icon) in layout_icons.iter().enumerate() {
            let center_x = rect.left() + 1251.0 + i as f32 * 26.0;
            let r = Rect::from_center_size(Pos2::new(center_x, rect.center().y), Vec2::splat(24.0));
            if Self::draw_icon_button(ui, r, *icon, &format!("layout-{i}"), false) {
                match i {
                    1 => self.sidebar_visible = !self.sidebar_visible,
                    2 => self.panel_visible = !self.panel_visible,
                    3 => self.chat_visible = !self.chat_visible,
                    _ => {}
                }
            }
        }

        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let maximize_icon = if maximized { icons::CHROME_RESTORE } else { icons::CHROME_MAXIMIZE };
        for (i, (icon, action)) in [(icons::CHROME_MINIMIZE, 0), (maximize_icon, 1), (icons::CHROME_CLOSE, 2)].iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(right + i as f32 * 32.0, rect.top()), Vec2::new(32.0, rect.height() - 1.0));
            let response = Self::hover_response(ui, r, &format!("window-{i}"));
            if response.hovered() {
                p.rect_filled(r, CornerRadius::ZERO, if *action == 2 { Color32::from_rgb(0xe8, 0x11, 0x23) } else { HOVER() });
            }
            let col = if response.hovered() && *action == 2 { Color32::WHITE } else { FG_DIM() };
            let c = r.center();
            match action {
                0 => { p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], Stroke::new(1.0, col)); }
                1 => {
                    if maximized { p.text(c + Vec2::new(0.0, 0.5), Align2::CENTER_CENTER, maximize_icon.to_string(), font(11.0), col); }
                    else { p.rect_stroke(Rect::from_center_size(c, Vec2::splat(9.0)), CornerRadius::ZERO, Stroke::new(1.0, col), StrokeKind::Inside); }
                }
                _ => {
                    p.line_segment([c + Vec2::new(-4.5, -4.5), c + Vec2::new(4.5, 4.5)], Stroke::new(1.0, col));
                    p.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, -4.5)], Stroke::new(1.0, col));
                }
            }
            let _ = icon;
            if response.clicked() {
                match action {
                    0 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                    1 => ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!ui.input(|i| i.viewport().maximized.unwrap_or(false)))),
                    _ => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                }
            }
        }
    }

    fn draw_info_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(0x36, 0x37, 0x38));
        p.text(rect.left_center() + Vec2::new(17.0, 0.0), Align2::CENTER_CENTER, icons::CIRCLE_SLASH.to_string(), font(13.0), ACCENT());
        p.text(rect.left_center() + Vec2::new(32.0, -1.5), Align2::LEFT_CENTER, "Restricted Mode is intended for safe code browsing. Trust this folder to enable all features.", font(12.0), FG());
        let manage_rect = Rect::from_min_size(Pos2::new(rect.left() + 586.0, rect.top() + 4.0), Vec2::new(58.0, rect.height() - 8.0));
        let manage_response = Self::hover_response(ui, manage_rect, "trust-manage");
        Self::paint_hover(ui, &manage_response, manage_rect, 2, 0x10);
        if manage_response.clicked() { self.trust_dialog_open = true; }
        let learn_rect = Rect::from_min_size(Pos2::new(rect.left() + 652.0, rect.top() + 4.0), Vec2::new(78.0, rect.height() - 8.0));
        let learn_response = Self::hover_response(ui, learn_rect, "trust-learn-more");
        Self::paint_hover(ui, &learn_response, learn_rect, 2, 0x10);
        if learn_response.clicked() {
            let _ = crate::quiet_command("xdg-open").arg("https://code.visualstudio.com/docs/editor/workspace-trust").spawn();
        }
        p.text(rect.left_center() + Vec2::new(591.0, -1.5), Align2::LEFT_CENTER, "Manage", font(12.0), FG_BRIGHT());
        p.text(rect.left_center() + Vec2::new(657.0, -1.5), Align2::LEFT_CENTER, "Learn More", font(12.0), FG_BRIGHT());
        p.line_segment([Pos2::new(rect.left() + 591.0, rect.top() + 18.0), Pos2::new(rect.left() + 638.0, rect.top() + 18.0)], Stroke::new(1.0, FG_BRIGHT()));
        p.line_segment([Pos2::new(rect.left() + 657.0, rect.top() + 18.0), Pos2::new(rect.left() + 723.0, rect.top() + 18.0)], Stroke::new(1.0, FG_BRIGHT()));
        let close_rect = Rect::from_center_size(rect.right_center() + Vec2::new(-20.0, 0.0), Vec2::splat(24.0));
        if Self::draw_icon_button(ui, close_rect, icons::CLOSE, "close-info", false) {
            self.info_visible = false;
        }
    }

    fn toggle_zen_mode(&mut self) {
        self.zen_mode = !self.zen_mode;
        if self.custom_setting("zenMode.fullScreen", true) { self.zen_fullscreen_request = true; }
    }

    fn toggle_centered_layout(&mut self) {
        self.centered_layout = !self.centered_layout;
    }

    fn draw_workbench(&mut self, ui: &mut Ui, rect: Rect) {
        let mut x = rect.left();
        let gap = FLOATING_PANEL_MARGIN;
        let surface_bottom = rect.bottom() - gap;
        if !self.zen_mode {
            let activity_rect = Rect::from_min_size(rect.min, Vec2::new(ACTIVITY_W, surface_bottom - rect.top()));
            self.draw_activity_bar(ui, activity_rect);
            x += ACTIVITY_W;
        }

        let sidebar_t = ui.ctx().animate_bool(ui.id().with("sidebar-visible"), self.sidebar_visible && !self.zen_mode);
        let sidebar_w = self.sidebar_width * sidebar_t;
        if sidebar_w > 0.5 {
            let side_rect = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(self.sidebar_width, surface_bottom - rect.top()));
            if sidebar_t > 0.92 {
                self.draw_sidebar(ui, side_rect);
            } else {
                ui.painter().rect_filled(Rect::from_min_size(side_rect.min, Vec2::new(sidebar_w, side_rect.height())), CornerRadius::ZERO, BG());
            }
            x += sidebar_w + gap;
        }

        let chat_t = ui.ctx().animate_bool(ui.id().with("chat-visible"), self.chat_visible && !self.zen_mode);
        let chat_w = self.chat_width * chat_t;
        if chat_w > 0.5 {
            let visual_width = (chat_w - 2.0 * gap).max(0.0);
            let chat_rect = Rect::from_min_max(
                Pos2::new(rect.right() - chat_w + gap, rect.top()),
                Pos2::new(rect.right() - gap, surface_bottom),
            );
            if chat_t > 0.92 {
                self.draw_chat(ui, chat_rect);
            } else {
                ui.painter().rect_filled(Rect::from_min_size(chat_rect.min, Vec2::new(visual_width, chat_rect.height())), CornerRadius::ZERO, BG());
            }
        }

        if sidebar_w > 4.0 {
            let sash = Rect::from_min_size(Pos2::new(x - 2.0, rect.top()), Vec2::new(5.0, rect.height()));
            let response = ui.interact(sash, ui.id().with("sidebar-sash"), Sense::drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if response.dragged() {
                self.sidebar_width = (self.sidebar_width + response.drag_delta().x).clamp(210.0, 480.0);
            }
        }
        if chat_w > 4.0 {
            let sash = Rect::from_min_size(Pos2::new(rect.right() - chat_w - 2.0, rect.top()), Vec2::new(5.0, rect.height()));
            let response = ui.interact(sash, ui.id().with("chat-sash"), Sense::drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if response.dragged() {
                self.chat_width = (self.chat_width - response.drag_delta().x).clamp(240.0, 520.0);
            }
        }

        let editor_right = rect.right() - chat_w;
        let panel_t = ui.ctx().animate_bool(ui.id().with("panel-visible"), self.panel_visible && !self.zen_mode);
        let bottom_panel_h = self.panel_height * panel_t;
        let panel_top = surface_bottom - bottom_panel_h;
        if bottom_panel_h > 4.0 {
            let sash = Rect::from_min_size(Pos2::new(x, panel_top - gap - 2.0), Vec2::new(editor_right - x, 5.0 + gap));
            let response = ui.interact(sash, ui.id().with("panel-sash"), Sense::drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if response.dragged() {
                self.panel_height = (self.panel_height - response.drag_delta().y).clamp(110.0, 420.0);
            }
        }
        let editor_bottom = if bottom_panel_h > 0.5 { panel_top - gap } else { surface_bottom };
        let mut editor_rect = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(editor_right, editor_bottom));
        if (self.centered_layout || (self.zen_mode && self.custom_setting("zenMode.centerLayout", true))) && editor_rect.width() > 1010.0 {
            let content_width = 980.0;
            let left = editor_rect.center().x - content_width * 0.5;
            editor_rect = Rect::from_min_max(Pos2::new(left, editor_rect.top()), Pos2::new(left + content_width, editor_rect.bottom()));
            ui.painter().line_segment([editor_rect.left_top(), editor_rect.left_bottom()], Stroke::new(1.0, BORDER()));
            ui.painter().line_segment([editor_rect.right_top(), editor_rect.right_bottom()], Stroke::new(1.0, BORDER()));
        }
        if self.editor_split {
            let left = Rect::from_min_max(editor_rect.min, Pos2::new(editor_rect.left() + editor_rect.width() * 0.5, editor_rect.bottom()));
            let right = Rect::from_min_max(Pos2::new(left.right(), editor_rect.top()), editor_rect.max);
            let focus_right = self.focused_editor_group == 1;
            if focus_right {
                self.swap_editor_groups();
                ui.push_id("editor-left", |ui| self.draw_editor_group(ui, left, 0));
                self.swap_editor_groups();
            } else {
                ui.push_id("editor-left", |ui| self.draw_editor_group(ui, left, 0));
            }
            ui.painter().line_segment([left.right_top(), left.right_bottom()], Stroke::new(1.0, BORDER()));
            if focus_right {
                ui.push_id("editor-right", |ui| self.draw_editor_group(ui, right, 1));
            } else {
                self.swap_editor_groups();
                ui.push_id("editor-right", |ui| self.draw_editor_group(ui, right, 1));
                self.swap_editor_groups();
            }
        } else {
            self.draw_editor_group(ui, editor_rect, self.focused_editor_group);
        }
        if bottom_panel_h > 0.5 {
            let panel_rect = Rect::from_min_max(Pos2::new(x, panel_top), Pos2::new(editor_right, surface_bottom));
            if panel_t > 0.92 {
                self.draw_bottom_panel(ui, panel_rect);
            } else {
                ui.painter().rect_filled(panel_rect, CornerRadius::ZERO, BG());
            }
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
        ];
        for (i, (icon, activity, tooltip)) in items.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.top() + 4.0 + i as f32 * 44.0), Vec2::splat(36.0));
            let active = self.activity == *activity && self.sidebar_visible;
            let response = Self::hover_response(ui, r, &format!("activity-{i}")).on_hover_text(*tooltip);
            let t = ui.ctx().animate_bool(response.id.with("activity-active"), active);
            if t > 0.01 {
                p.rect_filled(r.shrink(2.0).translate(Vec2::new(2.0, 0.0)), CornerRadius::same(7), mix(BG(), ACTIVE(), t));
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 4.0, r.top() + 1.0), Vec2::new(1.0, r.height() - 2.0)), CornerRadius::ZERO, mix(BG(), HOVER(), t));
            }
            Self::paint_hover(ui, &response, r.shrink(2.0), 7, 0x10);
            p.text(r.center() + Vec2::new(2.0, 1.5), Align2::CENTER_CENTER, icon.to_string(), font(24.0), if active { FG_BRIGHT() } else { FG_DIM() });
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
            }
        }
        for (i, icon) in [icons::ACCOUNT, icons::SETTINGS_GEAR].iter().enumerate() {
            let top = rect.bottom() - 84.0 + i as f32 * 44.0;
            let r = Rect::from_min_size(Pos2::new(rect.left() + 6.0, top), Vec2::splat(36.0));
            if Self::draw_icon_button_sized(ui, r, *icon, &format!("activity-bottom-{i}"), false, 24.0) {
                if i == 1 { self.open_menu = Some("gear"); self.mark_popup_open(ui.ctx()); }
            }
        }
    }

    fn draw_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let radius = CornerRadius { nw: 0, ne: FLOATING_PANEL_RADIUS, sw: 0, se: FLOATING_PANEL_RADIUS };
        p.rect_filled(rect, radius, BG());
        p.rect_stroke(rect, radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        match self.activity {
            Activity::Explorer => self.draw_explorer(ui, rect),
            Activity::Search => self.draw_search_sidebar(ui, rect),
            Activity::SourceControl => self.draw_source_control_sidebar(ui, rect),
            Activity::Run => self.draw_run_sidebar(ui, rect),
            Activity::Extensions => self.draw_extensions_sidebar(ui, rect),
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
                            for variable in message.get("body").and_then(|body| body.get("variables")).and_then(serde_json::Value::as_array).into_iter().flatten().take(100) {
                                let name = variable.get("name").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                                let value = variable.get("value").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
                                variables.push((name, value));
                            }
                            self.debug_variables = variables;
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

    fn draw_run_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 16.0), Align2::LEFT_CENTER, "Run and Debug", bold(12.5), FG());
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
            if expanded && section == "Breakpoints" {
                p.text(Pos2::new(rect.right() - 22.0, y), Align2::RIGHT_CENTER, (self.breakpoints.values().map(HashSet::len).sum::<usize>() + self.function_breakpoints.len()).to_string(), font(10.5), FG_DIM());
            }
            y += 27.0;
            if expanded {
                match section {
                    "Variables" => {
                        if self.debug_variables.is_empty() {
                            p.text(Pos2::new(rect.left() + 34.0, y + 1.0), Align2::LEFT_CENTER, if self.debug_stopped { "No variables in scope" } else { "Variables are available when paused" }, font(10.5), FG_DIM());
                            y += 21.0;
                        } else {
                            for (name, value) in self.debug_variables.iter().take(10) {
                                p.text(Pos2::new(rect.left() + 34.0, y + 1.0), Align2::LEFT_CENTER, name, font(11.0), FG());
                                p.text(Pos2::new(rect.right() - 18.0, y + 1.0), Align2::RIGHT_CENTER, value.chars().take(22).collect::<String>(), mono(10.5), FG_DIM());
                                y += 20.0;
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

    fn draw_explorer(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 16.0), Align2::LEFT_CENTER, "Explorer", bold(11.0), FG());
        let more = Rect::from_center_size(Pos2::new(rect.right() - 19.0, rect.top() + 18.0), Vec2::splat(22.0));
        Self::draw_icon_button(ui, more, icons::ELLIPSIS, "explorer-more", false);

        let section_y = rect.top() + 37.0;
        p.text(Pos2::new(rect.left() + 17.0, section_y + 10.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(13.0), FG());
        p.text(Pos2::new(rect.left() + 33.0, section_y + 10.0), Align2::LEFT_CENTER, self.workspace_name.clone(), bold(11.5), FG());

        let toolbar = [icons::NEW_FILE, icons::NEW_FOLDER, icons::REFRESH, icons::COLLAPSE_ALL];
        for (i, icon) in toolbar.iter().enumerate() {
            let r = Rect::from_center_size(Pos2::new(rect.right() - 92.0 + i as f32 * 24.0, section_y + 10.0), Vec2::splat(20.0));
            if Self::draw_icon_button(ui, r, *icon, &format!("explorer-tool-{i}"), false) {
                match i {
                    0 => { self.creating_file = true; self.creating_folder = false; self.new_file_name.clear(); }
                    1 => { self.creating_file = true; self.creating_folder = true; self.new_file_name.clear(); }
                    2 => self.refresh_files(),
                    3 => self.expanded.retain(|p| p == &self.workspace),
                    _ => {}
                }
            }
        }

        let git_status_text = self.git_status();
        let mut git_badges: HashMap<String, (char, Color32)> = HashMap::new();
        for line in git_status_text.lines() {
            let path_text = line.get(3..).unwrap_or("").trim();
            if path_text.is_empty() { continue; }
            let x_status = line.chars().next().unwrap_or(' ');
            let y_status = line.chars().nth(1).unwrap_or(' ');
            let (badge, color) = if x_status == '?' || y_status == '?' { ('U', Color32::from_rgb(0x73, 0xc9, 0x91)) }
                else if x_status == 'D' || y_status == 'D' { ('D', Color32::from_rgb(0xf4, 0x87, 0x71)) }
                else if x_status == 'A' || y_status == 'A' { ('A', Color32::from_rgb(0x73, 0xc9, 0x91)) }
                else { ('M', Color32::from_rgb(0xe2, 0xc0, 0x8d)) };
            git_badges.insert(path_text.to_string(), (badge, color));
        }
        let mut rows = Vec::new();
        if self.expanded.contains(&self.workspace) {
            collect_rows(&self.tree, &self.expanded, 0, &mut rows);
        }
        let row_h = 22.0;
        let mut y = section_y + 22.0;
        if self.creating_file {
            let create_enter = ui.input(|i| i.key_pressed(Key::Enter));
            let input_rect = Rect::from_min_size(Pos2::new(rect.left() + 25.0, y + 1.0), Vec2::new(rect.width() - 38.0, 20.0));
            ui.scope_builder(UiBuilder::new().max_rect(input_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
                let edit = egui::TextEdit::singleline(&mut self.new_file_name)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .font(font(13.0))
                    .text_color(FG())
                    .desired_width(input_rect.width());
                let out = ui.add(edit);
                out.request_focus();
            });
            p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
            if create_enter && !self.new_file_name.trim().is_empty() {
                let path = self.workspace.join(self.new_file_name.trim());
                let created = if self.creating_folder {
                    fs::create_dir_all(&path).is_ok()
                } else {
                    fs::write(&path, "").is_ok()
                };
                if created {
                    self.refresh_files();
                    if self.creating_folder { self.expanded.insert(path); } else { self.open_file(path); }
                }
                self.creating_file = false;
                self.creating_folder = false;
            }
            y += row_h;
        }

        let active_path = self.tabs.get(self.active_tab).and_then(|t| t.path.clone());
        for row in rows {
            if y > rect.bottom() - 62.0 { break; }
            let row_rect = Rect::from_min_size(Pos2::new(rect.left() + 7.0, y), Vec2::new(rect.width() - 15.0, row_h));
            let selected = active_path.as_ref() == Some(&row.path);
            let response = Self::hover_response(ui, row_rect, &format!("row-{}", row.path.display()));
            if selected {
                p.rect_filled(row_rect, CornerRadius::same(4), Color32::from_rgb(0x36, 0x37, 0x38));
                p.rect_stroke(row_rect, CornerRadius::same(4), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
            } else {
                Self::paint_hover(ui, &response, row_rect, 4, 0x14);
            }
            let indent = 18.0 + row.depth as f32 * 14.0;
            if self.custom_setting("workbench.tree.renderIndentGuides", true) && row.depth > 0 {
                for guide in 1..=row.depth {
                    let x = row_rect.left() + 18.0 + (guide - 1) as f32 * 14.0;
                    p.line_segment([Pos2::new(x, row_rect.top() + 2.0), Pos2::new(x, row_rect.bottom() - 2.0)], Stroke::new(1.0, Color32::from_white_alpha(10)));
                }
            }
            if row.is_dir {
                let expanded = self.expanded.contains(&row.path);
                p.text(Pos2::new(row_rect.left() + indent, row_rect.center().y), Align2::CENTER_CENTER, if expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(10.5), FG_DIM());
                p.text(Pos2::new(row_rect.left() + indent + 15.0, row_rect.center().y), Align2::LEFT_CENTER, row.name.clone(), font(13.0), FG());
            } else {
                let (icon, icon_color) = file_icon(&row.name);
                p.text(Pos2::new(row_rect.left() + indent - 3.0, row_rect.center().y), Align2::CENTER_CENTER, icon.to_string(), seti_font(18.0), icon_color);
                let relative = row.path.strip_prefix(&self.workspace).unwrap_or(&row.path).to_string_lossy().replace('\\', "/");
                let git_badge = git_badges.get(&relative).copied();
                let problem_color = {
                    let mut worst: u64 = 0;
                    let mut result = None;
                    for source in [&self.lsp_diagnostics, &self.extension_diagnostics] {
                        if let Some(diagnostics) = source.get(&row.path) {
                            for (_, _, _, _, _, severity) in diagnostics {
                                if *severity == 1 { result = Some(Color32::from_rgb(0xf4, 0x87, 0x71)); worst = 1; break; }
                                if *severity == 2 && worst == 0 { worst = 2; result = Some(Color32::from_rgb(0xe5, 0xba, 0x7d)); }
                            }
                        }
                        if worst == 1 { break; }
                    }
                    result
                };
                let text_color = if selected { FG_BRIGHT() } else { problem_color.or(git_badge.map(|(_, color)| color)).unwrap_or(FG()) };
                p.text(Pos2::new(row_rect.left() + indent + 11.0, row_rect.center().y), Align2::LEFT_CENTER, row.name.clone(), font(13.0), text_color);
                if let Some((badge, color)) = git_badge {
                    p.text(row_rect.right_center() + Vec2::new(-9.0, 0.0), Align2::RIGHT_CENTER, badge.to_string(), bold(9.5), color);
                }
            }
            if response.clicked() {
                if row.is_dir {
                    if self.expanded.contains(&row.path) { self.expanded.remove(&row.path); } else { self.expanded.insert(row.path.clone()); }
                } else {
                    self.open_file(row.path.clone());
                }
            }
            if response.secondary_clicked() {
                self.explorer_menu = Some((row.path.clone(), response.interact_pointer_pos().unwrap_or(row_rect.center())));
            }
            y += row_h;
        }


        self.draw_extension_tree_views(ui, rect, &p, &mut y);

        let mut menu_action = None;
        if let Some((menu_path, menu_pos)) = self.explorer_menu.clone() {
            let menu_rect = Rect::from_min_size(menu_pos, Vec2::new(168.0, 192.0));
            p.rect_filled(menu_rect, CornerRadius::same(4), PANEL_ALT());
            p.rect_stroke(menu_rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
            for (i, (label, action)) in [
                ("Open", "open"),
                ("New File...", "new-file"),
                ("New Folder...", "new-folder"),
                ("Cut", "cut"),
                ("Copy", "copy"),
                ("Paste", "paste"),
                ("Rename...", "rename"),
                ("Delete", "delete"),
            ].iter().enumerate() {
                let item = Rect::from_min_size(Pos2::new(menu_rect.left() + 4.0, menu_rect.top() + 5.0 + i as f32 * 26.0), Vec2::new(menu_rect.width() - 8.0, 24.0));
                let response = Self::hover_response(ui, item, &format!("explorer-menu-{i}"));
                Self::paint_hover(ui, &response, item, 3, 0x18);
                p.text(item.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, *label, font(13.0), FG());
                if response.clicked() { menu_action = Some((menu_path.clone(), *action)); }
            }
            if ui.input(|i| i.pointer.any_click()) {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if !menu_rect.contains(pos) { self.explorer_menu = None; }
                }
            }
        }
        if let Some((path, action)) = menu_action {
            match action {
                "open" if path.is_file() => self.open_file(path),
                "new-file" => { self.creating_file = true; self.creating_folder = false; self.new_file_name.clear(); }
                "new-folder" => { self.creating_file = true; self.creating_folder = true; self.new_file_name.clear(); }
                "cut" => self.explorer_clipboard = Some((path, true)),
                "copy" => self.explorer_clipboard = Some((path, false)),
                "paste" => self.paste_explorer_clipboard(path),
                "rename" => {
                    self.rename_name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    self.renaming_path = Some(path);
                }
                "delete" => {
                    if path.is_dir() { let _ = fs::remove_dir_all(&path); } else { let _ = fs::remove_file(&path); }
                    if let Some(index) = self.tabs.iter().position(|tab| tab.path.as_ref() == Some(&path)) { self.close_tab(index); }
                    self.refresh_files();
                }
                _ => {}
            }
            self.explorer_menu = None;
        }

        let section_h = 28.0;
        let bottom_padding = 6.0;
        let outline_h = if self.outline_expanded { 160.0 } else { section_h };
        let timeline_h = if self.timeline_expanded { 104.0 } else { section_h };
        let outline = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - bottom_padding - timeline_h - outline_h), Vec2::new(rect.width(), outline_h));
        let timeline = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - bottom_padding - timeline_h), Vec2::new(rect.width(), timeline_h));
        hline(&p, rect, outline.top(), BORDER());
        let header = Rect::from_min_size(outline.min, Vec2::new(rect.width(), section_h));
        let response = Self::hover_response(ui, header, "outline-header");
        Self::paint_hover(ui, &response, header, 0, 0x10);
        if response.clicked() { self.outline_expanded = !self.outline_expanded; }
        p.text(header.left_center() + Vec2::new(16.0, 0.0), Align2::CENTER_CENTER, if self.outline_expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(10.5), FG_DIM());
        p.text(header.left_center() + Vec2::new(33.0, 0.0), Align2::LEFT_CENTER, "Outline", font(13.0), FG_DIM());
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
                        self.editor_scroll_target = Some((line_index as f32 * editor_line_height() - 95.0).max(0.0));
                    }
                    y += 19.0;
                }
            }
        }
        hline(&p, rect, timeline.top(), BORDER());
        let timeline_header = Rect::from_min_size(timeline.min, Vec2::new(rect.width(), section_h));
        let response = Self::hover_response(ui, timeline_header, "timeline-header");
        Self::paint_hover(ui, &response, timeline_header, 0, 0x10);
        if response.clicked() {
            self.timeline_expanded = !self.timeline_expanded;
            if self.timeline_expanded && self.timeline_cache.is_empty() {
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
        }
        p.text(timeline_header.left_center() + Vec2::new(16.0, 0.0), Align2::CENTER_CENTER, if self.timeline_expanded { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.to_string(), font(10.5), FG_DIM());
        p.text(timeline_header.left_center() + Vec2::new(33.0, 0.0), Align2::LEFT_CENTER, "Timeline", font(13.0), FG_DIM());
        if self.timeline_expanded {
            if self.timeline_cache.is_empty() {
                p.text(Pos2::new(rect.left() + 27.0, timeline_header.bottom() + 18.0), Align2::LEFT_CENTER, "No timeline entries", font(10.5), FG_DIM());
            } else {
                let mut open_revision = None;
                for (index, (hash, subject)) in self.timeline_cache.clone().iter().take(5).enumerate() {
                    let y = timeline_header.bottom() + 15.0 + index as f32 * 19.0;
                    let row = Rect::from_min_size(Pos2::new(rect.left() + 12.0, y - 9.0), Vec2::new(rect.width() - 24.0, 18.0));
                    let response = Self::hover_response(ui, row, &format!("timeline-{hash}"));
                    Self::paint_hover(ui, &response, row, 3, 0x10);
                    if response.clicked() { open_revision = Some(hash.clone()); }
                    p.text(Pos2::new(rect.left() + 25.0, y), Align2::CENTER_CENTER, icons::HISTORY.to_string(), font(10.5), FG_DIM());
                    p.text(Pos2::new(rect.left() + 43.0, y), Align2::LEFT_CENTER, format!("{} {}", subject.chars().take(29).collect::<String>(), hash), font(10.5), FG());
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

    fn paste_explorer_clipboard(&mut self, target: PathBuf) {
        let Some((source, cut)) = self.explorer_clipboard.clone() else { return; };
        let directory = if target.is_dir() { target } else { target.parent().unwrap_or(&self.workspace).to_path_buf() };
        let Some(name) = source.file_name() else { return; };
        let mut destination = directory.join(name);
        if destination == source { return; }
        if destination.exists() {
            let stem = destination.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let extension = destination.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            destination = directory.join(format!("{stem} copy{extension}"));
        }
        fn copy_recursive(source: &Path, destination: &Path) -> std::io::Result<()> {
            if source.is_dir() {
                fs::create_dir_all(destination)?;
                for entry in fs::read_dir(source)? {
                    let entry = entry?;
                    copy_recursive(&entry.path(), &destination.join(entry.file_name()))?;
                }
            } else {
                fs::copy(source, destination)?;
            }
            Ok(())
        }
        let ok = if cut {
            fs::rename(&source, &destination).is_ok()
        } else {
            !source.starts_with(&destination) && copy_recursive(&source, &destination).is_ok()
        };
        if ok {
            if cut { self.explorer_clipboard = None; }
            self.refresh_files();
        }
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
        let p = ui.painter().clone();
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, "Source Control", bold(12.5), FG());
        let status = self.git_status();
        if status.trim().is_empty() {
            p.text(Pos2::new(rect.left() + 16.0, rect.top() + 56.0), Align2::LEFT_CENTER, "No source control providers registered.", font(13.0), FG_DIM());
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
                let _ = crate::quiet_command("git").args(["add", "-A"]).current_dir(&self.workspace).output();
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
        p.text(Pos2::new(rect.left() + 16.0, input.bottom() + 47.0), Align2::LEFT_CENTER, format!("Changes  {changed}"), bold(11.0), FG_DIM());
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
                p.text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, subject.chars().take(42).collect::<String>(), font(13.0), FG());
                p.text(row.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, hash, font(9.5), FG_DIM());
                y += row_h;
            }
        }
    }

    fn draw_search_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.text(Pos2::new(rect.left() + 16.0, rect.top() + 18.0), Align2::LEFT_CENTER, "Search", bold(12.5), FG());
        let input = Rect::from_min_size(Pos2::new(rect.left() + 16.0, rect.top() + 40.0), Vec2::new(rect.width() - 32.0, 25.0));
        p.rect_filled(input, CornerRadius::same(2), BG());
        p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut self.search_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(13.0)).text_color(FG()).hint_text("Search"));
            if self.search_focus { response.request_focus(); self.search_focus = false; }
        });
        for (i, icon) in [icons::CASE_SENSITIVE, icons::WHOLE_WORD, icons::REGEX].iter().enumerate() {
            let r = Rect::from_center_size(Pos2::new(input.right() - 51.0 + i as f32 * 17.0, input.center().y), Vec2::splat(16.0));
            let active = match i { 0 => self.search_case_sensitive, 1 => self.search_whole_word, _ => self.search_regex };
            if Self::draw_icon_button_sized(ui, r, *icon, &format!("search-mode-{i}"), active, 10.0) {
                match i { 0 => self.search_case_sensitive = !self.search_case_sensitive, 1 => self.search_whole_word = !self.search_whole_word, _ => self.search_regex = !self.search_regex }
            }
        }
        let chev = Rect::from_min_size(Pos2::new(rect.left() + 2.0, input.top() + 3.0), Vec2::splat(15.0));
        let chev_open = self.search_replace_open;
        if Self::draw_icon_button_sized(ui, chev, if chev_open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, "search-replace-toggle", false, 10.0) {
            self.search_replace_open = !self.search_replace_open;
        }
        let replace_input = Rect::from_min_size(Pos2::new(input.left(), input.bottom() + 4.0), Vec2::new(input.width() - 76.0, 25.0));
        if self.search_replace_open {
        p.rect_filled(replace_input, CornerRadius::same(2), BG());
        p.rect_stroke(replace_input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(replace_input.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut self.replace_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(13.0)).text_color(FG()).hint_text("Replace"));
            if self.search_replace_focus { response.request_focus(); self.search_replace_focus = false; }
        });
        let replace_button = Rect::from_min_size(Pos2::new(replace_input.right() + 5.0, replace_input.top()), Vec2::new(71.0, 25.0));
        if Self::text_button(ui, replace_button, "Replace All", "replace-all", false) && !self.search_query.is_empty() {
            self.confirm_replace_all = true;
        }
        for (index, (label, value)) in [("files to include", 0usize), ("files to exclude", 1usize)].iter().enumerate() {
            let input = Rect::from_min_size(Pos2::new(replace_input.left(), replace_input.bottom() + 4.0 + index as f32 * 24.0), Vec2::new(replace_input.width() + 76.0, 20.0));
            p.rect_filled(input, CornerRadius::same(2), BG());
            p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
            ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(6.0, 1.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                let target = if *value == 0 { &mut self.search_include } else { &mut self.search_exclude };
                ui.add(egui::TextEdit::singleline(target).frame(Frame::NONE).margin(Margin::ZERO).font(font(10.5)).text_color(FG()).hint_text(*label));
            });
        }
        }
        let mut result_y = if self.search_replace_open { replace_input.bottom() + 68.0 } else { input.bottom() + 12.0 };
        if !self.search_query.is_empty() {
            let results = self.reference_results.clone().unwrap_or_else(|| self.search_files());
            p.text(Pos2::new(rect.left() + 16.0, result_y), Align2::LEFT_CENTER, format!("{} results in {} files", results.len(), results.iter().map(|r| r.0.clone()).collect::<HashSet<_>>().len()), font(13.0), FG_DIM());
            result_y += 21.0;
            let mut current_file: Option<PathBuf> = None;
            let mut shown = 0usize;
            for (path, line_no, line) in results.into_iter() {
                if shown >= 24 { break; }
                if current_file.as_ref() != Some(&path) {
                    current_file = Some(path.clone());
                    let header = Rect::from_min_size(Pos2::new(rect.left() + 6.0, result_y), Vec2::new(rect.width() - 12.0, 20.0));
                    let collapsed = self.search_collapsed.contains(&path);
                    let header_response = Self::hover_response(ui, header, &format!("search-group-{path:?}"));
                    Self::paint_hover(ui, &header_response, header, 3, 0x10);
                    if header_response.clicked() {
                        if collapsed { self.search_collapsed.remove(&path); } else { self.search_collapsed.insert(path.clone()); }
                    }
                    p.text(header.left_center() + Vec2::new(15.0, 0.0), Align2::CENTER_CENTER, if collapsed { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN }.to_string(), font(9.5), FG_DIM());
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let (icon, color) = file_icon(&name);
                    p.text(header.left_center() + Vec2::new(28.0, 0.0), Align2::CENTER_CENTER, icon.to_string(), seti_font(14.0), color);
                    p.text(header.left_center() + Vec2::new(43.0, 0.0), Align2::LEFT_CENTER, name.to_string(), bold(10.5), FG());
                    result_y += 20.0;
                }
                if self.search_collapsed.contains(&path) { continue; }
                let rr = Rect::from_min_size(Pos2::new(rect.left() + 8.0, result_y), Vec2::new(rect.width() - 16.0, 21.0));
                let response = Self::hover_response(ui, rr, &format!("search-result-{path:?}-{line_no}"));
                Self::paint_hover(ui, &response, rr, 3, 0x14);
                p.text(rr.left_center() + Vec2::new(48.0, 0.0), Align2::LEFT_CENTER, line_no.to_string(), font(10.0), FG_DIM());
                p.text(rr.left_center() + Vec2::new(78.0, 0.0), Align2::LEFT_CENTER, line.trim().chars().take(34).collect::<String>(), font(13.0), FG());
                if response.clicked() {
                    self.open_file(path.clone());
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        tab.cursor_line = line_no.saturating_sub(1);
                        tab.cursor_col = 0;
                        self.editor_scroll_target = Some((tab.cursor_line as f32 * editor_line_height() - 95.0).max(0.0));
                    }
                }
                result_y += 21.0;
                shown += 1;
            }
        }
    }

    fn replace_all_files(&mut self) {
        if self.search_query.is_empty() { return; }
        let source = if self.search_regex { self.search_query.clone() } else { regex::escape(&self.search_query) };
        let source = if self.search_whole_word { format!(r"\b(?:{source})\b") } else { source };
        let Some(re) = RegexBuilder::new(&source).case_insensitive(!self.search_case_sensitive).build().ok() else { return; };
        let replacement = self.replace_query.clone();
        let include = self.search_include.clone();
        let exclude = self.search_exclude.clone();
        let workspace = self.workspace.clone();
        fn walk(path: &Path, re: &regex::Regex, replacement: &str, include: &str, exclude: &str, workspace: &Path) {
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') || name == "target" || name == "node_modules" { continue; }
                    if p.is_dir() { walk(&p, re, replacement, include, exclude, workspace); }
                    else if p.is_file() && p.metadata().map(|m| m.len() < 512_000).unwrap_or(false) {
                        let relative = p.strip_prefix(workspace).unwrap_or(&p).to_string_lossy();
                        if (!include.is_empty() && !glob_pattern_match(include, &relative)) || (!exclude.is_empty() && glob_pattern_match(exclude, &relative)) { continue; }
                        if let Ok(text) = fs::read_to_string(&p) {
                            if re.is_match(&text) {
                                let _ = fs::write(&p, re.replace_all(&text, replacement).as_ref());
                            }
                        }
                    }
                }
            }
        }
        walk(&self.workspace, &re, &replacement, &include, &exclude, &workspace);
        self.refresh_files();
        for tab in &mut self.tabs {
            if let Some(path) = &tab.path {
                if tab.content != tab.saved {
                    tab.content = re.replace_all(&tab.content, replacement.as_str()).to_string();
                } else if let Ok(text) = fs::read_to_string(path) {
                    tab.content = text.clone();
                    tab.saved = text;
                }
            }
        }
    }

    fn search_files(&self) -> Vec<(PathBuf, usize, String)> {
        let mut lines = Vec::new();
        fn walk(path: &Path, out: &mut Vec<(PathBuf, usize, String)>) {
            if out.len() > 5_000 { return; }
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') || name == "target" || name == "node_modules" { continue; }
                    if p.is_dir() { walk(&p, out); }
                    else if p.is_file() && p.metadata().map(|m| m.len() < 512_000).unwrap_or(false) {
                        if let Ok(text) = fs::read_to_string(&p) {
                            for (i, line) in text.lines().enumerate() { out.push((p.clone(), i + 1, line.to_string())); }
                        }
                    }
                }
            }
        }
        walk(&self.workspace, &mut lines);
        let query = self.search_query.clone();
        let regex = if self.search_regex {
            RegexBuilder::new(&query).case_insensitive(!self.search_case_sensitive).build().ok()
        } else { None };
        lines.into_iter().filter(|(path, _, line)| {
            let relative = path.strip_prefix(&self.workspace).unwrap_or(path).to_string_lossy();
            if !self.search_include.is_empty() && !glob_pattern_match(&self.search_include, &relative) { return false; }
            if !self.search_exclude.is_empty() && glob_pattern_match(&self.search_exclude, &relative) { return false; }
            if let Some(re) = &regex { return re.is_match(line); }
            let (haystack, needle) = if self.search_case_sensitive { (line.clone(), query.clone()) } else { (line.to_lowercase(), query.to_lowercase()) };
            if !self.search_whole_word { return haystack.contains(&needle); }
            haystack.match_indices(&needle).any(|(index, _)| {
                let before = haystack[..index].chars().last();
                let after = haystack[index + needle.len()..].chars().next();
                let word = |c: Option<char>| c.map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false);
                !word(before) && !word(after)
            })
        }).take(101).collect()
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
        p.text(Pos2::new(input.right() - 14.0, input.center().y), Align2::CENTER_CENTER, icons::FILTER.to_string(), font(12.0), FG_DIM());
        p.text(Pos2::new(rect.right() - 38.0, rect.top() + 18.0), Align2::CENTER_CENTER, icons::REFRESH.to_string(), font(13.0), FG());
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
                            if info.activation_events.iter().any(|event| event == "*" || event == "onStartupFinished") { self.extension_host.start(&info); }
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
            if self.extension_results.is_empty() && self.extension_search_rx.is_none() && self.extension_search_query != "@popular" {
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
        if query_text.is_empty() {
            let installed_items: Vec<(MarketplaceExtension, bool)> = items.iter().filter(|(extension, default)| *self.extension_installed.get(extension.1.as_str()).unwrap_or(default)).cloned().collect();
            let popular_items: Vec<(MarketplaceExtension, bool)> = items.iter().filter(|(extension, default)| !*self.extension_installed.get(extension.1.as_str()).unwrap_or(default)).cloned().collect();
            if !installed_items.is_empty() { sections.push(("Installed", installed_items)); }
            if !popular_items.is_empty() { sections.push(("Popular", popular_items)); }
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
        let mut y = rect.top() + 74.0 - scroll;
        for (section, section_items) in sections {
            if !section.is_empty() {
                if y + 22.0 > rect.top() + 70.0 && y < rect.bottom() {
                    p.text(Pos2::new(rect.left() + 16.0, y + 10.0), Align2::LEFT_CENTER, section, bold(11.0), FG());
                    p.text(Pos2::new(rect.left() + 22.0, y + 10.0), Align2::RIGHT_CENTER, icons::CHEVRON_DOWN.to_string(), font(12.0), FG());
                }
                y += 24.0;
                total_height += 24.0;
            }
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
                    if id == "rust-lang.rust-analyzer" && !installed && self.lsp.is_none() && self.lsp_startup.is_none() {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let workspace = self.workspace.clone();
                        std::thread::spawn(move || { let _ = tx.send(LspClient::spawn(&workspace)); });
                        self.lsp_startup = Some(rx);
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

    fn draw_editor_group(&mut self, ui: &mut Ui, rect: Rect, group: usize) {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            if ui.input(|i| i.pointer.any_click()) && rect.contains(pos) {
                self.focused_editor_group = group;
                self.terminal_focused = false;
            }
        }
        let p = ui.painter().clone();
        let card_radius = CornerRadius::same(FLOATING_PANEL_RADIUS);
        p.rect_filled(rect, card_radius, EDITOR_BG());
        p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.left() + 4.0, rect.bottom())), CornerRadius::ZERO, Color32::from_rgb(0x19, 0x1a, 0x1b));
        p.rect_stroke(rect, card_radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let zen_tabs_hidden = self.zen_mode && self.custom_setting("zenMode.hideTabs", true);
        let eff_tab_h = if zen_tabs_hidden { 0.0 } else { TAB_H };
        let tabs_rect = Rect::from_min_size(rect.min + Vec2::new(4.0, 1.0), Vec2::new(rect.width() - 4.0, eff_tab_h - 1.0));
        if !zen_tabs_hidden {
        p.rect_filled(tabs_rect, CornerRadius::ZERO, PANEL_ALT());
        hline(&p, rect, tabs_rect.bottom() + 0.5, BORDER());
        vline(&p, rect, rect.left() + 4.5, BORDER());
        }

        let mut x = rect.left() + 4.0;
        let mut close_clicked = None;
        let mut activate = None;
        let mut reorder = None;
        let mut tab_menu_clicked = None;
        for index in 0..if zen_tabs_hidden { 0 } else { self.tabs.len() } {
            let width = (self.tabs[index].title.len() as f32 * 7.5 + 72.0).clamp(118.0, 196.0);
            let tr = Rect::from_min_size(Pos2::new(x, rect.top() + 1.0), Vec2::new(width, TAB_H - 1.0));
            let active = index == self.active_tab;
            if active {
                let radius = CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
                let active_rect = Rect::from_min_max(Pos2::new(tr.left(), tr.top()), Pos2::new(tr.right(), tr.bottom() - 1.0));
                p.rect_filled(active_rect, radius, EDITOR_BG());
                p.rect_stroke(active_rect, radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                // Active editor tabs merge into the editor: no bottom border across the interior.
                p.rect_filled(Rect::from_min_max(Pos2::new(active_rect.left() + 2.0, active_rect.bottom() - 2.0), Pos2::new(active_rect.right() - 2.0, active_rect.bottom())), CornerRadius::ZERO, EDITOR_BG());
            }
            let tooltip = self.tabs[index].path.as_ref().map(|path| path.to_string_lossy().to_string()).unwrap_or_else(|| self.tabs[index].title.clone());
            let response = ui.interact(tr, ui.id().with(format!("tab-{index}")), Sense::click_and_drag()).on_hover_text(tooltip);
            if !active {
                Self::paint_hover(ui, &response, tr, 0, 0x10);
            }
            let (icon, icon_color, icon_font) = if self.tabs[index].welcome { (icons::VSCODE, FG_DIM(), font(14.0)) } else { let (i, c) = file_icon(&self.tabs[index].title); (i, c, seti_font(18.0)) };
            p.text(Pos2::new(tr.left() + 16.0, tr.center().y), Align2::CENTER_CENTER, icon.to_string(), icon_font, icon_color);
            let title_font = if self.tabs[index].welcome { font(11.5) } else if self.tabs[index].preview { italic(13.5) } else { font(13.0) };
            let tab_path = self.tabs[index].path.clone();
            let tab_git_color = tab_path.as_ref().and_then(|path| {
                let relative = path.strip_prefix(&self.workspace).unwrap_or(path).to_string_lossy().to_string();
                self.git_status().lines().find_map(|line| {
                    let path_text = line.get(3..).unwrap_or("").trim();
                    if path_text != relative { return None; }
                    let x_status = line.chars().next().unwrap_or(' ');
                    let y_status = line.chars().nth(1).unwrap_or(' ');
                    if x_status == '?' || y_status == '?' || x_status == 'A' { Some(Color32::from_rgb(0x72, 0xc8, 0x91)) }
                    else if x_status == 'D' || y_status == 'D' { Some(Color32::from_rgb(0xf4, 0x87, 0x71)) }
                    else { Some(Color32::from_rgb(0xe5, 0xba, 0x7d)) }
                })
            });
            let tab_problem_color = tab_path.as_ref().and_then(|path| {
                let mut worst: u64 = 0;
                for source in [&self.lsp_diagnostics, &self.extension_diagnostics] {
                    if let Some(diagnostics) = source.get(path.as_path()) {
                        for (_, _, _, _, _, severity) in diagnostics {
                            if *severity == 1 { return Some(Color32::from_rgb(0xf4, 0x87, 0x71)); }
                            if *severity == 2 { worst = 2; }
                        }
                    }
                }
                if worst == 2 { Some(Color32::from_rgb(0xe5, 0xba, 0x7d)) } else { None }
            });
            let tab_fg = tab_problem_color.or(tab_git_color).unwrap_or(if active { FG_BRIGHT() } else { FG_DIM() });
            p.text(Pos2::new(tr.left() + 30.0, tr.center().y - 0.5), Align2::LEFT_CENTER, self.tabs[index].title.clone(), title_font, tab_fg);
            if self.tabs[index].pinned {
                p.text(Pos2::new(tr.right() - 34.0, tr.center().y), Align2::CENTER_CENTER, icons::PINNED.to_string(), font(10.0), FG_DIM());
            }
            let xr = Rect::from_center_size(Pos2::new(tr.right() - 17.0, tr.center().y), Vec2::splat(20.0));
            let close_response = Self::hover_response(ui, xr, &format!("close-tab-{index}"));
            if self.tabs[index].dirty() && !close_response.hovered() {
                p.circle_filled(Pos2::new(tr.right() - 17.0, tr.center().y), 4.0, FG_DIM());
            } else if active || response.hovered() || close_response.hovered() {
                Self::paint_hover(ui, &close_response, xr, 3, 0x18);
                p.text(xr.center(), Align2::CENTER_CENTER, icons::CLOSE.to_string(), font(12.0), FG_DIM());
                if close_response.clicked() { close_clicked = Some(index); }
            }
            if response.clicked() { activate = Some(index); }
            if response.middle_clicked() { close_clicked = Some(index); }
            if response.secondary_clicked() {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) { tab_menu_clicked = Some((index, pos)); }
            }
            if response.middle_clicked() { close_clicked = Some(index); }
            if response.drag_stopped() {
                let steps = (response.drag_delta().x / width).round() as isize;
                let target = (index as isize + steps).clamp(0, self.tabs.len() as isize - 1) as usize;
                reorder = Some((index, target));
            }
            x += width;
        }
        if let Some(index) = activate { self.active_tab = index; self.record_tab_mru(); }
        if let Some((from, to)) = reorder { self.move_tab(from, to); }
        if let Some(index) = close_clicked { self.close_tab(index); }
        if let Some(menu) = tab_menu_clicked { self.tab_menu = Some(menu); self.active_tab = menu.0; }

        // Markdown editor title actions: preview-to-side, preview, split editor, overflow.
        for (i, center_x) in if zen_tabs_hidden { [].as_slice() } else { [-104.0, -78.0, -52.0, -26.0].as_slice() }.iter().enumerate() {
            let r = Rect::from_center_size(Pos2::new(rect.right() + center_x, rect.top() + 16.0), Vec2::new(24.0, 24.0));
            let response = Self::hover_response(ui, r, &format!("editor-tool-{i}"));
            Self::paint_hover(ui, &response, r, 4, 0x18);
            if response.clicked() {
                if i <= 1 { self.preview_visible = !self.preview_visible; }
                if i == 2 { self.toggle_editor_split(); }
            }
            match i {
                0 => { p.text(r.center() + Vec2::new(0.0, 1.0), Align2::CENTER_CENTER, icons::OPEN_PREVIEW.to_string(), font(14.5), FG()); }
                1 => {
                    let c = r.center();
                    let outer = Rect::from_center_size(c, Vec2::new(14.0, 14.0));
                    let outer = outer.translate(Vec2::new(0.0, 0.5));
                    p.rect_stroke(outer, CornerRadius::same(2), Stroke::new(1.0, FG()), StrokeKind::Inside);
                    let top = Rect::from_min_size(outer.left_top() + Vec2::new(3.5, 3.5), Vec2::new(8.0, 3.5));
                    p.rect_stroke(top, CornerRadius::ZERO, Stroke::new(1.0, FG()), StrokeKind::Inside);
                    let small = Rect::from_min_size(outer.left_top() + Vec2::new(8.0, 8.0), Vec2::new(3.5, 3.5));
                    p.rect_stroke(small, CornerRadius::ZERO, Stroke::new(1.0, FG_DIM()), StrokeKind::Inside);
                    p.line_segment([outer.left_top() + Vec2::new(3.5, 9.0), outer.left_top() + Vec2::new(7.2, 9.0)], Stroke::new(1.0, FG()));
                    p.line_segment([outer.left_top() + Vec2::new(3.5, 11.0), outer.left_top() + Vec2::new(7.2, 11.0)], Stroke::new(1.0, FG_DIM()));
                }
                2 => { p.text(r.center() + Vec2::new(0.0, 1.0), Align2::CENTER_CENTER, icons::SPLIT_HORIZONTAL.to_string(), font(14.5), FG()); }
                _ => { p.text(r.center() + Vec2::new(0.0, 2.0), Align2::CENTER_CENTER, icons::ELLIPSIS.to_string(), font(15.0), FG()); }
            }
        }

        let crumb_rect = Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.top() + eff_tab_h + 1.0), Vec2::new(rect.width() - 1.0, CRUMB_H - 1.0));
        p.rect_filled(crumb_rect, CornerRadius::ZERO, EDITOR_BG());
        let settings_tab = self.tabs.get(self.active_tab).map(|t| t.settings_ui).unwrap_or(false);
        let keybindings_tab = self.tabs.get(self.active_tab).map(|t| t.keybindings_ui).unwrap_or(false);
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if !tab.welcome && !tab.settings_ui && !tab.keybindings_ui {
                let (icon, icon_color) = file_icon(&tab.title);
                p.text(crumb_rect.left_center() + Vec2::new(28.0, 0.0), Align2::CENTER_CENTER, icon.to_string(), seti_font(16.0), icon_color);
                let title_x = 44.0;
                p.text(crumb_rect.left_center() + Vec2::new(title_x, 0.0), Align2::LEFT_CENTER, tab.title.clone(), font(12.5), FG_DIM());
                let title_w = ui.fonts_mut(|f| f.layout_no_wrap(tab.title.clone(), font(12.5), FG_DIM()).size().x);
                let chev_x = title_x + title_w + 9.0;
                p.text(crumb_rect.left_center() + Vec2::new(chev_x, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_RIGHT.to_string(), font(10.0), FG_DIM());
                let crumb_parts: Vec<String> = tab.path.as_ref().and_then(|path| self.lsp_symbols.get(path)).map(|symbols| {
                    let mut chain: Vec<String> = Vec::new();
                    for (line, name, _kind, depth) in symbols.iter() {
                        if *line > tab.cursor_line { break; }
                        while chain.len() > *depth { chain.pop(); }
                        if chain.len() == *depth { chain.push(name.clone()); }
                    }
                    chain
                }).unwrap_or_default();
                if !crumb_parts.is_empty() {
                    let parts: Vec<&str> = crumb_parts.iter().map(|s| s.as_str()).collect();
                    let mut sym_x = chev_x + 14.0;
                    for (part_index, part) in parts.iter().enumerate() {
                        p.text(crumb_rect.left_center() + Vec2::new(sym_x, 0.0), Align2::LEFT_CENTER, *part, font(11.0), FG_DIM());
                        let part_w = ui.fonts_mut(|f| f.layout_no_wrap((*part).to_string(), font(11.0), FG_DIM()).size().x);
                        sym_x += part_w;
                        if part_index + 1 < parts.len() {
                            p.text(crumb_rect.left_center() + Vec2::new(sym_x + 6.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_RIGHT.to_string(), font(9.0), FG_DIM());
                            sym_x += 16.0;
                        }
                    }
                }
                let symbol_hit = Rect::from_min_size(Pos2::new(crumb_rect.left() + chev_x + 10.0, crumb_rect.top() + 4.0), Vec2::new(28.0, crumb_rect.height() - 8.0));
                let symbol_response = Self::hover_response(ui, symbol_hit, "breadcrumb-kind");
                Self::paint_hover(ui, &symbol_response, symbol_hit, 3, 0x10);
                if symbol_response.clicked() {
                    self.command_palette = true;
                    self.command_query = "@".into();
                    self.command_selected = 0;
                }
                let file_hit = Rect::from_min_size(Pos2::new(crumb_rect.left() + 24.0, crumb_rect.top() + 4.0), Vec2::new(title_w + 28.0, crumb_rect.height() - 8.0));
                let file_response = Self::hover_response(ui, file_hit, "breadcrumb-file");
                Self::paint_hover(ui, &file_response, file_hit, 3, 0x10);
                if file_response.clicked() { self.breadcrumb_file_menu = Some(file_hit.left_bottom() + Vec2::new(0.0, 4.0)); }
                let symbol_text = if Self::syntax_extension_for(tab) == "md" {
                    format!("# {}", first_heading(&tab.content))
                } else {
                    tab.path.as_ref()
                        .and_then(|path| self.lsp_symbols.get(path))
                        .and_then(|symbols| symbols.iter().filter(|(line, _, _, _)| *line <= tab.cursor_line).last().map(|(_, name, _, _)| name.clone()))
                        .or_else(|| fallback_symbol_at(&tab.content, tab.cursor_line))
                        .unwrap_or_default()
                };
                p.text(crumb_rect.left_center() + Vec2::new(chev_x + 39.0, 0.0), Align2::LEFT_CENTER, symbol_text.clone(), font(13.0), FG_DIM());
                let symbol_w = ui.fonts_mut(|f| f.layout_no_wrap(symbol_text, font(13.0), FG_DIM()).size().x);
                let symbol_hit = Rect::from_min_size(Pos2::new(crumb_rect.left() + chev_x + 33.0, crumb_rect.top() + 4.0), Vec2::new(symbol_w + 12.0, crumb_rect.height() - 8.0));
                let symbol_response = Self::hover_response(ui, symbol_hit, "breadcrumb-symbol");
                Self::paint_hover(ui, &symbol_response, symbol_hit, 3, 0x10);
                if symbol_response.clicked() {
                    self.command_palette = true;
                    self.command_query = "@".into();
                    self.command_selected = 0;
                }
            }
        }

        let body_top = if settings_tab || keybindings_tab { crumb_rect.top() } else { crumb_rect.bottom() };
        let editor_body = Rect::from_min_max(Pos2::new(rect.left() + 5.0, body_top), Pos2::new(rect.right(), rect.bottom()));
        if self.tabs.get(self.active_tab).is_some_and(|tab| tab.diff_original.is_some()) {
            self.draw_diff_editor(ui, editor_body);
        } else if self.tabs.get(self.active_tab).is_some_and(|tab| tab.image.is_some()) {
            self.draw_image_viewer(ui, editor_body);
        } else if self.tabs.is_empty() {
            let center = editor_body.center();
            p.text(center + Vec2::new(0.0, -32.0), Align2::CENTER_CENTER, icons::VSCODE.to_string(), font(58.0), Color32::from_white_alpha(10));
            let hints = [
                ("Open Chat", "Ctrl + Alt + I"),
                ("Show All Commands", "Ctrl + Shift + P"),
                ("Go to File", "Ctrl + P"),
                ("Start Debugging", "F5"),
                ("Open Terminal", "Ctrl + `"),
            ];
            for (index, (label, keys)) in hints.iter().enumerate() {
                let hy = center.y + 20.0 + index as f32 * 21.0;
                p.text(Pos2::new(center.x - 112.0, hy), Align2::LEFT_CENTER, *label, font(11.5), Color32::from_white_alpha(70));
                p.text(Pos2::new(center.x + 40.0, hy), Align2::LEFT_CENTER, *keys, font(11.5), Color32::from_white_alpha(48));
            }
        } else if self.tabs.get(self.active_tab).map(|t| t.welcome).unwrap_or(false) {
            self.draw_welcome(ui, editor_body);
        } else if settings_tab {
            self.draw_settings_editor(ui, editor_body);
        } else if keybindings_tab {
            self.draw_keybindings_editor(ui, editor_body);
        } else {
            if self.preview_visible {
                let half = editor_body.width() * 0.5;
                let left = Rect::from_min_max(editor_body.min, Pos2::new(editor_body.left() + half, editor_body.bottom()));
                let right = Rect::from_min_max(Pos2::new(editor_body.left() + half, editor_body.top()), editor_body.max);
                self.draw_code_editor(ui, left);
                vline(&p, editor_body, right.left(), BORDER());
                self.draw_markdown_preview(ui, right);
            } else if self.tabs.get(self.active_tab).is_some_and(|tab| Self::syntax_extension_for(tab) == "diff" && editor_body.width() > 430.0 && self.custom_setting("diffEditor.renderSideBySide", true)) {
                self.draw_side_by_side_diff(ui, editor_body);
            } else {
                self.draw_code_editor(ui, editor_body);
            }
        }
        // Minimap, its viewport edge, the narrow scrollbar, and the outer workbench lane.
        let minimap_left = rect.right() - 107.0;
        let scrollbar_left = rect.right() - 25.0;
        let lane_left = rect.right() - 11.0;
        let minimap = Rect::from_min_max(Pos2::new(minimap_left, crumb_rect.bottom()), Pos2::new(scrollbar_left, rect.bottom()));
        let show_editor_chrome = self.tabs.get(self.active_tab).map(|t| !t.welcome && !t.settings_ui && !t.keybindings_ui && self.minimap_enabled).unwrap_or(false);
        if show_editor_chrome {
            p.rect_filled(minimap, CornerRadius::ZERO, EDITOR_BG());
        }
        if show_editor_chrome {
            if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| !t.welcome) {
            let mini_x = minimap.left() + 8.0;
            let line_count = editor_line_count(&tab.content);
            let total_mini_h = line_count as f32 * 2.0;
            let viewport_mini_y = (self.editor_scroll / editor_line_height()) * 2.0;
            let viewport_h = (rect.height() / editor_line_height()) * 2.0;
            let mini_offset = if total_mini_h <= minimap.height() { 0.0 } else {
                (viewport_mini_y + viewport_h * 0.5 - minimap.height() * 0.5).clamp(0.0, total_mini_h - minimap.height())
            };
            let first_mini_line = (mini_offset / 2.0).floor().max(0.0) as usize;
            let visible_mini_lines = (minimap.height() / 2.0).ceil() as usize + 2;
            let mini_ext = tab.path.as_ref().and_then(|path| path.extension().and_then(|ext| ext.to_str()).map(|ext| ext.to_string())).unwrap_or_default();
            for (offset, line) in tab.content.lines().skip(first_mini_line).take(visible_mini_lines).enumerate() {
                let line_index = first_mini_line + offset;
                let y = minimap.top() + line_index as f32 * 2.0 - mini_offset;
                let mini_job = highlight_job(line, &mini_ext);
                for (column, (byte_index, ch)) in line.char_indices().take(80).enumerate() {
                    if !ch.is_whitespace() {
                        let syntax_color = mini_job.sections.iter()
                            .find(|section| byte_index >= section.byte_range.start.0 && byte_index < section.byte_range.end.0)
                            .map(|section| section.format.color);
                        let base = syntax_color.filter(|color| *color != Color32::TRANSPARENT).unwrap_or(Color32::from_rgb(0x58, 0x5a, 0x5c));
                        let color = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 150);
                        p.rect_filled(Rect::from_min_size(Pos2::new(mini_x + column as f32, y), Vec2::new(1.0, 2.0)), CornerRadius::ZERO, color);
                    }
                }
            }
            let viewport_y = minimap.top() + viewport_mini_y - mini_offset;
            let viewport_rect = Rect::from_min_size(Pos2::new(minimap.left(), viewport_y), Vec2::new(minimap.width(), viewport_h));
            if ui.interact(minimap, ui.id().with("minimap-hover"), Sense::hover()).hovered() {
                p.rect_filled(viewport_rect, CornerRadius::ZERO, Color32::from_white_alpha(5));
                p.rect_stroke(viewport_rect, CornerRadius::ZERO, Stroke::new(1.0, Color32::from_white_alpha(10)), StrokeKind::Inside);
            }
            if let Some(path) = tab.path.as_ref() {
                for diagnostics in [&self.lsp_diagnostics, &self.extension_diagnostics].into_iter().filter_map(|source| source.get(path)) {
                    for (line, _, _, _, _, severity) in diagnostics {
                        let y = minimap.top() + *line as f32 * 2.0 - mini_offset;
                        if y > minimap.top() && y < minimap.bottom() {
                            let color = if *severity == 1 { Color32::from_rgb(0xe5, 0x14, 0x28) } else { Color32::from_rgb(0xe5, 0xba, 0x7d) };
                            p.rect_filled(Rect::from_min_size(Pos2::new(minimap.right() - 5.0, y), Vec2::new(4.0, 2.0)), CornerRadius::ZERO, color);
                        }
                    }
                }
            }
            }
        }
        if show_editor_chrome {
            let scroll_rect = Rect::from_min_max(Pos2::new(scrollbar_left, crumb_rect.bottom()), Pos2::new(lane_left, rect.bottom()));
            p.rect_filled(scroll_rect, CornerRadius::ZERO, Color32::from_rgb(0x1e, 0x1e, 0x20));
            let line_count = self.tabs.get(self.active_tab).map(|t| {
                let logical = editor_line_count(&t.content);
                if self.custom_setting("editor.folding", true) {
                    let lines: Vec<&str> = t.content.lines().collect();
                    logical.saturating_sub(folded_hidden_lines(&lines, &t.folded_lines).len()).max(1)
                } else { logical }
            }).unwrap_or(1);
            let content_h = line_count as f32 * editor_line_height();
            let visible_h = rect.height().max(1.0);
            let thumb_h = (scroll_rect.height() * visible_h / content_h.max(visible_h)).max(18.0).min(scroll_rect.height());
            let max_scroll = (content_h - visible_h).max(0.0);
            let thumb_y = scroll_rect.top() + if max_scroll > 0.0 { (scroll_rect.height() - thumb_h) * (self.editor_scroll / max_scroll).clamp(0.0, 1.0) } else { 0.0 };
            if max_scroll > 0.0 {
                p.rect_filled(Rect::from_min_size(Pos2::new(scroll_rect.left() + 1.0, thumb_y), Vec2::new(scroll_rect.width() - 2.0, thumb_h)), CornerRadius::same(2), Color32::from_rgb(0x58, 0x5a, 0x5c));
            } else {
                p.line_segment([Pos2::new(scroll_rect.left() + 1.0, scroll_rect.top() + 1.0), Pos2::new(scroll_rect.right() - 1.0, scroll_rect.top() + 1.0)], Stroke::new(1.0, Color32::from_rgb(0x88, 0x8a, 0x8c)));
            }
            let response = Self::hover_response(ui, minimap, "minimap-scroll");
            if (response.clicked() || response.dragged()) && max_scroll > 0.0 {
                if let Some(pos) = response.interact_pointer_pos() {
                    self.editor_scroll_target = Some(((pos.y - minimap.top()) / minimap.height() * max_scroll).clamp(0.0, max_scroll));
                }
            }
        }
        let lane = Rect::from_min_max(Pos2::new(lane_left, rect.top()), Pos2::new(rect.right(), rect.bottom()));
        p.rect_filled(lane, CornerRadius::ZERO, BG());
        vline(&p, rect, lane.left(), BORDER());
        if show_editor_chrome {
            let ruler_x = lane.right() - 7.0;
            let ruler_line_total = self.tabs.get(self.active_tab).map(|tab| editor_line_count(&tab.content)).unwrap_or(1).max(1) as f32;
            let ruler_y = |line: usize| crumb_rect.bottom() + (line as f32 / ruler_line_total) * (rect.bottom() - crumb_rect.bottom());
            if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()) {
                for diagnostics in [&self.lsp_diagnostics, &self.extension_diagnostics].into_iter().filter_map(|source| source.get(&path)) {
                    for (line, _, _, _, _, severity) in diagnostics {
                        let color = if *severity == 1 { Color32::from_rgb(0xe5, 0x14, 0x28) } else { Color32::from_rgb(0xe5, 0xba, 0x7d) };
                        p.rect_filled(Rect::from_min_size(Pos2::new(ruler_x, ruler_y(*line)), Vec2::new(5.0, 2.5)), CornerRadius::ZERO, color);
                    }
                }
                if let Some(relative) = path.strip_prefix(&self.workspace).ok().map(|p| p.to_path_buf()) {
                    if let Some(diff) = self.git_diff_cache.get(&relative) {
                        for (line, kind) in diff {
                            let color = match *kind {
                                'a' => Color32::from_rgb(0x58, 0x73, 0x41),
                                'm' => Color32::from_rgb(0x1b, 0x81, 0xa8),
                                _ => Color32::from_rgb(0x9c, 0x6a, 0x30),
                            };
                            p.rect_filled(Rect::from_min_size(Pos2::new(ruler_x, ruler_y(*line)), Vec2::new(5.0, 2.0)), CornerRadius::ZERO, color);
                        }
                    }
                }
            }
        }
        if self.find_visible {
            self.draw_find_widget(ui, crumb_rect, rect);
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
        let t = ui.ctx().animate_bool(ui.id().with("keybinding-edit-dialog"), true);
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
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let x = rect.left() + 30.0;
        let search = Rect::from_min_size(Pos2::new(x, rect.top() + 14.0), Vec2::new((rect.width() - 90.0).max(470.0), 24.0));
        p.rect_filled(search, CornerRadius::same(2), BG());
        p.rect_stroke(search, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(search.shrink2(Vec2::new(9.0, 4.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.keybinding_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).hint_text("Type to search in keybindings").desired_width(search.width()));
        });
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
        let mut y = rect.top() + 52.0 - self.keybinding_scroll;
        let content_x = x + 12.0;
        let kb_x = content_x + 335.0;
        let src_x = (rect.right() - 95.0).max(content_x + 420.0);
        let when_x = (src_x - 135.0).max(content_x + 300.0);
        p.text(Pos2::new(content_x, y), Align2::LEFT_CENTER, "Command", bold(10.5), FG_DIM());
        p.text(Pos2::new(kb_x, y), Align2::LEFT_CENTER, "Keybinding", bold(10.5), FG_DIM());
        p.text(Pos2::new(when_x, y), Align2::LEFT_CENTER, "When", bold(10.5), FG_DIM());
        p.text(Pos2::new(src_x, y), Align2::LEFT_CENTER, "Source", bold(10.5), FG_DIM());
        y += 24.0;
        for (id, command, binding) in rows {
            if !query.is_empty() && !command.to_lowercase().contains(&query) && !id.contains(&query) && !binding.to_lowercase().contains(&query) { continue; }
            if y > rect.bottom() - 20.0 { break; }
            let row = Rect::from_min_size(Pos2::new(x, y - 8.0), Vec2::new(rect.width() - 60.0, 17.0));
            let response = Self::hover_response(ui, row, &format!("keybinding-{id}"));
            Self::paint_hover(ui, &response, row, 2, 0x10);
            if response.clicked() {
                self.keybinding_edit = Some((id.clone(), command.clone(), binding.clone()));
                self.keybinding_capture = binding.clone();
            }
            let is_user = binding.starts_with("user:");
            let binding = binding.strip_prefix("user:").unwrap_or(&binding).to_string();
            p.text(Pos2::new(content_x, y), Align2::LEFT_CENTER, &command, font(11.0), FG());
            let mut cap_x = kb_x;
            if binding.is_empty() {
                y += 18.0;
                continue;
            }
            let tokens: Vec<&str> = binding.split('+').filter(|t| !t.is_empty()).collect();
            for (ti, token) in tokens.iter().enumerate() {
                let token = *token;
                if token.is_empty() { continue; }
                let label = match token {
                    "Ctrl" => "Ctrl", "Shift" => "Shift", "Alt" => "Alt",
                    "Up" => "UpArrow", "Down" => "DownArrow", "Left" => "LeftArrow", "Right" => "RightArrow",
                    other => other,
                };
                let width = label.len() as f32 * 5.8 + 10.0;
                let cap = Rect::from_min_size(Pos2::new(cap_x, y - 7.0), Vec2::new(width, 15.0));
                p.rect_filled(cap, CornerRadius::same(3), Color32::from_rgb(0x30, 0x31, 0x32));
                p.rect_stroke(cap, CornerRadius::same(3), Stroke::new(1.0, Color32::from_rgb(0x3c, 0x3d, 0x3e)), StrokeKind::Inside);
                p.text(cap.center(), Align2::CENTER_CENTER, label, font(9.5), FG_DIM());
                cap_x += width + 11.0;
                if ti + 1 < tokens.len() {
                    p.text(Pos2::new(cap_x - 8.0, y), Align2::LEFT_CENTER, "+", font(9.0), FG_DISABLED());
                }
            }
            let when = if id.starts_with("editor.action") { "editorTextFocus" } else { "" };
            p.text(Pos2::new(when_x, y), Align2::LEFT_CENTER, when, font(10.0), FG_DIM());
            p.text(Pos2::new(src_x, y), Align2::LEFT_CENTER, if is_user { "User" } else { "System" }, font(10.0), FG_DIM());
            y += 18.0;
        }
    }

    fn draw_settings_editor(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let x = rect.left() + 32.0;
        p.text(Pos2::new(x, rect.top() + 28.0), Align2::LEFT_CENTER, "Settings", bold(19.0), FG());
        let search = Rect::from_min_size(Pos2::new(x, rect.top() + 51.0), Vec2::new((rect.width() - 96.0).max(430.0), 28.0));
        p.rect_filled(search, CornerRadius::same(2), BG());
        p.rect_stroke(search, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(search.shrink2(Vec2::new(9.0, 4.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.settings_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(12.0)).text_color(FG()).hint_text("Search settings").desired_width(search.width()));
        });
        if ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos))) {
            self.settings_scroll = (self.settings_scroll - ui.input(|i| i.smooth_scroll_delta.y)).max(0.0);
        }
        let tabs_y = rect.top() + 91.0;
        p.text(Pos2::new(x, tabs_y), Align2::LEFT_CENTER, "User", font(11.5), FG());
        p.text(Pos2::new(x + 48.0, tabs_y), Align2::LEFT_CENTER, "Workspace", font(11.5), FG_DIM());
        p.line_segment([Pos2::new(x, tabs_y + 11.0), Pos2::new(x + 24.0, tabs_y + 11.0)], Stroke::new(1.0, ACCENT()));
        let backup = Rect::from_min_size(Pos2::new(rect.right() - 190.0, tabs_y - 9.0), Vec2::new(158.0, 22.0));
        let backup_response = Self::hover_response(ui, backup, "settings-backup-sync");
        p.rect_filled(backup, CornerRadius::same(2), BUTTON());
        Self::paint_hover(ui, &backup_response, backup, 2, 0x20);
        p.text(backup.center(), Align2::CENTER_CENTER, "Backup and Sync Settings...", font(10.5), Color32::WHITE);
        let content_x = rect.left() + 230.0;
        let mut y = rect.top() + 125.0 - self.settings_scroll;
        p.text(Pos2::new(x, y), Align2::LEFT_CENTER, "Commonly Used", bold(12.5), FG());
        for (index, category) in ["Text Editor", "Workbench", "Window", "Chat", "Features", "Application", "Security", "Extensions"].iter().enumerate() {
            p.text(Pos2::new(x, y + 33.0 + index as f32 * 22.0), Align2::LEFT_CENTER, format!("{}  {}", icons::CHEVRON_RIGHT, category), font(11.0), FG_DIM());
        }
        let query = self.settings_query.to_lowercase();
        let rows: &[(&str, &str, &str)] = &[
            ("editor.fontSize", "Editor: Font Size", "Controls the font size in pixels."),
            ("editor.formatOnSave", "Editor: Format On Save", "Format a file on save. A formatter must be available, the file must not be saved after delay, and the editor must not be shutting down."),
            ("files.autoSave", "Files: Auto Save", "Controls auto save of editors that have unsaved changes."),
            ("editor.defaultFormatter", "Editor: Default Formatter", "Defines a default formatter which takes precedence over all other formatter settings."),
            ("editor.fontFamily", "Editor: Font Family", "Controls the font family."),
            ("editor.fontWeight", "Editor: Font Weight", "Controls the font weight. Accepts normal, bold, or numeric weights."),
            ("editor.lineHeight", "Editor: Line Height", "Controls the line height in pixels. Use 0 for the computed default."),
            ("editor.tabSize", "Editor: Tab Size", "The number of spaces a tab is equal to."),
            ("editor.insertSpaces", "Editor: Insert Spaces", "Insert spaces when pressing Tab."),
            ("editor.minimap.enabled", "Editor: Minimap Enabled", "Controls whether the minimap is shown."),
            ("editor.renderWhitespace", "Editor: Render Whitespace", "Render spaces and tabs as visible glyphs."),
            ("editor.wordWrap", "Editor: Word Wrap", "Wrap long lines at the editor viewport."),
            ("editor.inlayHints.enabled", "Editor: Inlay Hints Enabled", "Controls whether editor inlay hints are shown."),
            ("editor.lineNumbers", "Editor: Line Numbers", "Controls the display of line numbers."),
            ("files.autoSaveDelay", "Files: Auto Save Delay", "Delay in milliseconds before dirty editors are saved."),
            ("workbench.colorTheme", "Workbench: Color Theme", "Specifies the color theme used in the workbench."),
            ("editor.smoothScrolling", "Editor: Smooth Scrolling", "Controls whether the editor scrolls with an animation."),
            ("editor.stickyScroll.enabled", "Editor: Sticky Scroll Enabled", "Shows the nested scopes at the top of the editor."),
            ("editor.bracketPairColorization.enabled", "Editor: Bracket Pair Colorization", "Colorize matching brackets in the editor text."),
            ("editor.guides.bracketPairs", "Editor: Guides: Bracket Pairs", "Render guides for bracket pairs."),
            ("editor.suggest.showWords", "Editor: Suggest: Show Words", "Include words from the document in suggestions."),
            ("editor.quickSuggestions", "Editor: Quick Suggestions", "Show suggestions automatically while typing."),
            ("editor.hover.enabled", "Editor: Hover Enabled", "Show documentation and type information on hover."),
            ("editor.parameterHints.enabled", "Editor: Parameter Hints Enabled", "Show signature help while typing function arguments."),
            ("editor.renderLineHighlight", "Editor: Render Line Highlight", "Highlight the current editor line."),
            ("editor.folding", "Editor: Folding", "Controls whether code folding is enabled."),
            ("editor.occurrencesHighlight", "Editor: Occurrences Highlight", "Highlight occurrences of the selected symbol."),
            ("editor.detectIndentation", "Editor: Detect Indentation", "Detect indentation style when opening files."),
            ("editor.selectionHighlight", "Editor: Selection Highlight", "Highlight other occurrences of selected text."),
            ("editor.links", "Editor: Links", "Detect clickable links in editor text."),
            ("editor.colorDecorators", "Editor: Color Decorators", "Show inline color previews for hex colors."),
            ("diffEditor.renderSideBySide", "Diff Editor: Render Side By Side", "Show diffs in side-by-side panes when space allows."),
            ("files.trimTrailingWhitespace", "Files: Trim Trailing Whitespace", "Remove trailing whitespace when saving files."),
            ("files.insertFinalNewline", "Files: Insert Final Newline", "Insert a final newline when saving files."),
            ("workbench.tree.renderIndentGuides", "Workbench: Tree Indent Guides", "Render indentation guides in tree views."),
            ("workbench.statusBar.visible", "Workbench: Status Bar Visible", "Controls visibility of the status bar."),
            ("terminal.integrated.cursorBlinking", "Terminal: Cursor Blinking", "Controls whether the terminal cursor blinks."),
            ("git.autofetch", "Git: Autofetch", "Periodically fetch from remotes."),
            ("git.confirmSync", "Git: Confirm Sync", "Ask before synchronizing Git branches."),
        ];
        for &(id, label, description) in rows {
            if !query.is_empty() && !label.to_lowercase().contains(&query) && !id.contains(&query) { continue; }
            let row = Rect::from_min_size(Pos2::new(content_x, y), Vec2::new(rect.right() - content_x - 48.0, 92.0));
            let response = Self::hover_response(ui, row, &format!("setting-{id}"));
            Self::paint_hover(ui, &response, row, 3, 0x10);
            p.text(row.left_top() + Vec2::new(0.0, 14.0), Align2::LEFT_CENTER, label, bold(12.0), FG());
            p.text(row.left_top() + Vec2::new(0.0, 34.0), Align2::LEFT_CENTER, description, font(11.0), FG_DIM());
            if matches!(id, "editor.fontFamily" | "editor.fontWeight") {
                let input_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 50.0), Vec2::new(row.width().min(420.0), 23.0));
                p.rect_filled(input_rect, CornerRadius::same(2), BG());
                p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                let mut value = if id == "editor.fontFamily" { self.editor_font_family.clone() } else { self.editor_font_weight.clone() };
                let response = ui.scope_builder(UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut value).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.0)).text_color(FG()).desired_width(144.0))
                }).inner;
                if response.changed() {
                    if id == "editor.fontFamily" {
                        self.editor_font_family = value;
                        set_editor_font_family(select_editor_font_family(&self.editor_font_family));
                        self.editor_fonts_installed_for = None;
                    } else {
                        self.editor_font_weight = value;
                        set_editor_font_weight(parse_editor_font_weight(&self.editor_font_weight));
                    }
                    self.save_user_settings();
                }
            } else if matches!(id, "editor.tabSize" | "files.autoSaveDelay" | "editor.fontSize" | "editor.lineHeight") {
                let input_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 50.0), Vec2::new(120.0, 23.0));
                p.rect_filled(input_rect, CornerRadius::same(2), BG());
                p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                let mut value = match id {
                    "editor.tabSize" => self.tab_size.to_string(),
                    "files.autoSaveDelay" => self.auto_save_delay.to_string(),
                    "editor.fontSize" => format!("{}", self.editor_font_size),
                    _ => format!("{}", self.editor_line_height),
                };
                let response = ui.scope_builder(UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut value).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.0)).text_color(FG()).desired_width(58.0))
                }).inner;
                if response.changed() {
                    if matches!(id, "editor.fontSize" | "editor.lineHeight") {
                        if let Ok(number) = value.trim().parse::<f32>() {
                            if id == "editor.fontSize" { self.editor_font_size = number.clamp(6.0, 72.0); }
                            else { self.editor_line_height = if number == 0.0 { 19.0 } else { number.clamp(8.0, 120.0) }; }
                            set_editor_typography(self.editor_font_size, self.editor_line_height);
                            self.save_user_settings();
                        }
                    } else if let Ok(size) = value.trim().parse::<usize>() {
                        if id == "editor.tabSize" { self.tab_size = size.clamp(1, 16); }
                        else { self.auto_save_delay = size.clamp(0, 60_000) as u64; }
                        self.save_user_settings();
                    }
                }
            } else if id == "workbench.colorTheme" {
                let theme_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 50.0), Vec2::new(240.0, 23.0));
                let theme_response = Self::hover_response(ui, theme_rect, "settings-color-theme");
                p.rect_filled(theme_rect, CornerRadius::same(2), BG());
                p.rect_stroke(theme_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                Self::paint_hover(ui, &theme_response, theme_rect, 2, 0x10);
                p.text(theme_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, crate::theme::current_theme_name("2026 Dark"), font(11.0), FG());
                p.text(theme_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
                if theme_response.clicked() {
                    self.theme_picker = true;
                    self.theme_before_picker = crate::theme::current_theme_name("2026 Dark");
                    self.command_palette = true;
                    self.command_query.clear();
                    self.command_selected = 0;
                }
            } else if id == "editor.defaultFormatter" {
                let fmt_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 50.0), Vec2::new(240.0, 23.0));
                p.rect_filled(fmt_rect, CornerRadius::same(2), BG());
                p.rect_stroke(fmt_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                p.text(fmt_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, "None", font(11.0), FG());
                p.text(fmt_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
            } else if id == "files.autoSave" {
                let mode_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 50.0), Vec2::new(240.0, 23.0));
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
                            self.save_user_settings();
                        }
                    }
                }
            } else if id == "workbench.colorTheme" {
                let theme_rect = Rect::from_min_size(Pos2::new(row.left(), row.top() + 50.0), Vec2::new(240.0, 23.0));
                p.rect_filled(theme_rect, CornerRadius::same(2), BG());
                p.rect_stroke(theme_rect, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
                p.text(theme_rect.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, "2026 Dark", font(11.0), FG());
                p.text(theme_rect.right_center() + Vec2::new(-13.0, 0.0), Align2::CENTER_CENTER, icons::CHEVRON_DOWN.to_string(), font(10.0), FG_DIM());
            } else {
                let checked = match id {
                    "editor.insertSpaces" => self.insert_spaces,
                    "editor.minimap.enabled" => self.minimap_enabled,
                    "editor.lineNumbers" => self.line_numbers_enabled,
                    "editor.formatOnSave" => self.format_on_save,
                    "editor.renderWhitespace" => self.render_whitespace,
                    "editor.wordWrap" => self.word_wrap,
                    "editor.inlayHints.enabled" => self.inlay_hints_enabled,
                    "files.autoSave" => self.auto_save,
                    _ => *self.custom_settings.get(id).unwrap_or(&true),
                };
                let check_rect = Rect::from_center_size(Pos2::new(row.left() + 9.0, row.top() + 61.0), Vec2::new(17.0, 17.0));
                p.rect_filled(check_rect, CornerRadius::same(3), if checked { ACCENT() } else { BG() });
                p.rect_stroke(check_rect, CornerRadius::same(3), Stroke::new(1.0, if checked { ACCENT() } else { INPUT_BORDER() }), StrokeKind::Inside);
                if checked { p.text(check_rect.center(), Align2::CENTER_CENTER, icons::CHECK.to_string(), font(10.0), Color32::WHITE); }
                if response.clicked() {
                    match id {
                        "editor.insertSpaces" => self.insert_spaces = !self.insert_spaces,
                        "editor.minimap.enabled" => self.minimap_enabled = !self.minimap_enabled,
                        "editor.lineNumbers" => self.line_numbers_enabled = !self.line_numbers_enabled,
                        "editor.formatOnSave" => self.format_on_save = !self.format_on_save,
                        "editor.renderWhitespace" => self.render_whitespace = !self.render_whitespace,
                        "editor.wordWrap" => self.word_wrap = !self.word_wrap,
                        "editor.inlayHints.enabled" => self.inlay_hints_enabled = !self.inlay_hints_enabled,
                        "files.autoSave" => {
                            self.auto_save = !self.auto_save;
                            self.auto_save_mode = if self.auto_save { "afterDelay" } else { "off" }.to_string();
                        }
                        _ => { let enabled = !*self.custom_settings.get(id).unwrap_or(&true); self.custom_settings.insert(id.to_string(), enabled); }
                    }
                    self.save_user_settings();
                }
            }
            y += 96.0;
        }
    }

    fn draw_welcome(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let cx = rect.left() + 78.0;
        let top = rect.top() + 100.0;
        p.text(Pos2::new(cx, top), Align2::LEFT_TOP, "Visual Studio Code", bold(24.0), FG());
        p.text(Pos2::new(cx + 1.0, top + 31.0), Align2::LEFT_TOP, "Editing evolved", font(14.0), FG_DIM());
        let mut y = top + 88.0;
        p.text(Pos2::new(cx, y), Align2::LEFT_CENTER, "Start", bold(14.0), FG());
        y += 26.0;
        let mut welcome_action = None;
        for (index, (icon, label)) in [
            (icons::NEW_FILE, "New File..."),
            (icons::GO_TO_FILE, "Open File..."),
            (icons::FOLDER_OPENED, "Open Folder..."),
            (icons::SOURCE_CONTROL, "Clone Git Repository..."),
            (icons::REMOTE, "Connect to..."),
        ].iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(cx - 5.0, y - 13.0), Vec2::new(175.0, 27.0));
            let response = Self::hover_response(ui, row, &format!("welcome-start-{index}"));
            Self::paint_hover(ui, &response, row, 3, 0x10);
            p.text(Pos2::new(cx, y), Align2::CENTER_CENTER, icon.to_string(), font(14.0), Color32::from_rgb(0x51,0x9a,0xba));
            p.text(Pos2::new(cx + 22.0, y), Align2::LEFT_CENTER, *label, font(12.5), LINK());
            if response.clicked() { welcome_action = Some(index); }
            y += 33.0;
        }
        match welcome_action {
            Some(0) => {
                self.untitled_count += 1;
                self.tabs.push(EditorTab::untitled(self.untitled_count));
                self.active_tab = self.tabs.len() - 1;
            }
            Some(1) => self.open_file_picker(),
            Some(2) => self.open_folder_picker(),
            _ => {}
        }
        y += 10.0;
        p.text(Pos2::new(cx, y), Align2::LEFT_CENTER, "Recent", bold(14.0), FG());
        y += 27.0;
        let recents: Vec<PathBuf> = self.recent_workspaces.iter().filter(|path| **path != self.workspace).take(5).cloned().collect();
        if recents.is_empty() {
            p.text(Pos2::new(cx, y), Align2::LEFT_CENTER, "You have no recent folders,", font(11.0), FG_DIM());
            p.text(Pos2::new(cx + 164.0, y), Align2::LEFT_CENTER, "open a folder", font(11.0), LINK());
            p.text(Pos2::new(cx + 244.0, y), Align2::LEFT_CENTER, "to", font(11.0), FG_DIM());
            p.text(Pos2::new(cx, y + 25.0), Align2::LEFT_CENTER, "start.", font(11.0), FG_DIM());
        } else {
            let mut open_recent = None;
            for recent in recents {
                let row = Rect::from_min_size(Pos2::new(cx - 4.0, y - 10.0), Vec2::new(300.0, 22.0));
                let response = Self::hover_response(ui, row, &format!("recent-{}", recent.display()));
                Self::paint_hover(ui, &response, row, 3, 0x10);
                let name = recent.file_name().unwrap_or_default().to_string_lossy().to_string();
                p.text(Pos2::new(cx, y), Align2::LEFT_CENTER, name, font(11.0), LINK());
                p.text(Pos2::new(cx + 92.0, y), Align2::LEFT_CENTER, recent.parent().unwrap_or(&recent).to_string_lossy().chars().take(34).collect::<String>(), font(10.5), FG_DIM());
                if response.clicked() { open_recent = Some(recent.clone()); }
                y += 25.0;
            }
            if let Some(recent) = open_recent { self.pending_workspace = Some(recent); }
        }

        let wx = cx + 345.0;
        let mut wy = top + 88.0;
        p.text(Pos2::new(wx, wy), Align2::LEFT_CENTER, "Walkthroughs", bold(14.0), FG());
        wy += 20.0;
        for (title, sub, h) in [
            ("Get started with VS Code", "Customize your editor, learn the\nbasics, and start coding", 69.0),
            ("Learn the Fundamentals", "", 31.0),
        ] {
            let card = Rect::from_min_size(Pos2::new(wx, wy), Vec2::new(279.0, h));
            p.rect_filled(card, CornerRadius::same(3), WELCOME_CARD());
            p.rect_stroke(card, CornerRadius::same(3), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
            if h > 40.0 {
                let badge = Rect::from_min_size(card.left_top(), Vec2::new(20.0, 20.0));
                p.rect_filled(badge, CornerRadius::same(3), Color32::from_rgb(48, 126, 159));
                p.text(badge.center(), Align2::CENTER_CENTER, icons::ZAP.to_string(), font(14.0), Color32::WHITE);
            } else {
                p.text(card.left_center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, icons::LIGHTBULB.to_string(), font(16.0), Color32::from_rgb(72, 160, 199));
            }
            p.text(card.left_center() + Vec2::new(34.0, if h > 40.0 { -12.0 } else { 0.0 }), Align2::LEFT_CENTER, title, bold(12.0), FG());
            if !sub.is_empty() {
                p.text(card.left_top() + Vec2::new(29.0, 29.0), Align2::LEFT_TOP, sub, font(11.0), FG_DIM());
            }
            wy += h + 17.0;
        }

        let banner = Rect::from_min_size(Pos2::new(cx, rect.bottom() - 252.0), Vec2::new(640.0, 198.0));
        p.rect_filled(banner, CornerRadius::same(5), WELCOME_CARD());
        let mark_center = banner.left_top() + Vec2::new(31.0, 31.0);
        p.circle_filled(mark_center, 14.0, Color32::from_rgb(51, 51, 51));
        p.text(mark_center, Align2::CENTER_CENTER, icons::GITHUB_INVERTED.to_string(), font(16.0), FG());
        p.text(banner.left_top() + Vec2::new(66.0, 30.0), Align2::LEFT_CENTER, "Build software with GitHub Copilot", bold(17.0), FG());
        p.text(banner.left_top() + Vec2::new(66.0, 54.0), Align2::LEFT_CENTER, "agents", bold(17.0), FG());
        let lines: [(char, &[&str], f32); 3] = [
            (icons::COPILOT_COMPACT, &["Try the free GitHub Copilot features"], 83.0),
            (icons::AGENT_COMPACT, &["Hand off tasks to powerful agents that plan, code", "and test"], 107.0),
            (icons::WINDOW_COMPACT, &["Run several agents at once in the new Agents", "window"], 151.0),
        ];
        for (icon, item_lines, yoff) in lines {
            p.text(banner.left_top() + Vec2::new(72.0, yoff), Align2::CENTER_CENTER, icon.to_string(), font(10.5), FG_DIM());
            for (line_index, line) in item_lines.iter().enumerate() {
                p.text(banner.left_top() + Vec2::new(94.0, yoff + line_index as f32 * 19.0), Align2::LEFT_CENTER, *line, font(11.5), FG_DIM());
            }
        }
        let sign = Rect::from_min_size(Pos2::new(banner.right() - 178.0, banner.bottom() - 48.0), Vec2::new(158.0, 31.0));
        Self::text_button(ui, sign, "Sign in to GitHub", "welcome-sign", true);

        let check = Rect::from_center_size(Pos2::new(cx + 203.0, rect.bottom() - 25.0), Vec2::new(18.0, 18.0));
        p.rect_stroke(check, CornerRadius::same(2), Stroke::new(1.0, FG_DIM()), StrokeKind::Inside);
        p.line_segment([check.left_center() + Vec2::new(3.0, 0.0), check.center() + Vec2::new(-1.0, 4.0)], Stroke::new(1.5, FG_DIM()));
        p.line_segment([check.center() + Vec2::new(-1.0, 4.0), check.right_center() + Vec2::new(-2.0, -4.0)], Stroke::new(1.5, FG_DIM()));
        p.text(Pos2::new(check.right() + 17.0, check.center().y), Align2::LEFT_CENTER, "Show welcome page on startup", font(11.5), FG_DIM());
    }

    fn paint_markdown_inline(p: &egui::Painter, pos: Pos2, text: &str, size: f32) {
        let mut x = pos.x;
        for (text, bold_text, italic_text, code, url) in markdown_inline_segments(text) {
            let font = if code { mono(size - 0.5) } else if bold_text { bold(size) } else if italic_text { italic(size) } else { font(size) };
            let color = if code { Color32::from_rgb(0xa5, 0xd6, 0xff) } else if url.is_some() { LINK() } else { EDITOR_FG() };
            let width = p.layout_no_wrap(text.clone(), font.clone(), color).size().x;
            if code {
                p.rect_filled(Rect::from_min_size(Pos2::new(x - 1.0, pos.y - size * 0.63), Vec2::new(width + 3.0, size + 5.0)), CornerRadius::same(2), Color32::from_rgb(0x1b, 0x1c, 0x1d));
            }
            p.text(Pos2::new(x, pos.y), Align2::LEFT_CENTER, text.clone(), font, color);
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
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let Some(tab) = self.tabs.get(self.active_tab) else { return; };
        let mut y = rect.top() + 22.0 - self.editor_scroll;
        let x = rect.left() + 34.0;
        let mut in_code = false;
        let mut paragraph = String::new();
        let mut flush_paragraph = |p: &egui::Painter, paragraph: &mut String, y: &mut f32| {
            if paragraph.trim().is_empty() { return; }
            let text = markdown_plain(paragraph.trim());
            let max_chars = ((rect.width() - 74.0) / 6.4).max(20.0) as usize;
            for part in wrap_text(&text, max_chars) {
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
        let mut p = ui.painter().clone();
        if ui.input(|i| i.pointer.secondary_pressed()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if rect.contains(pos) { self.editor_context_menu = Some(pos); }
            }
        }
        p.set_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, CornerRadius::ZERO, EDITOR_BG());
        let gutter_w = 75.0;
        let text_left = rect.left() + gutter_w - 5.0;
        let text_rect = Rect::from_min_max(Pos2::new(text_left, rect.top()), rect.max);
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
            let y = rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll;
            p.rect_filled(Rect::from_min_size(Pos2::new(text_left + 5.0, y), Vec2::new(rect.right() - text_left - 5.0, editor_line_height())), CornerRadius::ZERO, LINE_HIGHLIGHT());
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
        let bracket_match = if self.custom_setting("editor.matchBrackets", true) {
            self.tabs.get(self.active_tab).and_then(|tab| matching_bracket(&tab.content, tab.cursor_line, tab.cursor_col))
        } else { None };
        let hidden_editor_lines = if overlay_folding_enabled { folded_hidden_lines(&editor_lines, &overlay_folds) } else { HashSet::new() };
        let visible_editor_lines: Vec<usize> = (0..line_count).filter(|line| !hidden_editor_lines.contains(line)).collect();
        let cursor_word = self.tabs.get(self.active_tab).map(|tab| word_at(&tab.content, tab.cursor_line, tab.cursor_col)).unwrap_or_default();
        let selection_highlight = if self.custom_setting("editor.selectionHighlight", true) { self.selected_editor_text().filter(|text| !text.contains('\n') && !text.trim().is_empty()) } else { None };
        let find_ranges = if self.find_visible && !self.find_query.is_empty() { self.find_matches_detailed() } else { Vec::new() };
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
        for visual_line in 0..((rect.height() / editor_line_height()) as usize + 2) {
            let visual_index = first_line + visual_line;
            let Some(line) = visible_editor_lines.get(visual_index).copied() else { break; };
            let y = rect.top() + visual_line as f32 * editor_line_height() - line_scroll_remainder + editor_line_height() * 0.5;
            let active = line == cursor_line;
            let gutter_hit = Rect::from_min_size(Pos2::new(rect.left(), y - editor_line_height() * 0.5), Vec2::new(24.0, editor_line_height()));
            let gutter_response = ui.interact(gutter_hit, ui.id().with(("breakpoint", line)), Sense::click());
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
            if ui.interact(number_hit, ui.id().with(("line-number", line)), Sense::click()).clicked() { line_number_select = Some(line); }
            if active_file.as_ref().and_then(|path| self.breakpoints.get(path)).is_some_and(|lines| lines.contains(&(line + 1))) {
                let disabled = active_file.as_ref().and_then(|path| self.disabled_breakpoints.get(path)).is_some_and(|lines| lines.contains(&(line + 1)));
                let center = Pos2::new(rect.left() + 10.5, y);
                if !disabled { p.circle_filled(center, 3.7, Color32::from_rgb(0xe5, 0x14, 0x28)); }
                p.circle_stroke(center, 3.7, Stroke::new(0.8, if disabled { Color32::from_rgb(0x75, 0x76, 0x77) } else { Color32::from_rgb(0x8f, 0x24, 0x2d) }));
            }
            if line == cursor_line && !self.lsp_code_actions.is_empty() {
                let bulb_rect = Rect::from_center_size(Pos2::new(rect.left() + 54.0, y), Vec2::splat(17.0));
                let bulb_response = ui.interact(bulb_rect, ui.id().with("code-action-lightbulb"), Sense::click());
                p.text(bulb_rect.center(), Align2::CENTER_CENTER, icons::LIGHTBULB.to_string(), font(11.5), Color32::from_rgb(0xe5, 0xba, 0x7d));
                if bulb_response.clicked() { self.code_action_open = true; }
            }
            if let Some((_, marker)) = diff_marks.iter().find(|(changed, marker)| (*marker == '-' && *changed == line) || (*marker != '-' && *changed == line + 1)) {
                let color = match *marker {
                    '+' => Color32::from_rgb(0x4d, 0x78, 0x37),
                    '~' => Color32::from_rgb(0x2d, 0x6f, 0x9f),
                    _ => Color32::from_rgb(0x9d, 0x3b, 0x36),
                };
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 2.0, y - editor_line_height() * 0.5), Vec2::new(2.0, editor_line_height())), CornerRadius::ZERO, color);
            }
            if Some(line) == debug_line {
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 24.0, y - editor_line_height() * 0.5), Vec2::new(rect.width() - 24.0, editor_line_height())), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xd7, 0xba, 0x55, 24));
                p.text(Pos2::new(rect.left() + 32.0, y), Align2::CENTER_CENTER, icons::DEBUG_STACKFRAME_ACTIVE.to_string(), font(10.5), Color32::from_rgb(0xd7, 0xba, 0x55));
            }
            if active && self.custom_setting("editor.renderLineHighlight", true) {
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 52.0, y - editor_line_height() * 0.5), Vec2::new(rect.width() - 52.0, editor_line_height())), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 5));
            }
            if self.custom_setting("editor.guides.indentation", true) {
                let indent_cols = |index: usize| -> Option<usize> {
                    let text = editor_lines.get(index)?;
                    if text.trim().is_empty() { return None; }
                    let mut cols = 0usize;
                    for ch in text.chars() {
                        if ch == ' ' { cols += 1; } else if ch == '\t' { cols += self.tab_size; } else { break; }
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
                    if cols >= self.tab_size {
                        let guide_char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                        let tab_w = guide_char_w * self.tab_size as f32;
                        let levels = cols / self.tab_size;
                        for level in 0..levels {
                            let x = (text_left + level as f32 * tab_w + 1.0).min(rect.right() - 1.0);
                            let shade = if level + 1 == levels { 16 } else { 10 };
                            p.line_segment([Pos2::new(x, y - editor_line_height() * 0.5), Pos2::new(x, y + editor_line_height() * 0.5)], Stroke::new(1.0, Color32::from_white_alpha(shade)));
                        }
                    }
                }
            }
            if self.line_numbers_enabled {
                p.text(Pos2::new(rect.left() + 44.0, y + 1.0), Align2::RIGHT_CENTER, (line + 1).to_string(), mono(12.0), if active { EDITOR_FG() } else { Color32::from_rgb(0x85, 0x88, 0x89) });
            }
            if overlay_folding_enabled {
                if let Some(end) = folding_region_end(&editor_lines, line, &active_lsp_folds) {
                    let folded = overlay_folds.contains(&line);
                    let row_hovered = ui.input(|input| input.pointer.hover_pos()).is_some_and(|pos| pos.y >= y - editor_line_height() * 0.5 && pos.y < y + editor_line_height() * 0.5 && pos.x >= rect.left() && pos.x < text_left);
                    let fold_rect = Rect::from_center_size(Pos2::new(rect.left() + 57.0, y), Vec2::new(13.0, editor_line_height()));
                    let fold_response = ui.interact(fold_rect, ui.id().with(("fold-line", line)), Sense::click());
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
                            let bx = text_left + bl_col as f32 * indent_char_w;
                            let brect = Rect::from_min_size(Pos2::new(bx, y - editor_line_height() * 0.5 + 2.5), Vec2::new(indent_char_w, editor_line_height() - 5.0));
                            p.rect_filled(brect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x5a, 0x5d, 0x5e, 60));
                            p.rect_stroke(brect, CornerRadius::ZERO, Stroke::new(1.0, Color32::from_rgb(0x5a, 0x5d, 0x5e)), StrokeKind::Inside);
                        }
                    }
                }
                for (match_index, (match_line, match_col, match_len)) in find_ranges.iter().enumerate() {
                    if *match_line == line {
                        let x = text_left + *match_col as f32 * indent_char_w;
                        let match_rect = Rect::from_min_size(Pos2::new(x, y - editor_line_height() * 0.5 + 2.0), Vec2::new(*match_len as f32 * indent_char_w, editor_line_height() - 4.0));
                        let current = match_index == self.find_match_index;
                        let fill = if current { Color32::from_rgba_unmultiplied(0xb5, 0x6a, 0x24, 100) } else { Color32::from_rgba_unmultiplied(0x8f, 0x77, 0x32, 58) };
                        p.rect_filled(match_rect, CornerRadius::same(2), fill);
                        p.rect_stroke(match_rect, CornerRadius::same(2), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xd8, 0x91, 0x3a, if current { 160 } else { 70 })), StrokeKind::Inside);
                    }
                }
                if self.custom_setting("editor.colorDecorators", true) {
                    for (column, _, color) in hex_color_spans(text) {
                        let x = text_left + column as f32 * indent_char_w - 11.0;
                        let swatch = Rect::from_center_size(Pos2::new(x, y), Vec2::new(10.0, 10.0));
                        p.rect_filled(swatch, CornerRadius::same(2), color);
                        p.rect_stroke(swatch, CornerRadius::same(2), Stroke::new(0.7, BORDER()), StrokeKind::Inside);
                        let swatch_response = ui.interact(swatch, ui.id().with(("color-swatch", line, column)), Sense::click());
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
                if self.custom_setting("editor.guides.bracketPairs", true) {
                    let spaces = text.chars().take_while(|ch| *ch == ' ').count();
                    for indent in (self.tab_size..=spaces).step_by(self.tab_size.max(1)) {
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
                } else if cursor_word.len() > 1 && self.custom_setting("editor.occurrencesHighlight", true) {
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
                let sticky_rect = Rect::from_min_size(Pos2::new(text_left, rect.top() + pos as f32 * editor_line_height()), Vec2::new(rect.width() - gutter_w - 112.0, editor_line_height()));
                p.rect_filled(sticky_rect, CornerRadius::ZERO, EDITOR_BG());
                if pos + 1 == sticky_lines.len() {
                    p.line_segment([sticky_rect.left_bottom(), sticky_rect.right_bottom()], Stroke::new(1.0, BORDER()));
                }
                if let Some(text) = editor_lines.get(*symbol_line) {
                    p.text(sticky_rect.left_center() + Vec2::new(0.0, 0.5), Align2::LEFT_CENTER, text.chars().take(118).collect::<String>(), editor_mono(), EDITOR_FG());
                }
                let hit = ui.interact(sticky_rect, ui.id().with(("sticky-scroll", pos)), Sense::click());
                if hit.clicked() {
                    self.editor_scroll_target = visual_line_index(*symbol_line, &hidden_editor_lines).map(|visual| visual as f32 * editor_line_height());
                }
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
        let scroll_target = self.editor_scroll_target.take().map(|target| {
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
        let folding_enabled = self.custom_setting("editor.folding", true);
        let bracket_pair_colorization = self.custom_setting("editor.bracketPairColorization.enabled", true);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let extension = Self::syntax_extension_for(tab);
            let is_rust_file = extension == "rs";
            let semantic_ranges: Vec<(usize, usize, Color32)> = tab.path.as_ref()
                .and_then(|path| self.lsp_semantic_tokens.get(path))
                .map(|tokens| tokens.iter().map(|(line, col, length, kind)| {
                    let start = byte_index_at(&tab.content, *line, *col);
                    let end = byte_index_at(&tab.content, *line, col + length);
                    (start, end, semantic_token_color(kind))
                }).collect())
                .unwrap_or_default();
            let word_wrap = self.word_wrap;
            let folded_lines = tab.folded_lines.clone();
            let visual_rows = if folding_enabled {
                let layout_lines: Vec<&str> = tab.content.lines().collect();
                editor_line_count(&tab.content).saturating_sub(folded_hidden_lines_with_ranges(&layout_lines, &folded_lines, &active_lsp_folds).len()).max(1)
            } else { line_count };
            let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                let mut job = highlight_job_with_tokens(buf.as_str(), &extension, &semantic_ranges);
                if folding_enabled {
                    let layout_lines: Vec<&str> = buf.as_str().lines().collect();
                    let mut folded_lines = folded_lines.clone();
                if !active_lsp_folds.is_empty() {
                    folded_lines.retain(|line| active_lsp_folds.iter().any(|(start, _)| start == line) || fold_region_end(&layout_lines, *line).is_some());
                }
                apply_folding_to_layout(&mut job, buf.as_str(), &layout_lines, &folded_lines, &active_lsp_folds);
                }
                job.wrap.max_width = if word_wrap { wrap_width } else { f32::INFINITY };
                ui.fonts_mut(|f| f.layout_job(job))
            };
            ui.scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt("editor-text-scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if let Some(offset) = scroll_target { scroll_area = scroll_area.vertical_scroll_offset(offset); }
                let content_before_edit = tab.content.clone();
                let restore_cursor_position = if self.editor_cursor_restore { Some((tab.cursor_line, tab.cursor_col)) } else { None };
                let primary_before_edit = self.previous_primary_cursor;
                let scroll_output = scroll_area.show(ui, |ui| {
                        egui::TextEdit::multiline(&mut tab.content)
                            .interactive(!tab.read_only && !self.command_palette && !(self.terminal_focused && self.panel_visible && self.bottom_tab == 3))
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .font(editor_mono())
                            .text_color(EDITOR_FG())
                            .desired_width(text_rect.width())
                            .desired_rows(visual_rows + 2)
                            .layouter(&mut layouter)
                            .show(ui)
                    });
                self.editor_scroll = scroll_output.state.clamped_offset().y;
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
                    self.editor_selection_len = selection_end.index.0.saturating_sub(selection_start.index.0);
                    self.editor_selection_start = selection_start.index.0;
                    self.editor_selection_end = selection_end.index.0;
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
                if let Some((restore_line, restore_col)) = restore_cursor_position {
                    let line_start: usize = tab.content.lines().take(restore_line).map(|line| line.chars().count() + 1).sum();
                    let cursor_index = line_start + restore_col;
                    let mut state = output.state.clone();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor_index))));
                    state.store(ui.ctx(), output.response.id);
                    tab.cursor_line = restore_line;
                    tab.cursor_col = restore_col;
                    self.previous_primary_cursor = cursor_index;
                    self.editor_cursor_restore = false;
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
                if !tab.welcome && !tab.settings_ui && !tab.keybindings_ui {
                    let chars: Vec<char> = tab.content.chars().collect();
                    let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                    let cursor_index = line_start + tab.cursor_col;
                    let bracket_index = [cursor_index, cursor_index.saturating_sub(1)].into_iter().find(|index| chars.get(*index).is_some_and(|ch| matches!(ch, '(' | ')' | '[' | ']' | '{' | '}')));
                    if let Some(start_index) = bracket_index {
                        let start_ch = chars[start_index];
                        let forward = matches!(start_ch, '(' | '[' | '{');
                        let (open, close) = match start_ch { '(' | ')' => ('(', ')'), '[' | ']' => ('[', ']'), _ => ('{', '}') };
                        let mut depth = 0isize;
                        let mut matched = None;
                        if forward {
                            for index in start_index..chars.len() {
                                if chars[index] == open { depth += 1; }
                                if chars[index] == close { depth -= 1; }
                                if depth == 0 { matched = Some(index); break; }
                            }
                        } else {
                            for index in (0..=start_index).rev() {
                                if chars[index] == close { depth += 1; }
                                if chars[index] == open { depth -= 1; }
                                if depth == 0 { matched = Some(index); break; }
                            }
                        }
                        let positions_of = |target: usize| {
                            let mut offset = 0usize;
                            for (line, text) in tab.content.lines().enumerate() {
                                let len = text.chars().count() + 1;
                                if target < offset + len { return Some((line, target - offset)); }
                                offset += len;
                            }
                            None
                        };
                        let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                        for target in [start_index, matched.unwrap_or(start_index)] {
                            if let Some((line, col)) = positions_of(target) {
                                let Some(visual_line) = visual_line_index(line, &hidden_editor_lines) else { continue; };
                                let x = text_left + col as f32 * char_w;
                                let y = rect.top() + visual_line as f32 * editor_line_height() - self.editor_scroll + 2.0;
                                if y > rect.top() && y < rect.bottom() {
                                    p.rect_stroke(Rect::from_min_size(Pos2::new(x, y), Vec2::new(char_w, editor_line_height() - 4.0)), CornerRadius::same(2), Stroke::new(1.0, Color32::from_rgb(0x7d, 0x7d, 0x7d)), StrokeKind::Inside);
                                }
                            }
                        }
                    }
                }
                if !tab.welcome && !tab.settings_ui && !tab.keybindings_ui && bracket_pair_colorization {
                    let colors = [
                        Color32::from_rgb(0xff, 0xd7, 0x00),
                        Color32::from_rgb(0xda, 0x70, 0xd6),
                        Color32::from_rgb(0x17, 0x9f, 0xff),
                    ];
                    let mut stack: Vec<char> = Vec::new();
                    let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    let first_visible = first_line;
                    let last_visible = (first_line + (rect.height() / editor_line_height()) as usize + 3).min(tab.content.lines().count());
                    for (line, text) in tab.content.lines().enumerate() {
                        for (col, ch) in text.chars().enumerate() {
                            let depth = match ch {
                                '(' | '[' | '{' => { let depth = stack.len(); stack.push(ch); Some(depth) }
                                ')' | ']' | '}' => {
                                    let expected = match ch { ')' => '(', ']' => '[', _ => '{' };
                                    if stack.last() == Some(&expected) { stack.pop(); Some(stack.len()) } else { Some(0) }
                                }
                                _ => None,
                            };
                            if let Some(depth) = depth {
                                let visual_line = visual_line_index(line, &hidden_editor_lines).unwrap_or(usize::MAX);
                                if visual_line >= first_visible && visual_line < last_visible {
                                    let x = text_left + col as f32 * char_w;
                                    if x + char_w > rect.right() - 107.0 { continue; }
                                    let y = rect.top() + visual_line as f32 * editor_line_height() - self.editor_scroll + editor_line_height() * 0.5;
                                    p.text(Pos2::new(x, y), Align2::LEFT_CENTER, ch.to_string(), editor_mono(), colors[depth % colors.len()]);
                                }
                            }
                        }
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
                if completion_popup.is_none() {
                    if let Some(line_text) = tab.content.lines().nth(tab.cursor_line) {
                        let before_cursor: String = line_text.chars().take(tab.cursor_col).collect();
                        if let Some(open_paren) = before_cursor.rfind('(') {
                            let callee: String = before_cursor[..open_paren].chars().rev().take_while(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == '!').collect::<String>().chars().rev().collect();
                            let active_arg = before_cursor[open_paren + 1..].matches(',').count() + 1;
                            let mut display = completion_documentation(&callee).map(|(signature, documentation)| (signature.to_string(), format!("argument {active_arg} — {documentation}")));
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
                                let width = 430.0;
                                let height = 70.0;
                                let char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                                let x = (text_left + tab.cursor_col as f32 * char_w - 24.0).clamp(rect.left() + 8.0, rect.right() - width - 8.0);
                                let y = (rect.top() + cursor_visual_line as f32 * editor_line_height() - self.editor_scroll - height - 4.0).max(rect.top() + 4.0);
                                let tip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
                                p.rect_filled(tip, CornerRadius::same(4), PANEL_ALT());
                                p.rect_stroke(tip, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                                p.text(tip.left_top() + Vec2::new(11.0, 17.0), Align2::LEFT_CENTER, signature.chars().take(74).collect::<String>(), mono(11.5), EDITOR_FG());
                                p.text(tip.left_top() + Vec2::new(11.0, 39.0), Align2::LEFT_CENTER, documentation.chars().take(82).collect::<String>(), font(10.5), FG_DIM());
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
                                let width = 365.0;
                                let height = 22.0 + lines.len() as f32 * 17.0;
                                let x = (hover_pos.x + 9.0).min(rect.right() - width - 8.0);
                                let y = (hover_pos.y + 15.0).min(rect.bottom() - height - 8.0);
                                let tip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
                                p.rect_filled(tip, CornerRadius::same(4), PANEL_ALT());
                                p.rect_stroke(tip, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                                for (line_index, line) in lines.iter().take(7).enumerate() {
                                    let font_id = if line_index == 0 { mono(11.5) } else { font(10.5) };
                                    let color = if line_index == 0 { EDITOR_FG() } else { FG_DIM() };
                                    p.text(tip.left_top() + Vec2::new(11.0, 15.0 + line_index as f32 * 17.0), Align2::LEFT_CENTER, line.chars().take(70).collect::<String>(), font_id, color);
                                }
                            }
                        }
                    }
                }
                if let Some((items, pos, popup_prefix_start, popup_cursor_byte)) = &completion_popup {
                    let width = 278.0;
                    let height = items.len() as f32 * 22.0 + 6.0;
                    let popup = Rect::from_min_size(*pos, Vec2::new(width, height));
                    p.rect_filled(popup, CornerRadius::same(4), PANEL_ALT());
                    p.rect_stroke(popup, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                    for (index, (item, kind)) in items.iter().enumerate() {
                        let row = Rect::from_min_size(Pos2::new(popup.left() + 2.0, popup.top() + 3.0 + index as f32 * 22.0), Vec2::new(width - 4.0, 22.0));
                        if index == self.completion_selected { p.rect_filled(row, CornerRadius::ZERO, Color32::from_rgb(0x04, 0x3f, 0x5e)); }
                        let response = Self::hover_response(ui, row, &format!("completion-{index}"));
                        if response.hovered() && index != self.completion_selected { p.rect_filled(row, CornerRadius::ZERO, Color32::from_white_alpha(8)); }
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
                        p.text(row.left_center() + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, item, mono(11.5), EDITOR_FG());
                        let detail_text = self.lsp_completion_details.get(item).cloned().unwrap_or_default();
                        let detail_text = if detail_text.len() > 30 { format!("{}…", detail_text.chars().take(29).collect::<String>()) } else { detail_text };
                        p.text(row.right_center() + Vec2::new(-9.0, 0.0), Align2::RIGHT_CENTER, detail_text, font(9.5), FG_DIM());
                        if response.clicked() {
                            completion_apply = Some((*popup_prefix_start, *popup_cursor_byte, item.clone()));
                            self.completion_open = false;
                            self.completion_explicit = false;
                        }
                    }
                    if let Some((item, _)) = items.get(self.completion_selected) {
                        let documentation = self.lsp_completion_docs.get(item).cloned()
                            .or_else(|| completion_documentation(item).map(|(signature, documentation)| format!("{signature}
{documentation}")));
                        if let Some(documentation) = documentation.filter(|text| !text.is_empty()) {
                            let lines: Vec<String> = documentation.lines().map(str::to_string).collect();
                            let doc_width = 315.0;
                            let doc_height = 20.0 + lines.len().min(8) as f32 * 16.0;
                            let doc_x = (popup.right() + 5.0).min(rect.right() - doc_width - 8.0);
                            let doc_rect = Rect::from_min_size(Pos2::new(doc_x, popup.top()), Vec2::new(doc_width, doc_height));
                            p.rect_filled(doc_rect, CornerRadius::same(4), PANEL_ALT());
                            p.rect_stroke(doc_rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                            for (line_index, line) in lines.iter().take(8).enumerate() {
                                p.text(doc_rect.left_top() + Vec2::new(10.0, 13.0 + line_index as f32 * 16.0), Align2::LEFT_CENTER, line.chars().take(58).collect::<String>(), if line_index == 0 { mono(10.5) } else { font(10.0) }, if line_index == 0 { EDITOR_FG() } else { FG_DIM() });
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
                if self.editor_focus_request {
                    output.response.request_focus();
                    self.editor_focus_request = false;
                }
                self.editor_focused = output.response.has_focus();
                if self.auto_close_backtrack > 0 || self.overtype_forward > 0 {
                    if let Some(cursor) = output.cursor_range {
                        let index = if self.overtype_forward > 0 { cursor.primary.index.0 + self.overtype_forward } else { cursor.primary.index.0.saturating_sub(self.auto_close_backtrack) };
                        let mut state = output.state.clone();
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(index))));
                        state.store(ui.ctx(), output.response.id);
                    }
                    self.auto_close_backtrack = 0;
                    self.overtype_forward = 0;
                }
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
                if self.jump_bracket_pending {
                    let chars: Vec<char> = tab.content.chars().collect();
                    let line_start: usize = tab.content.lines().take(tab.cursor_line).map(|line| line.chars().count() + 1).sum();
                    let cursor_index = line_start + tab.cursor_col;
                    if let Some(start_index) = [cursor_index, cursor_index.saturating_sub(1)].into_iter().find(|index| chars.get(*index).is_some_and(|ch| matches!(ch, '(' | ')' | '[' | ']' | '{' | '}'))) {
                        let start_ch = chars[start_index];
                        let forward = matches!(start_ch, '(' | '[' | '{');
                        let (open, close) = match start_ch { '(' | ')' => ('(', ')'), '[' | ']' => ('[', ']'), _ => ('{', '}') };
                        let mut depth = 0isize;
                        let mut matched = None;
                        if forward {
                            for index in start_index..chars.len() {
                                if chars[index] == open { depth += 1; }
                                if chars[index] == close { depth -= 1; }
                                if depth == 0 { matched = Some(index); break; }
                            }
                        } else {
                            for index in (0..=start_index).rev() {
                                if chars[index] == close { depth += 1; }
                                if chars[index] == open { depth -= 1; }
                                if depth == 0 { matched = Some(index); break; }
                            }
                        }
                        if let Some(target) = matched {
                            let mut state = output.state.clone();
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(target))));
                            state.store(ui.ctx(), output.response.id);
                        }
                    }
                    self.jump_bracket_pending = false;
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

    fn find_regex_object(&self) -> Option<regex::Regex> {
        if self.find_query.is_empty() { return None; }
        let mut pattern = if self.find_regex { self.find_query.clone() } else { regex::escape(&self.find_query) };
        if self.find_whole_word { pattern = format!("\\b(?:{pattern})\\b"); }
        if !self.find_case_sensitive { pattern = format!("(?i){pattern}"); }
        regex::Regex::new(&pattern).ok()
    }

    fn find_matches_detailed(&self) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        let Some(regex) = self.find_regex_object() else { return out; };
        if let Some(tab) = self.tabs.get(self.active_tab) {
            for (line_index, line) in tab.content.lines().enumerate() {
                for found in regex.find_iter(line) {
                    out.push((line_index, line[..found.start()].chars().count(), found.as_str().chars().count().max(1)));
                }
            }
        }
        out
    }

    fn replace_find_match(&mut self, all: bool) {
        let Some(regex) = self.find_regex_object() else { return; };
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let replacement_template = self.replace_query.clone();
            let preserve_case = self.find_preserve_case;
            let replacer = |caps: &regex::Captures| expand_find_replacement(caps, &replacement_template, preserve_case);
            if all {
                tab.content = regex.replace_all(&tab.content, replacer).to_string();
            } else if let Some(captures) = regex.captures_iter(&tab.content).nth(self.find_match_index).or_else(|| regex.captures(&tab.content)) {
                if let Some(found) = captures.get(0) {
                    let replacement = expand_find_replacement(&captures, &replacement_template, preserve_case);
                    tab.content.replace_range(found.range(), &replacement);
                }
            }
        }
    }

    fn find_matches(&self) -> Vec<(usize, usize)> {
        self.find_matches_detailed().into_iter().map(|(line, col, _)| (line, col)).collect()
    }

    fn jump_to_find_match(&mut self, direction: isize) {
        let matches = self.find_matches();
        if matches.is_empty() { return; }
        let len = matches.len() as isize;
        let current = self.find_match_index as isize;
        self.find_match_index = (current + direction).rem_euclid(len) as usize;
        let (line, col) = matches[self.find_match_index];
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.cursor_line = line;
            tab.cursor_col = col;
        }
        self.editor_scroll_target = Some((line as f32 * editor_line_height() - 95.0).max(0.0));
    }

    fn draw_find_widget(&mut self, ui: &mut Ui, crumb_rect: Rect, editor_rect: Rect) {
        let p = ui.painter().clone();
        let width = 355.0;
        let widget = Rect::from_min_size(
            Pos2::new(editor_rect.right() - width - 22.0, crumb_rect.bottom() + 5.0),
            Vec2::new(width, if self.find_replace_open { 59.0 } else { 32.0 }),
        );
        p.rect_filled(widget, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(widget, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let input = Rect::from_min_size(widget.min + Vec2::new(7.0, 5.0), Vec2::new(205.0, 22.0));
        p.rect_filled(input, CornerRadius::same(2), BG());
        p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        let focus_find = self.find_needs_focus;
        let mut keyboard_direction = 0isize;
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(6.0, 1.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut self.find_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).hint_text("Find"));
            if focus_find { response.request_focus(); }
            if response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                keyboard_direction = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
            }
        });
        if keyboard_direction != 0 { self.jump_to_find_match(keyboard_direction); }
        self.find_needs_focus = false;
        if self.find_replace_open {
            let replace_input = Rect::from_min_size(widget.min + Vec2::new(7.0, 32.0), Vec2::new(205.0, 22.0));
            p.rect_filled(replace_input, CornerRadius::same(2), BG());
            p.rect_stroke(replace_input, CornerRadius::same(2), Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
            ui.scope_builder(UiBuilder::new().max_rect(replace_input.shrink2(Vec2::new(6.0, 1.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.replace_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).hint_text("Replace"));
            });
            let replace_rect = Rect::from_min_size(Pos2::new(replace_input.right() + 7.0, replace_input.top()), Vec2::new(49.0, 22.0));
            if Self::text_button(ui, replace_rect, "Replace", "replace-next", false) { self.replace_find_match(false); }
            let all_rect = Rect::from_min_size(Pos2::new(replace_rect.right() + 5.0, replace_input.top()), Vec2::new(69.0, 22.0));
            if Self::text_button(ui, all_rect, "Replace All", "replace-all-editor", false) { self.replace_find_match(true); }
        }
        let matches = self.find_matches().len();
        if self.find_match_index >= matches { self.find_match_index = 0; }
        let label = if self.find_query.is_empty() { "No results".into() } else { format!("{} of {}", if matches > 0 { self.find_match_index + 1 } else { 0 }, matches) };
        p.text(Pos2::new(input.right() + 8.0, widget.center().y), Align2::LEFT_CENTER, label, font(10.5), FG_DIM());
        let mode_count = if self.find_replace_open { 4 } else { 3 };
        for (i, icon) in [icons::CASE_SENSITIVE, icons::WHOLE_WORD, icons::REGEX, icons::PRESERVE_CASE].iter().enumerate().take(mode_count) {
            let center = Pos2::new(input.right() - 62.0 + i as f32 * 17.0, input.center().y);
            let r = Rect::from_center_size(center, Vec2::splat(16.0));
            let active = match i { 0 => self.find_case_sensitive, 1 => self.find_whole_word, 2 => self.find_regex, _ => self.find_preserve_case };
            if Self::draw_icon_button_sized(ui, r, *icon, &format!("find-mode-{i}"), active, 9.5) {
                match i { 0 => self.find_case_sensitive = !self.find_case_sensitive, 1 => self.find_whole_word = !self.find_whole_word, 2 => self.find_regex = !self.find_regex, _ => self.find_preserve_case = !self.find_preserve_case }
                self.find_match_index = 0;
            }
        }
        for (i, icon) in [icons::CHEVRON_UP, icons::CHEVRON_DOWN, icons::CLOSE].iter().enumerate() {
            let center = Pos2::new(widget.right() - 20.0 - (2 - i) as f32 * 25.0, widget.center().y);
            let r = Rect::from_center_size(center, Vec2::splat(22.0));
            let response = Self::hover_response(ui, r, &format!("find-button-{i}"));
            Self::paint_hover(ui, &response, r, 3, 0x18);
            p.text(center, Align2::CENTER_CENTER, icon.to_string(), font(10.5), FG_DIM());
            if response.clicked() {
                if i == 0 { self.jump_to_find_match(-1); }
                if i == 1 { self.jump_to_find_match(1); }
                if i == 2 { self.find_visible = false; }
            }
        }
    }


    fn active_diagnostics(&self) -> Vec<(usize, usize, usize, usize, String, u64)> {
        let Some(tab) = self.tabs.get(self.active_tab) else { return Vec::new(); };
        let mut diagnostics: Vec<_> = simple_diagnostics(&tab.content).into_iter()
            .map(|(line, col, message)| (line, col, line, col + 1, message, 1))
            .collect();
        if matches!(Self::syntax_extension_for(tab).as_str(), "json" | "jsonc") {
            let cleaned = strip_jsonc(&tab.content);
            if let Err(error) = serde_json::from_str::<serde_json::Value>(&cleaned) {
                diagnostics.push((error.line().saturating_sub(1), error.column().saturating_sub(1), error.line().saturating_sub(1), error.column(), format!("JSON: {error}"), 1));
            }
        }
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
        self.reference_results = None;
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
                        line += delta_line;
                        col = if delta_line == 0 { col + delta_start } else { delta_start };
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
                self.reference_results = if results.is_empty() { None } else { Some(results) };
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
        self.terminal_parser = std::sync::Arc::new(std::sync::Mutex::new(vt100::Parser::new(rows.max(1), cols.max(1), 1000)));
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
        self.terminal_explicitly_closed = false;
        self.terminal_focused = true;
        self.store_active_terminal();
        self.clear_active_terminal_state();
        self.terminal_shell = shell;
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
        self.terminal_parser = std::sync::Arc::new(std::sync::Mutex::new(vt100::Parser::new(rows.max(1), cols.max(1), 1000)));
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
        let response = ui.interact(body, ui.id().with("terminal-input-area"), Sense::click_and_drag());
        let grid_pos = |pos: Pos2| {
            let col = ((pos.x - body.left() - 12.0) / ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'))).floor().max(0.0) as usize;
            let row = ((pos.y - body.top() - 5.0) / 17.0).floor().max(0.0) as usize;
            (row, col)
        };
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
        let tabs = ["Problems", "Output", "Debug Console", "Terminal", "Ports"];
        let mut x = rect.left() + 18.0;
        let mut clicked_tab = None;
        for (i, label) in tabs.iter().enumerate() {
            let width = label.len() as f32 * 7.0 + 12.0;
            let rr = Rect::from_min_size(Pos2::new(x - 7.0, rect.top() + 6.0), Vec2::new(width + 12.0, 29.0));
            let response = Self::hover_response(ui, rr, &format!("bottom-tab-{label}"));
            if response.clicked() { clicked_tab = Some(i); }
            let active = i == self.bottom_tab;
            p.text(Pos2::new(x, rect.top() + 19.0), Align2::LEFT_CENTER, *label, font(11.0), if active { FG() } else { FG_DIM() });
            if active {
                p.line_segment([Pos2::new(x - 2.0, rect.top() + 34.0), Pos2::new(x + width - 9.0, rect.top() + 34.0)], Stroke::new(1.0, ACCENT()));
            }
            x += width + 12.0;
        }
        if let Some(tab) = clicked_tab { self.bottom_tab = tab; }
        if self.bottom_tab == 3 {
            let new_terminal = Rect::from_center_size(Pos2::new(rect.right() - 164.0, rect.top() + 19.0), Vec2::splat(24.0));
            let new_response = ui.interact(new_terminal, ui.id().with("terminal-new-hit"), Sense::click());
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
                let hit = ui.interact(other_rect, ui.id().with(("terminal-split-focus", other)), Sense::click());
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
                let terminal_char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                paint_terminal_surface(&p, terminal_char_w, &self.terminal_parser, active_terminal_body, self.terminal_focused, cursor_blinking, self.terminal_selection, self.terminal_find_visible.then_some((self.terminal_find_query.as_str(), self.terminal_find_match)), &self.terminal_commands);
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
                    let inactive_char_w = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
                    paint_terminal_surface(&p, inactive_char_w, &stored.parser, other_rect, false, cursor_blinking, None, None, &stored.commands);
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
                let mut problems: Vec<(PathBuf, usize, usize, String, u64)> = Vec::new();
                for diagnostics in [&self.lsp_diagnostics, &self.task_diagnostics, &self.extension_diagnostics] {
                    for (path, diagnostics) in diagnostics {
                        for (line, col, _, _, message, severity) in diagnostics {
                            problems.push((path.clone(), *line, *col, message.clone(), *severity));
                        }
                    }
                }
                problems.sort_by_key(|(path, line, col, _, _)| (path.clone(), *line, *col));
                if problems.is_empty() {
                    p.text(body.left_top() + Vec2::new(18.0, 8.0), Align2::LEFT_TOP, "No problems have been detected in the workspace.", mono(11.5), FG_DIM());
                } else {
                    let mut y = body.top() + 5.0;
                    let mut open_problem = None;
                    for (index, (path, line, col, message, severity)) in problems.iter().take(14).enumerate() {
                        let row = Rect::from_min_size(Pos2::new(body.left() + 5.0, y), Vec2::new(body.width() - 10.0, 20.0));
                        let response = Self::hover_response(ui, row, &format!("problem-{index}"));
                        Self::paint_hover(ui, &response, row, 2, 0x10);
                        let color = if *severity == 1 { Color32::from_rgb(0xe5, 0x14, 0x28) } else { Color32::from_rgb(0xe5, 0xba, 0x7d) };
                        let relative = path.strip_prefix(&self.workspace).unwrap_or(path).to_string_lossy();
                        p.text(row.left_center() + Vec2::new(13.0, 0.0), Align2::CENTER_CENTER, if *severity == 1 { icons::ERROR } else { icons::WARNING }.to_string(), font(10.5), color);
                        p.text(row.left_center() + Vec2::new(31.0, 0.0), Align2::LEFT_CENTER, message.chars().take(72).collect::<String>(), font(10.5), FG());
                        p.text(row.right_center() + Vec2::new(-12.0, 0.0), Align2::RIGHT_CENTER, format!("{} [{}, {}]", relative, line + 1, col + 1), font(10.0), FG_DIM());
                        if response.clicked() { open_problem = Some((path.clone(), *line, *col)); }
                        y += 20.0;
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
            } else {
                let body_text = match self.bottom_tab {
                    1 => self.output_log.iter().rev().take(8).rev().cloned().collect::<Vec<_>>().join("\n"),
                    2 => if self.output_log.is_empty() {
                        if self.debug_active { "Debug session is active. Evaluate expressions below.".to_string() } else { "Start a debug session to evaluate expressions.".to_string() }
                    } else {
                        self.output_log.iter().rev().take(8).rev().cloned().collect::<Vec<_>>().join("\n")
                    },
                    _ => "No ports are currently forwarded.".to_string(),
                };
                p.text(body.left_top() + Vec2::new(18.0, 8.0), Align2::LEFT_TOP, body_text, mono(11.5), FG_DIM());
            }
        }
    }

    fn draw_chat(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let card_radius = CornerRadius::same(FLOATING_PANEL_RADIUS);
        p.rect_filled(rect, card_radius, BG());
        p.rect_stroke(rect, card_radius, Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TAB_H));
        let top_radius = CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 };
        p.rect_filled(header, top_radius, PANEL_ALT());
        let chat_tab = Rect::from_min_size(rect.min + Vec2::new(1.0, 1.0), Vec2::new(55.0, TAB_H - 1.0));
        p.rect_filled(chat_tab, top_radius, BG());
        p.line_segment([chat_tab.left_top(), chat_tab.left_bottom()], Stroke::new(1.0, BORDER()));
        p.line_segment([chat_tab.left_top() + Vec2::new(4.0, 0.0), chat_tab.right_top() + Vec2::new(-4.0, 0.0)], Stroke::new(1.0, BORDER()));
        p.line_segment([chat_tab.right_top(), chat_tab.right_bottom()], Stroke::new(1.0, BORDER()));
        p.text(header.left_center() + Vec2::new(15.0, 0.0), Align2::LEFT_CENTER, "Chat", font(11.5), FG());
        // Chat title actions: new chat/dropdown, open in editor, overflow, maximize, close.
        for (i, (center_x, icon, size)) in [
            (-147.0, icons::ADD, 15.0),
            (-131.0, icons::CHEVRON_DOWN, 11.0),
            (-108.0, icons::LAYOUT, 15.0),
            (-82.0, icons::ELLIPSIS, 13.0),
            (-46.0, icons::SCREEN_FULL, 14.0),
            (-20.0, icons::CLOSE, 14.0),
        ].iter().enumerate() {
            let r = Rect::from_center_size(Pos2::new(rect.right() + center_x, rect.top() + 16.0), Vec2::new(22.0, 24.0));
            let clicked = Self::draw_icon_button_sized(ui, r, *icon, &format!("chat-tool-{i}"), false, *size);
            if clicked && i == 5 { self.chat_visible = false; }
        }
        p.line_segment(
            [Pos2::new(rect.right() - 62.0, rect.top() + 7.0), Pos2::new(rect.right() - 62.0, rect.top() + 26.0)],
            Stroke::new(1.0, BORDER()),
        );

        let center = Pos2::new(rect.center().x - 6.0, rect.top() + 223.0);
        if self.chat_messages.is_empty() {
            p.text(center, Align2::CENTER_CENTER, icons::CHAT_SPARKLE.to_string(), font(39.0), FG_DIM());
            p.text(center + Vec2::new(0.0, 55.0), Align2::CENTER_CENTER, "Build with Agent", bold(13.0), FG());
            p.text(center + Vec2::new(0.0, 77.0), Align2::CENTER_CENTER, "AI responses may be inaccurate", font(12.0), FG_DIM());
            let link_text = "Generate Agent Instructions";
            let suffix_text = " to onboard";
            let link_w = ui.fonts_mut(|f| f.layout_no_wrap(link_text.to_string(), font(12.0), LINK()).size().x);
            let suffix_w = ui.fonts_mut(|f| f.layout_no_wrap(suffix_text.to_string(), font(10.5), FG_DIM()).size().x);
            let combined_left = center.x - (link_w + suffix_w) * 0.5;
            p.text(Pos2::new(combined_left, center.y + 96.0), Align2::LEFT_CENTER, link_text, font(12.0), LINK());
            p.text(Pos2::new(combined_left + link_w, center.y + 96.0), Align2::LEFT_CENTER, suffix_text, font(12.0), FG_DIM());
            p.text(center + Vec2::new(0.0, 113.0), Align2::CENTER_CENTER, "AI onto your codebase.", font(12.0), FG_DIM());
        } else {
            let mut message_y = rect.top() + 48.0;
            for (role, text) in self.chat_messages.iter().rev().take(12).rev() {
                let label_color = if role == "You" { ACCENT() } else { FG_DIM() };
                p.text(Pos2::new(rect.left() + 16.0, message_y), Align2::LEFT_CENTER, role.clone(), bold(10.5), label_color);
                p.text(Pos2::new(rect.left() + 16.0, message_y + 18.0), Align2::LEFT_CENTER, text.chars().take(54).collect::<String>(), font(10.5), FG());
                message_y += 48.0;
            }
        }

        // Copilot enrollment card and composer are contiguous in the reference UI.
        let card = Rect::from_min_size(Pos2::new(rect.left() + 13.0, rect.bottom() - 284.0), Vec2::new(rect.width() - 26.0, 149.0));
        let card_radius = CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
        p.rect_filled(card, card_radius, Color32::from_rgb(0x20, 0x25, 0x28));
        p.rect_stroke(card, card_radius, Stroke::new(1.0, Color32::from_rgb(0x33, 0x35, 0x36)), StrokeKind::Inside);
        p.text(card.left_top() + Vec2::new(13.0, 17.0), Align2::CENTER_CENTER, icons::INFO.to_string(), font(13.0), FG_DIM());
        p.text(card.left_top() + Vec2::new(29.0, 21.0), Align2::LEFT_CENTER, "Choose how you want to use", bold(12.0), FG());
        p.text(card.left_top() + Vec2::new(29.0, 39.0), Align2::LEFT_CENTER, "Copilot.", bold(12.0), FG());
        p.text(card.left_top() + Vec2::new(29.0, 61.0), Align2::LEFT_CENTER, "Sign in to use GitHub Copilot", font(12.0), FG());
        p.text(card.left_top() + Vec2::new(29.0, 79.0), Align2::LEFT_CENTER, "models, or add a model with your", font(12.0), FG());
        p.text(card.left_top() + Vec2::new(29.0, 97.0), Align2::LEFT_CENTER, "own API key.", font(12.0), FG());
        p.text(Pos2::new(card.right() - 133.0, card.bottom() - 25.0), Align2::CENTER_CENTER, "Add Models", font(11.2), FG_DIM());
        let sign = Rect::from_min_size(Pos2::new(card.right() - 82.0, card.bottom() - 36.0), Vec2::new(64.0, 24.0));
        Self::text_button(ui, sign, "Sign In", "chat-card-sign", true);

        let input = Rect::from_min_size(Pos2::new(rect.left() + 13.0, card.bottom()), Vec2::new(rect.width() - 26.0, 103.0));
        let input_radius = CornerRadius { nw: 0, ne: 0, sw: 5, se: 5 };
        p.rect_filled(input, input_radius, BG());
        p.rect_stroke(input, input_radius, Stroke::new(1.0, INPUT_BORDER()), StrokeKind::Inside);
        hline(&p, input, input.top(), INPUT_BORDER());
        if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| !t.welcome) {
            let chip = Rect::from_min_size(Pos2::new(input.left() + 6.0, input.top() + 9.0), Vec2::new(106.0, 24.0));
            p.text(chip.left_center() + Vec2::new(13.0, 0.0), Align2::CENTER_CENTER, icons::ADD.to_string(), font(13.0), FG_DIM());
            p.text(chip.left_center() + Vec2::new(36.0, 0.0), Align2::CENTER_CENTER, icons::INFO.to_string(), font(13.0), Color32::from_rgb(0x51,0x9a,0xba));
            p.text(chip.left_center() + Vec2::new(52.0, 0.0), Align2::LEFT_CENTER, tab.title.clone(), italic(11.0), FG());
        }
        let chat_edit = Rect::from_min_size(input.left_top() + Vec2::new(6.0, 33.0), Vec2::new(input.width() - 19.0, 33.0));
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        ui.scope_builder(UiBuilder::new().max_rect(chat_edit).layout(Layout::left_to_right(Align::Center)), |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut self.chat_input).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.0)).text_color(FG()).hint_text("Chat with Copilot").desired_width(chat_edit.width()));
            if response.lost_focus() && enter_pressed && !self.chat_input.trim().is_empty() {
                let prompt = self.chat_input.trim().to_string();
                self.chat_messages.push(("You".into(), prompt.clone()));
                self.chat_messages.push(("Copilot".into(), "Sign in or add a model to use Copilot chat.".into()));
                self.chat_input.clear();
            }
        });
        p.text(input.left_bottom() + Vec2::new(13.0, -20.0), Align2::CENTER_CENTER, icons::ADD.to_string(), font(14.0), FG_DIM());
        p.text(input.left_bottom() + Vec2::new(38.0, -20.0), Align2::LEFT_CENTER, "Models", font(10.5), FG_DIM());
        p.text(input.right_bottom() + Vec2::new(-45.0, -20.0), Align2::CENTER_CENTER, icons::MIC.to_string(), font(14.0), FG_DIM());
        p.text(input.right_bottom() + Vec2::new(-19.0, -20.0), Align2::CENTER_CENTER, icons::ARROW_UP.to_string(), font(14.0), FG_DIM());
                p.text(Pos2::new(rect.left() + 17.0, rect.bottom() - 15.0), Align2::LEFT_CENTER, format!("{}  Copilot   {}", icons::COPILOT, icons::KEYBOARD), font(10.0), FG_DIM());
    }

    fn draw_statusbar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let focused = ui.input(|i| i.viewport().focused).unwrap_or(true);
        let normal_background = if focused { WORKBENCH_2026_DARK.status_bar_background } else { EDITOR_BG() };
        p.rect_filled(rect, CornerRadius::ZERO, if self.debug_active { WORKBENCH_2026_DARK.status_bar_debugging_background } else { normal_background });
        p.text(Pos2::new(rect.left() + 26.0, rect.center().y - 1.5), Align2::CENTER_CENTER, icons::REMOTE.to_string(), font(12.0), FG());
        if !self.workspace_trusted {
            let pill = Rect::from_min_size(Pos2::new(rect.left() + 36.0, rect.top() + 4.0), Vec2::new(128.0, 24.0));
            p.rect_filled(pill, CornerRadius::same(3), ACCENT());
            p.text(pill.left_center() + Vec2::new(17.0, 0.0), Align2::CENTER_CENTER, icons::SHIELD.to_string(), font(13.0), Color32::WHITE);
            p.text(pill.left_center() + Vec2::new(31.0, 0.0), Align2::LEFT_CENTER, "Restricted Mode", font(11.0), Color32::WHITE);
        }
        let problem_count = self.active_diagnostics().iter().filter(|diagnostic| diagnostic.5 == 1).count();
        let warning_count = self.active_diagnostics().iter().filter(|diagnostic| diagnostic.5 == 2).count();
        let _ = self.git_status();
        let branch = self.git_branch_cache.clone();
        let mut status_x = if self.workspace_trusted { 48.0 } else { 177.0 };
        if !branch.is_empty() {
            let branch_rect = Rect::from_min_size(Pos2::new(rect.left() + status_x - 4.0, rect.top() + 3.0), Vec2::new(34.0 + branch.len() as f32 * 6.5, rect.height() - 6.0));
            let branch_response = Self::hover_response(ui, branch_rect, "status-branch");
            Self::paint_hover(ui, &branch_response, branch_rect, 3, 0x14);
            if branch_response.clicked() { self.activity = Activity::SourceControl; self.sidebar_visible = true; }
            let dirty_mark = if self.git_status_cache.trim().is_empty() { "" } else { "*" };
            p.text(rect.left_center() + Vec2::new(status_x, 0.0), Align2::LEFT_CENTER, format!("{} {}{}", icons::SOURCE_CONTROL, branch, dirty_mark), font(11.5), FG_DIM());
            status_x += 30.0 + branch.len() as f32 * 6.5 + if dirty_mark.is_empty() { 0.0 } else { 6.0 };
            if self.git_has_upstream || self.git_ahead > 0 || self.git_behind > 0 || !self.git_has_upstream {
                let sync_text = if self.git_has_upstream { format!("{}↓{} ↑{}", icons::SYNC, self.git_behind, self.git_ahead) } else { format!("{} Publish", icons::CLOUD_UPLOAD) };
                let sync_rect = Rect::from_min_size(Pos2::new(rect.left() + status_x - 2.0, rect.top() + 3.0), Vec2::new(62.0, rect.height() - 6.0));
                let sync_response = Self::hover_response(ui, sync_rect, "status-git-sync");
                Self::paint_hover(ui, &sync_response, sync_rect, 3, 0x14);
                if sync_response.clicked() {
                    if !self.git_has_upstream {
                        let workspace = self.workspace.clone();
                        std::thread::spawn(move || {
                            let _ = crate::quiet_command("git").args(["push", "-u", "origin", "HEAD"]).current_dir(workspace).output();
                        });
                        self.notify("Publishing branch");
                    } else if self.custom_setting("git.confirmSync", true) {
                        self.confirm_git_sync = true;
                    } else {
                        self.start_git_sync();
                    }
                }
                p.text(rect.left_center() + Vec2::new(status_x, 0.0), Align2::LEFT_CENTER, sync_text, font(10.5), FG_DIM());
                status_x += 66.0;
            }
        }
        let problems_rect = Rect::from_min_size(Pos2::new(rect.left() + status_x - 5.0, rect.top() + 3.0), Vec2::new(72.0, rect.height() - 6.0));
        let problems_response = Self::hover_response(ui, problems_rect, "status-problems");
        Self::paint_hover(ui, &problems_response, problems_rect, 3, 0x14);
        if problems_response.clicked() { self.panel_visible = true; self.bottom_tab = 0; }
        p.text(rect.left_center() + Vec2::new(status_x, 0.0), Align2::LEFT_CENTER, format!("{} {}   {} {}", icons::ERROR, problem_count, icons::WARNING, warning_count), font(13.0), FG_DIM());
        status_x += 76.0;
        let mut status_items: Vec<(String, String, bool, String)> = self.extension_status_items.values().cloned().collect();
        status_items.sort();
        for (text, tooltip, visible, command) in status_items {
            if !visible || text.is_empty() { continue; }
            let width = text.chars().count() as f32 * 6.4 + 13.0;
            let item_rect = Rect::from_min_size(Pos2::new(rect.left() + status_x - 3.0, rect.top() + 3.0), Vec2::new(width, rect.height() - 6.0));
            let response = Self::hover_response(ui, item_rect, &format!("extension-status-{text}"));
            Self::paint_hover(ui, &response, item_rect, 3, 0x14);
            if !tooltip.is_empty() { response.clone().on_hover_text(tooltip); }
            if response.clicked() && !command.is_empty() { self.extension_host.execute_command(&command); }
            p.text(rect.left_center() + Vec2::new(status_x, 0.0), Align2::LEFT_CENTER, codicon_markup(&text), font(11.0), FG_DIM());
            status_x += width + 5.0;
        }
        if let Ok(update) = self.update_state.lock() {
            if update.update_ready {
                let update_rect = Rect::from_min_size(Pos2::new(rect.left() + 252.0, rect.top() + 3.0), Vec2::new(190.0, rect.height() - 6.0));
                let response = Self::hover_response(ui, update_rect, "status-update-restart");
                Self::paint_hover(ui, &response, update_rect, 3, 0x14);
                if response.clicked() && update.restart_required {
                    if let Ok(exe) = std::env::current_exe() {
                        if crate::quiet_command(exe).arg(&self.workspace).spawn().is_ok() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                }
                p.text(rect.left_center() + Vec2::new(256.0, 0.0), Align2::LEFT_CENTER, update.detail.clone(), font(11.0), ACCENT());
            }
        }

        let (line, col, lang) = self.tabs.get(self.active_tab).map(|t| {
            let lang = if t.welcome { String::new() } else { Self::language_for(t) };
            (t.cursor_line + 1, t.cursor_col + 1, lang)
        }).unwrap_or((1, 1, String::new()));
        let bell = Rect::from_center_size(rect.right_center() + Vec2::new(-26.0, 0.0), Vec2::splat(26.0));
        if Self::draw_icon_button(ui, bell, icons::BELL, "status-bell", false) {
            self.notification_center_open = !self.notification_center_open;
        }
        let copilot_rect = Rect::from_center_size(rect.right_center() + Vec2::new(-57.0, -1.5), Vec2::splat(25.0));
        let copilot_response = Self::hover_response(ui, copilot_rect, "status-copilot");
        Self::paint_hover(ui, &copilot_response, copilot_rect, 3, 0x14);
        if copilot_response.clicked() { self.chat_visible = !self.chat_visible; }
        p.text(rect.right_center() + Vec2::new(-57.0, -1.5), Align2::CENTER_CENTER, icons::COPILOT.to_string(), font(12.0), FG_DIM());
        if !lang.is_empty() {
            let base = rect.right();
            let position_rect = Rect::from_min_size(Pos2::new(base - 402.0, rect.top() + 3.0), Vec2::new(112.0, rect.height() - 6.0));
            let position_response = Self::hover_response(ui, position_rect, "status-position");
            Self::paint_hover(ui, &position_response, position_rect, 3, 0x14);
            if position_response.clicked() { self.command_palette = true; self.command_query = ":".into(); self.command_selected = 0; }
            if let Some(tab) = self.tabs.get(self.active_tab) {
                if let Some(path) = tab.path.clone() {
                    let cursor_line = tab.cursor_line;
                    let key_matches = self.git_blame_cache.as_ref().map(|((p, l), _)| *p == path && *l == cursor_line).unwrap_or(false);
                    if !key_matches {
                        let blame = crate::quiet_command("git")
                            .args(["blame", "-L", &format!("{},{}", cursor_line + 1, cursor_line + 1), "--porcelain", "--"])
                            .arg(&path)
                            .current_dir(&self.workspace)
                            .output()
                            .ok()
                            .and_then(|output| {
                                if !output.status.success() { return None; }
                                let text = String::from_utf8_lossy(&output.stdout).to_string();
                                let author = text.lines().find_map(|l| l.strip_prefix("author ")).unwrap_or("").to_string();
                                let time = text.lines().find_map(|l| l.strip_prefix("author-time ")).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
                                if author.is_empty() || time == 0 { return None; }
                                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                                let delta = (now - time).max(0);
                                let rel = if delta < 3600 { format!("{} minutes ago", (delta / 60).max(1)) }
                                    else if delta < 86400 { format!("{} hours ago", delta / 3600) }
                                    else if delta < 86400 * 30 { format!("{} days ago", delta / 86400) }
                                    else if delta < 86400 * 365 { format!("{} months ago", delta / 86400 / 30) }
                                    else { format!("{} years ago", delta / 86400 / 365) };
                                Some(format!("{author} ({rel})"))
                            })
                            .unwrap_or_default();
                        self.git_blame_cache = Some(((path.clone(), cursor_line), blame));
                    }
                    if let Some((_, text)) = &self.git_blame_cache {
                        if !text.is_empty() {
                            p.text(Pos2::new(base - 406.0, rect.center().y - 1.5), Align2::RIGHT_CENTER, text.clone(), font(12.0), FG_DIM());
                        }
                    }
                }
            }
            p.text(Pos2::new(base - 398.0, rect.center().y - 1.5), Align2::LEFT_CENTER, format!("Ln {}, Col {}{}", line, col, if self.editor_selection_len > 0 { format!(" ({} selected)", self.editor_selection_len) } else { String::new() }), font(12.0), FG_DIM());
            let indent_rect = Rect::from_min_size(Pos2::new(base - 322.0, rect.top() + 3.0), Vec2::new(72.0, rect.height() - 6.0));
            let indent_response = Self::hover_response(ui, indent_rect, "status-indentation");
            Self::paint_hover(ui, &indent_response, indent_rect, 3, 0x14);
            if indent_response.clicked() { self.indentation_menu_open = true; self.mark_popup_open(ui.ctx()); }
            p.text(Pos2::new(base - 318.0, rect.center().y - 1.5), Align2::LEFT_CENTER, if self.insert_spaces { format!("Spaces: {}", self.tab_size) } else { format!("Tab Size: {}", self.tab_size) }, font(12.0), FG_DIM());
            let encoding = self.tabs.get(self.active_tab).map(|tab| match tab.encoding {
                FileEncoding::Utf8 => "UTF-8",
                FileEncoding::Utf8Bom => "UTF-8 with BOM",
                FileEncoding::Utf16Le => "UTF-16 LE",
                FileEncoding::Utf16Be => "UTF-16 BE",
            }).unwrap_or("UTF-8");
            let encoding_rect = Rect::from_min_size(Pos2::new(base - 247.0, rect.top() + 3.0), Vec2::new(58.0, rect.height() - 6.0));
            let encoding_response = Self::hover_response(ui, encoding_rect, "status-encoding");
            Self::paint_hover(ui, &encoding_response, encoding_rect, 3, 0x14);
            if encoding_response.clicked() { self.encoding_menu_open = true; self.mark_popup_open(ui.ctx()); }
            p.text(Pos2::new(base - 244.0, rect.center().y - 1.5), Align2::LEFT_CENTER, encoding, font(12.0), FG_DIM());
            let line_ending_rect = Rect::from_min_size(Pos2::new(base - 196.0, rect.top() + 3.0), Vec2::new(42.0, rect.height() - 6.0));
            let line_ending_response = Self::hover_response(ui, line_ending_rect, "status-line-ending");
            Self::paint_hover(ui, &line_ending_response, line_ending_rect, 3, 0x14);
            let crlf = self.tabs.get(self.active_tab).is_some_and(|tab| tab.crlf);
            if line_ending_response.clicked() { self.eol_menu_open = true; self.mark_popup_open(ui.ctx()); }
            p.text(Pos2::new(base - 193.0, rect.center().y - 1.5), Align2::LEFT_CENTER, if crlf { "CRLF" } else { "LF" }, font(12.0), FG_DIM());
            p.text(Pos2::new(base - 162.0, rect.center().y - 1.5), Align2::LEFT_CENTER, "{}", font(12.0), FG_DIM());
            let lang_rect = Rect::from_min_size(Pos2::new(base - 145.0, rect.top() + 3.0), Vec2::new(78.0, rect.height() - 6.0));
            let lang_response = Self::hover_response(ui, lang_rect, "status-language");
            Self::paint_hover(ui, &lang_response, lang_rect, 3, 0x14);
            if lang_response.clicked() { self.language_menu_open = true; self.mark_popup_open(ui.ctx()); }
            p.text(Pos2::new(base - 141.0, rect.center().y - 1.5), Align2::LEFT_CENTER, lang, font(12.0), FG_DIM());
        }
    }

    fn draw_menu_overlay(&mut self, ui: &mut Ui, root: Rect) {
        let Some(menu) = self.open_menu else { return; };
        let menus: &[(&str, &str)] = match menu {
            "File" => &[("New Text File", "Ctrl+N"), ("New File...", ""), ("New Window", "Ctrl+Shift+N"), ("New Window with Profile", ">"), ("Open File...", "Ctrl+O"), ("Open Folder...", "Ctrl+K Ctrl+O"), ("Open Workspace from File...", ""), ("Open Recent", ">"), ("-", ""), ("Add Folder to Workspace...", ""), ("Save Workspace As...", ""), ("Duplicate Workspace", ""), ("-", ""), ("Save", "Ctrl+S"), ("Save As...", "Ctrl+Shift+S"), ("Save All", ""), ("-", ""), ("Share", ">"), ("Auto Save", ""), ("Preferences", ">"), ("-", ""), ("Revert File", ""), ("Close Editor", "Ctrl+W"), ("Close Folder", "Ctrl+K F"), ("Close Window", "Alt+F4"), ("-", ""), ("Exit", "Ctrl+Q")],
            "Edit" => &[("Undo", "Ctrl+Z"), ("Redo", "Ctrl+Y"), ("Cut", "Ctrl+X"), ("Copy", "Ctrl+C"), ("Paste", "Ctrl+V"), ("Find", "Ctrl+F"), ("Replace", "Ctrl+H")],
            "Selection" => &[("Select All", "Ctrl+A"), ("Copy Line Down", "Shift+Alt+DownArrow"), ("Copy Line Up", "Shift+Alt+UpArrow"), ("Move Line Down", "Alt+DownArrow"), ("Move Line Up", "Alt+UpArrow"), ("Toggle Line Comment", "Ctrl+/"), ("Expand Selection", "Shift+Alt+RightArrow"), ("Shrink Selection", "Shift+Alt+LeftArrow"), ("Add Cursor Above", "Ctrl+Alt+UpArrow"), ("Add Cursor Below", "Ctrl+Alt+DownArrow"), ("Select All Occurrences", "Ctrl+Shift+L")],
            "View" => &[("Command Palette...", "Ctrl+Shift+P"), ("Explorer", "Ctrl+Shift+E"), ("Search", "Ctrl+Shift+F"), ("Terminal", "Ctrl+`"), ("Toggle Side Bar", "Ctrl+B"), ("Toggle Panel", "Ctrl+J"), ("Chat", "Ctrl+Alt+I"), ("Word Wrap", "Alt+Z"), ("Minimap", ""), ("Split Editor", "Ctrl+\\"), ("Zoom In", "Ctrl+="), ("Zoom Out", "Ctrl+-"), ("Reset Zoom", "Ctrl+Shift+0"), ("Toggle Full Screen", "F11")],
            "Go" => &[("Back", "Alt+LeftArrow"), ("Forward", "Alt+RightArrow"), ("Go to File...", "Ctrl+P"), ("Go to Symbol in Editor...", "Ctrl+Shift+O"), ("Go to Symbol in Workspace...", "Ctrl+T"), ("Go to Definition", "F12"), ("Go to References", "Shift+F12")],
            "Run" => &[("Start Debugging", "F5"), ("Run Without Debugging", "Ctrl+F5"), ("Step Over", "F10"), ("Step Into", "F11"), ("Step Out", "Shift+F11"), ("Restart", "Ctrl+Shift+F5"), ("Run to Cursor", "Ctrl+F10"), ("Stop Debugging", "Shift+F5"), ("Run Build Task...", "Ctrl+Shift+B"), ("Toggle Breakpoint", "F9")],
            "gear" => &[("Settings", "Ctrl+,"), ("Extensions", "Ctrl+Shift+X"), ("Keyboard Shortcuts", "Ctrl+K Ctrl+S")],
            "..." => &[("New Terminal", "Ctrl+Shift+`"), ("Run Build Task...", "Ctrl+Shift+B"), ("Welcome", ""), ("Keyboard Shortcuts", "Ctrl+K Ctrl+S"), ("About", "")],
            _ => &[("Command Palette...", "Ctrl+Shift+P"), ("Settings", ""), ("About", "")],
        };
        let x = if menu == "gear" {
            root.left() + 6.0
        } else {
            let center = match menu {
                "File" => 54.0,
                "Edit" => 94.0,
                "Selection" => 152.0,
                "View" => 213.0,
                "Go" => 253.0,
                "Run" => 291.0,
                _ => 331.0,
            };
            root.left() + center - 20.0
        };
        let y = if menu == "gear" { root.bottom() - 172.0 } else { root.top() + TITLE_H };
        let width = 250.0;
        let height = menus.iter().map(|(label, _)| if *label == "-" { 11.0 } else { 23.0 }).sum::<f32>() + 12.0;
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut clicked_action = None;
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
            let auto_save_on = *label == "Auto Save" && self.auto_save;
            if auto_save_on { p.text(rr.left_center() + Vec2::new(2.0, 0.0), Align2::LEFT_CENTER, icons::CHECK.to_string(), font(10.0), FG()); }
            let disabled = match *label {
                "Save" | "Save As..." | "Revert File" | "Close Editor" => self.tabs.is_empty(),
                "Save All" => !self.tabs.iter().any(|tab| !tab.welcome && tab.content != tab.saved),
                _ => false,
            };
            p.text(rr.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, *label, font(11.5), if disabled { FG_DIM() } else { FG() });
            if disabled && response.clicked() { clicked_action = None; continue; }
            if *keys == ">" { p.text(rr.right_center() + Vec2::new(-12.0, 0.0), Align2::RIGHT_CENTER, icons::CHEVRON_RIGHT.to_string(), font(10.0), FG_DIM()); }
            else if !keys.is_empty() { p.text(rr.right_center() + Vec2::new(-12.0, 0.0), Align2::RIGHT_CENTER, *keys, font(10.5), FG_DIM()); }
            if response.clicked() { clicked_action = Some((*label).to_string()); }
        }
        if let Some(action) = clicked_action {
            match action.as_str() {
                "Save" => self.save_active(),
                "Save All" => self.save_all(),
                "Save As..." => self.open_save_as_picker(),
                "Command Palette..." => { self.command_palette = true; self.command_query = ">".into(); self.command_selected = 0; }
                "Toggle Side Bar" => self.sidebar_visible = !self.sidebar_visible,
                "Explorer" => { self.activity = Activity::Explorer; self.sidebar_visible = true; }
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
                "Search" => { self.activity = Activity::Search; self.sidebar_visible = true; }
                "Find" => { self.find_visible = true; self.find_needs_focus = true; }
                "Replace" => { self.find_visible = true; self.find_replace_open = true; self.find_needs_focus = true; }
                "Undo" | "Redo" => {
                    let undo = action == "Undo";
                    ui.ctx().input_mut(|input| input.events.push(egui::Event::Key {
                        key: if undo { Key::Z } else { Key::Y },
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::CTRL,
                    }));
                }
                "Extensions" => { self.activity = Activity::Extensions; self.sidebar_visible = true; }
                "New Text File" => {
                    self.untitled_count += 1;
                    self.tabs.push(EditorTab::untitled(self.untitled_count));
                    self.active_tab = self.tabs.len() - 1;
                }
                "New Window" => {
                    if let Ok(exe) = std::env::current_exe() { let _ = crate::quiet_command(exe).spawn(); }
                }
                "Open File..." => self.open_file_picker(),
                "Open Folder..." => self.open_folder_picker(),
                "Open Recent..." => { self.command_palette = true; self.command_query.clear(); self.command_selected = 0; }
                "New File..." => { self.creating_file = true; self.creating_folder = false; self.new_file_name.clear(); self.sidebar_visible = true; self.activity = Activity::Explorer; }
                "Settings" => self.open_settings(),
                "About" => self.about_open = true,
                "Keyboard Shortcuts" => self.open_keybindings(),
                "Chat" => self.chat_visible = !self.chat_visible,
                "Terminal" => { self.panel_visible = true; self.bottom_tab = 3; }
                "New Terminal" => { self.panel_visible = true; self.bottom_tab = 3; self.create_terminal(); }
                "Welcome" => {
                    if let Some(index) = self.tabs.iter().position(|tab| tab.welcome) { self.active_tab = index; }
                    else { self.tabs.push(EditorTab::welcome()); self.active_tab = self.tabs.len() - 1; }
                }
                "Word Wrap" => { self.word_wrap = !self.word_wrap; self.save_user_settings(); }
                "Minimap" => { self.minimap_enabled = !self.minimap_enabled; self.save_user_settings(); }
                "Split Editor" => self.toggle_editor_split(),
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
                "Copy" => self.editor_copy_selection(false),
                "Cut" => self.editor_copy_selection(true),
                "Paste" => self.editor_paste(),
                "Back" => self.navigate_history(-1),
                "Forward" => self.navigate_history(1),
                "Go to File..." => { self.command_palette = true; self.command_query.clear(); self.command_selected = 0; }
                "Go to Symbol in Editor..." => { self.command_palette = true; self.command_query = "@".into(); self.command_selected = 0; }
                "Go to Symbol in Workspace..." => { self.command_palette = true; self.command_query = "#".into(); self.command_selected = 0; }
                "Go to Definition" => self.go_to_definition(),
                "Go to References" => self.find_references(),
                "Start Debugging" => self.start_debugging(),
                "Run Without Debugging" => self.run_without_debugging(),
                "Run Build Task..." => self.run_build_task(),
                "Step Over" => self.debug_control("next"),
                "Step Into" => self.debug_control("step"),
                "Step Out" => self.debug_control("finish"),
                "Restart" => self.debug_control("restart"),
                "Run to Cursor" => self.run_to_cursor(),
                "Stop Debugging" => self.debug_control("quit"),
                "Toggle Breakpoint" => self.toggle_breakpoint(),
                _ => {}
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
        match tab.path.as_ref().and_then(|path| path.extension()).and_then(|extension| extension.to_str()).unwrap_or("") {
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
                "JavaScript React" => "jsx",
                "TypeScript React" => "tsx",
                "JSON with Comments" => "jsonc",
                "Diff" => "diff",
                _ => "txt",
            }.to_string();
        }
        tab.path.as_ref().and_then(|path| path.extension().map(|extension| extension.to_string_lossy().to_string())).unwrap_or_default()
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

    fn draw_tab_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some((tab_index, pos)) = self.tab_menu else { return; };
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.tab_menu = None; return; }
        let pinned = self.tabs.get(tab_index).is_some_and(|tab| tab.pinned);
        let has_right = tab_index + 1 < self.tabs.len();
        let entries: Vec<(&str, &str, &str, bool)> = vec![
            ("Close", "close", "Ctrl+W", true),
            ("Close Others", "close-others", "", true),
            ("Close to the Right", "close-right", "", has_right),
            ("Close Saved", "close-saved", "Ctrl+K U", true),
            ("Close All", "close-all", "Ctrl+K W", true),
            ("", "sep", "", false),
            ("Copy Path", "copy-path", "Ctrl+Alt+C", true),
            ("Copy Relative Path", "copy-relative-path", "Ctrl+Shift+Alt+C", true),
            ("", "sep", "", false),
            ("Reopen Editor With...", "reopen-with", "", true),
            ("Add File to Chat", "add-to-chat", "", true),
            ("", "sep", "", false),
            ("Open Containing Folder", "open-containing", "Ctrl+Alt+R", true),
            ("Reveal in Explorer View", "reveal", "", true),
            ("", "sep", "", false),
            ("Keep Open", "keep-open", "Ctrl+K Enter", false),
            (if pinned { "Unpin" } else { "Pin" }, "pin", "Ctrl+K Shift+Enter", true),
            ("", "sep", "", false),
            ("Split Right", "split-right", "Ctrl+\\", true),
            ("Split & Move", "split-move", "", true),
            ("", "sep", "", false),
            ("Move into New Window", "move-new-window", "", false),
            ("Copy into New Window", "copy-new-window", "Ctrl+K O", false),
        ];
        let width = 235.0;
        let height = entries.len() as f32 * 23.0 + 10.0;
        let menu_rect = Rect::from_min_size(Pos2::new(pos.x.min(root.right() - width - 8.0), pos.y.min(root.bottom() - height - 8.0)), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(menu_rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(menu_rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut action = None;
        for (index, (label, id, keybinding, enabled)) in entries.iter().enumerate() {
            let row_y = menu_rect.top() + 5.0 + index as f32 * 23.0;
            if *id == "sep" {
                p.line_segment([Pos2::new(menu_rect.left() + 10.0, row_y + 11.0), Pos2::new(menu_rect.right() - 10.0, row_y + 11.0)], Stroke::new(1.0, BORDER()));
                continue;
            }
            let row = Rect::from_min_size(Pos2::new(menu_rect.left() + 4.0, row_y), Vec2::new(width - 8.0, 22.0));
            let response = Self::hover_response(ui, row, &format!("tab-menu-{id}"));
            if *enabled { Self::paint_hover(ui, &response, row, 3, 0x14); }
            let color = if *enabled { FG() } else { FG_DISABLED() };
            p.text(row.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, *label, font(11.5), color);
            if !keybinding.is_empty() {
                p.text(row.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, *keybinding, font(9.5), FG_DIM());
            }
            if *id == "split-move" {
                p.text(row.right_center() + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, icons::CHEVRON_RIGHT.to_string(), font(9.5), color);
            }
            if response.clicked() && *enabled { action = Some(*id); }
        }
        if let Some(action) = action {
            match action {
                "close" => self.close_tab(tab_index),
                "pin" => { if let Some(tab) = self.tabs.get_mut(tab_index) { tab.pinned = !tab.pinned; } }
                "close-others" => { self.active_tab = tab_index.min(self.tabs.len().saturating_sub(1)); self.close_other_tabs(); }
                "close-right" => { self.active_tab = tab_index.min(self.tabs.len().saturating_sub(1)); self.close_tabs_to_right(); }
                "close-all" => self.close_all_editors(),
                "copy-path" => {
                    if let Some(path) = self.tabs.get(tab_index).and_then(|tab| tab.path.clone()) {
                        ui.ctx().copy_text(path.to_string_lossy().to_string());
                    }
                }
                "copy-relative-path" => {
                    if let Some(path) = self.tabs.get(tab_index).and_then(|tab| tab.path.clone()) {
                        let relative = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().to_string();
                        ui.ctx().copy_text(relative);
                    }
                }
                "close-saved" => {
                    let dirty: HashSet<usize> = self.tabs.iter().enumerate().filter(|(_, tab)| tab.content != tab.saved).map(|(index, _)| index).collect();
                    let mut index = self.tabs.len();
                    while index > 0 {
                        index -= 1;
                        if !dirty.contains(&index) { self.close_tab(index); }
                    }
                }
                "open-containing" => {
                    if let Some(path) = self.tabs.get(tab_index).and_then(|tab| tab.path.clone()) {
                        if let Some(parent) = path.parent() {
                            #[cfg(all(unix, not(target_os = "macos")))]
                            let _ = crate::quiet_command("xdg-open").arg(parent).spawn();
                            #[cfg(target_os = "macos")]
                            let _ = crate::quiet_command("open").arg(parent).spawn();
                            #[cfg(windows)]
                            let _ = crate::quiet_command("explorer").arg(parent).spawn();
                        }
                    }
                }
                "split-right" | "split-move" => self.toggle_editor_split(),
                "keep-open" => {}
                "reopen-with" | "add-to-chat" | "move-new-window" | "copy-new-window" => {}
                "reveal" => {
                    if let Some(path) = self.tabs.get(tab_index).and_then(|tab| tab.path.clone()) {
                        self.reveal_in_explorer(&path);
                        self.open_file(path);
                    }
                }
                _ => {}
            }
            self.tab_menu = None;
        } else if ui.input(|i| i.pointer.any_click()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !menu_rect.contains(pointer) { self.tab_menu = None; }
            }
        }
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

    fn draw_breadcrumb_file_menu(&mut self, ui: &mut Ui, _root: Rect) {
        let Some(pos) = self.breadcrumb_file_menu else { return; };
        let Some(active_path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()) else {
            self.breadcrumb_file_menu = None;
            return;
        };
        let parent = active_path.parent().unwrap_or(&self.workspace);
        let mut entries: Vec<PathBuf> = fs::read_dir(parent).ok().into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect();
        entries.sort();
        entries.truncate(14);
        if entries.is_empty() { self.breadcrumb_file_menu = None; return; }
        let width = 285.0;
        let height = entries.len() as f32 * 24.0 + 8.0;
        let rect = Rect::from_min_size(pos, Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut open = None;
        for (index, path) in entries.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(rect.left() + 2.0, rect.top() + 4.0 + index as f32 * 24.0), Vec2::new(rect.width() - 4.0, 23.0));
            let response = Self::hover_response(ui, row, &format!("breadcrumb-file-{index}"));
            Self::paint_hover(ui, &response, row, 3, 0x16);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let (icon, color) = file_icon(&name);
            p.text(row.left_center() + Vec2::new(15.0, 0.0), Align2::CENTER_CENTER, icon.to_string(), seti_font(14.0), color);
            p.text(row.left_center() + Vec2::new(31.0, 0.0), Align2::LEFT_CENTER, name.to_string(), font(11.5), if *path == active_path { FG() } else { FG_DIM() });
            if response.clicked() { open = Some(path.clone()); }
        }
        if let Some(path) = open {
            self.open_file(path);
            self.breadcrumb_file_menu = None;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.breadcrumb_file_menu = None; }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) { self.breadcrumb_file_menu = None; }
            }
        }
    }

    fn draw_breakpoint_condition_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let Some((path, line)) = self.breakpoint_condition_edit.clone() else { return; };
        let t = ui.ctx().animate_bool(ui.id().with("breakpoint-condition-dialog"), true);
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

    fn draw_rename_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let Some(path) = self.renaming_path.clone() else { return; };
        let t = ui.ctx().animate_bool(ui.id().with("rename-dialog"), true);
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 8.0), Vec2::new(360.0, 112.0) * (0.96 + 0.04 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((50.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(18.0, 24.0), Align2::LEFT_CENTER, "Rename", bold(12.5), FG());
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        let escape_pressed = ui.input(|i| i.key_pressed(Key::Escape));
        let input = Rect::from_min_size(Pos2::new(rect.left() + 18.0, rect.top() + 42.0), Vec2::new(rect.width() - 36.0, 26.0));
        p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(7.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let out = ui.add(egui::TextEdit::singleline(&mut self.rename_name).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).desired_width(input.width()));
            out.request_focus();
        });
        let rename_rect = Rect::from_min_size(Pos2::new(rect.right() - 92.0, rect.bottom() - 38.0), Vec2::new(74.0, 26.0));
        let confirmed = Self::text_button(ui, rename_rect, "Rename", "rename-confirm", true) || enter_pressed;
        if confirmed && !self.rename_name.trim().is_empty() {
            let target = path.parent().unwrap_or(&self.workspace).join(self.rename_name.trim());
            if fs::rename(&path, &target).is_ok() {
                for tab in &mut self.tabs {
                    if tab.path.as_ref() == Some(&path) {
                        tab.path = Some(target.clone());
                        tab.title = target.file_name().unwrap_or_default().to_string_lossy().to_string();
                    }
                }
                self.refresh_files();
            }
            self.renaming_path = None;
        }
        if escape_pressed { self.renaming_path = None; }
    }

    fn open_save_as_picker(&mut self) {
        let start = self.workspace.clone();
        let file_name = self.tabs.get(self.active_tab).map(|tab| tab.title.clone()).unwrap_or_else(|| "untitled".into());
        if let Some(path) = rfd::FileDialog::new().set_directory(&start).set_file_name(&file_name).save_file() {
            if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|tab| !tab.welcome && !tab.settings_ui && !tab.keybindings_ui) {
                if fs::write(&path, encode_file_text(&tab.content, tab.crlf, tab.encoding)).is_ok() {
                    tab.saved = tab.content.clone();
                    tab.title = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    tab.modified_time = fs::metadata(&path).and_then(|metadata| metadata.modified()).ok();
                    tab.path = Some(path);
                    self.refresh_files();
                }
            }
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

    fn draw_eol_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.eol_menu_open { return; }
        let entries = [("LF", false), ("CRLF", true)];
        let width = 165.0;
        let height = entries.len() as f32 * 24.0 + 34.0;
        let rect = Rect::from_min_size(Pos2::new(root.right() - width - 190.0, root.bottom() - height - STATUS_H - 4.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(12.0, 15.0), Align2::LEFT_CENTER, "Select End of Line Sequence", bold(10.5), FG_DIM());
        let mut chosen = None;
        for (index, (label, crlf)) in entries.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(rect.left() + 3.0, rect.top() + 28.0 + index as f32 * 24.0), Vec2::new(rect.width() - 6.0, 23.0));
            let response = Self::hover_response(ui, row, &format!("eol-{label}"));
            Self::paint_hover(ui, &response, row, 3, 0x16);
            let active = self.tabs.get(self.active_tab).is_some_and(|tab| tab.crlf == *crlf);
            if active { p.text(row.left_center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, icons::CHECK.to_string(), font(9.5), FG()); }
            p.text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, *label, font(11.0), if active { FG() } else { FG_DIM() });
            if response.clicked() { chosen = Some(*crlf); }
        }
        if let Some(crlf) = chosen {
            if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|tab| !tab.welcome && !tab.settings_ui && !tab.keybindings_ui) { tab.crlf = crlf; }
            self.eol_menu_open = false;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.eol_menu_open = false; }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) && !self.popup_opening_this_frame(ui.ctx()) { self.eol_menu_open = false; }
            }
        }
    }

    fn draw_encoding_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.encoding_menu_open { return; }
        let entries = [
            ("UTF-8", FileEncoding::Utf8),
            ("UTF-8 with BOM", FileEncoding::Utf8Bom),
            ("UTF-16 LE", FileEncoding::Utf16Le),
            ("UTF-16 BE", FileEncoding::Utf16Be),
        ];
        let width = 258.0;
        let height = entries.len() as f32 * 48.0 + 60.0;
        let rect = Rect::from_min_size(Pos2::new(root.right() - width - 105.0, root.bottom() - height - STATUS_H - 4.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(4), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let mut chosen = None;
        let mut y = rect.top() + 7.0;
        for (section_index, section) in ["Reopen with Encoding", "Save with Encoding"].iter().enumerate() {
            p.text(Pos2::new(rect.left() + 12.0, y + 8.0), Align2::LEFT_CENTER, section, bold(10.5), FG_DIM());
            y += 24.0;
            for (index, (label, encoding)) in entries.iter().enumerate() {
                let row = Rect::from_min_size(Pos2::new(rect.left() + 3.0, y), Vec2::new(rect.width() - 6.0, 22.0));
                let response = Self::hover_response(ui, row, &format!("encoding-{section_index}-{label}"));
                Self::paint_hover(ui, &response, row, 3, 0x16);
                let active = self.tabs.get(self.active_tab).is_some_and(|tab| tab.encoding == *encoding);
                if active { p.text(row.left_center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, icons::CHECK.to_string(), font(9.5), FG()); }
                p.text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, *label, font(11.0), if active { FG() } else { FG_DIM() });
                if response.clicked() { chosen = Some((*encoding, section_index == 0)); }
                y += 23.0;
            }
            y += 9.0;
        }
        if let Some((encoding, reopen)) = chosen {
            if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|tab| !tab.welcome && !tab.settings_ui && !tab.keybindings_ui) {
                if reopen {
                    if let Some(path) = tab.path.clone() {
                        if let Ok(bytes) = fs::read(&path) {
                            let decoded = decode_file_text_as(&bytes, encoding);
                            tab.crlf = decoded.contains("\r\n");
                            let normalized = decoded.replace("\r\n", "\n");
                            tab.content = normalized.clone();
                            tab.saved = normalized;
                        }
                    }
                }
                tab.encoding = encoding;
            }
            self.encoding_menu_open = false;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.encoding_menu_open = false; }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) && !self.popup_opening_this_frame(ui.ctx()) { self.encoding_menu_open = false; }
            }
        }
    }

    fn draw_language_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.language_menu_open { return; }
        let languages: &[(&str, &str)] = &[
            ("Agent", "chatagent"), ("Batch", "bat"), ("BibTeX", "bibtex"), ("Binary", "code-text-binary"), ("C", "c"), ("C#", "csharp"), ("C++", "cpp"),
            ("Clojure", "clojure"), ("Code Snippets", "snippets"), ("CoffeeScript", "coffeescript"), ("Compose", "dockercompose"), ("CSS", "css"),
            ("CUDA C++", "cuda-cpp"), ("Dart", "dart"), ("Diff", "diff"), ("Dockerfile", "dockerfile"), ("F#", "fsharp"), ("Go", "go"),
            ("Groovy", "groovy"), ("Handlebars", "handlebars"), ("HTML", "html"), ("Ini", "ini"), ("Java", "java"), ("JavaScript", "javascript"),
            ("JavaScript React", "javascriptreact"), ("JSON", "json"), ("JSON with Comments", "jsonc"), ("Julia", "julia"), ("Kotlin", "kotlin"),
            ("Less", "less"), ("Lua", "lua"), ("Makefile", "makefile"), ("Markdown", "markdown"), ("Objective-C", "objective-c"), ("Perl", "perl"),
            ("PHP", "php"), ("Plain Text", "plaintext"), ("PowerShell", "powershell"), ("Python", "python"), ("R", "r"), ("Ruby", "ruby"),
            ("Rust", "rust"), ("SCSS", "scss"), ("Shell Script", "shellscript"), ("SQL", "sql"), ("Swift", "swift"), ("TOML", "toml"),
            ("TypeScript", "typescript"), ("TypeScript React", "typescriptreact"), ("XML", "xml"), ("YAML", "yaml"),
        ];
        let total = languages.len() + 4;
        self.language_menu_selected = self.language_menu_selected.min(total - 1);
        if ui.input(|i| i.key_pressed(Key::ArrowDown)) { self.language_menu_selected = (self.language_menu_selected + 1) % total; }
        if ui.input(|i| i.key_pressed(Key::ArrowUp)) { self.language_menu_selected = (self.language_menu_selected + total - 1) % total; }
        let mut selected: Option<Option<String>> = None;
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            if self.language_menu_selected < 4 { selected = Some(None); }
            else { selected = Some(Some(languages[self.language_menu_selected - 4].0.to_string())); }
        }
        let width = 560.0f32.min(root.width() - 160.0);
        let visible_rows = 14.0f32;
        let height = 38.0 + visible_rows * 22.0 + 8.0;
        let rect = Rect::from_min_size(Pos2::new(root.center().x - width / 2.0, root.top() + 46.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let input_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.top() + 5.0), Vec2::new(width - 12.0, 26.0));
        p.rect_filled(input_rect, CornerRadius::same(2), BG());
        p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        p.text(input_rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "Select Language Mode", font(11.5), FG_DIM());
        let ext = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()).and_then(|path| path.extension().map(|e| e.to_string_lossy().to_string())).unwrap_or_else(|| "py".into());
        let lang_name = self.tabs.get(self.active_tab).map(|tab| Self::language_for(tab)).unwrap_or_else(|| "Python".into());
        let special: [String; 4] = [
            "Auto Detect".to_string(),
            format!("Configure File Association for '.{ext}'..."),
            format!("Configure '{lang_name}' language based settings..."),
            format!("Search Marketplace Extensions for '.{ext}'..."),
        ];
        let scroll_offset = if self.language_menu_selected >= visible_rows as usize { (self.language_menu_selected + 1 - visible_rows as usize) as f32 * 22.0 } else { 0.0 };
        p.with_clip_rect(Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 34.0), Vec2::new(width, height - 38.0)));
        let mut row_y = rect.top() + 36.0 - scroll_offset;
        for index in 0..total {
            let row = Rect::from_min_size(Pos2::new(rect.left() + 4.0, row_y), Vec2::new(width - 8.0, 21.0));
            let response = Self::hover_response(ui, row, &format!("language-row-{index}"));
            if index == self.language_menu_selected && row_y >= rect.top() + 33.0 { p.rect_filled(row, CornerRadius::same(3), BUTTON()); }
            else if row_y >= rect.top() + 33.0 { Self::paint_hover(ui, &response, row, 3, 0x14); }
            if row_y >= rect.top() + 30.0 && row_y < rect.bottom() {
                if index < 4 {
                    let label = &special[index];
                    let key_only = index == 0;
                    p.text(row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, label, font(11.5), if key_only { FG_BRIGHT() } else { FG() });
                } else {
                    let (language, ident) = languages[index - 4];
                    let icon_ext = match ident {
                        "shellscript" => "sh", "cpp" => "cpp", "csharp" => "cs", "fsharp" => "fs",
                        "javascriptreact" => "jsx", "typescriptreact" => "tsx", "objective-c" => "m",
                        "plaintext" => "txt", "jsonc" => "jsonc", "dockercompose" => "yml",
                        "snippets" => "code-snippets", "code-text-binary" => "bin",
                        other => other,
                    };
                    let (icon_glyph, icon_color) = file_icon(&format!("x.{icon_ext}"));
                    p.text(row.left_center() + Vec2::new(13.0, 0.0), Align2::CENTER_CENTER, icon_glyph.to_string(), font(12.0), icon_color);
                    p.text(row.left_center() + Vec2::new(26.0, 0.0), Align2::LEFT_CENTER, language, font(11.5), FG());
                    let name_w = ui.fonts_mut(|f| f.layout_no_wrap((*language).to_string(), font(11.5), FG()).size().x);
                    p.text(row.left_center() + Vec2::new(26.0 + name_w + 6.0, 0.0), Align2::LEFT_CENTER, format!("({ident})"), font(10.5), FG_DIM());
                }
                if response.clicked() {
                    if index < 4 { selected = Some(None); } else { selected = Some(Some(languages[index - 4].0.to_string())); }
                }
            }
            row_y += 22.0;
        }
        if let Some(language) = selected {
            if let Some(language) = language {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.language_override = (language != "Plain Text").then_some(language);
                }
            }
            self.language_menu_open = false;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.language_menu_open = false; }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) { self.language_menu_open = false; }
            }
        }
    }

    fn draw_indentation_menu(&mut self, ui: &mut Ui, root: Rect) {
        if !self.indentation_menu_open { return; }
        let options = [
            ("Indent Using Spaces", "spaces"),
            ("Indent Using Tabs", "tabs"),
            ("Change Tab Display Size", "tab-size"),
            ("Detect Indentation from Content", "detect"),
            ("Convert Indentation to Spaces", "convert-spaces"),
            ("Convert Indentation to Tabs", "convert-tabs"),
            ("Trim Trailing Whitespace", "trim"),
        ];
        let width = 560.0f32.min(root.width() - 160.0);
        let height = 38.0 + options.len() as f32 * 22.0 + 8.0;
        let rect = Rect::from_min_size(Pos2::new(root.center().x - width / 2.0, root.top() + 46.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let input_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.top() + 5.0), Vec2::new(width - 12.0, 26.0));
        p.rect_filled(input_rect, CornerRadius::same(2), BG());
        p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        p.text(input_rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "Select Action", font(11.5), FG_DIM());
        p.text(input_rect.right_center() + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, "change view", font(10.0), ACCENT());
        let mut selected = None;
        for (index, (label, action)) in options.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 36.0 + index as f32 * 22.0), Vec2::new(width - 8.0, 21.0));
            let response = Self::hover_response(ui, row, &format!("indentation-option-{action}"));
            if index == 0 { p.rect_filled(row, CornerRadius::same(3), BUTTON()); } else { Self::paint_hover(ui, &response, row, 3, 0x14); }
            p.text(row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, *label, font(11.5), FG());
            if response.clicked() { selected = Some(*action); }
        }
        if ui.input(|i| i.key_pressed(Key::Enter)) { selected = Some(options[0].1); }
        if let Some(action) = selected {
            match action {
                "spaces" => self.insert_spaces = true,
                "tabs" => self.insert_spaces = false,
                "convert-spaces" => self.convert_indentation(true),
                "convert-tabs" => self.convert_indentation(false),
                "trim" => self.trim_trailing_whitespace(),
                _ => {}
            }
            self.save_user_settings();
            self.indentation_menu_open = false;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) { self.indentation_menu_open = false; }
        if ui.input(|i| i.pointer.any_click()) && !self.popup_opening_this_frame(ui.ctx()) {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pointer) { self.indentation_menu_open = false; }
            }
        }
    }

    fn draw_notification_center(&mut self, ui: &mut Ui, root: Rect) {
        if !self.notification_center_open { return; }
        let width = 320.0;
        let height = 260.0;
        let rect = Rect::from_min_size(Pos2::new(root.right() - width - 18.0, root.bottom() - height - 34.0), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(14.0, 19.0), Align2::LEFT_CENTER, "Notifications", bold(12.0), FG());
        let clear = Rect::from_min_size(Pos2::new(rect.right() - 70.0, rect.top() + 7.0), Vec2::new(56.0, 22.0));
        if Self::text_button(ui, clear, "Clear", "clear-notifications", false) {
            self.notification_history.clear();
            self.notifications.clear();
        }
        if self.notification_history.is_empty() {
            p.text(rect.left_top() + Vec2::new(14.0, 52.0), Align2::LEFT_CENTER, "No new notifications", font(11.0), FG_DIM());
        } else {
            let mut y = rect.top() + 45.0;
            for message in self.notification_history.iter().rev().take(9) {
                p.text(Pos2::new(rect.left() + 14.0, y), Align2::LEFT_CENTER, message.chars().take(48).collect::<String>(), font(10.5), FG());
                y += 22.0;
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
        let t = ui.ctx().animate_bool(ui.id().with("about-dialog"), self.about_open);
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
        let t = ui.ctx().animate_bool(ui.id().with("trust-dialog"), self.trust_dialog_open);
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
        let t = ui.ctx().animate_bool(ui.id().with("folder-dialog"), self.folder_dialog_open);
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

    fn draw_confirm_replace_all(&mut self, ui: &mut Ui, root: Rect) {
        let t = ui.ctx().animate_bool(ui.id().with("replace-all-dialog"), self.confirm_replace_all);
        if t <= 0.01 { return; }
        let rect = Rect::from_center_size(root.center() + Vec2::new(0.0, (1.0 - t) * 8.0), Vec2::new(430.0, 142.0) * (0.965 + 0.035 * t));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha((80.0 * t) as u8));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(22.0, 30.0), Align2::LEFT_CENTER, "Replace all occurrences?", bold(14.0), FG());
        p.text(rect.left_top() + Vec2::new(22.0, 59.0), Align2::LEFT_CENTER, format!("This will replace matches for '{}' across the workspace.", self.search_query), font(11.5), FG_DIM());
        let cancel = Rect::from_min_size(Pos2::new(rect.right() - 104.0, rect.bottom() - 43.0), Vec2::new(82.0, 28.0));
        let replace = Rect::from_min_size(Pos2::new(cancel.left() - 120.0, cancel.top()), Vec2::new(108.0, 28.0));
        if Self::text_button(ui, cancel, "Cancel", "cancel-replace-all", false) || ui.input(|i| i.key_pressed(Key::Escape)) { self.confirm_replace_all = false; }
        if Self::text_button(ui, replace, "Replace All", "confirm-replace-all", true) || (self.confirm_replace_all && ui.input(|i| i.key_pressed(Key::Enter))) {
            self.replace_all_files();
            self.confirm_replace_all = false;
        }
    }

    fn draw_editor_context_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some(pos) = self.editor_context_menu else { return; };
        let items: [(&str, &str); 27] = [
            ("Go to Definition", "definition"),
            ("Go to Declaration", "declaration"),
            ("Go to Type Definition", "type-definition"),
            ("Go to Implementations", "implementations"),
            ("Go to References", "references"),
            ("-", ""),
            ("Peek", "peek"),
            ("Find All References", "references"),
            ("Find All Implementations", "implementations"),
            ("Show Call Hierarchy", "call-hierarchy"),
            ("-", ""),
            ("Add File to Chat", "add-to-chat"),
            ("Open Inline Chat", "inline-chat"),
            ("Explain", "explain"),
            ("Fix", "fix"),
            ("Code Review", "code-review"),
            ("-", ""),
            ("Rename Symbol", "rename"),
            ("Change All Occurrences", "change-all"),
            ("Format Document", "format"),
            ("Refactor...", "refactor"),
            ("-", ""),
            ("Cut", "cut"),
            ("Copy", "copy"),
            ("Paste", "paste"),
            ("-", ""),
            ("Command Palette...", "palette"),
        ];
        let width = 258.0;
        let row_h = 24.0;
        let height = items.len() as f32 * row_h + 10.0;
        let x = pos.x.min(root.right() - width - 6.0);
        let y = pos.y.min(root.bottom() - height - 6.0);
        let menu = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(menu, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(menu, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let keys: [(&str, &str); 27] = [
            ("F12", ""), ("", ""), ("", ""), ("Ctrl+F12", ""), ("Shift+F12", ""), ("", ""),
            ("Alt+F12", ""), ("Shift+Alt+F12", ""), ("", ""), ("Shift+Alt+H", ""), ("", ""),
            ("", ""), ("Ctrl+I", ""), ("", ""), ("", ""), ("", ""), ("", ""),
            ("F2", ""), ("Ctrl+F2", ""), ("Ctrl+Shift+I", ""), ("Ctrl+Shift+R", ""), ("", ""),
            ("Ctrl+X", ""), ("Ctrl+C", ""), ("Ctrl+V", ""), ("", ""),
            ("Ctrl+Shift+P", ""),
        ];
        let mut action: Option<&str> = None;
        let mut my = menu.top() + 5.0;
        for (index, (label, id)) in items.iter().enumerate() {
            if *label == "-" {
                let line_y = my + row_h / 2.0;
                p.line_segment([Pos2::new(menu.left() + 10.0, line_y), Pos2::new(menu.right() - 10.0, line_y)], Stroke::new(1.0, BORDER()));
                my += row_h;
                continue;
            }
            let row = Rect::from_min_size(Pos2::new(menu.left() + 4.0, my), Vec2::new(width - 8.0, row_h));
            let response = Self::hover_response(ui, row, &format!("editor-ctx-{index}-{id}"));
            if response.hovered() { p.rect_filled(row, CornerRadius::same(3), BUTTON()); }
            p.text(row.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, *label, font(11.5), FG());
            if !keys[index].0.is_empty() {
                p.text(row.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, keys[index].0, font(10.5), FG_DIM());
            }
            if response.clicked() { action = Some(id); }
            my += row_h;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) || (ui.input(|i| i.pointer.primary_pressed()) && ui.input(|i| i.pointer.interact_pos()).is_some_and(|click| !menu.contains(click))) {
            self.editor_context_menu = None;
        }
        if let Some(id) = action {
            self.editor_context_menu = None;
            match id {
                "definition" => self.go_to_definition(),
                "references" => self.find_references(),
                "peek" => self.peek_definition_at_cursor(),
                "rename" => self.open_symbol_rename(),
                "format" => self.format_active_document(),
                "symbol" => { self.command_palette = true; self.command_query = "@".into(); self.command_selected = 0; }
                "palette" => { self.command_palette = true; self.command_query = ">".into(); self.command_selected = 0; }
                "declaration" | "type-definition" | "implementations" => self.go_to_definition(),
                "call-hierarchy" => self.find_references(),
                "change-all" => { self.select_all_occurrences_pending = true; }
                "refactor" => self.open_symbol_rename(),
                "cut" => self.editor_copy_selection(true),
                "copy" => self.editor_copy_selection(false),
                "paste" => self.editor_paste(),
                "add-to-chat" | "inline-chat" | "explain" | "fix" | "code-review" => { self.chat_visible = true; }
                _ => {}
            }
        }
    }

    fn draw_confirm_close(&mut self, ui: &mut Ui, root: Rect) {
        let Some(index) = self.confirm_close else { return; };
        let Some(tab) = self.tabs.get(index) else { self.confirm_close = None; return; };
        let title = tab.title.clone();
        let rect = Rect::from_center_size(root.center(), Vec2::new(430.0, 145.0));
        let p = ui.painter().clone();
        p.rect_filled(root, CornerRadius::ZERO, Color32::from_black_alpha(60));
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        p.text(rect.left_top() + Vec2::new(20.0, 26.0), Align2::LEFT_CENTER, format!("Do you want to save the changes you made to {title}?"), bold(12.5), FG());
        p.text(rect.left_top() + Vec2::new(20.0, 49.0), Align2::LEFT_CENTER, "Your changes will be lost if you don't save them.", font(11.5), FG_DIM());
        let save_rect = Rect::from_min_size(Pos2::new(rect.right() - 96.0, rect.bottom() - 42.0), Vec2::new(80.0, 28.0));
        let discard_rect = Rect::from_min_size(Pos2::new(rect.right() - 196.0, rect.bottom() - 42.0), Vec2::new(90.0, 28.0));
        let cancel_rect = Rect::from_min_size(Pos2::new(rect.right() - 276.0, rect.bottom() - 42.0), Vec2::new(70.0, 28.0));
        if Self::text_button(ui, save_rect, "Save", "confirm-save", true) || ui.input(|i| i.key_pressed(Key::Enter)) {
            self.active_tab = index;
            self.save_active();
            self.remove_tab(index);
            self.confirm_close = None;
        }
        if Self::text_button(ui, discard_rect, "Don't Save", "confirm-discard", false) {
            self.remove_tab(index);
            self.confirm_close = None;
        }
        if Self::text_button(ui, cancel_rect, "Cancel", "confirm-cancel", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_close = None;
        }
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
        let t = ui.ctx().animate_bool(ui.id().with("git-sync-dialog"), self.confirm_git_sync);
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
                    "tabSize":self.tab_size,
                    "insertSpaces":self.insert_spaces
                }));
                return;
            }
        }
        if let Some((path, language)) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone().and_then(|path| path_lsp_language(&path).map(|language| (path, language)))) {
            if matches!(language, "typescript" | "html" | "css" | "markdown") {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.formatting(&path, self.tab_size, self.insert_spaces) {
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

    fn go_to_problem_marker(&mut self, forward: bool) {
        let diagnostics = self.active_diagnostics();
        if diagnostics.is_empty() { self.notify("No problems detected"); return; }
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return; };
        let cursor = tab.cursor_line;
        let mut lines: Vec<usize> = diagnostics.iter().map(|(line, _, _, _, _, _)| *line).collect();
        lines.sort_unstable();
        lines.dedup();
        let target = if forward {
            lines.iter().copied().find(|line| *line > cursor).unwrap_or(lines[0])
        } else {
            lines.iter().copied().rev().find(|line| *line < cursor).unwrap_or(*lines.last().unwrap_or(&cursor))
        };
        tab.cursor_line = target;
        tab.cursor_col = 0;
        self.editor_scroll_target = Some((target as f32 * editor_line_height() - 95.0).max(0.0));
    }

    fn find_references(&mut self) {
        let Some((content, path, line, col)) = self.tabs.get(self.active_tab).map(|tab| (tab.content.clone(), tab.path.clone(), tab.cursor_line, tab.cursor_col)) else { return; };
        let word = word_at(&content, line, col);
        if word.is_empty() { return; }
        self.search_query = word;
        self.activity = Activity::Search;
        self.sidebar_visible = true;
        self.reference_results = None;
        if let Some(path) = path.clone() {
            if self.request_extension_references(&path, line, col) { return; }
        }
        if path.as_ref().and_then(|path| path_lsp_language(path)).is_some() {
            if let (Some(path), Some(lsp)) = (path, self.lsp.as_mut()) {
                if let Some(id) = lsp.references(&path, line, col) {
                    self.lsp_references_request = Some(id);
                }
            }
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
        for (index, line) in preview.iter().enumerate() {
            let source_line = first_line + index;
            let y = rect.top() + 44.0 + index as f32 * 19.0;
            if source_line == target_line {
                p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 4.0, y - 9.0), Vec2::new(rect.width() - 8.0, 19.0)), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0x39, 0x94, 0xbc, 25));
            }
            p.text(Pos2::new(rect.left() + 43.0, y), Align2::RIGHT_CENTER, (source_line + 1).to_string(), mono(10.5), FG_DIM());
            p.text(Pos2::new(rect.left() + 58.0, y), Align2::LEFT_CENTER, line.chars().take(92).collect::<String>(), mono(11.5), EDITOR_FG());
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

    fn reveal_in_explorer(&mut self, path: &Path) {
        self.activity = Activity::Explorer;
        self.sidebar_visible = true;
        let mut current = path.parent();
        while let Some(parent) = current {
            if !parent.starts_with(&self.workspace) { break; }
            self.expanded.insert(parent.to_path_buf());
            if parent == self.workspace { break; }
            current = parent.parent();
        }
        self.expanded.insert(self.workspace.clone());
    }

    fn workspace_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        fn walk(path: &Path, out: &mut Vec<PathBuf>) {
            if out.len() >= 200 { return; }
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') || name == "target" || name == "node_modules" { continue; }
                    if path.is_dir() { walk(&path, out); } else { out.push(path); }
                }
            }
        }
        walk(&self.workspace, &mut out);
        out.sort();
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

    fn draw_command_palette(&mut self, ui: &mut Ui, root: Rect) {
        if !self.command_palette { self.palette_open_time = None; return; }
        if self.palette_open_time.is_none() { self.palette_open_time = Some(std::time::Instant::now()); }
        let elapsed = self.palette_open_time.map(|at| at.elapsed().as_secs_f32()).unwrap_or(1.0);
        let palette_t = (elapsed / 0.14).clamp(0.0, 1.0);
        if palette_t < 1.0 { ui.ctx().request_repaint_after(std::time::Duration::from_millis(16)); }
        let slide_offset = (1.0 - palette_t) * -22.0;
        let root = root.translate(Vec2::new(0.0, slide_offset));
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        let arrow_down_pressed = ui.input(|i| i.key_pressed(Key::ArrowDown));
        let arrow_up_pressed = ui.input(|i| i.key_pressed(Key::ArrowUp));
        if self.theme_picker {
            let width = 590.0_f32.min(root.width() - 120.0);
            let x = root.center().x - width / 2.0;
            let y = root.top() + 5.0;
            let query = self.command_query.to_lowercase();
            let themes: Vec<&str> = crate::theme::BUILTIN_THEMES.iter().map(|(name, _)| *name).filter(|name| query.is_empty() || fuzzy_score(&query, name).is_some()).collect();
            if arrow_down_pressed { self.command_selected = (self.command_selected + 1).min(themes.len().saturating_sub(1)); }
            if arrow_up_pressed { self.command_selected = self.command_selected.saturating_sub(1); }
            if let Some(name) = themes.get(self.command_selected) {
                crate::theme::apply_theme(name);
            }
            if enter_pressed {
                if let Some(name) = themes.get(self.command_selected) {
                    crate::theme::apply_theme(name);
                    self.save_user_settings();
                }
                self.theme_picker = false;
                self.command_palette = false;
                self.command_query.clear();
                return;
            }
            let rows = themes.len().min(12) as f32 * 22.0 + 6.0;
            let panel_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, 30.0 + rows + 4.0));
            let p = ui.painter().clone();
            p.rect_filled(panel_rect, CornerRadius::same(6), PANEL_ALT());
            p.rect_stroke(panel_rect, CornerRadius::same(6), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
            let input = Rect::from_min_size(Pos2::new(x + 6.0, y + 4.0), Vec2::new(width - 12.0, 25.0));
            p.rect_filled(input, CornerRadius::same(2), BG());
            p.rect_stroke(input, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
            ui.scope_builder(UiBuilder::new().max_rect(input.shrink2(Vec2::new(8.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.command_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(11.5)).text_color(FG()).hint_text("Select Color Theme (Up/Down Keys to Preview)").desired_width(input.width()));
            });
            let mut row_y = y + 34.0;
            for (index, name) in themes.iter().take(12).enumerate() {
                let row = Rect::from_min_size(Pos2::new(x + 4.0, row_y), Vec2::new(width - 8.0, 21.0));
                if index == self.command_selected {
                    p.rect_filled(row, CornerRadius::same(3), ACTIVE());
                }
                let response = ui.interact(row, ui.id().with(("theme-row", index)), egui::Sense::click());
                if response.hovered() { p.rect_filled(row, CornerRadius::same(3), HOVER()); }
                p.text(row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, *name, font(11.5), if crate::theme::current_theme_name("") == *name { FG_BRIGHT() } else { FG() });
                if response.clicked() {
                    crate::theme::apply_theme(name);
                    self.save_user_settings();
                    self.theme_picker = false;
                    self.command_palette = false;
                    self.command_query.clear();
                    return;
                }
                row_y += 22.0;
            }
            return;
        }
        let width = 590.0_f32.min(root.width() - 120.0);
        let x = root.center().x - width / 2.0;
        let y = root.top() + 5.0;
        let command_mode = self.command_query.starts_with('>');
        let query = if command_mode { self.command_query.trim_start_matches('>').trim_start().to_string() } else { self.command_query.clone() };
        let mut entries: Vec<(String, String)> = Vec::new();
        if command_mode {
            for (label, action) in [
                ("Accounts: Manage Accounts", "noop"),
                ("Accounts: Manage Extension Account Preferences...", "noop"),
                ("Accounts: Manage Trusted Extensions For Account", "noop"),
                ("Accounts: Manage Trusted MCP Servers For Account", "noop"),
                ("Add Cursor Above", "add-cursor-above"),
                ("Add Cursor Below", "add-cursor-below"),
                ("Add Cursors to Bottom", "add-cursors-bottom"),
                ("Add Cursors to Line Ends", "add-cursors-line-ends"),
                ("Add Cursors to Top", "add-cursors-top"),
                ("Add Data Breakpoint at Address", "noop"),
                ("Add Function Breakpoint", "add-function-breakpoint"),
                ("Add Line Comment", "toggle-comment"),
                ("Toggle Line Comment", "toggle-comment"),
                ("Delete Line", "delete-line"),
                ("Copy Line Down", "copy-line-down"),
                ("Copy Line Up", "copy-line-up"),
                ("Move Line Down", "move-line-down"),
                ("Move Line Up", "move-line-up"),
                ("File: Save", "save"),
                ("File: Save All", "save-all"),
                ("File: Save As...", "save-as"),
                ("File: New File", "new"),
                ("File: Open File...", "open-file"),
                ("File: Open Folder...", "open-folder"),
                ("File: Close Editor", "close"),
                ("View: Close All Editors", "close-all"),
                ("View: Close Other Editors", "close-others"),
                ("View: Close Editors to the Right", "close-right"),
                ("File: Revert File", "revert"),
                ("View: Toggle Primary Side Bar", "sidebar"),
                ("View: Toggle Panel", "panel"),
                ("View: Toggle Chat", "chat"),
                ("View: Split Editor", "split-editor"),
                ("View: Focus Explorer", "explorer"),
                ("View: Focus Search", "search"),
                ("View: Focus Source Control", "source-control"),
                ("View: Focus Run and Debug", "run"),
                ("Run: Start Debugging", "start-debugging"),
                ("Run: Run Without Debugging", "run-without-debugging"),
                ("Tasks: Run Task...", "run-task"),
                ("Tasks: Run Build Task", "build-task"),
                ("Tasks: Run Test Task", "test-task"),
                ("View: Focus Extensions", "extensions"),
                ("Format Document", "format-document"),
                ("Edit: Trim Trailing Whitespace", "trim-whitespace"),
                ("Convert Indentation to Spaces", "indentation-spaces"),
                ("Convert Indentation to Tabs", "indentation-tabs"),
                ("File: Reopen Closed Editor", "reopen-closed"),
                ("View: Toggle Word Wrap", "word-wrap"),
                ("View: Toggle Minimap", "minimap"),
                ("Selection: Select Line", "select-line"),
                ("Fold All", "fold-all"),
                ("Unfold All", "unfold-all"),
                ("View: Toggle Status Bar Visibility", "toggle-statusbar"),
                ("View: Zoom In", "zoom-in"),
                ("View: Zoom Out", "zoom-out"),
                ("View: Reset Zoom", "zoom-reset"),
                ("View: Toggle Full Screen", "fullscreen"),
                ("Help: About", "about"),
                ("View: Toggle Zen Mode", "toggle-zen"),
                ("View: Toggle Centered Layout", "toggle-centered"),
                ("Go to Definition", "go-definition"),
                ("Go to Implementation", "go-implementation"),
                ("Go to Type Definition", "go-type-definition"),
                ("Peek Definition", "peek-definition"),
                ("References: Find All References", "find-references"),
                ("Rename Symbol", "rename-symbol"),
                ("Preferences: Color Theme", "select-theme"),
                ("Preferences: Open Settings", "settings"),
                ("Preferences: Open User Settings (JSON)", "settings-json"),
                ("Preferences: Open Keyboard Shortcuts", "keybindings"),
                ("Preferences: Open Keyboard Shortcuts (JSON)", "keybindings-json"),
                ("Change Language Mode", "language-mode"),
                ("Terminal: Create New Terminal", "terminal"),
                ("Terminal: Focus Next Terminal", "terminal-next"),
                ("Terminal: Focus Previous Terminal", "terminal-previous"),
                ("Terminal: Kill the Active Terminal Instance", "terminal-kill"),
                ("Terminal: Clear", "terminal-clear"),
                ("Terminal: Restart", "terminal-restart"),
                ("Terminal: Split Terminal", "terminal-split"),
                ("Git: Open Changes", "git-open-changes"),
                ("Git: Stage All Changes", "git-stage-all"),
                ("Git: Unstage All Changes", "git-unstage-all"),
                ("Git: Stash", "git-stash"),
                ("Git: Pop Stash", "git-pop-stash"),
                ("Markdown: Open Preview", "markdown-preview"),
                ("Find", "find"),
                ("Go to File...", "quick-open"),
                ("Help: Welcome", "welcome"),
            ] {
                if fuzzy_score(&query, label).is_some() {
                    entries.push((label.to_string(), action.to_string()));
                }
            }
            for info in self.extension_host.infos.clone() {
                if !self.extension_installed.get(&info.id).copied().unwrap_or(true) { continue; }
                for (command, title) in info.commands {
                    if fuzzy_score(&query, &title).is_some() {
                        entries.push((title, format!("extension-command:{command}")));
                    }
                }
            }
        } else if query.starts_with('@') {
            let symbol_filter = query.trim_start_matches('@').trim().to_lowercase();
            let extension_symbol_path = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone());
            if let Some(path) = extension_symbol_path { self.request_extension_document_symbols(&path); }
            if let Some(tab) = self.tabs.get(self.active_tab) {
                if let Some(path) = tab.path.clone() {
                    if path_lsp_language(&path).is_some() {
                        let hash = self.lsp_versions.get(&path).map(|(_, hash)| *hash).unwrap_or(0);
                        if hash != 0 && self.lsp_symbols_request.is_none() && self.lsp_symbols_requested.get(&path) != Some(&hash) {
                            if let Some(lsp) = &mut self.lsp {
                                if let Some(id) = lsp.document_symbols(&path) {
                                    self.lsp_symbols_request = Some((id, path.clone(), hash));
                                }
                            }
                        }
                        if let Some(symbols) = self.lsp_symbols.get(&path) {
                            let mut stack: Vec<(usize, String)> = Vec::new();
                            for (line, name, kind, depth) in symbols {
                                while stack.last().is_some_and(|(d, _)| *d >= *depth) { stack.pop(); }
                                let parent = stack.last().map(|(_, parent_name)| parent_name.clone());
                                if symbol_filter.is_empty() || fuzzy_score(&symbol_filter, name).is_some() {
                                    let icon = match kind { 5 | 23 => icons::SYMBOL_STRUCT, 6 | 9 | 12 => icons::SYMBOL_METHOD, 10 => icons::SYMBOL_ENUM, 11 => icons::SYMBOL_INTERFACE, 14 => icons::SYMBOL_CONSTANT, 8 => icons::SYMBOL_FIELD, 22 => icons::SYMBOL_ENUM_MEMBER, 13 => icons::SYMBOL_VARIABLE, _ => icons::SYMBOL_VARIABLE };
                                    let label = match parent {
                                        Some(parent_name) => format!("{icon} {name}  {parent_name}"),
                                        None => format!("{icon} {name}"),
                                    };
                                    entries.push((label, format!("symbol:{line}:0:{}", path.display())));
                                }
                                stack.push((*depth, name.clone()));
                            }
                        }
                    }
                    if entries.is_empty() {
                        for (line, text) in tab.content.lines().enumerate() {
                            let trimmed = text.trim_start();
                            let symbol_name = |prefixes: &[&str]| prefixes.iter().find_map(|prefix| trimmed.strip_prefix(prefix)).map(|name| name.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect::<String>());
                            let name = if trimmed.starts_with('#') { Some(trimmed.trim_start_matches('#').trim().to_string()) }
                                else if let Some(name) = symbol_name(&["fn ", "pub fn ", "def ", "class ", "function ", "export function ", "struct ", "pub struct ", "enum ", "pub enum ", "trait ", "pub trait ", "impl "]) { Some(name) }
                                else if trimmed.starts_with("const ") || trimmed.starts_with("let ") { trimmed.split_whitespace().nth(1).map(|name| name.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect()) }
                                else { None };
                            if let Some(name) = name.filter(|name| !name.is_empty() && (symbol_filter.is_empty() || name.to_lowercase().contains(&symbol_filter))) {
                                entries.push((name, format!("symbol:{line}:0:{}", path.display())));
                            }
                        }
                    }
                }
            }
        } else if query.starts_with('#') {
            let symbol_query = query.trim_start_matches('#').trim().to_string();
            if !symbol_query.is_empty() && self.lsp_workspace_symbol_query != symbol_query && self.lsp_workspace_symbol_request.is_none() {
                if let Some(lsp) = &mut self.lsp {
                    if let Some(id) = lsp.workspace_symbols(&symbol_query) {
                        self.lsp_workspace_symbol_request = Some((id, symbol_query.clone()));
                    }
                }
            }
            for (name, path, line, col, kind) in &self.lsp_workspace_symbols {
                let relative = path.strip_prefix(&self.workspace).unwrap_or(path).to_string_lossy();
                let kind_label = match kind { 5 | 23 => "Struct", 6 | 12 => "Function", 10 | 22 => "Enum", 11 => "Interface", 14 => "Constant", _ => "Symbol" };
                entries.push((format!("{name}  —  {kind_label}  {relative}:{}", line + 1), format!("symbol:{line}:{col}:{}", path.display())));
            }
        } else if !query.starts_with(':') {
            let mut paths = Vec::new();
            if query.is_empty() {
                for path in &self.recent_files {
                    if path.starts_with(&self.workspace) && path.is_file() && !paths.contains(path) { paths.push(path.clone()); }
                }
            }
            for path in self.workspace_files() {
                if !paths.contains(&path) { paths.push(path); }
            }
            for path in paths {
                let relative = path.strip_prefix(&self.workspace).unwrap_or(&path).to_string_lossy().to_string();
                if fuzzy_score(&query, &relative).is_some() {
                    entries.push((relative, format!("file:{}", path.display())));
                }
            }
        }
        let lowered_query = query.to_lowercase();
        let mut filtered: Vec<_> = entries.iter().filter(|(label, _)| !command_mode || fuzzy_score(&lowered_query, label).is_some()).collect();
        if !lowered_query.is_empty() && (command_mode || (!query.starts_with('@') && !query.starts_with('#') && !query.starts_with(':'))) {
            filtered.sort_by_key(|(label, _)| fuzzy_score(&lowered_query, label).unwrap_or(usize::MAX));
        }
        if self.command_selected >= filtered.len() { self.command_selected = filtered.len().saturating_sub(1); }
        let height = 34.0 + filtered.len().min(15) as f32 * 20.0 + 8.0;
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(5), PANEL_ALT());
        p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
        let input_rect = Rect::from_min_size(Pos2::new(rect.left() + 2.0, rect.top() + 2.0), Vec2::new(rect.width() - 4.0, 29.0));
        ui.scope_builder(UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(8.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let out = ui.add(egui::TextEdit::singleline(&mut self.command_query).frame(Frame::NONE).margin(Margin::ZERO).font(font(13.0)).text_color(FG()).hint_text(if command_mode { "Type a command or search" } else { "Search files by name (append : to go to line or @ to go to symbol)" }));
            out.request_focus();
        });
        p.rect_stroke(input_rect, CornerRadius::same(2), Stroke::new(1.0, ACCENT()), StrokeKind::Inside);
        if query.starts_with('@') {
            p.text(input_rect.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, format!("symbols ({})", filtered.len()), font(10.5), FG_DIM());
        }
        let mut run = None;
        for (i, (label, action)) in filtered.iter().take(15).enumerate() {
            let rr = Rect::from_min_size(Pos2::new(rect.left() + 2.0, rect.top() + 34.0 + i as f32 * 20.0), Vec2::new(rect.width() - 4.0, 20.0));
            let selected = i == self.command_selected;
            if selected { p.rect_filled(rr, CornerRadius::ZERO, BUTTON()); }
            let response = Self::hover_response(ui, rr, &format!("palette-{i}"));
            if response.hovered() && !selected { Self::paint_hover(ui, &response, rr, 3, 0x10); }
            let mut text_x = 8.0;
            let mut drew_file = false;
            if let Some(file_path) = action.strip_prefix("file:") {
                let path_buf = PathBuf::from(file_path);
                let name = path_buf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let (icon, color) = file_icon(&name);
                p.text(rr.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, icon.to_string(), seti_font(11.0), color);
                text_x = 24.0;
                let parent = path_buf.parent().map(|parent| parent.strip_prefix(&self.workspace).unwrap_or(parent).to_string_lossy().to_string()).unwrap_or_default();
                p.text(rr.left_center() + Vec2::new(text_x, 0.0), Align2::LEFT_CENTER, name.clone(), font(12.5), FG());
                let name_w = ui.fonts_mut(|f| f.layout_no_wrap(name, font(12.5), FG()).size().x);
                if !parent.is_empty() && parent != "." {
                    p.text(rr.left_center() + Vec2::new(text_x + name_w + 7.0, 0.0), Align2::LEFT_CENTER, parent, font(11.0), FG_DIM());
                }
                if query.is_empty() && i == 0 && self.recent_files.iter().any(|recent| recent == &path_buf) {
                    p.text(rr.right_center() + Vec2::new(-10.0, 0.0), Align2::RIGHT_CENTER, "recently opened", font(10.0), FG_DIM());
                }
                drew_file = true;
            }
            if !drew_file {
                p.text(rr.left_center() + Vec2::new(text_x, 0.0), Align2::LEFT_CENTER, label.clone(), font(12.5), FG());
            }
            let keybinding = match label.as_str() {
                "Add Cursor Above" => "Shift + Alt + UpArrow",
                "Add Cursor Below" => "Shift + Alt + DownArrow",
                "Add Cursors to Line Ends" => "Shift + Alt + I",
                "Add Line Comment" => "Ctrl + K  Ctrl + C",
                _ => "",
            };
            if !keybinding.is_empty() {
                let key_font = font(9.5);
                let mut caps: Vec<(String, f32)> = Vec::new();
                let mut total_w = 0.0;
                for part in keybinding.split(" + ") {
                    let w = ui.fonts_mut(|f| f.layout_no_wrap(part.to_string(), key_font.clone(), FG_DIM()).size().x) + 9.0;
                    caps.push((part.to_string(), w));
                    total_w += w + 5.0;
                }
                total_w -= 5.0;
                let mut cap_x = rr.right() - 10.0 - total_w;
                for (part, w) in caps {
                    let cap_rect = Rect::from_min_size(Pos2::new(cap_x, rr.center().y - 7.0), Vec2::new(w, 14.0));
                    p.rect_filled(cap_rect, CornerRadius::same(3), Color32::from_rgb(0x30, 0x31, 0x32));
                    p.rect_stroke(cap_rect, CornerRadius::same(3), Stroke::new(1.0, BORDER()), StrokeKind::Inside);
                    p.text(cap_rect.center(), Align2::CENTER_CENTER, part, key_font.clone(), FG_DIM());
                    cap_x += w + 5.0;
                }
            }
            if response.clicked() { run = Some((*action).to_string()); }
        }
        if arrow_down_pressed { self.command_selected = (self.command_selected + 1).min(filtered.len().saturating_sub(1)); }
        if arrow_up_pressed { self.command_selected = self.command_selected.saturating_sub(1); }
        if enter_pressed {
            if query.starts_with(':') {
                if let Ok(line) = query.trim_start_matches(':').trim().parse::<usize>() {
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        let max_line = tab.content.lines().count().saturating_sub(1);
                        tab.cursor_line = line.saturating_sub(1).min(max_line);
                        tab.cursor_col = 0;
                        self.editor_scroll_target = Some((tab.cursor_line as f32 * editor_line_height() - 95.0).max(0.0));
                    }
                }
                self.command_palette = false;
                self.command_query.clear();
                return;
            }
            if let Some((_, action)) = filtered.get(self.command_selected) { run = Some((*action).to_string()); }
        }
        if let Some(action) = run {
            if let Some(symbol) = action.strip_prefix("symbol:") {
                let mut parts = symbol.splitn(3, ':');
                let line = parts.next().and_then(|part| part.parse::<usize>().ok()).unwrap_or(0);
                let col = parts.next().and_then(|part| part.parse::<usize>().ok()).unwrap_or(0);
                if let Some(path) = parts.next() {
                    self.open_file(PathBuf::from(path));
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        tab.cursor_line = line;
                        tab.cursor_col = col;
                    }
                    self.editor_scroll_target = Some((line as f32 * editor_line_height() - 95.0).max(0.0));
                }
            } else if let Some(path) = action.strip_prefix("workspace:") {
                self.pending_workspace = Some(PathBuf::from(path));
            } else if let Some(path) = action.strip_prefix("file:") {
                self.open_file(PathBuf::from(path));
            } else if let Some(command) = action.strip_prefix("extension-command:") {
                if !self.extension_host.execute_command(command) { self.notify(format!("Extension command unavailable: {command}")); }
            } else {
            match action.as_str() {
                "save" => self.save_active(),
                "save-all" => self.save_all(),
                "save-as" => self.open_save_as_picker(),
                "toggle-comment" => self.toggle_active_line_comment(),
                "delete-line" => self.delete_active_line(),
                "copy-line-down" => self.copy_active_line(1),
                "copy-line-up" => self.copy_active_line(-1),
                "move-line-down" => self.move_active_line(1),
                "move-line-up" => self.move_active_line(-1),
                "split-editor" => self.toggle_editor_split(),
                "new" => { self.creating_file = true; self.sidebar_visible = true; self.activity = Activity::Explorer; }
                "open-file" => self.open_file_picker(),
                "open-folder" => self.open_folder_picker(),
                "sidebar" => self.sidebar_visible = !self.sidebar_visible,
                "panel" => self.panel_visible = !self.panel_visible,
                "chat" => self.chat_visible = !self.chat_visible,
                "close" => { let ix = self.active_tab; self.close_tab(ix); }
                "close-all" => self.close_all_editors(),
                "close-others" => self.close_other_tabs(),
                "close-right" => self.close_tabs_to_right(),
                "terminal" => { self.panel_visible = true; self.bottom_tab = 3; self.create_terminal(); }
                "terminal-next" => {
                    self.panel_visible = true; self.bottom_tab = 3;
                    let count = self.terminal_sessions.len().max(self.active_terminal + 1);
                    if count > 1 { self.switch_terminal((self.active_terminal + 1) % count); }
                }
                "terminal-previous" => {
                    self.panel_visible = true; self.bottom_tab = 3;
                    let count = self.terminal_sessions.len().max(self.active_terminal + 1);
                    if count > 1 { self.switch_terminal((self.active_terminal + count - 1) % count); }
                }
                "terminal-kill" => { self.kill_active_terminal(); }
                "terminal-clear" => {
                    self.panel_visible = true; self.bottom_tab = 3;
                    if let Ok(mut parser) = self.terminal_parser.lock() { parser.process(b"\x1b[2J\x1b[H"); }
                    self.terminal_write_bytes(b"\x0c");
                }
                "terminal-restart" => { self.panel_visible = true; self.bottom_tab = 3; self.restart_terminal(); }
                "terminal-split" => { self.panel_visible = true; self.bottom_tab = 3; self.terminal_split = !self.terminal_split; }
                "toggle-statusbar" => {
                    let enabled = !self.custom_setting("workbench.statusBar.visible", true);
                    self.custom_settings.insert("workbench.statusBar.visible".into(), enabled);
                    self.save_user_settings();
                }
                "zoom-in" => { self.zoom_level = (self.zoom_level + 1).min(8); self.save_user_settings(); }
                "zoom-out" => { self.zoom_level = (self.zoom_level - 1).max(-5); self.save_user_settings(); }
                "zoom-reset" => { self.zoom_level = 0; self.save_user_settings(); }
                "fullscreen" => ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(!ui.input(|i| i.viewport().fullscreen.unwrap_or(false)))),
                "about" => self.about_open = true,
                "explorer" => { self.activity = Activity::Explorer; self.sidebar_visible = true; }
                "search" => { self.activity = Activity::Search; self.sidebar_visible = true; }
                "source-control" => { self.activity = Activity::SourceControl; self.sidebar_visible = true; }
                "run" => { self.activity = Activity::Run; self.sidebar_visible = true; }
                "start-debugging" => self.start_debugging(),
                "run-without-debugging" => self.run_without_debugging(),
                "run-task" => { self.task_picker_open = true; self.task_picker_selected = 0; },
                "build-task" => self.run_build_task(),
                "test-task" => self.run_test_task(),
                "extensions" => { self.activity = Activity::Extensions; self.sidebar_visible = true; }
                "settings" => self.open_settings(),
                "settings-json" => self.open_user_settings_json(),
                "keybindings" => self.open_keybindings(),
                "keybindings-json" => self.open_user_keybindings_json(),
                "language-mode" => self.language_menu_open = true,
                "format-document" => self.format_active_document(),
                "trim-whitespace" => self.trim_trailing_whitespace(),
                "indentation-spaces" => self.convert_indentation(true),
                "indentation-tabs" => self.convert_indentation(false),
                "reopen-closed" => {
                    if let Some(path) = self.closed_files.pop().filter(|path| path.is_file()) { self.open_file(path); }
                }
                "word-wrap" => { self.word_wrap = !self.word_wrap; self.save_user_settings(); }
                "minimap" => { self.minimap_enabled = !self.minimap_enabled; self.save_user_settings(); }
                "select-line" => self.select_line_pending = true,
                "add-cursor-above" => self.add_cursor_direction(-1),
                "add-cursor-below" => self.add_cursor_direction(1),
                "add-cursors-bottom" => self.add_cursors_to_top_bottom(true),
                "add-cursors-top" => self.add_cursors_to_top_bottom(false),
                "add-cursors-line-ends" => self.add_cursors_to_line_ends(),
                "add-function-breakpoint" => {
                    self.activity = Activity::Run;
                    self.sidebar_visible = true;
                    self.function_breakpoint_input_open = true;
                }
                "fold-all" => self.fold_all_regions(),
                "unfold-all" => self.unfold_all_regions(),
                "toggle-zen" => self.toggle_zen_mode(),
                "toggle-centered" => self.toggle_centered_layout(),
                "go-definition" => self.go_to_definition(),
                "go-implementation" => self.go_to_implementation(),
                "go-type-definition" => self.go_to_type_definition(),
                "peek-definition" => self.peek_definition_at_cursor(),
                "find-references" => self.find_references(),
                "rename-symbol" => self.open_symbol_rename(),
                "git-open-changes" => {
                    if let Some(path) = self.tabs.get(self.active_tab).and_then(|tab| tab.path.clone()) { self.open_working_tree_diff(path); }
                }
                "git-stage-all" => { let _ = crate::quiet_command("git").args(["add", "-A"]).current_dir(&self.workspace).output(); self.git_status_dirty = true; }
                "git-unstage-all" => { let _ = crate::quiet_command("git").arg("reset").current_dir(&self.workspace).output(); self.git_status_dirty = true; }
                "git-stash" => { let _ = crate::quiet_command("git").args(["stash", "push", "-u"]).current_dir(&self.workspace).output(); self.git_status_dirty = true; self.notify("Stashed changes"); }
                "git-pop-stash" => { let _ = crate::quiet_command("git").args(["stash", "pop"]).current_dir(&self.workspace).output(); self.git_status_dirty = true; self.notify("Popped stash"); }
                "markdown-preview" => self.preview_visible = !self.preview_visible,
                "find" => { self.find_visible = true; self.find_needs_focus = true; }
                "welcome" => {
                    if let Some(index) = self.tabs.iter().position(|tab| tab.welcome) {
                        self.active_tab = index;
                    } else {
                        self.tabs.push(EditorTab::welcome());
                        self.active_tab = self.tabs.len() - 1;
                    }
                }
                "select-theme" => { self.theme_picker = true; self.theme_before_picker = crate::theme::current_theme_name("2026 Dark"); self.command_palette = true; self.command_query.clear(); self.command_selected = 0; return; }
                "quick-open" => { self.command_palette = true; self.command_query.clear(); self.command_selected = 0; return; }
                "revert" => {
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) { tab.content = tab.saved.clone(); }
                }
                _ => {}
            }
            }
            self.command_palette = false;
            self.command_query.clear();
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

fn markdown_inline_segments(text: &str) -> Vec<(String, bool, bool, bool, Option<String>)> {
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
                        segments.push((label.to_string(), false, false, false, Some(url.to_string())));
                        rest = &tail[url_end + 1..];
                        consumed = true;
                    }
                }
            }
        }
        if !consumed {
            for marker in ["**", "`", "*"] {
                if let Some(after_open) = rest.strip_prefix(marker) {
                    if let Some(end) = after_open.find(marker) {
                        if end > 0 {
                            let content = &after_open[..end];
                            segments.push((content.to_string(), marker == "**", marker == "*", marker == "`", None));
                            rest = &after_open[end + marker.len()..];
                            consumed = true;
                            break;
                        }
                    }
                }
            }
        }
        if consumed { continue; }
        if matches!(rest.chars().next(), Some('*' | '`' | '[')) {
            let ch_len = rest.chars().next().unwrap().len_utf8();
            segments.push((rest[..ch_len].to_string(), false, false, false, None));
            rest = &rest[ch_len..];
            continue;
        }
        let next_special = rest.char_indices().find(|(_, ch)| matches!(ch, '*' | '`' | '[')).map(|(index, _)| index).unwrap_or(rest.len());
        let end = if next_special == 0 { rest.len() } else { next_special };
        if end == 0 { break; }
        segments.push((rest[..end].to_string(), false, false, false, None));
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
        let dropped_paths: Vec<PathBuf> = root_ui.ctx().input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect());
        for path in dropped_paths {
            if path.is_file() { self.open_file(path); }
        }
        let mut filesystem_changed = false;
        let mut changed_paths: Vec<PathBuf> = Vec::new();
        while let Ok(event) = self.fs_watch_rx.try_recv() {
            if let Ok(event) = event {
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
                if tab.path.as_ref() == Some(&path) && tab.content == tab.saved {
                    if let Ok(disk) = fs::read_to_string(&path) {
                        if disk != tab.content {
                            tab.content = disk.clone();
                            tab.saved = disk;
                        }
                    }
                }
            }
        }
        if filesystem_changed { self.refresh_files(); self.git_status_dirty = true; }
        if self.custom_setting("git.autofetch", true) && self.last_git_fetch.map_or(true, |time| time.elapsed() > std::time::Duration::from_secs(300)) {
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
            *self = VSCodeClone::new(path);
        }
        for file in ctx.input(|i| i.raw.dropped_files.clone()) {
            let path = file.path();
            if path.is_file() { self.open_file(path.to_path_buf()); }
        }
        let focus_right = self.editor_split && self.focused_editor_group == 1;
        if focus_right { self.swap_editor_groups(); }
        self.handle_keys(ctx);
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
                            results.push((path, line, preview));
                        }
                        self.reference_results = if results.is_empty() { None } else { Some(results) };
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
        if delayed_save || focus_save {
            for tab in &mut self.tabs {
                if tab.dirty() {
                    if let Some(path) = &tab.path {
                        if fs::write(path, encode_file_text(&tab.content, tab.crlf, tab.encoding)).is_ok() { tab.saved = tab.content.clone(); }
                    }
                }
            }
            if self.tabs.iter().all(|tab| !tab.dirty()) { self.last_edit_at = None; }
        }
        if self.palette_open_before && !self.command_palette && self.active_tab < self.tabs.len() { self.editor_focus_request = true; }
        self.palette_open_before = self.command_palette;
        self.editor_focused_before = self.editor_focused;
        self.window_focused_before = window_focused;
        if focus_right { self.swap_editor_groups(); }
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
        "number" => SYN_NUMBER(),
        "enumMember" => Color32::from_rgb(0x79, 0xc0, 0xff),
        "property" => Color32::from_rgb(0xc9, 0xd1, 0xd9),
        "selfKeyword" | "selfType" => SYN_KEYWORD(),
        "parameter" => Color32::from_rgb(0xff, 0xa7, 0x57),
        "variable" => SYN_VARIABLE(),
        "punctuation" | "operator" => Color32::from_rgb(0xd4, 0xd4, 0xd4),
        _ => EDITOR_FG(),
    }
}

fn highlight_job_with_tokens(text: &str, extension: &str, tokens: &[(usize, usize, Color32)]) -> egui::text::LayoutJob {
    if tokens.is_empty() { return highlight_job(text, extension); }
    use egui::text::{LayoutJob, TextWrapping};
    let mut job = LayoutJob {
        text: text.to_string(),
        sections: Vec::new(),
        wrap: TextWrapping::default(),
        first_row_min_height: editor_line_height(),
        break_on_newline: true,
        halign: Align::LEFT,
        ..Default::default()
    };
    let base_job = highlight_job(text, extension);
    let mut points = vec![0, text.len()];
    for (start, end, _) in tokens {
        points.push((*start).min(text.len()));
        points.push((*end).min(text.len()));
    }
    points.sort_unstable();
    points.dedup();
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if start >= end { continue; }
        let token_index = tokens.partition_point(|(_, token_end, _)| *token_end <= start);
        let semantic_color = tokens.get(token_index)
            .filter(|(token_start, token_end, _)| start >= *token_start && end <= *token_end)
            .map(|(_, _, color)| *color);
        let middle = start + (end - start) / 2;
        let fallback_format = base_job.sections.iter()
            .find(|section| middle >= section.byte_range.start.0 && middle < section.byte_range.end.0)
            .map(|section| section.format.clone());
        push_section_with_format(&mut job, start, end, semantic_color, fallback_format);
    }
    job
}

fn highlight_job(text: &str, extension: &str) -> egui::text::LayoutJob {
    let (syn_string, syn_number, syn_function) = if extension == "py" {
        (Color32::from_rgb(0xce, 0x91, 0x78), Color32::from_rgb(0xb5, 0xce, 0xa8), Color32::from_rgb(0xdc, 0xdc, 0xaa))
    } else {
        (SYN_STRING(), SYN_NUMBER(), SYN_FUNCTION())
    };
    use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat, TextWrapping};
    let mut job = LayoutJob {
        text: text.to_string(),
        sections: Vec::new(),
        wrap: TextWrapping::default(),
        first_row_min_height: editor_line_height(),
        break_on_newline: true,
        halign: Align::LEFT,
        ..Default::default()
    };
    if text.is_empty() { return job; }
    if extension == "diff" {
        let mut cursor = 0usize;
        for line in text.split_inclusive('\n') {
            let color = if line.starts_with('+') && !line.starts_with("+++") { Color32::from_rgb(0x7d, 0xb5, 0x88) }
                else if line.starts_with('-') && !line.starts_with("---") { Color32::from_rgb(0xf4, 0x87, 0x71) }
                else if line.starts_with("@@") { Color32::from_rgb(0x56, 0x9c, 0xd6) }
                else if line.starts_with("diff ") || line.starts_with("index ") || line.starts_with("+++") || line.starts_with("---") { Color32::from_rgb(0x85, 0x88, 0x89) }
                else { EDITOR_FG() };
            push_section(&mut job, cursor, cursor + line.len(), color);
            cursor += line.len();
        }
        return job;
    }
    if extension == "md" {
        let mut cursor = 0usize;
        for line in text.split_inclusive('\n') {
            let content_len = line.trim_end_matches('\n').len();
            let content = &line[..content_len];
            let trimmed = content.trim_start();
            let heading = trimmed.starts_with('#');
            let base_color = if heading { SYN_MD_HEADING() } else if trimmed.starts_with('>') { SYN_PROPERTY() } else { EDITOR_FG() };
            let leading = content.len() - trimmed.len();
            if content_len > 0 {
                let mut code_spans = Vec::new();
                let mut search = 0usize;
                while let Some(open_rel) = content[search..].find('`') {
                    let open = search + open_rel;
                    if let Some(close_rel) = content[open + 1..].find('`') {
                        let close = open + 1 + close_rel;
                        code_spans.push((open, close + 1));
                        search = close + 1;
                    } else { break; }
                }
                let bullet = trimmed.starts_with(['-', '*']) && trimmed.chars().nth(1) == Some(' ');
                let mut points = vec![0usize, content_len];
                if bullet {
                    points.push(leading);
                    points.push((leading + 1).min(content_len));
                }
                let inline_spans = markdown_inline_spans(content);
                for (a, b, _, _, _) in &inline_spans {
                    let delimiter_len = if content[*a..].starts_with("**") || content[*a..].starts_with("__") || content[*a..].starts_with("~~") { 2 } else { 1 };
                    points.push(*a);
                    points.push((*a + delimiter_len).min(*b));
                    points.push(b.saturating_sub(delimiter_len).max(*a));
                    points.push(*b);
                }
                for (a, b) in &code_spans {
                    points.push(*a);
                    points.push(*b);
                }
                points.sort_unstable();
                points.dedup();
                for pair in points.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    if a >= b { continue; }
                    let in_code = code_spans.iter().any(|(ca, cb)| a >= *ca && b <= *cb);
                    let inline = inline_spans.iter().filter(|(sa, sb, _, _, _)| a >= *sa && b <= *sb).min_by_key(|(sa, sb, _, _, _)| sb - sa);
                    let bold_span = inline.map(|(_, _, bold, _, _)| *bold).unwrap_or(false);
                    let italic_span = inline.map(|(_, _, _, italic, _)| *italic).unwrap_or(false);
                    let strike_span = inline.map(|(_, _, _, _, strike)| *strike).unwrap_or(false);
                    let color = if in_code { SYN_MD_HEADING() } else if bullet && a == leading { SYN_TYPE() } else { base_color };
                    let font_id = if heading || bold_span { editor_mono_bold() } else { editor_mono() };
                    push_section_decorated(&mut job, cursor + a, cursor + b, color, font_id, italic_span, false, strike_span);
                }
            }
            if line.len() > content_len {
                push_section(&mut job, cursor + content_len, cursor + line.len(), EDITOR_FG());
            }
            cursor += line.len();
        }
        if cursor < text.len() { push_section(&mut job, cursor, text.len(), EDITOR_FG()); }
        return job;
    }
    if matches!(extension, "css" | "scss" | "less") {
        let bytes = text.as_bytes();
        let mut i = 0usize;
        let mut depth = 0usize;
        while i < bytes.len() {
            let start = i;
            let byte = bytes[i];
            if byte == b'/' && bytes.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') { i += 1; }
                i = (i + 2).min(bytes.len());
                push_section(&mut job, start, i, SYN_COMMENT());
                continue;
            }
            if byte == 34u8 || byte == 39u8 {
                i += 1;
                while i < bytes.len() && bytes[i] != byte {
                    if bytes[i] == 92u8 { i += 1; }
                    i += 1;
                }
                i = (i + 1).min(bytes.len());
                push_section(&mut job, start, i, syn_string);
                continue;
            }
            if byte == b'{' {
                depth += 1;
                i += 1;
                push_section(&mut job, start, i, SYN_OPERATOR());
                continue;
            }
            if byte == b'}' {
                depth = depth.saturating_sub(1);
                i += 1;
                push_section(&mut job, start, i, SYN_OPERATOR());
                continue;
            }
            if byte.is_ascii_digit() {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'%')) { i += 1; }
                push_section(&mut job, start, i, syn_number);
                continue;
            }
            if byte.is_ascii_alphabetic() || matches!(byte, b'#' | b'.' | b'-' | b'_' | b'@') {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b'#' | b'.')) { i += 1; }
                let mut lookahead = i;
                while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() { lookahead += 1; }
                let word = &text[start..i];
                let color = if depth > 0 && bytes.get(lookahead) == Some(&b':') { SYN_VARIABLE() }
                    else if depth == 0 || word.starts_with('@') { SYN_KEYWORD() }
                    else if word.eq_ignore_ascii_case("important") { SYN_CONTROL() }
                    else { EDITOR_FG() };
                push_section(&mut job, start, i, color);
                continue;
            }
            i += 1;
            let color = if matches!(byte, b':' | b';' | b',' | b'(' | b')' | b'[' | b']') { SYN_OPERATOR() } else { EDITOR_FG() };
            push_section(&mut job, start, i, color);
        }
        return job;
    }
    if matches!(extension, "html" | "xml" | "svg") {
        let bytes = text.as_bytes();
        let mut cursor = 0usize;
        while cursor < bytes.len() {
            if bytes[cursor] == b'<' {
                if cursor + 3 < bytes.len() && &bytes[cursor..cursor + 4] == b"<!--" {
                    let end = text[cursor + 4..].find("-->").map(|relative| cursor + 4 + relative + 3).unwrap_or(bytes.len());
                    push_section(&mut job, cursor, end, SYN_COMMENT());
                    cursor = end;
                    continue;
                }
                let tag_start = cursor;
                let mut end = cursor + 1;
                let mut quote = 0u8;
                while end < bytes.len() {
                    let byte = bytes[end];
                    if quote != 0 {
                        if byte == quote && bytes.get(end.wrapping_sub(1)) != Some(&92u8) { quote = 0; }
                    } else if byte == 34u8 || byte == 39u8 {
                        quote = byte;
                    } else if byte == b'>' {
                        end += 1;
                        break;
                    }
                    end += 1;
                }
                end = end.min(bytes.len());
                push_section(&mut job, tag_start, (tag_start + 1).min(end), SYN_OPERATOR());
                let mut inner = tag_start + 1;
                if inner < end && bytes[inner] == b'/' {
                    push_section(&mut job, inner, inner + 1, SYN_OPERATOR());
                    inner += 1;
                }
                let name_start = inner;
                while inner < end && (bytes[inner].is_ascii_alphanumeric() || matches!(bytes[inner], b'-' | b'_' | b':')) { inner += 1; }
                if inner > name_start { push_section(&mut job, name_start, inner, SYN_KEYWORD()); }
                while inner < end {
                    while inner < end && bytes[inner].is_ascii_whitespace() { inner += 1; }
                    if inner >= end { break; }
                    if bytes[inner] == b'>' || (bytes[inner] == b'/' && bytes.get(inner + 1) == Some(&b'>')) {
                        push_section(&mut job, inner, end, SYN_OPERATOR());
                        break;
                    }
                    if bytes[inner] == 34u8 || bytes[inner] == 39u8 {
                        let quote = bytes[inner];
                        let string_start = inner;
                        inner += 1;
                        while inner < end && bytes[inner] != quote { inner += 1; }
                        inner = (inner + 1).min(end);
                        push_section(&mut job, string_start, inner, syn_string);
                        continue;
                    }
                    if bytes[inner] == b'=' {
                        push_section(&mut job, inner, inner + 1, SYN_OPERATOR());
                        inner += 1;
                        continue;
                    }
                    let attribute_start = inner;
                    while inner < end && !bytes[inner].is_ascii_whitespace() && !matches!(bytes[inner], b'=' | b'>' | b'/') { inner += 1; }
                    if inner > attribute_start { push_section(&mut job, attribute_start, inner, SYN_VARIABLE()); }
                    else { inner += 1; }
                }
                cursor = end;
            } else {
                let text_start = cursor;
                while cursor < bytes.len() && bytes[cursor] != b'<' { cursor += 1; }
                push_section(&mut job, text_start, cursor, EDITOR_FG());
            }
        }
        return job;
    }
    let keywords: &[&str] = match extension {
        "rs" => &["fn", "let", "mut", "pub", "struct", "enum", "impl", "use", "mod", "match", "if", "else", "for", "while", "loop", "return", "const", "static", "trait", "where", "async", "await", "move", "self", "Self", "crate"],
        "md" => &[],
        "js" | "ts" | "tsx" | "jsx" => &["function", "const", "let", "var", "return", "if", "else", "for", "while", "import", "export", "from", "class", "new", "async", "await"],
        "py" => &["def", "class", "return", "if", "else", "elif", "for", "while", "import", "from", "as", "with", "try", "except", "lambda", "None", "True", "False"],
        "json" | "jsonc" => &["true", "false", "null"],
        "yaml" | "yml" | "toml" => &["true", "false"],
        "c" | "h" => &["auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long", "register", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef", "union", "unsigned", "void", "volatile", "while"],
        "cpp" | "cc" | "cxx" | "hpp" => &["class", "namespace", "template", "typename", "using", "public", "private", "protected", "virtual", "override", "new", "delete", "this", "auto", "bool", "true", "false", "constexpr", "noexcept", "operator", "try", "catch", "throw"],
        "cs" => &["using", "namespace", "class", "struct", "interface", "enum", "public", "private", "protected", "internal", "static", "readonly", "void", "int", "string", "bool", "true", "false", "null", "new", "return", "if", "else", "for", "foreach", "while", "switch", "case", "break", "async", "await", "var"],
        "go" => &["package", "import", "func", "var", "const", "type", "struct", "interface", "map", "chan", "go", "defer", "return", "if", "else", "for", "range", "switch", "case", "default", "break", "continue", "nil", "true", "false"],
        "java" => &["package", "import", "class", "interface", "enum", "extends", "implements", "public", "private", "protected", "static", "final", "void", "int", "long", "boolean", "true", "false", "null", "new", "return", "if", "else", "for", "while", "switch", "case", "break", "try", "catch", "throw", "throws"],
        "sh" | "bash" | "zsh" => &["if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac", "function", "in", "echo", "export", "local", "return", "cd", "source"],
        "sql" => &["select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "alter", "drop", "join", "left", "right", "inner", "outer", "group", "by", "order", "having", "limit", "and", "or", "not", "null"],
        "html" | "xml" => &["html", "head", "body", "div", "span", "script", "style", "link", "meta", "title", "true", "false"],
        "css" | "scss" | "less" => &["import", "media", "keyframes", "font-face", "important", "inherit", "initial", "none", "auto", "true", "false"],
        _ => &[],
    };
    let control_keywords: &[&str] = match extension {
        "rs" => &["if", "else", "for", "while", "loop", "match", "return", "break", "continue", "in"],
        "js" | "ts" | "tsx" | "jsx" => &["if", "else", "for", "while", "return", "import", "export", "from", "do", "switch", "case", "break", "continue", "try", "catch", "finally", "throw", "yield", "await", "of"],
        "py" => &["if", "else", "elif", "for", "while", "return", "import", "from", "as", "with", "try", "except", "finally", "raise", "pass", "break", "continue", "yield", "await", "in"],
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" => &["if", "else", "for", "while", "return", "do", "switch", "case", "break", "continue", "goto", "try", "catch", "throw", "default"],
        "cs" => &["if", "else", "for", "foreach", "while", "return", "do", "switch", "case", "break", "continue", "try", "catch", "finally", "throw", "using", "yield", "await", "in"],
        "go" => &["if", "else", "for", "return", "range", "switch", "case", "break", "continue", "go", "defer", "select", "default", "import", "package"],
        "java" => &["if", "else", "for", "while", "return", "do", "switch", "case", "break", "continue", "try", "catch", "finally", "throw", "throws", "import", "package"],
        "sh" | "bash" | "zsh" => &["if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac", "return", "in"],
        "sql" => &["select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "alter", "drop", "join", "group", "order", "having", "limit", "and", "or", "not"],
        _ => &[],
    };
    let mut sections: Vec<(usize, usize, Color32)> = Vec::new();
    let mut start = 0usize;
    let mut state = 0u8;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if state == 0 {
            let line_comment = (b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/')
                || (b == b'#' && matches!(extension, "py" | "sh" | "toml" | "yaml" | "yml"));
            if line_comment {
                if start < i { sections.push((start, i, EDITOR_FG())); }
                start = i;
                while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
                sections.push((start, i, SYN_COMMENT()));
                start = i;
                continue;
            }
            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                if start < i { sections.push((start, i, EDITOR_FG())); }
                start = i;
                state = 1;
                i += 2;
                continue;
            }
            if b == b'"' || b == b'\'' {
                if start < i { sections.push((start, i, EDITOR_FG())); }
                start = i;
                state = b;
                i += 1;
                continue;
            }
        } else if state == 1 && b == b'*' && bytes.get(i + 1) == Some(&b'/') {
            sections.push((start, i + 2, SYN_COMMENT()));
            i += 2;
            start = i;
            state = 0;
            continue;
        } else if state != 1 && b as u8 == state && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') {
            let mut lookahead = i + 1;
            while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() { lookahead += 1; }
            let string_color = if extension == "json" && bytes.get(lookahead) == Some(&b':') { SYN_PROPERTY() } else { syn_string };
            sections.push((start, i + 1, string_color));
            i += 1;
            start = i;
            state = 0;
            continue;
        }
        i += 1;
    }
    if start < bytes.len() { sections.push((start, bytes.len(), if state == 0 { EDITOR_FG() } else if state == 1 { SYN_COMMENT() } else { syn_string })); }

    let mut final_sections = Vec::new();
    for (s, e, color) in sections {
        if color != EDITOR_FG() {
            final_sections.push((s, e, color));
            continue;
        }
        let segment = &text[s..e];
        let mut pos = 0usize;
        for word in segment.split_inclusive(|c: char| !(c == '_' || c == '$' || c.is_ascii_alphanumeric())) {
            let word_start = pos;
            let word_end = pos + word.len();
            pos = word_end;
            let trimmed = word.trim_end_matches(|c: char| !(c == '_' || c == '$' || c.is_ascii_alphanumeric()));
            let punct_start = word_start + trimmed.len();
            if extension == "rs" && matches!(trimmed, "self" | "mut") {
                if word_start < punct_start { final_sections.push((s + word_start, s + punct_start, syn_function)); }
                if punct_start < word_end { final_sections.push((s + punct_start, s + word_end, EDITOR_FG())); }
            } else if control_keywords.contains(&trimmed) {
                if word_start < punct_start { final_sections.push((s + word_start, s + punct_start, SYN_CONTROL())); }
                if punct_start < word_end { final_sections.push((s + punct_start, s + word_end, EDITOR_FG())); }
            } else if keywords.contains(&trimmed) {
                if word_start < punct_start { final_sections.push((s + word_start, s + punct_start, SYN_KEYWORD())); }
                if punct_start < word_end { final_sections.push((s + punct_start, s + word_end, EDITOR_FG())); }
            } else if trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                if word_start < punct_start { final_sections.push((s + word_start, s + punct_start, syn_number)); }
                if punct_start < word_end { final_sections.push((s + punct_start, s + word_end, EDITOR_FG())); }
            } else if !trimmed.is_empty() && word[trimmed.len()..].starts_with(['(', '!']) {
                if word_start < punct_start { final_sections.push((s + word_start, s + punct_start, syn_function)); }
                if punct_start < word_end { final_sections.push((s + punct_start, s + word_end, EDITOR_FG())); }
            } else if !word.trim().is_empty() && word.trim().chars().all(|c| matches!(c, '{' | '}')) {
                final_sections.push((s + word_start, s + word_end, SYN_BRACKET()));
            } else if extension == "md" && trimmed.starts_with('#') {
                final_sections.push((s + word_start, s + word_end, SYN_KEYWORD()));
            } else {
                let is_identifier = !trimmed.is_empty() && trimmed.chars().all(|c| c == '_' || c == '$' || c.is_ascii_alphanumeric()) && trimmed.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$');
                let word_color = if is_identifier && !matches!(extension, "md" | "txt") { SYN_VARIABLE() } else { EDITOR_FG() };
                final_sections.push((s + word_start, s + word_end, word_color));
            }
        }
    }
    final_sections.sort_by_key(|(s, _, _)| *s);
    final_sections.dedup_by(|a, b| {
        if a.0 == b.0 && a.1 == b.1 { true } else { false }
    });
    let mut cursor = 0usize;
    for (s, e, color) in final_sections {
        if s > cursor {
            push_section(&mut job, cursor, s, EDITOR_FG());
        }
        if e > s { push_section(&mut job, s, e, color); }
        cursor = cursor.max(e);
    }
    if cursor < text.len() { push_section(&mut job, cursor, text.len(), EDITOR_FG()); }
    job
}

fn push_section(job: &mut egui::text::LayoutJob, start: usize, end: usize, color: Color32) {
    push_section_styled(job, start, end, color, editor_mono());
}

fn push_section_styled(job: &mut egui::text::LayoutJob, start: usize, end: usize, color: Color32, font_id: FontId) {
    push_section_decorated(job, start, end, color, font_id, false, false, false);
}

fn push_section_decorated(job: &mut egui::text::LayoutJob, start: usize, end: usize, color: Color32, font_id: FontId, italics: bool, underline: bool, strikethrough: bool) {
    use egui::text::{ByteIndex, LayoutSection, TextFormat};
    job.sections.push(LayoutSection {
        leading_space: 0.0,
        wrap_indent: 0.0,
        byte_range: ByteIndex(start)..ByteIndex(end),
        format: TextFormat {
            font_id,
            line_height: Some(editor_line_height()),
            color,
            italics,
            underline: if underline { Stroke::new(1.0, color) } else { Stroke::NONE },
            strikethrough: if strikethrough { Stroke::new(1.0, color) } else { Stroke::NONE },
            ..Default::default()
        },
    });
}

fn push_section_with_format(job: &mut egui::text::LayoutJob, start: usize, end: usize, color: Option<Color32>, fallback: Option<egui::text::TextFormat>) {
    use egui::text::{ByteIndex, LayoutSection, TextFormat};
    let mut format = fallback.unwrap_or_else(|| TextFormat {
        font_id: editor_mono(),
        line_height: Some(editor_line_height()),
        color: EDITOR_FG(),
        ..Default::default()
    });
    if let Some(color) = color { format.color = color; }
    job.sections.push(LayoutSection {
        leading_space: 0.0,
        wrap_indent: 0.0,
        byte_range: ByteIndex(start)..ByteIndex(end),
        format,
    });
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
                cursor += 1;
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

