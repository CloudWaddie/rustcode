//! Shared Content-Length transport for language servers and debug adapters.
//! Both pipe directions use bounded queues and run off the GUI thread.
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::Child;
use std::sync::{
    Arc, OnceLock,
    mpsc::{SyncSender, TrySendError, sync_channel},
};
type Wake = Arc<OnceLock<Box<dyn Fn() + Send + Sync>>>;

const MAX_BODY: usize = 64 * 1024 * 1024;
const MAX_HEADER: u64 = 32 * 1024;

fn receive(reader: &mut impl BufRead) -> io::Result<Value> {
    let mut length = None;
    let mut remaining = MAX_HEADER;
    let mut header = String::new();
    loop {
        header.clear();
        let size = reader.by_ref().take(remaining).read_line(&mut header)?;
        if size == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        remaining -= size as u64;
        if remaining == 0 {
            return Err(io::Error::other("Protocol peer header is too large."));
        }
        let line = header.trim();
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("Content-Length")
        {
            let count = value.trim().parse::<usize>().map_err(io::Error::other)?;
            if count > MAX_BODY || length.is_some() {
                return Err(io::Error::other("Invalid protocol message length."));
            }
            length = Some(count);
        }
    }
    let count = length.ok_or_else(|| io::Error::other("Protocol peer message has no length."))?;
    let mut data = vec![0; count];
    reader.read_exact(&mut data)?;
    serde_json::from_slice(&data).map_err(io::Error::other)
}
fn send(out: &mut impl Write, msg: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(msg).map_err(io::Error::other)?;
    write!(out, "Content-Length: {}\r\n\r\n", bytes.len())?;
    out.write_all(&bytes)?;
    out.flush()
}
pub(crate) struct Wire {
    writer: SyncSender<Value>,
    pub wake: Wake,
    pub rx: std::sync::mpsc::Receiver<Value>,
}
impl Wire {
    pub fn attach(child: &mut Child) -> Result<Self, String> {
        let input = child.stdin.take().ok_or("Protocol peer has no input.")?;
        let output = child.stdout.take().ok_or("Protocol peer has no output.")?;
        Ok(Self::streams(input, output, || {}))
    }
    pub(crate) fn streams(
        mut input: impl Write + Send + 'static,
        output: impl Read + Send + 'static,
        finish: impl FnOnce() + Send + 'static,
    ) -> Self {
        let (tx, rx) = sync_channel(256);
        let wake = Wake::default();
        let on_receive = wake.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(output);
            while let Ok(msg) = receive(&mut reader) {
                if tx.send(msg).is_err() {
                    break;
                }
                if let Some(callback) = on_receive.get() {
                    callback();
                }
            }
        });
        let (writer, pending) = sync_channel(256);
        std::thread::spawn(move || {
            while let Ok(msg) = pending.recv() {
                if send(&mut input, &msg).is_err() {
                    break;
                }
            }
            // Drain queued protocol messages, including disconnect, before
            // shutting down the read side of a bidirectional socket.
            finish();
        });
        Self { writer, rx, wake }
    }
    pub fn write(&self, msg: Value) -> Result<(), String> {
        self.writer.try_send(msg).map_err(|error| match error {
            TrySendError::Full(_) => "Protocol peer is no longer reading messages.".into(),
            TrySendError::Disconnected(_) => "Protocol peer closed the connection.".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf8_length_and_consecutive_messages() {
        let value = serde_json::json!({"id":"1","result":"α😺"});
        let mut data = Vec::new();
        send(&mut data, &value).unwrap();
        let body = value.to_string();
        data.extend_from_slice(format!("content-length:{}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{body}",body.len()).as_bytes());
        let mut stream = data.as_slice();
        assert_eq!(receive(&mut stream).unwrap(), value);
        assert_eq!(receive(&mut stream).unwrap(), value);
        assert!(stream.is_empty());
    }
    #[test]
    fn malformed_lengths_stop_before_allocating_a_body() {
        for text in [
            "Content-Length: 9000000000\r\n\r\n",
            "content-length: x\r\n\r\n",
            "Content-Length: 2\nContent-Length: 2\n\n{}",
            "\r\n{}",
            "Content-Length: 7\n\n{}",
        ] {
            assert!(receive(&mut text.as_bytes()).is_err());
        }
    }
}
