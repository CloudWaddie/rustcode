//! A DAP client owns one child process. Initialization, configuration and
//! suspended-frame state are coordinated in app/debugging/protocol.rs.
use crate::stdio::Wire;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

pub struct DapClient {
    child: Option<Child>,
    wire: Wire,
    stderr: Receiver<String>,
    sequence: u64,
    error: Option<String>,
    ended: bool,
    disconnect_sent: bool,
    started: Instant,
}

impl DapClient {
    pub fn spawn(program: &str, args: &[String], cwd: &Path) -> io::Result<Self> {
        let mut child = crate::quiet_command(program)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let wire = match Wire::attach(&mut child) {
            Ok(w) => w,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::other(e));
            }
        };
        let (send, stderr) = sync_channel(128);
        if let Some(err) = child.stderr.take() {
            std::thread::spawn(move || {
                let mut input = BufReader::new(err);
                let mut bytes = Vec::new();
                loop {
                    bytes.clear();
                    match input.by_ref().take(8192).read_until(b'\n', &mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let _ = send
                                .try_send(String::from_utf8_lossy(&bytes).trim_end().to_owned());
                        }
                    }
                }
            });
        }
        Ok(Self {
            child: Some(child),
            wire,
            stderr,
            sequence: 0,
            error: None,
            ended: false,
            disconnect_sent: false,
            started: Instant::now(),
        })
    }
    fn send(&mut self, mut message: Value) -> u64 {
        self.sequence += 1;
        message["seq"] = self.sequence.into();
        if let Err(e) = self.wire.write(message) {
            self.error = Some(e);
        }
        self.sequence
    }
    pub fn request(&mut self, command: &str, arguments: Value) -> u64 {
        self.send(json!({"type":"request","command":command,"arguments":arguments}))
    }
    pub fn unsupported(&mut self, message: &Value) {
        self.send(
            json!({"type":"response","command":message["command"],"request_seq":message["seq"],
            "success":false,"message":"This client does not support that reverse request."}),
        );
    }
    pub fn initialize(&mut self, adapter: &str) -> u64 {
        self.request("initialize",json!({
            "clientID":"rust-code","clientName":"RustCode","adapterID":adapter,
            "linesStartAt1":true,"columnsStartAt1":true,"pathFormat":"path",
            "supportsVariableType":true,"supportsVariablePaging":true,
            "supportsRunInTerminalRequest":false,"supportsProgressReporting":false,
            "supportsMemoryReferences":false,"supportsInvalidatedEvent":true,"supportsANSIStyling":false
        }))
    }
    pub fn evaluate(&mut self, expression: &str, frame: Option<u64>, context: &str) -> u64 {
        let mut args = json!({"expression":expression,"context":context});
        if let Some(id) = frame {
            args["frameId"] = id.into();
        }
        self.request("evaluate", args)
    }
    pub fn disconnect(&mut self, terminate: bool) {
        if !self.ended && !self.disconnect_sent {
            self.request("disconnect", json!({"terminateDebuggee":terminate}));
            self.disconnect_sent = true;
        }
    }
    pub fn poll(&mut self) -> Vec<Value> {
        let mut messages = Vec::new();
        for line in self.stderr.try_iter().take(128) {
            messages.push(json!({"type":"event","event":"output","body":{"category":"stderr","output":format!("{line}\n")}}));
        }
        if !self.ended {
            for _ in 0..512 {
                match self.wire.rx.try_recv() {
                    Ok(message) => messages.push(message),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.error = Some("The debug adapter closed its connection.".into());
                        break;
                    }
                }
            }
            if let Some(reason) = self.error.take() {
                self.ended = true;
                messages
                    .push(json!({"type":"event","event":"adapterClosed","body":{"reason":reason}}));
            }
        }
        messages
    }
    pub fn timed_out(&self) -> bool {
        self.started.elapsed() > Duration::from_secs(30)
    }
}
impl Drop for DapClient {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // Draining the pending disconnect on the writer and waiting on the
        // child must not block input or a subsequent restart.
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < deadline {
                if child.try_wait().is_ok_and(|s| s.is_some()) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}
#[cfg(test)]
mod tests;
