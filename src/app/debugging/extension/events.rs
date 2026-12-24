use super::*;

impl VSCodeClone {
    fn debug_reply(&mut self, (owner, id): Request, result: Result<Value, String>) {
        let mut message = json!({"type":"debugResult","id":id});
        match result {
            Ok(v) => message["result"] = v,
            Err(e) => message["error"] = e.into(),
        }
        self.extension_host.send_to(&owner, &message);
    }
    pub(in crate::app::debugging) fn debug_launch_reply(&mut self, reply: Result<bool, String>) {
        if let Some(request) = self.debugger.api.requester.take() {
            self.debug_reply(request, reply.map(Value::Bool));
        }
    }
    fn debug_start_requested(&mut self, msg: &Value) -> Result<LaunchConfiguration, String> {
        if self.debug_active || self.debugger.api.requester.is_some() {
            return Err("A debug session is already active.".into());
        }
        let root = if let Some(folder) = msg["folder"].as_str() {
            self.scope
                .folders
                .iter()
                .find(|f| f.path == Path::new(folder))
                .map(|f| f.path.clone())
                .ok_or("Debug folder is outside the current workspace.")?
        } else {
            self.debug_root()
        };
        let value = &msg["configuration"];
        if let Some(name) = value.as_str() {
            return self
                .launch_configurations()
                .into_iter()
                .find(|cfg| cfg.root == root && (cfg.name == name || cfg.raw["name"] == name))
                .ok_or_else(|| format!("Could not find launch configuration '{name}'."));
        }
        if !value.is_object() || text(&value["type"]).is_empty() {
            return Err("A debugger type is required.".into());
        }
        Ok(launch::configuration(
            launch::platform(value.clone()),
            &root,
            &|s| self.debug_substitute(s, &root),
        ))
    }
    fn debug_request(&mut self, owner: &str, id: u64, msg: &Value) {
        let req = (owner.to_owned(), id);
        let action = text(&msg["action"]);
        let session = msg["session"].as_str();
        if session.is_some() && self.debugger.api.session.as_deref() != session {
            self.debug_reply(req, Err("The debug session has ended.".into()));
            return;
        }
        match action {
            "start" => match self.debug_start_requested(msg) {
                Ok(config) => {
                    let without = msg["noDebug"] == true || config.raw["noDebug"] == true;
                    self.debugger.api.requester = Some(req);
                    self.start_configuration(config, without);
                }
                Err(e) => self.debug_reply(req, Err(e)),
            },
            "stop" => {
                self.stop_debugging();
                self.debug_reply(req, Ok(Value::Null));
            }
            "write" => {
                let value = text(&msg["text"]);
                if !value.is_empty() {
                    self.panel.console.append("console", value);
                }
            }
            "rename" => {
                if let Some(name) = msg["name"].as_str().filter(|s| !s.is_empty())
                    && let Some(config) = &mut self.debugger.session
                {
                    config.name = name.into();
                    if let Some(lifecycle) = &mut self.debugger.api.lifecycle {
                        lifecycle["name"] = name.into();
                    }
                    self.extension_host.broadcast(&json!({"type":"debugRename","session":self.debugger.api.session,"name":name}));
                }
            }
            "custom" => {
                let command = text(&msg["command"]);
                if let Some(client) = &mut self.dap_client
                    && self.debugger.api.started
                    && !command.is_empty()
                {
                    let args = if msg["args"].is_null() {
                        json!({})
                    } else {
                        msg["args"].clone()
                    };
                    let n = client.request(command, args);
                    self.debugger.api.requests.insert(n, (req, Instant::now()));
                } else {
                    self.debug_reply(
                        req,
                        Err("There is no active adapter for this debug session.".into()),
                    );
                }
            }
            "breakpoint" => {
                let bp = self.debugger.api.points.protocol(text(&msg["point"]));
                self.debug_reply(req, Ok(bp));
            }
            "add" | "remove" => {
                self.extension_host
                    .send_to(owner, &json!({"type":"debugPointsAck","id":id}));
                self.apply_debug_points(msg);
            }
            _ => self.debug_reply(req, Err("Unknown debug request.".into())),
        }
    }
    pub(in crate::app) fn extension_debug_event(&mut self, owner: &str, msg: &Value) {
        if !self.workspace_trusted || !self.extension_host.is_running(owner) {
            return;
        }
        let id = msg["id"].as_u64().unwrap_or_default();
        match text(&msg["type"]) {
            "debugProvider" => {
                let key = (owner.to_owned(), id);
                if msg["register"] == true {
                    self.debugger.api.registrations.insert(
                        key,
                        Provider {
                            kind: text(&msg["kind"]).into(),
                            role: text(&msg["role"]).into(),
                            trigger: msg["trigger"].as_u64().unwrap_or(1),
                        },
                    );
                } else {
                    self.debugger.api.registrations.remove(&key);
                }
                self.debugger.api.configs.invalidate();
            }
            "debugRequest" => self.debug_request(owner, id, msg),
            "debugPrepared" => self.debug_prepared(owner, id, msg),
            "debugAdapter"
                if self.debugger.api.inline.as_deref() == Some(owner)
                    && self.debugger.api.session.as_deref() == msg["session"].as_str() =>
            {
                if let Some(e) = msg["error"].as_str() {
                    self.debug_error(format!("Debug adapter error. {e}"));
                } else if let Some(client) = &mut self.dap_client
                    && msg["message"].is_object()
                {
                    client.receive(msg["message"].clone());
                }
            }
            _ => (),
        }
    }
    pub(in crate::app::debugging) fn extension_debug_started(&mut self) {
        self.flush_debug_messages();
        let api = &mut self.debugger.api;
        if api.started {
            return;
        }
        let Some(info) = &api.lifecycle else {
            return;
        };
        api.started = true;
        self.extension_host
            .broadcast(&json!({"type":"debugStart","session":info}));
        self.debug_launch_reply(Ok(true));
    }
    pub(in crate::app::debugging) fn debug_custom_reply(&mut self, n: u64, msg: &Value) -> bool {
        let Some((request, _)) = self.debugger.api.requests.remove(&n) else {
            return false;
        };
        let result = if msg["success"] == false {
            Err(msg["message"]
                .as_str()
                .unwrap_or("Debug request failed.")
                .into())
        } else {
            Ok(msg["body"].clone())
        };
        self.debug_reply(request, result);
        true
    }
    pub(in crate::app::debugging) fn debug_custom_event(&mut self, event: &str, body: &Value) {
        if self.debugger.api.started
            && !matches!(
                event,
                "" | "module"
                    | "loadedSource"
                    | "capabilities"
                    | "progressStart"
                    | "progressUpdate"
                    | "progressEnd"
                    | "invalidated"
                    | "memory"
                    | "output"
            )
        {
            self.extension_host.broadcast(&json!({"type":"debugCustom","session":self.debugger.api.session,"event":event,"body":body}));
        }
    }
    pub(in crate::app::debugging) fn flush_debug_messages(&mut self) {
        if let Some(client) = &mut self.dap_client {
            let messages = client.take_output();
            if !messages.is_empty() {
                self.send_debug_protocol("in", &messages);
            }
        }
    }
    pub(in crate::app::debugging) fn send_debug_protocol(
        &mut self,
        direction: &str,
        messages: &[Value],
    ) {
        let api = &self.debugger.api;
        if messages.is_empty() || !api.tracking() && !(direction == "in" && api.inline.is_some()) {
            return;
        }
        let mut peers = api.trackers.clone();
        if direction == "in"
            && let Some(owner) = &api.inline
        {
            peers.insert(owner.clone());
        }
        for owner in peers {
            let inline = api.inline.as_ref() == Some(&owner);
            if inline && direction == "out" {
                continue;
            }
            self.extension_host.send_to(&owner,&json!({"type":"debugProtocol","session":api.session,"direction":direction,"items":messages,"inline":inline}));
        }
    }
    pub(in crate::app::debugging) fn finish_extension_debugging(&mut self) {
        self.flush_debug_messages();
        self.cancel_debug_configs();
        let api = &mut self.debugger.api;
        if let Some((owner, id, _)) = api.preparing.take().and_then(|p| p.pending) {
            self.extension_host
                .send_to(&owner, &json!({"type":"debugCancel","id":id}));
        }
        if let Some(session) = api.session.take() {
            self.extension_host
                .broadcast(&json!({"type":"debugEnd","session":session,"error":api.failure}));
        }
        api.lifecycle = None;
        api.started = false;
        api.frame = None;
        api.resumed = None;
        api.descriptor = None;
        api.inline = None;
        api.trackers.clear();
        api.points.clear_protocol();
        let failure = api.failure.take();
        let requests = std::mem::take(&mut api.requests);
        self.debug_launch_reply(failure.map_or(Ok(false), Err));
        for (_, (request, _)) in requests {
            self.debug_reply(request, Err("The debug session has ended.".into()));
        }
        self.extension_host
            .debug_snapshot
            .retain(|msg| msg["type"] == "debugPoints");
    }
    pub(in crate::app) fn drop_debug_provider(&mut self, owner: &str) {
        let api = &mut self.debugger.api;
        api.registrations.retain(|(id, _), _| id != owner);
        api.configs.drop_owner(owner);
        api.trackers.remove(owner);
        api.requests.retain(|_, ((id, _), _)| id != owner);
        if api.requester.as_ref().is_some_and(|(id, _)| id == owner) {
            api.requester = None;
        }
        let waiting = api
            .preparing
            .as_ref()
            .and_then(|p| p.pending.as_ref())
            .is_some_and(|(id, _, _)| id == owner);
        if api.inline.as_deref() == Some(owner) || waiting {
            self.debug_error(format!("The debug provider {owner} stopped."));
        }
    }
    pub(in crate::app) fn poll_debug_extensions(&mut self, ctx: &egui::Context) {
        if !self.workspace_trusted {
            return;
        }
        self.poll_debug_configurations(ctx);
        self.flush_debug_messages();
        if !self.extension_host.running() && !self.debug_active {
            return;
        }
        if let Some((owner, _, started)) = self
            .debugger
            .api
            .preparing
            .as_ref()
            .and_then(|p| p.pending.as_ref())
            && (!self.extension_host.is_running(owner)
                || started.elapsed() > Duration::from_secs(30))
        {
            self.debug_error(format!("Debug provider {owner} did not respond."));
        }
        let api = &mut self.debugger.api;
        let mut expired = Vec::new();
        api.requests.retain(|_, (user, since)| {
            if since.elapsed() > Duration::from_secs(30) {
                expired.push(user.clone());
                false
            } else {
                true
            }
        });
        for req in expired {
            self.debug_reply(req, Err("Debug request timed out.".into()));
        }
        if !self.extension_host.running() {
            return;
        }
        self.sync_debug_points();
        let api = &mut self.debugger.api;
        let frame = if self.debug_stopped {
            self.dap_thread_id.zip(self.dap_frame_id).or_else(|| {
                self.debug_client
                    .as_ref()
                    .filter(|_| !self.debug_frames.is_empty())
                    .map(|_| (1, self.debugger.selected as u64))
            })
        } else {
            None
        };
        // Keep the active item during a short continue/step. A stop event
        // or termination can then replace it in a single change notification.
        if frame.is_none() && api.frame.is_some() {
            let resumed = api.resumed.get_or_insert_with(Instant::now);
            if resumed.elapsed() < Duration::from_millis(200) {
                return;
            }
        } else {
            api.resumed = None;
        }
        let snapshot = &mut self.extension_host.debug_snapshot;
        if api.started
            && let Some(info) = &api.lifecycle
        {
            if !snapshot
                .iter()
                .any(|m| m["type"] == "debugStart" && m["session"] == *info)
            {
                snapshot.retain(|msg| msg["type"] == "debugPoints");
                snapshot.push(json!({"type":"debugStart","session":info}));
            }
            if api.frame != frame {
                api.frame = frame;
                let msg = json!({"type":"debugFocus","session":api.session,"threadId":frame.map(|f|f.0),"frameId":frame.map(|f|f.1)});
                snapshot.retain(|m| m["type"] != "debugFocus");
                snapshot.push(msg.clone());
                self.extension_host.broadcast(&msg);
            }
        }
    }
}
