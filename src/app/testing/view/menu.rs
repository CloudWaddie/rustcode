use super::*;

impl VSCodeClone {
    pub(in crate::app::testing) fn test_menu(&mut self, ui: &Ui, pos: Pos2, menu: Menu) {
        self.mark_popup_open(ui.ctx());
        self.testing.explorer.menu = Some((pos, menu));
        ui.memory_mut(|m| m.stop_text_input());
    }
    pub(in crate::app) fn draw_test_overlays(&mut self, ui: &mut Ui, root: Rect) {
        self.draw_test_peek(ui);
        let explorer = &self.testing.explorer;
        let Some((point, menu)) = explorer.menu.clone() else {
            return;
        };
        let mut items = Vec::new();
        let mut add = |title: &str, action: &str, keys: &str, enabled: bool, check: bool| {
            items.push((
                if check {
                    format!("✓ {title}")
                } else {
                    title.to_owned()
                },
                action.to_owned(),
                keys.to_owned(),
                enabled,
            ));
        };
        let mut salt = "test-menu";
        match &menu {
            Menu::More => {
                add("Collapse All Tests", "testing-collapse", "", true, false);
                add("Clear All Results", "testing-clear", "", true, false);
                add("", "sep", "", false, false);
                add(
                    "Sort by Duration",
                    "duration",
                    "",
                    true,
                    explorer.sort == Sort::Duration,
                );
                add(
                    "Sort by Location",
                    "location",
                    "",
                    true,
                    explorer.sort == Sort::Location,
                );
                add(
                    "Sort by Status",
                    "status",
                    "",
                    true,
                    explorer.sort == Sort::Status,
                );
                add("", "sep", "", false, false);
                add("View as List", "flat", "", true, explorer.flat);
                add("View as Tree", "tree", "", true, !explorer.flat);
            }
            Menu::Filter => {
                salt = "test-filter-menu";
                for (name, token) in [
                    ("Show Only Failed Tests", "@failed"),
                    ("Show Only Executed Tests", "@executed"),
                    ("Show in Active File Only", "@doc"),
                    ("Show in Opened Files Only", "@openedFiles"),
                ] {
                    add(name, token, "", true, explorer.has(token));
                }
                add("", "sep", "", false, false);
                add("Fuzzy Match", "fuzzy", "", true, explorer.fuzzy);
                add("", "sep", "", false, false);
                add(
                    "Show Hidden Tests",
                    "@hidden",
                    "",
                    !explorer.hidden.is_empty(),
                    explorer.has("@hidden"),
                );
                add(
                    "Unhide All Tests",
                    "unhide",
                    "",
                    !explorer.hidden.is_empty(),
                    false,
                );
            }
            Menu::Item(id) => {
                add("Run Test", "run", "", true, false);
                if let Some(controller) = self.testing.providers.get(&id.source) {
                    for profile in controller
                        .profiles
                        .iter()
                        .filter(|p| p.kind == 4 || p.kind == 8)
                    {
                        let action = if profile.kind == 4 {
                            "debug"
                        } else {
                            "coverage"
                        };
                        add(&profile.label, action, "", true, false);
                    }
                }
                add("", "sep", "", false, false);
                let found = self.testing.item(id).is_some_and(|i| i.file.is_some());
                add("Go to Test", "source", "", found, false);
                add("Open Test to the Side", "side", "", found, false);
                if self.testing.status(id).failed() {
                    add("Peek Error", "peek", "", true, false);
                }
                add(
                    "Show Test Output",
                    "output",
                    "",
                    self.testing.result(id).is_some(),
                    false,
                );
                add("", "sep", "", false, false);
                add(
                    if explorer.hidden.contains(id) {
                        "Unhide Test"
                    } else {
                        "Hide Test"
                    },
                    "hide",
                    "",
                    true,
                    false,
                );
            }
            Menu::History => {
                for (n, report) in self.testing.history.iter().enumerate() {
                    let (passed, failed, _) = report.counts();
                    let title = format!(
                        "{}   {}/{}   {}",
                        report.label,
                        passed,
                        passed + failed,
                        duration_text(report.duration)
                    );
                    add(
                        &title,
                        &format!("history-{n}"),
                        "",
                        true,
                        self.testing.results.report == n,
                    );
                }
            }
        }
        let entries = items
            .iter()
            .map(|(name, action, keys, on)| (name.as_str(), action.as_str(), keys.as_str(), *on))
            .collect::<Vec<_>>();
        let Some(action) = controls::context_menu(
            ui,
            root,
            point,
            salt,
            &entries,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        let explorer = &mut self.testing.explorer;
        explorer.menu = None;
        if action.starts_with("testing-") {
            self.testing_action(ui.ctx(), action);
        } else if let Menu::Item(id) = menu {
            match action {
                "run" | "debug" | "coverage" => self.queue_tests(
                    Selection::Item(id),
                    match action {
                        "debug" => 4,
                        "coverage" => 8,
                        _ => 2,
                    },
                ),
                "source" | "side" => self.open_test_location(&id, false, action == "side"),
                "peek" => self.peek_test(&id),
                "hide" => {
                    if !explorer.hidden.remove(&id) {
                        explorer.hidden.insert(id);
                    }
                }
                "output" => {
                    let report = self
                        .testing
                        .history
                        .iter()
                        .position(|r| r.cases.contains_key(&id))
                        .unwrap_or(0);
                    self.testing.results.select(report, Some(id));
                    self.testing_action(ui.ctx(), "testing-show-results");
                }
                _ => {}
            }
        } else if let Some(n) = action.strip_prefix("history-").and_then(|n| n.parse().ok()) {
            self.testing.results.select(n, None);
        } else {
            match action {
                "duration" => explorer.sort = Sort::Duration,
                "location" => explorer.sort = Sort::Location,
                "status" => explorer.sort = Sort::Status,
                "flat" | "tree" => explorer.flat = action == "flat",
                "fuzzy" => explorer.fuzzy ^= true,
                "unhide" => {
                    explorer.hidden.clear();
                    if explorer.has("@hidden") {
                        explorer.toggle_term("@hidden");
                    }
                }
                token if token.starts_with('@') => explorer.toggle_term(token),
                _ => {}
            }
        }
        ui.ctx().request_repaint();
    }
}
