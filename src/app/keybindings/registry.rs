//! Command ids and Linux/Windows keyboard labels shared by the editor,
//! the default bindings document and the keyboard resolver.
pub(super) const DEFAULTS: &[(&str, &str, &str)] = &[
    (
        "workbench.action.terminal.focusNextPane",
        "Terminal: Focus Next Terminal in Terminal Group",
        "alt+right",
    ),
    (
        "workbench.action.terminal.focusPreviousPane",
        "Terminal: Focus Previous Terminal in Terminal Group",
        "alt+left",
    ),
    (
        "workbench.action.terminal.resizePaneLeft",
        "Terminal: Resize Terminal Left",
        "ctrl+shift+left",
    ),
    (
        "workbench.action.terminal.resizePaneRight",
        "Terminal: Resize Terminal Right",
        "ctrl+shift+right",
    ),
    (
        "workbench.action.terminal.join",
        "Terminal: Join Terminals...",
        "",
    ),
    (
        "workbench.action.terminal.unsplit",
        "Terminal: Unsplit Terminal",
        "",
    ),
    (
        "workbench.action.terminal.killAll",
        "Terminal: Kill All Terminals",
        "",
    ),
    (
        "workbench.action.terminal.rename",
        "Terminal: Rename...",
        "",
    ),
    (
        "editor.action.inlineSuggest.commit",
        "Accept Inline Suggestion",
        "tab",
    ),
    (
        "editor.action.inlineSuggest.acceptNextWord",
        "Accept Next Word Of Inline Suggestion",
        "ctrl+right",
    ),
    (
        "editor.action.inlineSuggest.trigger",
        "Trigger Inline Suggestion",
        "alt+\\",
    ),
    (
        "editor.action.inlineSuggest.showNext",
        "Show Next Inline Suggestion",
        "alt+]",
    ),
    (
        "editor.action.inlineSuggest.showPrevious",
        "Show Previous Inline Suggestion",
        "alt+[",
    ),
    (
        "editor.action.inlineSuggest.hide",
        "Hide Inline Suggestion",
        "escape",
    ),
    (
        "editor.action.insertCursorAbove",
        "Add Cursor Above",
        if cfg!(target_os = "linux") {
            "shift+alt+up"
        } else {
            "ctrl+alt+up"
        },
    ),
    (
        "editor.action.insertCursorBelow",
        "Add Cursor Below",
        if cfg!(target_os = "linux") {
            "shift+alt+down"
        } else {
            "ctrl+alt+down"
        },
    ),
    (
        "editor.action.addCursorsToLineEnds",
        "Add Cursors to Line Ends",
        "shift+alt+i",
    ),
    (
        "editor.action.addCommentLine",
        "Add Line Comment",
        "ctrl+k ctrl+c",
    ),
    (
        "editor.action.addSelectionToNextFindMatch",
        "Add Selection To Next Find Match",
        "ctrl+d",
    ),
    (
        "editor.action.addSelectionToPreviousFindMatch",
        "Add Selection To Previous Find Match",
        "",
    ),
    (
        "editor.action.moveSelectionToNextFindMatch",
        "Move Last Selection To Next Find Match",
        "ctrl+k ctrl+d",
    ),
    (
        "editor.action.moveSelectionToPreviousFindMatch",
        "Move Last Selection To Previous Find Match",
        "",
    ),
    (
        "editor.action.changeAll",
        "Change All Occurrences",
        "ctrl+f2",
    ),
    (
        "workbench.action.editor.changeEOL",
        "Change End of Line Sequence",
        "",
    ),
    (
        "workbench.action.editor.changeEncoding",
        "Change File Encoding",
        "",
    ),
    (
        "workbench.action.editor.changeLanguageMode",
        "Change Language Mode",
        "ctrl+k m",
    ),
    (
        "workbench.action.chat.open",
        "Chat: Open Chat",
        "ctrl+alt+i",
    ),
    (
        "workbench.action.closeActiveEditor",
        "Close Editor",
        "ctrl+w",
    ),
    (
        "editor.action.indentationToSpaces",
        "Convert Indentation to Spaces",
        "",
    ),
    (
        "editor.action.indentationToTabs",
        "Convert Indentation to Tabs",
        "",
    ),
    ("editor.action.clipboardCopyAction", "Copy", "ctrl+c"),
    (
        "editor.action.copyLinesDownAction",
        "Copy Line Down",
        if cfg!(target_os = "linux") {
            "ctrl+shift+alt+down"
        } else {
            "shift+alt+down"
        },
    ),
    (
        "editor.action.copyLinesUpAction",
        "Copy Line Up",
        if cfg!(target_os = "linux") {
            "ctrl+shift+alt+up"
        } else {
            "shift+alt+up"
        },
    ),
    ("editor.action.clipboardCutAction", "Cut", "ctrl+x"),
    (
        "editor.debug.action.toggleBreakpoint",
        "Debug: Toggle Breakpoint",
        "f9",
    ),
    ("editor.action.deleteLines", "Delete Line", "ctrl+shift+k"),
    (
        "workbench.action.reloadWindow",
        "Developer: Reload Window",
        "ctrl+k ctrl+r",
    ),
    (
        "editor.action.duplicateSelection",
        "Duplicate Selection",
        "",
    ),
    (
        "editor.action.expandLineSelection",
        "Expand Line Selection",
        "ctrl+l",
    ),
    (
        "editor.action.smartSelect.expand",
        "Expand Selection",
        "shift+alt+right",
    ),
    (
        "workbench.action.files.copyPathOfActiveFile",
        "File: Copy Path of Active File",
        "ctrl+alt+c",
    ),
    (
        "copyRelativeFilePath",
        "File: Copy Relative Path of Active File",
        "ctrl+shift+alt+c",
    ),
    (
        "workbench.action.files.newUntitledFile",
        "File: New Text File",
        "ctrl+n",
    ),
    (
        "workbench.action.newWindow",
        "File: New Window",
        "ctrl+shift+n",
    ),
    (
        "workbench.action.files.openFile",
        "File: Open File...",
        "ctrl+o",
    ),
    (
        "workbench.action.files.openFolder",
        "File: Open Folder...",
        "ctrl+k ctrl+o",
    ),
    (
        "workbench.action.openRecent",
        "File: Open Recent...",
        "ctrl+r",
    ),
    (
        "workbench.action.revertAndCloseActiveEditor",
        "File: Revert File",
        "",
    ),
    (
        "workbench.action.quit",
        "File: Exit",
        if cfg!(target_os = "macos") {
            "cmd+q"
        } else {
            "ctrl+q"
        },
    ),
    (
        "workbench.action.closeWindow",
        "File: Close Window",
        "ctrl+shift+w",
    ),
    ("workbench.action.files.save", "File: Save", "ctrl+s"),
    (
        "workbench.action.files.saveAll",
        "File: Save All",
        "ctrl+k s",
    ),
    (
        "workbench.action.files.saveAs",
        "File: Save As...",
        "ctrl+shift+s",
    ),
    ("actions.find", "Find", "ctrl+f"),
    (
        "editor.action.referenceSearch.trigger",
        "Go to References",
        "shift+f12",
    ),
    (
        "references-view.findReferences",
        "References: Find All References",
        "shift+alt+f12",
    ),
    ("editor.action.nextMatchFindAction", "Find Next", "f3"),
    (
        "editor.action.previousMatchFindAction",
        "Find Previous",
        "shift+f3",
    ),
    ("editor.action.fold", "Fold", "ctrl+shift+["),
    ("editor.action.foldAll", "Fold All", "ctrl+k ctrl+0"),
    (
        "editor.action.formatDocument",
        "Format Document",
        "ctrl+shift+i",
    ),
    (
        "editor.action.formatDocument",
        "Format Document",
        "shift+alt+f",
    ),
    ("git.clone", "Git: Clone", ""),
    ("git.commit", "Git: Commit", ""),
    ("git.commitAll", "Git: Commit All", ""),
    ("git.commitAmend", "Git: Commit (Amend)", ""),
    ("git.checkout", "Git: Checkout to...", ""),
    ("git.branch", "Git: Create Branch...", ""),
    ("git.merge", "Git: Merge...", ""),
    ("git.rebase", "Git: Rebase Branch...", ""),
    ("git.rebaseAbort", "Git: Abort Rebase", ""),
    ("git.rebaseContinue", "Git: Continue Rebase", ""),
    ("git.cherryPick", "Git: Cherry Pick...", ""),
    ("git.clean", "Git: Discard Changes", ""),
    ("git.stage", "Git: Stage Changes", ""),
    ("git.unstage", "Git: Unstage Changes", ""),
    ("git.publish", "Git: Publish Branch...", ""),
    ("git.sync", "Git: Sync", ""),
    ("git.fetch", "Git: Fetch", ""),
    ("git.pull", "Git: Pull", ""),
    ("git.push", "Git: Push", ""),
    ("git.openAllChanges", "Git: Open All Changes", ""),
    ("git.openAllStagedChanges", "Git: Open Staged Changes", ""),
    ("git.openChange", "Git: Open Changes", ""),
    ("git.stashPop", "Git: Pop Stash", ""),
    ("git.stageAll", "Git: Stage All Changes", ""),
    ("git.stash", "Git: Stash", ""),
    ("git.unstageAll", "Git: Unstage All Changes", ""),
    (
        "workbench.action.compareEditor.nextChange",
        "Diff Editor: Go to Next Change",
        "alt+f5",
    ),
    (
        "workbench.action.compareEditor.previousChange",
        "Diff Editor: Go to Previous Change",
        "shift+alt+f5",
    ),
    (
        "editor.action.diffReview.next",
        "Diff Editor: Open Accessible Diff Viewer",
        "f7",
    ),
    (
        "editor.action.diffReview.prev",
        "Diff Editor: Show Previous Accessible Change",
        "shift+f7",
    ),
    (
        "notifications.showList",
        "Notifications: Show Notifications",
        "ctrl+k ctrl+shift+n",
    ),
    (
        "notifications.hideList",
        "Notifications: Hide Notifications",
        "",
    ),
    (
        "notifications.toggleList",
        "Notifications: Toggle Notifications",
        "",
    ),
    (
        "notifications.hideToasts",
        "Notifications: Hide Notification Toasts",
        "",
    ),
    (
        "notifications.clearAll",
        "Notifications: Clear All Notifications",
        "",
    ),
    (
        "notifications.toggleDoNotDisturbMode",
        "Notifications: Toggle Do Not Disturb Mode",
        "",
    ),
    (
        "notification.acceptPrimaryAction",
        "Notifications: Accept Notification Primary Action",
        "",
    ),
    ("workbench.action.navigateBack", "Go Back", "alt+left"),
    (
        "workbench.action.navigateForward",
        "Go Forward",
        "alt+right",
    ),
    (
        "editor.action.jumpToBracket",
        "Go to Bracket",
        "ctrl+shift+\\",
    ),
    ("editor.action.revealDefinition", "Go to Definition", "f12"),
    ("workbench.action.quickOpen", "Go to File...", "ctrl+p"),
    (
        "editor.action.goToImplementation",
        "Go to Implementation",
        "ctrl+f12",
    ),
    (
        "workbench.action.gotoLine",
        "Go to Line/Column...",
        "ctrl+g",
    ),
    (
        "editor.action.marker.nextInFiles",
        "Go to Next Problem in Files",
        "f8",
    ),
    (
        "editor.action.marker.prevInFiles",
        "Go to Previous Problem in Files",
        "shift+f8",
    ),
    (
        "workbench.action.gotoSymbol",
        "Go to Symbol in Editor...",
        "ctrl+shift+o",
    ),
    (
        "workbench.action.showAllSymbols",
        "Go to Symbol in Workspace...",
        "ctrl+t",
    ),
    (
        "editor.action.goToTypeDefinition",
        "Go to Type Definition",
        "",
    ),
    ("workbench.action.openWalkthrough", "Help: Welcome", ""),
    ("editor.action.indentLines", "Indent Line", "ctrl+]"),
    (
        "editor.action.insertLineBefore",
        "Insert Line Above",
        "ctrl+shift+enter",
    ),
    (
        "editor.action.insertLineAfter",
        "Insert Line Below",
        "ctrl+enter",
    ),
    ("editor.action.joinLines", "Join Lines", ""),
    (
        "markdown.showPreview",
        "Markdown: Open Preview",
        "ctrl+shift+v",
    ),
    (
        "markdown.showPreviewToSide",
        "Markdown: Open Preview to the Side",
        "ctrl+k v",
    ),
    (
        "editor.action.moveLinesDownAction",
        "Move Line Down",
        "alt+down",
    ),
    ("editor.action.moveLinesUpAction", "Move Line Up", "alt+up"),
    ("editor.action.outdentLines", "Outdent Line", "ctrl+["),
    ("editor.action.clipboardPasteAction", "Paste", "ctrl+v"),
    #[cfg(target_os = "linux")]
    (
        "editor.action.peekDefinition",
        "Peek Definition",
        "ctrl+shift+f10",
    ),
    ("editor.action.peekDefinition", "Peek Definition", "alt+f12"),
    (
        "workbench.action.selectIconTheme",
        "Preferences: File Icon Theme",
        "",
    ),
    (
        "workbench.action.selectProductIconTheme",
        "Preferences: Product Icon Theme",
        "",
    ),
    (
        "workbench.action.selectTheme",
        "Preferences: Color Theme",
        "ctrl+k ctrl+t",
    ),
    (
        "workbench.action.openDefaultKeybindingsFile",
        "Preferences: Open Default Keyboard Shortcuts (JSON)",
        "",
    ),
    (
        "workbench.action.openGlobalKeybindings",
        "Preferences: Open Keyboard Shortcuts",
        "ctrl+k ctrl+s",
    ),
    (
        "workbench.action.openGlobalKeybindingsFile",
        "Preferences: Open Keyboard Shortcuts (JSON)",
        "",
    ),
    (
        "workbench.action.openSettings",
        "Preferences: Open Settings",
        "ctrl+,",
    ),
    (
        "workbench.action.openSettingsJson",
        "Preferences: Open User Settings (JSON)",
        "",
    ),
    ("editor.action.quickFix", "Quick Fix...", "ctrl+."),
    ("editor.action.refactor", "Refactor...", "ctrl+shift+r"),
    ("editor.action.sourceAction", "Source Action...", ""),
    (
        "editor.action.organizeImports",
        "Organize Imports",
        "shift+alt+o",
    ),
    ("editor.action.fixAll", "Fix All", ""),
    ("redo", "Redo", "ctrl+y"),
    ("redo", "Redo", "ctrl+shift+z"),
    (
        "editor.action.removeCommentLine",
        "Remove Line Comment",
        "ctrl+k ctrl+u",
    ),
    ("editor.action.rename", "Rename Symbol", "f2"),
    ("editor.action.startFindReplaceAction", "Replace", "ctrl+h"),
    ("workbench.action.debug.pause", "Debug: Pause", "f6"),
    ("workbench.action.debug.continue", "Run: Continue", "f5"),
    (
        "workbench.action.debug.restart",
        "Run: Restart Debugging",
        "ctrl+shift+f5",
    ),
    (
        "workbench.action.debug.run",
        "Run: Run Without Debugging",
        "ctrl+f5",
    ),
    ("workbench.action.debug.start", "Run: Start Debugging", "f5"),
    ("workbench.action.debug.stepInto", "Run: Step Into", "f11"),
    (
        "workbench.action.debug.stepOut",
        "Run: Step Out",
        "shift+f11",
    ),
    ("workbench.action.debug.stepOver", "Run: Step Over", "f10"),
    (
        "workbench.action.debug.stop",
        "Run: Stop Debugging",
        "shift+f5",
    ),
    (
        "workbench.action.replaceInFiles",
        "Search: Replace in Files",
        "ctrl+shift+h",
    ),
    ("editor.action.selectAll", "Select All", "ctrl+a"),
    (
        "editor.action.selectHighlights",
        "Select All Occurrences of Find Match",
        "ctrl+shift+l",
    ),
    (
        "editor.action.inspectTMScopes",
        "Developer: Inspect Editor Tokens and Scopes",
        "",
    ),
    ("editor.action.showHover", "Show Hover", "ctrl+k ctrl+i"),
    (
        "editor.action.smartSelect.shrink",
        "Shrink Selection",
        "shift+alt+left",
    ),
    (
        "editor.action.sortLinesAscending",
        "Sort Lines Ascending",
        "",
    ),
    (
        "editor.action.sortLinesDescending",
        "Sort Lines Descending",
        "",
    ),
    (
        "workbench.action.tasks.build",
        "Tasks: Run Build Task",
        "ctrl+shift+b",
    ),
    ("workbench.action.tasks.runTask", "Tasks: Run Task", ""),
    ("workbench.action.terminal.clear", "Terminal: Clear", ""),
    (
        "workbench.action.terminal.new",
        "Terminal: Create New Terminal",
        "ctrl+shift+`",
    ),
    (
        "workbench.action.terminal.focusNext",
        "Terminal: Focus Next Terminal Group",
        "ctrl+pagedown",
    ),
    (
        "workbench.action.terminal.focusPrevious",
        "Terminal: Focus Previous Terminal Group",
        "ctrl+pageup",
    ),
    (
        "workbench.action.terminal.kill",
        "Terminal: Kill the Active Terminal Instance",
        "",
    ),
    (
        "workbench.action.terminal.split",
        "Terminal: Split Terminal",
        "ctrl+shift+5",
    ),
    (
        "editor.action.blockComment",
        "Toggle Block Comment",
        if cfg!(target_os = "linux") {
            "ctrl+shift+a"
        } else {
            "shift+alt+a"
        },
    ),
    ("editor.action.commentLine", "Toggle Line Comment", "ctrl+/"),
    (
        "editor.action.transformToLowercase",
        "Transform to Lowercase",
        "",
    ),
    (
        "editor.action.transformToUppercase",
        "Transform to Uppercase",
        "",
    ),
    (
        "editor.action.triggerParameterHints",
        "Trigger Parameter Hints",
        "ctrl+shift+space",
    ),
    (
        "editor.action.triggerSuggest",
        "Trigger Suggest",
        "ctrl+space",
    ),
    (
        "editor.action.trimTrailingWhitespace",
        "Trim Trailing Whitespace",
        "ctrl+k ctrl+x",
    ),
    ("undo", "Undo", "ctrl+z"),
    ("cursorUndo", "Undo Cursor", "ctrl+u"),
    ("editor.action.unfold", "Unfold", "ctrl+shift+]"),
    ("editor.action.unfoldAll", "Unfold All", "ctrl+k ctrl+j"),
    (
        "workbench.action.closeAllEditors",
        "View: Close All Editors",
        "ctrl+k ctrl+w",
    ),
    (
        "workbench.action.closeEditorsToTheRight",
        "View: Close Editors to the Right in Group",
        "",
    ),
    (
        "workbench.action.closeOtherEditors",
        "View: Close Other Editors",
        "",
    ),
    (
        "workbench.action.closeSavedEditors",
        "View: Close Saved Editors in Group",
        "ctrl+k u",
    ),
    (
        "workbench.action.showCommands",
        "View: Command Palette...",
        "ctrl+shift+p",
    ),
    (
        "workbench.action.showCommands",
        "View: Command Palette...",
        "f1",
    ),
    (
        "workbench.action.customizeLayout",
        "View: Customize Layout...",
        "",
    ),
    (
        "workbench.action.keepEditor",
        "View: Keep Editor",
        "ctrl+k enter",
    ),
    (
        "workbench.action.nextEditor",
        "View: Open Next Editor",
        "ctrl+pagedown",
    ),
    (
        "workbench.action.previousEditor",
        "View: Open Previous Editor",
        "ctrl+pageup",
    ),
    (
        "workbench.action.pinEditor",
        "View: Pin Editor",
        "ctrl+k shift+enter",
    ),
    (
        "workbench.action.reopenClosedEditor",
        "View: Reopen Closed Editor",
        "ctrl+shift+t",
    ),
    (
        "workbench.action.zoomReset",
        "View: Reset Zoom",
        "ctrl+shift+0",
    ),
    (
        "workbench.view.explorer",
        "View: Show Explorer",
        "ctrl+shift+e",
    ),
    (
        "workbench.view.extensions",
        "View: Show Extensions",
        "ctrl+shift+x",
    ),
    (
        "workbench.view.debug",
        "View: Show Run and Debug",
        "ctrl+shift+d",
    ),
    ("workbench.view.search", "View: Show Search", "ctrl+shift+f"),
    (
        "workbench.view.scm",
        "View: Show Source Control",
        "ctrl+shift+g",
    ),
    (
        "workbench.action.splitEditor",
        "View: Split Editor",
        "ctrl+\\",
    ),
    (
        "workbench.action.toggleActivityBarVisibility",
        "View: Toggle Activity Bar Visibility",
        "",
    ),
    (
        "workbench.action.toggleCenteredLayout",
        "View: Toggle Centered Layout",
        "",
    ),
    (
        "workbench.debug.action.toggleRepl",
        "View: Toggle Debug Console",
        "ctrl+shift+y",
    ),
    (
        "workbench.action.toggleFullScreen",
        "View: Toggle Full Screen",
        "f11",
    ),
    ("workbench.action.toggleMinimap", "View: Toggle Minimap", ""),
    (
        "workbench.action.output.toggleOutput",
        "View: Toggle Output",
        "ctrl+shift+u",
    ),
    (
        "workbench.action.togglePanel",
        "View: Toggle Panel",
        "ctrl+j",
    ),
    (
        "workbench.action.toggleSidebarVisibility",
        "View: Toggle Primary Side Bar Visibility",
        "ctrl+b",
    ),
    (
        "workbench.action.problems.focus",
        "View: Toggle Problems",
        "ctrl+shift+m",
    ),
    (
        "workbench.action.toggleAuxiliaryBar",
        "View: Toggle Secondary Side Bar Visibility",
        "ctrl+alt+b",
    ),
    (
        "workbench.action.toggleStatusbarVisibility",
        "View: Toggle Status Bar Visibility",
        "",
    ),
    (
        "workbench.action.terminal.toggleTerminal",
        "View: Toggle Terminal",
        "ctrl+`",
    ),
    (
        "workbench.action.toggleWordWrap",
        "View: Toggle Word Wrap",
        "alt+z",
    ),
    (
        "workbench.action.toggleZenMode",
        "View: Toggle Zen Mode",
        "ctrl+k z",
    ),
    (
        "workbench.view.testing.focus",
        "Testing: Focus on Test Explorer View",
        "",
    ),
    ("testing.runAll", "Testing: Run All Tests", "ctrl+; a"),
    (
        "testing.runAtCursor",
        "Testing: Run Test at Cursor",
        "ctrl+; c",
    ),
    (
        "testing.runCurrentFile",
        "Testing: Run Tests in Current File",
        "ctrl+; f",
    ),
    (
        "testing.debugAll",
        "Testing: Debug All Tests",
        "ctrl+; ctrl+a",
    ),
    (
        "testing.debugAtCursor",
        "Testing: Debug Test at Cursor",
        "ctrl+; ctrl+c",
    ),
    (
        "testing.debugCurrentFile",
        "Testing: Debug Tests in Current File",
        "ctrl+; ctrl+f",
    ),
    (
        "testing.reRunFailTests",
        "Testing: Rerun Failed Tests",
        "ctrl+; e",
    ),
    (
        "testing.reRunLastRun",
        "Testing: Rerun Last Run",
        "ctrl+; l",
    ),
    (
        "testing.cancelRun",
        "Testing: Cancel Test Run",
        "ctrl+; ctrl+x",
    ),
    (
        "testing.refreshTests",
        "Testing: Refresh Tests",
        "ctrl+; ctrl+r",
    ),
    (
        "testing.showMostRecentOutput",
        "Testing: Show Output for Last Run",
        "ctrl+; ctrl+o",
    ),
    ("testing.openTesting", "Testing: Show Test Results", ""),
    ("testing.clearTestResults", "Testing: Clear All Results", ""),
    ("testing.collapseAll", "Testing: Collapse All Tests", ""),
    (
        "testing.revealTest",
        "Testing: Reveal Test in Test Explorer",
        "",
    ),
    (
        "testing.goToNextMessage",
        "Testing: Go to Next Test Failure",
        "",
    ),
    (
        "testing.goToPreviousMessage",
        "Testing: Go to Previous Test Failure",
        "",
    ),
    ("workbench.action.zoomIn", "View: Zoom In", "ctrl+="),
    ("workbench.action.zoomOut", "View: Zoom Out", "ctrl+-"),
];
