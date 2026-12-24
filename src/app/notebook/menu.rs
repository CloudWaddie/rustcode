use super::*;

impl VSCodeClone {
    pub(in crate::app) fn notebook_menu_open(&self) -> bool {
        self.tabs
            .get(self.active_tab)
            .filter(|t| t.notebook_editor())
            .and_then(|t| t.notebook.as_ref())
            .is_some_and(|v| v.menu_open())
    }
    pub(super) fn cell_toolbar_location(&self) -> &str {
        self.setting_value("notebook.cellToolbarLocation")
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v["jupyter-notebook"].as_str())
                    .or_else(|| v["default"].as_str())
            })
            .unwrap_or("right")
    }
    pub(in crate::app) fn draw_notebook_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.notebook_editor())
        else {
            return;
        };
        let Some(v) = tab.notebook.as_ref() else {
            return;
        };
        let Some((menu, pos)) = v.menu else { return };
        let can = tab.editable();
        let i = v.selected;
        let cell = v.doc.cells.get(i);
        let has_outputs = cell.is_some_and(|c| !c.outputs().is_empty());
        let code = cell.is_some_and(|c| c.kind == Kind::Code);
        let range = v.range();
        let upper = range.start != 0;
        let lower = range.end < v.doc.cells.len();
        let sep = ("", "sep", "", false);
        let mut items = vec![];
        let salt = match menu {
            Menu::Toolbar | Menu::Settings => {
                let crumbs = (
                    if self.custom_setting("breadcrumbs.enabled", true) {
                        "✓ Breadcrumbs"
                    } else {
                        "Breadcrumbs"
                    },
                    "nb-breadcrumbs",
                    "",
                    true,
                );
                let numbers = (
                    if self.str_setting("notebook.lineNumbers", "off") == "on" {
                        "✓ Line Numbers"
                    } else {
                        "Line Numbers"
                    },
                    "nb-numbers",
                    "",
                    true,
                );
                items.push(("Customize Notebook Layout", "nb-customize", "", true));
                if menu == Menu::Toolbar {
                    items.extend([crumbs, numbers]);
                    if v.doc.cells.iter().any(|c| !c.outputs().is_empty()) {
                        items.push(sep);
                        items.push(("Clear All Outputs", "nb-clear-all", "", can));
                    }
                } else {
                    items.extend([
                        sep,
                        numbers,
                        crumbs,
                        ("Toggle Cell Toolbar Position", "nb-position", "", true),
                    ]);
                }
                "notebook-layout"
            }
            Menu::Cell => {
                let collapsed = cell.is_some_and(Cell::input_hidden);
                let output_collapsed = cell.is_some_and(Cell::output_hidden);
                items.extend([
                    (
                        if code { "Execute Cell" } else { "Render Cell" },
                        "nb-run",
                        "Ctrl+Enter",
                        can,
                    ),
                    ("Execute Above Cells", "nb-run-above", "", can && upper),
                    ("Execute Cell and Below", "nb-run-below", "", can),
                    sep,
                    ("Cut Cell", "nb-cut", "Ctrl+X", can),
                    ("Copy Cell", "nb-copy", "Ctrl+C", true),
                    (
                        "Paste Cell",
                        "nb-paste",
                        "Ctrl+V",
                        can && !self.notebooks.clipboard.is_empty(),
                    ),
                    ("Duplicate Cell", "nb-duplicate-down", "Shift+Alt+↓", can),
                    sep,
                    (
                        "Insert Code Cell Above",
                        "nb-code-above",
                        "Ctrl+Shift+Enter",
                        can,
                    ),
                    ("Insert Code Cell Below", "nb-code", "", can),
                    ("Insert Markdown Cell Below", "nb-markdown", "", can),
                    ("Move Cell Up", "nb-up", "Alt+↑", can && upper),
                    ("Move Cell Down", "nb-down", "Alt+↓", can && lower),
                    (
                        "Join with Previous Cell",
                        "nb-join-above",
                        "",
                        can && (upper || range.len() > 1),
                    ),
                    (
                        "Join with Next Cell",
                        "nb-join-below",
                        "",
                        can && (lower || range.len() > 1),
                    ),
                    ("Split Cell", "nb-split", "Ctrl+Shift+-", can),
                    sep,
                    ("Change Cell Language", "nb-language", "Ctrl+K M", can),
                    if code {
                        ("Change Cell to Markdown", "nb-as-markdown", "M", can)
                    } else {
                        ("Change Cell to Code", "nb-as-code", "Y", can)
                    },
                    if collapsed {
                        ("Expand Cell Input", "nb-show-input", "", can)
                    } else {
                        ("Collapse Cell Input", "nb-hide-input", "", can)
                    },
                ]);
                if has_outputs {
                    items.push(if output_collapsed {
                        ("Expand Cell Output", "nb-show-output", "", can)
                    } else {
                        ("Collapse Cell Output", "nb-hide-output", "", can)
                    });
                    items.push(("Clear Cell Outputs", "nb-clear", "Alt+Delete", can));
                }
                items.extend([sep, ("Delete Cell", "nb-delete", "Delete", can)]);
                "notebook-cell"
            }
            Menu::Output => {
                items.extend([
                    ("Copy Output", "nb-copy-output", "", has_outputs),
                    (
                        "Open Output in Text Editor",
                        "nb-open-output",
                        "",
                        has_outputs,
                    ),
                    sep,
                    ("Collapse Cell Output", "nb-hide-output", "", can),
                    ("Clear Cell Outputs", "nb-clear", "Alt+Delete", can),
                    ("Clear All Outputs", "nb-clear-all", "", can),
                ]);
                "notebook-output"
            }
        };
        let view = self.tabs[self.active_tab].notebook.as_mut().unwrap();
        if let Some(action) = controls::context_menu(
            ui,
            root,
            pos,
            salt,
            &items,
            std::mem::take(&mut view.menu_opening),
        ) {
            view.menu = None;
            view.focus = view.focused;
            if !action.is_empty() {
                self.book_action(ui.ctx(), action, None);
            }
            ui.ctx().request_repaint();
        }
    }
}
