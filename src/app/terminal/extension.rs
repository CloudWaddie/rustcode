//! The extension host only sees terminal metadata. A pseudoterminal has an
//! emulator and an input queue, never an implicit shell or a child process.
use super::*;
use serde_json::{Value, json};

pub(super) const PROCESS: u8 = 2;
pub(super) const USER: u8 = 3;
const EXTENSION: u8 = 4;

pub(super) struct Pseudoterminal {
    owner: String,
    input: Vec<u8>,
}

impl Pseudoterminal {
    pub(super) fn new(owner: String) -> Self {
        Self {
            owner,
            input: Vec::new(),
        }
    }
    pub(super) fn queue(&mut self, bytes: Vec<u8>) -> bool {
        if self.input.len().saturating_add(bytes.len()) > 4 * 1024 * 1024 {
            return false;
        }
        self.input.extend(bytes);
        true
    }
}

impl Session {
    pub(super) fn metadata(&self) -> Value {
        let mut value = json!({
            "id":self.id, "name":self.label(),
            "ready":self.pending_start.is_none(),
            "pid":self.process.as_ref().and_then(process::Process::id),
            "columns":self.size.cols, "rows":self.size.rows,
            "interacted":self.interacted
        });
        if self.virtual_pty.is_none() && self.task.is_none() {
            value["shell"] = terminal_shell_name(&self.profile.shell).into();
        }
        value
    }

    fn accepts_output(&self, extension: &str) -> bool {
        self.virtual_pty
            .as_ref()
            .is_some_and(|p| p.owner == extension)
    }
}

fn extension_text(text: &str, execute: bool) -> Vec<u8> {
    let mut text = text.replace("\r\n", "\r").replace('\n', "\r");
    if execute && !text.ends_with('\r') {
        text.push('\r');
    }
    text.into_bytes()
}

impl VSCodeClone {
    pub(in crate::app) fn sync_extension_terminals(&mut self) {
        if !self.workspace_trusted || !self.extension_host.infos.iter().any(|info| info.executable)
        {
            return;
        }
        for session in &mut self.terminals.sessions {
            if let Some(pty) = &mut session.virtual_pty
                && !pty.input.is_empty()
            {
                let text = String::from_utf8_lossy(&pty.input);
                self.extension_host.send_to(
                    &pty.owner,
                    &json!({
                        "type":"terminalInput", "id":session.id, "text":text
                    }),
                );
                pty.input.clear();
            }
        }
        self.extension_host.set_terminals(json!({
            "type":"terminalState",
            "active":self.terminals.sessions.get(self.active_terminal).map(|s| s.id),
            "sessions":self.terminals.sessions.iter().map(Session::metadata).collect::<Vec<_>>()
        }));
    }

    pub(in crate::app) fn remove_extension_terminals(&mut self, extension: &str) {
        for i in (0..self.terminals.count()).rev() {
            if self.terminals.sessions[i].accepts_output(extension) {
                self.close_terminal_at(i, None, EXTENSION);
            }
        }
    }

