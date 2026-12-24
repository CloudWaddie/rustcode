//! Commands specific to the menu bar. Delegate all shared behavior to the
//! workbench command registry instead of matching localized display labels.
use super::*;
use serde_json::json;

impl VSCodeClone {
    fn menu_setting(&mut self, key: &str, value: serde_json::Value) {
        if let Err(message) = self.update_setting(false, None, key, Some(value)) {
            self.notify(message);
        }
    }
    pub(super) fn menu_action(&mut self, ui: &mut Ui, action: Action) {
        let id = match action {
            Action::Command(id) => id,
            Action::Link(url) => {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                return;
            }
            Action::Setting(key, value) => {
                self.menu_setting(key, json!(value));
                if key == "workbench.panel.defaultLocation" {
                    self.panel_visible = true;
                }
                return;
            }
            Action::Recent(path) => {
                if path.is_dir() || path.extension().is_some_and(|e| e == "code-workspace") {
                    self.queue_workspace(path);
                } else if path.is_file() {
                    self.open_file(path);
                } else {
                    self.notify("The selected item no longer exists.");
                }
                return;
            }
            _ => return,
        };
        if !self.workspace_trusted
            && matches!(
                id,
                "run-selection"
                    | "restart-task"
                    | "launch-config"
                    | "configure-tasks"
                    | "default-build"
                    | "external-terminal"
            )
        {
            self.trust_dialog_open = true;
            return;
        }
        match id {
            "new-window" | "duplicate-workspace" | "copy-window" | "move-window" => {
                let paths = match id {
                    "new-window" => vec![],
                    "duplicate-workspace" => self
                        .scope
                        .document
                        .clone()
                        .map(|p| vec![p])
                        .unwrap_or_else(|| {
                            self.scope.folders.iter().map(|f| f.path.clone()).collect()
                        }),
                    _ => self
                        .tabs
                        .get(self.active_tab)
                        .and_then(|t| t.path.clone())
                        .into_iter()
                        .collect(),
                };
                match crate::cli::open_window(&paths) {
                    Ok(()) if id == "move-window" => self.close_tab(self.active_tab),
                    Ok(()) => {}
                    Err(error) => self.notify(format!("Cannot open window. {error}")),
                }
            }
            "exit" | "close-window" => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            "close-folder" => self.queue_workspace(PathBuf::new()),
            "palette" => self.show_picker(">"),
            "auto-save" => self.menu_setting(
                "files.autoSave",
                json!(if self.auto_save { "off" } else { "afterDelay" }),
            ),
            "clear-recent" => self.clear_recent_items(),
            "export-profile" => {
                if let Err(e) = self.export_profile() {
                    self.notify(format!("Cannot export profile. {e}"));
                }
            }
            "sync-settings" => self.settings_sync_menu(ui.max_rect()),
            "online-settings" => {
                self.settings.query = "online".into();
                self.open_settings();
            }
            "copy" | "cut" => self.copy_editor_text(ui.ctx(), id == "cut"),
            "paste" => {
                self.editor_paste();
                self.editor_cursor_restore = true;
                self.editor_focus_request = true;
            }
            "emmet" => self.expand_emmet_abbreviation(),
            "select-all" => {
                self.select_all_pending = true;
                self.editor_focus_request = true;
            }
            "expand-selection" => self.expand_selection_pending = true,
            "shrink-selection" => self.shrink_selection_pending = true,
            "duplicate-selection" => self.duplicate_selection_or_line(),
            "next-occurrence" | "previous-occurrence" | "select-occurrences" => {
                if self.editor_selection_len == 0 {
                    self.select_word_pending = true;
                }
                if id == "select-occurrences" {
                    self.select_all_occurrences_pending = true;
                } else if self.editor_selection_len > 0 {
                    self.select_next_occurrence_pending = id == "next-occurrence";
                    self.select_previous_occurrence_pending = id == "previous-occurrence";
                }
                self.editor_focus_request = true;
            }
            "cursor-modifier" => {
                let ctrl = self.str_setting("editor.multiCursorModifier", "alt") == "ctrlCmd";
                self.menu_setting(
                    "editor.multiCursorModifier",
                    json!(if ctrl { "alt" } else { "ctrlCmd" }),
                );
            }
            "column-mode" | "sticky-scroll" | "render-control" => {
                let (key, default) = match id {
                    "column-mode" => ("editor.columnSelection", false),
                    "sticky-scroll" => ("editor.stickyScroll.enabled", true),
                    _ => ("editor.renderControlCharacters", true),
                };
                self.menu_setting(key, json!(!self.custom_setting(key, default)));
            }
            "open-url" => self.show_url_picker(),
            "problems" | "output" | "console" => {
                self.panel_visible = true;
                self.bottom_tab = match id {
                    "problems" => 0,
                    "output" => 1,
                    _ => 2,
                };
                self.terminal_focused = false;
            }
            "menu-bar" => self.apply_layout_action(customize::LayoutAction::Menu, ui.ctx()),
            "move-sidebar" => {
                let current = self.str_setting("workbench.sideBar.location", "left");
                self.apply_layout_action(
                    customize::LayoutAction::Position(if current == "left" {
                        "right"
                    } else {
                        "left"
                    }),
                    ui.ctx(),
                );
            }
            "group-one" | "group-two" | "other-group" => {
                if !self.editor_split && id == "group-two" {
                    self.split_active_editor();
                }
                self.focused_editor_group = match id {
                    "group-one" => 0,
                    "group-two" => 1,
                    _ => 1 - self.focused_editor_group,
                };
                self.editor_focus_request = true;
                self.terminal_focused = false;
            }
            "columns" | "rows" => {
                if !self.editor_split {
                    self.split_active_editor();
                }
                self.editor_split_horizontal = id == "rows";
                self.editor_split_ratio = 0.5;
            }
            "split-up" | "split-left" => {
                self.split_active_editor();
                self.editor_split_horizontal = id == "split-up";
                if !self.groups_swapped {
                    self.swap_editor_groups();
                    self.groups_swapped = false;
                    self.group_locked.swap(0, 1);
                }
                self.focused_editor_group = 0;
            }
            "next-editor" | "previous-editor" | "next-used" | "previous-used" | "next-in-group"
            | "previous-in-group" => self.walk_tabs(id),
            "next-problem" | "previous-problem" => {
                self.go_to_problem_marker(id == "previous-problem")
            }
            "next-change" | "previous-change" => self.go_to_change(id == "previous-change"),
            "last-edit" => {
                if let Some((path, line, col)) = self.last_edit_location.clone() {
                    self.open_file(path);
                    if let Some(tab) = self.tabs.get(self.active_tab) {
                        self.goto_address(picker::Address::from_scalar(&tab.content, line, col));
                    }
                }
            }
            "go-declaration" => {
                if let Some(tab) = self.tabs.get(self.active_tab)
                    && let Some(path) = &tab.path
                    && let Some(client) = &mut self.lsp
                {
                    let col = tab
                        .content
                        .split('\n')
                        .nth(tab.cursor_line)
                        .unwrap_or_default()
                        .chars()
                        .take(tab.cursor_col)
                        .map(char::len_utf16)
                        .sum();
                    if let Some(id) = client.declaration(path, tab.cursor_line, col) {
                        self.lsp_definition_request = Some((id, Instant::now()));
                        return;
                    }
                }
                self.fallback_go_to_definition();
            }
            "launch-config" => self.create_or_open_launch_json(),
            "debug-next" => self.debug_control("next"),
            "debug-step" => self.debug_control("step"),
            "debug-finish" => self.debug_control("finish"),
            "debug-continue" => self.debug_control("continue"),
            "restart-debugging" => self.debug_control("restart"),
            "stop-debugging" => self.debug_control("quit"),
            "breakpoint" => self.toggle_breakpoint(),
            "conditional-breakpoint" => {
                if let Some(tab) = self.tabs.get(self.active_tab)
                    && let Some(path) = tab.path.clone()
                {
                    let line = tab.cursor_line + 1;
                    self.breakpoint_condition_input = self
                        .breakpoint_conditions
                        .get(&path)
                        .and_then(|m| m.get(&line))
                        .cloned()
                        .unwrap_or_default();
                    self.breakpoint_condition_edit = Some((path, line));
                }
            }
            "enable-breakpoints" => self.disabled_breakpoints.clear(),
            "disable-breakpoints" => self.disabled_breakpoints.clone_from(&self.breakpoints),
            "remove-breakpoints" => {
                self.disabled_breakpoints.clear();
                self.breakpoints.clear();
                self.breakpoint_conditions.clear();
                self.function_breakpoints.clear();
            }
            "debug-extensions" => {
                self.extensions_query = "@category:debuggers".into();
                self.run_command(ui, "extensions");
            }
            "configure-tasks" | "default-build" => self.open_tasks_config(id == "default-build"),
            "run-selection" => self.run_selection_in_terminal(),
            "show-task" | "restart-task" | "stop-task" => {
                if let Some((index, command)) = self.last_task_command.clone() {
                    if index != self.active_terminal {
                        self.switch_terminal(index);
                    }
                    self.bottom_tab = 3;
                    self.panel_visible = true;
                    self.terminal_focused = true;
                    if id != "show-task" {
                        self.terminal_write_bytes(&[3]);
                        self.last_task_command = None;
                        if id == "restart-task" {
                            self.run_task_command(command);
                        }
                    }
                }
            }
            "playground" => self.editor_playground(),
            "developer-tools" => self.developer_tools = !self.developer_tools,
            "ask-vscode" => self.focus_chat(),
            _ => self.run_command(ui, id),
        }
    }

