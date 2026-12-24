//! Quick Open and the Command Palette share a text input, result viewport and
//! keyboard navigation. Results keep native paths, independent of display text.
use super::*;
pub(super) mod document;
use controls::{focus_border, keycaps, label, popup, scrollbar, text_width};
pub(super) use document::{DocumentPicker, language_id, language_label};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

const ROW: f32 = 22.;
const TOP: f32 = 38.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Quick,
    Recent,
    Themes,
    Icons(file_icons::Kind),
    Notebook(notebook::Pick),
    NewFile,
    Clone,
    Url,
    Document(DocumentPicker),
    Tasks(tasks::Pick),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Address {
    line: i64,
    column: i64,
}

fn one_based(n: i64, count: usize) -> usize {
    if n < 0 {
        count.saturating_sub(n.unsigned_abs() as usize)
    } else {
        (n as usize).saturating_sub(1).min(count.saturating_sub(1))
    }
}

impl Address {
    pub(super) fn new(line: i64, column: i64) -> Self {
        Self { line, column }
    }
    pub(super) fn from_scalar(source: &str, line: usize, col: usize) -> Self {
        let text = source.split('\n').nth(line).unwrap_or_default();
        Self {
            line: line as i64 + 1,
            column: text.chars().take(col).map(char::len_utf16).sum::<usize>() as i64 + 1,
        }
    }
    fn parse(value: &str) -> Option<Self> {
        let (line, col) = value.trim().split_once([':', ',']).unwrap_or((value, ""));
        let line = line.trim().parse().ok()?;
        let column = if col.trim().is_empty() {
            1
        } else {
            col.trim().parse().ok()?
        };
        Some(Self { line, column })
    }
    fn resolve(self, source: &str) -> (usize, usize) {
        let line = one_based(self.line, editor_line_count(source));
        let text = source.split('\n').nth(line).unwrap_or_default();
        let mut units = one_based(self.column, text.encode_utf16().count() + 1);
        let col = text
            .chars()
            .take_while(|c| {
                if units < c.len_utf16() {
                    return false;
                }
                units -= c.len_utf16();
                true
            })
            .count();
        (line, col)
    }
    pub(super) fn from_lsp(line: usize, col: usize) -> Self {
        Self {
            line: line as i64 + 1,
            column: col as i64 + 1,
        }
    }
}

/// Parse only a numeric suffix. A Windows drive, a URI or an ordinary colon
/// in the basename should not be mistaken for a position.
pub(super) fn path_address(input: &str) -> (&str, Option<Address>) {
    let Some((base, last)) = input.rsplit_once(':') else {
        return (input, None);
    };
    if let Some((rest, n)) = base.rsplit_once(':') {
        if !rest.is_empty() && n.trim().parse::<i64>().is_ok() {
            if let Some(at) = Address::parse(&input[rest.len() + 1..]) {
                return (rest, Some(at));
            }
        }
    }
    if !base.is_empty() {
        if let Some(at) = Address::parse(last) {
            return (base, Some(at));
        }
    }
    (input, None)
}

#[derive(Clone, Debug)]
enum Target {
    Command(String),
    File(PathBuf, Option<Address>),
    Folder(PathBuf),
    Symbol(Option<PathBuf>, Address, u64),
    Position(Address),
    Theme(String),
    IconTheme(file_icons::Kind, String),
    BrowseIcons(file_icons::Kind),
    BrowseThemes,
    Prefix(&'static str),
    NewFile(String),
    Clone(String),
    Url(String),
    Document(document::Action),
    Notebook(notebook::Choice),
    Task(tasks::Action),
    Message,
}

#[derive(Clone, Debug)]
struct Item {
    label: String,
    detail: String,
    subtitle: String,
    pinned: bool,
    folder: bool,
    group: String,
    shortcut: String,
    target: Target,
    rank: usize,
    recent: bool,
}

impl Item {
    fn new(label: impl Into<String>, target: Target) -> Self {
        Self {
            label: label.into(),
            target,
            detail: String::new(),
            subtitle: String::new(),
            pinned: false,
            folder: false,
            group: String::new(),
            shortcut: String::new(),
            rank: 0,
            recent: false,
        }
    }
    fn message(text: impl Into<String>) -> Self {
        Self::new(text, Target::Message)
    }
    fn file(path: PathBuf, root: &Path, at: Option<Address>, rank: usize, recent: bool) -> Self {
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let label = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let detail = relative
            .parent()
            .unwrap_or(Path::new(""))
            .display()
            .to_string();
        let mut item = if path.is_dir() {
            Self::new(label, Target::Folder(path))
        } else {
            Self::new(label, Target::File(path, at))
        };
        item.detail = detail;
        item.recent = recent;
        item.rank = rank;
        item
    }
    fn supports_side(&self) -> bool {
        matches!(self.target, Target::File(..) | Target::Symbol(..))
    }
    fn can_remove(&self) -> bool {
        self.recent && !matches!(self.target, Target::Symbol(..))
    }
}

#[derive(Default)]
pub(super) struct Picker {
    mode: Mode,
    query: Option<String>,
    items: Vec<Item>,
    scroll: f32,
    context: Option<(u64, usize, usize)>,
    symbols_rx: Option<mpsc::Receiver<Vec<Item>>>,
    workspace_symbols: Option<Vec<Item>>,
    file_symbols: Option<(PathBuf, Vec<Item>)>,
    cancelled: Arc<AtomicBool>,
    pub dirty: bool,
    theme_owner: Option<String>,
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn file_rank(needle: &str, relative: &str, name: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if name.eq_ignore_ascii_case(needle) {
        return Some(0);
    }
    let lower = name.to_lowercase();
    if lower.starts_with(needle) {
        return Some(1);
    }
    if let Some(at) = lower.find(needle) {
        return Some(3 + at);
    }
    let normalized = relative.replace('\\', "/").to_lowercase();
    if let Some(at) = normalized.find(needle) {
        return Some(20 + at);
    }
    fuzzy_score(needle, &lower)
        .map(|n| n + 50)
        .or_else(|| fuzzy_score(needle, &normalized).map(|n| n + 100))
}

fn command_score(needle: &str, title: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if title.eq_ignore_ascii_case(needle) {
        return Some(0);
    }
    let title = title.to_lowercase();
    let normalized = needle.trim_end_matches(['.', '…']);
    if title.trim_end_matches(['.', '…']).replace(": ", " ") == normalized.replace(": ", " ") {
        return Some(0);
    }
    let action = title.split_once(": ").map_or(title.as_str(), |(_, s)| s);
    if action == needle {
        return Some(1);
    }
    if action.starts_with(needle) {
        return Some(2);
    }
    if title.starts_with(needle) {
        return Some(3);
    }
    if let Some(at) = title.find(needle) {
        return Some(4 + at);
    }
    let words: Option<usize> = needle.split_whitespace().map(|s| title.find(s)).sum();
    if let Some(score) = words {
        return Some(60 + score);
    }
    fuzzy_score(needle, &title).map(|s| s + 120)
}

pub(super) fn declaration(text: &str, markdown: bool) -> Option<(String, u64)> {
    let mut text = text.trim_start();
    if markdown {
        let level = text.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&level) && text.as_bytes().get(level) == Some(&b' ') {
            return Some((text.trim_end().to_owned(), 15));
        }
        return None;
    }
    for _ in 0..6 {
        let Some(rest) = [
            "pub ",
            "pub(crate) ",
            "pub(super) ",
            "export ",
            "default ",
            "public ",
            "private ",
            "protected ",
            "static ",
            "async ",
            "unsafe ",
            "abstract ",
        ]
        .iter()
        .find_map(|p| text.strip_prefix(p)) else {
            break;
        };
        text = rest.trim_start();
    }
    for (prefix, kind) in [
        ("fn ", 12),
        ("def ", 12),
        ("function ", 12),
        ("func ", 12),
        ("class ", 5),
        ("struct ", 23),
        ("enum ", 10),
        ("trait ", 11),
        ("interface ", 11),
        ("impl ", 5),
        ("mod ", 2),
        ("type ", 26),
        ("const ", 14),
        ("let ", 13),
        ("var ", 13),
        ("macro_rules! ", 12),
    ] {
        if let Some(after) = text.strip_prefix(prefix) {
            let after = after
                .trim_start()
                .strip_prefix("mut ")
                .unwrap_or(after.trim_start());
            let name = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                .collect::<String>();
            if !name.is_empty() {
                return Some((name, kind));
            }
        }
    }
    None
}

fn fallback_symbols(text: &str, path: Option<&Path>, workspace: Option<&Path>) -> Vec<Item> {
    let markdown = path.is_some_and(|p| path_lsp_language(p) == Some("markdown"));
    let mut symbols = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let Some((name, kind)) = declaration(line, markdown) else {
            continue;
        };
        if workspace.is_some() && kind == 13 {
            continue;
        }
        let col = if markdown {
            0
        } else {
            line.find(&name)
                .map(|n| line[..n].encode_utf16().count())
                .unwrap_or_default()
        };
        let mut symbol = Item::new(
            name,
            Target::Symbol(path.map(Path::to_path_buf), Address::from_lsp(i, col), kind),
        );
        if let (Some(root), Some(path)) = (workspace, path) {
            symbol.detail = path
                .strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string();
        }
        symbols.push(symbol);
    }
    symbols
}

