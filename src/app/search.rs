//! Search view and Search Editor share one ordered, cancellable result set.
use super::*;
use engine::{File, Job, OpenDoc, Options};
use matching::Query;
use replace::{Target, Transaction};
use std::time::{Duration, Instant};
mod engine;
mod replace;
mod view;

const ROW: f32 = 22.;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Field {
    Query,
    Replacement,
    Include,
    Exclude,
}
impl Field {
    fn id(self) -> egui::Id {
        egui::Id::unique(("workspace-search-field", self))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Folder(usize),
    File(usize),
    Hit(usize, usize),
}

#[derive(Default)]
pub(super) struct Search {
    pub query: Query,
    replacement: String,
    preserve: bool,
    replacing: bool,
    details: bool,
    include: String,
    exclude: String,
    open_only: bool,
    ignore_off: bool,
    tree: bool,
    focus: Option<Field>,
    list_focus: bool,
    selected: Option<usize>,
    reveal: bool,
    collapsed: HashSet<PathBuf>,
    scroll: f32,
    viewport_height: f32,
    options: Option<Options>,
    delay: Option<Instant>,
    last_edit: Option<Instant>,
    job: Option<Job>,
    error: String,
    files: Vec<File>,
    rows: Vec<Row>,
    count: usize,
    skipped: usize,
    truncated: bool,
    confirm: Option<Target>,
    transaction: Option<Transaction>,
    started_frame: Option<u64>,
    deferred_open: bool,
    refresh: bool,
}

fn count_word(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl Search {
    fn active(&self) -> bool {
        self.delay.is_some() || self.job.is_some()
    }
    pub(super) fn modal(&self) -> bool {
        self.confirm.is_some() || self.transaction.is_some()
    }
    fn can_replace(&self) -> bool {
        !self.active() && self.count > 0 && self.error.is_empty() && !self.modal() && self.replacing
    }

    pub(super) fn invalidate(&mut self) {
        if !self.modal() && !self.query.text.is_empty() {
            self.refresh = true;
        }
    }

    fn reset(&mut self) {
        self.files.clear();
        self.rows.clear();
        self.job = None;
        self.delay = None;
        self.count = 0;
        self.skipped = 0;
        self.truncated = false;
        self.scroll = 0.;
        self.selected = None;
        self.error.clear();
    }
    fn regroup(&mut self) {
        self.rows.clear();
        self.count = 0;
        if self.tree {
            self.files.sort_by(|a, b| {
                a.path
                    .parent()
                    .cmp(&b.path.parent())
                    .then(a.path.cmp(&b.path))
            });
        }
        let mut previous = None;
        for (i, file) in self.files.iter().enumerate() {
            self.count += file.hits.len();
            if self.tree
                && let Some(parent) = file.path.parent()
            {
                if Some(parent) != previous {
                    self.rows.push(Row::Folder(i));
                    previous = Some(parent);
                }
                if self.collapsed.contains(parent) {
                    continue;
                }
            }
            self.rows.push(Row::File(i));
            if !self.collapsed.contains(&file.path) {
                self.rows
                    .extend((0..file.hits.len()).map(|j| Row::Hit(i, j)));
            }
        }
        self.selected = self.selected.filter(|ix| *ix < self.rows.len());
    }

    fn collapse_all(&mut self) {
        if self
            .files
            .iter()
            .all(|file| self.collapsed.contains(&file.path))
        {
            self.collapsed.clear();
        } else {
            self.collapsed
                .extend(self.files.iter().map(|file| file.path.clone()));
        }
        self.regroup();
    }
    fn toggle(&mut self, row: Row) {
        let path = match row {
            Row::Folder(i) => self.files[i].path.parent().unwrap_or(Path::new("")),
            Row::File(i) => self.files[i].path.as_path(),
            _ => return,
        };
        if !self.collapsed.remove(path) {
            self.collapsed.insert(path.to_path_buf());
        }
        self.regroup();
    }
    fn dismiss(&mut self, row: Row) {
        match row {
            Row::Hit(i, j) => {
                self.files[i].hits.remove(j);
                if self.files[i].hits.is_empty() {
                    self.files.remove(i);
                }
            }
            Row::File(i) => {
                self.files.remove(i);
            }
            Row::Folder(i) => {
                let parent = self.files[i].path.parent().map(Path::to_owned);
                self.files.retain(|f| f.path.parent() != parent.as_deref());
            }
        }
        self.regroup();
    }

    fn input_fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Query];
        if self.replacing {
            fields.push(Field::Replacement);
        }
        if self.details {
            fields.extend([Field::Include, Field::Exclude]);
        }
        fields
    }

    fn select_field(&mut self, field: Field) {
        self.list_focus = false;
        self.focus = Some(field);
    }

