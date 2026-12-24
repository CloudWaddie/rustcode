//! Task providers share the native dependency scheduler and terminal pool.
//! Provider discovery runs asynchronously. Responses must match both the
//! request sequence and the extension which received it.
use super::*;
mod wire;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
pub(in crate::app) use wire::Spec;

type Provider = (String, String);
struct Fetch {
    owner: String,
    id: u64,
    kind: String,
}
struct Execution {
    job: u64,
    task: Value,
    terminal: Option<u64>,
    opening: bool,
}

#[derive(Default)]
pub(in crate::app) struct Bridge {
    registrations: HashMap<(String, u64), String>,
    requests: BTreeMap<Provider, (u64, Instant)>,
    cache: BTreeMap<Provider, Vec<Value>>,
    waiting: Vec<Fetch>,
    pub(super) picker: Option<Pick>,
    pub(super) launches: Vec<(u64, String, PathBuf)>,
    sequence: u64,
    running: BTreeMap<u64, Execution>,
    events: Vec<(Option<String>, Value)>,
}

impl Bridge {
    pub(super) fn supplement(&self, scope: &workspace::Scope, catalog: &mut Catalog) {
        for ((owner, kind), list) in &self.cache {
            for wire in list {
                if wire["definition"]["type"] != *kind {
                    continue;
                }
                let found = if let Some(key) = wire["configured"].as_str() {
                    let Some(i) = catalog
                        .tasks
                        .iter()
                        .position(|t| t.index.is_some() && t.key() == key)
                    else {
                        continue;
                    };
                    // Do not apply a callback resolved for an older definition.
                    if catalog.tasks[i].api_spec().data["definition"] != wire["definition"] {
                        continue;
                    }
                    Some(i)
                } else {
                    None
                };
                match Task::from_api(scope, owner, wire.clone(), found.map(|i| &catalog.tasks[i])) {
                    Ok(task) => {
                        if let Some(i) = found {
                            catalog.tasks[i] = task;
                        } else if !catalog.tasks.iter().any(|t| t.key() == task.key()) {
                            catalog.tasks.push(task);
                        }
                    }
                    Err(message) => catalog.errors.push(message),
                }
            }
        }
    }
    pub(in crate::app) fn begin(&mut self, id: u64, job: u64, spec: &Spec) {
        if self.running.contains_key(&id) {
            return;
        }
        let opening = spec.custom().is_some();
        if !opening {
            self.events
                .push((None, json!({"type":"taskStart","id":id,"task":spec.data})));
        }
        self.running.insert(
            id,
            Execution {
                job,
                task: spec.data.clone(),
                terminal: None,
                opening,
            },
        );
    }
    pub(in crate::app) fn custom(&mut self, spec: &Spec, key: u64, terminal: Value) {
        self.events.push((Some(spec.owner.clone()),json!({"type":"taskOpen","key":key,"terminal":terminal,"definition":spec.data["definition"]})));
    }
    pub(in crate::app) fn process(&mut self, id: u64, terminal: u64, pid: Option<u32>) {
        if let Some(exec) = self.running.get_mut(&id) {
            exec.terminal = Some(terminal);
            if exec.opening {
                return;
            }
            self.events
                .push((None, json!({"type":"taskProcess","id":id,"pid":pid})));
        }
    }
    // The extension needs to resolve and open a custom terminal before
    // listeners in any host can observe task or process start events.
    pub(in crate::app) fn opened(&mut self, terminal: u64) {
        if let Some((&id, exec)) = self
            .running
            .iter_mut()
            .find(|(_, e)| e.opening && e.terminal == Some(terminal))
        {
            exec.opening = false;
            self.events
                .push((None, json!({"type":"taskStart","id":id,"task":exec.task})));
            self.events
                .push((None, json!({"type":"taskProcess","id":id})));
        }
    }
    pub(in crate::app) fn exit(&mut self, terminal: u64, code: Option<u32>) {
        // A pseudoterminal may emit its exit synchronously from open().
        self.opened(terminal);
        if let Some((&id, exec)) = self
            .running
            .iter_mut()
            .find(|(_, e)| e.terminal == Some(terminal))
        {
            exec.terminal = None;
            self.events
                .push((None, json!({"type":"taskExit","id":id,"code":code})));
            if id != exec.job {
                self.end(id);
            }
        }
    }
    pub(super) fn end(&mut self, id: u64) {
        if let Some(exec) = self.running.remove(&id) {
            if exec.opening {
                self.events
                    .push((None, json!({"type":"taskStart","id":id,"task":exec.task})));
                if exec.terminal.is_some() {
                    self.events
                        .push((None, json!({"type":"taskProcess","id":id})));
                }
            }
            if exec.terminal.is_some() {
                self.events.push((None, json!({"type":"taskExit","id":id})));
            }
            self.events.push((None, json!({"type":"taskEnd","id":id})));
        }
    }
    fn matches(&self, kind: &str) -> bool {
        self.requests
            .keys()
            .any(|(_, ty)| kind.is_empty() || kind == ty)
    }
    fn providers(
        &self,
        infos: &[crate::exthost::ExtensionInfo],
        filter: &str,
    ) -> BTreeSet<Provider> {
        let mut sources = BTreeSet::new();
        for ((id, _), kind) in &self.registrations {
            sources.insert((id.clone(), kind.clone()));
        }
        for info in infos.iter().filter(|e| e.executable) {
            for event in &info.activation_events {
                if let Some(kind) = event.strip_prefix("onTaskType:") {
                    sources.insert((info.id.clone(), kind.to_owned()));
                }
            }
        }
        sources.retain(|(_, ty)| filter.is_empty() || ty == filter);
        sources
    }
}

