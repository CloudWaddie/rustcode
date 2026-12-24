//! Route commands between isolated extension processes. A request ID belongs
//! to its originating process. Only the selected callee may complete a call.
use super::*;
use serde_json::json;
use std::time::{Duration, Instant};

struct Pending {
    caller: String,
    id: u64,
    target: String,
    started: Instant,
    activating: bool,
}
#[derive(Default)]
pub(super) struct Commands {
    registered: HashMap<String, String>,
    active: HashSet<String>,
    next: u64,
    pending: HashMap<u64, Pending>,
}
impl Commands {
    fn cycle(&self, caller: &str, target: &str) -> bool {
        let mut pending = vec![target];
        let mut seen = HashSet::new();
        while let Some(current) = pending.pop() {
            if current == caller {
                return true;
            }
            if seen.insert(current) {
                pending.extend(
                    self.pending
                        .values()
                        .filter(|p| p.activating && p.caller == current)
                        .map(|p| p.target.as_str()),
                );
            }
        }
        false
    }
}
impl ExtensionHostManager {
    pub(super) fn extension_catalog(&self) -> Value {
        let enabled: HashMap<_, _> = self
            .infos
            .iter()
            .map(|info| (&info.id, info.executable))
            .collect();
        Value::Array(
            self.catalog
                .iter()
                .filter_map(|local| {
                    let executable = enabled.get(&local.id)?;
                    Some(
                        json!({"id":local.id,"manifest":&*local.manifest,"path":local.root,
                "executable":executable,"active":self.commands.active.contains(&local.id)}),
                    )
                })
                .collect(),
        )
    }
    pub fn extension_commands(&self) -> HashSet<String> {
        self.infos
            .iter()
            .flat_map(|info| {
                info.commands.iter().map(|(command, _)| command).chain(
                    info.activation_events
                        .iter()
                        .filter(|e| e.starts_with("onCommand:")),
                )
            })
            .map(|id| id.strip_prefix("onCommand:").unwrap_or(id).to_owned())
            .chain(self.commands.registered.keys().cloned())
            .collect()
    }
    fn owner(&self, command: &str) -> Option<&ExtensionInfo> {
        if let Some(id) = self.commands.registered.get(command) {
            return self.infos.iter().find(|info| &info.id == id);
        }
        self.infos
            .iter()
            .filter(|info| info.executable)
            .find(|info| {
                info.commands.iter().any(|(id, _)| id == command)
                    || info
                        .activation_events
                        .iter()
                        .any(|e| e.strip_prefix("onCommand:") == Some(command))
            })
            .or_else(|| {
                self.infos.iter().find(|info| {
                    info.executable && info.keybindings.iter().any(|(_, id, _)| id == command)
                })
            })
    }
    pub fn execute_command(&mut self, command: &str) -> bool {
        self.execute_with_args(command, Value::Array(Vec::new()))
    }
    pub fn execute_with_args(&mut self, command: &str, args: Value) -> bool {
        let Some(info) = self.owner(command).cloned() else {
            return false;
        };
        self.start(&info)
            && self.try_command(
                &info.id,
                json!({"type":"execute","command":command,"args":args}),
            )
    }
    fn try_command(&self, id: &str, msg: Value) -> bool {
        self.hosts
            .get(id)
            .is_some_and(|host| host.input.try_send(msg.to_string()).is_ok())
    }
    pub fn forward(&mut self, caller: &str, request: &Value) -> Result<(), String> {
        let operation = request["type"].as_str().unwrap_or_default();
        let command = request["command"].as_str().unwrap_or_default();
        let id = request["id"]
            .as_u64()
            .ok_or("Missing command request ID.")?;
        let activating = operation == "activateExtension";
        let target = if operation == "executeCommand" {
            self.owner(command)
                .ok_or_else(|| format!("Command '{command}' not found"))?
        } else {
            let name = request["target"].as_str().unwrap_or_default();
            self.infos
                .iter()
                .find(|i| i.executable && i.id == name)
                .ok_or("Extension is unavailable.")?
        }
        .clone();
        if self.commands.pending.len() >= 4096 {
            return Err("Too many pending extension calls.".into());
        }
        if activating && self.commands.cycle(caller, &target.id) {
            return Err(format!("Circular activation dependency on {}", target.id));
        }
        if !self.start(&target) {
            return Err(format!("Cannot start extension {}", target.id));
        }
        self.commands.next += 1;
        let reply = self.commands.next;
        if !self.try_command(
            &target.id,
            json!({"type":"execute","operation":operation,
            "reply":reply,"command":command,"method":request["method"],"args":request["args"]}),
        ) {
            return Err("Extension host is busy".into());
        }
        self.commands.pending.insert(
            reply,
            Pending {
                caller: caller.into(),
                id,
                target: target.id,
                started: Instant::now(),
                activating,
            },
        );
        Ok(())
    }
    pub fn command_response(
        &mut self,
        caller: &str,
        id: u64,
        result: Result<Option<Value>, String>,
    ) {
        let mut message = json!({"type":"commandResponse","id":id});
        match result {
            Err(error) => message["error"] = Value::String(error),
            Ok(Some(value)) => message["value"] = value,
            Ok(None) => {}
        }
        self.send_to(caller, &message);
    }
    pub(super) fn command_event(&mut self, event: &HostEvent) -> bool {
        let source = &event.extension;
        let msg = &event.value;
        let command = msg["command"].as_str().unwrap_or_default();
        match msg["type"].as_str().unwrap_or_default() {
            "activated" => {
                self.commands.active.insert(source.clone());
                self.broadcast(
                    &json!({"type":"extensionActivity","extension":source,"active":true}),
                );
            }
            "registeredCommand" if !command.is_empty() => {
                self.commands
                    .registered
                    .entry(command.to_owned())
                    .or_insert_with(|| source.clone());
            }
            "unregisteredCommand" => {
                if self.commands.registered.get(command) == Some(source) {
                    self.commands.registered.remove(command);
                }
            }
            "activateExtension" | "invokeApi" => {
                if let Err(e) = self.forward(source, msg) {
                    self.command_response(source, msg["id"].as_u64().unwrap_or_default(), Err(e));
                }
            }
            "invocationResult" => {
                if let Some(reply) = msg["reply"].as_u64()
                    && self
                        .commands
                        .pending
                        .get(&reply)
                        .is_some_and(|p| &p.target == source)
                    && let Some(p) = self.commands.pending.remove(&reply)
                {
                    let result = if let Some(error) = msg["error"].as_str() {
                        Err(error.to_owned())
                    } else {
                        Ok(msg.get("value").cloned())
                    };
                    self.command_response(&p.caller, p.id, result);
                }
            }
            _ => return false,
        }
        true
    }
    pub(super) fn release_commands(&mut self, extension: &str) {
        self.commands.registered.retain(|_, id| id != extension);
        self.commands.active.remove(extension);
        self.broadcast(&json!({"type":"extensionActivity","extension":extension,"active":false}));
        self.commands.pending.retain(|_, p| p.caller != extension);
        self.reject_calls(|p| p.target == extension, "Extension host stopped.");
    }
    pub(super) fn expire_commands(&mut self) {
        self.reject_calls(
            |p| p.started.elapsed() > Duration::from_secs(300),
            "Extension request timed out.",
        );
    }
    fn reject_calls(&mut self, filter: impl Fn(&Pending) -> bool, reason: &str) {
        let pending = self
            .commands
            .pending
            .extract_if(|_, item| filter(item))
            .map(|(_, p)| p)
            .collect::<Vec<_>>();
        for p in pending {
            self.command_response(&p.caller, p.id, Err(reason.into()));
        }
    }
}
