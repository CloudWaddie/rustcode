//! Task execution is coordinated from the workbench. Each running step
//! owns a terminal id, never an index into a reorderable list of panes.
use super::*;
use catalog::{Catalog, Task, list, text};
use graph::{Graph, Job, Status};
use serde_json::{Value, json};
use std::collections::VecDeque;
mod catalog;
mod command;
mod configure;
mod extension;
mod graph;
pub(super) use extension::Spec;
mod picker;
mod problem;
#[cfg(test)]
mod tests;
pub(super) use command::Invocation;
pub(super) use picker::{Action, Pick};
pub(super) use problem::Parser;

struct Request {
    id: u64,
    graph: Graph,
    catalog: Catalog,
    questions: VecDeque<Value>,
    answers: HashMap<String, String>,
}
#[derive(Default)]
pub(super) struct State {
    catalog: Catalog,
    pub(super) api: extension::Bridge,
    next: u64,
    jobs: Vec<Job>,
    results: VecDeque<(u64, bool)>,
    prompt: Option<Request>,
    pub recent: Vec<String>,
    pub pinned: Vec<String>,
}
impl State {
    pub fn running(&self) -> bool {
        !self.jobs.is_empty()
    }
    pub fn active_count(&self) -> usize {
        self.jobs.len()
    }
    pub fn result(&self, id: u64) -> Option<bool> {
        self.results
            .iter()
            .find_map(|&(n, ok)| (id == n).then_some(ok))
            .or_else(|| self.jobs.iter().find(|j| j.id == id).and_then(Job::done))
    }
    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
    fn complete(&mut self, id: u64, success: bool) {
        self.api.end(id);
        self.results.push_front((id, success));
        self.results.truncate(50);
    }
    pub fn finished(&mut self, id: u64, code: u32) {
        for job in &mut self.jobs {
            job.background.retain(|&n| n != id);
            for step in &mut job.steps {
                if step.status == Status::Running(id) {
                    step.status = Status::Complete(code);
                    return;
                }
            }
        }
    }
    pub fn background_ready(&mut self, id: u64) {
        for job in &mut self.jobs {
            if let Some(step) = job
                .steps
                .iter_mut()
                .find(|s| s.status == Status::Running(id))
            {
                step.status = Status::Complete(0);
                job.background.push(id);
                return;
            }
        }
    }
    pub fn cancel_prompt(&mut self) {
        self.api.picker = None;
        if let Some(req) = self.prompt.take() {
            self.complete(req.id, false);
        }
    }
    pub fn clear(&mut self) {
        self.cancel_prompt();
        for job in std::mem::take(&mut self.jobs) {
            self.complete(job.id, false);
        }
        self.catalog = Catalog::default();
        self.api = extension::Bridge::default();
    }
    pub fn status(&self) -> String {
        self.jobs
            .iter()
            .map(|j| j.label.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl VSCodeClone {
    pub(super) fn start_task_by_name(&mut self, name: &str, root: &Path) -> Result<u64, String> {
        if !self.workspace_trusted {
            return Err("Trust the workspace to run tasks.".into());
        }
        if self.collect_task_providers("", None) {
            let id = self.tasks.next_id();
            self.tasks
                .api
                .launches
                .push((id, name.to_string(), root.to_owned()));
            return Ok(id);
        }
        self.run_named_task(name, root, None)
    }
    fn run_named_task(&mut self, name: &str, root: &Path, id: Option<u64>) -> Result<u64, String> {
        let catalog = Catalog::read_app(self);
        let i = catalog.find(name, root).or_else(|error| {
            if name == "cargo build" {
                catalog.find("cargo: build", root)
            } else if let Some(issue) = catalog.errors.first() {
                Err(issue.clone())
            } else {
                Err(error)
            }
        })?;
        self.request_from_catalog(catalog, i, id)
    }
    pub(super) fn start_program(&mut self, invocation: Invocation) -> Result<u64, String> {
        if !self.workspace_trusted {
            return Err("Trust this workspace before starting a program.".into());
        }
        let id = self.tasks.next_id();
        let job = Job::new(
            id,
            invocation.label.clone(),
            String::new(),
            Graph {
                nodes: vec![graph::Node {
                    index: 0,
                    after: vec![],
                }],
            },
            vec![Some(invocation)],
        );
        self.tasks.jobs.push(job);
        self.poll_tasks();
        Ok(id)
    }
    fn request_task(&mut self, index: usize) -> Result<u64, String> {
        self.request_from_catalog(self.tasks.catalog.clone(), index, None)
    }
    fn request_from_catalog(
        &mut self,
        catalog: Catalog,
        index: usize,
        requested_id: Option<u64>,
    ) -> Result<u64, String> {
        if !self.workspace_trusted {
            return Err("Trust the workspace to run tasks.".into());
        }
        if self.tasks.prompt.is_some() {
            return Err("Finish the current task input first.".into());
        }
        let task = catalog
            .tasks
            .get(index)
            .ok_or("The selected task no longer exists.")?;
        let key = task.key();
        let limit = task.raw["runOptions"]["instanceLimit"]
            .as_u64()
            .unwrap_or(1)
            .clamp(1, 64) as usize;
        if self.tasks.jobs.iter().filter(|j| j.key == key).count() >= limit {
            return Err(format!("Task '{}' is already running.", task.label));
        }
        let graph = Graph::prepare(&catalog, index)?;
        let mut ids = HashSet::new();
        let mut questions = VecDeque::new();
        for node in &graph.nodes {
            let spec = &catalog.tasks[node.index];
            if let Some(provider) = &spec.spec
                && !self.extension_host.is_running(&provider.owner)
            {
                return Err(format!(
                    "The provider for '{}' is no longer running.",
                    spec.label
                ));
            }
            let raw = spec.raw.to_string();
            for input in &spec.inputs {
                let name = text(&input["id"]);
                if name.is_empty()
                    || !raw.contains(&format!("${{input:{name}}}"))
                    || !ids.insert(name.to_string())
                {
                    continue;
                }
                if !matches!(text(&input["type"]), "promptString" | "pickString") {
                    return Err(format!(
                        "Input type '{}' is not supported.",
                        text(&input["type"])
                    ));
                }
                questions.push_back(input.clone());
            }
        }
        let id = requested_id.unwrap_or_else(|| self.tasks.next_id());
        let root = task.api_spec();
        if let Err(e) = self.next_input(Request {
            id,
            graph,
            catalog,
            questions,
            answers: HashMap::new(),
        }) {
            self.tasks.api.end(id);
            return Err(e);
        }
        if self.tasks.prompt.as_ref().is_some_and(|req| req.id == id) {
            self.tasks.api.begin(id, id, &root);
        }
        Ok(id)
    }
    fn next_input(&mut self, req: Request) -> Result<(), String> {
        if !self.workspace_trusted {
            self.tasks.complete(req.id, false);
            return Err("Workspace trust was revoked.".into());
        }
        if let Some(prompt) = req.questions.front() {
            let initial = if prompt["type"] == "promptString" {
                text(&prompt["default"]).to_string()
            } else {
                String::new()
            };
            self.tasks.prompt = Some(req);
            self.show_task_picker(Pick::Input, &initial);
            return Ok(());
        }
        if self.str_setting("task.saveBeforeRun", "always") == "always" {
            self.save_dirty(true);
            if self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .any(|t| t.editable() && t.path.is_some() && t.dirty())
            {
                return Err("Save pending changes before running the task.".into());
            }
        }
        let mut calls = Vec::new();
        for node in &req.graph.nodes {
            let task = &req.catalog.tasks[node.index];
            let call = self.resolve_task_command(task, &req.answers)?;
            if let Some(inv) = &call {
                Parser::new(&inv.matcher, &inv.root)?;
            }
            calls.push(call);
        }
        let root = &req.catalog.tasks[req.graph.nodes.last().unwrap().index];
        self.tasks.api.begin(req.id, req.id, &root.api_spec());
        let key = root.key();
        let job = Job::new(req.id, root.label.clone(), key.clone(), req.graph, calls);
        self.tasks.recent.retain(|k| *k != key);
        self.tasks.recent.insert(0, key);
        self.tasks.recent.truncate(30);
        if !self.tasks.running() {
            self.task_diagnostics.clear();
        }
        self.tasks.jobs.push(job);
        self.poll_tasks();
        Ok(())
    }
    pub(super) fn poll_tasks(&mut self) {
        if !self.workspace_trusted {
            if self.tasks.running() {
                self.tasks.clear();
            }
            return;
        }
        if self.tasks.jobs.is_empty() {
            return;
        }
        let mut available = 12usize.saturating_sub(
            self.tasks
                .jobs
                .iter()
                .map(|j| j.running().count())
                .sum::<usize>(),
        );
        for mut job in std::mem::take(&mut self.tasks.jobs) {
            let ready = job.runnable();
            for i in ready.into_iter().take(available) {
                let call = job.steps[i].invocation.take().unwrap();
                let execution = if i + 1 == job.steps.len() {
                    job.id
                } else {
                    self.tasks.next_id()
                };
                match self.start_task_terminal(job.id, execution, call) {
                    Ok(terminal) => {
                        job.last = Some(terminal);
                        job.steps[i].status = Status::Running(terminal);
                        available -= 1;
                    }
                    Err(e) => {
                        self.notify(format!("Cannot start '{}'. {e}", job.label));
                        job.steps[i].status = Status::Complete(1);
                    }
                }
            }
            if let Some(ok) = job.done()
                && job.background.is_empty()
            {
                self.tasks.complete(job.id, ok);
            } else {
                self.tasks.jobs.push(job);
            }
        }
    }
    pub(super) fn cancel_task(&mut self, id: u64) {
        if let Some(pos) = self
            .tasks
            .api
            .launches
            .iter()
            .position(|(job, _, _)| *job == id)
        {
            self.tasks.api.launches.remove(pos);
            self.tasks.complete(id, false);
            return;
        }
        if self.tasks.prompt.as_ref().is_some_and(|q| q.id == id) {
            self.command_palette = false;
            self.command_query.clear();
            self.tasks.cancel_prompt();
        }
        if let Some(index) = self.tasks.jobs.iter().position(|job| job.id == id) {
            let job = self.tasks.jobs.remove(index);
            for term in job.running() {
                self.end_task_terminal(term);
            }
            self.tasks.complete(id, false);
        }
    }
    pub(super) fn restart_task(&mut self, id: u64) {
        let Some(key) = self
            .tasks
            .jobs
            .iter()
            .find(|j| j.id == id)
            .map(|j| j.key.clone())
        else {
            return;
        };
        if key.is_empty() {
            self.notify("Start this program again from Run and Debug.");
            return;
        }
        self.cancel_task(id);
        self.run_task_key(&key);
    }
    fn run_task_key(&mut self, key: &str) {
        self.tasks.catalog = Catalog::read_app(self);
        if let Some(index) = self.tasks.catalog.tasks.iter().position(|t| t.key() == key) {
            if let Err(e) = self.request_task(index) {
                self.notify(e);
            }
        } else {
            self.notify("The task is no longer available.");
        }
    }
}
