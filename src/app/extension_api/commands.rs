//! Workbench commands invoked by extensions share the keyboard and palette
//! implementations. Forward contributed commands with their original arguments.
use super::*;
use std::sync::LazyLock;

const SPECIAL: &[&str] = &[
    "setContext",
    "vscode.open",
    "vscode.openWith",
    "vscode.diff",
    "vscode.getEditorLayout",
    "vscode.setEditorLayout",
    "workbench.action.quickOpen",
    "workbench.action.openSettings",
    "editor.action.insertSnippet",
    "type",
    "default:type",
    "revealLine",
    "revealInExplorer",
    "workbench.action.files.save",
    "workbench.action.files.saveAll",
    "editor.action.formatDocument",
];

static PALETTE: LazyLock<HashMap<String, &'static str>> = LazyLock::new(|| {
    crate::app::commands::COMMANDS
        .iter()
        .map(|&(title, action, _)| (keybindings::command_id(action, title), action))
        .collect()
});

fn local_path(
    value: &Value,
    workspace: &Path,
    scope: &workspace::Scope,
) -> Result<PathBuf, String> {
    if let Some(scheme) = value["scheme"].as_str()
        && scheme != "file"
    {
        return Err("This command requires a local file URI.".into());
    }
    let file = value["fsPath"]
        .as_str()
        .or_else(|| value["path"].as_str())
        .or_else(|| value.as_str())
        .ok_or("A file URI is required.")?;
    let path = workspace.join(file);
    if scope.root(&path).is_none() || !path.canonicalize().is_ok_and(|p| scope.root(&p).is_some()) {
        return Err("The file is outside the trusted workspace.".into());
    }
    Ok(path)
}

impl VSCodeClone {
    pub(in crate::app) fn extension_command(
        &mut self,
        ui: &mut Ui,
        extension: &str,
        message: &Value,
    ) {
        let Some(id) = message["id"].as_u64() else {
            return;
        };
        let result = if !self.workspace_trusted {
            Err("This command requires a trusted workspace.".into())
        } else if message["type"] == "getCommands" {
            let mut ids = self.extension_host.extension_commands();
            ids.extend(
                SPECIAL
                    .iter()
                    .copied()
                    .chain(keybindings::command_ids())
                    .map(str::to_owned),
            );
            ids.extend(PALETTE.keys().cloned());
            Ok(Some(json!(ids)))
        } else {
            let command = message["command"].as_str().unwrap_or("");
            let args = &message["args"];
            if SPECIAL.contains(&command)
                || keybindings::command_ids().any(|id| id == command)
                || keybindings::palette_action(command).is_some()
                || PALETTE.contains_key(command)
            {
                self.workbench_command(ui, command, args)
            } else {
                match self.extension_host.forward(extension, message) {
                    Ok(()) => return,
                    Err(error) => Err(error),
                }
            }
        };
        self.sync_extension_editor_state();
        self.extension_host.command_response(extension, id, result);
    }

    fn workbench_command(
        &mut self,
        ui: &mut Ui,
        command: &str,
        args: &Value,
    ) -> Result<Option<Value>, String> {
        let ctx = ui.ctx();
        let file = |index: usize| local_path(&args[index], &self.workspace, &self.scope);
        match command {
            "vscode.getEditorLayout" => return Ok(Some(self.grid.tree.api_layout())),
            "vscode.setEditorLayout" => self.set_extension_layout(&args[0])?,
            "vscode.diff" => {
                let left = file(0)?;
                let right = file(1)?;
                self.open_file_diff(left, right, args[2].as_str().map(str::to_owned));
            }
            "vscode.open" | "vscode.openWith" => {
                let path = file(0)?;
                let options = &args[if command == "vscode.open" { 1 } else { 2 }];
                let column = options
                    .as_i64()
                    .or_else(|| options["viewColumn"].as_i64())
                    .unwrap_or(-1);
                let previous = self.grid.id(self.focused_editor_group);
                if column > 0 {
                    self.focus_group_number(((column - 1) as usize).min(self.grid.len()));
                } else {
                    self.focus_destination(&path, column == -2);
                }
                self.open_here(path, options["preview"] != false);
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    if command == "vscode.openWith" && args[1] == "default" {
                        tab.notebook_source = tab.has_notebook_path();
                        if tab.vector() {
                            tab.image = None;
                        }
                    }
                    if let Some(span) = selected(&tab.content, &options["selection"]) {
                        tab.set_spans(vec![span], true);
                        tab.viewport.selection = Some(span);
                        self.editor_cursor_restore = true;
                    }
                }
                if options["preserveFocus"] == true
                    && let Some(group) = (0..self.grid.len()).find(|&i| self.grid.id(i) == previous)
                {
                    self.focus_group(group);
                }
            }
            "revealInExplorer" => {
                let path = file(0)?;
                self.focus_explorer(ctx);
                self.reveal_in_explorer(&path);
            }
            "workbench.action.quickOpen" => self.show_picker(args[0].as_str().unwrap_or("")),
            "workbench.action.openSettings" => {
                if let Some(query) = args[0].as_str().or_else(|| args[0]["query"].as_str()) {
                    self.settings.query = query.into();
                    self.open_settings();
                } else {
                    self.open_settings();
                }
            }
            "editor.action.insertSnippet" => {
                let snippet = args[0]["snippet"]
                    .as_str()
                    .ok_or("A snippet string is required.")?;
                self.insert_template(snippet, None);
            }
            "type" | "default:type" => {
                let text = args[0]["text"]
                    .as_str()
                    .ok_or("Expected text for the active editor.")?;
                self.paste_selections(text.into());
            }
            "revealLine" => {
                let line = args[0]["lineNumber"]
                    .as_u64()
                    .ok_or("Expected a line number.")? as usize;
                if let Some(tab) = self.tabs.get(self.active_tab) {
                    let how = match args[0]["at"].as_str() {
                        Some("top") => 3,
                        Some("center") => 1,
                        _ => 0,
                    };
                    self.extension_selection(
                        &json!({"view":tab.view_id,"file":uri(tab),
                        "range":{"start":{"line":line,"character":0}},"how":how}),
                        true,
                    );
                }
            }
            "workbench.action.files.save" => self.save_active(),
            "workbench.action.files.saveAll" => self.save_all(),
            "editor.action.formatDocument" => self.format_active_document(),
            _ => {
                if let Some(action) = keybindings::palette_action(command) {
                    self.run_command(ui, action);
                } else if keybindings::command_ids().any(|id| id == command) {
                    self.dispatch_commands(ctx, vec![command.into()], false);
                } else if let Some(action) = PALETTE.get(command) {
                    self.run_command(ui, action);
                }
            }
        }
        Ok(None)
    }
}
