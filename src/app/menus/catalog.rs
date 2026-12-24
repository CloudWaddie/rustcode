//! Menu labels and order. The same action IDs used by the palette resolve
//! user keybindings, including removals and multi-stroke bindings.
use super::*;

pub(super) fn width(name: &str) -> f32 {
    match name {
        "File" => 348.,
        "Edit" => 346.,
        "Selection" => 397.,
        "View" => 325.,
        "Go" => 356.,
        "Run" => 326.,
        "gear" | "Preferences" => 330.,
        "Themes" => 285.,
        "Appearance" => 332.,
        "Editor Layout" => 362.,
        "Terminal" => 365.,
        "Help" => 410.,
        "Switch Editor" => 402.,
        "Switch Group" => 352.,
        "Open Recent" => 321.,
        "Share" => 274.,
        "Profile" => 198.,
        "..." => 238.,
        _ => 232.,
    }
}

fn cmd(title: &str, id: &'static str, keys: &str) -> Item {
    Item::new(title, Action::Command(id), keys)
}
fn group(title: &str, id: &'static str) -> Item {
    Item::new(title, Action::Branch(id), "")
}
fn link(title: &str, url: &'static str) -> Item {
    Item::new(title, Action::Link(url), "")
}
fn sep() -> Item {
    Item::new("", Action::Separator, "").when(false)
}

