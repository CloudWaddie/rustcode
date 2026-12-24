use super::*;
use controls::{focus_border, label, text_width, tool_button};
mod menu;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Sort {
    #[default]
    Location,
    Status,
    Duration,
}
#[derive(Clone)]
pub(in crate::app::testing) enum Menu {
    More,
    Filter,
    Item(Id),
    History,
}

#[derive(Default)]
pub(super) struct Explorer {
    pub expanded: HashSet<Id>,
    pub hidden: HashSet<Id>,
    pub focus: bool,
    pub focused: bool,
    selected: Option<Id>,
    query: String,
    sort: Sort,
    flat: bool,
    fuzzy: bool,
    scroll: f32,
    port: Option<Rect>,
    key: Option<Key>,
    reveal: bool,
    menu: Option<(Pos2, Menu)>,
}

impl Explorer {
    pub fn select(&mut self, id: Id, reveal: bool) {
        if reveal {
            let mut parent = id.parent();
            while let Some(p) = parent {
                parent = p.parent();
                self.expanded.insert(p);
            }
        }
        self.selected = Some(id);
        self.reveal = reveal;
    }
    fn toggle(&mut self, id: &Id) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.clone());
        }
    }
    fn terms(&self) -> impl Iterator<Item = &str> {
        self.query
            .split([',', ' '])
            .map(str::trim)
            .filter(|w| !w.is_empty())
    }
    fn has(&self, token: &str) -> bool {
        self.terms().any(|t| t == token)
    }
    fn toggle_term(&mut self, token: &str) {
        if self.has(token) {
            self.query = self
                .terms()
                .filter(|t| *t != token)
                .collect::<Vec<_>>()
                .join(" ");
        } else {
            self.query = format!("{} {token}", self.query).trim().into();
        }
        self.scroll = 0.;
    }
}
fn filter_id() -> egui::Id {
    egui::Id::unique("test-filter")
}

pub(super) fn glyph(status: Status) -> (char, Color32) {
    match status {
        Status::Passed => (icons::PASS, Color32::from_rgb(0x73, 0xc9, 0x91)),
        Status::Failed | Status::Errored => (icons::ERROR, Color32::from_rgb(0xf4, 0x87, 0x71)),
        Status::Queued => (icons::HISTORY, FG_DIM()),
        Status::Running => (icons::LOADING, ACCENT()),
        Status::Skipped => (icons::DEBUG_STEP_OVER, FG_DIM()),
        Status::Unset => (icons::CIRCLE_SMALL, FG_DIM()),
    }
}

fn fuzzy(label: &str, word: &str) -> bool {
    let mut chars = label.chars();
    word.chars().all(|ch| chars.any(|c| c == ch))
}

