use super::*;

pub(super) fn stroke(mods: egui::Modifiers, key: Key) -> String {
    let mut result = String::new();
    if mods.ctrl {
        result.push_str("ctrl+");
    }
    if mods.shift {
        result.push_str("shift+");
    }
    if mods.alt {
        result.push_str("alt+");
    }
    if mods.mac_cmd {
        result.push_str("cmd+");
    }
    // Key::symbol_or_name uses a typographic minus and arrow glyphs.
    let token = match key {
        Key::Pipe if mods.shift => "\\",
        Key::Quote => "'",
        Key::Minus => "-",
        Key::Plus => "plus",
        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => key.name(),
        _ => key.symbol_or_name(),
    };
    result.push_str(&token.to_ascii_lowercase());
    result
}

pub(super) fn strokes(events: &[egui::Event]) -> Vec<(usize, String)> {
    use egui::Event::*;
    let mut keys = Vec::new();
    for (index, event) in events.iter().enumerate() {
        let combo = match event {
            Key {
                pressed: true,
                key,
                modifiers,
                ..
            } if !controls::is_modifier(*key) => stroke(*modifiers, *key),
            Copy => "ctrl+c".into(),
            Cut => "ctrl+x".into(),
            Paste(_) => "ctrl+v".into(),
            _ => continue,
        };
        keys.push((index, combo));
    }
    keys
}

