use super::*;

impl View {
    pub(super) fn duplicate(&mut self, above: bool) {
        let range = self.range();
        if range.is_empty() {
            return;
        }
        let at = if above { range.start } else { range.end };
        let copies = self.doc.cells[range.clone()].to_vec();
        self.paste(at, &copies)
    }
    pub(super) fn move_cells(&mut self, up: bool) {
        let range = self.range();
        if range.is_empty() {
            return;
        }
        if up && range.start > 0 {
            self.doc.cells[range.start - 1..range.end].rotate_left(1);
            self.selected -= 1;
            self.anchor -= 1;
        } else if !up && range.end < self.doc.cells.len() {
            self.doc.cells[range.start..=range.end].rotate_right(1);
            self.selected += 1;
            self.anchor += 1;
        } else {
            return;
        }
        self.focus = true;
        self.change();
    }
    pub(super) fn join(&mut self, above: bool) {
        let mut range = self.range();
        if range.len() == 1 {
            if above {
                range.start = range.start.saturating_sub(1)
            } else {
                range.end = (range.end + 1).min(self.doc.cells.len())
            }
        }
        if range.len() < 2 {
            return;
        }
        let first = range.start;
        let rest = self
            .doc
            .cells
            .drain(first + 1..range.end)
            .collect::<Vec<_>>();
        let cell = &mut self.doc.cells[first];
        for next in rest {
            if !cell.source.ends_with('\n') {
                cell.source.push('\n');
            }
            cell.source.push_str(&next.source);
            if cell.kind == Kind::Code
                && next.kind == Kind::Code
                && let Some(outputs) = cell.raw["outputs"].as_array_mut()
            {
                outputs.extend_from_slice(next.outputs())
            }
            if cell.kind == Kind::Markdown
                && next.kind == Kind::Markdown
                && let Some(items) = next.raw["attachments"].as_object()
            {
                if !cell.raw["attachments"].is_object() {
                    cell.raw["attachments"] = json!({})
                }
                for (name, data) in items {
                    cell.raw["attachments"]
                        .as_object_mut()
                        .unwrap()
                        .entry(name.clone())
                        .or_insert_with(|| data.clone());
                }
            }
        }
        self.select(first, false);
        self.change();
    }
    pub(super) fn split(&mut self) {
        let i = self.selected;
        let Some(cell) = self.doc.cells.get_mut(i) else {
            return;
        };
        let n = if self.editing {
            self.selection.1
        } else {
            cell.source.chars().count()
        };
        let byte = cell
            .source
            .char_indices()
            .nth(n)
            .map_or(cell.source.len(), |p| p.0);
        let after = cell.source.split_off(byte);
        if cell.source.ends_with('\n') {
            cell.source.pop();
        }
        let kind = cell.kind;
        let language = cell.raw["metadata"]["vscode"]["languageId"]
            .as_str()
            .map(str::to_owned);
        let idx = self
            .doc
            .insert(i + 1, kind, after.strip_prefix('\n').unwrap_or(&after));
        if let Some(lang) = language {
            self.doc.cells[idx].set_language(Some(&lang))
        }
        self.edit(idx, Some(0));
        self.change();
    }
    pub(super) fn paste(&mut self, at: usize, cells: &[Cell]) {
        if cells.is_empty() {
            return;
        }
        let ids = self.doc.ids();
        self.doc
            .cells
            .splice(at..at, cells.iter().map(|c| c.duplicate(ids)));
        self.select(at + cells.len() - 1, false);
        self.anchor = at;
        self.change();
    }
    pub(super) fn execute(&mut self, cmd: &str) -> Result<Vec<Job>, String> {
        let all = self.doc.cells.len();
        let range = self.range();
        let selected = match cmd {
            "nb-run-all" => 0..all,
            "nb-run-above" => 0..range.start,
            "nb-run-below" => range.start..all,
            _ => range.clone(),
        };
        let mut jobs = vec![];
        for cell in &self.doc.cells[selected] {
            if cell.kind != Kind::Code || cell.source.trim().is_empty() {
                continue;
            }
            let language = cell.language(&self.doc.language);
            if !matches!(language, "python" | "python3" | "ipython") {
                return Err(format!(
                    "The local Python kernel cannot execute a {language} cell. Change the cell language or open the notebook with a compatible kernel."
                ));
            }
            jobs.push(Job::from(cell));
        }
        if cmd == "nb-run-insert" || (cmd == "nb-run-next" && range.end >= all) {
            let i = self.doc.insert(range.end, Kind::Code, "");
            self.edit(i, Some(0));
            self.change();
        } else if cmd == "nb-run-next" {
            self.select(range.end, false);
        } else if self
            .doc
            .cells
            .get(self.selected)
            .is_some_and(|c| c.kind == Kind::Markdown)
        {
            self.select(self.selected, false);
        }
        Ok(jobs)
    }
}
pub(super) fn clipboard_text(cells: &[Cell]) -> String {
    cells
        .iter()
        .map(|c| c.source.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
impl VSCodeClone {
    pub(in crate::app) fn book_action(
        &mut self,
        ctx: &egui::Context,
        cmd: &str,
        index: Option<usize>,
    ) {
        if cmd == "nb-new" {
            self.new_notebook();
            return;
        }
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.has_notebook_path())
        else {
            return;
        };
        let owner = Owner::of(tab);
        let at = self.active_tab;
        match cmd {
            "nb-source" | "nb-preview" => {
                self.tabs[at].notebook_source = cmd == "nb-source";
                self.editor_focus_request = true;
                self.editor_cursor_restore = true;
                return;
            }
            "nb-generate" => {
                self.attach_chat_tab(at);
                return;
            }
            "nb-customize" => {
                self.open_settings();
                self.settings.query = "notebook".into();
                return;
            }
            "nb-numbers" | "nb-breadcrumbs" | "nb-toolbar" | "nb-position" => {
                let (key, value) = match cmd {
                    "nb-position" => {
                        let mut rule = self
                            .setting_value("notebook.cellToolbarLocation")
                            .filter(|v| v.is_object())
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        rule["jupyter-notebook"] =
                            json!(if self.cell_toolbar_location() == "left" {
                                "right"
                            } else {
                                "left"
                            });
                        ("notebook.cellToolbarLocation", rule)
                    }
                    "nb-numbers" => (
                        "notebook.lineNumbers",
                        json!(if self.str_setting("notebook.lineNumbers", "off") == "on" {
                            "off"
                        } else {
                            "on"
                        }),
                    ),
                    "nb-toolbar" => (
                        "notebook.globalToolbar",
                        json!(!self.custom_setting("notebook.globalToolbar", true)),
                    ),
                    _ => (
                        "breadcrumbs.enabled",
                        json!(!self.custom_setting("breadcrumbs.enabled", true)),
                    ),
                };
                let workspace = self.inspect_setting(true, None, key).1;
                if let Err(e) = self.update_setting(workspace, None, key, Some(value)) {
                    self.notify(e)
                }
                return;
            }
            "nb-stop" => {
                if let Some(s) = self.notebooks.sessions.get_mut(&owner) {
                    s.interrupt()
                }
                return;
            }
            "nb-restart" => {
                if let Some(prev) = self.notebooks.sessions.remove(&owner) {
                    let python = prev.python.clone();
                    drop(prev);
                    self.start_kernel(ctx, owner, python, vec![]);
                } else {
                    self.show_notebook_picker(Pick::Kernel)
                }
                return;
            }
            "nb-kernel" => {
                self.notebooks.pending = None;
                self.show_notebook_picker(Pick::Kernel);
                return;
            }
            "nb-goto" if index.is_none() => {
                self.show_notebook_picker(Pick::Cell);
                return;
            }
            "nb-undo" | "nb-redo" => {
                self.step_history(cmd == "nb-redo");
                return;
            }
            _ => {}
        }
        let tab = &mut self.tabs[at];
        if !tab.notebook_editor()
            || !tab.editable()
                && !matches!(
                    cmd,
                    "nb-copy" | "nb-goto" | "nb-copy-output" | "nb-open-output"
                )
        {
            return;
        }
        let mut view = tab.take_book();
        if view.error.is_some() {
            tab.store_book(view);
            return;
        }
        if let Some(i) = index
            && !view.range().contains(&i)
            && !cmd.ends_with("-at")
        {
            view.select(i, false);
        }
        view.focused = true;
        let i = index.unwrap_or(view.selected);
        let selected = view.selected;
        let range = view.range();
        let mut jobs = Ok(vec![]);
        let mut output_text = None;
        let mut pick = None;
        match cmd {
            "nb-code" | "nb-markdown" | "nb-code-at" | "nb-markdown-at" | "nb-code-above"
            | "nb-markdown-above" => {
                let kind = if cmd.contains("markdown") {
                    Kind::Markdown
                } else {
                    Kind::Code
                };
                let pos = if cmd.ends_with("-at") {
                    i
                } else if cmd.ends_with("above") {
                    range.start
                } else {
                    range.end
                };
                let idx = view.doc.insert(pos, kind, "");
                view.edit(idx, Some(0));
                view.change();
            }
            "nb-edit" => view.edit(i, None),
            "nb-leave" | "nb-render" | "nb-goto" => view.select(i, false),
            "nb-language" => pick = Some(Pick::Language),
            "nb-as-markdown" | "nb-as-code" => {
                let kind = if cmd == "nb-as-markdown" {
                    Kind::Markdown
                } else {
                    Kind::Code
                };
                for cell in &mut view.doc.cells[range] {
                    cell.set_kind(kind);
                }
                view.editing = false;
                view.selection = (0, 0);
                view.change();
            }
            "nb-copy" | "nb-cut" | "nb-delete" if !range.is_empty() => {
                if cmd != "nb-delete" {
                    self.notebooks.clipboard = view.doc.cells[range.clone()].to_vec();
                    ctx.copy_text(clipboard_text(&self.notebooks.clipboard));
                }
                if cmd != "nb-copy" {
                    view.doc.cells.drain(range.clone());
                    view.select(range.start, false);
                    view.change();
                }
            }
            "nb-paste" | "nb-paste-above" => view.paste(
                if cmd.ends_with("above") {
                    range.start
                } else {
                    range.end
                },
                &self.notebooks.clipboard,
            ),
            "nb-duplicate-down" | "nb-duplicate-up" => view.duplicate(cmd.ends_with("up")),
            "nb-down" | "nb-up" => view.move_cells(cmd == "nb-up"),
            "nb-join-above" | "nb-join-below" => view.join(cmd.ends_with("above")),
            "nb-split" => view.split(),
            "nb-clear" | "nb-clear-all" => {
                let cells = if cmd == "nb-clear-all" {
                    0..view.doc.cells.len()
                } else {
                    range
                };
                for cell in &mut view.doc.cells[cells] {
                    view.modified |= cell.clear();
                    if let Some(s) = self.notebooks.sessions.get_mut(&owner) {
                        s.completed.remove(&cell.key);
                    }
                }
            }
            "nb-running" | "nb-failed" => {
                if let Some(s) = self.notebooks.sessions.get(&owner)
                    && let Some(index) = view.doc.cells.iter().rposition(|c| {
                        if cmd == "nb-running" {
                            s.running(&c.key)
                        } else {
                            s.completed
                                .get(&c.key)
                                .is_some_and(|(success, _)| !*success)
                        }
                    })
                {
                    view.select(index, false)
                }
            }
            "nb-copy-output" | "nb-open-output" => {
                if let Some(cell) = view.doc.cells.get(i) {
                    if cmd == "nb-open-output" {
                        output_text = Some(output::full_text(cell))
                    } else if let Some(card) = view.cards.get(&cell.key) {
                        card.output.copy(ctx, cell)
                    } else {
                        ctx.copy_text(output::full_text(cell))
                    }
                }
            }
            action if action.starts_with("nb-run") => jobs = view.execute(cmd),
            action if action.starts_with("nb-hide-") || action.starts_with("nb-show-") => {
                let input = cmd.contains("input");
                let hidden = cmd.starts_with("nb-hide");
                let indices = if cmd.ends_with("-all") {
                    0..view.doc.cells.len()
                } else {
                    range
                };
                for cell in &mut view.doc.cells[indices] {
                    if input || !cell.outputs().is_empty() {
                        cell.collapse(input, hidden)
                    }
                }
                if input && hidden {
                    view.select(selected, false)
                }
                view.change();
            }
            _ => {}
        }
        if tab.store_book(view) {
            self.last_edit_at = Some(Instant::now())
        }
        if let Some(which) = pick {
            self.show_notebook_picker(which)
        }
        if let Some(text) = output_text {
            self.new_untitled();
            let tab = &mut self.tabs[self.active_tab];
            tab.content = text;
            tab.finish_edit();
        }
        match jobs {
            Err(e) => self.notify(e),
            Ok(jobs) if !jobs.is_empty() => {
                if !self.workspace_trusted {
                    self.notebooks.pending = None;
                    self.trust_dialog_open = true;
                } else if owner.folder(&self.scope).is_none() {
                    self.notify("Open and trust the notebook’s folder before running cells.");
                } else if let Some(s) = self.notebooks.sessions.get_mut(&owner) {
                    if let Err(e) = s.enqueue(jobs) {
                        self.notify(e)
                    }
                } else {
                    self.notebooks.pending = Some((owner, jobs));
                    self.show_notebook_picker(Pick::Kernel);
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}
