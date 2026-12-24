//! Editor menus run against stable view ids. A split, tab move or close must
//! never redirect an action to a different file at the same index.
use super::*;
use controls::{MenuItem, context_menu, label, scrollbar};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Tab,
    Group,
    Diff,
    Opened,
    Split,
    Reopen,
}

#[derive(Clone, Copy)]
pub(super) struct TabMenu {
    view: u64,
    at: Pos2,
    kind: Kind,
}

const LINE: MenuItem<'static> = ("", "sep", "", false);

impl VSCodeClone {
    pub(super) fn reopen_menu(&mut self, ctx: &egui::Context, root: Rect) {
        self.open_tab_menu(
            ctx,
            self.active_tab,
            Pos2::new(root.center().x - 120., root.top() + 54.),
            false,
        );
        if let Some(menu) = &mut self.tab_menu {
            menu.kind = Kind::Reopen;
        }
    }

    pub(super) fn open_tab_menu(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        at: Pos2,
        actions: bool,
    ) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        self.focused_editor_group = self.grid.loaded;
        self.tab_menu = Some(TabMenu {
            view: tab.view_id,
            at,
            kind: if actions { Kind::Group } else { Kind::Tab },
        });
        self.mark_popup_open(ctx);
    }

    pub(super) fn draw_tab_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some(mut menu) = self.tab_menu else {
            return;
        };
        let Some(index) = self.tabs.iter().position(|t| t.view_id == menu.view) else {
            self.tab_menu = None;
            return;
        };
        let tab = &self.tabs[index];
        let path = tab.path.clone();
        let file = path.is_some();
        let markdown = Self::syntax_extension_for(tab) == "md";
        let pinned = tab.pinned;
        let saved = self.tabs.iter().any(|t| !t.dirty() && !t.pinned);
        let group = self.grid.loaded;
        let open_labels: Vec<_> = if menu.kind == Kind::Opened {
            self.tabs
                .iter()
                .enumerate()
                .map(|(i, t)| (t.title.clone(), i.to_string()))
                .collect()
        } else {
            vec![]
        };
        let mut pos = menu.at;
        let (salt, entries): (&str, Vec<MenuItem<'_>>) = match menu.kind {
            Kind::Tab => {
                let mut list = vec![
                    ("Close", "close", "Ctrl+W", true),
                    (
                        "Close Others",
                        "others",
                        "",
                        self.tabs
                            .iter()
                            .enumerate()
                            .any(|(i, t)| i != index && !t.pinned),
                    ),
                    (
                        "Close to the Right",
                        "right",
                        "",
                        self.tabs[index + 1..].iter().any(|t| !t.pinned),
                    ),
                    ("Close Saved", "saved", "Ctrl+K U", saved),
                    (
                        "Close All",
                        "all",
                        "Ctrl+K W",
                        self.tabs.iter().any(|t| !t.pinned),
                    ),
                    LINE,
                ];
                if file {
                    list.extend([
                        ("Copy Path", "copy", "Ctrl+Alt+C", true),
                        ("Copy Relative Path", "relative", "Ctrl+Shift+Alt+C", true),
                        ("Copy Breadcrumbs Path", "breadcrumbs", "", true),
                        LINE,
                    ]);
                    if markdown {
                        list.push(("Open Preview", "preview", "", true));
                    }
                    list.extend([("Reopen Editor With...", "reopen", ">", true), LINE]);
                }
                if tab.editable() {
                    list.extend([("Add File to Chat", "chat", "", true), LINE]);
                }
                if file {
                    list.extend([
                        ("Open Containing Folder", "folder", "Ctrl+Alt+R", true),
                        ("Reveal in Explorer View", "reveal", "", true),
                        LINE,
                    ]);
                }
                if tab.replaceable() {
                    list.push(("Keep Open", "keep", "Ctrl+K Enter", true));
                }
                list.extend([
                    (
                        if pinned { "Unpin" } else { "Pin" },
                        "pin",
                        "Ctrl+K Shift+Enter",
                        true,
                    ),
                    LINE,
                    ("Split Right", "split-right", "Ctrl+\\", true),
                    ("Split & Move", "split", ">", true),
                ]);
                if file {
                    list.extend([LINE, ("Find File References", "references", "", true)]);
                }
                ("tab-context", list)
            }
            Kind::Group => {
                pos.x -= 313.;
                let preview = self.custom_setting("workbench.editor.enablePreview", true);
                let mut actions = Vec::new();
                if tab.comparison() {
                    actions.extend([
                        ("Diff View", "diff-view", ">", true),
                        (
                            "Open File",
                            "diff-open",
                            "",
                            path.as_ref().is_some_and(|p| p.is_file()),
                        ),
                        LINE,
                        ("Open Accessible Diff Viewer", "diff-review", "F7", true),
                        LINE,
                    ]);
                }
                actions.extend([
                    ("Show Opened Editors", "list", "", true),
                    LINE,
                    (
                        "Close All",
                        "all",
                        "Ctrl+K W",
                        self.tabs.iter().any(|t| !t.pinned),
                    ),
                    ("Close Saved", "saved", "Ctrl+K U", saved),
                    LINE,
                    (
                        if preview {
                            "✓ Enable Preview Editors"
                        } else {
                            "Enable Preview Editors"
                        },
                        "toggle-preview",
                        "",
                        true,
                    ),
                    LINE,
                    (
                        if self.grid.locked(group) {
                            "✓ Lock Group"
                        } else {
                            "Lock Group"
                        },
                        "lock",
                        "",
                        true,
                    ),
                    LINE,
                    ("Configure Editors", "configure", "", true),
                ]);
                if !tab.comparison() {
                    actions.extend([LINE, ("Reopen Editor With", "reopen", ">", file)]);
                }
                ("group-actions", actions)
            }
            Kind::Diff => {
                pos.x -= 275.;
                (
                    "diff-view",
                    vec![
                        ("Inline", "diff-inline", "", true),
                        ("Side by Side", "diff-side", "", true),
                        ("Automatic", "diff-auto", "", true),
                    ],
                )
            }
            Kind::Opened => {
                pos.x -= 245.;
                (
                    "group-list",
                    open_labels
                        .iter()
                        .enumerate()
                        .map(|(i, (name, id))| {
                            (
                                name.as_str(),
                                id.as_str(),
                                if i == self.active_tab { "active" } else { "" },
                                true,
                            )
                        })
                        .collect(),
                )
            }
            Kind::Split => (
                "split-options",
                vec![
                    ("Split Up", "split-editor-up", "Ctrl+K Ctrl+\\", true),
                    ("Split Down", "split-editor-down", "", true),
                    ("Split Left", "split-editor-left", "", true),
                    ("Split Right", "split-editor-right", "", true),
                    LINE,
                    (
                        if tab.pair.is_some() {
                            "Join in Group"
                        } else {
                            "Split in Group"
                        },
                        "pair-toggle",
                        "Ctrl+K Ctrl+Shift+\\",
                        tab.editable() && !tab.comparison(),
                    ),
                    LINE,
                    (
                        "Move into Group to the Side",
                        "move",
                        "",
                        self.tabs.len() > 1 || self.grid.split(),
                    ),
                    ("Copy into Group to the Side", "copy-side", "", true),
                    LINE,
                    (
                        "Move into First Group",
                        "move-editor-first",
                        "Shift+Alt+1",
                        self.grid.loaded > 0,
                    ),
                    (
                        "Move into Last Group",
                        "move-editor-last",
                        "",
                        self.grid.loaded + 1 < self.grid.len(),
                    ),
                    (
                        "Move into Next Group",
                        "move-editor-next",
                        "",
                        self.tabs.len() > 1 || self.grid.split(),
                    ),
                    (
                        "Move into Previous Group",
                        "move-editor-previous",
                        "",
                        self.grid.loaded > 0,
                    ),
                ],
            ),
            Kind::Reopen => {
                let mut items = vec![("Text Editor", "text", "", tab.editable())];
                if markdown {
                    items.push(("Markdown Preview", "preview", "", true));
                }
                items.extend([
                    LINE,
                    (
                        "Select Language Mode...",
                        "language",
                        "Ctrl+K M",
                        tab.editable(),
                    ),
                ]);
                ("reopen-editor", items)
            }
        };
        let Some(action) = context_menu(
            ui,
            root,
            pos + Vec2::Y * 2.,
            salt,
            &entries,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        self.tab_menu = None;
        match action {
            "close" => self.close_tab(index),
            "others" => {
                self.select_tab(index);
                self.close_other_tabs();
            }
            "right" => {
                self.select_tab(index);
                self.close_tabs_to_right();
            }
            "saved" | "all" => {
                self.close_queue = self
                    .tabs
                    .iter()
                    .filter(|t| !t.pinned && (action == "all" || !t.dirty()))
                    .map(|t| t.view_id)
                    .collect();
                self.continue_closing();
            }
            "list" | "split" | "reopen" | "diff-view" => {
                menu.kind = match action {
                    "list" => Kind::Opened,
                    "diff-view" => Kind::Diff,
                    "split" => Kind::Split,
                    _ => Kind::Reopen,
                };
                self.tab_menu = Some(menu);
                self.mark_popup_open(ui.ctx());
            }
            id if id.starts_with("diff-") => self.diff_action(id),
            "keep" => self.tabs[index].preview = false,
            "pin" => self.pin_tab(index),
            "folder" => {
                if let Some(dir) = path.as_deref().and_then(Path::parent) {
                    Self::open_folder_in_os(dir);
                }
            }
            "reveal" => {
                if let Some(path) = path {
                    self.select_tab(index);
                    self.reveal_in_explorer(&path);
                    self.focus_explorer(ui.ctx());
                }
            }
            "copy" | "relative" | "breadcrumbs" => {
                if let Some(path) = path {
                    let relative = self.scope.relative(&path);
                    let text = match action {
                        "copy" => path.display().to_string(),
                        "breadcrumbs" => relative
                            .iter()
                            .map(|p| p.to_string_lossy())
                            .collect::<Vec<_>>()
                            .join(" > "),
                        _ => relative.display().to_string(),
                    };
                    ui.ctx().copy_text(text);
                }
            }
            "toggle-preview" => {
                let preview = !self.custom_setting("workbench.editor.enablePreview", true);
                self.custom_settings
                    .insert("workbench.editor.enablePreview".into(), preview);
                if !preview {
                    for t in self.tabs.iter_mut().chain(self.grid.other_tabs_mut()) {
                        t.preview = false;
                    }
                }
                self.save_user_settings();
            }
            "lock" => self.grid.toggle_lock(group),
            "configure" => {
                self.open_settings();
                self.settings.query = "workbench.editor".into();
            }
            "split-right" | "move" | "copy-side" => {
                self.select_tab(index);
                let down = self.side_direction() == groups::Direction::Down;
                let id = match action {
                    "move" => {
                        if down {
                            "move-editor-down"
                        } else {
                            "move-editor-right"
                        }
                    }
                    "copy-side" => {
                        if down {
                            "copy-editor-down"
                        } else {
                            "copy-editor-right"
                        }
                    }
                    _ => "split-editor-right",
                };
                self.run_group_action(id);
            }
            id if groups::COMMANDS.iter().any(|g| g.2 == id) => {
                self.select_tab(index);
                self.run_group_action(id);
            }
            "text" => {
                self.tabs[index].markdown_mode = tabs::MarkdownMode::Source;
                self.select_tab(index);
            }
            "language" => {
                self.select_tab(index);
                self.show_document_picker(picker::DocumentPicker::Language);
                self.mark_popup_open(ui.ctx());
            }
            "chat" => self.attach_chat_tab(index),
            "preview" => {
                self.select_tab(index);
                self.toggle_markdown_preview(false);
            }
            "references" => {
                self.show_search(false);
                self.search.query.text = self.tabs[index].title.clone();
                self.search.query.regex = false;
                self.search.query.whole = false;
            }
            _ => {
                if let Ok(i) = action.parse::<usize>() {
                    self.select_tab(i);
                }
            }
        }
    }

    pub(super) fn draw_editor_context_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some(pos) = self.editor_context_menu else {
            return;
        };
        let Some(tab) = self.tabs.get(self.active_tab) else {
            self.editor_context_menu = None;
            return;
        };
        if tab.markdown_mode != tabs::MarkdownMode::Source {
            self.markdown_menu(ui, root, pos);
            return;
        }
        if tab.image.is_some() {
            self.image_menu(ui, root, pos);
            return;
        }
        let editable = tab.editable();
        let mut items = vec![("Go to Definition", "definition", "F12", true)];
        let symbols = matches!(
            Self::syntax_extension_for(tab).as_str(),
            "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "cpp" | "c" | "java"
        );
        if symbols {
            items.extend([
                ("Go to Type Definition", "type", "", true),
                ("Go to Implementations", "impl", "Ctrl+F12", true),
            ]);
        }
        items.extend([
            ("Go to References", "references", "Shift+F12", true),
            (
                "Peek Definition",
                "peek",
                if cfg!(target_os = "linux") {
                    "Ctrl+Shift+F10"
                } else {
                    "Alt+F12"
                },
                true,
            ),
            LINE,
            (
                "Find All References",
                "all-references",
                "Shift+Alt+F12",
                true,
            ),
        ]);
        if symbols {
            items.push(("Show Call Hierarchy", "call", "Shift+Alt+H", true));
        }
        items.extend([
            LINE,
            ("Add File to Chat", "chat", "", editable),
            ("Open Inline Chat", "inline", "Ctrl+I", editable),
            ("Explain", "explain", "", editable),
            ("Fix", "fix", "", editable),
            ("Code Review", "review", "", editable),
            LINE,
            ("Rename Symbol", "rename", "F2", editable),
            ("Change All Occurrences", "occurrences", "Ctrl+F2", editable),
        ]);
        if symbols || Self::syntax_extension_for(tab) == "json" {
            items.push(("Format Document", "format", "Ctrl+Shift+I", editable));
        }
        items.extend([
            ("Refactor...", "refactor", "Ctrl+Shift+R", editable),
            ("Source Action...", "source", "", editable),
            LINE,
            ("Cut", "cut", "Ctrl+X", editable),
            ("Copy", "copy", "Ctrl+C", true),
            ("Paste", "paste", "Ctrl+V", editable),
            LINE,
            ("Command Palette...", "commands", "Ctrl+Shift+P", true),
        ]);
        let Some(action) = context_menu(
            ui,
            root,
            pos + Vec2::Y * 2.,
            "editor-context",
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        self.editor_context_menu = None;
        self.editor_focus_request = true;
        match action {
            "definition" => self.go_to_definition(),
            "type" => self.go_to_type_definition(),
            "impl" => self.go_to_implementation(),
            "references" => self.find_references(),
            "all-references" => self.find_all_references(),
            "call" => self.open_hierarchy("call"),
            "peek" => self.peek_definition_at_cursor(),
            "rename" => self.open_symbol_rename(),
            "format" => self.format_active_document(),
            "commands" => self.show_picker(">"),
            "occurrences" => self.pick_occurrence(multicursor::Pick::All),
            "refactor" | "source" => self.request_code_actions(),
            "cut" => self.copy_editor_text(ui.ctx(), true),
            "copy" => self.copy_editor_text(ui.ctx(), false),
            "paste" => self.editor_paste(),
            "inline" => {
                self.inline_chat_open = true;
                self.inline_chat_input.clear();
            }
            "chat" => self.attach_chat_tab(self.active_tab),
            "explain" | "fix" | "review" => {
                let prompt = match action {
                    "explain" => "Explain this code.",
                    "fix" => "Find and correct problems in this code.",
                    _ => "Review this code for bugs and suggest improvements.",
                };
                let selection = self.selected_editor_text().unwrap_or_default();
                self.chat_input = if selection.is_empty() {
                    prompt.into()
                } else {
                    format!("{prompt}\n\n{selection}")
                };
                self.attach_chat_tab(self.active_tab);
            }
            _ => {}
        }
    }
}
pub(super) struct BreadcrumbMenu {
    pos: Pos2,
    parent: PathBuf,
    entries: Vec<(PathBuf, String, bool)>,
    selection: usize,
    scroll: f32,
    reveal: bool,
    filter: String,
}

