//! Command Palette registry. Keep each displayed command tied to an executable action.
use super::*;

pub(super) const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "Developer: Inspect Editor Tokens and Scopes",
        "inspect-tokens",
        "",
    ),
    ("Developer: Restart Language Server", "lsp-restart", ""),
    ("Diff Editor: Go to Next Change", "diff-next", "Alt+F5"),
    (
        "Diff Editor: Go to Previous Change",
        "diff-prev",
        "Shift+Alt+F5",
    ),
    (
        "Diff Editor: Open Accessible Diff Viewer",
        "diff-review",
        "F7",
    ),
    (
        "Diff Editor: Toggle Collapse Unchanged Regions",
        "diff-fold",
        "",
    ),
    (
        "Diff Editor: Toggle Ignore Trim Whitespace",
        "diff-space",
        "",
    ),
    ("Diff Editor: Show Inline", "diff-inline", ""),
    ("Diff Editor: Show Side by Side", "diff-side", ""),
    ("Diff Editor: Swap Left and Right Side", "diff-swap", ""),
    ("Accounts: Manage Accounts", "accounts", ""),
    (
        "Add Cursor Above",
        "add-cursor-above",
        if cfg!(target_os = "linux") {
            "Shift+Alt+↑"
        } else {
            "Ctrl+Alt+↑"
        },
    ),
    (
        "Add Cursor Below",
        "add-cursor-below",
        if cfg!(target_os = "linux") {
            "Shift+Alt+↓"
        } else {
            "Ctrl+Alt+↓"
        },
    ),
    (
        "Add Selection To Next Find Match",
        "next-occurrence",
        "Ctrl+D",
    ),
    (
        "Add Selection To Previous Find Match",
        "previous-occurrence",
        "",
    ),
    (
        "Move Last Selection To Next Find Match",
        "skip-occurrence",
        "Ctrl+K Ctrl+D",
    ),
    (
        "Move Last Selection To Previous Find Match",
        "skip-back-occurrence",
        "",
    ),
    (
        "Select All Occurrences of Find Match",
        "select-occurrences",
        "Ctrl+Shift+L",
    ),
    ("Undo Cursor", "undo-cursor", "Ctrl+U"),
    ("Add Cursors to Bottom", "add-cursors-bottom", ""),
    (
        "Add Cursors to Line Ends",
        "add-cursors-line-ends",
        "Shift+Alt+I",
    ),
    ("Add Cursors to Top", "add-cursors-top", ""),
    ("Add Function Breakpoint", "add-function-breakpoint", ""),
    ("Add Line Comment", "add-comment", "Ctrl+K Ctrl+C"),
    ("Bookmarks: Clear All", "bookmark-clear", ""),
    ("Bookmarks: Jump to Next", "bookmark-next", ""),
    ("Bookmarks: Toggle", "bookmark-toggle", ""),
    ("Show Hover", "show-hover", "Ctrl+K Ctrl+I"),
    (
        "Trigger Parameter Hints",
        "trigger-parameter-hints",
        "Ctrl+Shift+Space",
    ),
    ("Trigger Suggest", "trigger-suggest", "Ctrl+Space"),
    ("Trigger Inline Suggestion", "inline-trigger", "Alt+\\"),
    ("Show Previous Inline Suggestion", "inline-prev", "Alt+["),
    ("Show Next Inline Suggestion", "inline-next", "Alt+]"),
    ("Accept Inline Suggestion", "inline-accept", "Tab"),
    (
        "Accept Next Word Of Inline Suggestion",
        "inline-word",
        "Ctrl+Right",
    ),
    ("Hide Inline Suggestion", "inline-hide", "Escape"),
    ("Undo", "undo", "Ctrl+Z"),
    ("Redo", "redo", "Ctrl+Y"),
    ("Change End of Line Sequence", "eol", ""),
    ("Change File Encoding", "encoding", ""),
    ("Change Tab Display Size", "tab-width", ""),
    ("Detect Indentation from Content", "indent-detect", ""),
    ("Indent Using Spaces", "use-spaces", ""),
    ("Indent Using Tabs", "use-tabs", ""),
    ("Change Language Mode", "language-mode", "Ctrl+K M"),
    ("Chat: Open Chat", "focus-chat", "Ctrl+Alt+I"),
    (
        "Cloud Changes: Resume Latest Changes",
        "cloud-changes-resume",
        "",
    ),
    (
        "Cloud Changes: Store Working Changes",
        "cloud-changes-store",
        "",
    ),
    (
        "Codespaces: Connect to GitHub Codespace",
        "remote-window",
        "",
    ),
    ("Comments: Add Comment on Current Line", "comment-add", ""),
    ("Convert Indentation to Spaces", "indentation-spaces", ""),
    ("Convert Indentation to Tabs", "indentation-tabs", ""),
    (
        "Copilot: Configure AI Model / Sign In",
        "copilot-config",
        "",
    ),
    ("Copy GitHub Permalink", "copy-github-permalink", ""),
    (
        "Copy Line Down",
        "copy-line-down",
        if cfg!(target_os = "linux") {
            "Ctrl+Shift+Alt+↓"
        } else {
            "Shift+Alt+↓"
        },
    ),
    (
        "Copy Line Up",
        "copy-line-up",
        if cfg!(target_os = "linux") {
            "Ctrl+Shift+Alt+↑"
        } else {
            "Shift+Alt+↑"
        },
    ),
    ("Delete Line", "delete-line", "Ctrl+Shift+K"),
    ("Dev Containers: Reopen in Container", "remote-window", ""),
    ("Developer: Open Process Explorer", "process-explorer", ""),
    ("Developer: Reload Window", "reload", "Ctrl+Shift+R"),
    ("Developer: Show Logs...", "show-logs", ""),
    ("Developer: Startup Performance", "startup-performance", ""),
    ("Developer: Toggle Screencast Mode", "screencast-mode", ""),
    ("Edit: Trim Trailing Whitespace", "trim-whitespace", ""),
    ("Editor Inline Chat: Start (Ctrl+I)", "inline-chat", ""),
    ("File: Close Editor", "close", "Ctrl+W"),
    ("File: Copy Path of Active File", "copy-path", "Ctrl+Alt+C"),
    (
        "File: Copy Relative Path of Active File",
        "relative-path",
        "Ctrl+Shift+Alt+C",
    ),
    ("File: New File...", "new-file", ""),
    ("File: New Text File", "new", "Ctrl+N"),
    ("File: Open File...", "open-file", "Ctrl+O"),
    ("File: Open Folder...", "open-folder", ""),
    ("Git: Clone", "git-clone", ""),
    ("File: Open Recent...", "recent", "Ctrl+R"),
    ("File: Reopen Closed Editor", "reopen-closed", ""),
    ("File: Reveal Active File in Explorer View", "reveal", ""),
    ("File: Revert File", "revert", ""),
    ("File: Save", "save", "Ctrl+S"),
    ("File: Save All", "save-all", "Ctrl+K S"),
    ("File: Save As...", "save-as", "Ctrl+Shift+S"),
    ("Find", "find", "Ctrl+F"),
    ("Fold", "fold", "Ctrl+Shift+["),
    ("Fold All", "fold-all", "Ctrl+K Ctrl+0"),
    ("Format Document", "format-document", "Ctrl+Shift+I"),
    ("Git: Abort Rebase", "git-rebase-abort", ""),
    ("Git: Checkout to...", "git-checkout", ""),
    ("Git: Cherry Pick...", "git-cherry-pick", ""),
    ("Git: Create Branch...", "git-create-branch", ""),
    ("Git: Merge...", "git-merge", ""),
    ("Git: Discard Changes", "git-discard", ""),
    ("Git: Publish Branch...", "git-publish", ""),
    ("Git: Stage Changes", "git-stage", ""),
    ("Git: Unstage Changes", "git-unstage", ""),
    ("Git: Commit (Amend)", "git-amend", ""),
    ("Git: Continue Rebase", "git-rebase-continue", ""),
    ("Git: Open Staged Changes", "git-open-staged", ""),
    ("Git: Open Changes", "git-open-changes", ""),
    ("Git: Pop Stash", "git-pop-stash", ""),
    ("Git: Rebase Branch...", "git-rebase", ""),
    ("Git: Show Commit Graph", "git-log-graph", ""),
    ("Git: Commit", "git-commit", ""),
    ("Git: Commit All", "git-commit-all", ""),
    ("Git: Fetch", "git-fetch", ""),
    ("Git: Pull", "git-pull", ""),
    ("Git: Push", "git-push", ""),
    ("Git: Sync", "git-sync", ""),
    ("Git: Stage All Changes", "git-stage-all", ""),
    ("Git: Stash", "git-stash", ""),
    ("Git: Unstage All Changes", "git-unstage-all", ""),
    ("Git: Update Submodules", "git-submodule-update", ""),
    ("Git: Open All Changes", "multi-diff-editor", ""),
    ("Go to Bracket", "go-bracket", "Ctrl+Shift+\\"),
    ("Go to Definition", "go-definition", "F12"),
    ("Go to File...", "quick-open", "Ctrl+P"),
    ("Go to Implementation", "go-implementation", "Ctrl+F12"),
    ("Go to Line/Column...", "go-line", "Ctrl+G"),
    ("Go to Symbol in Editor...", "go-symbol", "Ctrl+Shift+O"),
    (
        "Go to Symbol in Workspace...",
        "go-workspace-symbol",
        "Ctrl+T",
    ),
    ("Go to Type Definition", "go-type-definition", ""),
    ("Help: About", "about", ""),
    ("Help: Report Issue...", "report-issue", ""),
    ("Help: Welcome", "welcome", ""),
    (
        "Interactive Window: Create Interactive Window",
        "interactive-window",
        "",
    ),
    ("Local History: Find Entry to Restore", "local-history", ""),
    (
        "Local History: Restore Latest Snapshot",
        "local-history-restore",
        "",
    ),
    ("Image Preview: Select Zoom Level", "image-select-zoom", ""),
    ("Image Preview: Zoom In", "image-zoom-in", ""),
    ("Image Preview: Zoom Out", "image-zoom-out", ""),
    ("View: Reopen Editor With...", "reopen-editor", ""),
    ("Markdown: Configure Frontmatter Visibility", "md-front", ""),
    ("Markdown: Refresh Preview", "md-refresh", ""),
    ("Markdown: Open Locked Preview to the Side", "md-locked", ""),
    ("Markdown: Open Source File", "md-source", ""),
    ("Markdown: Toggle Preview Locking", "md-lock", ""),
    ("Markdown: Toggle Preview", "md-toggle", "Ctrl+Shift+V"),
    ("Markdown: Open Preview", "markdown-preview", "Ctrl+Shift+V"),
    ("Markdown: Open Preview to the Side", "md-side", "Ctrl+K V"),
    ("MCP: List Servers", "mcp-list", ""),
    (
        "MCP: Open Workspace Configuration (.vscode/mcp.json)",
        "mcp-open-config",
        "",
    ),
    ("Merge Editor: Open 3-Way Merge Editor", "merge-editor", ""),
    ("Move Line Down", "move-line-down", "Alt+↓"),
    ("Move Line Up", "move-line-up", "Alt+↑"),
    (
        "Peek Definition",
        "peek-definition",
        if cfg!(target_os = "linux") {
            "Ctrl+Shift+F10"
        } else {
            "Alt+F12"
        },
    ),
    ("Peek Type Definition", "peek-type", ""),
    ("Peek Implementations", "peek-implementation", ""),
    ("Go to References", "find-references", "Shift+F12"),
    (
        "References: Find All Implementations",
        "all-implementations",
        "",
    ),
    ("Preferences: File Icon Theme", "select-icons", ""),
    ("Preferences: Product Icon Theme", "product-icons", ""),
    ("Preferences: Color Theme", "select-theme", "Ctrl+K Ctrl+T"),
    (
        "Preferences: Open Default Keyboard Shortcuts (JSON)",
        "default-keybindings-json",
        "",
    ),
    (
        "Preferences: Open Keyboard Shortcuts",
        "keybindings",
        "Ctrl+K Ctrl+S",
    ),
    (
        "Preferences: Open Keyboard Shortcuts (JSON)",
        "keybindings-json",
        "",
    ),
    ("Preferences: Open Settings", "settings", "Ctrl+,"),
    (
        "Preferences: Open User Settings (JSON)",
        "settings-json",
        "",
    ),
    (
        "Preferences: Open Workspace Settings (JSON)",
        "workspace-json",
        "",
    ),
    ("Profiles: Switch Profile...", "profiles", ""),
    (
        "References: Find All References",
        "all-references",
        "Shift+Alt+F12",
    ),
    ("References: Show Call Hierarchy", "call-hierarchy", ""),
    ("References: Show Type Hierarchy", "type-hierarchy", ""),
    ("Remote-SSH: Connect to Host...", "remote-window", ""),
    ("Rename Symbol", "rename-symbol", "F2"),
    ("Quick Fix...", "quick-fix", "Ctrl+."),
    ("Refactor...", "code-refactor", "Ctrl+Shift+R"),
    ("Source Action...", "source-action", ""),
    ("Organize Imports", "organize-imports", "Shift+Alt+O"),
    ("Fix All", "code-fix-all", ""),
    ("Replace", "replace", "Ctrl+H"),
    (
        "Run: Run Without Debugging",
        "run-without-debugging",
        "Ctrl+F5",
    ),
    ("Run: Start Debugging", "start-debugging", "F5"),
    ("Debug: Continue", "debug-continue", "F5"),
    ("Debug: Pause", "debug-pause", "F6"),
    ("Debug: Step Over", "debug-next", "F10"),
    ("Debug: Step Into", "debug-step", "F11"),
    ("Debug: Step Out", "debug-finish", "Shift+F11"),
    ("Debug: Restart", "restart-debugging", "Ctrl+Shift+F5"),
    ("Debug: Stop", "stop-debugging", "Shift+F5"),
    ("Debug: Run to Cursor", "run-to-cursor", "Ctrl+F10"),
    ("Debug: Open launch.json", "launch-config", ""),
    ("Debug: Add Watch", "add-watch", ""),
    (
        "Debug: Add Conditional Breakpoint…",
        "conditional-breakpoint",
        "",
    ),
    ("Debug: Disable All Breakpoints", "disable-breakpoints", ""),
    ("Debug: Enable All Breakpoints", "enable-breakpoints", ""),
    ("Debug: Remove All Breakpoints", "remove-breakpoints", ""),
    ("Debug: Toggle Breakpoint", "breakpoint", "F9"),
    ("Search Editor: Open New Search Editor", "search-editor", ""),
    ("Search: Find in Files", "search", "Ctrl+Shift+F"),
    ("Search: Replace in Files", "replace-files", "Ctrl+Shift+H"),
    ("Selection: Select Line", "select-line", ""),
    ("Settings Sync: Pull from Cloud", "sync-pull", ""),
    ("Settings Sync: Sync Now", "sync-push", ""),
    ("Snippets: Insert Snippet", "insert-snippet", ""),
    ("Snippets: Configure User Snippets", "user-snippets", ""),
    ("Tasks: Run Build Task", "build-task", "Ctrl+Shift+B"),
    ("Tasks: Configure Task", "configure-tasks", ""),
    ("Tasks: Configure Default Build Task", "default-build", ""),
    ("Tasks: Configure Default Test Task", "default-test", ""),
    ("Tasks: Rerun Last Task", "rerun-task", ""),
    ("Tasks: Restart Running Task", "restart-task", ""),
    ("Tasks: Show Running Tasks", "show-task", ""),
    ("Tasks: Terminate Task", "stop-task", ""),
    ("Tasks: Run Task", "run-task", ""),
    ("Tasks: Run Test Task", "test-task", ""),
    (
        "Notifications: Show Notifications",
        "notice-show",
        "ctrl+k ctrl+shift+n",
    ),
    ("Notifications: Hide Notifications", "notice-hide", ""),
    ("Notifications: Toggle Notifications", "notice-toggle", ""),
    (
        "Notifications: Hide Notification Toasts",
        "notice-hide-toasts",
        "",
    ),
    ("Notifications: Clear All Notifications", "notice-clear", ""),
    (
        "Notifications: Toggle Do Not Disturb Mode",
        "notice-dnd",
        "",
    ),
    (
        "Notifications: Accept Notification Primary Action",
        "notice-accept",
        "",
    ),
    ("Terminal: Clear", "terminal-clear", ""),
    ("Terminal: Create New Terminal", "terminal", ""),
    (
        "Terminal: Focus Next Terminal in Terminal Group",
        "terminal-pane-next",
        "alt+right",
    ),
    (
        "Terminal: Focus Previous Terminal in Terminal Group",
        "terminal-pane-prev",
        "alt+left",
    ),
    (
        "Terminal: Resize Terminal Left",
        "terminal-resize-left",
        "ctrl+shift+left",
    ),
    (
        "Terminal: Resize Terminal Right",
        "terminal-resize-right",
        "ctrl+shift+right",
    ),
    ("Terminal: Join Terminals...", "terminal-join", ""),
    ("Terminal: Unsplit Terminal", "terminal-unsplit", ""),
    ("Terminal: Kill All Terminals", "terminal-kill-all", ""),
    ("Terminal: Rename...", "terminal-rename", ""),
    (
        "Terminal: Focus Next Terminal Group",
        "terminal-next",
        "Ctrl+PageDown",
    ),
    (
        "Terminal: Focus Previous Terminal Group",
        "terminal-previous",
        "Ctrl+PageUp",
    ),
    (
        "Terminal: Kill the Active Terminal Instance",
        "terminal-kill",
        "",
    ),
    (
        "Terminal: Open New External Terminal",
        "external-terminal",
        "",
    ),
    ("Terminal: Restart", "terminal-restart", ""),
    ("Terminal: Select Default Profile", "terminal-profile", ""),
    ("Terminal: Split Terminal", "terminal-split", ""),
    ("Testing: Focus on Test Explorer View", "testing-view", ""),
    ("Testing: Run All Tests", "testing-run-all", "Ctrl+; A"),
    ("Testing: Run Test at Cursor", "testing-current", "Ctrl+; C"),
    (
        "Testing: Run Tests in Current File",
        "testing-file",
        "Ctrl+; F",
    ),
    (
        "Testing: Debug All Tests",
        "testing-debug-all",
        "Ctrl+; Ctrl+A",
    ),
    (
        "Testing: Debug Test at Cursor",
        "testing-debug-current",
        "Ctrl+; Ctrl+C",
    ),
    (
        "Testing: Debug Tests in Current File",
        "testing-debug-file",
        "Ctrl+; Ctrl+F",
    ),
    (
        "Testing: Rerun Failed Tests",
        "testing-rerun-failed",
        "Ctrl+; E",
    ),
    ("Testing: Rerun Last Run", "testing-rerun", "Ctrl+; L"),
    (
        "Testing: Cancel Test Run",
        "testing-cancel",
        "Ctrl+; Ctrl+X",
    ),
    ("Testing: Refresh Tests", "testing-refresh", "Ctrl+; Ctrl+R"),
    (
        "Testing: Show Output for Last Run",
        "testing-last-output",
        "Ctrl+; Ctrl+O",
    ),
    ("Testing: Show Test Results", "testing-show-results", ""),
    ("Testing: Clear All Results", "testing-clear", ""),
    ("Testing: Collapse All Tests", "testing-collapse", ""),
    ("Testing: Reveal Test in Test Explorer", "testing-goto", ""),
    (
        "Testing: Go to Next Test Failure",
        "testing-next-failure",
        "",
    ),
    (
        "Testing: Go to Previous Test Failure",
        "testing-prev-failure",
        "",
    ),
    ("Remove Line Comment", "remove-comment", "Ctrl+K Ctrl+U"),
    ("Toggle Block Comment", "block-comment", "Ctrl+Shift+A"),
    ("Toggle Line Comment", "toggle-comment", "Ctrl+/"),
    ("Unfold", "unfold", "Ctrl+Shift+]"),
    ("Unfold All", "unfold-all", "Ctrl+K Ctrl+J"),
    ("View: Close All Editors", "close-all", ""),
    ("View: Close Editors to the Right", "close-right", ""),
    ("View: Close Other Editors", "close-others", ""),
    ("View: Close Saved Editors", "close-saved", "Ctrl+K U"),
    ("View: Customize Layout...", "customize-layout", ""),
    ("View: Focus Explorer", "explorer", "Ctrl+Shift+E"),
    ("View: Focus Extensions", "extensions", "Ctrl+Shift+X"),
    ("View: Focus Run and Debug", "run", "Ctrl+Shift+D"),
    ("View: Focus Search", "search", "Ctrl+Shift+F"),
    (
        "View: Focus Source Control",
        "source-control",
        "Ctrl+Shift+G",
    ),
    ("View: Keep Editor", "keep-open", "Ctrl+K Enter"),
    ("View: Navigate Back", "navigate-back", "Alt+←"),
    ("View: Navigate Forward", "navigate-forward", "Alt+→"),
    ("View: Open Active File in Hex Editor", "hex-editor", ""),
    ("View: Open View...", "view-picker", ""),
    ("View: Pin Editor", "pin", "Ctrl+K Shift+Enter"),
    ("View: Reset View Locations", "reset-layout", ""),
    ("View: Reset Zoom", "zoom-reset", ""),
    ("View: Split Editor", "split-editor", "Ctrl+\\"),
    ("View: Toggle Activity Bar Visibility", "activity-bar", ""),
    ("View: Toggle Breadcrumbs", "breadcrumbs", ""),
    ("View: Toggle Centered Layout", "toggle-centered", ""),
    ("View: Toggle Chat", "chat", ""),
    ("View: Toggle Full Screen", "fullscreen", "F11"),
    (
        "View: Toggle Locked Scrolling Across Editors",
        "toggle-scroll-lock",
        "",
    ),
    ("View: Toggle Minimap", "minimap", ""),
    ("View: Toggle Panel", "panel", "Ctrl+J"),
    ("View: Toggle Primary Side Bar", "sidebar", "Ctrl+B"),
    ("View: Toggle Render Whitespace", "whitespace", ""),
    (
        "View: Toggle Secondary Side Bar Visibility",
        "chat",
        "Ctrl+Alt+B",
    ),
    ("View: Toggle Status Bar Visibility", "toggle-statusbar", ""),
    ("View: Toggle Terminal", "terminal-toggle", "Ctrl+`"),
    ("View: Toggle Word Wrap", "word-wrap", "Alt+Z"),
    ("View: Toggle Zen Mode", "toggle-zen", "Ctrl+K Z"),
    ("View: Zoom In", "zoom-in", "Ctrl+="),
    ("View: Zoom Out", "zoom-out", "Ctrl+-"),
    ("Welcome: Open Walkthrough...", "open-walkthrough", ""),
    (
        "Workspaces: Add Folder to Workspace...",
        "add-workspace-folder",
        "",
    ),
    ("Workspaces: Manage Workspace Trust", "trust", ""),
    (
        "Workspaces: Open Workspace from File...",
        "open-workspace",
        "",
    ),
    ("Workspaces: Save Workspace As...", "save-workspace", ""),
];