impl VSCodeClone {
    pub(super) fn menu_items(&self, name: &str, ui: &Ui) -> Vec<Item> {
        let active = self.tabs.get(self.active_tab);
        let file = active.and_then(|t| t.path.as_ref());
        let editable = active.is_some_and(EditorTab::editable);
        let any_dirty = self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(EditorTab::dirty);
        let has_editor = active.is_some();
        let open = !self.scope.is_empty() || self.scope.multi();
        let wrapping = active.and_then(|t| t.viewport.wrap).unwrap_or_else(|| {
            self.str_setting("editor.wordWrap", if self.word_wrap { "on" } else { "off" }) != "off"
        });
        let command = |id: &'static str, label: &str| cmd(label, id, "");
        let ctrl_click = self.str_setting("editor.multiCursorModifier", "alt") == "ctrlCmd";
        let right = self.str_setting("workbench.sideBar.location", "left") == "right";
        let mut list = match name {
            "..." => titlebar::MENUS
                .iter()
                .skip(self.visible_menu_count)
                .map(|&n| group(n, n))
                .collect(),
            "File" => vec![
                cmd("&New Text File", "new", "Ctrl+N"),
                cmd("New &File...", "new-file", "Ctrl+Alt+Super+N"),
                cmd("New &Window", "new-window", "Ctrl+Shift+N"),
                group("New Window with &Profile", "Profile"),
                sep(),
                cmd("&Open File...", "open-file", "Ctrl+O"),
                cmd("Open Fol&der...", "open-folder", "Ctrl+K Ctrl+O"),
                command("open-workspace", "Open Workspace from File..."),
                group("Open &Recent", "Open Recent"),
                sep(),
                command("add-workspace-folder", "Add Folder to Workspace..."),
                command("save-workspace", "Save Workspace As...").when(open),
                command("duplicate-workspace", "Duplicate Workspace").when(open),
                sep(),
                cmd("&Save", "save", "Ctrl+S").when(editable),
                cmd("Save &As...", "save-as", "Ctrl+Shift+S").when(editable),
                cmd("Save A&ll", "save-all", "").when(any_dirty),
                sep(),
                group("Share", "Share"),
                sep(),
                command("auto-save", "A&uto Save").check(self.auto_save),
                group("Preferen&ces", "Preferences"),
                sep(),
                command("revert", "Revert File").when(editable && file.is_some()),
                cmd("Close &Editor", "close", "Ctrl+W").when(has_editor),
                cmd(
                    if self.scope.multi() {
                        "Close Workspace"
                    } else {
                        "Close Folder"
                    },
                    "close-folder",
                    "Ctrl+K F",
                )
                .when(open),
                cmd("Close Window", "close-window", "Alt+F4"),
                sep(),
                cmd("E&xit", "exit", "Ctrl+Q"),
            ],
            "Edit" => vec![
                cmd("&Undo", "undo", "Ctrl+Z").when(editable),
                cmd("&Redo", "redo", "Ctrl+Y").when(editable),
                sep(),
                cmd("Cu&t", "cut", "Ctrl+X").when(editable),
                cmd("&Copy", "copy", "Ctrl+C").when(has_editor),
                cmd("&Paste", "paste", "Ctrl+V").when(editable),
                sep(),
                cmd("&Find", "find", "Ctrl+F").when(has_editor),
                cmd("R&eplace", "replace", "Ctrl+H").when(editable),
                sep(),
                cmd("Find in Files", "search", "Ctrl+Shift+F"),
                cmd("Replace in Files", "replace-files", "Ctrl+Shift+H"),
                sep(),
                cmd("Toggle &Line Comment", "toggle-comment", "Ctrl+/").when(editable),
                cmd("Toggle &Block Comment", "block-comment", "Ctrl+Shift+A").when(editable),
                cmd("Emmet: Expand Abbreviation", "emmet", "Tab").when(editable),
            ],
            "Selection" => vec![
                cmd("Select &All", "select-all", "Ctrl+A").when(has_editor),
                cmd(
                    "&Expand Selection",
                    "expand-selection",
                    "Shift+Alt+RightArrow",
                )
                .when(editable),
                cmd(
                    "&Shrink Selection",
                    "shrink-selection",
                    "Shift+Alt+LeftArrow",
                )
                .when(editable),
                sep(),
                cmd("Copy Line &Up", "copy-line-up", "Ctrl+Shift+Alt+UpArrow").when(editable),
                cmd(
                    "Copy Line &Down",
                    "copy-line-down",
                    "Ctrl+Shift+Alt+DownArrow",
                )
                .when(editable),
                cmd("Move Line Up", "move-line-up", "Alt+UpArrow").when(editable),
                cmd("Move Line Down", "move-line-down", "Alt+DownArrow").when(editable),
                command("duplicate-selection", "Duplicate Selection").when(editable),
                sep(),
                cmd("Add Cursor Above", "add-cursor-above", "Shift+Alt+UpArrow").when(editable),
                cmd(
                    "Add Cursor Below",
                    "add-cursor-below",
                    "Shift+Alt+DownArrow",
                )
                .when(editable),
                cmd(
                    "Add Cursors to Line Ends",
                    "add-cursors-line-ends",
                    "Shift+Alt+I",
                )
                .when(editable),
                cmd("Add &Next Occurrence", "next-occurrence", "Ctrl+D").when(editable),
                command("previous-occurrence", "Add &Previous Occurrence").when(editable),
                cmd(
                    "Select All Occurrences",
                    "select-occurrences",
                    "Ctrl+Shift+L",
                )
                .when(editable),
                sep(),
                command(
                    "cursor-modifier",
                    if ctrl_click {
                        "Switch to Alt+Click for Multi-Cursor"
                    } else {
                        "Switch to Ctrl+Click for Multi-Cursor"
                    },
                ),
                command("column-mode", "Column Selection Mode")
                    .check(self.custom_setting("editor.columnSelection", false)),
            ],
            "View" => vec![
                cmd("&Command Palette...", "palette", "Ctrl+Shift+P"),
                command("view-picker", "&Open View..."),
                sep(),
                group("&Appearance", "Appearance"),
                group("Editor &Layout", "Editor Layout"),
                sep(),
                cmd("&Explorer", "explorer", "Ctrl+Shift+E"),
                cmd("&Search", "search", "Ctrl+Shift+F"),
                cmd("Source Con&trol", "source-control", "Ctrl+Shift+G"),
                cmd("&Run", "run", "Ctrl+Shift+D"),
                cmd("E&xtensions", "extensions", "Ctrl+Shift+X"),
                sep(),
                cmd("Chat", "focus-chat", "Ctrl+Alt+I"),
                cmd("Browser", "open-url", "Ctrl+Alt+/"),
                sep(),
                cmd("&Problems", "problems", "Ctrl+Shift+M"),
                cmd("Output", "output", "Ctrl+K Ctrl+H"),
                cmd("Debug Console", "console", "Ctrl+Shift+Y"),
                cmd("Terminal", "terminal-toggle", "Ctrl+\u{60}"),
                sep(),
                cmd("&Word Wrap", "word-wrap", "Alt+Z")
                    .check(wrapping)
                    .when(editable),
            ],
            "Go" => vec![
                cmd("&Back", "navigate-back", "Ctrl+Alt+-").when(
                    self.navigation_index > 0
                        || self
                            .navigation_history
                            .last()
                            .is_some_and(|(path, ..)| Some(path) != file),
                ),
                cmd("&Forward", "navigate-forward", "Ctrl+Shift+-")
                    .when(self.navigation_index + 1 < self.navigation_history.len() as isize),
                cmd("&Last Edit Location", "last-edit", "Ctrl+K Ctrl+Q")
                    .when(self.last_edit_location.is_some()),
                sep(),
                group("Switch &Editor", "Switch Editor"),
                group("Switch &Group", "Switch Group"),
                sep(),
                cmd("Go to &File...", "quick-open", "Ctrl+P"),
                cmd(
                    "Go to Symbol in Workspace...",
                    "go-workspace-symbol",
                    "Ctrl+T",
                ),
                sep(),
                cmd("Go to &Symbol in Editor...", "go-symbol", "Ctrl+Shift+O").when(editable),
                cmd("Go to &Definition", "go-definition", "F12").when(editable),
                command("go-declaration", "Go to Declaration").when(editable),
                command("go-type-definition", "Go to Type Definition").when(editable),
                cmd("Go to &Implementations", "go-implementation", "Ctrl+F12").when(editable),
                cmd("Go to &References", "find-references", "Shift+F12").when(editable),
                sep(),
                cmd("Go to Line/Column...", "go-line", "Ctrl+G").when(editable),
                cmd("Go to Bracket", "go-bracket", "Ctrl+Shift+\\").when(editable),
                sep(),
                cmd("&Next Problem", "next-problem", "F8"),
                cmd("&Previous Problem", "previous-problem", "Shift+F8"),
                sep(),
                cmd("Next Change", "next-change", "Alt+F3").when(file.is_some()),
                cmd("Previous Change", "previous-change", "Shift+Alt+F3").when(file.is_some()),
            ],
            "Run" => vec![
                cmd("&Start Debugging", "start-debugging", "F5"),
                cmd("&Run Without Debugging", "run-without-debugging", "Ctrl+F5"),
                cmd("Sto&p Debugging", "stop-debugging", "Shift+F5").when(self.debug_active),
                cmd("Restart Debugging", "restart-debugging", "Ctrl+Shift+F5")
                    .when(self.debug_active),
                sep(),
                command("launch-config", "Open Configurations")
                    .when(self.workspace.join(".vscode/launch.json").is_file()),
                command("launch-config", "&Add Configuration...").when(open),
                sep(),
                cmd("Step Over", "debug-next", "F10").when(self.debug_stopped),
                cmd("Step Into", "debug-step", "F11").when(self.debug_stopped),
                cmd("Step Out", "debug-finish", "Shift+F11").when(self.debug_stopped),
                if self.debug_active && !self.debug_stopped {
                    cmd("Pause", "debug-pause", "F6")
                } else {
                    cmd("Continue", "debug-continue", "F5").when(self.debug_stopped)
                },
                cmd("Run to Cursor", "run-to-cursor", "Ctrl+F10")
                    .when(self.debug_stopped && file.is_some()),
                sep(),
                cmd("Toggle &Breakpoint", "breakpoint", "F9").when(file.is_some()),
                group("New Breakpoint", "New Breakpoint"),
                sep(),
                command("enable-breakpoints", "Enable All Breakpoints"),
                command("disable-breakpoints", "Disable All Breakpoints"),
                command("remove-breakpoints", "Remove All Breakpoints"),
                sep(),
                command("debug-extensions", "Install Additional Debuggers..."),
            ],
            "Terminal" => vec![
                cmd("&New Terminal", "terminal", "Ctrl+Shift+\u{60}"),
                cmd("&Split Terminal", "terminal-split", "Ctrl+Shift+5")
                    .when(self.terminal_running()),
                cmd(
                    "New Terminal Window",
                    "external-terminal",
                    "Ctrl+Shift+Alt+\u{60}",
                )
                .when(!self.scope.is_empty()),
                sep(),
                command("run-task", "&Run Task..."),
                cmd("Run &Build Task...", "build-task", "Ctrl+Shift+B"),
                command("run-without-debugging", "Run Active File").when(file.is_some()),
                command("run-selection", "Run Selected Text").when(editable),
                sep(),
                command("show-task", "Show Running Tasks...")
                    .when(self.last_task_command.is_some() && self.terminal_running()),
                command("restart-task", "Restart Running Task...")
                    .when(self.last_task_command.is_some() && self.terminal_running()),
                command("stop-task", "Terminate Task...")
                    .when(self.last_task_command.is_some() && self.terminal_running()),
                sep(),
                command("configure-tasks", "&Configure Tasks...").when(open),
                command("default-build", "Configure Default Build Task...").when(open),
            ],
            "gear" | "Preferences" => {
                let mut out = Vec::new();
                if name == "gear" {
                    out.extend([cmd("Command Palette...", "palette", "Ctrl+Shift+P"), sep()]);
                }
                out.extend([
                    command("profiles", "&Profiles"),
                    cmd("&Settings", "settings", "Ctrl+,"),
                    cmd("&Extensions", "extensions", "Ctrl+Shift+X"),
                    cmd("&Keyboard Shortcuts", "keybindings", "Ctrl+K Ctrl+S"),
                    command(
                        "user-snippets",
                        if name == "gear" {
                            "Snippets"
                        } else {
                            "Configure Snippets"
                        },
                    ),
                    command("configure-tasks", "Tasks").when(open),
                    group("&Themes", "Themes"),
                ]);
                if name == "gear" {
                    out.push(group("Layout Density", "Density"));
                }
                out.extend([
                    sep(),
                    command("sync-settings", "Backup and Sync Settings..."),
                ]);
                if name != "gear" {
                    out.extend([
                        sep(),
                        command("online-settings", "&Online Services Settings"),
                    ]);
                }
                out
            }
            "Profile" => vec![command("profiles", "New Profile...")],
            "Share" => vec![Item::new(
                &format!("Export Profile ({})...", self.active_profile),
                Action::Command("export-profile"),
                "",
            )],
            "Open Recent" => {
                let mut out = vec![
                    cmd("Reopen Closed Editor", "reopen-closed", "Ctrl+Shift+T")
                        .when(!self.closed_files.is_empty()),
                    sep(),
                ];
                for paths in [&self.recent_workspaces, &self.recent_files] {
                    let mut any = false;
                    for path in paths
                        .iter()
                        .filter(|p| {
                            p.exists()
                                && (self.scope.recent_path() != Some(p.as_path())
                                    || p.is_dir()
                                    || p.extension().is_some_and(|x| x == "code-workspace"))
                        })
                        .take(10)
                    {
                        if file == Some(path) && active.is_some_and(EditorTab::replaceable) {
                            continue;
                        }
                        let mut item = Item::new("", Action::Recent(path.clone()), "");
                        item.title = path.display().to_string();
                        out.push(item);
                        any = true;
                    }
                    if any {
                        out.push(sep());
                    }
                }
                out.extend([
                    cmd("&More...", "recent", "Ctrl+R"),
                    sep(),
                    command("clear-recent", "Clear Recently Opened..."),
                ]);
                out
            }
            "Appearance" => vec![
                cmd("&Full Screen", "fullscreen", "F11")
                    .check(ui.input(|i| i.viewport().fullscreen.unwrap_or(false))),
                cmd("&Zen Mode", "toggle-zen", "Ctrl+K Z").check(self.zen_mode),
                command("toggle-centered", "&Centered Layout").check(self.centered_layout),
                sep(),
                command("menu-bar", "&Menu Bar")
                    .check(self.str_setting("window.menuBarVisibility", "classic") != "hidden"),
                cmd("&Primary Side Bar", "sidebar", "Ctrl+B").check(self.sidebar_visible),
                cmd("Secondary Side Bar", "chat", "Ctrl+Alt+B").check(self.chat_visible),
                command("toggle-statusbar", "Status Bar")
                    .check(self.custom_setting("workbench.statusBar.visible", true)),
                cmd("Panel", "panel", "Ctrl+J").check(self.panel_visible),
                sep(),
                command(
                    "move-sidebar",
                    if right {
                        "Move Primary Side Bar Left"
                    } else {
                        "Move Primary Side Bar Right"
                    },
                ),
                group("Activity Bar Position", "Activity Bar Position"),
                group("Panel Position", "Panel Position"),
                group("Align Panel", "Align Panel"),
                group("Tab Bar", "Tab Bar"),
                group("Editor Actions Position", "Editor Actions Position"),
                sep(),
                command("minimap", "Minimap").check(self.minimap_enabled),
                command("breadcrumbs", "Breadcrumbs")
                    .check(self.custom_setting("breadcrumbs.enabled", true)),
                command("sticky-scroll", "Sticky Scroll")
                    .check(self.custom_setting("editor.stickyScroll.enabled", true)),
                group("Render Whitespace", "Render Whitespace"),
                command("render-control", "Render Control Characters")
                    .check(self.custom_setting("editor.renderControlCharacters", true)),
                sep(),
                cmd("Zoom In", "zoom-in", "Ctrl+="),
                cmd("Zoom Out", "zoom-out", "Ctrl+-"),
                cmd("Reset Zoom", "zoom-reset", "Ctrl+NumPad0"),
            ],
            _ => self.menu_more(name),
        };
        for item in &mut list {
            if let Action::Command(id) = item.action {
                item.keys = self.bindings.menu_shortcut(id, &item.title, &item.keys);
            }
        }
        list
    }
    fn menu_more(&self, name: &str) -> Vec<Item> {
        let options = |key: &'static str, default: &str, items: &[(&str, &'static str)]| {
            let current = self.str_setting(key, default);
            items
                .iter()
                .map(|(title, val)| {
                    Item::new(title, Action::Setting(key, val), "").check(current == *val)
                })
                .collect::<Vec<_>>()
        };
        let active = self.tabs.get(self.active_tab);
        let can_copy = active
            .is_some_and(|tab| tab.path.is_some() && !tab.dirty() && tab.diff_original.is_none());
        use groups::Direction::*;
        let neighbor = |d| self.grid.neighbor(d).is_some();
        match name {
            "Editor Layout" => vec![
                cmd("Split &Up", "split-editor-up", "Ctrl+K Ctrl+\\"),
                cmd("Split &Down", "split-editor-down", ""),
                cmd("Split &Left", "split-editor-left", ""),
                cmd("Split &Right", "split-editor-right", ""),
                sep(),
                cmd(
                    if active.is_some_and(|t| t.pair.is_some()) {
                        "Join in Group"
                    } else {
                        "Split in Group"
                    },
                    "pair-toggle",
                    "Ctrl+K Ctrl+Shift+\\",
                ),
                sep(),
                cmd("Move Editor into New Window", "move-window", "").when(can_copy),
                cmd("Copy Editor into New Window", "copy-window", "Ctrl+K O").when(can_copy),
                sep(),
                cmd("&Single", "single", ""),
                cmd("Two &Columns", "columns", ""),
                cmd("Three Columns", "three-columns", ""),
                cmd("Two &Rows", "rows", ""),
                cmd("Three Rows", "three-rows", ""),
                cmd("Grid (2x2)", "grid", ""),
                cmd("Two Rows Right", "rows-right", ""),
                cmd("Two Columns Bottom", "columns-bottom", ""),
                sep(),
                cmd("&Flip Layout", "toggle-editor-layout", "Shift+Alt+0"),
            ],
            "Switch Editor" => vec![
                cmd("&Next Editor", "next-editor", "Ctrl+PageDown"),
                cmd("&Previous Editor", "previous-editor", "Ctrl+PageUp"),
                sep(),
                cmd("&Next Used Editor", "next-used", ""),
                cmd("&Previous Used Editor", "previous-used", ""),
                sep(),
                cmd(
                    "&Next Editor in Group",
                    "next-in-group",
                    "Ctrl+K Ctrl+PageDown",
                ),
                cmd(
                    "&Previous Editor in Group",
                    "previous-in-group",
                    "Ctrl+K Ctrl+PageUp",
                ),
                sep(),
                cmd("&Next Used Editor in Group", "next-used", ""),
                cmd("&Previous Used Editor in Group", "previous-used", ""),
            ],
            "Switch Group" => vec![
                cmd("Group &1", "group-one", "Ctrl+1"),
                cmd("Group &2", "group-two", "Ctrl+2"),
                cmd("Group &3", "group-three", "Ctrl+3").when(self.grid.len() >= 2),
                cmd("Group &4", "group-four", "Ctrl+4").when(self.grid.len() >= 3),
                cmd("Group &5", "group-five", "Ctrl+5").when(self.grid.len() >= 4),
                sep(),
                cmd("&Next Group", "next-group", "").when(self.grid.split()),
                cmd("&Previous Group", "previous-group", "").when(self.grid.split()),
                sep(),
                cmd("Group &Left", "focus-group-left", "Ctrl+K Ctrl+LeftArrow")
                    .when(neighbor(Left)),
                cmd(
                    "Group &Right",
                    "focus-group-right",
                    "Ctrl+K Ctrl+RightArrow",
                )
                .when(neighbor(Right)),
                cmd("Group &Above", "focus-group-up", "Ctrl+K Ctrl+UpArrow").when(neighbor(Up)),
                cmd("Group &Below", "focus-group-down", "Ctrl+K Ctrl+DownArrow")
                    .when(neighbor(Down)),
            ],
            "Help" => vec![
                cmd("&Welcome", "welcome", ""),
                cmd("Show All &Commands", "palette", "Ctrl+Shift+P"),
                link("&Documentation", "https://code.visualstudio.com/docs"),
                cmd("Editor Playground", "playground", ""),
                cmd("Open Walkthrough...", "open-walkthrough", ""),
                link(
                    "Show &Release Notes",
                    "https://github.com/CloudWaddie/rustcode/releases",
                ),
                link(
                    "Get Started with Accessibility Features",
                    "https://code.visualstudio.com/docs/configure/accessibility/accessibility",
                ),
                cmd("Ask @vscode", "ask-vscode", ""),
                sep(),
                Item::new(
                    "&Keyboard Shortcuts Reference",
                    Action::Link(
                        "https://code.visualstudio.com/shortcuts/keyboard-shortcuts-linux.pdf",
                    ),
                    "Ctrl+K Ctrl+R",
                ),
                link(
                    "&Video Tutorials",
                    "https://code.visualstudio.com/docs/getstarted/introvideos",
                ),
                link(
                    "Tips and Tricks",
                    "https://code.visualstudio.com/docs/getstarted/tips-and-tricks",
                ),
                sep(),
                link("Join Us on YouTube", "https://www.youtube.com/@code"),
                link(
                    "Search Feature Requests",
                    "https://github.com/CloudWaddie/rustcode/issues",
                ),
                link(
                    "&Report Issue",
                    "https://github.com/CloudWaddie/rustcode/issues/new",
                ),
                sep(),
                link(
                    "View &License",
                    "https://github.com/CloudWaddie/rustcode#license",
                ),
                link(
                    "Privacy Statement",
                    "https://privacy.microsoft.com/privacystatement",
                ),
                sep(),
                cmd("Toggle Developer Tools", "developer-tools", ""),
                cmd("Open Process Explorer", "process-explorer", ""),
                sep(),
                cmd("&About", "about", ""),
            ],
            "New Breakpoint" => vec![
                cmd("Conditional Breakpoint...", "conditional-breakpoint", "")
                    .when(active.and_then(|t| t.path.as_ref()).is_some()),
                cmd("Function Breakpoint...", "add-function-breakpoint", ""),
            ],
            "Themes" => vec![
                cmd("&Color Theme", "select-theme", "Ctrl+K Ctrl+T"),
                group("&File Icon Theme", "File Icon Theme"),
                cmd("&Product Icon Theme", "product-icons", "").when(false),
            ],
            "File Icon Theme" => options(
                "workbench.iconTheme",
                "vs-seti",
                &[("Seti (Visual Studio Code)", "vs-seti"), ("None", "none")],
            ),
            "Activity Bar Position" => options(
                "workbench.activityBar.location",
                "default",
                &[
                    ("&Default", "default"),
                    ("&Top", "top"),
                    ("&Bottom", "bottom"),
                    ("&Hidden", "hidden"),
                ],
            ),
            "Panel Position" => options(
                "workbench.panel.defaultLocation",
                "bottom",
                &[
                    ("&Bottom", "bottom"),
                    ("&Left", "left"),
                    ("&Right", "right"),
                    ("&Top", "top"),
                ],
            ),
            "Align Panel" => options(
                "workbench.panel.alignment",
                "center",
                &[
                    ("&Left", "left"),
                    ("&Right", "right"),
                    ("&Center", "center"),
                    ("&Justify", "justify"),
                ],
            ),
            "Tab Bar" => options(
                "workbench.editor.showTabs",
                "multiple",
                &[
                    ("&Multiple Tabs", "multiple"),
                    ("&Single Tab", "single"),
                    ("&Hidden", "none"),
                ],
            ),
            "Editor Actions Position" => options(
                "workbench.editor.editorActionsLocation",
                "default",
                &[("&Default", "default"), ("&Hidden", "hidden")],
            ),
            "Render Whitespace" => options(
                "editor.renderWhitespace",
                "selection",
                &[
                    ("&None", "none"),
                    ("&Boundary", "boundary"),
                    ("&Selection", "selection"),
                    ("&Trailing", "trailing"),
                    ("&All", "all"),
                ],
            ),
            "Density" => options(
                "workbench.layoutDensity",
                "default",
                &[("&Default", "default"), ("&Compact", "compact")],
            ),
            _ => Vec::new(),
        }
    }
}
