use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Pick {
    Run,
    All,
    Provider(usize),
    Collecting,
    Build,
    Test,
    Configure,
    Default(&'static str),
    Show,
    Restart,
    Stop,
    Input,
}
#[derive(Clone, Debug)]
pub(in crate::app) enum Action {
    Task(usize),
    More(Pick),
    Active(u64),
    Answer(String),
    Open,
    TerminateAll,
    Pin(usize),
    Configure(usize),
    Forget(usize),
}
pub(in crate::app) struct Choice {
    pub label: String,
    pub detail: String,
    pub group: String,
    pub action: Action,
    pub pinned: bool,
    pub recent: bool,
    pub folder: bool,
}
impl Choice {
    fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action,
            detail: String::new(),
            group: String::new(),
            folder: false,
            pinned: false,
            recent: false,
        }
    }
}
impl State {
    pub fn sensitive(&self) -> bool {
        self.prompt
            .as_ref()
            .and_then(|p| p.questions.front())
            .is_some_and(|v| v["password"] == true)
    }
    pub fn hint(&self, mode: Pick) -> &str {
        match mode {
            Pick::Run | Pick::All | Pick::Provider(_) => "Select the task to run",
            Pick::Collecting => "Detecting tasks...",
            Pick::Build => "Select the build task to run",
            Pick::Test => "Select the test task to run",
            Pick::Configure => "Select a task to configure",
            Pick::Default("test") => "Select the task to be used as the default test task",
            Pick::Default(_) => "Select the task to be used as the default build task",
            Pick::Show => "Select the task to show its output",
            Pick::Restart => "Select the task to restart",
            Pick::Stop => "Select the task to terminate",
            Pick::Input => self
                .prompt
                .as_ref()
                .and_then(|p| p.questions.front())
                .and_then(|v| v["description"].as_str())
                .unwrap_or("Enter task input"),
        }
    }