impl BreadcrumbMenu {
    fn read(pos: Pos2, parent: &Path, selected: Option<&Path>) -> Self {
        let mut entries: Vec<_> = fs::read_dir(parent)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.file_name() != ".git")
            .map(|item| {
                (
                    item.path(),
                    item.file_name().to_string_lossy().into_owned(),
                    item.path().is_dir(),
                )
            })
            .collect();
        entries.sort_by_cached_key(|(_, name, dir)| (!*dir, name.to_lowercase()));
        let selection = entries
            .iter()
            .position(|(path, _, _)| Some(path.as_path()) == selected)
            .unwrap_or(0);
        Self {
            pos,
            parent: parent.to_path_buf(),
            entries,
            selection,
            scroll: 0.,
            reveal: true,
            filter: String::new(),
        }
    }
}

impl VSCodeClone {
    pub(super) fn open_breadcrumb_menu(&mut self, ctx: &egui::Context, pos: Pos2, path: &Path) {
        self.breadcrumb_file_menu = Some(BreadcrumbMenu::read(
            pos,
            path.parent().unwrap_or(&self.workspace),
            Some(path),
        ));
        self.mark_popup_open(ctx);
    }

    pub(super) fn draw_breadcrumb_file_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some(mut menu) = self.breadcrumb_file_menu.take() else {
            return;
        };
        let id = ui.scope_id().with("breadcrumb-tree");
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.editor_focus_request = true;
            return;
        }
        if !self.popup_opening_this_frame(ui.ctx()) {
            ui.input(|i| {
                for event in &i.events {
                    if let egui::Event::Text(text) = event {
                        menu.filter.push_str(text);
                        menu.selection = 0;
                        menu.reveal = true;
                    }
                }
                if i.key_pressed(Key::Backspace) && !menu.filter.is_empty() {
                    menu.filter.pop();
                    menu.selection = 0;
                    menu.reveal = true;
                }
            });
        }
        let listed: Vec<_> = menu
            .entries
            .iter()
            .filter(|(_, name, _)| {
                menu.filter.is_empty() || fuzzy_score(&menu.filter, name).is_some()
            })
            .collect();
        let w = (root.width() - 18.).clamp(90., 340.);
        let extra = if menu.filter.is_empty() { 0. } else { 26. };
        let total = (listed.len().max(1) as f32) * 22.;
        let h = (total + 4. + extra).min((root.height() - 18.).clamp(44., 400.));
        let left = (menu.pos.x - 12.)
            .max(root.left() + 6.)
            .min(root.right() - w - 6.);
        let y = (menu.pos.y + 8.)
            .min(root.bottom() - h - 6.)
            .max(root.top() + 6.);
        let rect = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, h));
        let port = Rect::from_min_max(
            rect.min + Vec2::new(1., 2. + extra),
            rect.max - Vec2::new(1., 2.),
        );
        if !self.popup_opening_this_frame(ui.ctx())
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
            })
        {
            return;
        }
        let p = ui.painter().clone();
        ui.interact(root, id.with("backdrop"), Sense::click());
        controls::popup(&p, rect);
        if !menu.filter.is_empty() {
            label(
                &p,
                Rect::from_min_size(rect.min + Vec2::X * 8., Vec2::new(w - 16., 26.)),
                &menu.filter,
                font(13.),
                FG(),
            );
        }
        let page = (port.height() / 22.).floor().max(1.) as usize;
        let last = listed.len().saturating_sub(1);
        let ctx = ui.ctx().clone();
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let old = menu.selection;
        menu.selection = if key(Key::Home) {
            0
        } else if key(Key::End) {
            last
        } else if key(Key::PageDown) {
            old + page
        } else if key(Key::PageUp) {
            old.saturating_sub(page)
        } else if key(Key::ArrowDown) {
            old + 1
        } else if key(Key::ArrowUp) {
            old.saturating_sub(1)
        } else {
            old
        };
        menu.selection = menu.selection.min(last);
        if menu.reveal || old != menu.selection {
            let top = menu.selection as f32 * 22.;
            menu.scroll = menu.scroll.max(top + 22. - port.height()).min(top);
            menu.reveal = false;
        }
        if ui.rect_contains_pointer(port) {
            menu.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        menu.scroll = menu.scroll.clamp(0., (total - port.height()).max(0.));
        let p = p.with_clip_rect(port);
        let mut open = key(Key::Enter) || key(Key::ArrowRight);
        if listed.is_empty() {
            p.text(
                port.left_center() + Vec2::X * 10.,
                Align2::LEFT_CENTER,
                "No matching files",
                font(13.),
                FG_DIM(),
            );
        }
        let start = (menu.scroll / 22.).floor() as usize;
        for (i, (_, name, dir)) in listed.iter().enumerate().skip(start).take(page + 2) {
            let row = Rect::from_min_size(
                port.min + Vec2::Y * (i as f32 * 22. - menu.scroll).round(),
                Vec2::new(port.width(), 22.),
            );
            if !row.intersects(port) {
                continue;
            }
            let hit = ui.interact(row.intersect(port), id.with(i), Sense::click());
            if hit.clicked() {
                menu.selection = i;
                open = true;
            }
            if menu.selection == i {
                p.rect_filled(row, 3, ACTIVE());
                p.rect_stroke(
                    row,
                    3,
                    Stroke::new(1., controls::focus_border()),
                    StrokeKind::Inside,
                );
            } else if hit.hovered() {
                p.rect_filled(row, 3, HOVER());
            }
            let pos = row.left_center() + Vec2::X * 15.;
            let path = menu.parent.join(name);
            if *dir {
                if !self.file_icons.folder(&p, pos, &path, false, false) {
                    p.text(
                        pos,
                        Align2::CENTER_CENTER,
                        icons::CHEVRON_RIGHT.to_string(),
                        font(13.),
                        FG_DIM(),
                    );
                }
            } else {
                self.file_icons.paint(&p, pos, &path, 18.);
            }
            let left = if *dir || self.file_icons.enabled() {
                27.
            } else {
                7.
            };
            label(
                &p,
                Rect::from_min_max(row.min + Vec2::new(left, -1.), row.max - Vec2::new(8., 1.)),
                name,
                font(13.),
                FG(),
            );
        }
        scrollbar(ui, id.with("scroll"), port, total, &mut menu.scroll);
        if key(Key::ArrowLeft) && self.scope.root(&menu.parent) != Some(menu.parent.as_path()) {
            if let Some(parent) = menu.parent.parent() {
                menu = BreadcrumbMenu::read(menu.pos, parent, Some(&menu.parent));
            }
        } else if open {
            if let Some((path, _, dir)) = listed.get(menu.selection) {
                if *dir {
                    menu = BreadcrumbMenu::read(menu.pos, path, None);
                } else if !key(Key::ArrowRight) {
                    if ui.input(|i| i.modifiers.ctrl) {
                        self.open_to_side(path.clone());
                    } else {
                        self.open_file(path.clone());
                    }
                    return;
                }
            }
        }
        self.breadcrumb_file_menu = Some(menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn breadcrumbs_include_active_file_late_in_the_order() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path();
        for i in 0..80 {
            fs::write(parent.join(format!("sample{i:02}.rs")), b"").unwrap();
        }
        fs::create_dir(parent.join("src")).unwrap();
        let menu = BreadcrumbMenu::read(Pos2::ZERO, parent, Some(&parent.join("sample79.rs")));
        assert_eq!(menu.entries.len(), 81);
        assert!(menu.entries[0].2);
        assert_eq!(menu.selection, 80);
    }
}