impl VSCodeClone {
    pub(in crate::app) fn testing_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.testing.explorer.menu.is_some() {
            return true;
        }
        if self.testing.peek.is_some()
            && ctx.input_mut(|i| controls::take_plain_key(i, Key::Escape))
        {
            self.testing.peek = None;
            return true;
        }
        if !self.sidebar_visible || self.activity != Activity::Testing {
            return false;
        }
        let explorer = &mut self.testing.explorer;
        if ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|pos| explorer.port.is_none_or(|port| !port.contains(pos)))
        }) {
            explorer.focused = false;
        }
        let filter = ctx.memory(|m| m.has_focus(filter_id()));
        if !filter && !explorer.focused {
            return false;
        }
        if self.bindings.chord_hint().is_some() {
            return false;
        }
        let Some((key, m)) = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !controls::is_modifier(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        }) else {
            return filter;
        };
        if m.ctrl || m.command || m.alt {
            if key == Key::F && !m.shift && !m.alt {
                explorer.focus = true;
                return true;
            }
            return filter
                && matches!(
                    key,
                    Key::A
                        | Key::V
                        | Key::C
                        | Key::X
                        | Key::Z
                        | Key::Y
                        | Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::Backspace
                );
        }
        if key == Key::Escape {
            if filter && !explorer.query.is_empty() {
                explorer.query.clear();
            } else {
                ctx.memory_mut(|m| m.stop_text_input());
                explorer.focused = false;
                self.editor_focus_request = true;
            }
        } else if filter && matches!(key, Key::ArrowDown | Key::Enter) {
            ctx.memory_mut(|m| m.stop_text_input());
            explorer.focused = true;
            explorer.key = Some(Key::Home);
        } else if filter {
            return true;
        } else if matches!(
            key,
            Key::Enter
                | Key::Space
                | Key::ArrowDown
                | Key::ArrowUp
                | Key::ArrowLeft
                | Key::ArrowRight
                | Key::Home
                | Key::End
                | Key::PageUp
                | Key::PageDown
        ) {
            explorer.key = Some(key);
        } else {
            if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_)))) {
                explorer.focus = true;
            }
            return true;
        }
        ctx.input_mut(|i| {
            i.events
                .retain(|e| !matches!(e,egui::Event::Key{key:k,..}if *k==key))
        });
        true
    }

    fn test_indices(&self) -> Vec<usize> {
        let state = &self.testing;
        let explorer = &state.explorer;
        let terms = explorer.terms().map(str::to_lowercase).collect::<Vec<_>>();
        let show_hidden = terms.iter().any(|t| t == "@hidden");
        let active = self.tabs.get(self.active_tab).and_then(|t| t.path.as_ref());
        let matches = |item: &Item| {
            if !show_hidden && explorer.hidden.iter().any(|id| item.id.under(id)) {
                return false;
            }
            if terms.is_empty() {
                return true;
            }
            let status = state.status(&item.id);
            let mut name = item.label.to_lowercase();
            for key in &item.id.ids {
                name.push(' ');
                name.push_str(&key.to_lowercase());
            }
            let mut parent = item.id.parent();
            while let Some(id) = parent {
                if let Some(ancestor) = state.item(&id) {
                    name.push(' ');
                    name.push_str(&ancestor.label.to_lowercase());
                }
                parent = id.parent();
            }
            terms.iter().all(|term| {
                let word = term.strip_prefix('!').unwrap_or(term);
                let yes = match word {
                    "@failed" => status.failed(),
                    "@executed" => status != Status::Unset && !status.busy(),
                    "@doc" => item.file.as_ref() == active,
                    "@openedFiles" | "@openedfiles" => self
                        .tabs
                        .iter()
                        .chain(self.grid.other_tabs())
                        .any(|t| t.path == item.file),
                    "@hidden" => true,
                    w if w.starts_with('@') => item.tags.iter().any(|tag| {
                        tag.eq_ignore_ascii_case(w[1..].rsplit(':').next().unwrap_or(""))
                    }),
                    w if explorer.fuzzy => fuzzy(&name, w),
                    w => name.contains(w),
                };
                yes != term.starts_with('!')
            })
        };
        let sort = |indices: &mut Vec<usize>| {
            if explorer.sort == Sort::Location {
                return;
            }
            indices.sort_by(|&a, &b| {
                let id_a = &state.items[a].id;
                let id_b = &state.items[b].id;
                if explorer.sort == Sort::Status {
                    state
                        .status(id_b)
                        .priority()
                        .cmp(&state.status(id_a).priority())
                } else {
                    let duration = |id: &Id| {
                        state
                            .result(id)
                            .and_then(|s| s.duration)
                            .unwrap_or_default()
                    };
                    duration(id_b).total_cmp(&duration(id_a))
                }
            });
        };
        if explorer.flat {
            let mut rows = state
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| (!item.branch && matches(item)).then_some(i))
                .collect();
            sort(&mut rows);
            return rows;
        }
        let mut visible = HashSet::new();
        if !terms.is_empty() {
            for item in state
                .items
                .iter()
                .filter(|i| (!i.branch || i.lazy) && matches(i))
            {
                let mut id = Some(item.id.clone());
                while let Some(key) = id {
                    id = key.parent();
                    if !visible.insert(key) {
                        break;
                    }
                }
            }
        }
        let mut children: HashMap<Option<Id>, Vec<usize>> = HashMap::new();
        for (index, item) in state.items.iter().enumerate() {
            if if terms.is_empty() {
                !matches(item)
            } else {
                !visible.contains(&item.id)
            } {
                continue;
            }
            children.entry(item.id.parent()).or_default().push(index);
        }
        let mut stack = children.remove(&None).unwrap_or_default();
        sort(&mut stack);
        stack.reverse();
        let mut rows = Vec::new();
        while let Some(index) = stack.pop() {
            rows.push(index);
            let item = &state.items[index];
            if item.branch
                && (!terms.is_empty() || explorer.expanded.contains(&item.id))
                && let Some(mut sub) = children.remove(&Some(item.id.clone()))
            {
                sort(&mut sub);
                stack.extend(sub.into_iter().rev());
            }
        }
        rows
    }
    pub(in crate::app) fn draw_testing_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 80. || rect.height() < 40. {
            return;
        }
        let p = ui.painter().clone();
        self.testing.explorer.port = Some(rect);
        let at = |n: usize| Pos2::new(rect.right() - 16. - 26. * n as f32, rect.top() + 17.);
        let running = self.testing.running();
        let mut left = rect.right() - 28.;
        for (n, (icon, hint, action)) in [
            (icons::MORE_ACTIONS, "More Actions", "more"),
            (icons::TERMINAL, "Show Test Results", "testing-show-results"),
            if running {
                (
                    icons::DEBUG_STOP,
                    "Cancel Test Run (Ctrl+; Ctrl+X)",
                    "testing-cancel",
                )
            } else {
                (icons::RUN_ALL, "Run Tests (Ctrl+; A)", "testing-run-all")
            },
            (
                icons::REFRESH,
                "Refresh Tests (Ctrl+; Ctrl+R)",
                "testing-refresh",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if at(n).x < rect.left() + 88. {
                break;
            }
            left = at(n).x - 11.;
            if tool_button(ui, at(n), icon, hint, false, true) {
                if action == "more" {
                    self.test_menu(ui, at(n) + Vec2::new(-11., 11.), Menu::More);
                } else if action == "testing-run-all"
                    && !self.testing.explorer.query.trim().is_empty()
                {
                    let selected = self
                        .test_indices()
                        .into_iter()
                        .filter_map(|n| {
                            let item = &self.testing.items[n];
                            (!item.branch).then(|| item.id.clone())
                        })
                        .collect();
                    self.queue_tests(Selection::Cases(selected), 2);
                } else {
                    self.testing_action(ui.ctx(), action);
                }
            }
        }
        label(
            &p,
            Rect::from_min_max(
                rect.min + Vec2::new(13., 0.),
                Pos2::new(left, rect.top() + 31.),
            ),
            "Testing",
            bold(13.),
            FG_BRIGHT(),
        );
        if rect.height() < 80. {
            return;
        }
        let field = Rect::from_min_size(
            rect.min + Vec2::new(13., 37.),
            Vec2::new(rect.width() - 26., 26.),
        );
        let explorer = &mut self.testing.explorer;
        let focus = std::mem::take(&mut explorer.focus);
        if focus {
            self.editor_focused = false;
            self.editor_focus_request = false;
            self.panel.focused = false;
            self.terminal_focused = false;
        }
        if controls::search_field(
            ui,
            field,
            &mut explorer.query,
            filter_id(),
            "Filter (e.g. text, !exclude, @tag)",
            25.,
            focus,
            "",
        ) {
            explorer.scroll = 0.;
        }
        if ui.memory(|m| m.has_focus(filter_id())) {
            explorer.focused = false;
        }
        if tool_button(
            ui,
            field.right_center() - Vec2::X * 14.,
            icons::FILTER,
            "Filter Tests",
            explorer.query.contains('@'),
            true,
        ) {
            self.test_menu(
                ui,
                Pos2::new((field.right() - 289.).max(1.), field.bottom() - 1.),
                Menu::Filter,
            );
        }
        if rect.height() < 103. {
            return;
        }
        let mid = field.bottom() + 13.;
        if let Some(report) = self.testing.history.front() {
            let (passed, failed, skipped) = report.counts();
            let total = if running {
                report.selection.len().saturating_sub(skipped)
            } else {
                passed + failed
            };
            let status = if running {
                Status::Running
            } else if failed > 0 || report.error {
                Status::Failed
            } else if report.canceled || total == 0 {
                Status::Skipped
            } else {
                Status::Passed
            };
            let (icon, color) = glyph(status);
            p.text(
                Pos2::new(field.left() + 8., mid),
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(16.),
                color,
            );
            let summary = if report.canceled {
                "Canceled".into()
            } else {
                format!("{passed}/{total}")
            };
            p.text(
                Pos2::new(field.left() + 20., mid - 1.),
                Align2::LEFT_CENTER,
                summary,
                font(13.),
                FG(),
            );
            let elapsed = self
                .testing
                .started
                .map(|s| s.elapsed().as_secs_f64() * 1000.)
                .unwrap_or(report.duration);
            if rect.width() > 165. {
                p.text(
                    Pos2::new(field.right() - 23., mid - 1.),
                    Align2::RIGHT_CENTER,
                    duration_text(elapsed),
                    font(13.),
                    FG(),
                );
            }
            if !running
                && failed > 0
                && tool_button(
                    ui,
                    Pos2::new(field.right() - 13., mid),
                    icons::RUN_ERRORS,
                    "Rerun Failed Tests (Ctrl+; E)",
                    false,
                    true,
                )
            {
                self.queue_tests(Selection::Failed, 2);
            }
            if running {
                let track = Rect::from_min_size(
                    Pos2::new(field.left(), mid + 11.),
                    Vec2::new(
                        field.width() * (passed + failed) as f32 / total.max(1) as f32,
                        2.,
                    ),
                );
                p.rect_filled(track, 0, ACCENT());
            }
        } else {
            p.text(
                Pos2::new(field.left(), mid - 4.),
                Align2::LEFT_CENTER,
                if self.testing.discovery.busy() {
                    "Discovering tests…"
                } else {
                    "No test results yet."
                },
                font(13.),
                FG(),
            );
        }
        let top = mid
            + if self.testing.history.is_empty() {
                14.
            } else {
                18.
            };
        let port = Rect::from_min_max(Pos2::new(rect.left() + 5., top), rect.max - Vec2::splat(5.));
        if !port.is_positive() {
            return;
        }
        let rows = self.test_indices();
        if rows.is_empty() {
            let message = if self.testing.discovery.busy() {
                "Discovering tests…"
            } else if self.testing.items.is_empty() {
                "No tests have been found in this workspace yet."
            } else {
                "No tests match the current filter."
            };
            let layout = p.layout(
                message.into(),
                font(13.),
                FG(),
                (port.width() - 18.).max(1.),
            );
            p.with_clip_rect(port)
                .galley(port.min + Vec2::splat(8.), layout, FG());
        } else {
            self.test_rows(ui, port, &rows);
        }
    }
}
impl VSCodeClone {
    fn test_rows(&mut self, ui: &mut Ui, port: Rect, rows: &[usize]) {
        let height = 22.;
        let state = &mut self.testing;
        let explorer = &mut state.explorer;
        let mut open = None;
        let mut run = None;
        let mut toggle = None;
        let mut menu = None;
        let mut selected = None;
        if let Some(key) = explorer.key.take() {
            let index = rows
                .iter()
                .position(|i| Some(&state.items[*i].id) == explorer.selected.as_ref())
                .unwrap_or(0);
            let item = &state.items[rows[index]];
            let page = (port.height() / height).floor().max(1.) as usize;
            let next = match key {
                Key::Home => 0,
                Key::End => rows.len() - 1,
                Key::ArrowDown => (index + 1).min(rows.len() - 1),
                Key::ArrowUp => index.saturating_sub(1),
                Key::PageDown => (index + page).min(rows.len() - 1),
                Key::PageUp => index.saturating_sub(page),
                Key::ArrowRight if item.branch && explorer.expanded.contains(&item.id) => {
                    (index + 1).min(rows.len() - 1)
                }
                Key::ArrowLeft if !explorer.expanded.contains(&item.id) => item
                    .id
                    .parent()
                    .and_then(|id| rows.iter().position(|i| state.items[*i].id == id))
                    .unwrap_or(index),
                Key::Enter | Key::ArrowRight | Key::ArrowLeft if item.branch => {
                    toggle = Some(item.id.clone());
                    index
                }
                Key::Enter => {
                    open = Some(item.id.clone());
                    index
                }
                Key::Space => {
                    run = Some(item.id.clone());
                    index
                }
                _ => index,
            };
            explorer.select(state.items[rows[next]].id.clone(), true);
        }
        if std::mem::take(&mut explorer.reveal)
            && let Some(n) = rows
                .iter()
                .position(|i| Some(&state.items[*i].id) == explorer.selected.as_ref())
        {
            let y = n as f32 * height;
            explorer.scroll = explorer.scroll.min(y).max(y + height - port.height());
        }
        if ui.rect_contains_pointer(port) {
            explorer.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let total = rows.len() as f32 * height;
        explorer.scroll = explorer.scroll.clamp(0., (total - port.height()).max(0.));
        let scroll = explorer.scroll.round();
        let start = (scroll / height) as usize;
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let state = &self.testing;
        let explorer = &state.explorer;
        let filtered = !explorer.query.trim().is_empty();
        for (n, &i) in rows
            .iter()
            .enumerate()
            .skip(start)
            .take((port.height() / height) as usize + 2)
        {
            let row = Rect::from_min_size(
                port.min + Vec2::Y * (n as f32 * height - scroll),
                Vec2::new(port.width(), height),
            );
            if !row.intersects(port) {
                continue;
            }
            let item = &state.items[i];
            let case = state.result(&item.id);
            let status = case.map_or(Status::Unset, |c| c.status);
            let depth = if explorer.flat {
                0.
            } else {
                item.id.ids.len().saturating_sub(1) as f32 * 8.
            };
            let x = row.left() + 19. + depth;
            let y = row.center().y;
            let action = Rect::from_center_size(Pos2::new(row.right() - 22., y), Vec2::splat(21.));
            let hovering = ui.rect_contains_pointer(row.intersect(port));
            let current = explorer.selected.as_ref() == Some(&item.id);
            if current || hovering {
                p.rect_filled(row, 4, if current { ACTIVE() } else { HOVER() });
                if current && explorer.focused {
                    p.rect_stroke(row, 4, Stroke::new(1., focus_border()), StrokeKind::Inside);
                }
            }
            if !explorer.flat && depth > 0. {
                let x = x - 11.;
                p.line_segment(
                    [Pos2::new(x, row.top()), Pos2::new(x, row.bottom())],
                    Stroke::new(1., mix(BG(), FG_DIM(), 0.35)),
                );
            }
            let response = ui.interact(
                row.intersect(port),
                ui.scope_id().with(("test-item", i)),
                Sense::click(),
            );
            let over_action = hovering && ui.rect_contains_pointer(action);
            if response.clicked() {
                if over_action {
                    run = Some(item.id.clone());
                } else {
                    selected = Some(item.id.clone());
                    if item.branch {
                        toggle = Some(item.id.clone());
                    } else if response.double_clicked() {
                        open = Some(item.id.clone());
                    }
                }
            }
            if response.secondary_clicked() {
                selected = Some(item.id.clone());
                menu = Some((
                    response.interact_pointer_pos().unwrap_or(row.center()),
                    Menu::Item(item.id.clone()),
                ));
            }
            if over_action {
                response.on_hover_text("Run Test");
            } else {
                response.on_hover_text_at_pointer(format!("{} ({})", item.label, status.label()));
            }
            if item.branch {
                let arrow = if filtered || explorer.expanded.contains(&item.id) {
                    icons::CHEVRON_DOWN
                } else {
                    icons::CHEVRON_RIGHT
                };
                p.text(
                    Pos2::new(x, y),
                    Align2::CENTER_CENTER,
                    arrow.to_string(),
                    font(15.),
                    FG_DIM(),
                );
            }
            let (icon, color) = glyph(status);
            let marker = Pos2::new(x + 19., y);
            if status == Status::Unset {
                p.circle_stroke(marker, 3., Stroke::new(1.35, color));
            } else {
                p.text(
                    marker,
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(16.),
                    color,
                );
            }
            let right = if hovering {
                if over_action {
                    p.rect_filled(action, 4, mix(HOVER(), FG_DIM(), 0.17));
                }
                p.text(
                    action.center(),
                    Align2::CENTER_CENTER,
                    icons::PLAY.to_string(),
                    font(16.),
                    FG(),
                );
                action.left() - 4.
            } else {
                row.right() - 7.
            };
            let text = Rect::from_min_max(
                Pos2::new(x + 31., row.top() - 1.),
                Pos2::new(right, row.bottom() - 1.),
            );
            let hidden = explorer.hidden.iter().any(|id| item.id.under(id));
            label(
                &p,
                text,
                &item.label,
                font(13.),
                if hidden { FG_DIM() } else { FG() },
            );
            let duration = case.map(|c| c.duration_text()).unwrap_or_default();
            let suffix = if !duration.is_empty() {
                duration
            } else if !item.description.is_empty() {
                item.description.clone()
            } else if explorer.flat {
                item.id
                    .parent()
                    .and_then(|id| state.item(&id))
                    .map(|i| i.label.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            if !suffix.is_empty() {
                let mut r = text;
                r.min.x += text_width(&p, &item.label, font(13.)) + 6.;
                if r.width() > 8. {
                    label(&p, r, &suffix, font(12.), FG_DIM());
                }
            }
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("test-rows-scroll"),
            port,
            total,
            &mut self.testing.explorer.scroll,
        );
        if let Some(id) = selected {
            ui.memory_mut(|m| m.stop_text_input());
            self.testing.explorer.select(id, false);
            self.testing.explorer.focused = true;
            self.editor_focus_request = false;
            self.editor_focused = false;
            self.terminal_focused = false;
            self.panel.focused = false;
        }
        if let Some(id) = toggle {
            self.testing.explorer.toggle(&id);
            if self.testing.item(&id).is_some_and(|item| item.lazy)
                && self.testing.explorer.expanded.contains(&id)
            {
                self.request_tests(&id.source, "resolve", Some(&id.ids));
            }
        }
        if let Some((point, menu)) = menu {
            self.test_menu(ui, point, menu);
        }
        if let Some(id) = open {
            self.open_test_location(&id, false, false);
        }
        if let Some(id) = run {
            self.queue_tests(Selection::Item(id), 2);
        }
    }
}
