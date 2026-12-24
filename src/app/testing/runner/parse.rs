use super::*;
use serde_json::Value;

#[derive(serde::Deserialize)]
struct Packet {
    status: String,
    name: String,
    file: PathBuf,
    line: Option<usize>,
    duration: Option<f64>,
    message: Option<Message>,
    output: Option<String>,
}

pub(super) struct Parser<'a> {
    tx: &'a mpsc::SyncSender<Update>,
    root: &'a Path,
    runner: Runner,
    items: &'a [Item],
    statuses: HashMap<Id, Status>,
    cargo: Option<(Id, String)>,
    stdout: HashMap<Id, String>,
}

impl<'a> Parser<'a> {
    pub fn new(
        tx: &'a mpsc::SyncSender<Update>,
        root: &'a Path,
        runner: Runner,
        items: &'a [Item],
    ) -> Self {
        Self {
            tx,
            root,
            runner,
            items,
            statuses: HashMap::new(),
            cargo: None,
            stdout: HashMap::new(),
        }
    }
    fn status(&mut self, id: &Id, status: Status, duration: Option<f64>, messages: Vec<Message>) {
        // Multiple Python parameterizations can share one discovered item.
        // A later passing parameter must not hide a previous failure.
        if self.statuses.get(id).is_some_and(|old| {
            old.failed() && !status.failed()
                || *old == Status::Passed && matches!(status, Status::Running | Status::Skipped)
        }) {
            return;
        }
        self.statuses.insert(id.clone(), status);
        let _ = self
            .tx
            .send(Update::Status(id.clone(), status, duration, messages));
    }
    fn print(&self, id: Option<&Id>, text: &str) {
        if !text.is_empty() {
            let _ = self.tx.send(Update::Output(id.cloned(), text.to_owned()));
        }
    }
    pub fn feed(&mut self, line: &str) {
        if matches!(
            self.runner,
            Runner::Node | Runner::Pytest | Runner::Unittest
        ) && let Some((_, data)) = line.split_once("@rust-code-test ")
            && let Ok(packet) = serde_json::from_str::<Packet>(data)
        {
            self.packet(packet);
            return;
        }
        match self.runner {
            Runner::Go => {
                if let Ok(value) = serde_json::from_str::<Value>(line) {
                    self.go(&value);
                    return;
                }
            }
            Runner::Cargo => self.rust(line),
            _ => {}
        }
        self.print(None, line);
    }
    fn packet(&mut self, packet: Packet) {
        let label = packet.name.split('[').next().unwrap_or(&packet.name);
        let Some(item) = self
            .items
            .iter()
            .find(|i| {
                i.file.as_ref() == Some(&packet.file)
                    && match self.runner {
                        Runner::Node => {
                            i.label == packet.name && packet.line.is_none_or(|n| i.line == Some(n))
                        }
                        _ => i.selector == label,
                    }
            })
            .or_else(|| {
                self.items
                    .iter()
                    .find(|i| i.file.as_ref() == Some(&packet.file) && i.label == packet.name)
            })
        else {
            if let Some(message) = packet.message {
                self.print(None, &format!("{}\n", message.text));
            }
            return;
        };
        let status = match packet.status.as_str() {
            "passed" => Status::Passed,
            "skipped" => Status::Skipped,
            "failed" => Status::Failed,
            "errored" => Status::Errored,
            "running" => Status::Running,
            _ => return,
        };
        self.status(
            &item.id,
            status,
            packet.duration,
            packet.message.clone().into_iter().collect(),
        );
        if !status.busy() {
            self.print(
                Some(&item.id),
                &format!("{}  {}\n", status.label(), packet.name),
            );
        }
        if let Some(out) = packet.output {
            self.print(Some(&item.id), &out);
        }
        if let Some(error) = packet.message {
            self.print(Some(&item.id), &format!("{}\n", error.text));
        }
    }
    fn rust_id(&self, name: &str) -> Option<Id> {
        let mut choices = self.items.iter().filter(|i| {
            i.selector == name
                || name
                    .strip_suffix(&i.selector)
                    .is_some_and(|p| p.ends_with("::"))
        });
        let first = choices.next()?;
        if choices.next().is_none() {
            return Some(first.id.clone());
        }
        // Different source modules can contain tests with the same name.
        let qualified = format!("::{name}");
        self.items
            .iter()
            .find(|i| {
                let file = &i.id.ids[0];
                let module = file
                    .strip_prefix("src/")
                    .unwrap_or(file)
                    .trim_end_matches(".rs")
                    .trim_end_matches("/mod")
                    .replace('/', "::");
                qualified == format!("::{module}::{}", i.selector)
            })
            .map(|i| i.id.clone())
    }
    fn rust(&mut self, line: &str) {
        let text = line.trim_end();
        if let Some(name) = text
            .strip_prefix("---- ")
            .and_then(|s| s.strip_suffix(" stdout ----"))
        {
            self.finish_rust_output();
            self.cargo = self.rust_id(name).map(|id| (id, String::new()));
            return;
        }
        if matches!(text, "successes:" | "failures:") || text.starts_with("test result:") {
            self.finish_rust_output();
        }
        if let Some((_, buffer)) = &mut self.cargo {
            append(buffer, line, 65_536);
            return;
        }
        if let Some((name, outcome)) = text
            .strip_prefix("test ")
            .and_then(|s| s.rsplit_once(" ... "))
            && let Some(id) = self.rust_id(name)
        {
            let status = match outcome.split([',', ' ']).next().unwrap_or("") {
                "ok" => Status::Passed,
                "FAILED" => Status::Failed,
                "ignored" => Status::Skipped,
                _ => return,
            };
            self.status(&id, status, None, vec![]);
        }
    }
    fn finish_rust_output(&mut self) {
        let Some((id, text)) = self.cargo.take() else {
            return;
        };
        if !self.statuses.get(&id).is_some_and(|s| s.failed()) {
            return;
        }
        let mut msg = Message {
            text: text.trim().into(),
            ..Default::default()
        };
        for line in text.lines() {
            if let Some((_, position)) = line.split_once("panicked at ") {
                let mut parts = position.trim_end_matches(':').rsplitn(3, ':');
                msg.column = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .map(|n| n.saturating_sub(1));
                msg.line = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .map(|n| n.saturating_sub(1));
                msg.file = parts.next().map(|f| self.root.join(f));
            }
            if let Some(s) = line.trim().strip_prefix("left: ") {
                msg.actual = Some(s.into());
            }
            if let Some(s) = line.trim().strip_prefix("right: ") {
                msg.expected = Some(s.into());
            }
        }
        self.status(&id, Status::Failed, None, vec![msg]);
    }
    fn go(&mut self, json: &Value) {
        let text = json["Output"].as_str().unwrap_or_default();
        let Some(item) = self
            .items
            .iter()
            .find(|i| Some(i.label.as_str()) == json["Test"].as_str())
        else {
            self.print(None, text);
            return;
        };
        if !text.is_empty() {
            append(
                self.stdout.entry(item.id.clone()).or_default(),
                text,
                65_536,
            );
            self.print(Some(&item.id), text);
        }
        let status = match json["Action"].as_str() {
            Some("run") => Status::Running,
            Some("pass") => Status::Passed,
            Some("fail") => Status::Failed,
            Some("skip") => Status::Skipped,
            _ => return,
        };
        let messages = if status.failed() {
            let text = self.stdout.remove(&item.id).unwrap_or_default();
            let line = text
                .lines()
                .find_map(|s| {
                    s.split_once(".go:")
                        .and_then(|(_, a)| a.split(':').next()?.parse::<usize>().ok())
                })
                .map(|n| n.saturating_sub(1));
            vec![Message {
                text,
                line,
                ..Default::default()
            }]
        } else {
            Vec::new()
        };
        self.status(
            &item.id,
            status,
            json["Elapsed"].as_f64().map(|v| v * 1000.),
            messages,
        );
    }
    pub fn read_json(&mut self, json: &Value) {
        for file in json["testResults"].as_array().into_iter().flatten() {
            for test in file["assertionResults"].as_array().into_iter().flatten() {
                let Some(item) = self
                    .items
                    .iter()
                    .find(|i| test["fullName"].as_str() == Some(i.selector.as_str()))
                else {
                    continue;
                };
                let status = match test["status"].as_str() {
                    Some("passed") => Status::Passed,
                    Some("failed") => Status::Failed,
                    _ => Status::Skipped,
                };
                let messages = test["failureMessages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|s| Message {
                        text: s.into(),
                        ..Default::default()
                    })
                    .collect();
                self.status(&item.id, status, test["duration"].as_f64(), messages);
                self.print(
                    Some(&item.id),
                    &format!("{}  {}\n", status.label(), item.selector),
                );
            }
        }
    }
    pub fn finish(mut self, success: bool) -> Result<(), String> {
        self.finish_rust_output();
        if !success && !self.statuses.values().any(|s| s.failed()) {
            return Err(format!(
                "{} exited without reporting a failed test. See output for details.",
                self.runner.label()
            ));
        }
        if !self.statuses.values().any(|s| !s.busy()) {
            return Err(format!(
                "{} did not report a result for the selected tests.",
                self.runner.label()
            ));
        }
        Ok(())
    }
}
