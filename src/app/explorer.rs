//! The workspace tree keeps keyboard focus separate from the active editor.
//! Only visible rows need interaction IDs, labels and decorations.
use super::*;
use controls::{label, scrollbar};
use std::time::{Duration, Instant};

const ROW: f32 = 22.;

#[derive(Default)]
pub(super) struct Explorer {
    pub selected: Option<PathBuf>,
    pub delete: Option<PathBuf>,
    pub focused: bool,
    pub collapsed: bool,
    active: Option<PathBuf>,
    scroll: f32,
    reveal: bool,
    page: usize,
    name_parent: Option<PathBuf>,
    first_edit: bool,
    compare: Option<PathBuf>,
    options: Option<Pos2>,
    typed: String,
    typed_at: Option<Instant>,
    timeline_file: Option<PathBuf>,
}

// Lay out whole runs of like-coloured text so links may wrap within the
// paragraph without leaving a rectangular hit target over surrounding text.
pub(super) fn prompt(
    ui: &mut Ui,
    left: f32,
    top: f32,
    width: f32,
    text: &str,
    link: &str,
    suffix: &str,
) -> (f32, bool) {
    let p = ui.painter().clone();
    let mut x = left;
    let mut y = top;
    let mut clicked = false;
    let space = controls::text_width(&p, " ", font(13.));
    for (i, (part, action)) in [(text, false), (link, true), (suffix, false)]
        .into_iter()
        .enumerate()
    {
        if part.is_empty() {
            continue;
        }
        if i == 1 || part.starts_with(' ') {
            x += space;
        }
        let mut run = String::new();
        let paint = |ui: &mut Ui, x: f32, y: f32, run: &str| {
            let rect = p.text(
                Pos2::new(x, y + 9.),
                Align2::LEFT_CENTER,
                run,
                font(13.),
                if action { LINK() } else { FG() },
            );
            if !action {
                return false;
            }
            let r = ui
                .interact(
                    rect,
                    ui.scope_id().with(("empty-link", y.to_bits())),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.hovered() {
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1., LINK()),
                );
            }
            r.clicked()
        };
        for word in part.split_whitespace() {
            let candidate = if run.is_empty() {
                word.to_owned()
            } else {
                format!("{run} {word}")
            };
            if x + controls::text_width(&p, &candidate, font(13.)) > left + width + 1.
                && (!run.is_empty() || x > left)
            {
                if !run.is_empty() {
                    clicked |= paint(ui, x, y, &run);
                }
                x = left;
                y += 18.;
                run = word.to_owned();
            } else {
                run = candidate;
            }
        }
        clicked |= paint(ui, x, y, &run);
        x += controls::text_width(&p, &run, font(13.));
    }
    (y + 18., clicked)
}

fn parent_row(rows: &[Row], current: usize) -> Option<usize> {
    let depth = rows.get(current)?.depth;
    (0..current).rev().find(|&i| rows[i].depth < depth)
}

fn scroll_to_item(offset: f32, index: usize, height: f32) -> f32 {
    let y = index as f32 * ROW;
    offset.min(y).max(y + ROW - height).max(0.)
}