    fn create_extension_terminal(&mut self, extension: &str, request: &Value) {
        let default = trust::terminal_directory(&self.scope);
        let cwd = request["cwd"]
            .as_str()
            .map_or_else(|| default.clone(), |path| default.join(path));
        let args = match &request["args"] {
            Value::Array(args) => args
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            Value::String(arg) => vec![arg.clone()],
            _ => Vec::new(),
        };
        let profile = Profile {
            cwd,
            shell: request["shell"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(default_terminal_shell),
            options: process::Options {
                args,
                strict_env: request["strictEnv"] == true,
                env: serde_json::from_value(request["env"].clone()).unwrap_or_default(),
            },
        };
        let id = self.terminals.next_id();
        let parent = request["parent"]
            .as_u64()
            .and_then(|p| self.terminals.sessions.iter().position(|s| s.id == p))
            .or_else(|| (request["split"] == true).then_some(self.active_terminal));
        let (group, index) = parent
            .and_then(|i| self.terminals.sessions.get(i).map(|s| (s.group, i + 1)))
            .unwrap_or((id, self.terminals.count()));
        let size = self
            .terminals
            .sessions
            .get(self.active_terminal)
            .map(|s| s.size)
            .unwrap_or_default();
        let mut session = Session::new(id, group, profile, size, self.terminal_scrollback());
        session.renamed = request["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(message) = request["message"].as_str() {
            session.feed(message.as_bytes());
            if !message.ends_with('\n') {
                session.feed(b"\r\n");
            }
        }
        if request["virtual"] == true {
            session.virtual_pty = Some(Pseudoterminal::new(extension.into()));
        } else {
            let integrate =
                self.custom_setting("terminal.integrated.shellIntegration.enabled", true);
            match process::Process::start(&session.profile, size, integrate) {
                Ok(process) => session.process = Some(process),
                Err(error) => {
                    self.notify(format!("The terminal process failed to launch ({error})."));
                    self.extension_host.send_to(
                        extension,
                        &json!({"type":"terminalCreated","request":request["request"]}),
                    );
                    return;
                }
            }
        }
        self.extension_host.send_to(
            extension,
            &json!({
                "type":"terminalCreated", "request":request["request"], "data":session.metadata()
            }),
        );
        if self.active_terminal >= index && self.terminals.count() != 0 {
            self.active_terminal += 1;
        }
        self.terminals.sessions.insert(index, session);
        self.terminal_explicitly_closed = false;
        self.sync_extension_terminals();
    }

    pub(in crate::app) fn extension_terminal_request(
        &mut self,
        ctx: &egui::Context,
        extension: &str,
        request: &Value,
    ) {
        if !self.workspace_trusted || !self.extension_host.is_running(extension) {
            return;
        }
        let action = request["action"].as_str().unwrap_or("");
        if action == "create" {
            self.create_extension_terminal(extension, request);
            return;
        }
        let Some(id) = request["id"].as_u64() else {
            return;
        };
        let Some(i) = self.terminals.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        let session = &mut self.terminals.sessions[i];
        match action {
            "show" => {
                self.active_terminal = i;
                self.terminals.reveal = true;
                if request["preserveFocus"] == true {
                    self.panel_visible = true;
                    self.bottom_tab = 3;
                    self.dismiss_terminal_overlays();
                } else {
                    self.focus_panel(ctx, 3);
                }
            }
            "hide" if i == self.active_terminal && self.panel_visible && self.bottom_tab == 3 => {
                if self.terminal_focused {
                    self.toggle_panel(ctx);
                } else {
                    self.panel_visible = false;
                }
            }
            "text" => {
                let bytes = extension_text(
                    request["text"].as_str().unwrap_or_default(),
                    request["execute"] != false,
                );
                if !session.write(bytes) {
                    self.notify("Could not send text to the requested terminal.");
                }
            }
            "dispose" => self.close_terminal_at(i, None, EXTENSION),
            "write" if session.accepts_output(extension) => {
                if let Some(text) = request["text"].as_str() {
                    session.feed(text.as_bytes());
                    if let Some(task) = &mut session.task {
                        let waiting = !task.parser.background_ready;
                        task.parser
                            .feed(text.as_bytes(), false, &mut self.task_diagnostics);
                        if waiting && task.parser.background_ready {
                            self.tasks.background_ready(session.id);
                        }
                    }
                }
            }
            "rename" if session.accepts_output(extension) => {
                session.renamed = request["name"].as_str().map(str::to_owned);
            }
            "taskOpened" if session.task.is_some() && session.accepts_output(extension) => {
                self.tasks.api.opened(session.id);
            }
            "exit" if session.accepts_output(extension) => {
                let code = request["code"].as_u64().and_then(|n| n.try_into().ok());
                if session.task.is_some() {
                    self.finish_task_terminal(i, code.unwrap_or(0));
                } else {
                    self.close_terminal_at(i, code, PROCESS);
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_text_can_be_inserted_without_execution() {
        assert_eq!(extension_text("x\né\r\ny", false), "x\ré\ry".as_bytes());
        assert_eq!(extension_text("x\r\n", true), b"x\r");
        assert_eq!(extension_text("", true), b"\r");
        assert_eq!(extension_text("sample", true), b"sample\r");
    }

    #[test]
    fn virtual_terminal_interaction_never_starts_a_process_or_shares_input() {
        let mut s = Session::fixture();
        s.virtual_pty = Some(Pseudoterminal {
            owner: "first".into(),
            input: vec![],
        });
        assert!(!s.accepts_output("second"));
        assert!(s.accepts_output("first"));
        assert!(s.write(b"typed".to_vec()));
        assert!(s.process.is_none());
        assert_eq!(s.virtual_pty.as_ref().unwrap().input, b"typed");
        let value = s.metadata();
        assert_eq!(value["interacted"], true);
        assert!(value["pid"].is_null());
        assert!(value["shell"].is_null());
        assert!(!value.to_string().contains("typed"));
    }
}
