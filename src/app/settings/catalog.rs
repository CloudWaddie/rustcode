//! The same catalogue powers category navigation, full text search,
//! per-scope overrides and the setting ID filter.
use super::*;
pub(super) type Item = (&'static str, &'static str, &'static str, &'static str);
pub(super) const ITEMS: &[Item] = &[
    (
        "Text Editor",
        "editor.fontSize",
        "Editor: Font Size",
        "Controls the font size in pixels.",
    ),
    (
        "Text Editor",
        "editor.formatOnSave",
        "Editor: Format On Save",
        "Format a file on save. A formatter must be available and the editor must not be shutting down. When Files: Auto Save is set to afterDelay, the file will only be formatted when saved explicitly.",
    ),
    (
        "Features",
        "files.autoSave",
        "Files: Auto Save",
        "Controls auto save of editors that have unsaved changes.",
    ),
    (
        "Text Editor",
        "editor.defaultFormatter",
        "Editor: Default Formatter",
        "Defines a default formatter which takes precedence over all other formatter settings. Must be the identifier of an extension contributing a formatter.",
    ),
    (
        "Text Editor",
        "editor.fontFamily",
        "Editor: Font Family",
        "Controls the font family.",
    ),
    (
        "Text Editor",
        "editor.fontWeight",
        "Editor: Font Weight",
        "Controls the font weight. Accepts normal, bold, or numeric weights.",
    ),
    (
        "Text Editor",
        "editor.lineHeight",
        "Editor: Line Height",
        "Controls the line height in pixels. Use 0 for the computed default.",
    ),
    (
        "Text Editor",
        "editor.tabSize",
        "Editor: Tab Size",
        "The number of spaces a tab is equal to.",
    ),
    (
        "Text Editor",
        "editor.insertSpaces",
        "Editor: Insert Spaces",
        "Insert spaces when pressing Tab.",
    ),
    (
        "Text Editor",
        "editor.lineNumbers",
        "Editor: Line Numbers",
        "Controls the display of line numbers (on, off, relative).",
    ),
    (
        "Text Editor",
        "editor.cursorStyle",
        "Editor: Cursor Style",
        "Controls the cursor style (line, block, underline).",
    ),
    (
        "Text Editor",
        "editor.cursorBlinking",
        "Editor: Cursor Blinking",
        "Control the cursor animation style (blink, smooth, solid).",
    ),
    (
        "Text Editor",
        "editor.rulers",
        "Editor: Rulers",
        "Render vertical rulers after a certain number of monospace characters (e.g. 80, 120).",
    ),
    (
        "Text Editor",
        "editor.minimap.enabled",
        "Editor: Minimap Enabled",
        "Controls whether the minimap is shown.",
    ),
    (
        "Text Editor",
        "editor.minimap.side",
        "Editor: Minimap Side",
        "Controls the side where to render the minimap (right, left).",
    ),
    (
        "Text Editor",
        "editor.renderWhitespace",
        "Editor: Render Whitespace",
        "Controls how the editor should render whitespace characters.",
    ),
    (
        "Text Editor",
        "editor.renderControlCharacters",
        "Editor: Render Control Characters",
        "Controls whether the editor should render control characters.",
    ),
    (
        "Text Editor",
        "editor.wordWrap",
        "Editor: Word Wrap",
        "Controls how lines should wrap.",
    ),
    (
        "Text Editor",
        "editor.wordWrapColumn",
        "Editor: Word Wrap Column",
        "Controls the wrapping column of the editor when word wrap is enabled.",
    ),
    (
        "Text Editor",
        "editor.scrollBeyondLastLine",
        "Editor: Scroll Beyond Last Line",
        "Controls whether the editor will scroll beyond the last line.",
    ),
    (
        "Text Editor",
        "editor.smoothScrolling",
        "Editor: Smooth Scrolling",
        "Controls whether the editor scrolls with an animation.",
    ),
    (
        "Text Editor",
        "editor.stickyScroll.enabled",
        "Editor: Sticky Scroll Enabled",
        "Shows the nested current scopes during the scroll at the top of the editor.",
    ),
    (
        "Text Editor",
        "editor.autoClosingBrackets",
        "Editor: Auto Closing Brackets",
        "Controls whether the editor should automatically close brackets after the user adds an opening bracket.",
    ),
    (
        "Text Editor",
        "editor.bracketPairColorization.enabled",
        "Editor: Bracket Pair Colorization",
        "Controls whether bracket pair colorization is enabled or not.",
    ),
    (
        "Text Editor",
        "editor.guides.indentation",
        "Editor: Guides: Indentation",
        "Controls whether the editor should render indent guides.",
    ),
    (
        "Text Editor",
        "editor.guides.bracketPairs",
        "Editor: Guides: Bracket Pairs",
        "Controls whether bracket pair guides are enabled or not.",
    ),
    (
        "Text Editor",
        "editor.codeLens",
        "Editor: Code Lens",
        "Controls whether the editor shows CodeLens.",
    ),
    (
        "Text Editor",
        "editor.inlayHints.enabled",
        "Editor: Inlay Hints Enabled",
        "Enables the inlay hints in the editor.",
    ),
    (
        "Text Editor",
        "editor.inlineSuggest.enabled",
        "Editor: Inline Suggest Enabled",
        "Controls whether to automatically show inline ghost-text suggestions.",
    ),
    (
        "Text Editor",
        "editor.linkedEditing",
        "Editor: Linked Editing",
        "Controls whether the editor has linked editing enabled for HTML/XML tags.",
    ),
    (
        "Text Editor",
        "editor.unicodeHighlight.invisibleCharacters",
        "Editor: Unicode Highlight: Invisible Characters",
        "Controls whether characters that just reserve space or have no width at all are highlighted.",
    ),
    (
        "Text Editor",
        "editor.acceptSuggestionOnEnter",
        "Editor: Accept Suggestion On Enter",
        "Accept suggestions on Enter in addition to Tab. Smart mode accepts only suggestions that change the text.",
    ),
    (
        "Text Editor",
        "editor.suggest.insertMode",
        "Editor: Suggest: Insert Mode",
        "Insert a suggestion at the cursor or replace the rest of the word.",
    ),
    (
        "Text Editor",
        "editor.wordBasedSuggestions",
        "Editor: Word Based Suggestions",
        "Choose which open documents supply suggestions based on words.",
    ),
    (
        "Text Editor",
        "editor.suggestOnTriggerCharacters",
        "Editor: Suggest On Trigger Characters",
        "Show suggestions after typing a trigger character such as a dot.",
    ),
    (
        "Text Editor",
        "editor.snippetSuggestions",
        "Editor: Snippet Suggestions",
        "Place snippets above, below, or alongside other suggestions, or hide them from the list.",
    ),
    (
        "Text Editor",
        "editor.tabCompletion",
        "Editor: Tab Completion",
        "Expand a matching snippet prefix when you press Tab.",
    ),
    (
        "Text Editor",
        "editor.suggest.showSnippets",
        "Editor: Suggest: Show Snippets",
        "Include snippets in suggestions.",
    ),
    (
        "Text Editor",
        "editor.suggest.snippetsPreventQuickSuggestions",
        "Editor: Suggest: Snippets Prevent Quick Suggestions",
        "Pause automatic suggestions when editing a snippet placeholder.",
    ),
    (
        "Text Editor",
        "editor.suggest.showWords",
        "Editor: Suggest: Show Words",
        "Include words from the document in suggestions.",
    ),
    (
        "Text Editor",
        "editor.quickSuggestions",
        "Editor: Quick Suggestions",
        "Controls whether suggestions should automatically show up while typing.",
    ),
    (
        "Text Editor",
        "editor.hover.enabled",
        "Editor: Hover Enabled",
        "Controls whether the hover is shown.",
    ),
    (
        "Text Editor",
        "editor.parameterHints.cycle",
        "Editor: Parameter Hints Cycle",
        "Controls whether the parameter hints menu cycles or closes when reaching the end of the list.",
    ),
    (
        "Text Editor",
        "editor.parameterHints.enabled",
        "Editor: Parameter Hints Enabled",
        "Enables a pop-up that shows parameter documentation and type information as you type.",
    ),
    (
        "Text Editor",
        "editor.renderLineHighlight",
        "Editor: Render Line Highlight",
        "Controls how the editor should render the current line highlight.",
    ),
    (
        "Text Editor",
        "editor.folding",
        "Editor: Folding",
        "Controls whether the editor has code folding enabled.",
    ),
    (
        "Text Editor",
        "editor.occurrencesHighlight",
        "Editor: Occurrences Highlight",
        "Controls whether the editor should highlight semantic symbol occurrences.",
    ),
    (
        "Text Editor",
        "editor.detectIndentation",
        "Editor: Detect Indentation",
        "Controls whether tabSize and insertSpaces will be automatically detected when a file is opened.",
    ),
    (
        "Text Editor",
        "editor.selectionHighlight",
        "Editor: Selection Highlight",
        "Controls whether the editor should highlight matches similar to the selection.",
    ),
    (
        "Text Editor",
        "editor.multiCursorModifier",
        "Editor: Multi Cursor Modifier",
        "Choose the modifier for adding cursors with the mouse. Go to Definition uses the other modifier.",
    ),
    (
        "Text Editor",
        "editor.multiCursorPaste",
        "Editor: Multi Cursor Paste",
        "Distribute lines when their count matches the cursor count, or paste the full text at each cursor.",
    ),
    (
        "Text Editor",
        "editor.multiCursorLimit",
        "Editor: Multi Cursor Limit",
        "Maximum number of simultaneous cursors in the editor.",
    ),
    (
        "Text Editor",
        "editor.columnSelection",
        "Editor: Column Selection",
        "Use rectangular selection when dragging the mouse.",
    ),
    (
        "Text Editor",
        "editor.emptySelectionClipboard",
        "Editor: Empty Selection Clipboard",
        "Copy the current line when there is no selection.",
    ),
    (
        "Text Editor",
        "editor.wordSeparators",
        "Editor: Word Separators",
        "Characters that mark word boundaries when selecting or moving by word.",
    ),
    (
        "Text Editor",
        "diffEditor.useInlineViewWhenSpaceIsLimited",
        "Diff Editor: Use Inline View When Space Is Limited",
        "Switch to inline mode when the editor is narrower than the side-by-side breakpoint.",
    ),
    (
        "Text Editor",
        "diffEditor.renderSideBySideInlineBreakpoint",
        "Diff Editor: Render Side By Side Inline Breakpoint",
        "Minimum editor width in pixels for automatic side-by-side comparisons.",
    ),
    (
        "Text Editor",
        "diffEditor.hideUnchangedRegions.contextLineCount",
        "Diff Editor: Hide Unchanged Regions Context Line Count",
        "Number of unchanged lines to keep visible around each change.",
    ),
    (
        "Text Editor",
        "diffEditor.hideUnchangedRegions.minimumLineCount",
        "Diff Editor: Hide Unchanged Regions Minimum Line Count",
        "Minimum number of unchanged lines to collapse into a single row.",
    ),
    (
        "Text Editor",
        "editor.inlayHints.fontSize",
        "Editor › Inlay Hints: Font Size",
        "Sets the font size of inlay hints. A value of 0 uses the editor font size.",
    ),
    (
        "Text Editor",
        "editor.codeLensFontSize",
        "Editor: Code Lens Font Size",
        "Sets the font size of CodeLens. A value of 0 automatically adjusts to the editor font size.",
    ),
    (
        "Text Editor",
        "editor.showFoldingControls",
        "Editor: Show Folding Controls",
        "Controls when the folding controls appear on the gutter.",
    ),
    (
        "Text Editor",
        "editor.lightbulb.enabled",
        "Editor: Lightbulb Enabled",
        "Shows the lightbulb when the editor has code actions available.",
    ),
    (
        "Text Editor",
        "editor.codeActionWidget.showHeaders",
        "Editor: Code Action Widget Show Headers",
        "Groups actions under headers in the code action menu.",
    ),
    (
        "Text Editor",
        "editor.maxTokenizationLineLength",
        "Editor: Max Tokenization Line Length",
        "Lines longer than this limit will not be tokenized for performance reasons.",
    ),
    (
        "Text Editor",
        "editor.hover.delay",
        "Editor: Hover Delay",
        "Controls the delay in milliseconds after which the hover is shown.",
    ),
    (
        "Text Editor",
        "editor.hover.sticky",
        "Editor: Hover Sticky",
        "Controls whether the hover should remain visible when the mouse is moved over it.",
    ),
    (
        "Text Editor",
        "editor.hover.above",
        "Editor: Hover Above",
        "Prefer showing hovers above the line when there is enough space.",
    ),
    (
        "Text Editor",
        "editor.links",
        "Editor: Links",
        "Controls whether the editor should detect links and make them clickable.",
    ),
    (
        "Text Editor",
        "editor.colorDecorators",
        "Editor: Color Decorators",
        "Controls whether the editor should render the inline color decorators and color picker.",
    ),
    (
        "Text Editor",
        "diffEditor.renderSideBySide",
        "Diff Editor: Render Side By Side",
        "Controls whether the diff editor shows the diff side by side or inline.",
    ),
    (
        "Text Editor",
        "diffEditor.ignoreTrimWhitespace",
        "Diff Editor: Ignore Trim Whitespace",
        "When enabled, the diff editor ignores changes in leading or trailing whitespace.",
    ),
    (
        "Text Editor",
        "diffEditor.hideUnchangedRegions.enabled",
        "Diff Editor: Hide Unchanged Regions",
        "Controls whether to show collapsed unchanged regions in diff editor.",
    ),
    (
        "Workbench",
        "window.autoDetectColorScheme",
        "Window: Auto Detect Color Scheme",
        "Switch between the preferred dark and light themes when the system appearance changes.",
    ),
    (
        "Workbench",
        "workbench.preferredLightColorTheme",
        "Workbench: Preferred Light Color Theme",
        "Color theme used when the operating system uses light mode.",
    ),
    (
        "Workbench",
        "workbench.preferredDarkColorTheme",
        "Workbench: Preferred Dark Color Theme",
        "Color theme used when the operating system uses dark mode.",
    ),
    (
        "Workbench",
        "workbench.colorCustomizations",
        "Workbench: Color Customizations",
        "Override colors in the workbench, optionally for specific themes.",
    ),
    (
        "Text Editor",
        "editor.tokenColorCustomizations",
        "Editor: Token Color Customizations",
        "Override syntax colors and TextMate rules.",
    ),
    (
        "Text Editor",
        "editor.semanticTokenColorCustomizations",
        "Editor: Semantic Token Color Customizations",
        "Customize the colors of semantic tokens returned by a language server.",
    ),
    (
        "Workbench",
        "workbench.iconTheme",
        "Workbench: Icon Theme",
        "Select the file icon theme for the Explorer, editor tabs and other views. Select none to hide file icons.",
    ),
    (
        "Workbench",
        "workbench.productIconTheme",
        "Workbench: Product Icon Theme",
        "Specifies the product icon theme used for workbench actions and views.",
    ),
    (
        "Workbench",
        "workbench.editor.showIcons",
        "Workbench › Editor: Show Icons",
        "Show icons next to editor titles.",
    ),
    (
        "Workbench",
        "breadcrumbs.icons",
        "Breadcrumbs: Icons",
        "Render file and symbol icons in breadcrumbs.",
    ),
    (
        "Workbench",
        "workbench.colorTheme",
        "Workbench: Color Theme",
        "Specifies the color theme used in the workbench.",
    ),
    (
        "Workbench",
        "workbench.sideBar.location",
        "Workbench: Side Bar Location",
        "Controls the location of the primary side bar (left or right).",
    ),
    (
        "Workbench",
        "workbench.activityBar.location",
        "Workbench: Activity Bar Location",
        "Controls the location of the Activity Bar (default or hidden).",
    ),
    (
        "Workbench",
        "workbench.statusBar.visible",
        "Workbench: Status Bar Visible",
        "Controls the visibility of the status bar at the bottom of the workbench.",
    ),
    (
        "Workbench",
        "workbench.editor.splitInGroupLayout",
        "Workbench: Editor: Split In Group Layout",
        "Controls whether split editors in a group appear side by side, one above the other, or adapt to the available space.",
    ),
    (
        "Workbench",
        "workbench.editor.openSideBySideDirection",
        "Workbench: Editor: Open Side By Side Direction",
        "Controls the default direction for opening editors side by side or splitting the current editor.",
    ),
    (
        "Workbench",
        "workbench.editor.closeEmptyGroups",
        "Workbench: Editor: Close Empty Groups",
        "Close an editor group when its last editor closes.",
    ),
    (
        "Workbench",
        "workbench.editor.showTabs",
        "Workbench: Editor: Show Tabs",
        "Controls whether opened editors should show as tabs (multiple, single, none).",
    ),
    (
        "Workbench",
        "workbench.editor.enablePreview",
        "Workbench: Editor: Enable Preview",
        "Controls whether opened editors show as preview editors.",
    ),
    (
        "Workbench",
        "workbench.startupEditor",
        "Workbench: Startup Editor",
        "Controls which editor is shown at startup (welcomePage, none, readme).",
    ),
    (
        "Workbench",
        "workbench.tree.indent",
        "Workbench › Tree: Indent",
        "Controls the indentation in pixels for each level in a tree.",
    ),
    (
        "Workbench",
        "workbench.tree.renderIndentGuides",
        "Workbench: Tree Indent Guides",
        "Controls whether the tree should render indent guides.",
    ),
    (
        "Workbench",
        "breadcrumbs.enabled",
        "Breadcrumbs: Enabled",
        "Enable/disable navigation breadcrumbs.",
    ),
    (
        "Window",
        "window.zoomLevel",
        "Window: Zoom Level",
        "Adjust the default zoom level for all windows (-4 to 8).",
    ),
    (
        "Window",
        "window.menuBarVisibility",
        "Window: Menu Bar Visibility",
        "Control the visibility of the menu bar (classic, compact, hidden).",
    ),
    (
        "Chat",
        "chat.agent.enabled",
        "Chat: Agent Enabled",
        "Enable the AI Chat & Copilot panel in the secondary sidebar.",
    ),
    (
        "Chat",
        "chat.inlineChat.enabled",
        "Chat: Inline Chat Enabled",
        "Enable Ctrl+I inline editor chat.",
    ),
    (
        "Features",
        "files.autoSaveDelay",
        "Files: Auto Save Delay",
        "Controls the delay in ms after which an editor with unsaved changes is saved automatically.",
    ),
    (
        "Features",
        "files.eol",
        "Files: Eol",
        "The default end of line character (LF or CRLF).",
    ),
    (
        "Features",
        "files.encoding",
        "Files: Encoding",
        "The default character set encoding to use when reading and writing files.",
    ),
    (
        "Features",
        "files.exclude",
        "Files: Exclude",
        "Comma-separated folder/file names to exclude from Explorer (e.g. .git, target, node_modules).",
    ),
    (
        "Features",
        "files.trimTrailingWhitespace",
        "Files: Trim Trailing Whitespace",
        "When enabled, will trim trailing whitespace when saving a file.",
    ),
    (
        "Features",
        "files.insertFinalNewline",
        "Files: Insert Final Newline",
        "When enabled, insert a final newline at the end of the file when saving it.",
    ),
    (
        "Features",
        "files.trimFinalNewlines",
        "Files: Trim Final Newlines",
        "When enabled, will trim all new lines after the final new line at the end of the file when saving it.",
    ),
    (
        "Features",
        "explorer.compactFolders",
        "Explorer: Compact Folders",
        "Controls whether the explorer should render folders in a compact form.",
    ),
    (
        "Features",
        "explorer.confirmDelete",
        "Explorer: Confirm Delete",
        "Controls whether the explorer should ask for confirmation when deleting a file.",
    ),
    (
        "Features",
        "explorer.sortOrder",
        "Explorer: Sort Order",
        "Controls sorting order of files and folders in the explorer (default, mixed, filesFirst, type).",
    ),
    (
        "Features",
        "search.smartCase",
        "Search: Smart Case",
        "Search case-insensitively if the pattern is all lowercase, otherwise, search case-sensitively.",
    ),
    (
        "Features",
        "search.followSymlinks",
        "Search: Follow Symlinks",
        "Controls whether to follow symlinks while searching.",
    ),
    (
        "Features",
        "terminal.integrated.lineHeight",
        "Terminal › Integrated: Line Height",
        "Adjust the terminal line height as a multiplier of the default height.",
    ),
    (
        "Features",
        "terminal.integrated.tabs.enabled",
        "Terminal › Integrated › Tabs: Enabled",
        "Show the terminal list when more than one terminal is open.",
    ),
    (
        "Features",
        "terminal.integrated.copyOnSelection",
        "Terminal › Integrated: Copy On Selection",
        "Copy text when a terminal selection is made.",
    ),
    (
        "Features",
        "git.enabled",
        "Git: Enabled",
        "Enable Git support in trusted folders.",
    ),
    (
        "Features",
        "git.autoRepositoryDetection",
        "Git: Auto Repository Detection",
        "Look for Git repositories in subfolders of the open workspace.",
    ),
    (
        "Features",
        "git.repositoryScanMaxDepth",
        "Git: Repository Scan Max Depth",
        "Set the number of levels to scan below each workspace folder.",
    ),
    (
        "Features",
        "git.untrackedChanges",
        "Git: Untracked Changes",
        "Show untracked files together with modified files, in their own group, or hide them.",
    ),
    (
        "Features",
        "git.openDiffOnClick",
        "Git: Open Diff On Click",
        "Open a comparison when you select a changed file in Source Control.",
    ),
    (
        "Features",
        "git.showActionButton",
        "Git: Show Action Button",
        "Show the commit, publish or sync button in the Source Control view.",
    ),
    (
        "Features",
        "git.autofetchPeriod",
        "Git: Autofetch Period",
        "Set how many seconds to wait between automatic fetches when Autofetch is enabled.",
    ),
    (
        "Features",
        "debug.toolBarLocation",
        "Debug: Tool Bar Location",
        "Controls the location of the debug toolbar during a debug session.",
    ),
    (
        "Features",
        "debug.internalConsoleOptions",
        "Debug: Internal Console Options",
        "Controls when the Debug Console opens.",
    ),
    (
        "Features",
        "debug.saveBeforeStart",
        "Debug: Save Before Start",
        "Save changed files before starting a debug session.",
    ),
    (
        "Features",
        "task.saveBeforeRun",
        "Task: Save Before Run",
        "Controls whether files with pending changes are saved before running a task.",
    ),
    (
        "Features",
        "task.quickOpen.showAll",
        "Task: Quick Open Show All",
        "Shows detected tasks alongside configured tasks in the task picker.",
    ),
    (
        "Features",
        "testing.alwaysShowTestExplorer",
        "Testing: Always Show Test Explorer",
        "Keep the Testing icon in the Activity Bar even when there are no tests.",
    ),
    (
        "Features",
        "testing.automaticallyOpenTestResults",
        "Testing: Automatically Open Test Results",
        "Choose when a test run opens the results panel or Test Explorer.",
    ),
    (
        "Features",
        "testing.automaticallyOpenPeekView",
        "Testing: Automatically Open Peek View",
        "Choose when to show a failing test inside the editor.",
    ),
    (
        "Features",
        "testing.defaultGutterClickAction",
        "Testing: Default Gutter Click Action",
        "Choose what happens when clicking a test icon in the editor gutter.",
    ),
    (
        "Features",
        "testing.gutterEnabled",
        "Testing: Gutter Enabled",
        "Show test actions and results next to the line numbers.",
    ),
    (
        "Features",
        "testing.saveBeforeTest",
        "Testing: Save Before Test",
        "Save modified files before starting a test run.",
    ),
    (
        "Features",
        "markdown.preview.fontSize",
        "Markdown › Preview: Font Size",
        "Sets the font size in pixels for Markdown previews.",
    ),
    (
        "Features",
        "markdown.preview.lineHeight",
        "Markdown › Preview: Line Height",
        "Sets the Markdown preview line height as a multiple of the font size.",
    ),
    (
        "Features",
        "markdown.preview.breaks",
        "Markdown › Preview: Breaks",
        "Show single line breaks as new lines in the Markdown preview.",
    ),
    (
        "Features",
        "markdown.preview.doubleClickToSwitchToEditor",
        "Markdown › Preview: Double Click To Switch To Editor",
        "Double-click the preview to reveal the corresponding source line.",
    ),
    (
        "Features",
        "markdown.preview.linkify",
        "Markdown › Preview: Linkify",
        "Turn plain web addresses into clickable links.",
    ),
    (
        "Features",
        "markdown.preview.typographer",
        "Markdown › Preview: Typographer",
        "Use typographic quotes, dashes and ellipses in prose.",
    ),
    (
        "Features",
        "markdown.preview.scrollEditorWithPreview",
        "Markdown › Preview: Scroll Editor With Preview",
        "Scroll the source editor when you scroll the Markdown preview.",
    ),
    (
        "Features",
        "markdown.preview.scrollPreviewWithEditor",
        "Markdown › Preview: Scroll Preview With Editor",
        "Scroll the Markdown preview when you scroll the source editor.",
    ),
    (
        "Features",
        "markdown.preview.markEditorSelection",
        "Markdown › Preview: Mark Editor Selection",
        "Mark the current source line in the Markdown preview.",
    ),
    (
        "Features",
        "markdown.preview.frontMatter",
        "Markdown › Preview: Front Matter",
        "Choose how to display YAML front matter at the start of the document.",
    ),
    (
        "Features",
        "markdown.preview.openMarkdownLinks",
        "Markdown › Preview: Open Markdown Links",
        "Open local Markdown links as a preview or in a text editor.",
    ),
    (
        "Features",
        "notebook.lineNumbers",
        "Notebook: Line Numbers",
        "Controls whether to display line numbers in notebook cells.",
    ),
    (
        "Features",
        "notebook.globalToolbar",
        "Notebook: Global Toolbar",
        "Show the toolbar above the cells in a notebook.",
    ),
    (
        "Features",
        "notebook.markup.fontSize",
        "Notebook › Markup: Font Size",
        "Controls the font size in pixels of rendered Markdown in notebooks.",
    ),
    (
        "Features",
        "notebook.output.fontSize",
        "Notebook › Output: Font Size",
        "Font size in pixels for text outputs. Set to zero to use the editor font size.",
    ),
    (
        "Features",
        "notebook.output.textLineLimit",
        "Notebook › Output: Text Line Limit",
        "Sets the number of lines of text to show before offering to expand a long output.",
    ),
    (
        "Features",
        "debug.showInStatusBar",
        "Debug: Show In Status Bar",
        "Controls when the selected debug configuration appears in the status bar.",
    ),
    (
        "Features",
        "terminal.integrated.fontSize",
        "Terminal: Integrated: Font Size",
        "Controls the font size in pixels of the terminal.",
    ),
    (
        "Features",
        "terminal.integrated.cursorStyle",
        "Terminal: Integrated: Cursor Style",
        "Controls the style of terminal cursor (block, line, underline).",
    ),
    (
        "Features",
        "terminal.integrated.cursorBlinking",
        "Terminal: Integrated: Cursor Blinking",
        "Controls whether the terminal cursor blinks.",
    ),
    (
        "Features",
        "terminal.integrated.scrollback",
        "Terminal: Integrated: Scrollback",
        "Controls the maximum amount of lines the terminal keeps in its buffer.",
    ),
    (
        "Features",
        "terminal.integrated.shellIntegration.enabled",
        "Terminal: Integrated: Shell Integration",
        "Determines whether or not shell integration command status dots are shown.",
    ),
    (
        "Features",
        "git.autofetch",
        "Git: Autofetch",
        "Periodically fetch changes from your remotes.",
    ),
    (
        "Features",
        "git.confirmSync",
        "Git: Confirm Sync",
        "Confirm before synchronizing Git repositories.",
    ),
    (
        "Features",
        "git.enableSmartCommit",
        "Git: Enable Smart Commit",
        "Commit all changes when there are no staged changes.",
    ),
    (
        "Features",
        "git.decorations.enabled",
        "Git: Decorations Enabled",
        "Controls whether Git contributes colors and badges to the Explorer and editor gutter.",
    ),
    (
        "Features",
        "debug.inlineValues",
        "Debug: Inline Values",
        "Show variable values inline in editor while debugging.",
    ),
    (
        "Application",
        "telemetry.telemetryLevel",
        "Telemetry: Telemetry Level",
        "Controls usage data sent to telemetry (off, crash, error, all).",
    ),
    (
        "Security",
        "security.workspace.trust.enabled",
        "Security: Workspace Trust Enabled",
        "Controls whether or not Workspace Trust is enabled within rust-code.",
    ),
    (
        "Extensions",
        "extensions.autoUpdate",
        "Extensions: Auto Update",
        "Controls automatic updating of extensions.",
    ),
    (
        "Text Editor",
        "editor.mouseWheelScrollSensitivity",
        "Editor: Mouse Wheel Scroll Sensitivity",
        "Multiplies the scroll distance of each mouse wheel event.",
    ),
    (
        "Text Editor",
        "editor.scrollBeyondLastColumn",
        "Editor: Scroll Beyond Last Column",
        "Number of extra columns available when horizontally scrolling.",
    ),
    (
        "Text Editor",
        "editor.stickyScroll.maxLineCount",
        "Editor › Sticky Scroll: Max Line Count",
        "Maximum number of nested scope headers shown while scrolling.",
    ),
    (
        "Text Editor",
        "editor.wrappingIndent",
        "Editor: Wrapping Indent",
        "Controls the indentation of wrapped lines.",
    ),
    (
        "Text Editor",
        "editor.autoClosingQuotes",
        "Editor: Auto Closing Quotes",
        "Controls whether the editor automatically closes quotes.",
    ),
    (
        "Text Editor",
        "editor.autoClosingDelete",
        "Editor: Auto Closing Delete",
        "Controls whether deleting an opening character removes its closing character.",
    ),
    (
        "Text Editor",
        "editor.autoClosingOvertype",
        "Editor: Auto Closing Overtype",
        "Controls whether typing a closing character moves over an existing one.",
    ),
    (
        "Text Editor",
        "editor.autoSurround",
        "Editor: Auto Surround",
        "Controls whether typing quotes or brackets surrounds a selection.",
    ),
    (
        "Text Editor",
        "editor.autoIndent",
        "Editor: Auto Indent",
        "Controls how the editor adjusts indentation after you press Enter.",
    ),
    (
        "Text Editor",
        "editor.semanticHighlighting.enabled",
        "Editor › Semantic Highlighting: Enabled",
        "Use semantic highlighting when provided by a language server.",
    ),
    (
        "Text Editor",
        "editor.cursorWidth",
        "Editor: Cursor Width",
        "Controls the width of the cursor in pixels.",
    ),
    (
        "Workbench",
        "workbench.editor.useModal",
        "Workbench › Editor: Use Modal",
        "Choose whether Settings and Keyboard Shortcuts open in a modal editor or in the active editor group.",
    ),
    (
        "Features",
        "search.exclude",
        "Search: Exclude",
        "Configure glob patterns to exclude from searches.",
    ),
    (
        "Features",
        "search.useIgnoreFiles",
        "Search: Use Ignore Files",
        "Exclude files ignored by your source control when searching.",
    ),
    (
        "Features",
        "files.associations",
        "Files: Associations",
        "Configure associations between file patterns and language identifiers.",
    ),
];
pub(super) const CATEGORIES: &[&str] = &[
    "Commonly Used",
    "Text Editor",
    "Workbench",
    "Window",
    "Chat",
    "Features",
    "Application",
    "Security",
    "Extensions",
];
pub(super) const COMMON: &[&str] = &[
    "editor.fontSize",
    "editor.formatOnSave",
    "files.autoSave",
    "editor.defaultFormatter",
    "editor.fontFamily",
    "editor.fontWeight",
    "editor.lineHeight",
    "editor.tabSize",
    "editor.insertSpaces",
    "editor.renderWhitespace",
    "editor.wordWrap",
    "editor.minimap.enabled",
    "editor.cursorStyle",
    "workbench.colorTheme",
    "files.exclude",
    "files.associations",
];
pub(super) fn subgroup(id: &str) -> &'static str {
    match id {
        "editor.fontSize" | "editor.fontFamily" | "editor.fontWeight" | "editor.lineHeight" => {
            "Font"
        }
        "editor.cursorStyle" | "editor.cursorBlinking" | "editor.cursorWidth" => "Cursor",
        "editor.formatOnSave" | "editor.defaultFormatter" => "Formatting",
        "editor.minimap.enabled" | "editor.minimap.side" => "Minimap",
        "editor.stickyScroll.enabled" | "editor.stickyScroll.maxLineCount" => "Sticky Scroll",
        "editor.quickSuggestions"
        | "editor.suggest.showWords"
        | "editor.inlineSuggest.enabled"
        | "editor.parameterHints.cycle"
        | "editor.parameterHints.enabled"
        | "editor.hover.enabled" => "Suggestions",
        "workbench.colorTheme" | "workbench.iconTheme" | "workbench.productIconTheme" => {
            "Appearance"
        }
        "workbench.editor.splitInGroupLayout"
        | "workbench.editor.openSideBySideDirection"
        | "workbench.editor.closeEmptyGroups"
        | "workbench.editor.showTabs"
        | "workbench.editor.enablePreview"
        | "workbench.editor.useModal" => "Editor Management",
        "breadcrumbs.enabled" | "breadcrumbs.icons" => "Breadcrumbs",
        id if id.starts_with("diffEditor.") => "Diff Editor",
        id if id.starts_with("files.") => "Files",
        id if id.starts_with("terminal.") => "Terminal",
        id if id.starts_with("explorer.") => "Explorer",
        id if id.starts_with("search.") => "Search",
        id if id.starts_with("git.") => "Git",
        id if id.starts_with("debug.") => "Debug",
        _ => "",
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Toggle(bool),
    Number(f64, f64, f64),
    Select(&'static [&'static str]),
    Text(&'static str),
    Json,
}

