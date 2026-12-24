//! Kernel lifetime, execution queue and output events. Notebook data cannot
//! choose an executable, command line, current directory or remote endpoint.
use super::*;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const BRIDGE: &str = include_str!("bridge.py");
const MAX_LINE: u64 = 9 * 1024 * 1024;
const MAX_QUEUED: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(in crate::app) struct Python {
    pub label: String,
    pub path: PathBuf,
}

pub(super) fn interpreters(root: &Path, configured: Option<&str>) -> Vec<Python> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut add = |name: &str, path: PathBuf| {
        // Do not canonicalize the executable. Python uses the symlink's
        // directory to select a virtual environment.
        if !path.is_absolute() || !path.is_file() {
            return;
        }
        let identity = (
            path.parent()
                .map(|p| p.canonicalize().unwrap_or_else(|_| p.into())),
            path.canonicalize().unwrap_or_else(|_| path.clone()),
        );
        if !seen.insert(identity) {
            return;
        }
        out.push(Python {
            label: name.to_owned(),
            path,
        });
    };
    let relative = if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    };
    if let Some(path) = configured.map(PathBuf::from) {
        add(
            "Python (Configured)",
            if path.is_dir() {
                path.join(relative)
            } else {
                path
            },
        );
    }
    for folder in [".venv", "venv"] {
        add(
            &format!("Python ({folder})"),
            root.join(folder).join(relative),
        );
    }
    for env in ["VIRTUAL_ENV", "CONDA_PREFIX"] {
        if let Some(root) = std::env::var_os(env) {
            add(
                "Python (Environment)",
                PathBuf::from(root).join(if cfg!(windows) && env == "CONDA_PREFIX" {
                    "python.exe"
                } else {
                    relative
                }),
            );
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path)
            .filter(|p| p.is_absolute())
            .take(128)
        {
            if cfg!(windows) {
                add("Python 3", dir.join("python.exe"))
            } else {
                add("Python 3", dir.join("python3"));
                add("Python", dir.join("python"));
            }
        }
    }
    out
}

struct Process {
    child: Child,
    input: mpsc::SyncSender<Value>,
    output: mpsc::Receiver<Value>,
}
impl Process {
    fn start(ctx: &egui::Context, python: &Path, cwd: &Path) -> Result<Self, String> {
        let mut command = crate::quiet_command(python);
        command
            .args(["-I", "-u", "-c", BRIDGE])
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Failed to start {}. {e}", python.display()))?;
        let (input, rx) = mpsc::sync_channel::<Value>(8);
        let (tx, output) = mpsc::sync_channel(64);
        let mut writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            for msg in rx {
                if serde_json::to_writer(&mut writer, &msg).is_err()
                    || writer.write_all(b"\n").is_err()
                    || writer.flush().is_err()
                {
                    break;
                }
            }
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut raw = vec![];
            loop {
                raw.clear();
                match reader.by_ref().take(MAX_LINE).read_until(b'\n', &mut raw) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if !raw.ends_with(b"\n") {
                    break;
                }
                let Ok(msg) = serde_json::from_slice::<Value>(&raw) else {
                    break;
                };
                if tx.send(msg).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            drop(tx);
            ctx.request_repaint();
        });
        Ok(Self {
            child,
            input,
            output,
        })
    }
    fn send(&self, message: Value) -> bool {
        self.input.try_send(message).is_ok()
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.send(json!({"op":"stop"}));
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(650) {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            while self.output.try_recv().is_ok() {}
            std::thread::sleep(Duration::from_millis(8));
        }
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal, kill_process_group};
            if let Some(pid) = Pid::from_raw(self.child.id() as i32) {
                let _ = kill_process_group(pid, Signal::KILL);
            }
        }
        #[cfg(windows)]
        let _ = crate::quiet_command("taskkill")
            .args(["/T", "/F", "/PID", &self.child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Debug)]
pub(super) struct Job {
    pub key: String,
    pub source: String,
}
impl Job {
    pub fn from(cell: &Cell) -> Self {
        Self {
            key: cell.key.clone(),
            source: cell.source.clone(),
        }
    }
}
pub(super) struct Session {
    pub python: Python,
    pub name: String,
    pub folder: PathBuf,
    process: Process,
    created: Instant,
    ready: bool,
    current: Option<Job>,
    pending: VecDeque<Job>,
    deferred_clear: bool,
    displays: HashMap<String, (String, usize)>,
    pub running_since: Option<Instant>,
    interrupted: Option<Instant>,
    pub completed: HashMap<String, (bool, Duration)>,
}