pub(super) fn display(keys: &str) -> String {
    keys.split_whitespace()
        .map(|chord| {
            chord
                .split('+')
                .map(|key| match key {
                    "ctrl" => "Ctrl".to_owned(),
                    "alt" => "Alt".to_owned(),
                    "shift" => "Shift".to_owned(),
                    "cmd" => "Cmd".to_owned(),
                    "left" | "right" | "up" | "down" => {
                        format!("{}{}Arrow", key[..1].to_uppercase(), &key[1..])
                    }
                    "pageup" => "PageUp".to_owned(),
                    "pagedown" => "PageDown".to_owned(),
                    _ if key.len() <= 1 || key.starts_with('f') => key.to_uppercase(),
                    _ => {
                        let mut letters = key.chars();
                        format!(
                            "{}{}",
                            letters.next().unwrap().to_uppercase(),
                            letters.as_str()
                        )
                    }
                })
                .collect::<Vec<_>>()
                .join("+")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, PartialEq)]
enum Resolve {
    Native,
    Consume,
    Wait,
    Run(String),
}

fn text_for_key(key: &str, text: &str) -> bool {
    let base = key.rsplit('+').next().unwrap_or_default();
    if base.eq_ignore_ascii_case(text) || base == "space" && text == " " {
        return true;
    }
    // winit reports a physical digit key and a separate, shifted text event.
    // The latter must follow a handled Alt+Shift+number shortcut into the filter.
    key.split('+').any(|k| k == "shift")
        && text
            == match base {
                "0" => ")",
                "1" => "!",
                "2" => "@",
                "3" => "#",
                "4" => "$",
                "5" => "%",
                "6" => "^",
                "7" => "&",
                "8" => "*",
                "9" => "(",
                "\\" => "|",
                "/" => "?",
                "[" => "{",
                "]" => "}",
                "," => "<",
                "." => ">",
                "-" => "_",
                "=" => "+",
                ";" => ":",
                "'" => "\"",
                "\u{60}" => "~",
                _ => return false,
            }
}

fn decide(
    combination: &str,
    user: &[Row],
    extensions: &[Row],
    enabled: impl Fn(&str) -> bool,
    terminal: bool,
) -> Resolve {
    let prefix = format!("{combination} ");
    for r in user
        .iter()
        .rev()
        .filter(|r| !r.id.starts_with('-'))
        .chain(extensions.iter().filter(|r| !r.removed_by(user)))
    {
        if r.key == combination && enabled(&r.when) {
            return Resolve::Run(r.id.clone());
        }
        if r.key.starts_with(&prefix) && enabled(&r.when) {
            return Resolve::Wait;
        }
    }
    let chord = combination.contains(' ');
    // On Linux Shift+Alt+A is a reserved shortcut. Do not let its
    // text event replace an editor selection on X11.
    let mut disabled = cfg!(target_os = "linux") && combination == "shift+alt+a" && !terminal;
    for r in system_rows() {
        if !terminal && r.key.starts_with(&prefix) && !r.removed_by(user) {
            return Resolve::Wait;
        }
        if r.key != combination || !enabled(&r.when) {
            continue;
        }
        if r.removed_by(user) {
            disabled = true;
            continue;
        }
        // Most single-stroke defaults are handled in the workbench and editor
        // to preserve focus-sensitive behavior (terminal, snippets and IME).
        if chord
            || r.id.starts_with("editor.action.inlineSuggest.")
            || groups::COMMANDS
                .iter()
                .chain(gallery::COMMANDS)
                .any(|entry| entry.0 == r.id)
            || matches!(
                r.id.as_str(),
                "editor.action.addCursorsToLineEnds"
                    | "editor.action.changeAll"
                    | "editor.action.formatDocument"
                    | "editor.action.quickFix"
                    | "editor.action.refactor"
                    | "editor.action.organizeImports"
                    | "editor.action.peekDefinition"
                    | "workbench.action.files.copyPathOfActiveFile"
                    | "copyRelativeFilePath"
                    | "workbench.action.terminal.resizePaneLeft"
                    | "workbench.action.terminal.resizePaneRight"
                    | "workbench.action.terminal.split"
            )
        {
            return Resolve::Run(r.id.clone());
        }
        return Resolve::Native;
    }
    if disabled || chord {
        Resolve::Consume
    } else {
        Resolve::Native
    }
}

impl VSCodeClone {
    fn binding_matches(&self, when: &str) -> bool {
        when.is_empty() || context::When::parse(when).matches(&self.context_keys())
    }
    pub(in crate::app) fn context_keys(&self) -> context::Keys {
        let tab = self.tabs.get(self.active_tab);
        let mut context = self.extension_context.clone();
        let ghost = self.inline_visible();
        for (name, value) in [
            ("editorTextFocus", self.editor_focused),
            ("editorFocus", self.editor_focused),
            ("textInputFocus", self.editor_focused),
            ("inputFocus", self.editor_focused || self.command_palette),
            ("terminalFocus", self.terminal_focused),
            ("inQuickOpen", self.command_palette),
            ("inCommandPalette", self.command_palette),
            ("sideBarVisible", self.sidebar_visible),
            ("panelVisible", self.panel_visible),
            ("filesExplorerFocus", self.explorer.focused),
            (
                "explorerViewletVisible",
                self.sidebar_visible && self.activity == Activity::Explorer,
            ),
            ("editorIsOpen", tab.is_some()),
            ("isWeb", false),
            (
                "notebookEditorFocused",
                tab.is_some_and(|t| {
                    t.notebook_editor() && t.notebook.as_ref().is_some_and(|v| v.focused())
                }) && !self.terminal_focused
                    && !self.explorer.focused,
            ),
            (
                "notebookCellEditorFocused",
                tab.is_some_and(|t| {
                    t.notebook_editor() && t.notebook.as_ref().is_some_and(|v| v.editing())
                }),
            ),
            (
                "terminalSplitTerminalActive",
                self.terminals.split_active(self.active_terminal),
            ),
            ("inlineSuggestionVisible", ghost),
            ("cursorBeforeGhostText", ghost),
            ("suggestWidgetVisible", self.suggest.visible()),
            ("inDebugMode", self.debug_active),
            ("editorReadonly", tab.is_none_or(|t| !t.text_editable())),
            ("editorHasSelection", self.editor_selection_len > 0),
            ("isWorkspaceTrusted", self.workspace_trusted),
            ("isLinux", cfg!(target_os = "linux")),
            ("isMac", cfg!(target_os = "macos")),
            ("isWindows", cfg!(windows)),
        ] {
            context.insert(name.into(), Value::Bool(value));
        }
        if let Some(t) = tab {
            context.insert(
                "editorLangId".into(),
                Value::String(
                    picker::language_id(&Self::language_for(t))
                        .unwrap_or_else(|| "plaintext".to_owned()),
                ),
            );
        }
        if let Some(path) = tab.and_then(|t| t.path.as_ref()) {
            context::set_resource(&mut context, path);
            context.insert("resourceLangId".into(), context["editorLangId"].clone());
        }
        context.insert(
            "workspaceFolderCount".into(),
            serde_json::json!(self.scope.folders.len()),
        );
        context.insert(
            "workbenchState".into(),
            Value::from(match self.scope.folders.len() {
                0 => "empty",
                1 => "folder",
                _ => "workspace",
            }),
        );
        context
    }

    pub(in crate::app) fn resolve_bindings(&mut self, ctx: &egui::Context) -> Vec<String> {
        if self
            .bindings
            .prefix
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed().as_secs_f32() >= 5.0)
            || !ctx.input(|i| i.focused)
        {
            self.bindings.prefix = None;
        }
        let (events, keys) = ctx.input(|i| {
            let keys = strokes(&i.events);
            (
                if keys.is_empty() {
                    Vec::new()
                } else {
                    i.events.clone()
                },
                keys,
            )
        });
        if keys.is_empty() {
            return vec![];
        }
        self.bindings.reload();
        let mut extensions = vec![];
        for info in &self.extension_host.infos {
            if !self.workspace_trusted {
                continue;
            }
            for (key, id, when) in &info.keybindings {
                extensions.push(Row {
                    id: id.clone(),
                    title: String::new(),
                    key: normalize(key),
                    when: when.clone(),
                    source: Source::Extension(info.id.clone()),
                    modified: false,
                });
            }
        }
        let mut actions = vec![];
        let mut ignored = HashSet::new();
        for (index, key) in keys {
            let previous = self.bindings.prefix.take();
            let chord = if let Some((first, _)) = &previous {
                format!("{first} {key}")
            } else {
                key.clone()
            };
            let resolution = decide(
                &chord,
                &self.bindings.user,
                &extensions,
                |when| self.binding_matches(when),
                self.terminal_focused,
            );
            match resolution {
                Resolve::Native => continue,
                Resolve::Wait => {
                    self.bindings.prefix = Some((chord, Instant::now()));
                    ctx.request_repaint_after(std::time::Duration::from_secs(5));
                }
                Resolve::Run(command) => actions.push(command),
                Resolve::Consume => {
                    if previous.is_some() && key != "escape" {
                        self.notify(format!(
                            "The key combination ({}) is not a command.",
                            display(&chord)
                        ));
                    }
                }
            }
            ignored.insert(index);
            // Consume only the text paired with this physical key. A frame
            // can also contain the first character typed into the next view.
            if let Some(egui::Event::Text(s)) = events.get(index + 1)
                && text_for_key(&key, s)
            {
                ignored.insert(index + 1);
            }
        }
        if !ignored.is_empty() {
            ctx.input_mut(|i| {
                let mut index = 0;
                i.events.retain(|_| {
                    index += 1;
                    !ignored.contains(&(index - 1))
                });
            });
        }
        actions
    }
}