impl VSCodeClone {
    pub(super) fn run_command(&mut self, ui: &mut Ui, action: &str) {
        if action.starts_with("notice-") {
            self.notification_action(action);
            return;
        }
        if action.starts_with("nb-") {
            self.book_action(ui.ctx(), action, None);
            return;
        }
        if gallery::COMMANDS.iter().any(|entry| entry.2 == action) {
            self.extension_action(ui.ctx(), action);
            return;
        }
        if let Some(command) = action.strip_prefix("extension-command:") {
            if !self.workspace_trusted {
                self.trust_dialog_open = true;
                return;
            }
            if !self.extension_host.execute_command(command) {
                self.notify(format!("Extension command unavailable: {command}"));
            }
            return;
        }
        if !self.workspace_trusted
            && ((action.starts_with("git-") && action != "git-clone")
                || matches!(
                    action,
                    "tasks-build"
                        | "build-task"
                        | "testing-run-all"
                        | "run-without-debugging"
                        | "start-debugging"
                        | "mcp-list"
                ))
        {
            self.trust_dialog_open = true;
            return;
        }
        match action {
            id if id.starts_with("diff-") => self.diff_action(id),
            id if id.starts_with("inline-") && id != "inline-chat" => self.inline_action(id),
            "show-hover" => {
                if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) {
                    self.editor_focus_request = true;
                    self.hover.request(tab.view_id);
                }
            }
            "trigger-parameter-hints" => {
                self.editor_focus_request = true;
                self.parameter_hints.invoke();
            }
            "trigger-suggest" => {
                self.editor_focus_request = true;
                self.suggest.trigger();
            }
            "undo" | "redo" => self.step_history(action == "redo"),
            "accounts" => {
                self.accounts_menu_open = true;
                self.mark_popup_open(ui.ctx());
            }
            "new-file" => self.show_new_file(),
            "go-bracket" => self.go_to_bracket(),
            "go-line" => self.show_picker(":"),
            "go-symbol" => self.show_picker("@"),
            "go-workspace-symbol" => self.show_picker("#"),
            "recent" => self.show_recent(),
            "workspace-json" => self.open_settings_json(true),
            id if groups::COMMANDS.iter().any(|c| c.2 == id) => self.run_group_action(id),
            "terminal-toggle" => self.toggle_terminal_panel(ui.ctx()),
            "breadcrumbs" => {
                let key = "breadcrumbs.enabled";
                self.custom_settings
                    .insert(key.into(), !self.custom_setting(key, true));
                self.save_user_settings();
            }
            "activity-bar" => {
                self.apply_layout_action(customize::LayoutAction::ActivityBar, ui.ctx())
            }
            "reset-layout" => self.reset_layout(),
            "view-picker" => self.show_picker(">View: "),
            "pin" => self.pin_tab(self.active_tab),
            "keep-open" => {
                if let Some(t) = self.tabs.get_mut(self.active_tab) {
                    t.preview = false;
                }
            }
            "close-saved" => {
                self.close_queue = self
                    .tabs
                    .iter()
                    .chain(self.grid.other_tabs())
                    .filter(|t| !t.pinned && !t.dirty())
                    .map(|t| t.view_id)
                    .collect();
                self.continue_closing();
            }
            "navigate-back" => self.navigate_history(-1),
            "navigate-forward" => self.navigate_history(1),
            "whitespace" => {
                self.render_whitespace = !self.render_whitespace;
                self.save_user_settings();
            }
            "replace-files" => self.show_search(true),
            "replace" => self.begin_find(true),
            "md-front" => self.show_document_picker(picker::DocumentPicker::FrontMatter),
            "md-side" => self.toggle_markdown_preview(true),
            "md-source" => self.markdown_reveal(None),
            "md-toggle" => self.toggle_markdown_preview(false),
            "md-lock" => self.lock_markdown_preview(),
            "md-locked" => self.markdown_side(true),
            "md-refresh" => self.refresh_markdown(),
            "focus-chat" => self.focus_chat(),
            "trust" => self.trust_dialog_open = true,
            "reload" => {
                self.load_user_settings();
                self.watch_workspace_files();
                self.refresh_files();
            }
            "copy-path" | "relative-path" | "reveal" => {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|t| t.path.clone()) {
                    if action == "reveal" {
                        self.reveal_in_explorer(&path);
                        self.focus_explorer(ui.ctx());
                    } else {
                        let to_copy = if action == "relative-path" {
                            self.scope.relative(&path)
                        } else {
                            &path
                        };
                        ui.ctx().copy_text(to_copy.display().to_string());
                    }
                }
            }
            "save" => self.save_active(),
            "save-all" => self.save_all(),
            "save-as" => self.open_save_as_picker(),
            "add-comment" => self.set_line_comments(Some(true)),
            "remove-comment" => self.set_line_comments(Some(false)),
            "block-comment" => self.toggle_block_comment(),
            "toggle-comment" => self.toggle_active_line_comment(),
            "delete-line" => self.delete_active_line(),
            "copy-line-down" => self.copy_active_line(1),
            "copy-line-up" => self.copy_active_line(-1),
            "move-line-down" => self.move_active_line(1),
            "move-line-up" => self.move_active_line(-1),
            "split-editor" => self.split_active_editor(),
            "new" => self.new_untitled(),
            "open-file" => self.open_file_picker(),
            "open-folder" => self.open_folder_picker(),
            "git-clone" => self.show_clone(),
            "customize-layout" => self.toggle_layout_picker(ui.ctx()),
            "sidebar" => self.sidebar_visible = !self.sidebar_visible,
            "panel" => self.toggle_panel(ui.ctx()),
            "chat" => self.chat_visible = !self.chat_visible,
            "close" => {
                let ix = self.active_tab;
                self.close_tab(ix);
            }
            "close-all" => self.close_all_editors(),
            "close-others" => self.close_other_tabs(),
            "close-right" => self.close_tabs_to_right(),
            "terminal" => {
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.create_terminal();
            }
            "terminal-next" | "terminal-previous" => {
                self.step_terminal(ui.ctx(), action == "terminal-next", false)
            }
            "terminal-pane-next"
            | "terminal-pane-prev"
            | "terminal-resize-left"
            | "terminal-resize-right"
            | "terminal-join"
            | "terminal-unsplit"
            | "terminal-kill-all"
            | "terminal-rename" => self.arrange_terminal(ui.ctx(), action),
            "terminal-kill" => {
                self.kill_active_terminal();
            }
            "git-checkout" => self.open_git_branch_picker(),
            "merge-editor" => {
                self.merge_editor_open = true;
            }
            "sync-push" => self.run_settings_sync_push(),
            "sync-pull" => self.run_settings_sync_pull(),
            "profiles" => {
                self.load_profiles_list();
                self.profile_picker_open = true;
                self.profile_new_name.clear();
            }
            "remote-window" => {
                self.load_ssh_hosts();
                self.remote_menu_open = true;
            }
            "inline-chat" => {
                self.inline_chat_open = true;
                self.inline_chat_input.clear();
            }
            "copilot-config" => {
                self.chat_visible = true;
                self.copilot_settings_open = true;
            }
            id if id.starts_with("testing-") => self.testing_action(ui.ctx(), id),
            "call-hierarchy" => self.open_hierarchy("call"),
            "type-hierarchy" => self.open_hierarchy("type"),
            "insert-snippet" => self.show_document_picker(picker::DocumentPicker::Snippets),
            "user-snippets" => self.open_user_snippets_file(),
            "terminal-profile" => {
                self.show_terminal_profiles(ui.ctx());
            }
            "inspect-tokens" => {
                self.inspect_tokens = self
                    .tabs
                    .get(self.active_tab)
                    .filter(|t| t.editable())
                    .map(|t| t.view_id);
                self.editor_focus_request = self.inspect_tokens.is_some();
                ui.ctx().request_repaint();
            }
            "screencast-mode" => {
                self.screencast_mode = !self.screencast_mode;
                self.notify(if self.screencast_mode {
                    "Screencast Mode enabled"
                } else {
                    "Screencast Mode disabled"
                });
            }
            "hex-editor" => {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|t| t.path.clone()) {
                    if let Ok(bytes) = fs::read(&path) {
                        let mut dump = String::new();
                        for (i, chunk) in bytes.chunks(16).take(512).enumerate() {
                            let hex: Vec<String> =
                                chunk.iter().map(|b| format!("{b:02x}")).collect();
                            let ascii: String = chunk
                                .iter()
                                .map(|&b| {
                                    if b.is_ascii_graphic() || b == b' ' {
                                        b as char
                                    } else {
                                        '.'
                                    }
                                })
                                .collect();
                            dump.push_str(&format!(
                                "{:08x}: {:<47}  |{}|\n",
                                i * 16,
                                hex.join(" "),
                                ascii
                            ));
                        }
                        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
                        tab.title = format!(
                            "{} (Hex)",
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
                        );
                        tab.content = dump;
                        self.tabs.push(tab);
                        self.active_tab = self.tabs.len() - 1;
                    }
                } else {
                    self.notify("Open a file first to inspect in Hex Editor");
                }
            }
            "add-workspace-folder" => self.add_folder_to_workspace(),
            "save-workspace" => self.save_workspace_as(),
            "open-workspace" => self.open_workspace_file(),
            "search-editor" => self.open_search_editor(),
            "process-explorer" => self.open_process_explorer(),
            "startup-performance" => self.open_startup_performance(),
            "local-history" => self.open_local_history_for_active(),
            "local-history-restore" => self.restore_latest_local_history_for_active(),
            "mcp-list" => self.open_mcp_servers_view(),
            "mcp-open-config" => self.open_mcp_workspace_config(),
            "multi-diff-editor" => self.open_multi_diff_editor(),
            "report-issue" => self.open_issue_reporter(),
            "external-terminal" => self.open_external_terminal(),
            "default-keybindings-json" => self.open_default_keybindings_json(),
            "copy-github-permalink" => self.copy_github_permalink(),
            "cloud-changes-store" => self.store_cloud_changes(),
            "cloud-changes-resume" => self.resume_cloud_changes(),
            "interactive-window" => self.new_notebook(),
            "open-walkthrough" => self.open_walkthrough_tab(),
            "toggle-scroll-lock" => {
                self.scroll_locked = !self.scroll_locked;
                self.notify(if self.scroll_locked {
                    "Locked Scrolling Across Editors: Enabled"
                } else {
                    "Locked Scrolling Across Editors: Disabled"
                });
            }
            "show-logs" => {
                self.focus_panel(ui.ctx(), 1);
                self.show_all_output();
            }
            "bookmark-toggle" => self.toggle_bookmark_at_cursor(),
            "bookmark-next" => self.jump_next_bookmark(),
            "bookmark-clear" => {
                self.bookmarks.clear();
                self.notify("Cleared all bookmarks");
            }
            "comment-add" => {
                if let Some(tab) = self.tabs.get(self.active_tab) {
                    if let Some(path) = tab.path.clone() {
                        self.comment_editor_open = Some((path, tab.cursor_line));
                        self.comment_draft.clear();
                    } else {
                        self.notify("Save or open a file to add review comments");
                    }
                }
            }
            "terminal-clear" => {
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.clear_terminal();
            }
            "lsp-restart" => self.restart_active_server(),
            "terminal-restart" => {
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.restart_terminal();
            }
            "terminal-split" => {
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.split_terminal();
            }
            "toggle-statusbar" => {
                let enabled = !self.custom_setting("workbench.statusBar.visible", true);
                self.custom_settings
                    .insert("workbench.statusBar.visible".into(), enabled);
                self.save_user_settings();
            }
            "zoom-in" => {
                self.zoom_level = (self.zoom_level + 1).min(8);
                self.save_user_settings();
            }
            "zoom-out" => {
                self.zoom_level = (self.zoom_level - 1).max(-5);
                self.save_user_settings();
            }
            "zoom-reset" => {
                self.zoom_level = 0;
                self.save_user_settings();
            }
            "fullscreen" => ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(
                !ui.input(|i| i.viewport().fullscreen.unwrap_or(false)),
            )),
            "about" => self.about_open = true,
            "explorer" => self.focus_explorer(ui.ctx()),
            "search" => self.show_search(false),
            "source-control" => self.focus_source_control(ui.ctx()),
            "run" => {
                self.activity = Activity::Run;
                self.sidebar_visible = true;
            }
            "start-debugging" if self.debug_stopped => self.debug_control("continue"),
            "start-debugging" => self.start_debugging(),
            "launch-config" => self.create_or_open_launch_json(),
            "debug-next" => self.debug_control("next"),
            "debug-step" => self.debug_control("step"),
            "debug-finish" => self.debug_control("finish"),
            "debug-continue" => self.debug_control("continue"),
            "debug-pause" => self.debug_control("pause"),
            "restart-debugging" if self.debug_active => self.debug_control("restart"),
            "stop-debugging" => self.debug_control("quit"),
            "run-to-cursor" => self.run_to_cursor(),
            "breakpoint" => self.toggle_breakpoint(),
            "conditional-breakpoint" => {
                if let Some(tab) = self.tabs.get(self.active_tab)
                    && let Some(path) = tab.path.clone()
                {
                    self.edit_condition(path, tab.cursor_line + 1);
                }
            }
            "add-watch" => self.edit_watch(None),
            "enable-breakpoints" | "disable-breakpoints" => {
                self.enable_all_breakpoints(action == "enable-breakpoints")
            }
            "remove-breakpoints" => self.remove_all_breakpoints(),
            "run-without-debugging" => self.run_without_debugging(),
            "run-task" | "build-task" | "test-task" | "default-build" | "default-test"
            | "configure-tasks" | "rerun-task" | "show-task" | "restart-task" | "stop-task"
            | "tasks-build" => self.task_action(action),
            "extensions" => self.focus_extensions(),
            "settings" => self.open_settings(),
            "settings-json" => self.open_user_settings_json(),
            "keybindings" => self.open_keybindings(),
            "keybindings-json" => self.open_user_keybindings_json(),
            "language-mode"
                if self
                    .tabs
                    .get(self.active_tab)
                    .is_some_and(EditorTab::notebook_editor) =>
            {
                self.show_notebook_picker(notebook::Pick::Language)
            }
            "language-mode" => self.show_document_picker(picker::DocumentPicker::Language),
            "encoding" => self.show_document_picker(picker::DocumentPicker::Encoding),
            "eol" => self.show_document_picker(picker::DocumentPicker::Eol),
            "tab-width" => self.show_document_picker(picker::DocumentPicker::TabSize(None)),
            "use-spaces" => self.show_document_picker(picker::DocumentPicker::TabSize(Some(true))),
            "use-tabs" => self.show_document_picker(picker::DocumentPicker::TabSize(Some(false))),
            "indent-detect" => self.detect_document_indentation(),
            "format-document" => self.format_active_document(),
            "trim-whitespace" => self.trim_trailing_whitespace(),
            "indentation-spaces" => self.convert_indentation(true),
            "indentation-tabs" => self.convert_indentation(false),
            "reopen-closed" => {
                if let Some(path) = self.closed_files.pop().filter(|path| path.is_file()) {
                    self.open_file(path);
                }
            }
            "word-wrap" => self.toggle_word_wrap(),
            "minimap" => {
                self.minimap_enabled = !self.minimap_enabled;
                self.save_user_settings();
            }
            "select-line" => self.select_current_lines(),
            "next-occurrence" => self.pick_occurrence(multicursor::Pick::Next),
            "previous-occurrence" => self.pick_occurrence(multicursor::Pick::Previous),
            "skip-occurrence" => self.pick_occurrence(multicursor::Pick::Skip),
            "skip-back-occurrence" => self.pick_occurrence(multicursor::Pick::SkipBack),
            "select-occurrences" => self.pick_occurrence(multicursor::Pick::All),
            "undo-cursor" => self.undo_cursor(),
            "add-cursor-above" => self.add_cursor_direction(-1),
            "add-cursor-below" => self.add_cursor_direction(1),
            "add-cursors-bottom" => self.add_cursors_to_top_bottom(true),
            "add-cursors-top" => self.add_cursors_to_top_bottom(false),
            "add-cursors-line-ends" => self.add_cursors_to_line_ends(),
            "add-function-breakpoint" => self.begin_function_breakpoint(),
            "fold" => self.fold_at_cursor(true),
            "unfold" => self.fold_at_cursor(false),
            "fold-all" => self.fold_all_regions(),
            "unfold-all" => self.unfold_all_regions(),
            "toggle-zen" => self.toggle_zen_mode(),
            "toggle-centered" => self.toggle_centered_layout(),
            "go-definition" => self.go_to_definition(),
            "go-implementation" => self.go_to_implementation(),
            "go-type-definition" => self.go_to_type_definition(),
            "peek-definition" => self.peek_definition_at_cursor(),
            "find-references" => self.find_references(),
            "peek-type" => self.peek_type_definition(),
            "peek-implementation" => self.peek_implementation(),
            "all-references" => self.find_all_references(),
            "all-implementations" => self.find_all_implementations(),
            "rename-symbol" => self.open_symbol_rename(),
            "quick-fix" => self.request_code_actions(""),
            "code-refactor" => self.request_code_actions("refactor"),
            "source-action" => self.request_code_actions("source"),
            "organize-imports" => self.request_code_actions("source.organizeImports"),
            "code-fix-all" => self.request_code_actions("source.fixAll"),
            "git-open-staged" => {
                if let Some(repo) = self.scm.active().cloned() {
                    self.open_change_group(&repo, Some(scm::Group::Index));
                }
            }
            "git-open-changes" => {
                if let Some(path) = self
                    .tabs
                    .get(self.active_tab)
                    .and_then(|tab| tab.path.clone())
                {
                    self.open_working_tree_diff(path);
                }
            }
            action if action.starts_with("git-") => self.scm_command(&action[4..]),
            "image-select-zoom" => self.show_document_picker(picker::DocumentPicker::ImageZoom),
            "image-zoom-in" => self.image_step(true),
            "image-zoom-out" => self.image_step(false),
            "reopen-editor" => self.show_document_picker(picker::DocumentPicker::ReopenEditor),
            "markdown-preview" => self.toggle_markdown_preview(false),
            "find" => self.begin_find(false),
            "welcome" => self.show_welcome(),
            "select-theme" => self.show_themes(),
            "select-icons" => self.show_icon_themes(file_icons::Kind::File, None),
            "product-icons" => self.show_icon_themes(file_icons::Kind::Product, None),
            "quick-open" => self.show_picker(""),
            "revert" => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) {
                    tab.content = tab.saved.clone();
                    (tab.crlf, tab.encoding) = tab.disk_format;
                }
            }
            _ => self.notify(format!("Command unavailable: {action}")),
        }
    }
}