impl Session {
    pub fn start(ctx: &egui::Context, python: Python, folder: PathBuf) -> Result<Self, String> {
        let process = Process::start(ctx, &python.path, &folder)?;
        Ok(Self {
            python,
            name: "Starting Kernel…".into(),
            folder,
            process,
            created: Instant::now(),
            ready: false,
            current: None,
            pending: VecDeque::new(),
            deferred_clear: false,
            displays: HashMap::new(),
            running_since: None,
            interrupted: None,
            completed: HashMap::new(),
        })
    }
    pub fn busy(&self) -> bool {
        self.current.is_some() || !self.pending.is_empty()
    }
    pub fn running(&self, key: &str) -> bool {
        self.current.as_ref().is_some_and(|j| j.key == key)
    }
    pub fn queued(&self, key: &str) -> bool {
        self.pending.iter().any(|j| j.key == key)
    }
    pub fn interrupt(&mut self) {
        self.pending.clear();
        if self.current.is_some() && self.interrupted.is_none() {
            self.interrupted = Some(Instant::now());
            self.process.send(json!({"op":"interrupt"}));
        }
    }
    pub fn enqueue(&mut self, jobs: Vec<Job>) -> Result<(), String> {
        if self
            .pending
            .iter()
            .chain(&jobs)
            .map(|job| job.source.len())
            .sum::<usize>()
            > MAX_QUEUED
            || self.pending.len() + jobs.len() > 10000
        {
            return Err("Too much code queued. Run fewer cells together.".into());
        }
        for job in jobs {
            self.pending.retain(|j| j.key != job.key);
            self.pending.push_back(job);
        }
        Ok(())
    }
    fn next(&mut self, doc: &mut Document) -> Result<bool, String> {
        if !self.ready || self.current.is_some() {
            return Ok(false);
        }
        while let Some(job) = self.pending.pop_front() {
            let Some(cell) = target(doc, &job) else {
                continue;
            };
            if !self.process.send(json!({"op":"run","source":job.source})) {
                return Err("Could not send code to the kernel.".into());
            }
            self.deferred_clear = false;
            self.displays.retain(|_, (key, _)| key != &job.key);
            self.completed.remove(&job.key);
            self.running_since = Some(Instant::now());
            self.current = Some(job);
            return Ok(cell.clear());
        }
        Ok(false)
    }
    pub fn poll(&mut self, ctx: &egui::Context, doc: &mut Document) -> Result<bool, String> {
        if !self.ready && self.created.elapsed() > Duration::from_secs(30) {
            return Err("Kernel startup timed out. Check the selected Python environment.".into());
        }
        if self
            .interrupted
            .is_some_and(|t| t.elapsed() > Duration::from_secs(6))
        {
            return Err("The kernel did not respond to an interrupt and was stopped.".into());
        }
        let mut changed = false;
        for _ in 0..128 {
            let event = match self.process.output.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("The kernel exited. Select a kernel to restart.".into());
                }
            };
            match event["event"].as_str().unwrap_or_default() {
                "ready" => {
                    self.ready = true;
                    self.name = event["name"].as_str().unwrap_or("Python").into();
                }
                "fatal" => {
                    return Err(event["message"]
                        .as_str()
                        .unwrap_or("The kernel exited.")
                        .into());
                }
                "complete" => {
                    let failed = event["failed"] == true;
                    if failed || self.interrupted.is_some() {
                        self.pending.clear()
                    }
                    if let Some(job) = self.current.take() {
                        self.completed.insert(
                            job.key,
                            (
                                !failed,
                                self.running_since
                                    .take()
                                    .map(|t| t.elapsed())
                                    .unwrap_or_default(),
                            ),
                        );
                    }
                    self.interrupted = None;
                }
                kind => {
                    let Some(job) = self.current.as_ref() else {
                        continue;
                    };
                    let Some(cell) = target(doc, job) else {
                        continue;
                    };
                    match kind {
                        "count" => {
                            cell.raw["execution_count"] = event["count"].clone();
                            changed = true
                        }
                        "clear" => {
                            self.deferred_clear = event["wait"] == true;
                            if !self.deferred_clear {
                                cell.raw["outputs"] = json!([]);
                                changed = true
                            }
                        }
                        "output" => {
                            if self.deferred_clear {
                                cell.raw["outputs"] = json!([]);
                                self.deferred_clear = false;
                            }
                            let id = event["display_id"].as_str();
                            if event["update"] == true
                                && let Some((key, index)) = id.and_then(|k| self.displays.get(k))
                            {
                                if let Some(slot) = doc
                                    .cells
                                    .iter_mut()
                                    .find(|c| &c.key == key)
                                    .and_then(|c| c.raw.get_mut("outputs"))
                                    .and_then(|rows| rows.get_mut(*index))
                                {
                                    *slot = event["output"].clone();
                                    changed = true;
                                }
                                continue;
                            }
                            let idx = append_output(cell, event["output"].clone());
                            if let Some(id) = id {
                                self.displays.insert(id.into(), (job.key.clone(), idx));
                            }
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
        }
        changed |= self.next(doc)?;
        if !self.ready || self.busy() {
            ctx.request_repaint_after(Duration::from_millis(90));
        }
        Ok(changed)
    }
}
fn target<'a>(doc: &'a mut Document, job: &Job) -> Option<&'a mut Cell> {
    doc.cells.iter_mut().find(|cell| {
        cell.kind == Kind::Code
            && cell.key == job.key
            && cell.source == job.source
            && matches!(
                cell.language(&doc.language),
                "python" | "python3" | "ipython"
            )
    })
}
fn append_output(cell: &mut Cell, output: Value) -> usize {
    if !cell.raw["outputs"].is_array() {
        cell.raw["outputs"] = json!([])
    }
    let items = cell.raw["outputs"].as_array_mut().unwrap();
    if output["output_type"] == "stream"
        && let Some(last) = items.last_mut()
        && last["output_type"] == "stream"
        && last["name"] == output["name"]
        && let Some(s) = output["text"].as_str()
        && let Some(Value::String(text)) = last.get_mut("text")
    {
        text.push_str(s);
        return items.len() - 1;
    }
    items.push(output);
    items.len() - 1
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skips_deleted_edited_and_changed_language_jobs() {
        let mut doc = Document::new();
        doc.insert(0, Kind::Code, "1+1");
        let job = Job::from(&doc.cells[0]);
        doc.insert(0, Kind::Code, "1+1");
        assert_eq!(target(&mut doc, &job).unwrap().key, job.key);
        doc.cells[1].set_language(Some("julia"));
        assert!(target(&mut doc, &job).is_none());
        doc.cells[1].set_language(None);
        doc.cells[1].source = "2+2".into();
        assert!(target(&mut doc, &job).is_none());
        doc.cells.pop();
        assert!(target(&mut doc, &job).is_none());
    }

    #[test]
    fn stream_order_preserved_across_channels() {
        let mut cell = Cell::new(Kind::Code, "", false);
        for (name, text) in [
            ("stdout", "first"),
            ("stdout", "\n"),
            ("stderr", "error"),
            ("stdout", "last"),
        ] {
            append_output(
                &mut cell,
                json!({"output_type":"stream","name":name,"text":text}),
            );
        }
        assert_eq!(cell.outputs().len(), 3);
        assert_eq!(cell.outputs()[0]["text"], "first\n");
        assert_eq!(cell.outputs()[1]["name"], "stderr");
        assert_eq!(cell.outputs()[2]["text"], "last");
    }

    #[test]
    #[ignore = "runs a local Python 3 interpreter, optionally with ipykernel"]
    fn persistence_and_run_all_stops_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let python = if let Some(path) = std::env::var_os("RUST_CODE_TEST_PYTHON") {
            Python {
                label: "Python".into(),
                path: path.into(),
            }
        } else {
            interpreters(dir.path(), None)
                .into_iter()
                .next()
                .expect("install Python 3 to run the live kernel test")
        };
        let ctx = egui::Context::default();
        let mut session = Session::start(&ctx, python, dir.path().to_owned()).unwrap();
        let mut doc = Document::new();
        for (i, line) in ["x = 9\nx", "print(x + 1)", "1 / 0", "x = 0"]
            .into_iter()
            .enumerate()
        {
            doc.insert(i, Kind::Code, line);
        }
        session
            .enqueue(doc.cells.iter().map(Job::from).collect())
            .unwrap();
        let started = Instant::now();
        while session.busy() {
            session.poll(&ctx, &mut doc).unwrap();
            assert!(started.elapsed() < Duration::from_secs(32));
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(doc.cells[0].outputs()[0]["data"]["text/plain"], "9");
        assert_eq!(doc.cells[1].outputs()[0]["text"], "10\n");
        assert_eq!(doc.cells[2].outputs()[0]["ename"], "ZeroDivisionError");
        assert!(doc.cells[3].raw["execution_count"].is_null());
        assert_eq!(session.completed.len(), 3);
    }
}