pub(super) fn kind(id: &str) -> Kind {
    use Kind::*;
    match id {
        "editor.fontSize" => Number(14., 6., 72.),
        "editor.lineHeight" => Number(0., 0., 120.),
        "editor.tabSize" => Number(4., 1., 16.),
        "editor.multiCursorModifier" => Select(&["alt", "ctrlCmd"]),
        "editor.multiCursorPaste" => Select(&["spread", "full"]),
        "editor.multiCursorLimit" => Number(10000., 1., 10000.),
        "editor.columnSelection" => Toggle(false),
        "editor.emptySelectionClipboard" => Toggle(true),
        "editor.wordSeparators" => Text(crate::app::multicursor::SEPARATORS),
        "terminal.integrated.lineHeight" => Number(1., 1., 3.),
        "terminal.integrated.tabs.enabled" => Toggle(true),
        "terminal.integrated.copyOnSelection" => Toggle(false),
        "diffEditor.useInlineViewWhenSpaceIsLimited" => Toggle(true),
        "diffEditor.renderSideBySideInlineBreakpoint" => Number(900., 300., 10000.),
        "diffEditor.hideUnchangedRegions.contextLineCount" => Number(3., 0., 1000.),
        "diffEditor.hideUnchangedRegions.minimumLineCount" => Number(3., 1., 10000.),
        "git.enabled" => Toggle(true),
        "git.autoRepositoryDetection" => Toggle(true),
        "git.repositoryScanMaxDepth" => Number(1., 0., 8.),
        "git.untrackedChanges" => Select(&["mixed", "separate", "hidden"]),
        "git.openDiffOnClick" => Toggle(true),
        "git.showActionButton" => Toggle(true),
        "git.autofetchPeriod" => Number(180., 30., 86400.),
        "debug.toolBarLocation" => Select(&["floating", "docked", "hidden"]),
        "debug.internalConsoleOptions" => {
            Select(&["openOnSessionStart", "openOnFirstSessionStart", "neverOpen"])
        }
        "debug.saveBeforeStart" => Toggle(true),
        "task.saveBeforeRun" => Select(&["always", "never"]),
        "task.quickOpen.showAll" => Toggle(false),
        "testing.alwaysShowTestExplorer" => Toggle(false),
        "testing.automaticallyOpenTestResults" => Select(&[
            "openOnTestStart",
            "openOnTestFailure",
            "openExplorerOnTestStart",
            "neverOpen",
        ]),
        "testing.automaticallyOpenPeekView" => {
            Select(&["failureInVisibleDocument", "failureAnywhere", "never"])
        }
        "testing.defaultGutterClickAction" => Select(&["run", "debug", "contextMenu"]),
        "testing.gutterEnabled" => Toggle(true),
        "testing.saveBeforeTest" => Toggle(true),
        "markdown.preview.fontSize" => Number(14., 8., 72.),
        "markdown.preview.lineHeight" => Number(1.6, 1., 4.),
        "markdown.preview.breaks" => Toggle(false),
        "markdown.preview.doubleClickToSwitchToEditor" => Toggle(false),
        "markdown.preview.linkify" => Toggle(true),
        "markdown.preview.typographer" => Toggle(false),
        "markdown.preview.scrollEditorWithPreview" => Toggle(true),
        "markdown.preview.scrollPreviewWithEditor" => Toggle(true),
        "markdown.preview.markEditorSelection" => Toggle(false),
        "markdown.preview.frontMatter" => Select(&["table", "hide", "codeBlock"]),
        "markdown.preview.openMarkdownLinks" => Select(&["inPreview", "inEditor"]),
        "notebook.lineNumbers" => Select(&["off", "on"]),
        "notebook.globalToolbar" => Toggle(true),
        "notebook.markup.fontSize" => Number(17., 8., 72.),
        "notebook.output.fontSize" => Number(0., 0., 72.),
        "notebook.output.textLineLimit" => Number(30., 1., 5000.),
        "editor.inlayHints.fontSize" => Number(0., 0., 72.),
        "editor.codeLensFontSize" => Number(0., 0., 72.),
        "editor.showFoldingControls" => Select(&["mouseover", "always", "never"]),
        "editor.lightbulb.enabled" => Select(&["onCode", "on", "off"]),
        "editor.codeActionWidget.showHeaders" => Toggle(true),
        "debug.showInStatusBar" => Select(&["onFirstSessionStart", "always", "never"]),
        "editor.maxTokenizationLineLength" => Number(20000., 1., 10000000.),
        "editor.hover.delay" => Number(300., 0., 60000.),
        "editor.cursorWidth" => Number(2., 1., 20.),
        "files.autoSaveDelay" => Number(1000., 0., 3600000.),
        "editor.wordWrapColumn" => Number(80., 1., 10000.),
        "editor.scrollBeyondLastColumn" => Number(4., 0., 200.),
        "editor.stickyScroll.maxLineCount" => Number(5., 1., 10.),
        "editor.mouseWheelScrollSensitivity" => Number(1., 0.01, 100.),
        "window.zoomLevel" => Number(0., -5., 8.),
        "terminal.integrated.fontSize" => Number(14., 6., 64.),
        "terminal.integrated.scrollback" => Number(1000., 0., 1000000.),
        "editor.fontFamily" => Text("'Droid Sans Mono', 'monospace', monospace"),
        "editor.fontWeight" => Text("normal"),
        "files.exclude" | "files.associations" | "search.exclude" | "editor.rulers" => Json,
        "editor.defaultFormatter" => Select(&["None", "LSP / Built-in"]),
        "editor.renderLineHighlight" => Select(&["line", "all", "gutter", "none"]),
        "editor.inlayHints.enabled" => {
            Select(&["on", "off", "onUnlessPressed", "offUnlessPressed"])
        }
        "editor.occurrencesHighlight" => Select(&["singleFile", "off"]),
        "editor.renderWhitespace" => Select(&["selection", "none", "boundary", "trailing", "all"]),
        "editor.wordBasedSuggestions" => Select(&[
            "matchingDocuments",
            "currentDocument",
            "allDocuments",
            "off",
        ]),
        "editor.acceptSuggestionOnEnter" => Select(&["on", "smart", "off"]),
        "editor.snippetSuggestions" => Select(&["inline", "top", "bottom", "none"]),
        "editor.tabCompletion" => Select(&["off", "on", "onlySnippets"]),
        "editor.suggest.insertMode" => Select(&["insert", "replace"]),
        "editor.wordWrap" => Select(&["off", "on", "wordWrapColumn", "bounded"]),
        "editor.wrappingIndent" => Select(&["same", "none", "indent", "deepIndent"]),
        "editor.lineNumbers" => Select(&["on", "off", "relative"]),
        "editor.cursorStyle" => Select(&[
            "line",
            "block",
            "underline",
            "line-thin",
            "block-outline",
            "underline-thin",
        ]),
        "editor.cursorBlinking" => Select(&["blink", "smooth", "phase", "expand", "solid"]),
        "editor.minimap.side" => Select(&["right", "left"]),
        "editor.autoClosingBrackets" | "editor.autoClosingQuotes" => {
            Select(&["languageDefined", "always", "beforeWhitespace", "never"])
        }
        "editor.autoClosingDelete" | "editor.autoClosingOvertype" => {
            Select(&["auto", "always", "never"])
        }
        "editor.autoSurround" => Select(&["languageDefined", "quotes", "brackets", "never"]),
        "editor.autoIndent" => Select(&["full", "none", "keep", "brackets", "advanced"]),
        "workbench.sideBar.location" => Select(&["left", "right"]),
        "workbench.activityBar.location" => Select(&["default", "hidden"]),
        "workbench.editor.splitInGroupLayout" => Select(&["horizontal", "vertical", "auto"]),
        "workbench.editor.openSideBySideDirection" => Select(&["right", "down"]),
        "workbench.editor.closeEmptyGroups" => Toggle(true),
        "workbench.editor.showTabs" => Select(&["multiple", "single", "none"]),
        "workbench.editor.useModal" => Select(&["some", "none"]),
        "workbench.tree.indent" => Number(8., 4., 40.),
        "workbench.tree.renderIndentGuides" => Select(&["onHover", "always", "none"]),
        "workbench.startupEditor" => Select(&["welcomePage", "none", "newUntitledFile"]),
        "window.menuBarVisibility" => Select(&["classic", "compact", "hidden"]),
        "files.autoSave" => Select(&["off", "afterDelay", "onFocusChange", "onWindowChange"]),
        "files.eol" => Select(&["auto", "LF", "CRLF"]),
        "files.encoding" => Select(&[
            "utf8",
            "utf8bom",
            "utf16le",
            "utf16be",
            "latin1",
            "windows1252",
        ]),
        "explorer.sortOrder" => Select(&["default", "mixed", "filesFirst", "type", "modified"]),
        "terminal.integrated.cursorStyle" => Select(&["block", "line", "underline"]),
        "telemetry.telemetryLevel" => Select(&["off"]),
        "workbench.iconTheme" => Select(&[
            "vs-seti",
            "vs-minimal",
            "vscode-modern-icons",
            "vscode-modern-color-icons",
            "none",
        ]),
        "workbench.productIconTheme" => Select(&["Default"]),
        "breadcrumbs.icons" | "workbench.editor.showIcons" => Toggle(true),
        "workbench.colorTheme" | "workbench.preferredDarkColorTheme" => Select(&["Dark 2026"]),
        "workbench.preferredLightColorTheme" => Select(&["Light 2026"]),
        "window.autoDetectColorScheme" => Toggle(false),
        "workbench.colorCustomizations"
        | "editor.semanticTokenColorCustomizations"
        | "editor.tokenColorCustomizations" => Json,
        "editor.formatOnSave"
        | "editor.linkedEditing"
        | "editor.smoothScrolling"
        | "files.trimTrailingWhitespace"
        | "files.insertFinalNewline"
        | "files.trimFinalNewlines"
        | "editor.guides.bracketPairs"
        | "git.autofetch"
        | "git.enableSmartCommit"
        | "search.smartCase"
        | "terminal.integrated.cursorBlinking"
        | "debug.inlineValues"
        | "diffEditor.hideUnchangedRegions.enabled"
        | "extensions.autoUpdate" => Toggle(false),
        _ => Toggle(true),
    }
}

