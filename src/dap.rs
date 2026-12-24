//! A DAP session can use a child process, local server or inline extension.
//! The workbench coordinates initialization and suspended frames.
use crate::stdio::Wire;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

pub struct DapClient {
    child: Option<Child>,
    transport: Transport,
    capture: bool,
    outbound: Vec<Value>,
    stderr: Receiver<String>,
    sequence: u64,
    error: Option<String>,
    ended: bool,
    disconnect_sent: bool,
    started: Instant,
}

enum Transport {
    Connected(Wire),
    Connecting(Receiver<io::Result<Wire>>, Vec<Value>),
    Inline(std::collections::VecDeque<Value>),
}
impl DapClient {
    fn new(transport: Transport) -> Self {
        let (_, stderr) = sync_channel(1);
        Self {
            child: None,
            transport,
            capture: false,
            outbound: Vec::new(),
            stderr,
            sequence: 0,
            error: None,
            ended: false,
            disconnect_sent: false,
            started: Instant::now(),
        }
    }
    pub fn inline() -> Self {
        Self::new(Transport::Inline(Default::default()))
    }
    pub fn capture(&mut self, capture: bool) {
        self.capture = capture;
    }
    pub fn take_output(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.outbound)
    }
    pub fn receive(&mut self, message: Value) {
        if let Transport::Inline(queue) = &mut self.transport {
            if queue.len() < 8192 {
                queue.push_back(message);
            } else {
                self.error = Some("Too many debug adapter messages.".into());
            }
        }
    }
    fn connect(open: impl FnOnce() -> io::Result<Wire> + Send + 'static) -> Self {
        let (tx, rx) = sync_channel(1);
        std::thread::spawn(move || {
            let _ = tx.send(open());
        });
        Self::new(Transport::Connecting(rx, vec![]))
    }
    pub fn server(host: &str, port: u16) -> io::Result<Self> {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
        let addr = match host {
            "" | "localhost" => IpAddr::V4(Ipv4Addr::LOCALHOST),
            _ => host
                .parse()
                .map_err(|_| io::Error::other("Expected a local debug adapter address."))?,
        };
        if !addr.is_loopback() || port == 0 {
            return Err(io::Error::other(
                "Only local debug adapter servers are supported.",
            ));
        }
        Ok(Self::connect(move || {
            let stream =
                TcpStream::connect_timeout(&SocketAddr::new(addr, port), Duration::from_secs(5))?;
            stream.set_nodelay(true)?;
            stream.set_write_timeout(Some(Duration::from_secs(10)))?;
            Ok(Wire::streams(
                stream.try_clone()?,
                stream.try_clone()?,
                move || {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                },
            ))
        }))
    }
    pub fn pipe(path: &str) -> io::Result<Self> {
        let path = std::path::PathBuf::from(path);
        #[cfg(unix)]
        if !path.is_absolute() {
            return Err(io::Error::other(
                "Expected an absolute adapter socket path.",
            ));
        }
        #[cfg(windows)]
        if !path
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with(r"\\.\pipe\")
        {
            return Err(io::Error::other("Expected a local named pipe."));
        }
        Ok(Self::connect(move || {
            #[cfg(unix)]
            {
                let stream = std::os::unix::net::UnixStream::connect(path)?;
                stream.set_write_timeout(Some(Duration::from_secs(10)))?;
                Ok(Wire::streams(
                    stream.try_clone()?,
                    stream.try_clone()?,
                    move || {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    },
                ))
            }
            #[cfg(windows)]
            {
                let file = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(path)?;
                Ok(Wire::streams(file.try_clone()?, file, || {}))
            }
            #[cfg(not(any(unix, windows)))]
            Err(io::Error::other(
                "Named pipes are unavailable on this platform.",
            ))
        }))
    }
    pub fn spawn(program: &str, args: &[String], cwd: &Path) -> io::Result<Self> {
        Self::spawn_with_env(program, args, cwd, &Value::Null)
    }
    pub fn spawn_with_env(
        program: &str,
        args: &[String],
        cwd: &Path,
        env: &Value,
    ) -> io::Result<Self> {
        let mut command = crate::quiet_command(program);
        for (key, value) in env.as_object().into_iter().flatten() {
            if let Some(value) = value.as_str() {
                command.env(key, value);
            } else if value.is_null() {
                command.env_remove(key);
            }
        }
        let mut child = command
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
        let mut client = Self::new(Transport::Connected(wire));
        client.child = Some(child);
        client.stderr = stderr;
        Ok(client)
    }
    fn send(&mut self, mut message: Value) -> u64 {
        self.sequence += 1;
        message["seq"] = self.sequence.into();
        if self.capture && !matches!(&self.transport, Transport::Inline(_)) {
            self.outbound.push(message.clone());
        }
        match &mut self.transport {
            Transport::Inline(_) => self.outbound.push(message),
            Transport::Connected(wire) => {
                if let Err(e) = wire.write(message) {
                    self.error = Some(e);
                }
            }
            Transport::Connecting(_, pending) => pending.push(message),
        }
        self.sequence
    }
    pub fn request(&mut self, command: &str, arguments: Value) -> u64 {
        self.send(json!({"type":"request","command":command,"arguments":arguments}))
    }
    pub fn reverse_reply(&mut self, request: &Value, result: Result<Value, String>) {
        let mut reply = json!({"type":"response","command":request["command"],"request_seq":request["seq"],"success":result.is_ok()});
        match result {
            Ok(body) => reply["body"] = body,
            Err(e) => reply["message"] = e.into(),
        }
        self.send(reply);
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
            "supportsRunInTerminalRequest":true,"supportsArgsCanBeInterpretedByShell":false,"supportsProgressReporting":false,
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
            if let Transport::Connecting(rx, queued) = &mut self.transport {
                match rx.try_recv() {
                    Ok(Ok(wire)) => {
                        for msg in queued.drain(..) {
                            if let Err(e) = wire.write(msg) {
                                self.error = Some(e);
                                break;
                            }
                        }
                        self.transport = Transport::Connected(wire);
                    }
                    Ok(Err(e)) => {
                        self.error = Some(format!("Could not connect to the debug adapter. {e}"))
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.error = Some("Debug connection failed.".into())
                    }
                    Err(TryRecvError::Empty) => (),
                }
            }
            for _ in 0..512 {
                let next = match &mut self.transport {
                    Transport::Connected(wire) => wire.rx.try_recv(),
                    Transport::Inline(queue) => queue.pop_front().ok_or(TryRecvError::Empty),
                    Transport::Connecting(..) => break,
                };
                match next {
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