impl VSCodeClone {
    pub(super) fn show_picker(&mut self, prefix: &str) {
        self.file_icons.restore();
        self.open_menu = None;
        self.layout_picker = None;
        self.command_query = prefix.to_string();
        self.command_selected = 0;
        self.command_palette = true;
        self.theme_picker = false;
        self.picker = Picker::default();
        self.suggest.close();
        self.terminal_focused = false;
        self.editor_focus_request = false;
        self.chat_focus_request = false;
    }
    pub(super) fn show_task_picker(&mut self, mode: tasks::Pick, initial: &str) {
        self.show_picker(initial);
        self.picker.mode = Mode::Tasks(mode);
    }
    pub(super) fn show_themes(&mut self) {
        self.show_picker("");
        self.theme_picker = true;
        self.theme_before_picker = crate::theme::current_theme_name("Dark 2026");
        self.picker.mode = Mode::Themes;
    }

    pub(super) fn show_package_themes(&mut self, id: &str) {
        self.show_themes();
        self.picker.theme_owner = Some(id.into());
    }

    pub(super) fn show_notebook_picker(&mut self, which: notebook::Pick) {
        self.show_picker("");
        self.picker.mode = Mode::Notebook(which);
    }
    pub(super) fn show_icon_themes(&mut self, kind: file_icons::Kind, owner: Option<&str>) {
        self.show_picker("");
        self.picker.mode = Mode::Icons(kind);
        self.picker.theme_owner = owner.map(str::to_owned);
    }

    fn icon_themes(&self, kind: file_icons::Kind, query: &str, owner: Option<&str>) -> Vec<Item> {
        let mut out = vec![];
        let query = query.trim();
        let product = kind == file_icons::Kind::Product;
        let browse = Item::new(
            if product {
                "Browse Additional Product Icon Themes..."
            } else {
                "Install Additional File Icon Themes..."
            },
            Target::BrowseIcons(kind),
        );
        if product && owner.is_none() && query.is_empty() {
            out.push(browse.clone())
        }
        let mut first = true;
        for choice in self.file_icons.choices(kind) {
            if owner.is_some() && owner != choice.owner.as_deref() {
                continue;
            }
            let mut item = Item::new(&choice.label, Target::IconTheme(kind, choice.id.clone()));
            item.detail = match choice.id.as_str() {
                "none" => "Disable File Icons".into(),
                id if id != choice.label => id.into(),
                _ => String::new(),
            };
            if query.is_empty() {
                if first && owner.is_none() {
                    item.group = format!("{}s", kind.label().to_lowercase());
                }
            } else {
                let Some(rank) =
                    fuzzy_score(query, &choice.label).or_else(|| fuzzy_score(query, &item.detail))
                else {
                    continue;
                };
                item.rank = rank;
            }
            first = false;
            out.push(item);
        }
        if !query.is_empty() {
            out.sort_by_key(|i| (i.rank, i.label.len()));
        }
        if owner.is_none() && (!product || !query.is_empty()) {
            out.push(browse)
        }
        out
    }

    fn color_themes(&self, query: &str, owner: Option<&str>) -> Vec<Item> {
        let mut out = vec![];
        let mut previous = "";
        let query = query.trim();
        let mut browse = Item::new("Browse Additional Color Themes...", Target::BrowseThemes);
        if query.is_empty() && owner.is_none() {
            out.push(browse.clone())
        }
        for choice in theme_choices() {
            if owner.is_some() && choice.owner.as_deref() != owner {
                continue;
            }
            let rank = if query.is_empty() {
                0
            } else {
                let Some(rank) = fuzzy_score(query, &choice.label)
                    .or_else(|| fuzzy_score(query, choice.description()))
                else {
                    continue;
                };
                rank
            };
            let mut item = Item::new(&choice.label, Target::Theme(choice.id.clone()));
            item.detail = choice.description().to_owned();
            if query.is_empty() && owner.is_none() && choice.group != previous {
                previous = choice.group;
                item.group = choice.group.into();
            }
            item.rank = rank;
            out.push(item)
        }
        if !query.is_empty() {
            out.sort_by_key(|item| (item.rank, item.label.len()));
            if owner.is_none() {
                browse.rank = usize::MAX;
                out.push(browse);
            }
        }
        out
    }
    pub(super) fn show_recent(&mut self) {
        self.show_picker("");
        self.picker.mode = Mode::Recent;
    }
    pub(super) fn show_url_picker(&mut self) {
        self.show_picker("");
        self.picker.mode = Mode::Url;
    }
    pub(super) fn show_clone(&mut self) {
        self.show_picker("");
        self.picker.mode = Mode::Clone;
    }
    pub(super) fn show_new_file(&mut self) {
        self.show_picker("");
        self.picker.mode = Mode::NewFile;
    }

