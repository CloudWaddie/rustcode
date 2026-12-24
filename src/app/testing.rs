//! Test Explorer, native runners and extension-provided test controllers.
//! A run owns the exact set of requested cases. Results from an older request
//! are never applied to a newer run, even if the same test is selected again.
use super::*;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::mpsc,
    time::{Duration, Instant},
};
mod model;
use model::*;
mod discover;
mod gutter;
mod provider;
mod results;
mod runner;
mod view;

const RESULTS: usize = 5;

#[derive(Clone)]
enum Selection {
    All,
    Current,
    File,
    Failed,
    Last,
    Item(Id),
    Cases(Vec<Id>),
}

#[derive(Default)]
pub(super) struct State {
    discovery: discover::Discovery,
    native: Vec<Item>,
    providers: BTreeMap<Source, provider::Controller>,
    items: Vec<Item>,
    index: HashMap<Id, usize>,
    lines: HashMap<PathBuf, HashMap<usize, usize>>,
    failures: HashMap<PathBuf, HashMap<usize, Id>>,
    latest: HashMap<Id, Case>,
    aggregates: HashMap<Id, Case>,
    history: VecDeque<Report>,
    pending: Option<(Selection, u8)>,
    started: Option<Instant>,
    failed_during_run: Option<Id>,
    workers: HashMap<u64, runner::Worker>,
    requests: HashMap<u64, Source>,
    next: u64,
    update: bool,
    explorer: view::Explorer,
    results: results::View,
    peek: Option<gutter::Peek>,
    pub(super) show_tab: bool,
}

impl State {
    pub fn visible(&self) -> bool {
        !self.items.is_empty() || !self.providers.is_empty()
    }
    pub fn badge(&self) -> usize {
        self.latest.values().filter(|c| c.status.failed()).count()
    }
    fn running(&self) -> bool {
        self.started.is_some()
    }
    fn rebuild(&mut self) {
        self.items.clear();
        self.index.clear();
        self.lines.clear();
        let mut covered = HashSet::new();
        for controller in self.providers.values() {
            for item in &controller.items {
                if let Some(file) = &item.file {
                    covered.insert(file);
                }
                self.items.push(item.clone());
            }
        }
        self.native.sort_by(|a, b| a.file.cmp(&b.file));
        self.items.extend(
            self.native
                .iter()
                .filter(|i| i.file.as_ref().is_none_or(|f| !covered.contains(f)))
                .cloned(),
        );
        for (index, item) in self.items.iter().enumerate() {
            self.index.insert(item.id.clone(), index);
            if let (Some(file), Some(line)) = (&item.file, item.line) {
                self.lines
                    .entry(file.clone())
                    .or_default()
                    .insert(line, index);
            }
        }
        self.latest.retain(|id, _| self.index.contains_key(id));
        self.explorer
            .expanded
            .retain(|id| self.index.contains_key(id));
        self.aggregate();
    }
    fn item(&self, id: &Id) -> Option<&Item> {
        self.items.get(*self.index.get(id)?)
    }
    fn result(&self, id: &Id) -> Option<&Case> {
        self.aggregates.get(id).or_else(|| self.latest.get(id))
    }
    fn status(&self, id: &Id) -> Status {
        self.result(id).map(|c| c.status).unwrap_or_default()
    }
    fn aggregate(&mut self) {
        self.aggregates.clear();
        self.failures.clear();
        for (id, case) in &self.latest {
            let mut parent = id.parent();
            while let Some(key) = parent {
                parent = key.parent();
                self.aggregates.entry(key).or_default().combine(case);
            }
            if case.status.failed()
                && let Some(msg) = case.messages.first()
                && let Some(item) = self.item(id)
                && let (Some(path), Some(line)) = (
                    msg.file.as_ref().or(item.file.as_ref()),
                    msg.line.or(item.line),
                )
            {
                self.failures
                    .entry(path.clone())
                    .or_default()
                    .insert(line, id.clone());
            }
        }
        self.update = false;
    }
    fn at(&self, file: &Path, line: usize) -> Option<&Item> {
        self.items
            .iter()
            .filter(|i| {
                i.file.as_deref() == Some(file)
                    && i.line.is_some_and(|start| start <= line)
                    && i.end >= line
            })
            .max_by_key(|i| i.id.ids.len())
    }
    fn update_result(&mut self, update: Update) {
        let Some(report) = self.history.front_mut() else {
            return;
        };
        match update {
            Update::Status(id, status, duration, messages) => {
                let case = report.record(id.clone());
                case.status = status;
                if duration.is_some() {
                    case.duration = duration;
                }
                for msg in messages {
                    if case.messages.len() < 50 {
                        case.messages.push(msg);
                    }
                }
                if status.failed() && self.failed_during_run.is_none() {
                    self.failed_during_run = Some(id.clone());
                }
                self.latest.insert(
                    id,
                    Case {
                        status,
                        duration: case.duration,
                        messages: case.messages.clone(),
                        ..Default::default()
                    },
                );
                self.update = true;
            }
            Update::Output(id, text) => {
                report.output(&text);
                if let Some(id) = id {
                    append(&mut report.record(id).output, &text, 65_536);
                }
            }
            Update::Error(error) => {
                report.error = true;
                report.output(&format!("\n{error}\n"));
            }
            Update::End => {}
        }
    }
    fn finish(&mut self, canceled: bool) {
        let Some(started) = self.started.take() else {
            return;
        };
        if let Some(report) = self.history.front_mut() {
            report.duration = started.elapsed().as_secs_f64() * 1000.;
            report.canceled = canceled;
            for (id, case) in &mut report.cases {
                if case.status.busy() {
                    case.status = Status::Unset;
                    self.latest.remove(id);
                }
            }
            if canceled {
                report.output("\nTest run canceled.\n");
            }
        }
        self.aggregate();
    }
}

