mod activation;
mod commands;
mod diagnostics;
mod model;
use crate::extensions::{Local, scan};
pub(crate) use model::Model;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

const HOST_PREFIX: &str = "__RUST_CODE_EXTENSION_HOST__";

const HOST_SCRIPT: &str = concat!(
    include_str!("exthost/types.cjs"),
    "\n",
    include_str!("exthost/api.cjs"),
    "\n",
    include_str!("exthost/documents.cjs"),
    "\n",
    include_str!("exthost/decorations.cjs"),
    "\n",
    include_str!("exthost/diagnostics.cjs"),
    "\n",
    include_str!("exthost/configuration.cjs"),
    "\n",
    include_str!("exthost/glob.cjs"),
    "\n",
    include_str!("exthost/workspace.cjs"),
    "\n",
    include_str!("exthost/commands.cjs"),
    "\n",
    include_str!("exthost/providers.cjs"),
    "\n",
    include_str!("exthost/signature.cjs"),
    "\n",
    include_str!("exthost/actions.cjs"),
    "\n",
    include_str!("exthost/notifications.cjs"),
    "\n",
    include_str!("exthost/quick.cjs"),
    "\n",
    include_str!("exthost/terminal.cjs"),
    "\n",
    include_str!("exthost/tasks.cjs"),
    "\n",
    include_str!("exthost/debug.cjs"),
    "\n",
    include_str!("exthost/testing.cjs"),
    "\n",
    include_str!("exthost/session.cjs")
);

#[derive(Clone, Debug)]
pub struct ExtensionInfo {
    pub id: String,
    pub root: PathBuf,
    pub commands: Vec<(String, String)>,
    pub keybindings: Vec<(String, String, String)>,
    pub activation_events: Vec<String>,
    pub executable: bool,
    pub tree_views: Vec<(String, String, String)>,
}

pub struct HostEvent {
    generation: u64,
    pub extension: String,
    pub value: Value,
}

struct HostProcess {
    generation: u64,
    child: Child,
    input: std::sync::mpsc::SyncSender<String>,
    _script: tempfile::NamedTempFile,
}

pub struct ExtensionHostManager {
    root: PathBuf,
    pub model: model::Model,
    pub diagnostics: diagnostics::Diagnostics,
    generation: u64,
    pub infos: Vec<ExtensionInfo>,
    pub catalog: Vec<Local>,
    disabled: HashSet<String>,
    pub revision: u64,
    hosts: HashMap<String, HostProcess>,
    workspace: Option<PathBuf>,
    scan: Option<activation::Scan>,
    commands: commands::Commands,
    profile: Option<PathBuf>,
    terminals: Value,
    pub task_snapshot: Value,
    pub debug_snapshot: Vec<Value>,
    configuration: Value,
    folders: Value,
    tx: Sender<HostEvent>,
    rx: Receiver<HostEvent>,
}

impl ExtensionHostManager {
    pub fn new(root: PathBuf) -> Self {
        let (tx, rx) = channel();
        let mut manager = Self {
            root,
            model: Default::default(),
            diagnostics: Default::default(),
            generation: 0,
            terminals: Value::Null,
            task_snapshot: Value::Null,
            debug_snapshot: Vec::new(),
            configuration: Value::Null,
            folders: Value::Null,
            catalog: Vec::new(),
            disabled: HashSet::new(),
            infos: Vec::new(),
            revision: 0,
            hosts: HashMap::new(),
            workspace: None,
            scan: None,
            commands: Default::default(),
            profile: crate::app::config_dir(),
            tx,
            rx,
        };
        manager.refresh();
        manager
    }

    pub fn running(&self) -> bool {
        !self.hosts.is_empty()
    }

    pub fn set_workspace(&mut self, workspace: PathBuf) {
        self.workspace = Some(workspace);
        self.scan_workspace();
    }

