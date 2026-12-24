//! Local integrated terminals. Each tab or split owns its PTY, terminal grid,
//! scrollback, shell integration and selection, including while hidden.
use super::*;
use alacritty_terminal as emulator;
use emulator::event::{Event, EventListener, WindowSize};
use emulator::grid::{Dimensions, Scroll};
use emulator::index::{Column, Line, Point, Side};
use emulator::selection::{Selection, SelectionType};
use emulator::term::{Config, Osc52, Term, TermMode, cell::Flags};
use emulator::vte::ansi::{Color, NamedColor, Processor, Rgb};
use std::sync::mpsc;

mod find;
mod input;
mod process;
mod screen;
mod stream;
mod view;

#[derive(Clone, Debug)]
struct Profile {
    shell: String,
    cwd: PathBuf,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    rows: u16,
    cols: u16,
    width: u16,
    height: u16,
}
impl Default for Size {
    fn default() -> Self {
        Self {
            rows: 24,
            cols: 90,
            width: 8,
            height: 17,
        }
    }
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.cols as usize
    }
}
struct Sink(mpsc::SyncSender<Event>);
impl EventListener for Sink {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_)
                | Event::TextAreaSizeRequest(_)
                | Event::ColorRequest(_, _)
                | Event::Title(_)
                | Event::ResetTitle
        ) {
            let _ = self.0.try_send(event);
        }
    }
}

type Screen = Term<Sink>;
struct Session {
    id: u64,
    group: u64,
    profile: Profile,
    process: Option<process::Process>,
    // Start at the measured pane size. A shell launched at the previous
    // width may redraw a wrapped prompt twice on its first SIGWINCH.
    pending_start: Option<bool>,
    term: Screen,
    parser: Processor,
    events: mpsc::Receiver<Event>,
    size: Size,
    stream: stream::Integration,
    title: String,
    renamed: Option<String>,
    revision: u64,
    input: input::Mouse,
    scroll: f32,
}

impl Session {
    fn new(id: u64, group: u64, profile: Profile, size: Size, scrollback: usize) -> Self {
        let (sink, events) = mpsc::sync_channel(256);
        let config = Config {
            scrolling_history: scrollback,
            osc52: Osc52::Disabled,
            ..Default::default()
        };
        Self {
            id,
            group,
            profile,
            process: None,
            pending_start: None,
            term: Term::new(config, &size, Sink(sink)),
            parser: Processor::new(),
            events,
            size,
            stream: stream::Integration::default(),
            title: String::new(),
            renamed: None,
            revision: 0,
            input: input::Mouse::default(),
            scroll: 0.,
        }
    }

    fn label(&self) -> String {
        self.renamed
            .clone()
            .unwrap_or_else(|| terminal_shell_name(&self.profile.shell))
    }