    fn options(&self, app: &VSCodeClone) -> Options {
        let mut query = self.query.clone();
        if app.custom_setting("search.smartCase", false)
            && query.text.chars().any(char::is_uppercase)
        {
            query.case_sensitive = true;
        }
        let defaults = if self.ignore_off {
            Vec::new()
        } else {
            app.search_exclusions()
        };
        let preview_regex = (query.regex && self.replacing && !self.replacement.is_empty())
            .then(|| (self.replacement.clone(), self.preserve));
        Options {
            root: app.workspace.clone(),
            extra_roots: app
                .scope
                .folders
                .iter()
                .skip(1)
                .map(|f| f.path.clone())
                .collect(),
            query,
            include: self.include.clone(),
            exclude: self.exclude.clone(),
            defaults,
            ignore: !self.ignore_off && app.custom_setting("search.useIgnoreFiles", true),
            open_only: self.open_only || app.scope.is_empty(),
            max_results: app
                .num_setting("search.maxResults", 20000.)
                .clamp(1., 200000.) as usize,
            max_bytes: app
                .num_setting("search.maxFileSize", 16777216.)
                .clamp(1024., 268435456.) as u64,
            preview_regex,
        }
    }

    fn update(&mut self, app: &VSCodeClone, ctx: &egui::Context, immediate: bool) {
        if self.modal() {
            return;
        }
        let options = self.options(app);
        if self.options.as_ref() != Some(&options)
            || self.last_edit != app.last_edit_at
            || self.refresh
            || immediate
        {
            if self
                .options
                .as_ref()
                .is_none_or(|o| o.query != options.query)
            {
                self.collapsed.clear();
            }
            self.reset();
            self.refresh = false;
            self.options = Some(options.clone());
            self.last_edit = app.last_edit_at;
            if !options.query.text.is_empty()
                && (immediate || app.custom_setting("search.searchOnType", true))
            {
                let ms = if immediate {
                    0
                } else {
                    app.num_setting("search.searchOnTypeDebouncePeriod", 120.)
                        .clamp(0., 2000.) as u64
                };
                self.delay = Some(Instant::now() + Duration::from_millis(ms));
            }
        }
        if let Some(ready) = self.delay {
            if let Some(wait) = ready.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(wait);
                return;
            }
            self.delay = None;
            let mut docs = HashMap::new();
            for tab in app
                .tabs
                .iter()
                .chain(&app.right_tabs)
                .filter(|t| t.editable())
            {
                if let Some(path) = tab
                    .path
                    .as_ref()
                    .filter(|p| options.open_only || app.scope.root(p).is_some())
                {
                    docs.entry(path.clone()).or_insert_with(|| OpenDoc {
                        text: tab.content.clone(),
                        disk: tab.disk_fingerprint,
                    });
                }
            }
            match engine::start(options, docs, ctx.clone()) {
                Ok(job) => self.job = Some(job),
                Err(err) => self.error = err,
            }
        }
        let mut changed = false;
        while let Some(job) = self.job.as_ref() {
            match job.output.try_recv() {
                Ok(batch) => {
                    self.files.extend(batch.files);
                    self.skipped += batch.skipped;
                    self.truncated |= batch.truncated;
                    changed = true;
                    if batch.done {
                        self.job = None;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.error = "Search stopped before completion.".into();
                    self.job = None;
                }
            }
        }
        if changed {
            self.regroup();
        }
    }

    fn request_replace(&mut self, ctx: &egui::Context, target: Target) {
        if self.can_replace() {
            self.confirm = Some(target);
            self.started_frame = Some(ctx.cumulative_frame_nr());
            ctx.memory_mut(|m| m.stop_text_input());
            ctx.request_repaint();
        }
    }

    fn open_row(&mut self, app: &mut VSCodeClone, row: Row, keep: bool, side: bool) {
        let Row::Hit(i, j) = row else {
            self.toggle(row);
            return;
        };
        let file = &self.files[i];
        let hit = &file.hits[j];
        if !file.path.is_file() {
            self.invalidate();
            return;
        }
        let side = side || app.redirect_to_unlocked_group(&file.path);
        if side {
            app.editor_split = true;
            app.swap_editor_groups();
            app.focused_editor_group = app.groups_swapped as usize;
        }
        app.open_here(file.path.clone(), !keep);
        if let Some(tab) = app.tabs.get_mut(app.active_tab) {
            if documents::fingerprint(tab.content.as_bytes()) == file.content {
                tab.selection_request = Some((hit.chars.start, hit.chars.end));
                tab.cursor_line = hit.line;
                tab.cursor_col = hit.column;
                tab.restore_position = false;
                app.editor_cursor_restore = false;
                let viewport = if tab.viewport_height > 0. {
                    tab.viewport_height
                } else {
                    self.viewport_height
                };
                app.editor_scroll_target = Some(
                    if editor_line_count(&tab.content) as f32 * editor_line_height() <= viewport {
                        0.
                    } else {
                        ((hit.line as f32 - 6.) * editor_line_height()).max(0.)
                    },
                );
                tab.extra_cursors.clear();
                tab.extra_selections.clear();
                self.list_focus = false;
            } else {
                self.invalidate();
                app.notify("File changed. Refreshing search results.");
            }
        }
        if side {
            app.swap_editor_groups();
        }
    }

