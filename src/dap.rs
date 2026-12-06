use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};

pub struct DapClient {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    sequence: u64,
}

impl DapClient {
    pub fn spawn(program: &str, args: &[String], cwd: &Path) -> std::io::Result<Self> {
        let mut command = crate::quiet_command(program);
        command.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "missing debug adapter stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "missing debug adapter stdout"))?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut content_length = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.is_empty() { return; }
                    let line = line.trim_end_matches(['\r', '\n']);
                    if line.is_empty() { break; }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            content_length = value.trim().parse::<usize>().ok();
                        }
                    }
                }
                let Some(length) = content_length else { continue; };
                let mut bytes = vec![0; length];
                if reader.read_exact(&mut bytes).is_err() { return; }
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                    if tx.send(value).is_err() { return; }
                }
            }
        });
        Ok(Self { child, stdin, rx, sequence: 0 })
    }

    pub fn request(&mut self, command: &str, arguments: Value) -> u64 {
        self.sequence += 1;
        let sequence = self.sequence;
        let message = serde_json::json!({"seq":sequence,"type":"request","command":command,"arguments":arguments});
        let body = message.to_string();
        let _ = write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body);
        let _ = self.stdin.flush();
        sequence
    }

    pub fn initialize(&mut self) -> u64 {
        self.request("initialize", serde_json::json!({
            "clientID":"rust-code","clientName":"rust-code","adapterID":"generic",
            "linesStartAt1":true,"columnsStartAt1":true,"pathFormat":"path",
            "supportsVariableType":true,"supportsVariablePaging":true,
            "supportsRunInTerminalRequest":false,"supportsProgressReporting":true
        }))
    }

    pub fn launch(&mut self, arguments: Value) -> u64 { self.request("launch", arguments) }
    pub fn attach(&mut self, arguments: Value) -> u64 { self.request("attach", arguments) }
    pub fn configuration_done(&mut self) -> u64 { self.request("configurationDone", Value::Null) }
    pub fn continue_execution(&mut self, thread_id: u64) -> u64 { self.request("continue", serde_json::json!({"threadId":thread_id})) }
    pub fn next(&mut self, thread_id: u64) -> u64 { self.request("next", serde_json::json!({"threadId":thread_id})) }
    pub fn step_in(&mut self, thread_id: u64) -> u64 { self.request("stepIn", serde_json::json!({"threadId":thread_id})) }
    pub fn step_out(&mut self, thread_id: u64) -> u64 { self.request("stepOut", serde_json::json!({"threadId":thread_id})) }
    pub fn pause(&mut self, thread_id: u64) -> u64 { self.request("pause", serde_json::json!({"threadId":thread_id})) }
    pub fn disconnect(&mut self) -> u64 { self.request("disconnect", serde_json::json!({"terminateDebuggee":true})) }
    pub fn threads(&mut self) -> u64 { self.request("threads", Value::Null) }
    pub fn stack_trace(&mut self, thread_id: u64) -> u64 { self.request("stackTrace", serde_json::json!({"threadId":thread_id,"startFrame":0,"levels":30})) }
    pub fn scopes(&mut self, frame_id: u64) -> u64 { self.request("scopes", serde_json::json!({"frameId":frame_id})) }
    pub fn variables(&mut self, variables_reference: u64) -> u64 { self.request("variables", serde_json::json!({"variablesReference":variables_reference})) }
    pub fn evaluate(&mut self, expression: &str, frame_id: Option<u64>) -> u64 {
        self.request("evaluate", serde_json::json!({"expression":expression,"frameId":frame_id,"context":"repl"}))
    }
    pub fn set_breakpoints(&mut self, file: &Path, lines: &[usize]) -> u64 {
        self.request("setBreakpoints", serde_json::json!({
            "source":{"path":file.to_string_lossy()},
            "breakpoints":lines.iter().map(|line| serde_json::json!({"line":line})).collect::<Vec<_>>()
        }))
    }

    pub fn poll(&mut self) -> Vec<Value> {
        let mut messages = Vec::new();
        while let Ok(message) = self.rx.try_recv() { messages.push(message); }
        messages
    }

    pub fn kill(&mut self) { let _ = self.child.kill(); }
}

impl Drop for DapClient {
    fn drop(&mut self) { self.kill(); }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frames_dap_messages() {
        let body = r#"{"seq":1,"type":"event","event":"initialized"}"#;
        let raw = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
        let header_end = raw.find("\r\n\r\n").unwrap();
        let length: usize = raw[..header_end].split(':').nth(1).unwrap().trim().parse().unwrap();
        assert_eq!(&raw[header_end + 4..header_end + 4 + length], body);
    }
}