    fn walk_tabs(&mut self, id: &str) {
        if self.tabs.is_empty() {
            return;
        }
        let next = id.starts_with("next");
        let boundary = if next {
            self.active_tab + 1 == self.tabs.len()
        } else {
            self.active_tab == 0
        };
        let index = if id.ends_with("-used") {
            let entries = self
                .tab_mru
                .iter()
                .copied()
                .filter(|&i| i < self.tabs.len() && i != self.active_tab);
            if next {
                entries.last()
            } else {
                entries.into_iter().next()
            }
            .unwrap_or(self.active_tab)
        } else if self.editor_split
            && boundary
            && id.ends_with("-editor")
            && !self.right_tabs.is_empty()
        {
            self.swap_editor_groups();
            self.focused_editor_group = self.groups_swapped as usize;
            if next { 0 } else { self.tabs.len() - 1 }
        } else if next {
            (self.active_tab + 1) % self.tabs.len()
        } else {
            (self.active_tab + self.tabs.len() - 1) % self.tabs.len()
        };
        self.select_tab(index);
    }

    fn go_to_change(&mut self, previous: bool) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Some(path) = &tab.path else {
            return;
        };
        let mut lines = self
            .git_diff_cache
            .get(self.scope.relative(path))
            .into_iter()
            .flatten()
            .map(|(i, _)| *i)
            .collect::<Vec<_>>();
        if tab.dirty() {
            let mut before = tab.saved.split('\n');
            for (i, line) in tab.content.split('\n').enumerate() {
                if Some(line) != before.next() {
                    lines.push(i + 1);
                }
            }
        }
        lines.sort_unstable();
        lines.dedup();
        let current = tab.cursor_line + 1;
        let target = if previous {
            lines.iter().rev().find(|&&n| n < current).or(lines.last())
        } else {
            lines.iter().find(|&&n| n > current).or(lines.first())
        };
        if let Some(&line) = target {
            self.goto_address(picker::Address::new(line as i64, 1));
        } else {
            self.notify("No changes in this file.");
        }
    }
    fn copy_editor_text(&mut self, ctx: &egui::Context, cut: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let line_mode = self.editor_selection_len == 0;
        let mut start;
        let end;
        let mut value;
        if line_mode {
            start = byte_index_at(&tab.content, tab.cursor_line, 0);
            end = tab.content[start..]
                .find('\n')
                .map(|i| start + i + 1)
                .unwrap_or(tab.content.len());
            value = tab.content[start..end].to_owned();
            if !value.ends_with('\n') {
                value.push('\n');
                if start != 0 {
                    start -= 1;
                }
            }
        } else {
            let byte = |i| {
                tab.content
                    .char_indices()
                    .nth(i)
                    .map(|(at, _)| at)
                    .unwrap_or(tab.content.len())
            };
            start = byte(self.editor_selection_start);
            end = byte(self.editor_selection_end);
            if start >= end {
                return;
            }
            value = tab.content[start..end].to_string();
        }
        ctx.copy_text(value);
        self.clipboard_line_mode = line_mode;
        if cut && tab.editable() {
            let n = tab.content[..start].chars().count();
            tab.content.replace_range(start..end, "");
            tab.selection_request = Some((n, n));
            tab.finish_edit();
            tab.preview = false;
        }
        self.editor_focus_request = true;
    }
    fn open_tasks_config(&mut self, default_build: bool) {
        let dir = self.workspace.join(".vscode");
        let file = dir.join("tasks.json");
        if !file.exists() {
            let text = "{\n    \"version\": \"2.0.0\",\n    \"tasks\": []\n}\n";
            let result = fs::create_dir_all(&dir).and_then(|_| {
                use std::io::Write;
                fs::File::create_new(&file)?.write_all(text.as_bytes())
            });
            if let Err(error) = result {
                self.notify(format!("Cannot create tasks.json. {error}"));
                return;
            }
        }
        self.open_file(file);
        if default_build {
            self.notify("Set a task’s group to { \"kind\": \"build\", \"isDefault\": true }.");
        }
    }
    fn run_selection_in_terminal(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) else {
            return;
        };
        let text = if self.editor_selection_len > 0 {
            tab.content
                .chars()
                .skip(self.editor_selection_start)
                .take(self.editor_selection_len)
                .collect::<String>()
        } else {
            tab.content
                .split('\n')
                .nth(tab.cursor_line)
                .unwrap_or_default()
                .to_string()
        };
        if text.trim().is_empty() {
            return;
        }
        if text.lines().count() > 1
            && rfd::MessageDialog::new()
                .set_title("Run Selected Text")
                .set_description("Run the selected lines as terminal commands?")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
        {
            return;
        }
        self.panel_visible = true;
        self.bottom_tab = 3;
        self.terminal_explicitly_closed = false;
        self.terminal_write_line(&text);
    }
    fn clear_recent_items(&mut self) {
        if rfd::MessageDialog::new().set_title("Clear Recently Opened").set_description("Remove files, folders, and workspaces from the recent list? Your files will be kept.")
            .set_buttons(rfd::MessageButtons::YesNo).show()!=rfd::MessageDialogResult::Yes{return;}
        self.recent_files.clear();
        self.recent_workspaces.clear();
        if let Some(path) = self
            .state_file()
            .and_then(|p| p.parent().map(|d| d.join("recentWorkspaces.json")))
            && let Err(error) = crate::storage::write_private(&path, b"[]")
        {
            self.notify(format!("Cannot clear recent workspaces. {error}"));
        }
        self.save_workspace_state();
    }
    fn export_profile(&self) -> Result<(), String> {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{}.code-profile", self.active_profile))
            .save_file()
        else {
            return Ok(());
        };
        let mut json = json!({"name":self.active_profile});
        for (key, file) in [
            ("settings", Self::settings_file()),
            ("keybindings", keybinding_file()),
        ] {
            if let Some(file) = file.filter(|p| p.is_file()) {
                let raw = fs::read_to_string(file).map_err(|e| e.to_string())?;
                preferences::parse_document(&raw)?;
                json[key] = json!({(key):raw}).to_string().into();
            }
        }
        let data = serde_json::to_vec_pretty(&json).map_err(|e| e.to_string())?;
        crate::storage::write_private(&path, &data).map_err(|e| e.to_string())
    }

    fn editor_playground(&mut self) {
        self.new_untitled();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        tab.language_override = Some("JavaScript".into());
        tab.content="// Editor Playground\n// Select planet, press Ctrl+D twice, then type a new name.\nconst planet = 'Earth';\nconsole.log(planet);\nconsole.log(planet.toUpperCase());\n\n// Move this line with Alt+Up or Alt+Down.\n// Use Ctrl+/ to toggle a line comment.\n// Place the cursor beside a brace and press Ctrl+Shift+\\.\nfunction square(n) {\n    return n * n;\n}\n".into();
        tab.saved.clone_from(&tab.content);
        tab.selection_request = Some((
            tab.content.find("planet =").unwrap(),
            tab.content.find("planet =").unwrap() + 6,
        ));
    }
}
