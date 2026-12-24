//! A finished task terminal remains readable until it is closed or reused.
//! A split opens an interactive shell in its cwd, never a second copy of a task.
use super::*;
pub(super) struct Run {
    pub job: u64,
    pub parser: tasks::Parser,
    pub exit: Option<u32>,
    label: String,
    root: PathBuf,
    panel: String,
    close: bool,
    reuse_message: bool,
    reveal: String,
    reveal_problems: String,
    problem_count: usize,
}
impl Run {
    pub(super) fn title(&self) -> String {
        let suffix = match self.exit {
            Some(0) => icons::CHECK,
            Some(_) => icons::ERROR,
            None => icons::SYNC,
        };
        format!("{} - Task {suffix}", self.label)
    }
}

impl VSCodeClone {
    pub(in crate::app) fn task_terminal(&self) -> bool {
        self.terminals
            .sessions
            .get(self.active_terminal)
            .is_some_and(|s| s.task.is_some())
    }
    pub(in crate::app) fn start_task_terminal(
        &mut self,
        job: u64,
        execution: u64,
        call: tasks::Invocation,
    ) -> Result<u64, String> {
        if !self.workspace_trusted {
            return Err("This task needs a trusted workspace.".into());
        }
        let prefs = &call.presentation;
        let panel = prefs["panel"].as_str().unwrap_or("shared");
        let focus = prefs["focus"] == true;
        let reveal = prefs["reveal"].as_str().unwrap_or("always");
        let show = focus || reveal == "always";
        let reuse = self.terminals.sessions.iter().position(|s| {
            s.task.as_ref().is_some_and(|task| {
                task.exit.is_some()
                    && task.panel == panel
                    && (panel == "shared"
                        || panel == "dedicated"
                            && task.label == call.label
                            && task.root == call.root)
            })
        });
        let profile = Profile {
            shell: default_terminal_shell(),
            cwd: call.cwd.clone(),
            options: Default::default(),
        };
        let size = self
            .terminals
            .sessions
            .get(reuse.unwrap_or(self.active_terminal))
            .map(|s| s.size)
            .unwrap_or_default();
        let parser = tasks::Parser::new(&call.matcher, &call.root)?;
        let custom = call
            .spec
            .as_ref()
            .and_then(|spec| spec.custom().map(|key| (spec, key)));
        let process = if let Some((spec, _)) = custom {
            if !self.extension_host.is_running(&spec.owner) {
                return Err("This task provider is no longer running.".into());
            }
            None
        } else {
            Some(
                process::Process::task(&profile, size, &call)
                    .map_err(|e| format!("{} ({e})", call.command))?,
            )
        };
        let id = self.terminals.next_id();
        let index = reuse.unwrap_or(self.terminals.count());
        let mut session = if let Some(i) = reuse {
            let mut prev = self.terminals.sessions.remove(i);
            if prefs["clear"] == true {
                Session::new(id, prev.group, profile, size, self.terminal_scrollback())
            } else {
                prev.id = id;
                prev.profile = profile;
                prev.stream.clear();
                prev.term.scroll_display(Scroll::Bottom);
                prev.term.selection = None;
                prev.feed(b"\x1b[0m\r\n");
                prev
            }
        } else {
            Session::new(id, id, profile, size, self.terminal_scrollback())
        };
        if prefs["echo"] != false {
            let mut line = format!(
                "\x1b[7m * \x1b[0m Executing task: {}\r\n\r\n",
                call.display.replace(['\x1b', '\r', '\n'], " ")
            );
            if !call.display.is_empty() && self.scope.multi() {
                line = line.replacen(
                    "Executing task:",
                    &format!(
                        "Executing task in folder {}:",
                        call.root.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    1,
                );
            }
            session.feed(line.as_bytes());
        }
        session.process = process;
        session.renamed = None;
        session.virtual_pty =
            custom.map(|(spec, _)| extension::Pseudoterminal::new(spec.owner.clone()));
        session.task = Some(Run {
            job,
            label: call.label,
            root: call.root,
            parser,
            panel: panel.to_owned(),
            exit: None,
            close: prefs["close"] == true,
            reuse_message: prefs["showReuseMessage"] != false,
            reveal: reveal.to_owned(),
            reveal_problems: prefs["revealProblems"]
                .as_str()
                .unwrap_or("never")
                .to_string(),
            problem_count: self.task_diagnostics.values().map(Vec::len).sum(),
        });
        if let Some(spec) = &call.spec {
            self.tasks.api.begin(execution, job, spec);
            if let Some((_, key)) = custom {
                self.tasks.api.custom(spec, key, session.metadata());
            }
            self.tasks.api.process(
                execution,
                id,
                session.process.as_ref().and_then(process::Process::id),
            );
        }
        self.terminals.sessions.insert(index, session);
        self.terminal_explicitly_closed = false;
        if show {
            self.bottom_tab = 3;
            self.panel_visible = true;
            self.active_terminal = index;
            self.terminals.reveal = true;
            self.dismiss_terminal_overlays();
            if focus {
                self.switch_terminal(index);
            }
        }
        if prefs["revealProblems"] == "always" {
            self.bottom_tab = 0;
            self.panel_visible = true;
        }
        Ok(id)
    }

    pub(in crate::app) fn task_process_id(&self, job: u64) -> Option<u32> {
        self.terminals
            .sessions
            .iter()
            .find(|s| s.task.as_ref().is_some_and(|t| t.job == job))?
            .process
            .as_ref()?
            .id()
    }
    pub(super) fn finish_task_terminal(&mut self, index: usize, code: u32) {
        let session = &mut self.terminals.sessions[index];
        let Some(task) = &mut session.task else {
            return;
        };
        session.process = None;
        session.virtual_pty = None;
        self.tasks.api.exit(session.id, Some(code));
        task.parser.feed(b"", true, &mut self.task_diagnostics);
        task.exit = Some(code);
        self.tasks.finished(session.id, code);
        let close = task.close;
        let reuse = task.reuse_message;
        let issues =
            self.task_diagnostics.values().map(Vec::len).sum::<usize>() > task.problem_count;
        if task.reveal_problems == "onProblem" && issues {
            self.panel_visible = true;
            self.bottom_tab = 0;
            self.terminal_focused = false;
        } else if code != 0 && task.reveal == "silent" {
            self.panel_visible = true;
            self.bottom_tab = 3;
            self.active_terminal = index;
        }
        if close {
            self.kill_terminal_at(index);
            return;
        }
        let mut note = String::new();
        if code != 0 {
            note.push_str(&format!(
                "\x1b[7m * \x1b[0m The terminal process terminated with exit code: {code}.\r\n"
            ));
        }
        if reuse {
            note.push_str("\x1b[7m * \x1b[0m Terminal will be reused by tasks, press any key to close it.\r\n");
        }
        if session.term.grid().cursor.point.column.0 > 0 {
            note.insert_str(0, "\r\n");
        }
        session.feed(note.as_bytes());
    }
    pub(in crate::app) fn reveal_task_terminal(&mut self, id: u64) {
        if let Some(i) = self.terminals.sessions.iter().position(|s| s.id == id) {
            self.panel_visible = true;
            self.bottom_tab = 3;
            self.switch_terminal(i);
        }
    }
    pub(in crate::app) fn end_task_terminal(&mut self, id: u64) {
        if let Some(i) = self
            .terminals
            .sessions
            .iter()
            .position(|s| s.id == id && s.task.is_some())
        {
            self.kill_terminal_at(i);
        }
    }
}