pub(super) fn display(id: &str, value: Option<&Value>) -> String {
    if let Some(value) = value {
        match value {
            Value::Null if id == "workbench.iconTheme" => return "none".into(),
            Value::String(text) if id == "files.eol" => {
                return match text.as_str() {
                    "\n" => "LF",
                    "\r\n" => "CRLF",
                    s => s,
                }
                .into();
            }
            Value::String(text) => return text.clone(),
            Value::Bool(b) => return b.to_string(),
            Value::Number(n) => return n.as_f64().unwrap_or_default().to_string(),
            _ => {}
        }
    }
    match kind(id) {
        Kind::Toggle(b) => b.to_string(),
        Kind::Select(items) => items[0].into(),
        Kind::Text(text) => text.into(),
        Kind::Number(default, ..) => default.to_string(),
        Kind::Json => "Edit in settings.json".into(),
    }
}

pub(super) fn parse(id: &str, text: &str) -> Result<Value, String> {
    match kind(id) {
        Kind::Number(_, min, max) => {
            let value = text
                .trim()
                .parse::<f64>()
                .map_err(|_| "Enter a number.".to_owned())?;
            if !value.is_finite() || value < min || value > max {
                return Err(format!("Enter a value between {min} and {max}."));
            }
            if value.fract() == 0. {
                return Ok(json!(value as i64));
            }
            if !matches!(
                id,
                "terminal.integrated.lineHeight"
                    | "editor.mouseWheelScrollSensitivity"
                    | "editor.fontSize"
                    | "editor.lineHeight"
            ) {
                return Err("Enter a whole number.".into());
            }
            Ok(json!(value))
        }
        Kind::Toggle(_) => match text {
            "true" => Ok(json!(true)),
            "false" => Ok(json!(false)),
            _ => Err("Expected a checkbox value.".into()),
        },
        Kind::Select(_) if id == "files.eol" => Ok(json!(match text {
            "LF" => "\n",
            "CRLF" => "\r\n",
            other => other,
        })),
        Kind::Select(_) if id == "workbench.iconTheme" && text == "none" => Ok(Value::Null),
        Kind::Select(_) if id == "editor.defaultFormatter" && text == "None" => Ok(Value::Null),
        Kind::Text(_) | Kind::Select(_) => Ok(json!(text)),
        Kind::Json => Err("Edit this property in settings.json.".into()),
    }
}