impl VSCodeClone {
    pub(super) fn collect_task_providers(&mut self, kind: &str, requester: Option<&str>) -> bool {
        if !self.workspace_trusted {
            return false;
        }
        let sources = self.tasks.api.providers(&self.extension_host.infos, kind);
        if sources.is_empty() {
            return false;
        }
        let local = Catalog::local(self);
        for (owner, ty) in sources {
            let key = (owner.clone(), ty.clone());
            if self.tasks.api.requests.contains_key(&key) {
                continue;
            }
            if !self.extension_host.is_running(&owner) {
                let Some(info) = self
                    .extension_host
                    .infos
                    .iter()
                    .find(|e| e.id == owner)
                    .cloned()
                else {
                    continue;
                };
                if !self.extension_host.start(&info) {
                    continue;
                }
            }
            let configured = local
                .tasks
                .iter()
                .filter(|task| task.index.is_some() && task.raw["type"] == ty)
                .map(|t| t.api_spec().data)
                .collect::<Vec<_>>();
            self.tasks.api.sequence += 1;
            let id = self.tasks.api.sequence;
            self.tasks.api.requests.insert(key, (id, Instant::now()));
            self.extension_host.send_to(&owner,&json!({"type":"taskCollect","kind":ty,"id":id,"configured":configured,"waitForActivation":requester!=Some(&owner)}));
        }
        self.tasks.api.matches(kind)
    }
    fn fetch_task_reply(&mut self, request: Fetch) {
        let cat = Catalog::read_app(self);
        let mut tasks = cat
            .tasks
            .iter()
            .filter(|t| request.kind.is_empty() || t.raw["type"] == request.kind)
            .filter(|t| {
                t.spec.is_some()
                    || matches!(
                        text(&t.raw["type"]),
                        "shell"
                            | "process"
                            | "npm"
                            | "typescript"
                            | "gulp"
                            | "grunt"
                            | "jake"
                            | "cargo"
                            | ""
                    )
            })
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| t.index.is_some());
        let data: Vec<_> = tasks.into_iter().map(|t| t.api_spec().data).collect();
        self.extension_host.send_to(
            &request.owner,
            &json!({"type":"taskResponse","id":request.id,"tasks":data}),
        );
    }
    fn execute_extension_task(&mut self, owner: &str, wire: &Value) -> Result<u64, String> {
        let mut catalog = Catalog::read_app(self);
        let found = wire["origin"].as_str().and_then(|key| {
            catalog.tasks.iter().position(|t| {
                t.key() == key && t.api_spec().data["definition"] == wire["definition"]
            })
        });
        let index = if let Some(index) = found
            && (wire["execution"].is_null()
                || wire["execution"]["kind"] == "custom"
                || catalog.tasks[index].api_spec().data["execution"] == wire["execution"])
        {
            index
        } else {
            let t = Task::from_api(&self.scope, owner, wire.clone(), None)?;
            catalog.tasks.push(t);
            catalog.tasks.len() - 1
        };
        self.request_from_catalog(catalog, index, None)
    }
    pub(in crate::app) fn task_event(&mut self, owner: &str, message: &Value) {
        if !self.workspace_trusted || !self.extension_host.is_running(owner) {
            return;
        }
        let kind = text(&message["kind"]);
        let id = message["id"].as_u64().unwrap_or_default();
        match text(&message["type"]) {
            "taskProvider" => {
                let key = (owner.to_owned(), id);
                if message["register"] == true {
                    self.tasks.api.registrations.insert(key, kind.to_owned());
                } else {
                    if let Some(kind) = self.tasks.api.registrations.remove(&key) {
                        let provider = (owner.to_owned(), kind);
                        if let Some((id, _)) = self.tasks.api.requests.remove(&provider) {
                            self.extension_host
                                .send_to(owner, &json!({"type":"taskCollectCancel","id":id}));
                        }
                        self.tasks.api.cache.remove(&provider);
                    }
                }
            }
            "taskCatalog" => {
                let key = (owner.to_owned(), kind.to_owned());
                if self
                    .tasks
                    .api
                    .requests
                    .get(&key)
                    .is_some_and(|&(n, _)| n == id)
                {
                    self.tasks.api.requests.remove(&key);
                    self.tasks
                        .api
                        .cache
                        .insert(key, list(&message["items"]).take(10_000).cloned().collect());
                }
            }
            "taskRequest" => match text(&message["action"]) {
                "fetch" => {
                    let request = Fetch {
                        owner: owner.into(),
                        id,
                        kind: kind.to_owned(),
                    };
                    if self.collect_task_providers(kind, Some(owner)) {
                        self.tasks.api.waiting.push(request);
                    } else {
                        self.fetch_task_reply(request);
                    }
                }
                "execute" => {
                    let mut response = json!({"type":"taskResponse","id":id});
                    match self.execute_extension_task(owner, &message["task"]) {
                        Ok(execution) => response["execution"] = execution.into(),
                        Err(error) => response["error"] = error.into(),
                    }
                    self.extension_host.send_to(owner, &response);
                }
                "terminate" => {
                    if let Some(id) = message["execution"].as_u64()
                        && let Some(exec) = self.tasks.api.running.get(&id)
                    {
                        self.cancel_task(exec.job);
                    }
                }
                _ => (),
            },
            _ => (),
        }
    }

    pub(in crate::app) fn drop_task_provider(&mut self, owner: &str) {
        let bridge = &mut self.tasks.api;
        bridge.registrations.retain(|(id, _), _| id != owner);
        bridge.requests.retain(|(id, _), _| id != owner);
        bridge.cache.retain(|(id, _), _| id != owner);
        bridge.waiting.retain(|item| item.owner != owner);
    }
    pub(in crate::app) fn poll_task_providers(&mut self, ctx: &egui::Context) {
        if !self.workspace_trusted {
            return;
        }
        let bridge = &mut self.tasks.api;
        bridge.requests.retain(|(owner, kind), (id, time)| {
            if time.elapsed() < Duration::from_secs(10) {
                return true;
            }
            self.extension_host
                .send_to(owner, &json!({"type":"taskCollectCancel","id":id}));
            self.output_log
                .push(format!("Task provider {owner} for {kind} timed out."));
            false
        });
        for req in std::mem::take(&mut self.tasks.api.waiting) {
            if self.tasks.api.matches(&req.kind) {
                self.tasks.api.waiting.push(req);
            } else {
                self.fetch_task_reply(req);
            }
        }
        if self.tasks.api.requests.is_empty() {
            if let Some(mode) = self.tasks.api.picker.take()
                && self.collecting_tasks()
            {
                let query = self.command_query.clone();
                self.dismiss_picker(ctx, false);
                self.open_task_list(mode);
                if self.task_picker_open() {
                    self.command_query = query;
                    self.picker.dirty = true;
                }
            }
            for (id, name, root) in std::mem::take(&mut self.tasks.api.launches) {
                if let Err(e) = self.run_named_task(&name, &root, Some(id)) {
                    self.notify(e);
                    self.tasks.complete(id, false);
                }
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        if !self.tasks.api.events.is_empty() {
            for (owner, message) in self.tasks.api.events.drain(..) {
                match owner {
                    Some(owner) => self.extension_host.send_to(&owner, &message),
                    None => self.extension_host.broadcast(&message),
                }
            }
            self.extension_host.task_snapshot = Value::Array(
                self.tasks
                    .api
                    .running
                    .iter()
                    .filter(|(_, exec)| !exec.opening)
                    .map(|(id, exec)| json!({"id":id,"task":exec.task}))
                    .collect(),
            );
        }
        if self.tasks.running() {
            ctx.request_repaint_after(Duration::from_millis(45));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_start_waits_for_pty_and_exit_cannot_be_lost() {
        let spec = Spec {
            owner: "main.demo".into(),
            data: json!({"execution":{"kind":"custom","key":7}}),
        };
        for synchronous in [false, true] {
            let mut bridge = Bridge::default();
            bridge.begin(41, 40, &spec);
            bridge.process(41, 98, None);
            bridge.opened(99);
            assert!(bridge.events.is_empty());
            if !synchronous {
                bridge.opened(98);
                bridge.opened(98);
            }
            bridge.exit(98, Some(7));
            bridge.exit(98, None);
            assert!(bridge.running.is_empty());
            assert_eq!(
                bridge
                    .events
                    .iter()
                    .map(|(_, m)| text(&m["type"]))
                    .collect::<Vec<_>>(),
                ["taskStart", "taskProcess", "taskExit", "taskEnd"]
            );
            assert_eq!(bridge.events[2].1["code"], 7);
            assert!(
                bridge
                    .events
                    .iter()
                    .all(|(owner, msg)| owner.is_none() && msg["id"] == 41)
            );
        }
    }
    #[test]
    fn workspace_overrides_merge_into_resolved_task_and_old_data_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let mut scope = workspace::Scope::default();
        scope.add(temp.path(), None).unwrap();
        let root = scope.main_path();
        std::fs::create_dir(root.join(".vscode")).unwrap();
        std::fs::write(root.join(".vscode/tasks.json"),r#"{"tasks":[{"label":"Run","type":"demo","target":"one","options":{"env":{"FLAG":"user"}},"presentation":{"focus":true},"execution":{"kind":"custom","key":99}}]}"#).unwrap();
        let mut catalog = Catalog::default();
        catalog.add_folder(&root, "example");
        let original = &catalog.tasks[0];
        let mut wire = original.api_spec().data;
        assert!(original.api_spec().custom().is_none());
        wire["execution"] = json!({"kind":"process","command":"demo","args":["one two"],"options":{"env":{"FLAG":"default","OTHER":"kept"}}});
        wire["configured"] = wire["origin"].clone();
        wire["presentation"] = json!({"panel":3,"reveal":2});
        let mut wrong_folder = wire.clone();
        wrong_folder["scope"] = json!(temp.path().join("unrelated"));
        assert!(Task::from_api(&scope, "main.demo", wrong_folder, None).is_err());
        let mut api = Bridge::default();
        let key = ("main.demo".to_owned(), "demo".to_owned());
        let mut stale = wire.clone();
        stale["definition"]["target"] = json!("old");
        api.cache.insert(key.clone(), vec![stale]);
        api.supplement(&scope, &mut catalog);
        assert!(catalog.tasks[0].spec.is_none());
        api.cache.insert(key, vec![wire]);
        api.supplement(&scope, &mut catalog);
        let resolved = &catalog.tasks[0];
        assert_eq!(resolved.api_spec().owner, "main.demo");
        assert_eq!(resolved.api_spec().data["source"], "Workspace");
        let call = command::build(resolved, &str::to_string, "sh")
            .unwrap()
            .unwrap();
        assert_eq!(call.command, "demo");
        assert_eq!(call.args, ["one two"]);
        assert_eq!(call.env["FLAG"].as_deref(), Some("user"));
        assert_eq!(call.env["OTHER"].as_deref(), Some("kept"));
        assert_eq!(call.presentation["panel"], "new");
        assert_eq!(call.presentation["reveal"], "silent");
        assert_eq!(call.presentation["focus"], true);
    }
}