pub(in crate::app) fn palette_action(command: &str) -> Option<&'static str> {
    if let Some(entry) = groups::COMMANDS
        .iter()
        .chain(gallery::COMMANDS)
        .chain(notebook::COMMANDS)
        .find(|entry| entry.0 == command)
    {
        return Some(entry.2);
    }
    Some(match command {
        "editor.action.quickFix" => "quick-fix",
        "editor.action.refactor" => "code-refactor",
        "editor.action.sourceAction" => "source-action",
        "editor.action.organizeImports" => "organize-imports",
        "editor.action.fixAll" => "code-fix-all",
        "notifications.showList" => "notice-show",
        "notifications.hideList" => "notice-hide",
        "notifications.toggleList" => "notice-toggle",
        "notifications.hideToasts" => "notice-hide-toasts",
        "notifications.clearAll" => "notice-clear",
        "notifications.toggleDoNotDisturbMode" => "notice-dnd",
        "notification.acceptPrimaryAction" => "notice-accept",
        "workbench.action.terminal.focusNextPane" => "terminal-pane-next",
        "workbench.action.terminal.focusPreviousPane" => "terminal-pane-prev",
        "workbench.action.terminal.resizePaneLeft" => "terminal-resize-left",
        "workbench.action.terminal.resizePaneRight" => "terminal-resize-right",
        "workbench.action.terminal.join" => "terminal-join",
        "workbench.action.terminal.unsplit" => "terminal-unsplit",
        "workbench.action.terminal.killAll" => "terminal-kill-all",
        "workbench.action.terminal.rename" => "terminal-rename",
        "editor.action.inlineSuggest.commit" => "inline-accept",
        "editor.action.inlineSuggest.acceptNextWord" => "inline-word",
        "editor.action.inlineSuggest.trigger" => "inline-trigger",
        "editor.action.inlineSuggest.showNext" => "inline-next",
        "editor.action.inlineSuggest.showPrevious" => "inline-prev",
        "editor.action.inlineSuggest.hide" => "inline-hide",
        "workbench.extensions.installExtension" => "ext-install",
        "workbench.extensions.action.focusExtensionsView" | "workbench.view.extensions" => {
            "extensions"
        }
        "workbench.action.compareEditor.nextChange" => "diff-next",
        "workbench.action.compareEditor.previousChange" => "diff-prev",
        "editor.action.diffReview.next" => "diff-review",
        "editor.action.diffReview.prev" => "diff-review-prev",
        "workbench.action.files.openFile" => "open-file",
        "workbench.action.files.openFolder" => "open-folder",
        "workbench.action.openRecent" => "recent",
        "workbench.action.revertAndCloseActiveEditor" => "revert",
        "workbench.action.toggleMinimap" => "minimap",
        "workbench.action.toggleWordWrap" => "word-wrap",
        "workbench.action.selectIconTheme" => "select-icons",
        "workbench.action.selectProductIconTheme" => "product-icons",
        "workbench.action.selectTheme" => "select-theme",
        "workbench.action.editor.changeLanguageMode" => "language-mode",
        "workbench.action.editor.changeEncoding" => "encoding",
        "workbench.action.editor.changeEOL" => "eol",
        "workbench.action.openSettingsJson" => "settings-json",
        "workbench.action.openGlobalKeybindingsFile" => "keybindings-json",
        "workbench.action.openDefaultKeybindingsFile" => "default-keybindings-json",
        "workbench.action.openWalkthrough" => "welcome",
        "workbench.action.files.copyPathOfActiveFile" => "copy-path",
        "copyRelativeFilePath" => "relative-path",
        "workbench.view.testing.focus" => "testing-view",
        "testing.runAll" => "testing-run-all",
        "testing.runAtCursor" => "testing-current",
        "testing.runCurrentFile" => "testing-file",
        "testing.debugAll" => "testing-debug-all",
        "testing.debugAtCursor" => "testing-debug-current",
        "testing.debugCurrentFile" => "testing-debug-file",
        "testing.reRunFailTests" => "testing-rerun-failed",
        "testing.reRunLastRun" => "testing-rerun",
        "testing.cancelRun" => "testing-cancel",
        "testing.refreshTests" => "testing-refresh",
        "testing.showMostRecentOutput" => "testing-last-output",
        "testing.openTesting" => "testing-show-results",
        "testing.clearTestResults" => "testing-clear",
        "testing.collapseAll" => "testing-collapse",
        "testing.revealTest" => "testing-goto",
        "testing.goToNextMessage" => "testing-next-failure",
        "testing.goToPreviousMessage" => "testing-prev-failure",
        "workbench.action.tasks.runTask" => "run-task",
        "workbench.action.chat.open" => "focus-chat",
        "editor.action.inspectTMScopes" => "inspect-tokens",
        "workbench.action.reloadWindow" => "reload",
        "editor.action.goToTypeDefinition" => "go-type-definition",
        "editor.action.addCursorsToLineEnds" => "add-cursors-line-ends",
        "markdown.showPreview" | "markdown.reopenAsPreview" => "markdown-preview",
        "_markdown.openFrontMatterSettings" => "md-front",
        "markdown.showLockedPreviewToSide" => "md-locked",
        "markdown.showSource" | "markdown.reopenAsSource" => "md-source",
        "markdown.togglePreview" => "md-toggle",
        "markdown.preview.refresh" => "md-refresh",
        "markdown.preview.toggleLock" => "md-lock",
        "imagePreview.zoomIn" => "image-zoom-in",
        "imagePreview.zoomOut" => "image-zoom-out",
        "imagePreview.selectZoomLevel" => "image-select-zoom",
        "markdown.showPreviewToSide" => "md-side",
        "git.clone" => "git-clone",
        "git.commit" => "git-commit",
        "git.commitAll" => "git-commit-all",
        "git.commitAmend" => "git-amend",
        "git.checkout" => "git-checkout",
        "git.branch" => "git-create-branch",
        "git.merge" => "git-merge",
        "git.rebase" => "git-rebase",
        "git.rebaseAbort" => "git-rebase-abort",
        "git.rebaseContinue" => "git-rebase-continue",
        "git.cherryPick" => "git-cherry-pick",
        "git.clean" => "git-discard",
        "git.stage" => "git-stage",
        "git.unstage" => "git-unstage",
        "git.publish" => "git-publish",
        "git.sync" => "git-sync",
        "git.fetch" => "git-fetch",
        "git.pull" => "git-pull",
        "git.push" => "git-push",
        "git.stashPop" => "git-pop-stash",
        "git.stageAll" => "git-stage-all",
        "git.stash" => "git-stash",
        "git.unstageAll" => "git-unstage-all",
        "git.openAllChanges" => "multi-diff-editor",
        "git.openAllStagedChanges" => "git-open-staged",
        "git.openChange" => "git-open-changes",
        _ if command.starts_with("rustCode.action.") => {
            let id = command.strip_prefix("rustCode.action.")?;
            commands::COMMANDS
                .iter()
                .find(|(_, action, _)| *action == id)?
                .1
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_shortcuts_round_trip() {
        for r in system_rows() {
            for k in r.key.split_whitespace() {
                let (mods, key) =
                    parse_keybinding_key(k).unwrap_or_else(|| panic!("invalid shortcut {k}"));
                assert_eq!(stroke(mods, key), k);
            }
        }
    }
    #[test]
    fn shifted_layout_shortcuts_consume_their_printable_character() {
        assert!(text_for_key("shift+alt+0", ")"));
        assert!(text_for_key("shift+alt+2", "@"));
        assert!(text_for_key("ctrl+shift+\\", "|"));
        assert!(!text_for_key("shift+alt+0", "x"));
        assert!(!text_for_key("ctrl+0", ")"));
        assert_eq!(
            decide("shift+alt+0", &[], &[], |_| true, false),
            Resolve::Run("workbench.action.toggleEditorGroupLayout".into())
        );
    }
    #[test]
    fn chord_prefix_and_modifiers() {
        let control = egui::Event::Key {
            key: Key::ControlLeft,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(strokes(&[control]).is_empty());
        let resolve = |key| decide(key, &[], &[], |_| true, false);
        assert_eq!(resolve("ctrl+k"), Resolve::Wait);
        assert_eq!(
            resolve("ctrl+k ctrl+s"),
            Resolve::Run("workbench.action.openGlobalKeybindings".into())
        );
        assert_eq!(
            resolve("ctrl+k s"),
            Resolve::Run("workbench.action.files.saveAll".into())
        );
        assert_eq!(resolve("ctrl+k escape"), Resolve::Consume);
    }
    #[test]
    fn keybinding_precedence_and_context() {
        let user = parse_rules(
            r#"[
            {"key":"ctrl+b","command":"-workbench.action.toggleSidebarVisibility"},
            {"key":"Ctrl+Alt+M","command":"old"},
            {"key":"ctrl+alt+m","command":"action","when":"enabled"},
            {"key":"ctrl+q v","command":"other"}
        ]"#,
        )
        .unwrap();
        let resolve = |key, enabled| decide(key, &user, &[], |w| w != "enabled" || enabled, false);
        assert_eq!(resolve("ctrl+b", false), Resolve::Consume);
        assert_eq!(resolve("ctrl+alt+m", false), Resolve::Run("old".into()));
        assert_eq!(resolve("ctrl+alt+m", true), Resolve::Run("action".into()));
        assert_eq!(resolve("ctrl+q", true), Resolve::Wait);
        assert_eq!(resolve("ctrl+q v", true), Resolve::Run("other".into()));
    }
}
