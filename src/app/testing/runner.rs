//! Test commands are run with literal arguments. Separate process groups
//! let cancellation stop the test program as well as the compiler/runner.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

mod parse;
use parse::Parser;

pub(super) struct Worker {
    pub rx: mpsc::Receiver<Update>,
    stop: Arc<AtomicBool>,
    task: Option<std::thread::JoinHandle<()>>,
}
impl Worker {
    pub fn start(source: Source, cases: Vec<Item>, all: bool, python: String) -> Self {
        let (tx, rx) = mpsc::sync_channel(256);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let task = std::thread::spawn(move || {
            let Source::Native(root, runner) = source else {
                return;
            };
            let mut batch = Batch {
                root,
                runner,
                tx,
                stop: flag,
                python,
            };
            batch.run(&cases, all);
            let _ = batch.tx.send(Update::End);
        });
        Self {
            rx,
            stop,
            task: Some(task),
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.rx = mpsc::channel().1;
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

struct Batch {
    root: PathBuf,
    runner: Runner,
    tx: mpsc::SyncSender<Update>,
    stop: Arc<AtomicBool>,
    python: String,
}

fn python(dir: &Path, configured: &str) -> PathBuf {
    let path = dir.join(if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    });
    if !configured.is_empty() {
        let path = PathBuf::from(configured.replace("${workspaceFolder}", &dir.to_string_lossy()));
        if path.is_dir() {
            return path.join(if cfg!(windows) {
                "Scripts/python.exe"
            } else {
                "bin/python"
            });
        }
        path
    } else if path.is_file() {
        path
    } else if cfg!(windows) {
        "python".into()
    } else {
        "python3".into()
    }
}

fn stop_process(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        if let Some(pid) = Pid::from_raw(child.id() as i32) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
    }
    #[cfg(windows)]
    let _ = crate::quiet_command("taskkill")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

fn stream(pipe: impl Read + Send + 'static, tx: mpsc::SyncSender<String>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut row = Vec::new();
        loop {
            row.clear();
            // A test can print a binary blob without any line breaks.
            match reader.by_ref().take(512 * 1024).read_until(b'\n', &mut row) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    if tx.send(String::from_utf8_lossy(&row).into_owned()).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

impl Batch {
    fn run(&mut self, cases: &[Item], all: bool) {
        // Name filters apply to every path in the same invocation. Group
        // targeted requests by file so identically named tests stay separate.
        let mut groups: Vec<&[Item]> = Vec::new();
        if all && self.runner == Runner::Cargo {
            groups.push(cases);
        } else {
            for group in cases.chunk_by(|a, b| a.file == b.file) {
                if all {
                    groups.push(group);
                } else {
                    groups.extend(group.chunks(80));
                }
            }
        }
        for group in groups {
            if self.stop.load(Ordering::Acquire) {
                return;
            }
            if let Err(message) = self.launch(group, all) {
                let _ = self.tx.send(Update::Error(message));
            }
        }
    }

    fn launch(&self, cases: &[Item], all: bool) -> Result<(), String> {
        let first = &cases[0];
        let file = first
            .file
            .as_ref()
            .ok_or("No location for the selected test.")?;
        let pattern = || {
            format!(
                "^(?:{})$",
                cases
                    .iter()
                    .map(|item| regex::escape(&item.selector))
                    .collect::<Vec<_>>()
                    .join("|")
            )
        };
        let mut reporter = None;
        let mut results = None;
        let mut command = match self.runner {
            Runner::Pytest | Runner::Unittest => {
                let mut c = crate::quiet_command(python(&self.root, &self.python));
                c.args(["-u", "-c", include_str!("python.py"), self.runner.label()]);
                if all && self.runner == Runner::Pytest {
                    c.arg(file);
                } else {
                    for item in cases {
                        c.arg(format!("{}::{}", file.display(), item.selector));
                    }
                }
                c
            }
            Runner::Node => {
                let mut c = crate::quiet_command("node");
                let mut js = tempfile::Builder::new()
                    .suffix(".cjs")
                    .tempfile()
                    .map_err(|e| e.to_string())?;
                js.write_all(include_bytes!("node.cjs"))
                    .map_err(|e| e.to_string())?;
                c.arg("--test")
                    .arg(format!("--test-reporter={}", js.path().display()));
                if !all {
                    c.arg(format!("--test-name-pattern={}", pattern()));
                }
                c.arg(file);
                reporter = Some(js);
                c
            }
            Runner::Jest | Runner::Vitest => {
                let runner = self.runner.label().to_lowercase();
                let program = if self.runner == Runner::Jest {
                    "node_modules/jest/bin/jest.js"
                } else {
                    "node_modules/vitest/vitest.mjs"
                };
                let path = self.root.join(program);
                if !path.is_file() {
                    return Err(format!(
                        "Cannot find {runner} in {}. Install the project's dependencies to run these tests.",
                        self.root.display()
                    ));
                }
                let out = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
                let mut c = crate::quiet_command("node");
                c.arg(path);
                if self.runner == Runner::Jest {
                    c.args(["--runInBand", "--json", "--runTestsByPath"]);
                } else {
                    c.args(["run", "--reporter=json"]);
                }
                c.arg(file)
                    .arg(format!("--outputFile={}", out.path().display()));
                if !all {
                    c.arg("-t").arg(pattern());
                }
                results = Some(out);
                c
            }
            Runner::Cargo => {
                let mut c = crate::quiet_command("cargo");
                c.args(["test", "--color", "never"]);
                if !all
                    && let Ok(relative) = file.strip_prefix(self.root.join("tests"))
                    && let Some(name) = relative
                        .components()
                        .next()
                        .and_then(|c| Path::new(c.as_os_str()).file_stem())
                {
                    c.arg("--test").arg(name);
                }
                c.args(["--", "--show-output", "--test-threads=1"]);
                if !all {
                    c.args(cases.iter().map(|item| &item.selector));
                }
                c
            }
            Runner::Go => {
                let mut c = crate::quiet_command("go");
                c.args(["test", "-json", "-count=1", "-run"])
                    .arg(pattern())
                    .arg(".");
                c
            }
        };
        let mut parser = Parser::new(&self.tx, &self.root, self.runner, cases);
        let status = self.execute(&mut command, &mut parser)?;
        drop(reporter);
        if self.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(out) = results {
            let bytes = fs::read(out.path()).map_err(|e| e.to_string())?;
            let json = serde_json::from_slice(&bytes)
                .map_err(|e| format!("Could not read test results. {e}"))?;
            parser.read_json(&json);
        }
        parser.finish(status)
    }

    fn execute(&self, command: &mut Command, parser: &mut Parser<'_>) -> Result<bool, String> {
        if self.stop.load(Ordering::Acquire) {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("NO_COLOR", "1")
            .spawn()
            .map_err(|e| {
                format!(
                    "Unable to start {}. {e}",
                    command.get_program().to_string_lossy()
                )
            })?;
        let (tx, rx) = mpsc::sync_channel(128);
        stream(child.stdout.take().unwrap(), tx.clone());
        stream(child.stderr.take().unwrap(), tx);
        let mut exit = None;
        loop {
            if self.stop.load(Ordering::Acquire) {
                if exit.is_none() {
                    stop_process(&mut child);
                }
                return Ok(false);
            }
            match rx.recv_timeout(Duration::from_millis(16)) {
                Ok(line) => parser.feed(&line),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if let Some((status, _)) = exit {
                        return Ok(status);
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if let Some((_, when)) = exit {
                if Instant::now().duration_since(when) > Duration::from_secs(1) {
                    return Ok(exit.unwrap().0);
                }
            } else {
                match child.try_wait() {
                    Ok(Some(status)) => exit = Some((status.success(), Instant::now())),
                    Ok(None) => {}
                    Err(e) => {
                        stop_process(&mut child);
                        return Err(e.to_string());
                    }
                }
            }
        }
    }
}