    pub fn settings(&mut self, configuration: Value, folders: Value) {
        if self.folders != folders
            || self.configuration["workspaceFile"] != configuration["workspaceFile"]
        {
            self.folders = folders;
            self.broadcast(&serde_json::json!({"type":"workspaceFolders","folders":self.folders,"workspaceFile":configuration["workspaceFile"]}));
            self.scan_workspace();
        }
        if configuration != self.configuration {
            self.configuration = configuration;
            self.broadcast(
                &serde_json::json!({"type":"configuration","configuration":self.configuration}),
            );
        }
    }
    pub fn refresh(&mut self) {
        self.catalog = scan(&self.root);
        self.rebuild();
    }
    pub fn configure(&mut self, disabled: HashSet<String>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            self.rebuild();
        }
    }
    pub fn active_packages(&self) -> impl Iterator<Item = &Local> {
        self.catalog
            .iter()
            .filter(|local| self.infos.iter().any(|info| info.id == local.id))
    }
    fn rebuild(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.infos = if crate::cli::config().disable_extensions {
            vec![]
        } else {
            self.catalog
                .iter()
                .filter(|local| {
                    !self.disabled.contains(&local.id)
                        && !crate::cli::config().disabled.contains(&local.id)
                })
                .map(info)
                .collect()
        };
        let stale: Vec<_> = self
            .hosts
            .keys()
            .filter(|id| {
                !self
                    .infos
                    .iter()
                    .any(|entry| &entry.id == *id && entry.executable)
            })
            .cloned()
            .collect();
        for id in stale {
            self.stop(&id)
        }
        if self.running() {
            self.broadcast(&serde_json::json!({"type":"extensionCatalog","extensions":self.extension_catalog()}));
        }
    }
    pub fn is_running(&self, id: &str) -> bool {
        self.hosts.contains_key(id)
    }

    pub fn start(&mut self, info: &ExtensionInfo) -> bool {
        // The workbench only sets the workspace after the user trusts it.
        if self.workspace.is_none()
            || !info.executable
            || !self
                .infos
                .iter()
                .any(|entry| entry.id == info.id && entry.root == info.root)
        {
            return false;
        }
        if self.hosts.contains_key(&info.id) {
            return true;
        }
        // A private, per-process bootstrap also works for read-only shared
        // extension directories and simultaneous windows on Windows.
        let Ok(mut script) = tempfile::Builder::new()
            .prefix("rust-code-host-")
            .suffix(".cjs")
            .tempfile()
        else {
            return false;
        };
        if script.write_all(HOST_SCRIPT.as_bytes()).is_err() {
            return false;
        }
        let extension_dir = info.root.clone();
        let Some(settings) = self.profile.as_ref().map(|dir| dir.join("settings.json")) else {
            return false;
        };
        let mut command = crate::quiet_command("node");
        command
            .arg(script.path())
            .arg(&extension_dir)
            .arg(
                self.workspace
                    .as_deref()
                    .unwrap_or_else(|| extension_dir.as_path()),
            )
            .arg(&settings)
            .current_dir(&extension_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => return false,
        };
        let Some(mut stdin) = child.stdin.take() else {
            return false;
        };
        // Never block a render frame on a stalled extension process.
        let (input, queue) = std::sync::mpsc::sync_channel::<String>(128);
        std::thread::spawn(move || {
            for line in queue {
                if writeln!(stdin, "{line}").is_err() {
                    break;
                }
            }
        });
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let _=input.try_send(serde_json::json!({
            "type":"initialize","id":info.id,"languages":crate::textmate::LANGUAGES.iter().map(|(_,id)|*id).collect::<Vec<_>>(),"terminals":self.terminals,"tasks":self.task_snapshot,"debug":self.debug_snapshot,"extensions":self.extension_catalog(),"configuration":self.configuration,"folders":self.folders,"model":self.model.snapshot(),"diagnostics":self.diagnostics.snapshot(&info.id)
        }).to_string());
        if let Some(stderr) = child.stderr.take() {
            let tx = self.tx.clone();
            let id = info.id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        let _ = tx.send(HostEvent {
                            generation,
                            extension: id.clone(),
                            value: serde_json::json!({ "type": "output", "name": "Extension Host", "message": line }),
                        });
                    }
                }
            });
        }
        if let Some(stdout) = child.stdout.take() {
            let tx = self.tx.clone();
            let id = info.id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let Some(payload) = line.strip_prefix(HOST_PREFIX) else {
                        continue;
                    };
                    if let Ok(value) = serde_json::from_str::<Value>(payload) {
                        let _ = tx.send(HostEvent {
                            generation,
                            extension: id.clone(),
                            value,
                        });
                    }
                }
            });
        }
        self.hosts.insert(
            info.id.clone(),
            HostProcess {
                generation,
                child,
                input,
                _script: script,
            },
        );
        true
    }

    pub fn stop(&mut self, id: &str) {
        if let Some(mut host) = self.hosts.remove(id) {
            self.release_commands(id);
            let _ = host
                .input
                .try_send(serde_json::json!({"type":"shutdown"}).to_string());
            std::thread::spawn(move || {
                let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
                while std::time::Instant::now() < until {
                    if host.child.try_wait().ok().flatten().is_some() {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let _ = host.child.kill();
                let _ = host.child.wait();
            });
        }
    }
    pub fn send_to(&mut self, id: &str, value: &Value) {
        if let Some(host) = self.hosts.get(id) {
            let _ = host.input.try_send(value.to_string());
        }
    }
    pub fn set_terminals(&mut self, snapshot: Value) {
        if self.terminals != snapshot {
            self.broadcast(&snapshot);
            self.terminals = snapshot;
        }
    }

    pub fn broadcast(&mut self, value: &Value) {
        if self.hosts.is_empty() {
            return;
        }
        let line = value.to_string();
        for host in self.hosts.values() {
            let _ = host.input.try_send(line.clone());
        }
    }
    pub fn poll(&mut self) -> Vec<HostEvent> {
        self.activate_discovered();
        self.expire_commands();
        let mut events = Vec::new();
        for _ in 0..512 {
            let Ok(event) = self.rx.try_recv() else {
                break;
            };
            if self
                .hosts
                .get(&event.extension)
                .is_some_and(|host| host.generation == event.generation)
                && !self.command_event(&event)
            {
                events.push(event);
            }
            if events.len() >= 256 {
                break;
            }
        }
        let dead: Vec<String> = self
            .hosts
            .iter_mut()
            .filter_map(|(id, host)| match host.child.try_wait() {
                Ok(Some(_)) => Some(id.clone()),
                _ => None,
            })
            .collect();
        for id in dead {
            let Some(host) = self.hosts.remove(&id) else {
                continue;
            };
            self.release_commands(&id);
            events.push(HostEvent {
                generation: host.generation,
                extension: id,
                value: serde_json::json!({"type":"hostExited"}),
            });
        }
        events
    }

    pub fn shutdown(&mut self) {
        self.scan = None;
        self.commands = Default::default();
        self.workspace = None;
        self.model = Default::default();
        self.terminals = Value::Null;
        self.task_snapshot = Value::Null;
        self.debug_snapshot.clear();
        self.diagnostics = Default::default();
        for host in self.hosts.values_mut() {
            let _ = host.child.kill();
            let _ = host.child.wait();
        }
        self.hosts.clear();
        (self.tx, self.rx) = channel();
    }
}

impl Drop for ExtensionHostManager {
    fn drop(&mut self) {
        // Normal window closure gives all extensions one shared grace period
        // to deactivate. Losing trust uses shutdown() directly and never waits
        // for extension cleanup code to run.
        self.broadcast(&serde_json::json!({"type":"shutdown"}));
        let until = std::time::Instant::now() + std::time::Duration::from_millis(1100);
        while self.running() && std::time::Instant::now() < until {
            self.hosts
                .retain(|_, host| host.child.try_wait().ok().flatten().is_none());
            if self.running() {
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
        }
        self.shutdown();
    }
}

#[cfg(test)]
pub fn scan_extensions(root: &std::path::Path) -> Vec<ExtensionInfo> {
    scan(root).iter().map(info).collect()
}
fn info(local: &Local) -> ExtensionInfo {
    let json = &*local.manifest;
    let executable = json
        .get("main")
        .and_then(Value::as_str)
        .is_some_and(|main| {
            let main = main.replace('\\', "/");
            [
                main.clone(),
                format!("{main}.js"),
                format!("{main}.cjs"),
                format!("{main}.json"),
                format!("{main}/index.js"),
            ]
            .iter()
            .any(|path| crate::extensions::resource(&local.root, path).is_some())
        });
    let commands = json
        .get("contributes")
        .and_then(|value| value.get("commands"))
        .and_then(Value::as_array)
        .map(|commands| {
            commands
                .iter()
                .filter_map(|command| {
                    let id = command.get("command").and_then(Value::as_str)?;
                    let title = command.get("title").and_then(Value::as_str).unwrap_or(id);
                    let category = command
                        .get("category")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let label = if category.is_empty() || title.starts_with(category) {
                        title.to_string()
                    } else {
                        format!("{category}: {title}")
                    };
                    Some((id.to_string(), label))
                })
                .collect()
        })
        .unwrap_or_default();
    let keybindings = json
        .get("contributes")
        .and_then(|value| value.get("keybindings"))
        .and_then(Value::as_array)
        .map(|bindings| {
            bindings
                .iter()
                .filter_map(|binding| {
                    let command = binding.get("command").and_then(Value::as_str)?.to_string();
                    let key = binding.get("key").and_then(Value::as_str)?.to_string();
                    let when = binding
                        .get("when")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    Some((key, command, when))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut activation_events: Vec<String> = json
        .get("activationEvents")
        .and_then(Value::as_array)
        .map(|events| {
            events
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // Language contributions imply onLanguage since VS Code 1.74.
    // Registered commands and views already activate on first use.
    for item in json["contributes"]["languages"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(id) = item["id"].as_str() {
            let event = format!("onLanguage:{id}");
            if !activation_events.contains(&event) {
                activation_events.push(event);
            }
        }
    }
    for item in json["contributes"]["debuggers"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(kind) = item["type"].as_str().filter(|s| !s.is_empty()) {
            let event = format!("onDebugResolve:{kind}");
            if !activation_events.contains(&event) {
                activation_events.push(event);
            }
        }
    }
    for item in json["contributes"]["taskDefinitions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(id) = item["type"].as_str() {
            let event = format!("onTaskType:{id}");
            if !activation_events.contains(&event) {
                activation_events.push(event);
            }
        }
    }
    let tree_views = json
        .get("contributes")
        .and_then(|value| value.get("views"))
        .and_then(Value::as_object)
        .map(|containers| {
            containers
                .iter()
                .flat_map(|(container, views)| {
                    views
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|view| {
                            let id = view.get("id").and_then(Value::as_str)?.to_string();
                            let name = view
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or(&id)
                                .to_string();
                            Some((id, name, container.clone()))
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .unwrap_or_default();
    ExtensionInfo {
        id: local.id.clone(),
        root: local.root.clone(),
        executable,
        commands,
        keybindings,
        activation_events,
        tree_views,
    }
}
#[cfg(test)]
mod tests;
