use super::*;
use crate::dap::DapClient;
use std::io::Write;

const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };
const OS: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "osx"
} else {
    "linux"
};

pub(super) fn platform(mut entry: Value) -> Value {
    if let Some(extra) = entry[OS].as_object().cloned()
        && let Some(map) = entry.as_object_mut()
    {
        map.extend(extra);
    }
    entry
}
pub(super) fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a.as_str().map(String::from))
        .collect()
}
fn expand(value: &mut Value, replace: &impl Fn(&str) -> String) {
    match value {
        Value::String(text) => *text = replace(text),
        Value::Object(map) => map.values_mut().for_each(|v| expand(v, replace)),
        Value::Array(list) => list.iter_mut().for_each(|v| expand(v, replace)),
        _ => {}
    }
}
fn under(root: &Path, file: &str) -> PathBuf {
    let p = Path::new(file);
    if p.is_absolute() {
        p.into()
    } else {
        root.join(p)
    }
}
fn read(raw: &str, workspace_file: bool) -> Result<Vec<Value>, String> {
    let parsed = preferences::parse_document(raw)?
        .to_serde_value()
        .ok_or("The launch configuration is empty.")?;
    let section = if workspace_file {
        &parsed["launch"]
    } else {
        &parsed
    };
    Ok(section["configurations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(Value::is_object)
        .map(platform)
        .collect())
}

#[derive(Default)]
pub(super) struct Cache {
    files: HashMap<PathBuf, (std::time::SystemTime, Result<Vec<Value>, String>)>,
    pub error: Option<String>,
}
impl Cache {
    fn load(&mut self, file: &Path, workspace_file: bool) -> Vec<Value> {
        let Ok(metadata) = fs::metadata(file) else {
            self.files.remove(file);
            return vec![];
        };
        let time = metadata
            .modified()
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if !self.files.get(file).is_some_and(|(t, _)| *t == time) {
            let result = if metadata.len() > 2 * 1024 * 1024 {
                Err("Configuration exceeds 2 MB.".into())
            } else {
                fs::read_to_string(file)
                    .map_err(|e| e.to_string())
                    .and_then(|text| read(&text, workspace_file))
            };
            self.files.insert(file.to_owned(), (time, result));
        }
        match &self.files[file].1 {
            Ok(entries) => entries.clone(),
            Err(e) => {
                self.error = Some(format!("Cannot read {}. {e}", file.display()));
                vec![]
            }
        }
    }
}

pub(super) fn configuration(
    mut raw: Value,
    root: &Path,
    substitute: &impl Fn(&str) -> String,
) -> LaunchConfiguration {
    let source = raw.clone();
    expand(&mut raw, substitute);
    let prop = |name: &str, default: &str| raw[name].as_str().unwrap_or(default).to_string();
    let cwd = under(root, &prop("cwd", "."));
    let program = prop("program", "");
    let absolute = if program.is_empty() {
        program
    } else {
        under(&cwd, &program).to_string_lossy().into_owned()
    };
    let pre_launch = raw["preLaunchTask"]
        .as_str()
        .or_else(|| raw["preLaunchTask"]["label"].as_str())
        .unwrap_or("")
        .to_string();
    LaunchConfiguration {
        source,
        name: prop("name", "Launch"),
        kind: prop("type", ""),
        request: prop("request", "launch"),
        program: absolute,
        args: strings(&raw["args"]),
        cwd: cwd.to_string_lossy().into_owned(),
        root: root.into(),
        pre_launch,
        raw,
    }
}
impl LaunchConfiguration {
    fn python(&self) -> bool {
        matches!(self.kind.as_str(), "python" | "debugpy")
            || self.kind.is_empty() && self.program.ends_with(".py")
    }
    fn node(&self) -> bool {
        matches!(self.kind.as_str(), "node" | "pwa-node" | "nodejs")
            || self.kind.is_empty() && self.program.ends_with(".js")
    }
    fn runtime(&self) -> String {
        if self.python() {
            self.raw["python"]
                .as_str()
                .or_else(|| self.raw["pythonPath"].as_str())
                .unwrap_or(PYTHON)
                .into()
        } else if self.node() {
            self.raw["runtimeExecutable"]
                .as_str()
                .unwrap_or("node")
                .into()
        } else {
            self.program.clone()
        }
    }
    fn runtime_args(&self) -> Vec<String> {
        let mut args = strings(&self.raw["runtimeArgs"]);
        if self.python() {
            args.extend(strings(&self.raw["pythonArgs"]));
            if let Some(module) = self.raw["module"].as_str() {
                args.extend(["-m".into(), module.into()]);
            } else {
                args.push(self.program.clone());
            }
        } else if self.node() && !self.program.is_empty() {
            args.push(self.program.clone());
        }
        args.extend(self.args.iter().cloned());
        args
    }
    fn adapter(&self) -> Option<(String, Vec<String>)> {
        if let Some(exe) = self.raw["debugAdapterPath"].as_str() {
            return Some((exe.into(), strings(&self.raw["debugAdapterArgs"])));
        }
        if self.python() {
            let runtime = self.raw["debugAdapterPython"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| self.runtime());
            return Some((runtime, vec!["-m".into(), "debugpy.adapter".into()]));
        }
        if self.node() {
            return Some((
                self.runtime(),
                vec![
                    "--input-type=commonjs".into(),
                    "-e".into(),
                    include_str!("node.cjs").into(),
                ],
            ));
        }
        if self.kind == "lldb" && self.request == "launch" {
            return Some(("lldb-dap".into(), vec![]));
        }
        None
    }
}

impl VSCodeClone {
    pub(super) fn debug_root(&self) -> PathBuf {
        let file = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.path.as_deref());
        file.and_then(|p| self.scope.root(p))
            .or_else(|| {
                if self.scope.is_empty() {
                    file.and_then(Path::parent)
                } else {
                    None
                }
            })
            .unwrap_or(&self.workspace)
            .to_owned()
    }
    pub(super) fn debug_substitute(&self, text: &str, root: &Path) -> String {
        let mut value = workspace_substitute(text, root).replace(
            "${workspaceFolderBasename}",
            &root.file_name().unwrap_or_default().to_string_lossy(),
        );
        for folder in &self.scope.folders {
            value = value.replace(
                &format!("${{workspaceFolder:{}}}", folder.name),
                &folder.path.to_string_lossy(),
            );
        }
        if let Some(path) = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.path.as_deref())
        {
            let relative = path.strip_prefix(root).unwrap_or(path);
            value = value
                .replace("${relativeFile}", &relative.to_string_lossy())
                .replace(
                    "${relativeFileDirname}",
                    &relative.parent().unwrap_or(Path::new("")).to_string_lossy(),
                );
        }
        self.substitute_variables(&value)
    }
    pub(super) fn launch_configurations(&mut self) -> Vec<LaunchConfiguration> {
        let mut sources = Vec::new();
        self.debugger.config.error = None;
        for folder in &self.scope.folders {
            let entries = self
                .debugger
                .config
                .load(&folder.path.join(".vscode/launch.json"), false);
            sources.extend(
                entries
                    .into_iter()
                    .map(|v| (v, folder.path.clone(), Some(folder.name.clone()))),
            );
        }
        if let Some(document) = &self.scope.document {
            let entries = self.debugger.config.load(document, true);
            let root = self.debug_root();
            sources.extend(entries.into_iter().map(|v| (v, root.clone(), None)));
        }
        let root = self.debug_root();
        for raw in self.dynamic_debug_configs() {
            if !sources
                .iter()
                .any(|(c, _, _)| c["name"] == raw["name"] && c["type"] == raw["type"])
            {
                sources.push((platform(raw.clone()), root.clone(), None));
            }
        }
        sources
            .into_iter()
            .map(|(entry, root, folder)| {
                let mut cfg = configuration(entry, &root, &|s| self.debug_substitute(s, &root));
                if self.scope.multi()
                    && let Some(name) = folder
                {
                    cfg.name = format!("{} ({name})", cfg.name);
                }
                cfg
            })
            .collect()
    }
    pub(super) fn inferred_configuration(&self) -> Option<LaunchConfiguration> {
        let root = self.debug_root();
        let file = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| t.path.as_deref());
        let ext = file
            .and_then(Path::extension)
            .and_then(|x| x.to_str())
            .unwrap_or("");
        let config = match ext {
            "py" | "pyw" => {
                json!({"name":"Python Debugger: Current File","type":"debugpy","program":"${file}"})
            }
            "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" => {
                json!({"name":"Node.js: Current File","type":"node","program":"${file}"})
            }
            _ if root.join("Cargo.toml").is_file() => {
                let text = fs::read_to_string(root.join("Cargo.toml")).ok()?;
                let name = text.lines().map(str::trim).find_map(|l| {
                    let (key, value) = l.split_once('=')?;
                    if key.trim() != "name" {
                        return None;
                    }
                    value.trim().split(['"', '\'']).nth(1).map(str::to_owned)
                })?;
                json!({"type":"gdb","name":format!("Debug {name}"),"program":format!("${{workspaceFolder}}/target/debug/{name}{}",
                    std::env::consts::EXE_SUFFIX),"preLaunchTask":"cargo: build"})
            }
            "c" | "cpp" | "cc" | "cxx" | "rs" => {
                json!({"name":"Debug Active File","type":"gdb","program":"${fileDirname}/${fileBasenameNoExtension}"})
            }
            _ => return None,
        };
        Some(configuration(config, &root, &|s| {
            self.debug_substitute(s, &root)
        }))
    }
    pub(in crate::app) fn create_or_open_launch_json(&mut self) {
        let root = self.debug_root();
        if !root.join(".vscode/launch.json").exists() && self.initial_debug_configs(None) {
            return;
        }
        self.write_launch_configurations(vec![]);
    }
    pub(super) fn write_launch_configurations(&mut self, mut entries: Vec<Value>) {
        let root = self.debug_root();
        let path = root.join(".vscode/launch.json");
        if !path.exists() {
            if self.scope.is_empty() {
                self.notify("Open a folder to create a launch configuration.");
                return;
            }
            if entries.is_empty() {
                let mut entry = if let Some(launch) = self.inferred_configuration() {
                    let mut entry = launch.raw;
                    let program = if launch.kind == "gdb" {
                        launch
                            .program
                            .strip_prefix(&root.to_string_lossy().to_string())
                            .map(|s| format!("${{workspaceFolder}}{s}"))
                            .unwrap_or(launch.program)
                    } else {
                        "${file}".to_owned()
                    };
                    entry["program"] = program.into();
                    entry
                } else {
                    json!({"type":"node","name":"Launch Program","program":"${workspaceFolder}/index.js"})
                };
                entry["cwd"] = "${workspaceFolder}".into();
                entry["request"] = "launch".into();
                entries.push(entry);
            }
            let contents = json!({"version":"0.2.0","configurations":entries});
            let result = fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| fs::File::create_new(&path))
                .and_then(|mut file| writeln!(file, "{contents:#}"));
            if let Err(error) = result {
                self.notify(format!("Could not create launch.json. {error}"));
                return;
            }
            self.refresh_files();
        }
        self.open_file(path);
    }
    fn launch_or_run(&mut self, without: bool) {
        if !self.workspace_trusted {
            self.trust_dialog_open = true;
            return;
        }
        if self.debug_active {
            self.notify("A debug session is already active.");
            return;
        }
        let configs = self.launch_configurations();
        if let Some(error) = self.debugger.config.error.clone() {
            self.debug_error(error);
            return;
        }
        let selected = configs
            .get(self.launch_configuration_selected)
            .or_else(|| configs.first())
            .cloned()
            .or_else(|| self.inferred_configuration());
        if let Some(launch) = selected {
            self.start_configuration(launch, without);
        } else {
            self.activity = Activity::Run;
            self.sidebar_visible = true;
            if !self.initial_debug_configs(Some(without)) {
                self.notify("Open a runnable file or create a launch.json configuration.");
            }
        }
    }
    pub(in crate::app) fn start_debugging(&mut self) {
        self.launch_or_run(false);
    }
    pub(in crate::app) fn run_without_debugging(&mut self) {
        self.launch_or_run(true);
    }
    pub(super) fn debug_error(&mut self, error: String) {
        self.panel_visible = true;
        self.bottom_tab = 2;
        self.panel.console.push(format!("Error: {error}"));
        self.debugger.api.failure = Some(error.clone());
        self.notify(error);
        self.stop_debugging();
    }
    pub(super) fn start_configuration(&mut self, config: LaunchConfiguration, without: bool) {
        if !self.workspace_trusted {
            self.trust_dialog_open = true;
            return;
        }
        if self.debug_active {
            return;
        }
        if self.custom_setting("debug.saveBeforeStart", true) {
            self.save_dirty(true);
            if self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .any(|t| t.editable() && t.dirty() && t.path.is_some())
            {
                self.debug_error(
                    "Some files could not be saved. Resolve the changes before running.".into(),
                );
                return;
            }
        }
        self.panel.console.clear();
        self.debugger.failed.clear();
        self.start_debug_providers(config, without);
    }
    pub(super) fn debug_prelaunch(&mut self, config: LaunchConfiguration, without: bool) {
        if !matches!(config.request.as_str(), "launch" | "attach") {
            self.debug_error(format!(
                "Invalid request '{}' in launch.json.",
                config.request
            ));
            return;
        }
        self.debugger.session = Some(config.clone());
        if !config.pre_launch.is_empty() {
            self.panel
                .console
                .push(format!("Running task {}", config.pre_launch));
            match self.start_task_by_name(&config.pre_launch, &config.root) {
                Ok(id) => {
                    self.debug_active = true;
                    self.debugger.build = Some(Build {
                        config,
                        id,
                        without,
                    });
                }
                Err(e) => self.debug_error(format!("Could not start the pre-launch task. {e}")),
            }
            return;
        }
        self.select_debug_adapter(config, without);
    }
    pub(super) fn poll_build(&mut self) {
        let Some(build) = self.debugger.build.as_ref() else {
            return;
        };
        if !self.workspace_trusted {
            self.stop_debugging();
            return;
        }
        let Some(ok) = self.tasks.result(build.id) else {
            return;
        };
        let build = self.debugger.build.take().unwrap();
        if ok {
            self.select_debug_adapter(build.config, build.without);
        } else {
            self.debug_error(format!(
                "Pre-launch task '{}' failed. See Terminal for details.",
                build.config.pre_launch
            ));
        }
    }
    pub(super) fn installed_adapter(&self, kind: &str) -> Option<(String, Vec<String>)> {
        if crate::cli::config().disable_extensions {
            return None;
        }
        for info in self.extension_host.active_packages() {
            let manifest = &info.manifest;
            for contribution in manifest["contributes"]["debuggers"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let entry = platform(contribution.clone());
                if entry["type"] != kind {
                    continue;
                }
                let Some(program) = entry["program"].as_str() else {
                    continue;
                };
                let path = under(&info.root, program);
                if !path.is_file() {
                    continue;
                }
                let mut args = strings(&entry["runtimeArgs"]);
                let mut command = path.to_string_lossy().into_owned();
                if let Some(runtime) = entry["runtime"].as_str() {
                    args.push(command);
                    command = runtime.to_string();
                }
                args.extend(strings(&entry["args"]));
                return Some((command, args));
            }
        }
        None
    }
    pub(super) fn launch_after_build(&mut self, config: LaunchConfiguration, without: bool) {
        if !self.workspace_trusted {
            self.stop_debugging();
            return;
        }
        let cwd = Path::new(&config.cwd);
        if !cwd.is_dir() {
            self.debug_error(format!("Working directory not found: {}", cwd.display()));
            return;
        }
        let provided =
            self.debugger.api.descriptor.is_some() || config.raw["debugServer"].is_number();
        if without && !provided && self.installed_adapter(&config.kind).is_none() {
            if config.request != "launch" || config.runtime().is_empty() {
                self.debug_error("A launchable program is required.".into());
                return;
            }
            self.debugger.session = None;
            self.debug_active = false;
            let call = tasks::Invocation::launch(
                &config.name,
                config.runtime(),
                config.runtime_args(),
                cwd,
                &config.raw["env"],
            );
            match self.start_program(call) {
                Ok(_) => {
                    self.debug_launch_reply(Ok(true));
                    self.finish_extension_debugging();
                }
                Err(e) => self.debug_error(e),
            }
            return;
        }
        self.clear_pause();
        self.activity = Activity::Run;
        self.sidebar_visible = true;
        self.panel_maximized = false;
        let console = config.raw["internalConsoleOptions"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                self.str_setting("debug.internalConsoleOptions", "openOnSessionStart")
            });
        if console != "neverOpen"
            && (console != "openOnFirstSessionStart" || !self.debugger.view.has_run)
        {
            self.panel_visible = true;
            self.bottom_tab = 2;
        }
        self.debugger.view.has_run = true;
        self.debug_active = true;
        let default = config
            .adapter()
            .or_else(|| self.installed_adapter(&config.kind));
        if provided || default.is_some() {
            let mut launch = config.raw.clone();
            if without {
                launch["noDebug"] = true.into();
            }
            if config.request == "launch" {
                if !config.program.is_empty() {
                    launch["program"] = config.program.clone().into();
                }
                launch["cwd"] = config.cwd.clone().into();
                if config.python() {
                    if launch["console"].is_null() {
                        launch["console"] = "internalConsole".into();
                    }
                    if launch["justMyCode"].is_null() {
                        launch["justMyCode"] = true.into();
                    }
                    if launch["redirectOutput"].is_null() && launch["console"] == "internalConsole"
                    {
                        launch["redirectOutput"] = true.into();
                    }
                }
            }
            if let Some(obj) = launch.as_object_mut() {
                for key in [
                    "preLaunchTask",
                    "postDebugTask",
                    "debugAdapterPath",
                    "debugAdapterArgs",
                    "windows",
                    "osx",
                    "linux",
                ] {
                    obj.remove(key);
                }
            }
            let result = if let Some(desc) = &self.debugger.api.descriptor {
                extension::client(desc, cwd)
            } else if let Some(port) = config.raw["debugServer"].as_u64() {
                DapClient::server("localhost", u16::try_from(port).unwrap_or(0))
                    .map_err(|e| e.to_string())
            } else if let Some((program, args)) = default {
                DapClient::spawn(&program, &args, cwd)
                    .map_err(|e| format!("Could not start {program}. {e}"))
            } else {
                Err("Invalid debug adapter descriptor.".to_owned())
            };
            match result {
                Ok(mut client) => {
                    client.capture(self.debugger.api.tracking());
                    self.debugger.protocol = Protocol::default();
                    self.debugger.protocol.launch = Some(launch);
                    client.initialize(if config.kind.is_empty() {
                        "generic"
                    } else {
                        &config.kind
                    });
                    self.dap_client = Some(client);
                }
                Err(e) => self.debug_error(e),
            }
        } else if matches!(config.kind.as_str(), "gdb" | "cppdbg" | "gdb-mi" | "")
            && config.request == "launch"
        {
            let path = PathBuf::from(&config.program);
            if !path.is_file() {
                self.debug_error(format!("Debug target not found: {}", path.display()));
                return;
            }
            let mut breakpoints = vec![];
            if !self.debugger.muted {
                for (file, lines) in &self.breakpoints {
                    for line in lines {
                        if self
                            .disabled_breakpoints
                            .get(file)
                            .is_some_and(|off| off.contains(line))
                        {
                            continue;
                        }
                        let condition = self
                            .breakpoint_conditions
                            .get(file)
                            .and_then(|map| map.get(line))
                            .cloned()
                            .unwrap_or_default();
                        breakpoints.push((file.display().to_string(), *line, condition));
                    }
                }
            }
            let functions = if self.debugger.muted {
                &[][..]
            } else {
                &self.function_breakpoints
            };
            match GdbMiClient::spawn(
                &path,
                &config.args,
                cwd,
                &breakpoints,
                functions,
                config.raw["stopAtEntry"] == true || config.raw["stopOnEntry"] == true,
            ) {
                Ok(client) => {
                    self.debug_client = Some(client);
                    self.extension_debug_started();
                }
                Err(e) => self.debug_error(e),
            }
        } else {
            self.debug_error(format!(
                "No debug adapter is available for '{}'.",
                config.kind
            ));
        }
    }
}