impl VSCodeClone {
    pub(super) fn testing_action(&mut self, ctx: &egui::Context, action: &str) {
        match action {
            "testing-view" => {
                self.activity = Activity::Testing;
                self.sidebar_visible = true;
                self.explorer.focused = false;
                self.testing.explorer.focus = true;
            }
            "testing-show-results" => {
                self.testing.show_tab = true;
                self.focus_panel(ctx, RESULTS);
            }
            "testing-refresh" => {
                self.testing.discovery.refresh();
                for source in self.testing.providers.keys().cloned().collect::<Vec<_>>() {
                    self.request_tests(&source, "refresh", None);
                }
            }
            "testing-cancel" => self.cancel_tests(),
            "testing-clear" => {
                self.cancel_tests();
                self.testing.latest.clear();
                self.testing.history.clear();
                self.testing.aggregate();
                self.testing.results = Default::default();
                self.testing.peek = None;
            }
            "testing-collapse" => self.testing.explorer.expanded.clear(),
            "testing-goto" => {
                if let Some(tab) = self.tabs.get(self.active_tab)
                    && let Some(file) = &tab.path
                    && let Some(item) = self.testing.at(file, tab.cursor_line)
                {
                    let id = item.id.clone();
                    self.testing.explorer.select(id, true);
                    self.activity = Activity::Testing;
                    self.sidebar_visible = true;
                }
            }
            "testing-last-output" => {
                self.testing.results.select(0, None);
                self.testing_action(ctx, "testing-show-results");
            }
            "testing-next-failure" => self.next_failure(false),
            "testing-prev-failure" => self.next_failure(true),
            id => {
                let selection = match id {
                    "testing-run-all" | "testing-debug-all" => Selection::All,
                    "testing-current" | "testing-debug-current" => Selection::Current,
                    "testing-file" | "testing-debug-file" => Selection::File,
                    "testing-rerun-failed" => Selection::Failed,
                    "testing-rerun" => Selection::Last,
                    _ => return,
                };
                self.queue_tests(
                    selection,
                    if id.starts_with("testing-debug") {
                        4
                    } else {
                        2
                    },
                );
            }
        }
        ctx.request_repaint();
    }
    fn queue_tests(&mut self, selection: Selection, kind: u8) {
        if !self.workspace_trusted {
            self.trust_dialog_open = true;
            return;
        }
        if self.testing.running() {
            self.cancel_tests();
        }
        if self.custom_setting("testing.saveBeforeTest", true) {
            let dirty = |tab: &EditorTab| tab.path.is_some() && tab.editable() && tab.dirty();
            if self.tabs.iter().chain(self.grid.other_tabs()).any(dirty) {
                self.save_dirty(true);
                if self.tabs.iter().chain(self.grid.other_tabs()).any(dirty) {
                    self.notify("Unable to save all files before running tests.");
                    return;
                }
                self.testing.discovery.refresh();
            }
        }
        self.testing.pending = Some((selection, kind));
    }
    fn selected_tests(&self, selection: &Selection) -> Vec<Item> {
        let state = &self.testing;
        let tab = self.tabs.get(self.active_tab);
        let path = tab.and_then(|tab| tab.path.as_deref());
        let tree = match selection {
            Selection::Current => path
                .and_then(|file| state.at(file, tab?.cursor_line))
                .map(|i| &i.id),
            Selection::Item(id) => Some(id),
            _ => None,
        };
        let requested = match selection {
            Selection::Cases(ids) => Some(ids),
            Selection::Last => state.history.front().map(|report| &report.selection),
            _ => None,
        };
        let selected: HashSet<_> = requested.into_iter().flatten().collect();
        state
            .items
            .iter()
            .filter(|item| {
                if item.branch && !item.lazy {
                    return false;
                }
                if state
                    .explorer
                    .hidden
                    .iter()
                    .any(|parent| item.id.under(parent))
                {
                    return false;
                }
                match selection {
                    Selection::All => true,
                    Selection::Current | Selection::Item(_) => {
                        tree.is_some_and(|parent| item.id.under(parent))
                    }
                    Selection::File => path.is_some() && item.file.as_deref() == path,
                    Selection::Failed => state.status(&item.id).failed(),
                    Selection::Last | Selection::Cases(_) => selected.contains(&item.id),
                }
            })
            .cloned()
            .collect()
    }
    fn begin_tests(&mut self, selection: Selection, kind: u8) {
        if !self.workspace_trusted {
            return;
        }
        let tests = self.selected_tests(&selection);
        if tests.is_empty() {
            let hint = match selection {
                Selection::Current => "No tests found at the cursor.",
                Selection::File => "No tests found in the current file.",
                Selection::Failed => "There are no failed tests to rerun.",
                Selection::Last => "There is no previous test run.",
                _ => "No tests found in this workspace.",
            };
            self.notify(hint);
            return;
        }
        let mut grouped: BTreeMap<Source, Vec<Item>> = BTreeMap::new();
        let mut report = Report::default();
        for item in tests {
            report.selection.push(item.id.clone());
            grouped
                .entry(item.id.source.clone())
                .or_default()
                .push(item);
        }
        report.label = grouped
            .keys()
            .map(Source::label)
            .collect::<Vec<_>>()
            .join(", ");
        let all = matches!(selection, Selection::All) && self.testing.explorer.hidden.is_empty();
        self.testing.history.push_front(report);
        self.testing.history.truncate(10);
        self.testing.results.begin();
        self.testing.peek = None;
        self.testing.started = Some(Instant::now());
        self.testing.failed_during_run = None;
        self.testing.show_tab = true;
        match self
            .str_setting("testing.automaticallyOpenTestResults", "openOnTestStart")
            .as_str()
        {
            "openOnTestStart" => self.show_test_panel(),
            "openExplorerOnTestStart" => {
                self.activity = Activity::Testing;
                self.sidebar_visible = true;
            }
            _ => {}
        }
        for (source, cases) in grouped {
            self.testing.next += 1;
            let n = self.testing.next;
            self.testing.requests.insert(n, source.clone());
            for item in &cases {
                self.testing.update_result(Update::Status(
                    item.id.clone(),
                    Status::Queued,
                    None,
                    Vec::new(),
                ));
            }
            if matches!(source, Source::Extension(..)) {
                if !self.start_profile(n, &source, all, &cases, kind) {
                    self.testing.requests.remove(&n);
                }
            } else if kind == 2 {
                let python = self.str_setting("python.defaultInterpreterPath", "");
                let worker = runner::Worker::start(source, cases, all, python);
                self.testing.workers.insert(n, worker);
            } else {
                self.test_update(
                    n,
                    Update::Error(format!("No debug profile provided for {}.", source.label())),
                );
                self.testing.requests.remove(&n);
            }
        }
    }
    fn show_test_panel(&mut self) {
        self.panel_visible = true;
        self.bottom_tab = RESULTS;
        self.terminal_focused = false;
        self.panel.focused = false;
    }
    fn test_update(&mut self, n: u64, update: Update) {
        if !self.testing.requests.contains_key(&n) {
            return;
        }
        if matches!(update, Update::End) {
            self.testing.workers.remove(&n);
            self.testing.requests.remove(&n);
        } else {
            self.testing.update_result(update);
        }
    }
    pub(super) fn cancel_tests(&mut self) {
        self.testing.pending = None;
        for (n, source) in self.testing.requests.drain() {
            if let Source::Extension(extension, controller) = source {
                self.extension_host.send_to(&extension,&serde_json::json!({"type":"testRequest","action":"cancel","request":n,"controller":controller}));
            }
        }
        self.testing.workers.clear();
        self.testing.finish(true);
    }
    pub(super) fn revoke_testing(&mut self) {
        self.cancel_tests();
        self.testing.providers.clear();
        self.testing.rebuild();
    }
    pub(super) fn poll_tests(&mut self, ctx: &egui::Context) {
        self.poll_discovery(ctx);
        if !self.testing.discovery.busy()
            && let Some((selection, kind)) = self.testing.pending.take()
        {
            self.begin_tests(selection, kind);
        }
        if !self.testing.running() {
            return;
        }
        let mut updates = Vec::new();
        for (n, worker) in &self.testing.workers {
            for _ in 0..256 {
                match worker.rx.try_recv() {
                    Ok(update) => {
                        let end = matches!(update, Update::End);
                        updates.push((*n, update));
                        if end {
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        updates.push((
                            *n,
                            Update::Error("Test runner stopped unexpectedly.".into()),
                        ));
                        updates.push((*n, Update::End));
                        break;
                    }
                }
            }
        }
        for (n, update) in updates {
            self.test_update(n, update);
        }
        if self.testing.update {
            self.testing.aggregate();
        }
        if self.testing.requests.is_empty() {
            self.testing.finish(false);
            let failed = self.testing.failed_during_run.take();
            let error = self.testing.history.front().is_some_and(|r| r.error);
            let open = self.str_setting("testing.automaticallyOpenTestResults", "openOnTestStart");
            if (error || failed.is_some()) && open == "openOnTestFailure"
                || open == "openOnTestCompletion"
            {
                self.show_test_panel();
            }
            if let Some(id) = failed {
                let policy = self.str_setting(
                    "testing.automaticallyOpenPeekView",
                    "failureInVisibleDocument",
                );
                let visible = self.testing.item(&id).is_some_and(|i| {
                    i.file.as_ref() == self.tabs.get(self.active_tab).and_then(|t| t.path.as_ref())
                });
                if policy == "failureAnywhere" || policy == "failureInVisibleDocument" && visible {
                    self.peek_test(&id);
                }
            }
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
    }
    fn open_test_location(&mut self, id: &Id, failure: bool, side: bool) {
        let Some(item) = self.testing.item(id) else {
            return;
        };
        let msg = if failure {
            self.testing.latest.get(id).and_then(|c| c.messages.first())
        } else {
            None
        };
        let Some(file) = msg
            .and_then(|m| m.file.as_ref())
            .or(item.file.as_ref())
            .cloned()
        else {
            return;
        };
        if !file.is_file() {
            return;
        }
        let at = msg.and_then(|m| m.line).or(item.line).map(|line| {
            let col = msg.and_then(|m| m.column).unwrap_or(item.column);
            picker::Address::new(line as i64 + 1, col as i64 + 1)
        });
        self.open_at(file, at, side);
        self.editor_focus_request = true;
        self.testing.explorer.focused = false;
    }
}
#[cfg(test)]
mod tests;