    fn find_next(&mut self, app: &mut VSCodeClone, backward: bool) {
        if self.count == 0 {
            return;
        }
        if self.rows.iter().all(|r| !matches!(r, Row::Hit(..))) {
            self.collapsed.clear();
            self.regroup();
        }
        let n = self.rows.len();
        let start = self.selected.unwrap_or(if backward { 0 } else { n - 1 });
        for i in 1..=n {
            let k = if backward {
                (start + n - i) % n
            } else {
                (start + i) % n
            };
            if let row @ Row::Hit(..) = self.rows[k] {
                self.selected = Some(k);
                self.reveal = true;
                self.open_row(app, row, false, false);
                return;
            }
        }
    }
}
impl VSCodeClone {
    pub(super) fn show_search(&mut self, replacing: bool) {
        if self.editor_focused
            && let Some(text) = self.selected_editor_text().filter(|s| !s.contains('\n'))
        {
            self.search.query.text = text;
        }
        self.sidebar_visible = true;
        self.activity = Activity::Search;
        self.search.replacing |= replacing;
        self.search.select_field(Field::Query);
        self.terminal_focused = false;
        self.explorer.focused = false;
        self.editor_focus_request = false;
    }

    pub(super) fn open_search_editor(&mut self) {
        if self.search.active() || self.search.refresh {
            self.search.deferred_open = true;
            self.show_search(false);
            return;
        }
        let search = &self.search;
        let mut out = format!("# Query: {}\n", search.query.text);
        if search.query.case_sensitive {
            out.push_str("# Flags: CaseSensitive\n");
        }
        if search.query.whole {
            out.push_str("# Flags: WordMatch\n");
        }
        if search.query.regex {
            out.push_str("# Flags: RegExp\n");
        }
        if !search.include.is_empty() {
            out.push_str(&format!("# Including: {}\n", search.include));
        }
        if !search.exclude.is_empty() {
            out.push_str(&format!("# Excluding: {}\n", search.exclude));
        }
        out.push('\n');
        for file in &search.files {
            let rel = file
                .path
                .strip_prefix(&self.workspace)
                .unwrap_or(&file.path);
            out.push_str(&format!("{}:\n", rel.display()));
            let mut line = None;
            for hit in &file.hits {
                if line == Some(hit.line) {
                    continue;
                }
                out.push_str(&format!(
                    "  {:>4}: {}{}{}\n",
                    hit.line + 1,
                    hit.before,
                    hit.matched,
                    hit.after
                ));
                line = Some(hit.line);
            }
            out.push('\n');
        }
        let mut tab = EditorTab::untitled(self.tabs.len() + 1);
        let label = if search.query.text.is_empty() {
            "Search".to_string()
        } else {
            engine::short(&search.query.text, 48)
        };
        tab.title = format!("{label}.code-search");
        tab.content = out;
        tab.saved.clone_from(&tab.content);
        self.tabs.push(tab);
        self.select_tab(self.tabs.len() - 1);
        self.editor_focus_request = true;
        self.editor_cursor_restore = true;
    }

