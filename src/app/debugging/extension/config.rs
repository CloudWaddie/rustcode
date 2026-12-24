//! Initial configurations are offered when creating launch.json. Dynamic
//! configurations are refreshed when the configuration selector opens.
use super::*;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Create,
    Start(bool),
    List,
}
#[derive(Default)]
pub(super) struct Configurations {
    root: PathBuf,
    purpose: Option<Purpose>,
    pending: BTreeMap<u64, (String, Instant)>,
    answers: BTreeMap<u64, (String, Vec<Value>)>,
    dynamic: Vec<Value>,
}
impl Configurations {
    pub(super) fn drop_owner(&mut self, owner: &str) {
        self.pending.retain(|_, (id, _)| id != owner);
        self.answers.retain(|_, (id, _)| id != owner);
        self.invalidate();
    }
    pub(super) fn invalidate(&mut self) {
        self.dynamic.clear();
    }
}
impl VSCodeClone {
    fn debug_config_query(&mut self, purpose: Purpose) -> bool {
        if !self.workspace_trusted || self.scope.is_empty() {
            return false;
        }
        let root = self.debug_root();
        let trigger = if purpose == Purpose::List { 2 } else { 1 };
        let mut sources: BTreeSet<_> = self
            .debugger
            .api
            .registrations
            .iter()
            .filter(|(_, p)| p.role == "config" && p.trigger == trigger && p.kind != "*")
            .map(|((owner, _), p)| (owner.clone(), p.kind.clone()))
            .collect();
        let lang = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| picker::language_id(&Self::language_for(t)));
        let mut builtins = vec![];
        for package in self.extension_host.active_packages() {
            for entry in package.manifest["contributes"]["debuggers"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let kind = text(&entry["type"]);
                if kind.is_empty() || kind == "*" {
                    continue;
                }
                let languages = launch::strings(&entry["languages"]);
                let matches =
                    languages.is_empty() || lang.as_ref().is_none_or(|s| languages.contains(s));
                if !matches && purpose != Purpose::List {
                    sources.remove(&(package.id.clone(), kind.to_string()));
                    continue;
                }
                if trigger == 1 {
                    for raw in entry["initialConfigurations"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|c| c.is_object())
                    {
                        builtins.push(raw.clone());
                    }
                }
                if self.extension_host.infos.iter().any(|info| {
                    info.id == package.id
                        && info.executable
                        && (trigger == 1
                            || info
                                .activation_events
                                .iter()
                                .any(|e| e.starts_with("onDebugDynamicConfigurations")))
                }) {
                    sources.insert((package.id.clone(), kind.to_owned()));
                }
            }
        }
        let old = &mut self.debugger.api.configs;
        if old.purpose.is_some() && old.purpose != Some(Purpose::List) {
            return true;
        }
        for (id, (owner, _)) in std::mem::take(&mut old.pending) {
            self.extension_host
                .send_to(&owner, &json!({"type":"debugCancel","id":id}));
        }
        let mut state = Configurations {
            root: root.clone(),
            purpose: Some(purpose),
            ..Default::default()
        };
        if !builtins.is_empty() {
            state.answers.insert(0, (String::new(), builtins));
        }
        for (owner, kind) in sources {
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
            let id = self.debugger.api.next();
            self.extension_host.send_to(
                &owner,
                &json!({"type":"debugPrepare","id":id,"folder":root,
                "kind":kind,"phase":"initial","trigger":trigger,"waitForActivation":true}),
            );
            state.pending.insert(id, (owner, Instant::now()));
        }
        if state.pending.is_empty() && state.answers.is_empty() {
            self.debugger.api.configs = Default::default();
            return false;
        }
        self.debugger.api.configs = state;
        true
    }
    pub(in crate::app::debugging) fn dynamic_debug_configs(&self) -> &[Value] {
        let configs = &self.debugger.api.configs;
        if configs.root == self.debug_root() {
            &configs.dynamic
        } else {
            &[]
        }
    }
    pub(in crate::app::debugging) fn query_dynamic_configs(&mut self) {
        self.debug_config_query(Purpose::List);
    }
    pub(in crate::app::debugging) fn initial_debug_configs(
        &mut self,
        without: Option<bool>,
    ) -> bool {
        self.debug_config_query(without.map_or(Purpose::Create, Purpose::Start))
    }
    pub(super) fn receive_debug_configurations(
        &mut self,
        owner: &str,
        id: u64,
        msg: &Value,
    ) -> bool {
        let state = &mut self.debugger.api.configs;
        if !state
            .pending
            .get(&id)
            .is_some_and(|(host, _)| host == owner)
        {
            return false;
        }
        state.pending.remove(&id);
        if let Some(error) = msg["error"].as_str() {
            self.output_log
                .push(format!("Debug configurations for {owner} failed. {error}"));
        }
        let entries = msg["configurations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|cfg| cfg["type"].is_string() && cfg["name"].is_string())
            .take(1024)
            .cloned()
            .collect();
        state.answers.insert(id, (owner.into(), entries));
        true
    }
    pub(super) fn cancel_debug_configs(&mut self) {
        let state = &mut self.debugger.api.configs;
        state.purpose = None;
        state.answers.clear();
        for (id, (owner, _)) in std::mem::take(&mut state.pending) {
            self.extension_host
                .send_to(&owner, &json!({"type":"debugCancel","id":id}));
        }
    }
    pub(super) fn poll_debug_configurations(&mut self, ctx: &egui::Context) {
        let state = &mut self.debugger.api.configs;
        let Some(purpose) = state.purpose else {
            return;
        };
        state.pending.retain(|id, (owner, t)| {
            if t.elapsed() < Duration::from_secs(10) {
                return true;
            }
            self.extension_host
                .send_to(owner, &json!({"type":"debugCancel","id":id}));
            self.output_log
                .push(format!("Debug configurations from {owner} timed out."));
            false
        });
        if !state.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        state.purpose = None;
        let mut names = HashSet::new();
        let entries: Vec<_> = std::mem::take(&mut state.answers)
            .into_values()
            .flat_map(|(_, list)| list)
            .filter(|cfg| {
                names.insert((text(&cfg["type"]).to_owned(), text(&cfg["name"]).to_owned()))
            })
            .collect();
        let root = state.root.clone();
        if root != self.debug_root() {
            return;
        }
        match purpose {
            Purpose::List => self.debugger.api.configs.dynamic = entries,
            Purpose::Create => self.write_launch_configurations(entries),
            Purpose::Start(without) => {
                if self.debug_active {
                    return;
                }
                if let Some(raw) = entries.first() {
                    let config =
                        launch::configuration(launch::platform(raw.clone()), &root, &|s| {
                            self.debug_substitute(s, &root)
                        });
                    self.debugger.api.configs.dynamic = entries;
                    self.start_configuration(config, without);
                } else {
                    self.notify("Open a runnable file or create a launch.json configuration.");
                }
            }
        }
    }
}