    pub(super) fn goto_address(&mut self, at: Address) {
        self.record_navigation();
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let (line, col) = at.resolve(&tab.content);
            tab.cursor_line = line;
            tab.cursor_col = col;
            // A queued selection from a background edit must not override
            // an explicit navigation, even when copying a view to a split.
            tab.selection_request = None;
            tab.multi.clear();
            tab.restore_position = true;
            if !tab.folded_lines.is_empty() {
                let lines = tab.content.split('\n').collect::<Vec<_>>();
                let folds = tab
                    .path
                    .as_ref()
                    .and_then(|p| self.lsp_folding_ranges.get(p));
                tab.folded_lines.retain(|start| {
                    *start >= line
                        || folds
                            .and_then(|ranges| {
                                ranges.iter().find(|(i, _)| i == start).map(|(_, end)| *end)
                            })
                            .or_else(|| fold_region_end(&lines, *start))
                            .is_none_or(|end| end <= line)
                });
            }
            self.editor_cursor_restore = true;
            self.editor_focus_request = true;
            let top = tab.viewport.offset.y;
            let y = tab.viewport.visual_line(line) as f32 * editor_line_height();
            if tab.viewport_height <= 0.
                || y < top
                || y + editor_line_height() > top + tab.viewport_height
            {
                self.editor_scroll_target = Some((y - 6. * editor_line_height()).max(0.));
            } else {
                self.editor_scroll_target = None;
            }
            self.record_navigation();
        }
    }

    fn pick_commands(&self, query: &str) -> Vec<Item> {
        let mut out = Vec::new();
        let query = query.trim().to_lowercase();
        let mut add = |name: &str, command: &str, keys: &'static str| {
            let Some(score) = command_score(&query, name) else {
                return;
            };
            let recent = self
                .recent_commands
                .iter()
                .position(|action| action == command);
            let mut item = Item::new(name, Target::Command(command.to_string()));
            item.shortcut = self
                .bindings
                .shortcut(&keybindings::command_id(command, name), keys);
            item.recent = recent.is_some();
            item.rank = if query.is_empty() {
                recent.unwrap_or(100)
            } else {
                score
            };
            out.push(item);
        };
        for &(label, action, keys) in commands::COMMANDS {
            if action.starts_with("md-") || action == "markdown-preview" {
                let Some(tab) = self.tabs.get(self.active_tab) else {
                    continue;
                };
                if !match action {
                    "md-side" | "md-locked" | "markdown-preview" => tab.markdown_source(),
                    "md-source" | "md-refresh" => tab.markdown_mode != tabs::MarkdownMode::Source,
                    "md-lock" => tab.markdown_mode == tabs::MarkdownMode::Side,
                    _ => tab.markdown_source() || tab.markdown_mode != tabs::MarkdownMode::Source,
                } {
                    continue;
                }
            }
            if action.starts_with("image-")
                && !self
                    .tabs
                    .get(self.active_tab)
                    .is_some_and(|t| t.image.is_some())
            {
                continue;
            }
            add(label, action, keys);
        }
        for &(_, label, action, keys) in groups::COMMANDS.iter().chain(gallery::COMMANDS) {
            add(label, action, keys);
        }
        let notebook = self
            .tabs
            .get(self.active_tab)
            .is_some_and(EditorTab::notebook_editor);
        for &(_, label, action, keys) in notebook::COMMANDS {
            if action == "nb-new" || notebook {
                add(label, action, keys);
            }
        }
        for info in &self.extension_host.infos {
            for (cmd, label) in &info.commands {
                add(label, &format!("extension-command:{cmd}"), "");
            }
        }
        out.sort_by_cached_key(|i| (i.rank, !i.recent, i.label.to_lowercase()));
        if query.is_empty() {
            if let Some(item) = out.first_mut().filter(|i| i.recent) {
                item.group = "recently used".into();
            }
            if let Some(item) = out.iter_mut().find(|i| !i.recent) {
                item.group = "other commands".into();
            }
        }
        out
    }

    fn pick_files(&self, q: &str, only_recent: bool) -> Vec<Item> {
        let (name, at) = path_address(q.trim());
        let needle = name.replace('\\', "/").to_lowercase();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let active = self.tabs.get(self.active_tab).and_then(|t| t.path.as_ref());
        let files = active.into_iter().chain(self.recent_files.iter()).chain(
            self.tabs
                .iter()
                .chain(self.grid.other_tabs())
                .filter_map(|t| t.path.as_ref()),
        );
        if only_recent {
            for path in &self.recent_workspaces {
                if (path.is_dir()
                    || (path.is_file() && path.extension().is_some_and(|e| e == "code-workspace")))
                    && seen.insert(path.clone())
                {
                    if let Some(rank) = fuzzy_score(&needle, &path.to_string_lossy()) {
                        let mut item = Item::file(path.clone(), &self.workspace, at, rank, true);
                        item.target = Target::Folder(path.clone());
                        out.push(item);
                    }
                }
            }
            if let Some(first) = out.first_mut() {
                first.group = "folders & workspaces".into();
            }
        }
        let folders = out.len();
        for path in files {
            if !path.is_file() || !seen.insert(path.clone()) {
                continue;
            }
            let basename = path.file_name().unwrap_or_default().to_string_lossy();
            let label = self.scope.label_path(path);
            let relative = label.to_string_lossy();
            let Some(rank) = file_rank(&needle, &relative, &basename) else {
                continue;
            };
            let mut item = Item::file(path.clone(), &self.workspace, at, rank, true);
            if self.scope.multi() {
                item.detail = label
                    .parent()
                    .unwrap_or(Path::new(""))
                    .display()
                    .to_string();
            }
            out.push(item);
        }
        out[folders..].sort_by_key(|item| item.rank);
        if let Some(first) = out.get_mut(folders) {
            first.group = if only_recent {
                "files"
            } else {
                "recently opened"
            }
            .into();
        }
        if !only_recent && (!needle.is_empty() || out.is_empty()) {
            let recent = out.len();
            let input = PathBuf::from(name);
            let candidates = if input.is_absolute() && input.is_file() {
                vec![input]
            } else {
                self.workspace_files()
            };
            for path in candidates {
                if seen.contains(&path) {
                    continue;
                }
                let basename = path.file_name().unwrap_or_default().to_string_lossy();
                let label = self.scope.label_path(&path);
                let relative = label.to_string_lossy();
                let Some(rank) = file_rank(&needle, &relative, &basename) else {
                    continue;
                };
                let mut item = Item::file(path, &self.workspace, at, rank, false);
                if self.scope.multi() {
                    item.detail = label
                        .parent()
                        .unwrap_or(Path::new(""))
                        .display()
                        .to_string();
                }
                out.push(item);
            }
            out[recent..].sort_by_key(|item| item.rank);
            if let Some(first) = out.get_mut(recent) {
                first.group = "file results".into();
            }
        }
        out
    }
    fn pick_symbols(
        &mut self,
        ui: &Ui,
        state: &mut Picker,
        filter: &str,
        workspace: bool,
    ) -> Vec<Item> {
        let by_kind = filter.starts_with(':');
        let query = filter.trim_start_matches(':').trim().to_string();
        let mut out = Vec::new();
        if workspace {
            if self.lsp_workspace_symbol_query != query
                && self.lsp_workspace_symbol_request.is_none()
            {
                if let Some(id) = self
                    .lsp
                    .as_mut()
                    .and_then(|lsp| lsp.workspace_symbols(&query))
                {
                    self.lsp_workspace_symbol_request = Some((id, query.clone()));
                }
            }
            if self.lsp_workspace_symbol_query == query {
                for (name, path, line, col, kind) in &self.lsp_workspace_symbols {
                    let mut item = Item::new(
                        name,
                        Target::Symbol(Some(path.clone()), Address::from_lsp(*line, *col), *kind),
                    );
                    item.detail = path
                        .strip_prefix(&self.workspace)
                        .unwrap_or(path)
                        .display()
                        .to_string();
                    out.push(item);
                }
            }
            if out.is_empty() && state.workspace_symbols.is_none() && state.symbols_rx.is_none() {
                let (tx, rx) = mpsc::channel();
                let paths = self.workspace_files();
                let workspace = self.workspace.clone();
                let ctx = ui.ctx().clone();
                let cancelled = state.cancelled.clone();
                let drafts: HashMap<_, _> = self
                    .tabs
                    .iter()
                    .chain(self.grid.other_tabs())
                    .filter(|tab| tab.editable() && tab.dirty())
                    .filter_map(|tab| Some((tab.path.clone()?, tab.content.clone())))
                    .collect();
                state.symbols_rx = Some(rx);
                std::thread::spawn(move || {
                    let mut symbols = Vec::new();
                    for path in paths {
                        if cancelled.load(Ordering::Relaxed) {
                            return;
                        }
                        let ext = path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or_default();
                        if !matches!(
                            ext,
                            "rs" | "js"
                                | "ts"
                                | "tsx"
                                | "jsx"
                                | "c"
                                | "h"
                                | "cpp"
                                | "hpp"
                                | "cs"
                                | "go"
                                | "java"
                                | "md"
                                | "rb"
                                | "py"
                                | "php"
                        ) {
                            continue;
                        }
                        if !path
                            .symlink_metadata()
                            .is_ok_and(|m| m.is_file() && m.len() < 4_194_304)
                        {
                            continue;
                        }
                        if let Some(text) = drafts.get(&path) {
                            symbols.extend(fallback_symbols(text, Some(&path), Some(&workspace)));
                        } else if let Ok(text) = fs::read_to_string(&path) {
                            symbols.extend(fallback_symbols(&text, Some(&path), Some(&workspace)));
                        }
                        if symbols.len() >= 100_000 {
                            break;
                        }
                    }
                    let _ = tx.send(symbols);
                    ctx.request_repaint();
                });
            }
            if out.is_empty() {
                if let Some(cache) = &state.workspace_symbols {
                    out.extend(
                        cache
                            .iter()
                            .filter(|i| fuzzy_score(&query, &i.label).is_some())
                            .cloned(),
                    );
                }
            }
        } else {
            let path = self.tabs.get(self.active_tab).and_then(|t| t.path.clone());
            if let Some(path) = &path {
                self.request_extension_document_symbols(path);
                let hash = self
                    .lsp_versions
                    .get(path)
                    .map(|(_, hash)| *hash)
                    .unwrap_or(0);
                if hash != 0
                    && self.lsp_symbols_request.is_none()
                    && self.lsp_symbols_requested.get(path) != Some(&hash)
                {
                    if let Some(id) = self.lsp.as_mut().and_then(|lsp| lsp.document_symbols(path)) {
                        self.lsp_symbols_request = Some((id, path.clone(), hash));
                    }
                }
                if let Some(symbols) = self.lsp_symbols.get(path) {
                    let mut stack = Vec::<String>::new();
                    for (line, name, kind, depth) in symbols {
                        stack.truncate(*depth);
                        let mut item = Item::new(
                            name,
                            Target::Symbol(Some(path.clone()), Address::from_lsp(*line, 0), *kind),
                        );
                        item.detail = stack.last().cloned().unwrap_or_default();
                        stack.push(name.clone());
                        out.push(item);
                    }
                }
            }
            if out.is_empty() {
                if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) {
                    out = fallback_symbols(&tab.content, path.as_deref(), None);
                }
            }
        }
        out.retain_mut(|item| {
            if let Some(rank) = fuzzy_score(&query, &item.label) {
                item.rank = rank;
                true
            } else {
                false
            }
        });
        out.sort_by_key(|item| {
            let kind = if let Target::Symbol(_, _, kind) = item.target {
                kind
            } else {
                0
            };
            (if by_kind { kind } else { 0 }, item.rank)
        });
        let count = out.len();
        if let Some(first) = out.first_mut() {
            first.group = format!("symbols ({count})");
        }
        if out.is_empty() && state.symbols_rx.is_some() {
            out.push(Item::message("Searching for workspace symbols…"));
        }
        out
    }

    // A literal @ in a filename takes precedence over the symbol separator.
    // Cache the declarations for this picker so incremental queries only filter.
    fn file_symbol_results(&self, input: &str, state: &mut Picker) -> Option<Vec<Item>> {
        let (file, query) = input.rsplit_once('@')?;
        if file.is_empty() || !self.pick_files(input, false).is_empty() {
            return None;
        }
        let candidate = self
            .pick_files(file.trim(), false)
            .into_iter()
            .min_by_key(|item| item.rank)?;
        let Target::File(path, _) = candidate.target else {
            return None;
        };
        if state
            .file_symbols
            .as_ref()
            .is_none_or(|(prev, _)| prev != &path)
        {
            let symbols = if let Some(tab) = self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .find(|t| t.path.as_ref() == Some(&path) && t.editable())
            {
                fallback_symbols(&tab.content, Some(&path), None)
            } else if path
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() < 4_194_304)
            {
                fs::read_to_string(&path)
                    .ok()
                    .map(|text| fallback_symbols(&text, Some(&path), None))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            state.file_symbols = Some((path, symbols));
        }
        let (_, symbols) = state.file_symbols.as_ref()?;
        let mut out: Vec<Item> = symbols
            .iter()
            .filter_map(|item| {
                let rank = fuzzy_score(query.trim(), &item.label)?;
                let mut symbol = item.clone();
                symbol.rank = rank;
                Some(symbol)
            })
            .collect();
        out.sort_by_key(|item| item.rank);
        if let Some(first) = out.first_mut() {
            first.group = candidate.label;
        }
        if out.is_empty() {
            out.push(Item::message("No matching symbols"));
        }
        Some(out)
    }

    fn picker_results(&mut self, ui: &Ui, state: &mut Picker) -> Vec<Item> {
        let q = self.command_query.clone();
        match state.mode {
            Mode::Tasks(mode) => self
                .tasks
                .choices(mode, &q, self.scope.multi())
                .into_iter()
                .map(|c| {
                    let mut item = Item::new(c.label, Target::Task(c.action));
                    item.group = c.group;
                    item.subtitle = c.detail;
                    item.recent = c.recent;
                    item.pinned = c.pinned;
                    item.folder = c.folder;
                    item
                })
                .collect(),
            Mode::Notebook(which) => {
                let mut items = self
                    .notebook_choices(which)
                    .into_iter()
                    .filter_map(|(name, detail, action)| {
                        let rank = if q.trim().is_empty() {
                            0
                        } else {
                            fuzzy_score(q.trim(), &name)
                                .or_else(|| fuzzy_score(q.trim(), &detail))?
                        };
                        let mut item = Item::new(name, Target::Notebook(action));
                        item.rank = rank;
                        item.detail = detail;
                        Some(item)
                    })
                    .collect::<Vec<_>>();
                items.sort_by_key(|i| i.rank);
                items
            }
            Mode::Icons(kind) => self.icon_themes(kind, &q, state.theme_owner.as_deref()),
            Mode::Themes => self.color_themes(&q, state.theme_owner.as_deref()),
            Mode::Url => {
                let target = q.trim();
                let url = if target.contains("://") {
                    target.to_owned()
                } else {
                    format!("https://{target}")
                };
                if url::Url::parse(&url).is_ok_and(|u| {
                    matches!(u.scheme(), "https" | "http")
                        && u.has_host()
                        && u.username().is_empty()
                        && u.password().is_none()
                }) {
                    vec![Item::new(
                        format!("Open {url} in Default Browser"),
                        Target::Url(url),
                    )]
                } else {
                    vec![Item::message("Enter an HTTP or HTTPS URL")]
                }
            }
            Mode::Clone => {
                if q.trim().is_empty() {
                    vec![Item::message("Provide an HTTPS repository URL to clone")]
                } else {
                    match workspace::repository(&q) {
                        Ok((url, name)) => vec![Item::new(
                            format!("Clone {name} from {}", url.host_str().unwrap_or("")),
                            Target::Clone(q),
                        )],
                        Err(message) => vec![Item::message(message)],
                    }
                }
            }
            Mode::NewFile => {
                let mut list = Vec::new();
                if !q.trim().is_empty() {
                    list.push(Item::new(
                        format!("Create New File ({})", q.trim()),
                        Target::NewFile(q.trim().to_string()),
                    ));
                }
                let mut text = Item::new("Text File", Target::Command("new".into()));
                text.shortcut = "Ctrl+N".into();
                list.push(text);
                list
            }
            Mode::Recent => self.pick_files(&q, true),
            Mode::Document(mode) => self.document_choices(mode, &q),
            Mode::Quick => {
                if let Some(query) = q.strip_prefix('>') {
                    return self.pick_commands(query);
                }
                if let Some(query) = q.strip_prefix('@') {
                    return self.pick_symbols(ui, state, query, false);
                }
                if let Some(query) = q.strip_prefix('#') {
                    return self.pick_symbols(ui, state, query, true);
                }
                if let Some(value) = q.strip_prefix(':') {
                    let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) else {
                        return vec![Item::message("Open a text file to go to a line.")];
                    };
                    if let Some(at) = Address::parse(value) {
                        let (line, col) = at.resolve(&tab.content);
                        let text = if value.contains([':', ',']) {
                            format!("Go to line {} and character {}.", line + 1, col + 1)
                        } else {
                            format!("Go to line {}.", line + 1)
                        };
                        return vec![Item::new(text, Target::Position(at))];
                    }
                    return vec![Item::message(format!(
                        "Type a line number to go to (from 1 to {}).",
                        editor_line_count(&tab.content)
                    ))];
                }
                if q == "?" {
                    return [
                        ("", "Go to File…", "Ctrl+P"),
                        (">", "Show All Commands", "Ctrl+Shift+P"),
                        (":", "Go to Line/Column…", "Ctrl+G"),
                        ("@", "Go to Symbol in Editor…", "Ctrl+Shift+O"),
                        ("#", "Go to Symbol in Workspace…", "Ctrl+T"),
                    ]
                    .into_iter()
                    .map(|(prefix, name, keys)| {
                        let mut item =
                            Item::new(format!("{prefix}   {name}"), Target::Prefix(prefix));
                        item.shortcut = keys.into();
                        item
                    })
                    .collect();
                }
                self.file_symbol_results(&q, state)
                    .unwrap_or_else(|| self.pick_files(&q, false))
            }
        }
    }

    fn dismiss_picker(&mut self, ctx: &egui::Context, restore: bool) {
        if restore {
            self.tasks.cancel_prompt();
        }
        if restore {
            self.file_icons.restore();
        }
        if self.theme_picker && restore {
            crate::theme::apply_theme(&self.theme_before_picker);
        }
        self.theme_picker = false;
        self.command_palette = false;
        self.command_query.clear();
        self.command_selected = 0;
        self.picker = Picker::default();
        ctx.memory_mut(|m| m.surrender_focus(input_id()));
        self.editor_focus_request = self.tabs.get(self.active_tab).is_some_and(|t| t.editable());
        ctx.request_repaint();
    }

    fn choose_item(&mut self, ui: &mut Ui, item: Item, side: bool, mode: Mode) {
        if matches!(item.target, Target::Message) {
            return;
        }
        self.dismiss_picker(ui.ctx(), false);
        match item.target {
            Target::Task(action) => {
                if let Mode::Tasks(which) = mode {
                    self.choose_task(which, action);
                }
            }
            Target::Command(cmd) => {
                self.recent_commands.retain(|id| id != &cmd);
                self.recent_commands.insert(0, cmd.clone());
                self.recent_commands.truncate(10);
                self.run_command(ui, &cmd);
            }
            Target::File(path, at) => self.open_at(path, at, side),
            Target::Folder(path) => {
                if Some(path.as_path()) != self.scope.recent_path() {
                    self.pending_workspace = Some(path);
                }
            }
            Target::Symbol(path, at, _) => {
                if let Some(path) = path {
                    if !side
                        && self
                            .tabs
                            .get(self.active_tab)
                            .is_some_and(|t| t.path.as_ref() == Some(&path))
                    {
                        self.goto_address(at);
                    } else {
                        self.open_at(path, Some(at), side);
                    }
                } else {
                    self.goto_address(at);
                }
            }
            Target::Position(at) => self.goto_address(at),
            Target::Document(action) => self.apply_choice(action, mode),
            Target::Notebook(choice) => self.choose_notebook(ui.ctx(), choice),
            Target::IconTheme(kind, name) => {
                if self.file_icons.preview(kind, &name) {
                    let key = kind.setting();
                    let workspace = self.inspect_setting(true, None, key).1;
                    let value = if kind == file_icons::Kind::File && name == "none" {
                        serde_json::Value::Null
                    } else {
                        serde_json::json!(name)
                    };
                    if let Err(error) = self.update_setting(workspace, None, key, Some(value)) {
                        self.notify(error);
                    }
                } else {
                    self.notify(format!("Could not read {} '{}'.", kind.label(), name));
                }
                self.file_icons.restore();
            }
            Target::BrowseIcons(kind) => {
                self.file_icons.restore();
                self.extension_action(ui.ctx(), kind.query());
            }
            Target::Theme(name) => {
                if !apply_theme(&name) {
                    apply_theme(&self.theme_before_picker);
                    self.notify(format!("Could not read color theme '{name}'."));
                } else {
                    let key = self.theme_setting(ui.ctx());
                    let workspace = self.inspect_setting(true, None, key).1;
                    if let Err(error) =
                        self.update_setting(workspace, None, key, Some(serde_json::json!(name)))
                    {
                        apply_theme(&self.theme_before_picker);
                        self.notify(error);
                    }
                    self.sync_theme(ui.ctx(), true);
                }
            }
            Target::BrowseThemes => {
                apply_theme(&self.theme_before_picker);
                self.extension_action(ui.ctx(), "@category:Themes ");
            }
            Target::Prefix(prefix) => self.show_picker(prefix),
            Target::Url(url) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Target::Clone(url) => self.clone_repository(&url),
            Target::NewFile(name) => {
                let path = Path::new(&name);
                if self.scope.is_empty() {
                    if let Some(target) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                        self.open_file(target);
                    }
                    return;
                }
                if !path.is_relative()
                    || path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    self.notify("Enter a path inside this workspace.");
                } else {
                    let path = self.workspace.join(path);
                    if path.is_file() {
                        self.open_file(path);
                    } else if let Err(e) = file_ops::create_entry(&self.workspace, &name, false) {
                        self.notify(format!("Cannot create file ({e})."));
                    } else {
                        self.file_operation("create", None, &path);
                        self.refresh_files();
                        self.open_file(path);
                    }
                }
            }
            Target::Message => {}
        }
    }

    pub(super) fn open_at(&mut self, path: PathBuf, at: Option<Address>, side: bool) {
        self.explorer.focused = false;
        self.focus_destination(&path, side);
        self.open_here(path, false);
        if let Some(address) = at {
            self.goto_address(address);
        }
    }
    pub(super) fn draw_command_palette(&mut self, ui: &mut Ui, root: Rect) {
        if !self.command_palette {
            if self.picker.query.is_some() {
                self.picker = Picker::default();
            }
            return;
        }
        let mut state = std::mem::take(&mut self.picker);
        if self.theme_picker {
            state.mode = Mode::Themes;
        }
        let first = state.query.is_none();
        let ctx = ui.ctx().clone();
        let key = |key| ctx.input(|i| i.key_pressed(key));
        let modifiers = ui.input(|i| i.modifiers);
        let ctrl = modifiers.ctrl || modifiers.command;
        let enter = key(Key::Enter);
        let escape = key(Key::Escape);
        if escape && !first {
            self.dismiss_picker(&ctx, true);
            return;
        }
        if !first
            && (key(Key::F1)
                || (ctrl && modifiers.shift && key(Key::P) && !self.command_query.starts_with('>')))
        {
            self.dismiss_picker(&ctx, true);
            self.show_picker(">");
            return;
        }
        if let Some(rx) = &state.symbols_rx {
            match rx.try_recv() {
                Ok(items) => {
                    state.workspace_symbols = Some(items);
                    state.symbols_rx = None;
                    state.dirty = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => state.symbols_rx = None,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(75))
                }
            }
        }
        let context = self.tabs.get(self.active_tab).map(|tab| {
            (
                tab.view_id,
                tab.path
                    .as_ref()
                    .and_then(|p| self.lsp_symbols.get(p))
                    .map_or(0, Vec::len),
                self.lsp_workspace_symbols.len(),
            )
        });
        let changed = state.query.as_ref() != Some(&self.command_query);
        if changed || state.dirty || state.context != context {
            state.items = self.picker_results(ui, &mut state);
            if state.items.is_empty() {
                let text = if self.command_query.starts_with('>') {
                    "No matching commands"
                } else if self.command_query.starts_with(['@', '#']) {
                    "No matching symbols"
                } else if state.mode == Mode::Themes {
                    "No matching themes"
                } else {
                    "No matching results"
                };
                state.items.push(Item::message(text));
            }
            if changed {
                self.command_selected = if first && matches!(state.mode, Mode::Document(_)) {
                    state
                        .items
                        .iter()
                        .position(|i| i.rank == 1)
                        .unwrap_or_default()
                } else if first && let Mode::Icons(kind) = state.mode {
                    state.items.iter().position(|i|matches!(&i.target,Target::IconTheme(_,id) if id==self.file_icons.selected(kind))).unwrap_or_default()
                } else if first && state.mode == Mode::Themes {
                    state
                        .items
                        .iter()
                        .position(|i| matches!(&i.target,Target::Theme(id) if *id==self.theme_before_picker))
                        .unwrap_or_default()
                } else {
                    0
                };
                state.scroll = 0.;
            }
            state.query = Some(self.command_query.clone());
            state.context = context;
            state.dirty = false;
        }
        let total = state.items.len().max(1);
        let max_h = (root.height() * 0.45)
            .max(100.)
            .min((root.height() - 12.).max(62.));
        let offsets = state
            .items
            .iter()
            .scan(0., |y, item| {
                let start = *y;
                *y += if item.subtitle.is_empty() {
                    ROW
                } else {
                    ROW * 2.
                };
                Some((start, *y))
            })
            .collect::<Vec<_>>();
        let content = offsets.last().map(|p| p.1).unwrap_or(ROW);
        let h = (TOP + content + 8.).min(max_h);
        let w = 602.0_f32.min((root.width() - 12.).max(60.));
        let area = Rect::from_min_size(
            Pos2::new(
                (root.center().x - w / 2.).round() + 1.,
                self.picker_top(root, h),
            ),
            Vec2::new(w, h),
        );
        let port = Rect::from_min_max(area.min + Vec2::new(7., TOP), area.max - Vec2::new(7., 3.));
        if !first
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| !area.contains(p))
            })
        {
            self.dismiss_picker(&ctx, true);
            return;
        }
        let prior = self.command_selected;
        self.command_selected = prior.min(total - 1);
        let page = (port.height() / ROW).floor().max(1.) as usize;
        if !first {
            let cycle = ctrl && (key(Key::P) || key(Key::R));
            if key(Key::ArrowDown) || ((cycle || key(Key::Tab)) && !modifiers.shift) {
                self.command_selected = (self.command_selected + 1) % total;
            }
            if key(Key::ArrowUp) || ((cycle || key(Key::Tab)) && modifiers.shift) {
                self.command_selected = (self.command_selected + total - 1) % total;
            }
            if key(Key::PageDown) {
                self.command_selected = (self.command_selected + page).min(total - 1);
            }
            if key(Key::PageUp) {
                self.command_selected = self.command_selected.saturating_sub(page);
            }
            if ctrl && key(Key::Home) {
                self.command_selected = 0;
            }
            if ctrl && key(Key::End) {
                self.command_selected = total - 1;
            }
        }
        if changed || prior != self.command_selected {
            let (y, bottom) = offsets
                .get(self.command_selected)
                .copied()
                .unwrap_or((0., ROW));
            state.scroll = state.scroll.max(bottom - port.height()).min(y);
        }
        if let Mode::Icons(kind) = state.mode
            && (changed || prior != self.command_selected)
        {
            if let Some(Item {
                target: Target::IconTheme(_, name),
                ..
            }) = state.items.get(self.command_selected)
            {
                self.file_icons.preview(kind, name);
            } else {
                self.file_icons.restore()
            }
            ctx.request_repaint();
        }
        if state.mode == Mode::Themes {
            if let Some(Item {
                target: Target::Theme(name),
                ..
            }) = state.items.get(self.command_selected)
            {
                crate::theme::apply_theme(name);
            } else {
                crate::theme::apply_theme(&self.theme_before_picker);
            }
        }
        let id = input_id();
        let p = ui.painter().clone();
        ui.interact(root, id.with("backdrop"), Sense::click());
        popup(&p, area);
        p.rect_filled(
            area.shrink(1.),
            7,
            themed("quickInput.background", PANEL_ALT()),
        );
        let mut input = Rect::from_min_size(area.min + Vec2::splat(7.), Vec2::new(w - 14., 25.));
        let auto = self.custom_setting("window.autoDetectColorScheme", false);
        if state.mode == Mode::Themes && input.width() > 128. {
            let center = input.right_center() - Vec2::X * 11.;
            input.max.x -= 27.;
            let button = Rect::from_center_size(center, Vec2::splat(22.));
            let response = ui
                .interact(button, id.with("detect-scheme"), Sense::click())
                .on_hover_text(if auto {
                    "Disable system color mode detection"
                } else {
                    "Enable system color mode detection"
                });
            if response.hovered() {
                p.rect_filled(button, 4, HOVER());
            }
            p.circle_stroke(center, 6.5, Stroke::new(1., FG_DIM()));
            p.add(egui::Shape::convex_polygon(
                (0..=20)
                    .map(|i| {
                        center + Vec2::angled((i as f32 / 20. + 0.5) * std::f32::consts::PI) * 6.5
                    })
                    .collect(),
                if auto { ACCENT() } else { FG_DIM() },
                Stroke::NONE,
            ));
            if response.clicked() {
                self.dismiss_picker(&ctx, true);
                if let Err(err) = self.update_setting(
                    false,
                    None,
                    "window.autoDetectColorScheme",
                    Some(serde_json::json!(!auto)),
                ) {
                    self.notify(err);
                }
                self.sync_theme(&ctx, true);
                self.show_themes();
                return;
            }
        }
        p.rect_filled(input, 4, themed("input.background", BG()));
        p.rect_stroke(
            input,
            4,
            Stroke::new(1., focus_border()),
            StrokeKind::Inside,
        );
        let hint = match state.mode {
            Mode::Tasks(mode) => self.tasks.hint(mode),
            Mode::Document(mode) => mode.hint(),
            Mode::Notebook(which) => which.hint(),
            Mode::Icons(file_icons::Kind::File) => {
                "Select File Icon Theme (Up/Down Keys to Preview)"
            }
            Mode::Icons(file_icons::Kind::Product) => {
                "Select Product Icon Theme (Up/Down Keys to Preview)"
            }
            Mode::Themes => {
                if auto {
                    "Select Color Theme (detect system color mode enabled)"
                } else {
                    "Select Color Theme (detect system color mode disabled)"
                }
            }
            Mode::Recent => "Select to open (hold Ctrl to open a file to the side)",
            Mode::Url => "Enter a website to open in your default browser...",
            Mode::Clone => "Provide repository URL or press Escape to cancel",
            Mode::NewFile => "Select File Type or Enter File Name...",
            Mode::Quick => "Search files by name (append : to go to line or @ to go to symbol)",
        };
        if first {
            ctx.memory_mut(|m| m.request_focus(id));
            let mut edit = egui::text_edit::TextEditState::default();
            let caret = egui::text::CCursor::new(self.command_query.chars().count());
            edit.cursor
                .set_char_range(Some(if state.mode == Mode::Tasks(tasks::Pick::Input) {
                    egui::text::CCursorRange::two(egui::text::CCursor::new(0), caret)
                } else {
                    egui::text::CCursorRange::one(caret)
                }));
            edit.store(&ctx, id);
        }
        let edit_rect = input.shrink2(Vec2::new(7., 3.));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(edit_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(input));
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.command_query)
                        .password(
                            state.mode == Mode::Tasks(tasks::Pick::Input) && self.tasks.sensitive(),
                        )
                        .id(id)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .font(font(13.))
                        .text_color(FG())
                        .hint_text(egui::RichText::new(hint).font(font(13.)).color(FG_DIM()))
                        .desired_width(edit_rect.width()),
                );
                field.request_focus();
                if field.changed() {
                    ctx.request_repaint();
                }
            },
        );
        let port_p = p.with_clip_rect(port);
        if ui.rect_contains_pointer(port) {
            state.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        state.scroll = state.scroll.clamp(0., (content - port.height()).max(0.));
        let mut choose = None;
        let mut remove = None;
        let mut configure = None;
        let mut side = ctrl;
        let first_index = offsets.partition_point(|r| r.1 <= state.scroll);
        let mut task_button = None;
        let needle = self
            .command_query
            .trim_start_matches(['>', '@', '#'])
            .trim();
        for (i, item) in state
            .items
            .iter()
            .enumerate()
            .skip(first_index)
            .take(page + 2)
        {
            let r = Rect::from_min_size(
                port.min + Vec2::Y * (offsets[i].0 - state.scroll).round(),
                Vec2::new(port.width(), offsets[i].1 - offsets[i].0),
            );
            if !r.intersects(port) {
                continue;
            }
            let hit = ui.interact(r.intersect(port), id.with(("row", i)), Sense::click());
            let selected = i == self.command_selected;
            if selected {
                if theme_kind().starts_with("hc-") {
                    port_p.rect_stroke(r, 4, Stroke::new(1., ACCENT()), StrokeKind::Inside);
                } else {
                    port_p.rect_filled(
                        r,
                        4,
                        themed(
                            "quickInputList.focusBackground",
                            themed("list.activeSelectionBackground", BUTTON()),
                        ),
                    );
                }
            } else if hit.hovered() {
                port_p.rect_filled(r, 4, HOVER());
            }
            let fg = if selected {
                themed(
                    "quickInputList.focusForeground",
                    themed(
                        "list.activeSelectionForeground",
                        if theme_kind().starts_with("hc-") {
                            FG()
                        } else {
                            Color32::WHITE
                        },
                    ),
                )
            } else {
                themed("quickInput.foreground", FG())
            };
            let dim = if selected { fg } else { FG_DIM() };
            let mut right = r.right() - 8.;
            if hit.clicked() {
                choose = Some(i);
            }
            if selected || hit.hovered() {
                let mut action = |icon: char, title: &str| {
                    let button = Rect::from_center_size(
                        Pos2::new(right - 6., r.center().y),
                        Vec2::splat(20.),
                    );
                    let resp = ui
                        .interact(button.intersect(port), id.with((i, title)), Sense::click())
                        .on_hover_text(title);
                    if resp.hovered() {
                        port_p.rect_filled(button, 4, Color32::from_white_alpha(34));
                    }
                    port_p.text(
                        button.center(),
                        Align2::CENTER_CENTER,
                        icon.to_string(),
                        font(16.),
                        fg,
                    );
                    right -= 24.;
                    resp.clicked()
                };
                if let Target::Task(tasks::Action::Task(index)) = item.target {
                    if item.recent && action(icons::CLOSE, "Remove from Recently Used") {
                        task_button = Some(tasks::Action::Forget(index));
                    }
                    if action(icons::SETTINGS_GEAR, "Configure Task") {
                        task_button = Some(tasks::Action::Configure(index));
                    }
                    if state.mode == Mode::Tasks(tasks::Pick::Run)
                        && action(
                            if item.pinned {
                                icons::PINNED
                            } else {
                                '\u{eb2b}'
                            },
                            if item.pinned {
                                "Unpin Task"
                            } else {
                                "Pin Task"
                            },
                        )
                    {
                        task_button = Some(tasks::Action::Pin(index));
                    }
                } else if item.can_remove() && action(icons::CLOSE, "Remove from Recently Opened") {
                    remove = Some(i);
                }
                if item.supports_side()
                    && action(icons::SPLIT_HORIZONTAL, "Open to the Side (Ctrl+Enter)")
                {
                    side = true;
                    choose = Some(i);
                }
                if let Target::IconTheme(kind, ref id) = item.target
                    && self
                        .file_icons
                        .choices(kind)
                        .any(|c| c.id == *id && c.owner.is_some())
                    && action(icons::SETTINGS_GEAR, &format!("Manage {}", kind.label()))
                {
                    configure = Some(i);
                }
                if matches!(item.target, Target::Theme(_))
                    && action(icons::SETTINGS_GEAR, "Manage Color Theme")
                {
                    configure = Some(i);
                }
                if matches!(item.target, Target::Command(_))
                    && state.mode == Mode::Quick
                    && action(icons::SETTINGS_GEAR, "Configure Keybinding")
                {
                    configure = Some(i);
                }
            }
            let mut left = r.left() + 9.;
            let center = Pos2::new(left + 10., r.center().y);
            let icon = match item.target {
                Target::File(ref path, _) => {
                    if self.file_icons.enabled() {
                        self.file_icons.paint(&port_p, center, path, 18.);
                        left += 22.;
                    }
                    None
                }
                Target::BrowseThemes | Target::BrowseIcons(file_icons::Kind::Product) => {
                    Some((icons::ADD, dim, font(16.)))
                }
                Target::Folder(ref path)
                    if self.file_icons.folder(&port_p, center, path, false, true) =>
                {
                    left += 22.;
                    None
                }
                Target::Notebook(notebook::Choice::Python(_)) => {
                    Some((icons::SETI_PYTHON, LINK(), seti_font(18.)))
                }
                Target::Notebook(notebook::Choice::Trust) => Some((icons::SHIELD, dim, font(16.))),
                Target::Notebook(notebook::Choice::Extensions) => {
                    Some((icons::EXTENSIONS, dim, font(16.)))
                }
                Target::Folder(_) => Some((icons::FOLDER, dim, font(16.))),
                Target::Task(_) if item.folder => Some((icons::FOLDER, dim, font(16.))),
                Target::Document(document::Action::Language(_, ref id)) => {
                    if self.file_icons.enabled() {
                        self.file_icons.paint_language(
                            &port_p,
                            center,
                            Path::new(&format!("file.{}", document::extension(id))),
                            Some(id),
                            18.,
                        );
                        left += 22.;
                    }
                    None
                }
                Target::Symbol(_, _, kind) => Some((
                    symbol_icon(kind),
                    if selected { fg } else { LINK() },
                    font(14.),
                )),
                _ => None,
            };
            if let Some((glyph, color, face)) = icon {
                port_p.text(
                    Pos2::new(left + 10., r.center().y),
                    Align2::CENTER_CENTER,
                    glyph.to_string(),
                    face,
                    color,
                );
                left += 22.;
            }
            if i > 0
                && (!item.group.is_empty()
                    || matches!(item.target, Target::BrowseIcons(file_icons::Kind::File)))
            {
                port_p.hline(r.x_range(), r.top(), Stroke::new(1., BORDER()));
            }
            if !item.group.is_empty() && right - left > 250. {
                let used = port_p.text(
                    Pos2::new(right, r.center().y - 1.),
                    Align2::RIGHT_CENTER,
                    &item.group,
                    font(11.),
                    dim,
                );
                right = used.left() - 10.;
            } else if !item.shortcut.is_empty() && right - left > 260. {
                right = keycaps(&port_p, Pos2::new(right, r.center().y), &item.shortcut, dim) - 10.;
            }
            let title = Rect::from_min_max(
                Pos2::new(left, r.top() - 1.),
                Pos2::new(right, r.top() + ROW - 1.),
            );
            if !item.subtitle.is_empty() {
                label(
                    &port_p,
                    Rect::from_min_max(
                        Pos2::new(left, r.top() + ROW - 4.),
                        Pos2::new(right, r.bottom() - 4.),
                    ),
                    &item.subtitle,
                    font(13.),
                    fg,
                );
            }
            let query = if matches!(item.target, Target::File(..)) {
                path_address(needle)
                    .0
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
            } else if matches!(item.target, Target::Symbol(..)) {
                needle.rsplit_once('@').map_or(needle, |(_, q)| q)
            } else {
                needle
            };
            let end = match_label(&port_p, title, &item.label, query, fg, selected);
            if end + 14. < right && !item.detail.is_empty() {
                label(
                    &port_p,
                    Rect::from_min_max(Pos2::new(end + 6., title.top()), title.max),
                    &item.detail,
                    font(12.),
                    dim,
                );
            }
        }
        scrollbar(ui, id.with("scroll"), port, content, &mut state.scroll);
        if let Some(action) = task_button
            && let Mode::Tasks(mode) = state.mode
        {
            self.dismiss_picker(&ctx, false);
            self.choose_task(mode, action);
            return;
        }
        if let Some(i) = remove {
            match &state.items[i].target {
                Target::File(path, _) => self.recent_files.retain(|p| p != path),
                Target::Folder(path) => self.recent_workspaces.retain(|p| p != path),
                Target::Command(cmd) => self.recent_commands.retain(|id| id != cmd),
                _ => {}
            }
            state.items.remove(i);
            self.command_selected = self
                .command_selected
                .min(state.items.len().saturating_sub(1));
            if state.items.is_empty() {
                state.items.push(Item::message("No matching results"));
            }
        } else if let Some(i) = configure {
            if let Target::IconTheme(kind, name) = &state.items[i].target {
                let owner = self
                    .file_icons
                    .choices(*kind)
                    .find(|c| &c.id == name)
                    .and_then(|c| c.owner.clone());
                self.dismiss_picker(&ctx, true);
                if let Some(owner) = owner {
                    self.extension_action(&ctx, &format!("@id:{owner}"));
                }
                return;
            }
            if let Target::Theme(name) = &state.items[i].target {
                let owner = theme_choices()
                    .into_iter()
                    .find(|d| &d.id == name)
                    .and_then(|c| c.owner);
                self.dismiss_picker(&ctx, true);
                self.extension_action(
                    &ctx,
                    &format!(
                        "@id:{}",
                        owner.as_deref().unwrap_or("vscode.theme-defaults")
                    ),
                );
                return;
            }
            self.bindings.query = match &state.items[i].target {
                Target::Command(action) => format!(
                    "@command:{}",
                    keybindings::command_id(action, &state.items[i].label)
                ),
                _ => state.items[i].label.clone(),
            };
            self.dismiss_picker(&ctx, false);
            self.open_keybindings();
            return;
        } else {
            // TextEdit may receive pasted text and Enter in a single frame.
            if enter && !first && self.command_query != *state.query.as_ref().unwrap() {
                state.items = self.picker_results(ui, &mut state);
                self.command_selected = 0;
            }
            if let Some(item) = choose
                .or_else(|| (enter && !first).then_some(self.command_selected))
                .and_then(|i| state.items.get(i))
                .cloned()
            {
                if !matches!(item.target, Target::Message) {
                    self.choose_item(ui, item, side, state.mode);
                    return;
                }
            }
        }
        self.picker = state;
    }
}