    pub fn choices(&self, mode: Pick, q: &str, multi: bool) -> Vec<Choice> {
        let matches = |s: &str| fuzzy_score(q, s).is_some();
        if mode == Pick::Collecting {
            return vec![];
        }
        if mode == Pick::Input {
            let Some(question) = self.prompt.as_ref().and_then(|r| r.questions.front()) else {
                return vec![];
            };
            if question["type"] == "pickString" {
                let mut options = list(&question["options"])
                    .filter_map(|item| {
                        let value = item.as_str().or_else(|| item["value"].as_str())?;
                        let title = item["label"].as_str().unwrap_or(value);
                        if !matches(title) && !matches(value) {
                            return None;
                        }
                        let mut row = Choice::new(title, Action::Answer(value.into()));
                        if title != value {
                            row.detail = value.into();
                        }
                        Some((question["default"] != value, row))
                    })
                    .collect::<Vec<_>>();
                options.sort_by_key(|(order, _)| *order);
                return options.into_iter().map(|(_, row)| row).collect();
            }
            return vec![Choice::new(
                "Press Enter to confirm or Escape to cancel",
                Action::Answer(q.to_owned()),
            )];
        }
        if matches!(mode, Pick::Show | Pick::Restart | Pick::Stop) {
            let mut rows = self
                .jobs
                .iter()
                .filter(|j| matches(&j.label))
                .map(|job| Choice::new(&job.label, Action::Active(job.id)))
                .collect::<Vec<_>>();
            if mode == Pick::Stop && rows.len() > 1 {
                rows.push(Choice::new("Terminate All Tasks", Action::TerminateAll));
            }
            return rows;
        }
        let mut rows = Vec::new();
        let mut providers = std::collections::BTreeMap::new();
        for (index, t) in self.catalog.tasks.iter().enumerate() {
            if t.raw["hide"] == true && mode != Pick::Configure {
                continue;
            }
            let provider = t.provider();
            let key = t.key();
            let recent = self
                .recent
                .iter()
                .position(|s| s == &key)
                .filter(|_| mode == Pick::Run);
            let pinned = self
                .pinned
                .iter()
                .position(|s| s == &key)
                .filter(|_| mode == Pick::Run);
            match mode {
                Pick::Build if t.group() != "build" => continue,
                Pick::Test if t.group() != "test" => continue,
                Pick::Provider(i)
                    if self
                        .catalog
                        .tasks
                        .get(i)
                        .is_none_or(|entry| entry.provider() != provider) =>
                {
                    continue;
                }
                Pick::Run if provider != "configured" && recent.is_none() && pinned.is_none() => {
                    providers.insert(provider, index);
                    continue;
                }
                _ => {}
            }
            let label = if multi {
                format!("{} ({})", t.label, t.folder)
            } else {
                t.label.clone()
            };
            if !matches(&label) && !matches(&t.detail) {
                continue;
            }
            let mut choice = Choice::new(label, Action::Task(index));
            choice.detail = t.detail.clone();
            choice.pinned = pinned.is_some();
            choice.recent = recent.is_some();
            let order = if pinned.is_some() {
                0
            } else if recent.is_some() {
                1
            } else if provider == "configured" {
                2
            } else {
                3
            };
            let rank = pinned.or(recent).unwrap_or_else(|| {
                if matches!(mode, Pick::Default(_) | Pick::Configure) {
                    index
                } else {
                    0
                }
            });
            rows.push((order, rank, choice));
        }
        rows.sort_by_cached_key(|(order, rank, c)| (*order, *rank, c.label.to_lowercase()));
        let mut out = Vec::new();
        let mut last = None;
        for (order, _, mut row) in rows {
            if last != Some(order)
                && !matches!(mode, Pick::Default(_) | Pick::Configure | Pick::Provider(_))
            {
                row.group = match order {
                    0 => "pinned",
                    1 => "recently used",
                    2 if matches!(mode, Pick::Build | Pick::Test) => "configured tasks",
                    2 => "configured",
                    _ => "detected tasks",
                }
                .to_owned();
                last = Some(order);
            }
            out.push(row);
        }
        if mode == Pick::Run {
            let mut first = true;
            for (&provider, &index) in &providers {
                if !matches(provider) {
                    continue;
                }
                let mut row = Choice::new(provider, Action::More(Pick::Provider(index)));
                row.folder = true;
                if first {
                    row.group = "contributed".into();
                    first = false;
                }
                out.push(row);
            }
            if !providers.is_empty() {
                out.push(Choice::new("Show All Tasks...", Action::More(Pick::All)));
            }
        }
        if matches!(mode, Pick::Build | Pick::Test) && out.is_empty() && q.is_empty() {
            let label = if mode == Pick::Build {
                "No build task to run found. Configure Build Task…"
            } else {
                "No test task to run found. Configure Test Task…"
            };
            out.push(Choice::new(
                label,
                Action::More(Pick::Default(if mode == Pick::Build {
                    "build"
                } else {
                    "test"
                })),
            ));
        } else if mode == Pick::Configure || (out.is_empty() && q.is_empty()) {
            out.push(Choice::new(
                if out.is_empty() {
                    "Create tasks.json file from template"
                } else {
                    "Open tasks.json"
                },
                Action::Open,
            ));
        }
        out
    }
}