pub(super) fn matches_filter(item: Item, query: &str, modified: bool) -> bool {
    let (cat, id, name, desc) = item;
    let id = id.to_ascii_lowercase();
    let terms = format!("{name} {desc} {id}").to_lowercase();
    let group = subgroup(item.1).to_ascii_lowercase();
    query.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        if word == "@modified" {
            return modified;
        }
        if let Some(key) = word.strip_prefix("@id:") {
            return key.is_empty() || key == id;
        }
        if let Some(key) = word.strip_prefix("@feature:") {
            return cat.eq_ignore_ascii_case(key) || group.contains(key) || id.starts_with(key);
        }
        if let Some(key) = word.strip_prefix("@ext:") {
            return id.starts_with(key) || id.starts_with(key.trim_start_matches("vscode."));
        }
        if let Some(key) = word.strip_prefix("@tag:") {
            return match key {
                "modified" => modified,
                "usesonlineservices" => id.starts_with("chat.") || id == "git.autofetch",
                "workspaceTrust" | "workspacetrust" => id.contains("trust"),
                _ => terms.contains(key),
            };
        }
        if word.starts_with("@lang:") {
            return id.starts_with("editor.")
                || id.starts_with("files.")
                || id.starts_with("diffeditor.");
        }
        terms.contains(&word)
    })
}