fn input_id() -> egui::Id {
    egui::Id::unique("quick-input")
}

pub(super) fn symbol_icon(kind: u64) -> char {
    match kind {
        2..=4 => icons::SYMBOL_MODULE,
        5 => icons::SYMBOL_CLASS,
        6 | 9 | 12 => icons::SYMBOL_METHOD,
        7 => icons::SYMBOL_PROPERTY,
        8 => icons::SYMBOL_FIELD,
        10 => icons::SYMBOL_ENUM,
        11 => icons::SYMBOL_INTERFACE,
        14 => icons::SYMBOL_CONSTANT,
        15 => icons::SYMBOL_STRING,
        22 => icons::SYMBOL_ENUM_MEMBER,
        23 => icons::SYMBOL_STRUCT,
        _ => icons::SYMBOL_VARIABLE,
    }
}

pub(super) fn match_label(
    p: &egui::Painter,
    rect: Rect,
    title: &str,
    query: &str,
    color: Color32,
    selected: bool,
) -> f32 {
    if !rect.is_positive() {
        return rect.right();
    }
    let Some(range) = (!query.is_empty())
        .then(|| title.to_ascii_lowercase().find(&query.to_ascii_lowercase()))
        .flatten()
        .map(|start| start..start + query.len())
    else {
        label(p, rect, title, font(13.), color);
        return (rect.left() + text_width(p, title, font(13.))).min(rect.right());
    };
    let mut job = egui::text::LayoutJob::default();
    for (s, face, ink) in [
        (&title[..range.start], font(13.), color),
        (
            &title[range.clone()],
            bold(13.),
            if selected { color } else { LINK() },
        ),
        (&title[range.end..], font(13.), color),
    ] {
        if !s.is_empty() {
            job.append(s, 0., egui::TextFormat::simple(face, ink));
        }
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = p.layout_job(job);
    let end = rect.left() + galley.size().x;
    p.with_clip_rect(rect).galley(
        rect.left_center() - Vec2::Y * (galley.size().y / 2.),
        galley,
        color,
    );
    end
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suffix_preserves_native_paths_and_colons() {
        assert_eq!(
            path_address(r"C:\a\b.rs:17:3"),
            (
                r"C:\a\b.rs",
                Some(Address {
                    line: 17,
                    column: 3
                })
            )
        );
        assert_eq!(
            path_address("etc/a:b:2"),
            ("etc/a:b", Some(Address { line: 2, column: 1 }))
        );
        assert_eq!(path_address("notes:a.md"), ("notes:a.md", None));
        assert_eq!(path_address("foo.py:14,5").1, Address::parse("14:5"));
    }
    #[test]
    fn addresses_count_utf16_and_trailing_blank_lines() {
        let text = "one\nabc🎉end\n";
        assert_eq!(Address::parse("2:6").unwrap().resolve(text), (1, 4));
        assert_eq!(Address::parse("-1").unwrap().resolve(text), (2, 0));
        assert_eq!(Address::parse("-2:-1").unwrap().resolve(text), (1, 7));
        assert_eq!(Address::parse("999:1").unwrap().resolve(text), (2, 0));
        assert_eq!(Address::parse("1,0").unwrap().resolve(text), (0, 0));
        assert_eq!(Address::parse("abc:123"), None);
    }
    #[test]
    fn useful_results_outrank_incidental_matches() {
        assert!(
            file_rank("lib", "src/lib.rs", "lib.rs")
                < file_rank("lib", "test/model_lib.rs", "model_lib.rs")
        );
        assert!(
            command_score("word wrap", "View: Toggle Word Wrap")
                < command_score("word wrap", "Something word and wrap")
        );
        assert!(command_score("no such command", "Terminal: Create New Terminal").is_none());
        assert_eq!(command_score("save", "File: Save"), Some(1));
    }
    #[test]
    fn symbol_fallback_extracts_declarations_not_attributes() {
        let s = "#[test]\npub(crate) async fn example() {}\nstruct X;\n// fn bogus()";
        let symbols = fallback_symbols(s, Some(Path::new("x.rs")), None);
        assert_eq!(
            symbols.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            ["example", "X"]
        );
        let md = fallback_symbols(
            "## Chapter A\nnot a # heading\n# Title",
            Some(Path::new("readme.md")),
            None,
        );
        assert_eq!(md.len(), 2);
    }
    #[test]
    fn commands_have_meaningful_names_and_actions() {
        let mut names = HashSet::new();
        for (name, id, _) in commands::COMMANDS {
            assert!(names.insert(name), "duplicate command {name}");
            assert!(!name.is_empty() && !id.is_empty() && *id != "noop");
        }
    }
}