    fn start_if_pending(&mut self) {
        let Some(integrate) = self.pending_start.take() else {
            return;
        };
        match process::Process::start(&self.profile, self.size, integrate) {
            Ok(process) => self.process = Some(process),
            Err(e) => {
                let description = format!("The terminal process failed to launch ({e}).");
                self.parser.advance(&mut self.term, description.as_bytes());
            }
        }
    }
    fn resize(&mut self, size: Size) {
        if self.size == size {
            return;
        }
        if size.cols != self.size.cols
            && self.stream.prompt.is_some()
            && self
                .process
                .as_ref()
                .is_some_and(process::Process::integrated)
            && self.term.mode().contains(TermMode::BRACKETED_PASTE)
            && !self.term.mode().contains(TermMode::ALT_SCREEN)
        {
            screen::resize_readline(&mut self.term, size);
        } else {
            self.term.resize(size);
        }
        self.size = size;
        self.revision = self.revision.wrapping_add(1);
        if let Some(process) = &self.process {
            process.resize(size);
        }
    }
    fn write(&mut self, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() {
            return true;
        }
        self.start_if_pending();
        self.term.scroll_display(Scroll::Bottom);
        self.term.selection = None;
        self.input.last_selection = None;
        self.process.as_ref().is_some_and(|proc| proc.send(bytes))
    }
    fn feed(&mut self, bytes: &[u8]) {
        self.stream.feed(
            bytes,
            &mut self.term,
            &mut self.parser,
            &mut self.profile.cwd,
        );
        self.revision = self.revision.wrapping_add(1);
        while let Ok(event) = self.events.try_recv() {
            let answer = match event {
                Event::PtyWrite(bytes) => bytes,
                Event::TextAreaSizeRequest(format) => format(WindowSize {
                    num_lines: self.size.rows,
                    num_cols: self.size.cols,
                    cell_width: self.size.width,
                    cell_height: self.size.height,
                }),
                Event::ColorRequest(index, format) => {
                    let [r, g, b, _] = screen::indexed(index).to_array();
                    format(Rgb { r, g, b })
                }
                Event::Title(title) => {
                    self.title = title;
                    continue;
                }
                Event::ResetTitle => {
                    self.title.clear();
                    continue;
                }
                _ => continue,
            };
            if let Some(process) = &self.process {
                process.send(answer.into_bytes());
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Deck {
    sessions: Vec<Session>,
    next_id: u64,
    pending: Option<Profile>,
    find: find::Search,
    menu: Option<(Pos2, view::Menu)>,
    anchor: Pos2,
    tabs_offset: f32,
    list_width: Option<f32>,
    split_ratios: HashMap<u64, f32>,
    rename: Option<(u64, String, bool)>,
    reveal: bool,
    next_poll: usize,
}
impl Deck {
    pub(super) fn count(&self) -> usize {
        self.sessions.len()
    }
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    fn members(&self, index: usize) -> std::ops::Range<usize> {
        let Some(session) = self.sessions.get(index) else {
            return 0..0;
        };
        let group = session.group;
        let start = self.sessions[..index]
            .iter()
            .rposition(|s| s.group != group)
            .map_or(0, |i| i + 1);
        let end = index
            + self.sessions[index..]
                .iter()
                .take_while(|s| s.group == group)
                .count();
        start..end
    }
}

impl VSCodeClone {
    pub(super) fn terminal_running(&self) -> bool {
        self.terminals
            .sessions
            .get(self.active_terminal)
            .is_some_and(|s| s.process.is_some() || s.pending_start.is_some())
    }

    pub(super) fn terminal_title(&self) -> (String, PathBuf) {
        if let Some(s) = self.terminals.sessions.get(self.active_terminal) {
            (s.label(), s.profile.cwd.clone())
        } else {
            (
                terminal_shell_name(&default_terminal_shell()),
                trust::terminal_directory(&self.scope),
            )
        }
    }

    pub(super) fn dismiss_terminal_overlays(&mut self) {
        self.terminals.menu = None;
        self.terminals.find.close();
        self.terminals.rename = None;
    }

    pub(super) fn toggle_terminal_panel(&mut self, ctx: &egui::Context) {
        if self.panel_visible && self.bottom_tab == 3 && self.terminal_focused {
            self.toggle_panel(ctx);
        } else {
            self.focus_panel(ctx, 3);
        }
    }

    pub(super) fn create_terminal(&mut self) {
        self.create_terminal_with_shell(default_terminal_shell());
    }
    pub(super) fn create_terminal_with_shell(&mut self, shell: String) {
        self.create_terminal_at(shell, trust::terminal_directory(&self.scope));
    }
    pub(super) fn create_terminal_at(&mut self, shell: String, cwd: PathBuf) {
        self.panel_visible = true;
        self.bottom_tab = 3;
        self.terminal_explicitly_closed = false;
        let profile = Profile { shell, cwd };
        if self.terminal_permitted() {
            self.launch_terminal(profile, false);
        } else {
            self.terminals.pending = Some(profile);
        }
    }

    fn launch_terminal(&mut self, profile: Profile, split: bool) {
        let deck = &mut self.terminals;
        let id = deck.next_id();
        let mut group = id;
        let mut index = deck.count();
        if split && let Some(current) = deck.sessions.get(self.active_terminal) {
            group = current.group;
            index = self.active_terminal + 1;
        }
        let size = deck
            .sessions
            .get(self.active_terminal)
            .map(|s| s.size)
            .unwrap_or_default();
        let mut session = Session::new(id, group, profile, size, self.terminal_scrollback());
        session.pending_start =
            Some(self.custom_setting("terminal.integrated.shellIntegration.enabled", true));
        self.terminals.sessions.insert(index, session);
        if let Some((task, _)) = &mut self.last_task_command
            && *task >= index
        {
            *task += 1;
        }
        self.switch_terminal(index);
    }
    fn terminal_scrollback(&self) -> usize {
        self.num_setting("terminal.integrated.scrollback", 1000.)
            .clamp(0., 1_000_000.) as usize
    }
    pub(super) fn split_terminal(&mut self) {
        self.panel_visible = true;
        self.bottom_tab = 3;
        self.terminal_explicitly_closed = false;
        if !self.terminal_permitted() {
            return;
        }
        if let Some(current) = self.terminals.sessions.get(self.active_terminal) {
            self.launch_terminal(current.profile.clone(), true);
        } else {
            self.ensure_terminal();
        }
    }

    pub(super) fn ensure_terminal(&mut self) {
        if !self.terminals.sessions.is_empty()
            || self.terminal_explicitly_closed
            || !self.terminal_permitted()
        {
            return;
        }
        let profile = self.terminals.pending.take().unwrap_or_else(|| Profile {
            shell: default_terminal_shell(),
            cwd: trust::terminal_directory(&self.scope),
        });
        self.launch_terminal(profile, false);
    }

    pub(super) fn switch_terminal(&mut self, index: usize) {
        if index >= self.terminals.count() {
            return;
        }
        self.active_terminal = index;
        self.terminal_focused = true;
        self.explorer.focused = false;
        self.editor_focused = false;
        self.editor_focus_request = false;
        self.terminals.reveal = true;
        self.terminals.find.close();
        self.terminals.menu = None;
        self.suggest.close();
    }

    pub(super) fn kill_active_terminal(&mut self) {
        self.kill_terminal_at(self.active_terminal);
    }

    fn kill_terminal_at(&mut self, index: usize) {
        if index >= self.terminals.count() {
            return;
        }
        let removed = self.terminals.sessions.remove(index);
        let group = removed.group;
        drop(removed);
        if !self.terminals.sessions.iter().any(|s| s.group == group) {
            self.terminals.split_ratios.remove(&group);
        }
        if let Some((task, _)) = &mut self.last_task_command {
            if *task == index {
                self.last_task_command = None;
            } else if *task > index {
                *task -= 1;
            }
        }
        let count = self.terminals.count();
        if count == 0 {
            self.terminal_explicitly_closed = true;
            self.active_terminal = 0;
            self.terminals.find.close();
            self.terminals.menu = None;
            if self.bottom_tab == 3 {
                self.panel_visible = false;
                self.editor_focus_request = self.terminal_focused;
                self.terminal_focused = false;
            }
        } else if self.active_terminal == index {
            let next = self
                .terminals
                .sessions
                .iter()
                .rposition(|s| s.group == group)
                .unwrap_or(index.min(count - 1));
            self.active_terminal = next;
            self.terminals.reveal = true;
            self.terminals.find.close();
        } else if index < self.active_terminal {
            self.active_terminal -= 1;
        }
    }

    pub(super) fn restart_terminal(&mut self) {
        self.terminal_explicitly_closed = false;
        if !self.terminal_permitted() {
            return;
        }
        let Some(old) = self.terminals.sessions.get(self.active_terminal) else {
            self.ensure_terminal();
            return;
        };
        let mut session = Session::new(
            old.id,
            old.group,
            old.profile.clone(),
            old.size,
            self.terminal_scrollback(),
        );
        session.renamed = old.renamed.clone();
        self.terminals.sessions[self.active_terminal] = session;
        let integrate = self.custom_setting("terminal.integrated.shellIntegration.enabled", true);
        self.terminals.sessions[self.active_terminal].pending_start = Some(integrate);
        self.switch_terminal(self.active_terminal);
    }

    pub(super) fn clear_terminal(&mut self) {
        if let Some(current) = self.terminals.sessions.get_mut(self.active_terminal) {
            current.term.grid_mut().clear_history();
            current.feed(b"\x1b[2J\x1b[H");
            current.stream.clear();
            if current.process.is_some() {
                current.write(vec![12]);
            }
        }
    }
    pub(super) fn terminal_write_line(&mut self, command: &str) {
        self.terminal_write_bytes(format!("{command}\r").as_bytes());
    }
    pub(super) fn terminal_write_bytes(&mut self, bytes: &[u8]) {
        if !self.terminal_permitted() {
            return;
        }
        self.terminal_explicitly_closed = false;
        self.ensure_terminal();
        if !self
            .terminals
            .sessions
            .get_mut(self.active_terminal)
            .is_some_and(|s| s.write(bytes.to_vec()))
        {
            self.notify("Could not write to the terminal. Check that the shell is running.");
        }
    }

    pub(super) fn poll_terminal(&mut self, ctx: &egui::Context) {
        if self.panel_visible && self.bottom_tab == 3 {
            self.ensure_terminal();
        }
        let count = self.terminals.count();
        if count == 0 {
            return;
        }
        let mut closed = Vec::new();
        let mut output = Vec::new();
        let mut scanned = false;
        let mut total = 0;
        let mut more = false;
        // Bound the work per frame; rotate the start point for fairness when
        // multiple tasks are emitting a large amount of output.
        for _ in 0..count {
            let i = self.terminals.next_poll % count;
            self.terminals.next_poll = (i + 1) % count;
            let session = &mut self.terminals.sessions[i];
            let Some(process) = session.process.as_mut() else {
                continue;
            };
            output.clear();
            let exit = process.drain(&mut output, 32768);
            if !output.is_empty() {
                session.feed(&output);
                total += output.len();
                scanned |= self
                    .last_task_command
                    .as_ref()
                    .is_some_and(|(index, _)| *index == i);
                more |= output.len() >= 32768;
            }
            if let Some(code) = exit {
                closed.push((i, code));
            }
            if total >= 131072 {
                more = true;
                break;
            }
        }
        if scanned && let Some((i, _)) = &self.last_task_command {
            let term = &self.terminals.sessions[*i].term;
            let lines = screen::visible_lines(term);
            self.scan_terminal_task_problems(&lines);
        }
        closed.sort_unstable();
        for (index, code) in closed.into_iter().rev() {
            if code != 0 {
                self.notify(format!("The terminal process exited with code {code}."));
            }
            self.kill_terminal_at(index);
        }
        if more {
            ctx.request_repaint();
        } else if count > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(
                if self.panel_visible && self.bottom_tab == 3 {
                    22
                } else {
                    140
                },
            ));
        }
    }
}

impl VSCodeClone {
    fn scan_terminal_task_problems(&mut self, lines: &[String]) {
        for (row, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            let Some(location) = trimmed.strip_prefix("--> ") else {
                continue;
            };
            let mut parts = location.rsplitn(3, ':');
            let (Some(column), Some(line_number), Some(file)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let (Ok(line_number), Ok(column)) = (
                line_number.trim().parse::<usize>(),
                column.trim().parse::<usize>(),
            ) else {
                continue;
            };
            let mut message = None;
            let mut severity = 1;
            for previous in lines.iter().take(row).rev().take(3) {
                let previous = previous.trim_start();
                if previous.starts_with("error") {
                    severity = 1;
                    message = Some(previous.to_string());
                    break;
                }
                if previous.starts_with("warning") {
                    severity = 2;
                    message = Some(previous.to_string());
                    break;
                }
            }
            let Some(message) = message else {
                continue;
            };
            let file_path = PathBuf::from(file.trim());
            let path = if file_path.is_absolute() {
                file_path
            } else {
                self.workspace.join(file_path)
            };
            let line_index = line_number.saturating_sub(1);
            let col_index = column.saturating_sub(1);
            let diagnostic = (
                line_index,
                col_index,
                line_index,
                col_index + 1,
                format!("task: {message}"),
                severity,
            );
            let entries = self.task_diagnostics.entry(path).or_default();
            if !entries.contains(&diagnostic) {
                entries.push(diagnostic);
            }
        }
        for line in lines {
            let trimmed = line.trim_start();
            let mut parts = trimmed.splitn(5, ':');
            let (Some(file), Some(line_number), Some(column), Some(kind), Some(message)) = (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
            ) else {
                continue;
            };
            let kind = kind.trim();
            let severity = if kind.starts_with("error") || kind == "fatal error" {
                1
            } else if kind.starts_with("warning") {
                2
            } else {
                continue;
            };
            let (Ok(line_number), Ok(column)) = (
                line_number.trim().parse::<usize>(),
                column.trim().parse::<usize>(),
            ) else {
                continue;
            };
            if file.trim().is_empty() {
                continue;
            }
            let file_path = PathBuf::from(file.trim());
            let path = if file_path.is_absolute() {
                file_path
            } else {
                self.workspace.join(file_path)
            };
            let line_index = line_number.saturating_sub(1);
            let col_index = column.saturating_sub(1);
            let diagnostic = (
                line_index,
                col_index,
                line_index,
                col_index + 1,
                format!("task: {kind}:{}", message.trim()),
                severity,
            );
            let entries = self.task_diagnostics.entry(path).or_default();
            if !entries.contains(&diagnostic) {
                entries.push(diagnostic);
            }
        }
    }
}
#[cfg(test)]
impl Session {
    fn fixture() -> Self {
        Self::new(
            1,
            1,
            Profile {
                shell: "mock".into(),
                cwd: "".into(),
            },
            Size {
                rows: 5,
                cols: 20,
                ..Default::default()
            },
            128,
        )
    }
}
