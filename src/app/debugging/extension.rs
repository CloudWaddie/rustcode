//! Coordinates extension debugger hooks with the same DAP client used for
//! launch.json. Each asynchronous step is bound to a host and a request id.
//! An adapter is never selected from an extension-supplied id in launch.json.
use super::*;
use crate::dap::DapClient;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};
mod config;
mod events;
mod points;
type Request = (String, u64);

struct Provider {
    kind: String,
    role: String,
    trigger: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Resolve,
    Substitute,
    Descriptor,
    Track,
}
impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Resolve => "resolve",
            Self::Substitute => "substitute",
            Self::Descriptor => "descriptor",
            Self::Track => "track",
        }
    }
}
struct Preparation {
    config: LaunchConfiguration,
    without: bool,
    phase: Phase,
    hosts: VecDeque<String>,
    pending: Option<(String, u64, Instant)>,
}

#[derive(Default)]
pub(super) struct Bridge {
    registrations: BTreeMap<(String, u64), Provider>,
    sequence: u64,
    session: Option<String>,
    lifecycle: Option<Value>,
    started: bool,
    requester: Option<Request>,
    preparing: Option<Preparation>,
    pub(super) failure: Option<String>,
    pub(super) descriptor: Option<Value>,
    inline: Option<String>,
    trackers: BTreeSet<String>,
    frame: Option<(u64, u64)>,
    resumed: Option<Instant>,
    requests: HashMap<u64, (Request, Instant)>,
    points: points::Points,
    configs: config::Configurations,
}
impl Bridge {
    pub(super) fn tracking(&self) -> bool {
        !self.trackers.is_empty()
    }
    fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
    fn hosts(&self, kind: &str, phase: Phase) -> BTreeSet<String> {
        let role = match phase {
            Phase::Resolve | Phase::Substitute => "config",
            Phase::Descriptor => "descriptor",
            Phase::Track => "tracker",
        };
        self.registrations
            .iter()
            .filter(|(_, p)| p.role == role && (p.kind == kind || p.kind == "*"))
            .map(|((owner, _), _)| owner.clone())
            .collect()
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub(super) fn client(desc: &Value, cwd: &Path) -> Result<DapClient, String> {
    match text(&desc["kind"]) {
        "inline" => Ok(DapClient::inline()),
        "executable" => {
            let cmd = text(&desc["command"]);
            if cmd.is_empty() {
                return Err("A debug adapter executable was not provided.".into());
            }
            let args = launch::strings(&desc["args"]);
            let options = &desc["options"];
            let workdir = options["cwd"].as_str().map(Path::new).unwrap_or(cwd);
            DapClient::spawn_with_env(cmd, &args, workdir, &options["env"])
                .map_err(|e| format!("Could not start {cmd}. {e}"))
        }
        "server" => {
            let port = desc["port"]
                .as_u64()
                .and_then(|n| n.try_into().ok())
                .unwrap_or(0);
            DapClient::server(text(&desc["host"]), port).map_err(|e| e.to_string())
        }
        "pipe" => DapClient::pipe(text(&desc["path"])).map_err(|e| e.to_string()),
        _ => Err("Unsupported debug adapter descriptor.".into()),
    }
}

impl VSCodeClone {
    pub(super) fn start_debug_providers(&mut self, mut config: LaunchConfiguration, without: bool) {
        self.debug_active = true;
        let api = &mut self.debugger.api;
        api.session = Some(format!("debug-{}-{}", std::process::id(), api.next()));
        api.failure = None;
        if without {
            config.source["noDebug"] = true.into();
        }
        if config.source["request"].is_null() {
            config.source["request"] = config.request.clone().into();
        }
        self.debugger.session = Some(config.clone());
        self.prepare_debug_phase(config, without, Phase::Resolve);
    }
    pub(super) fn select_debug_adapter(&mut self, config: LaunchConfiguration, without: bool) {
        if !self.workspace_trusted {
            self.stop_debugging();
            return;
        }
        let api = &mut self.debugger.api;
        api.lifecycle = Some(
            json!({"id":api.session,"kind":config.kind,"name":config.name,"folder":config.root,"configuration":config.raw}),
        );
        self.prepare_debug_phase(config, without, Phase::Descriptor);
    }
    fn prepare_debug_phase(&mut self, config: LaunchConfiguration, without: bool, phase: Phase) {
        let kind = &config.kind;
        let mut owners = self.debugger.api.hosts(kind, phase);
        if phase == Phase::Resolve {
            let activation = format!("onDebugResolve:{kind}");
            let tracker = format!("onDebugAdapterProtocolTracker:{kind}");
            let enabled = self
                .extension_host
                .infos
                .iter()
                .filter(|info| {
                    info.executable
                        && info.activation_events.iter().any(|a| {
                            matches!(
                                a.as_str(),
                                "onDebug"
                                    | "onDebugResolve"
                                    | "onDebugResolve:*"
                                    | "onDebugAdapterProtocolTracker"
                                    | "onDebugAdapterProtocolTracker:*"
                            ) || a == &activation
                                || a == &tracker
                        })
                })
                .cloned()
                .collect::<Vec<_>>();
            for info in enabled {
                if self.extension_host.start(&info) {
                    owners.insert(info.id);
                }
            }
        }
        // Explicitly configured executables and debugServer take priority.
        if phase == Phase::Descriptor
            && (config.raw["debugAdapterPath"].is_string() || config.raw["debugServer"].is_number())
        {
            owners.clear();
        }
        let prep = Preparation {
            config,
            without,
            phase,
            hosts: owners.into_iter().collect(),
            pending: None,
        };
        self.dispatch_debug_preparation(prep);
    }
    fn dispatch_debug_preparation(&mut self, mut prep: Preparation) {
        if !self.workspace_trusted {
            self.stop_debugging();
            return;
        }
        while let Some(owner) = prep.hosts.pop_front() {
            if !self.extension_host.is_running(&owner) {
                continue;
            }
            let config = &prep.config;
            let api = &mut self.debugger.api;
            let wait = api.requester.as_ref().is_none_or(|(id, _)| id != &owner);
            let id = api.next();
            let mut msg = json!({"type":"debugPrepare","id":id,"phase":prep.phase.name(),
                "folder":config.root,"kind":config.kind,"waitForActivation":wait});
            match prep.phase {
                Phase::Resolve => msg["configuration"] = config.source.clone(),
                Phase::Substitute => msg["configuration"] = config.raw.clone(),
                Phase::Descriptor | Phase::Track => {
                    msg["session"] = api.lifecycle.clone().unwrap_or_default();
                    if prep.phase == Phase::Descriptor
                        && let Some((command, args)) = self.installed_adapter(&config.kind)
                    {
                        msg["executable"] = json!({"command":command,"args":args});
                    }
                }
            }
            self.extension_host.send_to(&owner, &msg);
            prep.pending = Some((owner, id, Instant::now()));
            self.debugger.api.preparing = Some(prep);
            return;
        }
        let Preparation {
            phase,
            config,
            without,
            ..
        } = prep;
        match phase {
            Phase::Resolve => {
                let mut resolved = launch::configuration(config.source, &config.root, &|s| {
                    self.debug_substitute(s, &config.root)
                });
                if self.scope.multi() && config.name.starts_with(&resolved.name) {
                    resolved.name = config.name;
                }
                self.prepare_debug_phase(resolved, without, Phase::Substitute);
            }
            Phase::Substitute => self.debug_prelaunch(config, without),
            Phase::Descriptor => self.prepare_debug_phase(config, without, Phase::Track),
            Phase::Track => self.launch_after_build(config, without),
        }
    }
    fn debug_prepared(&mut self, owner: &str, id: u64, msg: &Value) {
        if self.receive_debug_configurations(owner, id, msg) {
            return;
        }
        let api = &mut self.debugger.api;
        let Some(mut prep) = api.preparing.take() else {
            return;
        };
        if !prep
            .pending
            .as_ref()
            .is_some_and(|(who, n, _)| owner == who && id == *n)
        {
            api.preparing = Some(prep);
            return;
        }
        prep.pending = None;
        if msg["cancelled"] == true {
            self.stop_debugging();
            return;
        }
        if let Some(error) = msg["error"].as_str() {
            self.debug_error(format!("Debug provider {owner} failed. {error}"));
            return;
        }
        match prep.phase {
            Phase::Resolve | Phase::Substitute => {
                if !msg["configuration"].is_object() {
                    self.debug_error("Invalid debug configuration.".into());
                    return;
                }
                if prep.phase == Phase::Resolve {
                    prep.config.source = msg["configuration"].clone();
                } else {
                    let mut config = launch::configuration(
                        msg["configuration"].clone(),
                        &prep.config.root,
                        &str::to_owned,
                    );
                    config.source = prep.config.source;
                    if self.scope.multi() && prep.config.name.starts_with(&config.name) {
                        config.name = prep.config.name;
                    }
                    prep.config = config;
                }
            }
            Phase::Descriptor => {
                if msg["descriptor"].is_object() {
                    let desc = &msg["descriptor"];
                    if desc["kind"] == "inline" {
                        api.inline = Some(owner.to_owned());
                    }
                    api.descriptor = Some(desc.clone());
                    prep.hosts.clear();
                }
            }
            Phase::Track => {
                if msg["tracking"] == true {
                    api.trackers.insert(owner.to_owned());
                }
            }
        }
        self.dispatch_debug_preparation(prep);
    }
}