    pub(super) fn draw_search_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let mut state = std::mem::take(&mut self.search);
        state.viewport_height = (rect.height() - 56.).max(1.);
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            if state.modal() {
                ui.disable();
            }
            state.draw(ui, rect, self);
        });
        let ready = state.deferred_open && !state.active();
        if ready {
            state.deferred_open = false;
        }
        self.search = state;
        if ready {
            self.open_search_editor();
        }
    }

    pub(super) fn draw_confirm_replace_all(&mut self, ui: &mut Ui, root: Rect) {
        if !self.search.modal() {
            return;
        }
        let mut search = std::mem::take(&mut self.search);
        if let Some(mut tx) = search.transaction.take() {
            if tx.advance(&search, self, ui.ctx()) {
                search.invalidate();
                self.refresh_files();
                ui.ctx().request_repaint();
            } else {
                search.transaction = Some(tx);
            }
        }
        if search.modal() {
            search.draw_dialog(ui, root);
        }
        self.search = search;
    }

    pub(super) fn search_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.search.modal() {
            return true;
        }
        if self.activity != Activity::Search || !self.sidebar_visible {
            return false;
        }
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let mods = controls::key_modifiers(ctx);
        let consume = |k| {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e,egui::Event::Key{key,..} if *key==k))
            })
        };
        if key(Key::F4) && !mods.alt && !mods.ctrl {
            let mut state = std::mem::take(&mut self.search);
            state.find_next(self, mods.shift);
            self.search = state;
            consume(Key::F4);
            return true;
        }
        let fields = self.search.input_fields();
        let focus = ctx.memory(|m| fields.iter().position(|f| m.has_focus(f.id())));
        if self.search.list_focus
            && (ctx.input(|i| i.pointer.any_pressed()) || ctx.memory(|m| m.focused().is_some()))
        {
            self.search.list_focus = false;
        }
        if focus.is_none() && !self.search.list_focus {
            return false;
        }
        if mods.ctrl
            && (key(Key::P)
                || key(Key::S)
                || key(Key::N)
                || key(Key::W)
                || key(Key::B)
                || key(Key::J)
                || key(Key::Tab)
                || mods.shift
                    && [Key::F, Key::H, Key::E, Key::D, Key::X, Key::G]
                        .iter()
                        .any(|&k| key(k)))
        {
            return false;
        }
        let mut state = std::mem::take(&mut self.search);
        if key(Key::Escape) {
            if state.active() {
                state.delay = None;
                state.job = None;
                state.truncated = true;
            } else {
                state.list_focus = false;
                ctx.memory_mut(|m| m.stop_text_input());
                self.editor_focus_request = true;
            }
            consume(Key::Escape);
        } else if mods.ctrl && mods.alt && key(Key::Enter) {
            state.request_replace(ctx, Target::All);
            consume(Key::Enter);
        } else if mods.alt {
            if key(Key::C) {
                state.query.case_sensitive ^= true;
            }
            if key(Key::W) {
                state.query.whole ^= true;
            }
            if key(Key::R) {
                state.query.regex ^= true;
            }
            if key(Key::P) {
                state.preserve ^= true;
            }
            if key(Key::J) {
                state.details ^= true;
                state.select_field(if state.details {
                    Field::Include
                } else {
                    Field::Query
                });
            }
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        } else if key(Key::Tab) {
            consume(Key::Tab);
            let i = focus.unwrap_or(fields.len());
            let n = fields.len() + 1;
            let dest = (i + if mods.shift { n - 1 } else { 1 }) % n;
            if dest == fields.len() && !state.rows.is_empty() {
                state.list_focus = true;
                state.selected.get_or_insert(0);
                ctx.memory_mut(|m| m.stop_text_input());
            } else {
                state.select_field(fields[dest % fields.len()]);
            }
        } else if state.list_focus {
            let n = state.rows.len();
            let current = state.selected.unwrap_or(0).min(n.saturating_sub(1));
            if let Some(row) = state.rows.get(current).copied() {
                let mut next = current;
                if key(Key::ArrowDown) {
                    next = (current + 1).min(n - 1);
                }
                if key(Key::ArrowUp) {
                    next = current.saturating_sub(1);
                }
                if key(Key::Home) {
                    next = 0;
                }
                if key(Key::End) {
                    next = n - 1;
                }
                if key(Key::PageUp) {
                    next = current.saturating_sub(10);
                }
                if key(Key::PageDown) {
                    next = (current + 10).min(n - 1);
                }
                if key(Key::ArrowLeft) || key(Key::ArrowRight) {
                    let left = key(Key::ArrowLeft);
                    if let Row::Hit(i, _) = row {
                        if left {
                            next = state
                                .rows
                                .iter()
                                .position(|r| *r == Row::File(i))
                                .unwrap_or(current);
                        }
                    } else {
                        let collapsed = match row {
                            Row::File(i) => state.collapsed.contains(&state.files[i].path),
                            Row::Folder(i) => state.files[i]
                                .path
                                .parent()
                                .is_some_and(|p| state.collapsed.contains(p)),
                            _ => false,
                        };
                        if left != collapsed {
                            state.toggle(row);
                        } else if !left {
                            next = (next + 1).min(n - 1);
                        }
                    }
                }
                if key(Key::Delete) {
                    state.dismiss(row);
                }
                if key(Key::Enter) {
                    state.open_row(self, row, true, mods.ctrl);
                    consume(Key::Enter);
                }
                state.selected = (!state.rows.is_empty())
                    .then_some(next.min(state.rows.len().saturating_sub(1)));
                state.reveal = true;
            }
        } else if key(Key::Enter) {
            consume(Key::Enter);
            state.update(self, ctx, true);
        } else if key(Key::ArrowDown) && !state.rows.is_empty() {
            state.list_focus = true;
            state.selected = Some(0);
            state.reveal = true;
            ctx.memory_mut(|m| m.stop_text_input());
            consume(Key::ArrowDown);
        }
        self.search = state;
        true
    }
}
pub(super) fn split_patterns(raw: &str) -> Vec<String> {
    engine::split_patterns(raw)
}