impl VSCodeClone {
    fn file_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let compact = self.custom_setting("explorer.compactFolders", true);
        if self.scope.multi() && !self.explorer.collapsed {
            for node in &self.tree {
                rows.push(Row {
                    path: node.path.clone(),
                    name: node.name.clone(),
                    depth: 0,
                    is_dir: true,
                });
                if self.expanded.contains(&node.path) {
                    collect_rows(&node.children, &self.expanded, 1, compact, &mut rows);
                }
            }
        } else if !self.scope.multi() && self.expanded.contains(&self.workspace) {
            collect_rows(&self.tree, &self.expanded, 0, compact, &mut rows);
        }
        rows
    }

    pub(super) fn focus_explorer(&mut self, ctx: &egui::Context) {
        self.activity = Activity::Explorer;
        self.sidebar_visible = true;
        self.explorer.focused = true;
        self.explorer.reveal = true;
        self.terminal_focused = false;
        self.editor_focus_request = false;
        self.editor_focused = false;
        ctx.memory_mut(|m| m.stop_text_input());
        if self.explorer.selected.is_none() {
            self.explorer.selected = self.file_rows().into_iter().next().map(|r| r.path);
        }
    }

    pub(super) fn reveal_in_explorer(&mut self, path: &Path) {
        self.activity = Activity::Explorer;
        self.sidebar_visible = true;
        self.select_file_row(path.to_owned(), true);
    }

    fn select_file_row(&mut self, path: PathBuf, reveal: bool) {
        if reveal && let Some(root) = self.scope.root(&path) {
            self.explorer.collapsed = false;
            for parent in path.ancestors().skip(1).take_while(|p| p.starts_with(root)) {
                self.expanded.insert(parent.to_path_buf());
            }
            self.explorer.reveal = true;
        }
        self.explorer.selected = Some(path);
    }

    fn collapse_explorer(&mut self) {
        self.expanded.clear();
        if !self.scope.multi() {
            self.expanded.insert(self.workspace.clone());
        }
        self.explorer.scroll = 0.;
        self.explorer.selected = None;
    }

    fn directory_for(&self, path: &Path) -> PathBuf {
        if path.is_dir() {
            path.to_owned()
        } else {
            path.parent().unwrap_or(&self.workspace).to_owned()
        }
    }

    fn open_tree_row(&mut self, ctx: &egui::Context, path: PathBuf, preview: bool, side: bool) {
        self.select_file_row(path.clone(), false);
        if path.is_dir() {
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            self.focus_explorer(ctx);
        } else {
            if side {
                self.open_to_side(path);
            } else {
                self.open_editor(path, preview);
            }
            if preview {
                self.focus_explorer(ctx);
            } else {
                self.explorer.focused = false;
            }
        }
    }

    pub(super) fn new_explorer_entry(&mut self, folder: bool) {
        if self.scope.is_empty() {
            if folder {
                self.open_folder_picker();
            } else {
                self.new_untitled();
            }
            return;
        }
        let dir = self
            .explorer
            .selected
            .as_deref()
            .filter(|p| self.scope.root(p).is_some())
            .map(|p| self.directory_for(p))
            .unwrap_or_else(|| self.workspace.clone());
        self.begin_name_edit(dir, folder, None);
    }

    fn begin_name_edit(&mut self, parent: PathBuf, folder: bool, rename: Option<PathBuf>) {
        self.reveal_in_explorer(&parent);
        self.expanded.insert(parent.clone());
        self.explorer.name_parent = Some(parent);
        self.explorer.first_edit = true;
        self.new_file_name = rename
            .as_deref()
            .and_then(Path::file_name)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(path) = &rename {
            self.explorer.selected = Some(path.clone());
        }
        self.renaming_path = rename;
        self.creating_file = true;
        self.creating_folder = folder;
        self.explorer.focused = true;
        self.editor_focus_request = false;
        self.terminal_focused = false;
    }

    fn end_name_edit(&mut self) {
        self.renaming_path = None;
        self.creating_file = false;
        self.creating_folder = false;
        self.explorer.name_parent = None;
        self.new_file_name.clear();
    }

    fn explorer_indent(&self) -> f32 {
        self.num_setting("workbench.tree.indent", 8.)
            .clamp(4., 40.)
            .round()
    }

    fn tree_icon_shift(&self) -> f32 {
        if self.file_icons.folders() && self.file_icons.arrows() {
            22.
        } else {
            0.
        }
    }

    fn draw_tree_icon(
        &self,
        p: &egui::Painter,
        center: Pos2,
        path: &Path,
        dir: bool,
        expanded: bool,
        root: bool,
    ) {
        let shift = self.tree_icon_shift();
        let pos = if shift > 0. {
            center - Vec2::X * 2.
        } else {
            center
        };
        if !dir {
            self.file_icons.paint(p, pos, path, 18.);
            return;
        }
        if self.file_icons.arrows() {
            let glyph = if expanded {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            p.text(
                center - Vec2::X * shift,
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(14.),
                FG_DIM(),
            );
        }
        if self.file_icons.folders() {
            self.file_icons.folder(p, pos, path, expanded, root);
        }
    }

    fn edit_explorer_name(&mut self, ui: &mut Ui, row: Rect, depth: usize) {
        let shift = self.tree_icon_shift();
        let x = (row.left() + 30. + self.explorer_indent() * depth as f32 + shift)
            .min(row.right() - 65.);
        let input = Rect::from_min_max(Pos2::new(x, row.top()), row.max - Vec2::new(3., 0.));
        let p = ui.painter().clone();
        let icon_pos = input.left_center() - Vec2::new(12., 0.);
        self.draw_tree_icon(
            &p,
            icon_pos,
            Path::new(&self.new_file_name),
            self.creating_folder,
            false,
            false,
        );
        p.rect_filled(input, 2, EDITOR_BG());
        p.rect_stroke(input, 2, Stroke::new(1., ACCENT()), StrokeKind::Inside);
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let cancel = ui.input(|i| {
            i.key_pressed(Key::Escape)
                || (!self.explorer.first_edit
                    && i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| !row.contains(pos)))
        });
        let area = input.shrink2(Vec2::new(4., 1.));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let mut output = egui::TextEdit::singleline(&mut self.new_file_name)
                    .id(ui.scope_id().with("new-entry"))
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .font(font(13.))
                    .text_color(FG())
                    .desired_width(area.width())
                    .show(ui);
                output.response.request_focus();
                if self.explorer.first_edit && self.renaming_path.is_some() {
                    let name = &self.new_file_name;
                    let len = if self.creating_folder {
                        name.chars().count()
                    } else {
                        Path::new(name)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(name)
                            .chars()
                            .count()
                    };
                    let cursor = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(len),
                    );
                    output.state.cursor.set_char_range(Some(cursor));
                    output.state.store(ui.ctx(), output.response.id);
                }
            },
        );
        self.explorer.first_edit = false;
        if cancel {
            self.end_name_edit();
            ui.ctx().memory_mut(|m| m.stop_text_input());
        } else if enter {
            let name = self.new_file_name.clone();
            let result = if let Some(old) = self.renaming_path.clone() {
                self.rename_entry(&old, &name)
            } else {
                let parent = self
                    .explorer
                    .name_parent
                    .as_deref()
                    .unwrap_or(&self.workspace);
                file_ops::create_entry(parent, &name, self.creating_folder)
            };
            match result {
                Ok(path) => {
                    let rename = self.renaming_path.is_some();
                    if !rename {
                        self.file_operation("create", None, &path);
                    }
                    self.end_name_edit();
                    ui.ctx().memory_mut(|m| m.stop_text_input());
                    self.refresh_files();
                    self.select_file_row(path.clone(), true);
                    if path.is_dir() {
                        self.expanded.insert(path);
                    } else if !rename {
                        self.open_file(path);
                        self.explorer.focused = false;
                    }
                }
                Err(e) => self.notify(format!("Could not use that name. {e}")),
            }
        }
    }

    pub(super) fn explorer_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.explorer.delete.is_some()
            || self.explorer_menu.is_some()
            || self.explorer.options.is_some()
        {
            return true;
        }
        if self.activity != Activity::Explorer
            || !self.sidebar_visible
            || self.command_palette
            || self.open_menu.is_some()
        {
            self.explorer.focused = false;
            return false;
        }
        if self.creating_file {
            return true;
        }
        if !self.explorer.focused
            || !ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::Text(_)
                            | egui::Event::Copy
                            | egui::Event::Cut
                            | egui::Event::Paste(_)
                    )
                })
            })
        {
            return false;
        }
        let rows = self.file_rows();
        let current = self
            .explorer
            .selected
            .as_ref()
            .and_then(|p| rows.iter().position(|row| &row.path == p));
        let index = current.unwrap_or(0);
        let count = rows.len();
        let mut next = None;
        let mut action = None;
        let page = self.explorer.page.max(1);
        let path = current
            .map(|n| rows[n].path.clone())
            .unwrap_or_else(|| self.workspace.clone());
        let is_root = !self.scope.mutable_entry(&path);
        let mut handled = false;
        let mut side = false;
        for event in ctx.input(|i| i.events.clone()) {
            match event {
                egui::Event::Copy if !is_root => action = Some("copy"),
                egui::Event::Cut if !is_root => action = Some("cut"),
                egui::Event::Paste(_) => action = Some("paste"),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    match key {
                        Key::C if modifiers.ctrl && modifiers.alt => {
                            action = Some(if modifiers.shift {
                                "copy-rel-path"
                            } else {
                                "copy-path"
                            })
                        }
                        Key::C if modifiers.ctrl && !is_root => action = Some("copy"),
                        Key::X if modifiers.ctrl && !is_root => action = Some("cut"),
                        Key::V if modifiers.ctrl => action = Some("paste"),
                        Key::Enter if current.is_some() => {
                            action = Some("open");
                            side = modifiers.ctrl;
                        }
                        _ if modifiers.ctrl || modifiers.alt || modifiers.command => continue,
                        Key::ArrowDown => next = Some(current.map_or(0, |i| i + 1)),
                        Key::ArrowUp => next = Some(index.saturating_sub(1)),
                        Key::Home => next = Some(0),
                        Key::End => next = Some(count.saturating_sub(1)),
                        Key::PageUp => next = Some(index.saturating_sub(page)),
                        Key::PageDown => next = Some(index + page),
                        Key::ArrowRight if path.is_dir() => {
                            if !self.expanded.insert(path.clone())
                                && (current.is_none()
                                    || rows
                                        .get(index + 1)
                                        .is_some_and(|r| r.depth > rows[index].depth))
                            {
                                next = Some(if current.is_none() { 0 } else { index + 1 });
                            }
                        }
                        Key::ArrowLeft => {
                            if !self.expanded.remove(&path) {
                                next = parent_row(&rows, index);
                            }
                        }
                        Key::Space if !is_root => action = Some("preview"),
                        Key::F2 if !is_root => action = Some("rename"),
                        Key::Delete if !is_root => action = Some("delete"),
                        Key::Escape => {
                            self.explorer.focused = false;
                            self.editor_focus_request = true;
                        }
                        _ => continue,
                    }
                    handled = true;
                }
                egui::Event::Text(text) if !text.trim().is_empty() => {
                    if self
                        .explorer
                        .typed_at
                        .is_none_or(|t| t.elapsed() > Duration::from_millis(800))
                    {
                        self.explorer.typed.clear();
                    }
                    self.explorer.typed.push_str(&text.to_lowercase());
                    self.explorer.typed_at = Some(Instant::now());
                    next = (0..count).map(|n| (index + n) % count).find(|&n| {
                        rows[n]
                            .name
                            .to_lowercase()
                            .starts_with(&self.explorer.typed)
                    });
                    handled = true;
                }
                _ => {}
            }
        }
        if let Some(row) = next.and_then(|i| rows.get(i.min(count.saturating_sub(1)))) {
            self.explorer.selected = Some(row.path.clone());
            self.explorer.reveal = true;
        }
        if let Some(name) = action {
            self.explorer_action(ctx, path, if side { "open-side" } else { name });
            handled = true;
        }
        if handled {
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Key { pressed: true, .. }
                    )
                })
            });
        }
        handled
    }

    fn explorer_action(&mut self, ctx: &egui::Context, path: PathBuf, name: &str) {
        if matches!(name, "delete" | "rename" | "cut") && !self.scope.mutable_entry(&path) {
            return;
        }
        if self.scope.is_empty() && matches!(name, "new-file" | "new-folder" | "paste") {
            return;
        }
        match name {
            "install-vsix" => self.install_package_file(ctx, path),
            "open" | "preview" | "open-side" => {
                self.open_tree_row(ctx, path, name == "preview", name == "open-side")
            }
            "new-file" | "new-folder" => {
                self.begin_name_edit(self.directory_for(&path), name == "new-folder", None)
            }
            "rename" => self.begin_name_edit(
                path.parent().unwrap_or(&self.workspace).to_owned(),
                path.is_dir(),
                Some(path),
            ),
            "delete" => {
                self.explorer.delete = Some(path);
                self.mark_popup_open(ctx);
            }
            "copy" | "cut" => {
                ctx.copy_text(path.to_string_lossy().into_owned());
                self.explorer_clipboard = Some((path, name == "cut"));
            }
            "paste" => self.paste_explorer_clipboard(path),
            "copy-path" => ctx.copy_text(path.to_string_lossy().into_owned()),
            "copy-rel-path" => {
                ctx.copy_text(self.scope.relative(&path).to_string_lossy().into_owned())
            }
            "open-containing" => Self::open_folder_in_os(&self.directory_for(&path)),
            "open-terminal" => {
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.explorer.focused = false;
                self.create_terminal_at(default_terminal_shell(), self.directory_for(&path));
            }
            "compare" => self.explorer.compare = Some(path),
            "diff" => {
                if let Some(left) = self.explorer.compare.take() {
                    self.open_file_diff(left, path, None);
                }
            }
            "open-timeline" => {
                self.open_file(path);
                self.timeline_expanded = true;
                self.refresh_timeline();
            }
            "add-to-chat" => {
                self.open_editor(path, true);
                self.focus_chat();
            }
            "refresh" => self.refresh_files(),
            "collapse" => self.collapse_explorer(),
            _ => {}
        }
    }

    pub(super) fn open_folder_in_os(path: &Path) {
        #[cfg(all(unix, not(target_os = "macos")))]
        let app = "xdg-open";
        #[cfg(target_os = "macos")]
        let app = "open";
        #[cfg(windows)]
        let app = "explorer";
        let _ = crate::quiet_command(app).arg(path).spawn();
    }

    pub(super) fn draw_explorer_menu(&mut self, ui: &mut Ui, root: Rect) {
        let open = self.popup_opening_this_frame(ui.ctx());
        if let Some(pos) = self.explorer.options {
            let compact = self.custom_setting("explorer.compactFolders", true);
            let items = [
                ("New File…", "new-file", "", true),
                ("New Folder…", "new-folder", "", true),
                ("Refresh Explorer", "refresh", "", true),
                ("Collapse Folders in Explorer", "collapse", "", true),
                ("", "sep", "", false),
                (
                    if compact {
                        "✓  Compact Folders"
                    } else {
                        "Compact Folders"
                    },
                    "compact",
                    "",
                    true,
                ),
                (
                    if self.outline_expanded {
                        "✓  Outline"
                    } else {
                        "Outline"
                    },
                    "outline",
                    "",
                    true,
                ),
                (
                    if self.timeline_expanded {
                        "✓  Timeline"
                    } else {
                        "Timeline"
                    },
                    "timeline",
                    "",
                    true,
                ),
            ];
            if let Some(action) =
                controls::context_menu(ui, root, pos, "explorer-actions", &items, open)
            {
                self.explorer.options = None;
                match action {
                    "compact" => {
                        self.custom_settings
                            .insert("explorer.compactFolders".into(), !compact);
                        self.save_user_settings();
                    }
                    "outline" => self.outline_expanded = !self.outline_expanded,
                    "timeline" => {
                        self.timeline_expanded = !self.timeline_expanded;
                        if self.timeline_expanded {
                            self.refresh_timeline();
                        }
                    }
                    "new-file" | "new-folder" => self.new_explorer_entry(action == "new-folder"),
                    _ => self.explorer_action(ui.ctx(), self.workspace.clone(), action),
                }
            }
        }
        let Some((path, pos)) = self.explorer_menu.clone() else {
            return;
        };
        let root_dir = !self.scope.mutable_entry(&path);
        let mut items = if path.is_dir() {
            vec![
                ("New File…", "new-file", "", true),
                ("New Folder…", "new-folder", "", true),
            ]
        } else {
            vec![
                ("Open", "open", "Enter", true),
                ("Open to the Side", "open-side", "Ctrl+Enter", true),
            ]
        };
        items.extend([
            (
                "Reveal in File Manager",
                "open-containing",
                "Ctrl+Alt+R",
                true,
            ),
            ("Open in Integrated Terminal", "open-terminal", "", true),
            ("", "sep", "", false),
        ]);
        if path.is_file() {
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("vsix"))
            {
                items.push(("Install Extension VSIX", "install-vsix", "", true));
            }
            if self.explorer.compare.as_ref().is_some_and(|p| p != &path) {
                items.push(("Compare with Selected", "diff", "", true));
            }
            items.extend([
                ("Select for Compare", "compare", "", true),
                ("Open Timeline", "open-timeline", "", true),
                ("Add File to Chat", "add-to-chat", "", true),
                ("", "sep", "", false),
            ]);
        }
        if !root_dir {
            items.extend([
                ("Cut", "cut", "Ctrl+X", true),
                ("Copy", "copy", "Ctrl+C", true),
            ]);
        }
        items.extend([
            (
                "Paste",
                "paste",
                "Ctrl+V",
                self.explorer_clipboard.is_some(),
            ),
            ("Copy Path", "copy-path", "Ctrl+Alt+C", true),
            (
                "Copy Relative Path",
                "copy-rel-path",
                "Ctrl+Shift+Alt+C",
                true,
            ),
        ]);
        if !root_dir {
            items.extend([
                ("", "sep", "", false),
                ("Rename…", "rename", "F2", true),
                ("Delete", "delete", "Delete", true),
            ]);
        }
        if let Some(action) =
            controls::context_menu(ui, root, pos, "explorer-context", &items, open)
        {
            self.explorer_menu = None;
            self.explorer_action(ui.ctx(), path, action);
        }
    }
    pub(super) fn draw_explorer(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|pos| !rect.contains(pos))
        }) && self.explorer_menu.is_none()
            && self.explorer.options.is_none()
        {
            self.explorer.focused = false;
        }
        let active_path = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.path.clone());
        if self.explorer.active != active_path {
            self.explorer.active = active_path.clone();
            if self.custom_setting("explorer.autoReveal", true) && !self.creating_file {
                if let Some(path) = active_path.filter(|p| self.scope.root(p).is_some()) {
                    self.select_file_row(path, true);
                } else if !self.explorer.focused {
                    self.explorer.selected = None;
                }
            }
        }
        if self.timeline_expanded && self.explorer.timeline_file != self.explorer.active {
            self.explorer.timeline_file = self.explorer.active.clone();
            self.refresh_timeline();
        }
        p.text(
            rect.min + Vec2::new(13., 17.),
            Align2::LEFT_CENTER,
            "Explorer",
            bold(12.),
            FG(),
        );
        let more =
            Rect::from_center_size(rect.right_top() + Vec2::new(-16., 17.), Vec2::splat(22.));
        if Self::draw_icon_button(ui, more, icons::ELLIPSIS, "explorer-more", false) {
            self.explorer.options = Some(more.left_bottom());
            self.mark_popup_open(ui.ctx());
        }
        let header = Rect::from_min_size(
            rect.min + Vec2::new(5., 33.),
            Vec2::new(rect.width() - 11., 28.),
        );
        let separate_header = self.scope.multi() || self.scope.is_empty();
        let expanded = if separate_header {
            !self.explorer.collapsed
        } else {
            self.expanded.contains(&self.workspace)
        };
        let tools = (ui.rect_contains_pointer(rect) || self.explorer.focused || self.creating_file)
            && expanded
            && !self.scope.is_empty();
        let tool_count = if !tools {
            0
        } else if rect.width() < 212. {
            2
        } else {
            4
        };
        let button = Rect::from_min_max(
            header.min,
            header.max - Vec2::new(tool_count as f32 * 24., 0.),
        );
        let root = Self::hover_response(ui, button, "explorer-workspace");
        Self::paint_hover(ui, &root, button, 3, 0x0a);
        let chevron = if expanded {
            icons::CHEVRON_DOWN
        } else {
            icons::CHEVRON_RIGHT
        };
        p.text(
            header.left_center() + Vec2::new(14., 1.),
            Align2::CENTER_CENTER,
            chevron.to_string(),
            font(14.),
            FG(),
        );
        let name_rect = Rect::from_min_max(
            button.min + Vec2::new(24., 0.),
            button.max - Vec2::new(3., 0.),
        );
        let name = if self.scope.is_empty() && !self.scope.multi() {
            "No Folder Opened"
        } else {
            &self.workspace_name
        };
        if label(&p, name_rect, name, bold(12.), FG()) {
            root.clone().on_hover_text(name);
        }
        if root.clicked() {
            if expanded {
                self.end_name_edit();
            }
            if separate_header {
                self.explorer.collapsed = expanded;
            } else if expanded {
                self.expanded.remove(&self.workspace);
            } else {
                self.expanded.insert(self.workspace.clone());
            }
            self.explorer.selected = None;
            self.focus_explorer(ui.ctx());
        }
        if root.secondary_clicked() && !self.scope.is_empty() {
            self.explorer_menu = Some((
                self.workspace.clone(),
                root.interact_pointer_pos().unwrap_or(header.center()),
            ));
            self.mark_popup_open(ui.ctx());
        }
        let tools = [
            (icons::NEW_FILE, "New File…"),
            (icons::NEW_FOLDER, "New Folder…"),
            (icons::REFRESH, "Refresh Explorer"),
            (icons::COLLAPSE_ALL, "Collapse Folders in Explorer"),
        ];
        for (i, (icon, tip)) in tools.into_iter().take(tool_count).enumerate() {
            let r = Rect::from_center_size(
                header.right_center() - Vec2::new(14. + (tool_count - i - 1) as f32 * 24., 0.),
                Vec2::splat(22.),
            );
            let response = ui
                .interact(r, ui.scope_id().with(("explorer-tool", i)), Sense::click())
                .on_hover_text(tip);
            Self::paint_hover(ui, &response, r, 4, 0x18);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(16.),
                if response.hovered() { FG() } else { FG_DIM() },
            );
            if response.clicked() {
                match i {
                    0 | 1 => self.new_explorer_entry(i == 1),
                    2 => self.refresh_files(),
                    _ => self.collapse_explorer(),
                }
            }
        }
        let spare = (rect.height() - 61. - 2. * 28. - 45.).max(0.);
        let outline_extra = if self.outline_expanded {
            spare.min(132.)
        } else {
            0.
        };
        let timeline_extra = if self.timeline_expanded {
            (spare - outline_extra).min(115.)
        } else {
            0.
        };
        let timeline = Rect::from_min_max(
            rect.left_bottom() - Vec2::new(0., 29. + timeline_extra),
            rect.max - Vec2::Y,
        );
        let outline = Rect::from_min_max(
            timeline.left_top() - Vec2::new(0., 28. + outline_extra),
            timeline.right_top(),
        );
        let port = Rect::from_min_max(
            Pos2::new(rect.left() + 1., header.bottom()),
            outline.right_top() - Vec2::X,
        );
        if port.is_positive() && expanded {
            ui.scope_builder(
                UiBuilder::new().id_salt("explorer-tree").max_rect(port),
                |ui| {
                    ui.set_clip_rect(port.intersect(ui.clip_rect()));
                    if self.scope.is_empty() {
                        self.draw_empty_explorer(ui, port);
                    } else {
                        self.draw_file_rows(ui, port);
                    }
                },
            );
        }
        self.draw_explorer_details(ui, rect, outline, timeline);
    }

    fn draw_empty_explorer(&mut self, ui: &mut Ui, port: Rect) {
        if self.explorer.focused {
            ui.painter().rect_stroke(
                port,
                0,
                Stroke::new(1., controls::focus_border()),
                StrokeKind::Inside,
            );
        }
        let padding = 20_f32.min((port.width() - 60.).max(0.) / 2.);
        let left = port.left() + padding;
        let width = (port.width() - 2. * padding - 1.).max(1.);
        let mut y = port.top() + 12.;
        let button = |ui: &mut Ui, y: f32, text: &str, salt: &str| {
            let bounds = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, 26.));
            Self::text_button(ui, bounds, text, salt, true)
        };
        y = prompt(
            ui,
            left,
            y,
            width,
            "You have not yet opened a folder.",
            "",
            "",
        )
        .0 + 14.;
        if button(ui, y, "Open Folder", "open-empty-folder") {
            self.open_folder_picker();
        }
        y += 38.;
        if self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(|t| t.path.is_some() || t.editable())
        {
            if prompt(
                ui,
                left,
                y,
                width,
                "Opening a folder will close all currently open editors. To keep them open,",
                "add a folder",
                " instead.",
            )
            .1
            {
                self.add_folder_to_workspace();
            }
        } else {
            y = prompt(
                ui,
                left,
                y,
                width,
                "You can clone a repository locally.",
                "",
                "",
            )
            .0 + 14.;
            if button(ui, y, "Clone Repository", "clone-empty-folder") {
                self.show_clone();
            }
            if prompt(
                ui,
                left,
                y + 38.,
                width,
                "To learn more about how to use Git and source control in VS Code",
                "read our docs",
                ".",
            )
            .1
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(
                    "https://code.visualstudio.com/docs/sourcecontrol/overview",
                ));
            }
        }
    }

    fn draw_file_rows(&mut self, ui: &mut Ui, port: Rect) {
        let p = ui.painter().clone();
        let empty = ui.interact(port, ui.scope_id().with("empty"), Sense::click());
        if empty.secondary_clicked() {
            self.explorer_menu = Some((
                self.workspace.clone(),
                empty.interact_pointer_pos().unwrap_or(port.center()),
            ));
            self.mark_popup_open(ui.ctx());
        } else if empty.clicked() {
            self.focus_explorer(ui.ctx());
            self.explorer.selected = None;
        }
        let mut rows = self.file_rows();
        let mut edit_index = None;
        if self.creating_file {
            let parent = self
                .explorer
                .name_parent
                .as_ref()
                .unwrap_or(&self.workspace);
            let parent_index = rows.iter().position(|r| r.path == *parent);
            let depth = parent_index.map_or(0, |i| rows[i].depth + 1);
            if let Some(path) = &self.renaming_path {
                edit_index = rows.iter().position(|r| r.path == *path);
            } else {
                let index = parent_index.map_or(0, |i| i + 1);
                rows.insert(
                    index,
                    Row {
                        path: parent.clone(),
                        name: String::new(),
                        is_dir: self.creating_folder,
                        depth,
                    },
                );
                edit_index = Some(index);
            }
        }
        let visible = port.height();
        let content = rows.len() as f32 * ROW;
        let max = (content - visible).max(0.);
        self.explorer.page = (visible / ROW).floor() as usize;
        if self.explorer.reveal || self.explorer.first_edit {
            let selected = self
                .explorer
                .selected
                .as_ref()
                .and_then(|path| rows.iter().position(|r| r.path == *path));
            if let Some(index) = edit_index.or(selected) {
                self.explorer.scroll = scroll_to_item(self.explorer.scroll, index, visible);
            }
            self.explorer.reveal = false;
        }
        if ui.rect_contains_pointer(port)
            && self.explorer_menu.is_none()
            && self.explorer.options.is_none()
        {
            self.explorer.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.explorer.scroll = self.explorer.scroll.clamp(0., max);
        let start = (self.explorer.scroll / ROW) as usize;
        let indent_size = self.explorer_indent();
        let guides = self.str_setting("workbench.tree.renderIndentGuides", "onHover");
        let guides_enabled =
            guides != "none" && self.custom_setting("workbench.tree.renderIndentGuides", true);
        let paint_guides = guides_enabled && (guides == "always" || ui.rect_contains_pointer(port));
        // VS Code keeps the selected branch's guide visible even when the
        // pointer is in the editor and the other guides are set to onHover.
        let active_guide = self
            .explorer
            .selected
            .as_ref()
            .filter(|_| guides_enabled)
            .and_then(|path| rows.iter().position(|r| r.path == *path))
            .and_then(|i| {
                if rows[i].is_dir && self.expanded.contains(&rows[i].path) {
                    Some(i)
                } else {
                    parent_row(&rows, i)
                }
            })
            .map(|i| {
                let depth = rows[i].depth;
                let end = (i + 1..rows.len())
                    .find(|j| rows[*j].depth <= depth)
                    .unwrap_or(rows.len());
                (i + 1..end, depth)
            });
        let show_git = self.custom_setting("git.decorations.enabled", true);
        let mut click = None;
        let offset = port.top() - self.explorer.scroll.round();
        for (i, row) in rows
            .iter()
            .enumerate()
            .skip(start)
            .take(self.explorer.page + 2)
        {
            let top = offset + i as f32 * ROW;
            let bounds = Rect::from_min_size(
                Pos2::new(port.left() + 4., top),
                Vec2::new(port.width() - 9., ROW),
            );
            if !bounds.intersects(port) {
                continue;
            }
            if edit_index == Some(i) {
                self.edit_explorer_name(ui, bounds, row.depth);
                continue;
            }
            let selected = self.explorer.selected.as_ref() == Some(&row.path);
            let response = ui.interact(
                bounds,
                ui.scope_id().with(&row.path),
                if row.is_dir {
                    Sense::click()
                } else {
                    Sense::click_and_drag()
                },
            );
            if !row.is_dir && (response.dragged() || response.drag_stopped()) {
                self.grid.drag.source = Some(groups::Source::Files(vec![row.path.clone()]));
            }
            if selected {
                let active = self.explorer.focused;
                let fill = if BG() == THEME_2026_DARK.bg {
                    if active {
                        Color32::from_rgb(54, 55, 56)
                    } else {
                        Color32::from_rgb(44, 45, 46)
                    }
                } else {
                    ACTIVE()
                };
                p.rect_filled(
                    bounds,
                    4,
                    themed(
                        if active {
                            "list.activeSelectionBackground"
                        } else {
                            "list.inactiveSelectionBackground"
                        },
                        fill,
                    ),
                );
                if active {
                    p.rect_stroke(
                        bounds,
                        4,
                        Stroke::new(1., controls::focus_border()),
                        StrokeKind::Inside,
                    );
                }
            } else if response.hovered() {
                p.rect_filled(bounds, 4, HOVER());
            }
            let indent = |level: usize| bounds.left() + 18. + level as f32 * indent_size;
            let x = indent(row.depth);
            if paint_guides || active_guide.is_some() {
                for level in 0..row.depth {
                    let active = active_guide
                        .as_ref()
                        .is_some_and(|(range, depth)| level == *depth && range.contains(&i));
                    if active || paint_guides {
                        let color = if active {
                            themed("tree.indentGuidesStroke", Color32::from_gray(88))
                        } else {
                            themed(
                                "tree.inactiveIndentGuidesStroke",
                                Color32::from_white_alpha(26),
                            )
                        };
                        vline(&p, bounds, indent(level) - 1.5, color);
                    }
                }
            }
            let mut fg = if selected { FG_BRIGHT() } else { FG() };
            let mut right = bounds.right() - 6.;
            let x = x + self.tree_icon_shift();
            let center = Pos2::new(x, bounds.center().y);
            self.draw_tree_icon(
                &p,
                center,
                &row.path,
                row.is_dir,
                self.expanded.contains(&row.path),
                self.scope.multi() && row.depth == 0,
            );
            if !row.is_dir {
                if show_git {
                    if let Some((glyph, color)) = self.scm.decoration(&row.path) {
                        p.text(
                            bounds.right_center() - Vec2::new(10., 1.),
                            Align2::RIGHT_CENTER,
                            glyph.to_string(),
                            bold(10.),
                            color,
                        );
                        right -= 19.;
                        if !selected {
                            fg = color;
                        }
                    }
                }
                let worst = [
                    &self.lsp_diagnostics,
                    &self.extension_diagnostics,
                    &self.task_diagnostics,
                ]
                .into_iter()
                .filter_map(|source| source.get(&row.path))
                .flatten()
                .map(|item| item.5)
                .min();
                if !selected {
                    if worst == Some(1) {
                        fg = ERROR();
                    } else if worst == Some(2) {
                        fg = WARNING();
                    }
                }
            }
            if self
                .explorer_clipboard
                .as_ref()
                .is_some_and(|(path, cut)| *cut && path == &row.path)
            {
                fg = FG_DISABLED();
            }
            let name = Rect::from_min_max(
                Pos2::new(x + 12., bounds.top() - 2.),
                Pos2::new(right, bounds.bottom() - 2.),
            );
            if label(&p, name, &row.name, font(13.), fg) {
                response.clone().on_hover_text(&row.name);
            }
            if response.clicked() || response.double_clicked() {
                click = Some((
                    row.path.clone(),
                    !response.double_clicked(),
                    ui.input(|i| i.modifiers.alt),
                ));
            }
            if response.secondary_clicked() {
                self.focus_explorer(ui.ctx());
                self.explorer.selected = Some(row.path.clone());
                self.explorer_menu = Some((
                    row.path.clone(),
                    response.interact_pointer_pos().unwrap_or(bounds.center()),
                ));
                self.mark_popup_open(ui.ctx());
            }
        }
        let mut y = offset + content;
        if self.workspace_trusted {
            self.draw_extension_tree_views(ui, port, &p, &mut y);
        }
        scrollbar(
            ui,
            ui.scope_id().with("scroll"),
            port,
            content,
            &mut self.explorer.scroll,
        );
        if let Some((path, preview, side)) = click {
            self.open_tree_row(ui.ctx(), path, preview, side);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_navigation_keeps_the_whole_row_visible() {
        assert_eq!(scroll_to_item(0., 2, 88.), 0.);
        assert_eq!(scroll_to_item(0., 8, 88.), 110.);
        assert_eq!(scroll_to_item(110., 0, 88.), 0.);
        assert_eq!(scroll_to_item(47., 2, 88.), 44.);
    }
    #[test]
    fn left_arrow_uses_tree_depth_in_compact_folders() {
        let rows = [0, 1, 2, 2, 1, 0].map(|depth| Row {
            path: PathBuf::new(),
            name: String::new(),
            is_dir: true,
            depth,
        });
        assert_eq!(parent_row(&rows, 3), Some(1));
        assert_eq!(parent_row(&rows, 4), Some(0));
        assert_eq!(parent_row(&rows, 5), None);
    }
}