pub(super) struct Build {
    config: LaunchConfiguration,
    pub id: u64,
    without: bool,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_jsonc_workspace_and_platform_overrides() {
        let raw = r#"{ // workspace
           "launch": { "configurations":[{"name":"Test","type":"node","program":"old",
              "linux":{"program":"a.mjs"},"windows":{"program":"a.cjs"},"osx":{"program":"a.js"},
              "runtimeArgs":["--trace-warnings"], "args":["arg with space"], "env":{"NAME":"VALUE"},
           },] }
        }"#;
        let root = std::env::temp_dir();
        let entry = read(raw, true).unwrap().remove(0);
        let c = configuration(entry, &root, &|s| s.replace("VALUE", "hello"));
        assert_eq!(c.raw["env"]["NAME"], "hello");
        assert_eq!(
            c.runtime_args(),
            vec!["--trace-warnings", &c.program, "arg with space"]
        );
        assert!(c.program.ends_with(match OS {
            "windows" => "a.cjs",
            "osx" => "a.js",
            _ => "a.mjs",
        }));
    }
    #[test]
    fn parse_errors_are_different_from_an_empty_list() {
        assert!(read("{\"configurations\":[ {", false).is_err());
        assert!(read("{\"configurations\":[]}", false).unwrap().is_empty());
    }
}
