//! Requests are correlated with a particular stop, thread and frame.
//! Dropping the pending ids on resume prevents stale variables from appearing
//! if the adapter responds out of order.
use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    pub reference: u64,
    pub expression: Option<String>,
}
impl Variable {
    pub fn parse(v: &Value) -> Self {
        Self {
            name: text(&v["name"]),
            value: text(v.get("value").unwrap_or(&v["result"])),
            kind: text(&v["type"]),
            reference: v["variablesReference"].as_u64().unwrap_or_default(),
            expression: v["evaluateName"].as_str().map(str::to_owned),
        }
    }
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

#[derive(Default)]
pub(super) struct Protocol {
    pub paused: String,
    pub terminals: Vec<u64>,
    pub initialized: bool,
    pub configured: bool,
    pub capabilities: Value,
    pub launch: Option<Value>,
    pub stack: Option<u64>,
    pub columns: HashMap<usize, usize>,
    pub scopes_request: Option<u64>,
    pub scopes: Vec<Variable>,
    pub expanded: HashSet<u64>,
    pub children: HashMap<u64, Vec<Variable>>,
    pub watches: HashMap<String, Variable>,
    pub process: Option<(String, u64)>,
    pub threads: Vec<(u64, String)>,
    pub sources: Vec<PathBuf>,
    pub control: Option<u64>,
    pub pause_on_threads: bool,
    pub exceptions: Vec<(String, String, bool)>,
    pending_variables: HashMap<u64, u64>,
    pending_configuration: HashSet<u64>,
    pending_breakpoints: HashMap<u64, (PathBuf, Vec<usize>, bool)>,
    pending_set: Option<(u64, u64)>,
    sequence: HashMap<PathBuf, u64>,
}
impl Protocol {
    pub fn clear_variables(&mut self) {
        self.scopes_request = None;
        self.scopes.clear();
        self.expanded.clear();
        self.children.clear();
        self.pending_variables.clear();
        self.pending_set = None;
        self.watches.clear();
    }
    fn config_request(&mut self, seq: u64) {
        if !self.configured {
            self.pending_configuration.insert(seq);
        }
    }
}

impl VSCodeClone {
    fn breakpoint_arguments(&self, path: &Path) -> (Value, Vec<usize>) {
        let mut lines = self
            .breakpoints
            .get(path)
            .into_iter()
            .flatten()
            .copied()
            .filter(|i| {
                !self.debugger.muted
                    && !self
                        .disabled_breakpoints
                        .get(path)
                        .is_some_and(|set| set.contains(i))
            })
            .collect::<Vec<_>>();
        let temp = self
            .debugger
            .temporary
            .as_ref()
            .filter(|(p, _)| p == path)
            .map(|(_, i)| *i);
        lines.extend(temp);
        lines.sort_unstable();
        lines.dedup();
        let points = lines
            .iter()
            .map(|line| {
                let mut bp = json!({"line":line});
                if Some(*line) != temp
                    && let Some(condition) = self
                        .breakpoint_conditions
                        .get(path)
                        .and_then(|map| map.get(line))
                {
                    bp["condition"] = condition.clone().into();
                }
                if Some(*line) != temp {
                    self.add_point_options(path, *line, &mut bp);
                }
                bp
            })
            .collect::<Vec<_>>();
        (
            json!({"source":{"path":path,"name":path.file_name().and_then(|n|n.to_str())},"breakpoints":points,"sourceModified":false}),
            lines,
        )
    }
    pub(super) fn send_breakpoints(&mut self, path: &Path, resume: bool) {
        let (args, lines) = self.breakpoint_arguments(path);
        let Some(client) = &mut self.dap_client else {
            return;
        };
        let seq = client.request("setBreakpoints", args);
        let p = &mut self.debugger.protocol;
        p.sequence.insert(path.to_owned(), seq);
        p.pending_breakpoints
            .insert(seq, (path.to_owned(), lines, resume));
        p.config_request(seq);
    }
    pub(super) fn send_functions(&mut self) {
        if self.debugger.protocol.capabilities["supportsFunctionBreakpoints"] != true {
            return;
        }
        let entries = self
            .function_breakpoints
            .iter()
            .filter(|_| !self.debugger.muted)
            .filter_map(|name| self.function_point(name))
            .collect::<Vec<_>>();
        if let Some(client) = &mut self.dap_client {
            let seq = client.request("setFunctionBreakpoints", json!({"breakpoints":entries}));
            self.debugger.protocol.config_request(seq);
        }
    }
    pub(super) fn send_exceptions(&mut self) {
        let p = &mut self.debugger.protocol;
        if let Some(client) = &mut self.dap_client
            && !p.exceptions.is_empty()
        {
            let filters = p
                .exceptions
                .iter()
                .filter(|(_, _, on)| *on)
                .map(|(id, _, _)| id)
                .collect::<Vec<_>>();
            let seq = client.request("setExceptionBreakpoints", json!({"filters":filters}));
            p.config_request(seq);
        }
    }
    pub(super) fn request_sources(&mut self) {
        if let Some(client) = &mut self.dap_client
            && self.debugger.protocol.capabilities["supportsLoadedSourcesRequest"] == true
        {
            client.request("loadedSources", json!({}));
        }
    }
    fn configuration_done(&mut self) {
        let p = &mut self.debugger.protocol;
        if p.initialized
            && !p.configured
            && p.pending_configuration.is_empty()
            && let Some(client) = &mut self.dap_client
        {
            p.configured = true;
            if p.capabilities["supportsConfigurationDoneRequest"] == true {
                client.request("configurationDone", json!({}));
            }
            client.request("threads", json!({}));
        }
    }
    fn configured_breakpoints(&mut self, seq: u64, reply: &Value) {
        let p = &mut self.debugger.protocol;
        let Some((path, lines, resume)) = p.pending_breakpoints.remove(&seq) else {
            return;
        };
        if p.sequence.get(&path) != Some(&seq) {
            return;
        }
        self.debugger.failed.retain(|(file, _), _| file != &path);
        let mut failed = false;
        for (i, line) in lines.into_iter().enumerate() {
            let resolved = &reply["body"]["breakpoints"][i];
            self.verify_debug_point(&path, line, resolved);
            if reply["success"] == false || resolved["verified"] == false {
                if self.debugger.temporary.as_ref() == Some(&(path.clone(), line)) {
                    failed = true;
                }
                let reason = resolved["message"]
                    .as_str()
                    .or_else(|| reply["message"].as_str())
                    .unwrap_or("Unverified breakpoint");
                self.debugger
                    .failed
                    .insert((path.clone(), line), reason.to_owned());
            }
        }
        if resume {
            if failed || reply["success"] == false {
                self.debugger.temporary = None;
                self.send_breakpoints(&path, false);
                self.notify("No executable statement at this position.");
            } else if self.debug_stopped {
                self.debug_control("continue");
            }
        }
    }
    pub(super) fn inspect_variables(&mut self, reference: u64) {
        let p = &mut self.debugger.protocol;
        if let Some(client) = &mut self.dap_client
            && reference > 0
            && !p.pending_variables.values().any(|&r| r == reference)
        {
            let seq = client.request(
                "variables",
                json!({"variablesReference":reference,"start":0,"count":1000}),
            );
            p.pending_variables.insert(seq, reference);
        }
    }
    pub(super) fn change_variable(&mut self, parent: u64, name: &str, value: &str) {
        if let Some(client) = &mut self.dap_client
            && self.debug_stopped
            && self.debugger.protocol.capabilities["supportsSetVariable"] == true
        {
            let seq = client.request(
                "setVariable",
                json!({"variablesReference":parent,"name":name,"value":value}),
            );
            self.debugger.protocol.pending_set = Some((seq, parent));
        }
    }
    pub(super) fn select_debug_thread(&mut self, id: u64) {
        self.dap_thread_id = Some(id);
        if !self.debug_stopped {
            return;
        }
        self.invalidate_frame();
        self.debug_frames.clear();
        let Some(client) = &mut self.dap_client else {
            return;
        };
        self.debugger.protocol.stack = Some(client.request(
            "stackTrace",
            json!({"threadId":id,"startFrame":0,"levels":100}),
        ));
    }
    fn evaluate_response(&mut self, seq: u64, reply: &Value) {
        let value = Variable::parse(&reply["body"]);
        let success = reply["success"] != false;
        let result = if success {
            value.value.clone()
        } else {
            text(&reply["message"])
        };
        if let Some(expression) = self.debug_watch_requests.remove(&seq) {
            if self.watch_expressions.contains(&expression) {
                self.watch_values.insert(expression.clone(), result);
                if success {
                    self.debugger.protocol.watches.insert(expression, value);
                }
            }
        } else if let Some(expression) = self.debug_hover_requests.remove(&seq) {
            if success {
                self.debug_hover_values.insert(expression, result);
            }
        } else if self.debug_eval_requests.remove(&seq).is_some() && !result.is_empty() {
            self.panel.console.extend(result.lines().map(String::from));
        }
    }
    fn stack_response(&mut self, seq: u64, body: &Value) {
        if self.debugger.protocol.stack != Some(seq) || !self.debug_stopped {
            return;
        }
        let p = &mut self.debugger.protocol;
        p.stack = None;
        p.columns.clear();
        self.debug_frames = list(&body["stackFrames"])
            .filter_map(|f| {
                let id = f["id"].as_u64()? as usize;
                p.columns
                    .insert(id, f["column"].as_u64().unwrap_or(1) as usize);
                let file = f["source"]["path"].as_str().map(PathBuf::from);
                Some((
                    id,
                    text(&f["name"]),
                    file,
                    f["line"].as_u64().unwrap_or(1) as usize,
                ))
            })
            .collect();
        if let Some((id, ..)) = self.debug_frames.first() {
            self.select_frame(*id, true);
        }
    }
    fn adapter_reply(&mut self, reply: &Value) {
        let seq = reply["request_seq"].as_u64().unwrap_or_default();
        if self.debug_custom_reply(seq, reply) {
            return;
        }
        let cmd = reply["command"].as_str().unwrap_or("");
        let body = &reply["body"];
        let failed = reply["success"] == false;
        let error = reply["message"].as_str().unwrap_or("Request failed");
        if failed
            && matches!(
                cmd,
                "initialize" | "launch" | "attach" | "configurationDone"
            )
        {
            self.debug_error(format!("Could not start debugging. {error}"));
            return;
        }
        if failed
            && matches!(
                cmd,
                "setVariable"
                    | "setFunctionBreakpoints"
                    | "setExceptionBreakpoints"
                    | "continue"
                    | "next"
                    | "stepIn"
                    | "stepOut"
                    | "pause"
            )
        {
            self.panel.console.push(format!("{cmd}: {error}"));
            if self.debugger.protocol.control == Some(seq)
                && let Some(thread) = self.dap_thread_id
            {
                self.debug_stopped = true;
                self.select_debug_thread(thread);
            }
        }
        if self.debugger.protocol.control == Some(seq) {
            self.debugger.protocol.control = None;
        }
        match cmd {
            "initialize" => {
                let p = &mut self.debugger.protocol;
                p.capabilities = body.clone();
                p.exceptions = list(&body["exceptionBreakpointFilters"])
                    .filter_map(|f| {
                        Some((
                            f["filter"].as_str()?.to_string(),
                            text(&f["label"]),
                            f["default"] == true,
                        ))
                    })
                    .collect();
                if let Some(client) = &mut self.dap_client
                    && let Some(args) = p.launch.take()
                {
                    let attach = self
                        .debugger
                        .session
                        .as_ref()
                        .is_some_and(|l| l.request == "attach");
                    client.request(if attach { "attach" } else { "launch" }, args);
                }
            }
            "launch" | "attach" => self.extension_debug_started(),
            "setBreakpoints" => self.configured_breakpoints(seq, reply),
            "continue" | "stepIn" | "next" | "stepOut" if failed => {
                self.debugger.protocol.control = None;
            }
            "loadedSources" => {
                let mut files = list(&body["sources"])
                    .filter_map(|s| s["path"].as_str().map(PathBuf::from))
                    .collect::<Vec<_>>();
                files.sort();
                files.dedup();
                self.debugger.protocol.sources = files;
            }
            "threads" => {
                self.debugger.protocol.threads = list(&body["threads"])
                    .filter_map(|t| Some((t["id"].as_u64()?, text(&t["name"]))))
                    .collect();
                if let Some((first, _)) = self.debugger.protocol.threads.first()
                    && self.dap_thread_id.is_none()
                {
                    self.select_debug_thread(*first);
                }
                if std::mem::take(&mut self.debugger.protocol.pause_on_threads)
                    && self.dap_thread_id.is_some()
                {
                    self.debug_control("pause");
                }
            }
            "stackTrace" => self.stack_response(seq, body),
            "scopes" if self.debugger.protocol.scopes_request == Some(seq) => {
                let p = &mut self.debugger.protocol;
                p.scopes_request = None;
                p.scopes = list(&body["scopes"]).map(Variable::parse).collect();
                if let Some(v) = p
                    .scopes
                    .iter()
                    .enumerate()
                    .find(|(i, _)| body["scopes"][*i]["expensive"] != true)
                    .map(|(_, v)| v)
                {
                    let reference = v.reference;
                    p.expanded.insert(reference);
                    self.inspect_variables(reference);
                }
            }
            "variables" => {
                let p = &mut self.debugger.protocol;
                if let Some(parent) = p.pending_variables.remove(&seq) {
                    let vars = list(&body["variables"])
                        .take(5000)
                        .map(Variable::parse)
                        .collect::<Vec<_>>();
                    if p.scopes.first().is_some_and(|v| v.reference == parent) {
                        self.debug_variables = vars
                            .iter()
                            .map(|v| (v.name.clone(), v.value.clone()))
                            .collect();
                    }
                    p.children.insert(parent, vars);
                }
            }
            "setVariable" => {
                if let Some((token, parent)) = self.debugger.protocol.pending_set
                    && seq == token
                    && !failed
                {
                    self.debugger.protocol.pending_set = None;
                    self.inspect_variables(parent);
                    self.refresh_watches();
                    self.debug_hover_values.clear();
                }
            }
            "evaluate" => self.evaluate_response(seq, reply),
            _ => {}
        }
        if self.debugger.protocol.pending_configuration.remove(&seq) {
            self.configuration_done();
        }
    }
    fn adapter_event(&mut self, event: &str, body: &Value) {
        match event {
            "initialized" => {
                self.debugger.protocol.initialized = true;
                for path in self.breakpoints.keys().cloned().collect::<Vec<_>>() {
                    self.send_breakpoints(&path, false);
                }
                self.send_functions();
                self.send_exceptions();
                self.configuration_done();
            }
            "process" => {
                let name = text(&body["name"]);
                let id = body["systemProcessId"].as_u64().unwrap_or_default();
                self.debugger.protocol.process = Some((name, id));
            }
            "thread" => {
                if body["reason"] == "exited" {
                    let id = body["threadId"].as_u64();
                    if self.dap_thread_id == id {
                        self.dap_thread_id = None;
                    }
                    self.debugger
                        .protocol
                        .threads
                        .retain(|(existing, _)| Some(*existing) != id);
                } else if let Some(c) = &mut self.dap_client {
                    c.request("threads", json!({}));
                }
            }
            "stopped" => {
                self.clear_pause();
                self.debug_stopped = true;
                if self.run_section_expanded.get("Loaded Scripts") == Some(&true) {
                    self.request_sources();
                }
                self.debugger.protocol.control = None;
                self.debugger.protocol.paused = match body["reason"].as_str().unwrap_or("") {
                    "step" => "Paused On Step",
                    "entry" => "Paused On Entry",
                    "exception" => "Paused On Exception",
                    "breakpoint" | "function breakpoint" | "data breakpoint" => {
                        "Paused On Breakpoint"
                    }
                    _ => "Paused",
                }
                .into();
                if let Some((file, _)) = self.debugger.temporary.take() {
                    self.send_breakpoints(&file, false);
                }
                if let Some(id) = body["threadId"].as_u64().or(self.dap_thread_id) {
                    self.select_debug_thread(id);
                }
                if let Some(client) = &mut self.dap_client {
                    client.request("threads", json!({}));
                }
            }
            "invalidated" if self.debug_stopped => {
                if let Some(id) = self.dap_thread_id {
                    self.select_debug_thread(id);
                }
            }
            "continued" => self.clear_pause(),
            "output" if body["category"] != "telemetry" => {
                if let Some(out) = body["output"].as_str() {
                    self.panel
                        .console
                        .append(body["category"].as_str().unwrap_or("console"), out);
                }
            }
            "breakpoint" => {
                let bp = &body["breakpoint"];
                if let (Some(path), Some(line)) =
                    (bp["source"]["path"].as_str(), bp["line"].as_u64())
                {
                    let key = (PathBuf::from(path), line as usize);
                    if bp["verified"] == true {
                        self.debugger.failed.remove(&key);
                    } else {
                        self.debugger.failed.insert(key, text(&bp["message"]));
                    }
                }
            }
            "adapterClosed" => self.debug_error(text(&body["reason"])),
            "terminated" | "exited" => {
                if let Some(code) = body["exitCode"].as_i64()
                    && code != 0
                {
                    self.panel
                        .console
                        .push(format!("Process exited with code {code}."));
                }
                self.stop_debugging();
            }
            _ => self.debug_custom_event(event, body),
        }
    }
    fn debug_terminal(&mut self, request: &Value) -> Result<Value, String> {
        if !self.workspace_trusted {
            return Err("Debug terminals require workspace trust.".into());
        }
        let session = self
            .debugger
            .session
            .as_ref()
            .ok_or("The debug session ended.")?;
        let mut call = terminal_invocation(&request["arguments"], Path::new(&session.cwd))?;
        // Keep launch arguments, which may include variable substitutions,
        // out of the terminal transcript. Use the direct executable and argv.
        call.presentation =
            json!({"panel":"dedicated","echo":false,"showReuseMessage":false,"focus":true});
        let id = self.start_program(call)?;
        if let Some(pid) = self.task_process_id(id) {
            self.debugger.protocol.terminals.push(id);
            Ok(json!({"processId":pid}))
        } else {
            self.cancel_task(id);
            Err("Could not start the requested debug terminal.".into())
        }
    }
    pub(in crate::app) fn poll_dap(&mut self) {
        self.flush_debug_messages();
        let Some(client) = self.dap_client.as_mut() else {
            return;
        };
        let messages = client.poll();
        self.send_debug_protocol("out", &messages);
        for msg in messages {
            if self.dap_client.is_none() {
                break;
            }
            match msg["type"].as_str() {
                Some("response") => self.adapter_reply(&msg),
                Some("event") => {
                    self.adapter_event(msg["event"].as_str().unwrap_or(""), &msg["body"])
                }
                Some("request") if msg["command"] == "runInTerminal" => {
                    let result = self.debug_terminal(&msg);
                    if let Some(client) = &mut self.dap_client {
                        client.reverse_reply(&msg, result);
                    }
                }
                Some("request") => {
                    if let Some(client) = &mut self.dap_client {
                        client.unsupported(&msg);
                    }
                }
                _ => {}
            }
        }
        if self.dap_client.as_ref().is_some_and(|c| c.timed_out())
            && !self.debugger.protocol.initialized
        {
            self.debug_error("The debug adapter did not initialize within 30 seconds.".into());
        }
    }
}
fn terminal_invocation(args: &Value, base: &Path) -> Result<tasks::Invocation, String> {
    if args["kind"] == "external" {
        return Err("Choose the integrated terminal for this session.".into());
    }
    if args["argsCanBeInterpretedByShell"] == true {
        return Err("Shell expansion is not supported by this debug terminal.".into());
    }
    let mut parts = args["args"]
        .as_array()
        .ok_or("Missing debug terminal arguments.")?
        .iter()
        .map(|s| {
            s.as_str()
                .map(str::to_owned)
                .ok_or("Debug terminal arguments must be strings.")
        });
    let exe = parts
        .next()
        .transpose()?
        .filter(|s| !s.is_empty())
        .ok_or("A debug terminal program is required.")?;
    let rest = parts.collect::<Result<Vec<_>, _>>()?;
    let cwd = args["cwd"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map_or_else(|| base.to_owned(), |s| base.join(s));
    if !cwd.is_dir() {
        return Err(format!(
            "Debug working directory does not exist. {}",
            cwd.display()
        ));
    }
    let label = args["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Debug");
    if args["env"]
        .as_object()
        .is_some_and(|env| env.values().any(|v| !v.is_string() && !v.is_null()))
    {
        return Err("Invalid debug terminal environment.".into());
    }
    Ok(tasks::Invocation::launch(
        label,
        exe,
        rest,
        &cwd,
        &args["env"],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_arguments_are_literal_and_incomplete_commands_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let args = json!({"args":["program","one two","$HOME","a;b"],"cwd":"","env":{"FLAG":"on","DELETE":null}});
        let launch = terminal_invocation(&args, base).unwrap();
        assert_eq!(launch.command, "program");
        assert_eq!(launch.args, ["one two", "$HOME", "a;b"]);
        assert_eq!(launch.cwd, base);
        assert_eq!(launch.env["FLAG"].as_deref(), Some("on"));
        assert_eq!(launch.env["DELETE"], None);
        for invalid in [
            json!({"args":[]}),
            json!({"args":["program",false]}),
            json!({"args":["cmd"],"argsCanBeInterpretedByShell":true}),
        ] {
            assert!(terminal_invocation(&invalid, base).is_err());
        }
    }
    #[test]
    fn discarding_a_frame_cancels_all_outstanding_variables() {
        let mut p = Protocol::default();
        p.pending_variables.insert(6, 43);
        p.expanded.insert(43);
        p.scopes_request = Some(9);
        p.pending_configuration.insert(10);
        p.clear_variables();
        assert!(
            p.pending_variables.is_empty() && p.scopes_request.is_none() && p.expanded.is_empty()
        );
        assert!(p.pending_configuration.contains(&10));
    }
    #[test]
    fn nested_variable_metadata_is_not_flattened() {
        let child = Variable::parse(
            &json!({"name":"value","value":"{...}","type":"dict","variablesReference":812,"evaluateName":"row.value"}),
        );
        assert_eq!(child.reference, 812);
        assert_eq!(child.expression.as_deref(), Some("row.value"));
    }
}