impl VSCodeClone {
    pub(in crate::app) fn run_build_task(&mut self) {
        self.task_action("build-task");
    }
    pub(in crate::app) fn task_action(&mut self, id: &str) {
        if !self.workspace_trusted {
            self.trust_dialog_open = true;
            return;
        }
        if id == "rerun-task" {
            if let Some(key) = self.tasks.recent.first().cloned() {
                self.run_task_key(&key);
            } else {
                self.notify("There are no recently used tasks.");
            }
            return;
        }
        let mode = match id {
            "build-task" | "tasks-build" => Pick::Build,
            "test-task" => Pick::Test,
            "show-task" => Pick::Show,
            "stop-task" => Pick::Stop,
            "restart-task" => Pick::Restart,
            "configure-tasks" => Pick::Configure,
            "default-build" => Pick::Default("build"),
            "default-test" => Pick::Default("test"),
            "run-task" if self.custom_setting("task.quickOpen.showAll", false) => Pick::All,
            _ => Pick::Run,
        };
        if !matches!(mode, Pick::Show | Pick::Stop | Pick::Restart)
            && self.collect_task_providers("", None)
        {
            self.tasks.api.picker = Some(mode);
            self.show_task_picker(Pick::Collecting, "");
            return;
        }
        self.open_task_list(mode);
    }
    pub(super) fn open_task_list(&mut self, mode: Pick) {
        let running = matches!(mode, Pick::Show | Pick::Stop | Pick::Restart);
        if running {
            if !self.tasks.running() {
                self.notify("No running tasks.");
                return;
            }
            if self.tasks.jobs.len() == 1 {
                let id = self.tasks.jobs[0].id;
                self.choose_task(mode, Action::Active(id));
                return;
            }
        } else {
            self.tasks.catalog = Catalog::read_app(self);
            for error in self.tasks.catalog.errors.clone() {
                self.notify(error);
            }
        }
        if let Some(group) = match mode {
            Pick::Build => Some("build"),
            Pick::Test => Some("test"),
            _ => None,
        } {
            let candidates = self
                .tasks
                .catalog
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.group() == group && t.raw["hide"] != true)
                .collect::<Vec<_>>();
            let defaults = candidates
                .iter()
                .filter(|(_, t)| t.default_for(group))
                .collect::<Vec<_>>();
            let selected = if defaults.len() == 1 {
                Some(defaults[0].0)
            } else if candidates.len() == 1 {
                Some(candidates[0].0)
            } else {
                None
            };
            if let Some(i) = selected {
                self.choose_task(mode, Action::Task(i));
                return;
            }
        }
        self.show_task_picker(mode, "");
    }
    pub(in crate::app) fn choose_task(&mut self, mode: Pick, action: Action) {
        match action {
            Action::More(next) => self.show_task_picker(next, ""),
            Action::Active(id) => match mode {
                Pick::Stop => self.cancel_task(id),
                Pick::Restart => self.restart_task(id),
                _ => {
                    let target = self
                        .tasks
                        .jobs
                        .iter()
                        .find(|j| j.id == id)
                        .and_then(|job| job.running().next().or(job.last));
                    if let Some(session) = target {
                        self.reveal_task_terminal(session);
                    }
                }
            },
            Action::TerminateAll => {
                for id in self.tasks.jobs.iter().map(|j| j.id).collect::<Vec<_>>() {
                    self.cancel_task(id);
                }
            }
            Action::Open => self.open_task_config(),
            Action::Answer(answer) => {
                if let Some(mut req) = self.tasks.prompt.take()
                    && let Some(question) = req.questions.pop_front()
                {
                    let id = req.id;
                    req.answers.insert(text(&question["id"]).to_owned(), answer);
                    if let Err(e) = self.next_input(req) {
                        self.tasks.complete(id, false);
                        self.notify(e);
                    }
                }
            }
            Action::Task(i) if !matches!(mode, Pick::Configure | Pick::Default(_)) => {
                if let Err(e) = self.request_task(i) {
                    self.notify(e);
                }
            }
            Action::Task(i) | Action::Configure(i) => {
                if let Some(task) = self.tasks.catalog.tasks.get(i).cloned() {
                    let group = if let Pick::Default(group) = mode {
                        Some(group)
                    } else {
                        None
                    };
                    if let Err(e) = self.configure_task(&task, group) {
                        self.notify(e);
                    }
                }
            }
            Action::Pin(i) | Action::Forget(i) => {
                if let Some(task) = self.tasks.catalog.tasks.get(i) {
                    let key = task.key();
                    if matches!(action, Action::Forget(_)) {
                        self.tasks.recent.retain(|k| k != &key);
                    } else if self.tasks.pinned.contains(&key) {
                        self.tasks.pinned.retain(|k| k != &key);
                    } else {
                        self.tasks.pinned.insert(0, key);
                    }
                }
                self.show_task_picker(mode, "");
            }
        }
    }
}
