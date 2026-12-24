use super::*;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

/// Superseding a terminal drops its PTY, both queues, and its shell, including
/// when a window changes workspaces or loses its trust grant.
pub(super) struct Process {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    tx: SyncSender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    exit: Option<(u32, std::time::Instant)>,
    init: Option<tempfile::NamedTempFile>,
}

impl From<Size> for PtySize {
    fn from(size: Size) -> Self {
        Self {
            rows: size.rows,
            cols: size.cols,
            pixel_width: size.cols.saturating_mul(size.width),
            pixel_height: size.rows.saturating_mul(size.height),
        }
    }
}

fn init_script(shell: &str, enabled: bool) -> Option<tempfile::NamedTempFile> {
    if cfg!(windows) || !enabled || terminal_shell_name(shell) != "bash" {
        return None;
    }
    let mut file = tempfile::Builder::new()
        .prefix("rust-code-")
        .suffix(".bash")
        .tempfile()
        .ok()?;
    file.write_all(include_bytes!("integration.bash")).ok()?;
    file.flush().ok()?;
    Some(file)
}

#[derive(Clone, Default, Debug)]
pub(super) struct Options {
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, Option<String>>,
    pub strict_env: bool,
}

impl Process {
    pub(super) fn id(&self) -> Option<u32> {
        self.child.process_id()
    }
    pub(super) fn start(profile: &Profile, size: Size, integrate: bool) -> Result<Self, String> {
        Self::spawn(profile, size, integrate, None)
    }

    pub(super) fn task(
        profile: &Profile,
        size: Size,
        call: &tasks::Invocation,
    ) -> Result<Self, String> {
        Self::spawn(profile, size, false, Some(call))
    }

    fn spawn(
        profile: &Profile,
        size: Size,
        integrate: bool,
        task: Option<&tasks::Invocation>,
    ) -> Result<Self, String> {
        let pair = portable_pty::native_pty_system()
            .openpty(size.into())
            .map_err(|e| e.to_string())?;
        let mut command = CommandBuilder::new(task.map(|t| &t.command).unwrap_or(&profile.shell));
        if let Some(call) = task {
            command.args(&call.args);
        } else {
            command.args(&profile.options.args);
        }
        let script = init_script(
            &profile.shell,
            integrate && profile.options.args.is_empty() && !profile.options.strict_env,
        );
        if let Some(init) = &script {
            command.arg("--init-file");
            command.arg(init.path());
        }
        command.cwd(&profile.cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "rust-code");
        command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        if profile.options.strict_env {
            command.env_clear();
        }
        for (key, value) in &profile.options.env {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
        if let Some(call) = task {
            for (key, value) in &call.env {
                if let Some(value) = value {
                    command.env(key, value);
                } else {
                    command.env_remove(key);
                }
            }
        }
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|e| e.to_string())?;
        drop(pair.slave);

        // A flooding PTY must not monopolize the frame loop or consume all
        // memory. Separate bounded queues let reads progress during a paste.
        let (tx, rx) = mpsc::sync_channel(64);
        std::thread::spawn(move || {
            let mut buf = [0; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_owned()).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        let (tx, writer_rx) = mpsc::sync_channel::<Vec<u8>>(128);
        std::thread::spawn(move || {
            while let Ok(bytes) = writer_rx.recv() {
                if writer
                    .write_all(&bytes)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            master: pair.master,
            tx,
            rx,
            exit: None,
            init: script,
        })
    }

    pub(super) fn integrated(&self) -> bool {
        self.init.is_some()
    }

    pub(super) fn send(&self, bytes: Vec<u8>) -> bool {
        self.tx.try_send(bytes).is_ok()
    }

    pub(super) fn resize(&self, size: Size) {
        let _ = self.master.resize(size.into());
    }

    pub(super) fn drain(&mut self, out: &mut Vec<u8>, limit: usize) -> Option<u32> {
        let mut done = false;
        while out.len() < limit {
            match self.rx.try_recv() {
                Ok(chunk) => out.extend_from_slice(&chunk),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if self.exit.is_none()
            && let Ok(Some(status)) = self.child.try_wait()
        {
            self.exit = Some((status.exit_code(), std::time::Instant::now()));
        }
        let (code, since) = self.exit?;
        // Give the reader time to forward the final bytes before closing.
        (done || since.elapsed().as_millis() > 350).then_some(code)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.exit.is_none() && !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
