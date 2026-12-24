//! Shared Run and Debug lifecycle. The native GDB and stdio DAP backends
//! present the same paused frame, watches, breakpoints and console to the UI.
use super::*;
use serde_json::{Value, json};

mod extension;
mod launch;
mod native;
mod protocol;
mod sidebar;
mod toolbar;
use protocol::{Protocol, Variable};

#[derive(Default)]
pub(super) struct State {
    pub session: Option<LaunchConfiguration>,
    build: Option<launch::Build>,
    api: extension::Bridge,
    config: launch::Cache,
    protocol: Protocol,
    view: sidebar::View,
    toolbar: toolbar::Toolbar,
    selected: usize,
    temporary: Option<(PathBuf, usize)>,
    pub muted: bool,
    anchors: HashMap<PathBuf, String>,
    pub failed: HashMap<(PathBuf, usize), String>,
}
impl VSCodeClone {
    pub(super) fn debug_status_label(&mut self) -> Option<String> {
        let setting = self.str_setting("debug.showInStatusBar", "onFirstSessionStart");
        if setting == "never" || setting != "always" && !self.debugger.view.has_run {
            return None;
        }
        let configs = self.launch_configurations();
        let selected = configs
            .get(self.launch_configuration_selected)
            .or(self.debugger.session.as_ref());
        Some(if let Some(launch) = selected {
            let root = launch
                .root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            if root.is_empty() || self.scope.multi() {
                launch.name.clone()
            } else {
                format!("{} ({root})", launch.name)
            }
        } else {
            String::new()
        })
    }
    fn simple_call_stack(&self) -> bool {
        self.dap_client.is_some()
            && self.debugger.protocol.process.is_none()
            && self.debugger.protocol.threads.len() == 1
    }
    fn invalidate_frame(&mut self) {
        self.debugger.view.variable_edit = None;
        self.debug_stack_request = None;
        self.debug_variables_request = None;
        self.debug_variables.clear();
        self.dap_frame_id = None;
        self.debug_watch_requests.clear();
        self.debug_hover_requests.clear();
        self.debug_hover_values.clear();
        self.watch_values.clear();
        self.debugger.protocol.clear_variables();
    }
    fn clear_pause(&mut self) {
        self.invalidate_frame();
        self.debug_stopped = false;
        self.debug_frames.clear();
        self.debug_location = None;
        self.debug_function.clear();
        self.debugger.selected = 0;
        self.debugger.protocol.stack = None;
        self.debugger.protocol.columns.clear();
    }
    pub(super) fn stop_debugging(&mut self) {
        if let Some(client) = &mut self.debug_client {
            client.exit();
        }
        if let Some(client) = &mut self.dap_client {
            client.disconnect(
                !self
                    .debugger
                    .session
                    .as_ref()
                    .is_some_and(|launch| launch.request == "attach"),
            );
        }
        self.finish_extension_debugging();
        for id in std::mem::take(&mut self.debugger.protocol.terminals) {
            if self.tasks.result(id).is_none() {
                self.cancel_task(id);
            }
        }
        if let Some(build) = self.debugger.build.take() {
            self.cancel_task(build.id);
        }
        self.debug_client = None;
        self.dap_client = None;
        self.dap_thread_id = None;
        self.clear_pause();
        self.debug_eval_requests.clear();
        self.debug_active = false;
        self.debugger.session = None;
        self.debugger.protocol = Default::default();
        self.debugger.failed.clear();
        self.debugger.temporary = None;
    }
    pub(super) fn debug_control(&mut self, action: &str) {
        if action == "quit" {
            self.stop_debugging();
            return;
        }
        if action == "restart" {
            let launch = self.debugger.session.clone();
            self.stop_debugging();
            if let Some(config) = launch {
                self.start_configuration(config, false);
            } else {
                self.start_debugging();
            }
            return;
        }
        if (action == "pause") == self.debug_stopped {
            return;
        }
        let command = match action {
            "continue" => "continue",
            "next" => "next",
            "step" => "stepIn",
            "finish" => "stepOut",
            "pause" => "pause",
            _ => return,
        };
        if let Some(client) = &mut self.debug_client {
            match action {
                "continue" => client.continue_execution(),
                "next" => client.next(),
                "step" => client.step(),
                "finish" => client.finish(),
                _ => client.interrupt(),
            };
        } else if let Some(client) = &mut self.dap_client {
            let Some(thread) = self.dap_thread_id else {
                self.debugger.protocol.pause_on_threads = action == "pause";
                client.request("threads", json!({}));
                return;
            };
            let seq = client.request(command, json!({"threadId":thread}));
            self.debugger.protocol.control = Some(seq);
        } else {
            return;
        }
        if action != "pause" {
            self.clear_pause();
        }
    }
    pub(super) fn run_to_cursor(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Some(path) = tab.path.clone() else {
            self.notify("Save this file to run to the cursor.");
            return;
        };
        if !self.debug_stopped {
            self.notify("Pause the debugger to run to the cursor.");
            return;
        }
        let line = tab.cursor_line + 1;
        if let Some(client) = &mut self.debug_client {
            client.run_until(&path.to_string_lossy(), line);
            self.clear_pause();
        } else if self.dap_client.is_some() {
            self.debugger.temporary = Some((path.clone(), line));
            self.send_breakpoints(&path, true);
        }
    }
    fn reveal_debug_location(&mut self, path: PathBuf, line: usize, column: usize) {
        if !path.is_file() {
            return;
        }
        let console = self.panel_visible && self.bottom_tab == 2 && self.panel.focused;
        self.open_here(path, true);
        self.goto_address(picker::Address::new(
            line.max(1) as i64,
            column.max(1) as i64,
        ));
        self.editor_focus_request = !console;
    }
    fn select_frame(&mut self, level: usize, reveal: bool) {
        let Some((_, function, path, line)) = self
            .debug_frames
            .iter()
            .find(|(id, ..)| *id == level)
            .cloned()
        else {
            return;
        };
        self.invalidate_frame();
        self.debugger.selected = level;
        self.debug_function = function;
        if let Some(client) = &mut self.debug_client {
            client.select_frame(level);
            self.debug_variables_request = Some(client.variables());
        } else if let Some(client) = &mut self.dap_client {
            self.dap_frame_id = Some(level as u64);
            self.debugger.protocol.scopes_request =
                Some(client.request("scopes", json!({"frameId":level})));
        }
        self.debug_location = path.clone().map(|p| (p, line));
        if reveal && let Some(path) = path {
            let col = self
                .debugger
                .protocol
                .columns
                .get(&level)
                .copied()
                .unwrap_or(1);
            self.reveal_debug_location(path, line, col);
        }
        self.refresh_watches();
    }
    fn refresh_watches(&mut self) {
        if !self.debug_stopped {
            return;
        }
        for expression in &self.watch_expressions {
            let seq = if let Some(client) = &mut self.debug_client {
                client.evaluate(expression)
            } else if let Some(client) = &mut self.dap_client {
                client.evaluate(expression, self.dap_frame_id, "watch")
            } else {
                return;
            };
            self.debug_watch_requests.insert(seq, expression.clone());
        }
    }
    pub(super) fn refresh_breakpoint(&mut self, path: &Path, line: usize) {
        self.debugger.failed.remove(&(path.into(), line));
        if let Some(client) = &mut self.debug_client {
            let file = path.to_string_lossy();
            client.clear_breakpoint(&file, line);
            if self
                .breakpoints
                .get(path)
                .is_some_and(|set| set.contains(&line))
                && !self
                    .disabled_breakpoints
                    .get(path)
                    .is_some_and(|set| set.contains(&line))
                && !self.debugger.muted
            {
                let condition = self
                    .breakpoint_conditions
                    .get(path)
                    .and_then(|c| c.get(&line))
                    .map(String::as_str);
                client.insert_breakpoint_with_condition(&file, line, condition);
            }
        }
        if self.debugger.protocol.configured {
            self.send_breakpoints(path, false);
        }
    }
    pub(super) fn mute_breakpoints(&mut self) {
        self.debugger.muted = !self.debugger.muted;
        self.sync_breakpoints();
    }
    pub(super) fn enable_all_breakpoints(&mut self, enabled: bool) {
        self.debugger.muted = false;
        if enabled {
            self.disabled_breakpoints.clear();
        } else {
            self.disabled_breakpoints.clone_from(&self.breakpoints);
        }
        self.sync_breakpoints();
    }
    fn sync_breakpoints(&mut self) {
        if let Some(client) = &mut self.debug_client {
            for name in &self.function_breakpoints {
                client.clear_function_breakpoint(name);
                if !self.debugger.muted {
                    client.insert_function_breakpoint(name);
                }
            }
        }
        for (path, lines) in self.breakpoints.clone() {
            if self.debug_client.is_some() {
                for line in lines {
                    self.refresh_breakpoint(&path, line);
                }
            } else if self.dap_client.is_some() {
                self.send_breakpoints(&path, false);
            }
        }
        self.send_functions();
    }
    pub(super) fn remove_all_breakpoints(&mut self) {
        let old = std::mem::take(&mut self.breakpoints);
        self.disabled_breakpoints.clear();
        self.breakpoint_conditions.clear();
        for (path, lines) in old {
            for line in lines {
                self.refresh_breakpoint(&path, line);
            }
        }
        for function in std::mem::take(&mut self.function_breakpoints) {
            if let Some(client) = &mut self.debug_client {
                client.clear_function_breakpoint(&function);
            }
        }
        self.send_functions();
    }
}
impl VSCodeClone {
    /// Only keep a snapshot for open files with line decorations. Never
    /// rebuild a diff while typing into a line without adding or removing LF.
    pub(super) fn move_breakpoints(&mut self) {
        if self.breakpoints.is_empty() {
            self.debugger.anchors.clear();
            return;
        }
        let mut seen = HashSet::new();
        let mut changed = Vec::new();
        for tab in self.tabs.iter().chain(self.grid.other_tabs()) {
            let Some(path) = tab.path.as_ref() else {
                continue;
            };
            if !tab.editable() || !self.breakpoints.contains_key(path) || !seen.insert(path) {
                continue;
            }
            let old = self
                .debugger
                .anchors
                .entry(path.clone())
                .or_insert_with(|| tab.content.clone());
            if old == &tab.content {
                continue;
            }
            let count = |text: &str| text.as_bytes().iter().filter(|&&b| b == b'\n').count();
            if count(old) != count(&tab.content) {
                let translated = diff::line_map(old, &tab.content);
                let points = self.breakpoints.get_mut(path).unwrap();
                let new: HashSet<_> = points.iter().copied().map(&translated).collect();
                if *points != new {
                    let old_lines = std::mem::replace(points, new);
                    if let Some(disabled) = self.disabled_breakpoints.get_mut(path) {
                        *disabled = disabled.iter().copied().map(&translated).collect();
                    }
                    if let Some(conditions) = self.breakpoint_conditions.get_mut(path) {
                        *conditions = conditions
                            .drain()
                            .map(|(i, v)| (translated(i), v))
                            .collect();
                    }
                    self.debugger.api.move_points(path, &translated);
                    changed.push((path.clone(), old_lines));
                }
            }
            old.clone_from(&tab.content);
        }
        self.debugger.anchors.retain(|file, _| seen.contains(file));
        for (file, old) in changed {
            if self.debug_client.is_some() {
                let points = self.breakpoints.get(&file).cloned().unwrap_or_default();
                for line in old.union(&points) {
                    self.refresh_breakpoint(&file, *line);
                }
            } else if self.debugger.protocol.configured {
                self.send_breakpoints(&file, false);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn line_anchors_follow_edits_and_undo_in_unicode_files() {
        let before = "start\nalpha\n日本語\nγ\n";
        let after = "\nstart\nalpha\nnew\n日本語\nγ\n";
        let forward = diff::line_map(before, after);
        let reverse = diff::line_map(after, before);
        assert_eq!(forward(1), 2);
        assert_eq!(forward(3), 5);
        assert_eq!(reverse(4), 3);
        for index in 1..=5 {
            assert_eq!(reverse(forward(index)), index);
        }
    }
}
