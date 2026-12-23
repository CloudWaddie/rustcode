//! Reserve status bar items from the two ends. Optional contributions are
//! omitted when the remaining space would overlap the editor position.
use super::*;
use controls::{label, text_width};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Strip(Rect);

impl Strip {
    fn reserve(&mut self, width: f32, from_right: bool) -> Option<Rect> {
        if self.0.width() < width {
            return None;
        }
        let mut r = self.0;
        if from_right {
            r.min.x = r.max.x - width;
            self.0.max.x = r.min.x;
        } else {
            r.max.x = r.min.x + width;
            self.0.min.x = r.max.x;
        }
        Some(r)
    }

    fn item(
        &mut self,
        ui: &mut Ui,
        side: bool,
        text: &str,
        tip: &str,
        salt: &str,
        color: Color32,
    ) -> bool {
        let width = text_width(ui.painter(), text, font(12.)).ceil() + 16.;
        let Some(rect) = self.reserve(width, side) else {
            return false;
        };
        let response = hover(ui, rect, salt, tip);
        ui.painter().text(
            rect.left_center() + Vec2::new(8., -2.),
            Align2::LEFT_CENTER,
            text,
            font(12.),
            color,
        );
        response.clicked()
    }
}

fn hover(ui: &mut Ui, rect: Rect, id: &str, tip: &str) -> Response {
    let response = ui
        .interact(rect, ui.scope_id().with(("status", id)), Sense::click())
        .on_hover_text(tip);
    if response.hovered() {
        ui.painter().rect_filled(rect, 4, HOVER());
    }
    response
}

fn visible_column(line: &str, col: usize, tab_size: usize) -> usize {
    let width = tab_size.max(1);
    1 + line.chars().take(col).fold(0, |pos, c| {
        if c == '\t' {
            pos + width - pos % width
        } else {
            pos + c.len_utf16()
        }
    })
}

fn position_text(tab: &EditorTab, tab_size: usize, selected: usize) -> String {
    let col = visible_column(
        tab.content.split('\n').nth(tab.cursor_line).unwrap_or(""),
        tab.cursor_col,
        tab_size,
    );
    let mut text = format!("Ln {}, Col {}", tab.cursor_line + 1, col);
    if !tab.extra_cursors.is_empty() {
        text = format!("{} selections", tab.extra_cursors.len() + 1);
    } else if selected > 0 {
        text.push_str(&format!(" ({selected} selected)"));
    }
    text
}

// An expensive git blame must not block a frame or queue work for every key.
#[derive(Default)]
pub(super) struct Blame {
    key: Option<(PathBuf, usize)>,
    ready_at: Option<Instant>,
    pending: Option<mpsc::Receiver<String>>,
    text: String,
}

fn lookup_blame(workspace: &Path, file: &Path, line: usize) -> String {
    let line = line + 1;
    let output = crate::quiet_command("git")
        .args([
            "blame",
            "-L",
            &format!("{line},{line}"),
            "--porcelain",
            "--",
        ])
        .arg(file.strip_prefix(workspace).unwrap_or(file))
        .current_dir(workspace)
        .output();
    let Some(output) = output.ok().filter(|o| o.status.success()) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(author) = text.lines().find_map(|s| s.strip_prefix("author ")) else {
        return String::new();
    };
    if author == "Not Committed Yet" {
        return String::new();
    }
    let time = text
        .lines()
        .find_map(|s| s.strip_prefix("author-time "))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let age = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(time);
    let (sec, unit) = [
        (31536000, "year"),
        (2592000, "month"),
        (86400, "day"),
        (3600, "hour"),
        (60, "minute"),
    ]
    .into_iter()
    .find(|(s, _)| age >= *s)
    .unwrap_or((60, "minute"));
    let n = (age / sec).max(1);
    let plural = if n == 1 { "" } else { "s" };
    format!("{author} ({n} {unit}{plural} ago)")
}

impl Blame {
    fn current(&mut self, ctx: &egui::Context, workspace: &Path, file: &Path, line: usize) -> &str {
        if !self
            .key
            .as_ref()
            .is_some_and(|(p, n)| p == file && *n == line)
        {
            self.text.clear();
            self.pending = None;
            self.key = Some((file.to_owned(), line));
            self.ready_at = Some(Instant::now() + Duration::from_millis(300));
        }
        if let Some(at) = self.ready_at {
            if at > Instant::now() {
                ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
                return "";
            }
            self.ready_at = None;
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let (workspace, file, ctx) = (workspace.to_owned(), file.to_owned(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(lookup_blame(&workspace, &file, line));
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(text) => {
                    self.text = text;
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        &self.text
    }
}

impl VSCodeClone {
    fn problem_totals(&self) -> (usize, usize) {
        let mut errors = 0;
        let mut warnings = 0;
        let active = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| t.path.as_deref());
        let mut count = |severity| match severity {
            1 => errors += 1,
            2 => warnings += 1,
            _ => {}
        };
        for item in self.active_diagnostics() {
            count(item.5);
        }
        for source in [
            &self.lsp_diagnostics,
            &self.task_diagnostics,
            &self.extension_diagnostics,
        ] {
            for (path, items) in source {
                if Some(path.as_path()) == active {
                    continue;
                }
                for item in items {
                    count(item.5);
                }
            }
        }
        (errors, warnings)
    }

    pub(super) fn draw_statusbar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let bg = if self.debug_active {
            WORKBENCH_2026_DARK.status_bar_debugging_background
        } else if focused {
            BG()
        } else {
            EDITOR_BG()
        };
        let fg = if self.debug_active {
            Color32::WHITE
        } else {
            FG_DIM()
        };
        p.rect_filled(rect, 0, bg);
        let row = Rect::from_min_size(
            rect.min + Vec2::new(12., 0.),
            Vec2::new((rect.width() - 24.).max(0.), 24.),
        );
        let mut strip = Strip(row);
        if let Some(remote) = strip.reserve(28., false) {
            let resp = hover(ui, remote, "remote", "Open a Remote Window");
            p.text(
                remote.center(),
                Align2::CENTER_CENTER,
                icons::REMOTE.to_string(),
                font(16.),
                fg,
            );
            if resp.clicked() {
                self.remote_menu_open = !self.remote_menu_open;
                self.accounts_menu_open = false;
                self.load_ssh_hosts();
                self.mark_popup_open(ui.ctx());
            }
        }
        if !self.workspace_trusted {
            let full = strip.0.width() >= 420.;
            let width = if full {
                text_width(&p, "Restricted Mode", font(12.)).ceil() + 36.
            } else {
                30.
            };
            if let Some(chip) = strip.reserve(width, false) {
                let resp = hover(
                    ui,
                    chip,
                    "restricted",
                    "Restricted Mode · Manage Workspace Trust",
                );
                p.rect_filled(
                    chip,
                    4,
                    if resp.hovered() {
                        BUTTON_HOVER()
                    } else {
                        ACCENT()
                    },
                );
                p.text(
                    chip.left_center() + Vec2::new(16., 0.),
                    Align2::CENTER_CENTER,
                    icons::SHIELD.to_string(),
                    font(16.),
                    Color32::WHITE,
                );
                if full {
                    p.text(
                        chip.left_center() + Vec2::new(28., -2.),
                        Align2::LEFT_CENTER,
                        "Restricted Mode",
                        font(12.),
                        Color32::WHITE,
                    );
                }
                if resp.clicked() {
                    self.trust_dialog_open = true;
                }
            }
        }
        for (i, icon, title) in [
            (0, icons::BELL, "Notifications"),
            (1, icons::COPILOT, "Toggle Chat (Ctrl+Alt+B)"),
        ] {
            if let Some(area) = strip.reserve(if i == 0 { 28. } else { 32. }, true) {
                let response = hover(ui, area, title, title);
                p.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(16.),
                    fg,
                );
                if response.clicked() {
                    if i == 0 {
                        self.notification_center_open = !self.notification_center_open;
                    } else {
                        self.chat_visible = !self.chat_visible;
                    }
                }
            }
        }

        let _ = self.git_status();
        let (errors, warnings) = self.problem_totals();
        let problems_width = 56.
            + text_width(&p, &errors.to_string(), font(12.)).ceil()
            + text_width(&p, &warnings.to_string(), font(12.)).ceil();
        if !self.git_branch_cache.is_empty() && strip.0.width() > problems_width + 172. {
            let name = format!(
                "{}{}",
                self.git_branch_cache,
                if self.git_status_cache.trim().is_empty() {
                    ""
                } else {
                    "*"
                }
            );
            let maximum = (strip.0.width() - problems_width - 126.).min(192.);
            let width = (text_width(&p, &name, font(12.)).ceil() + 36.).min(maximum);
            if let Some(branch) = strip.reserve(width, false) {
                let response = hover(
                    ui,
                    branch,
                    "branch",
                    &format!("{name} · Checkout Branch or Tag…"),
                );
                p.text(
                    branch.left_center() + Vec2::new(16., 0.),
                    Align2::CENTER_CENTER,
                    icons::SOURCE_CONTROL.to_string(),
                    font(16.),
                    fg,
                );
                label(
                    &p,
                    Rect::from_min_max(
                        branch.min + Vec2::new(28., -2.),
                        branch.max - Vec2::new(6., 2.),
                    ),
                    &name,
                    font(12.),
                    fg,
                );
                if response.clicked() {
                    self.open_git_branch_picker();
                }
            }
            let status = if !self.git_has_upstream {
                format!("{} Publish", icons::CLOUD_UPLOAD)
            } else if self.git_ahead + self.git_behind > 0 {
                format!("{} {}↓ {}↑", icons::SYNC, self.git_behind, self.git_ahead)
            } else {
                icons::SYNC.to_string()
            };
            if strip.0.width() > problems_width + 190.
                && strip.item(ui, false, &status, "Synchronize Changes", "sync", fg)
            {
                if !self.workspace_trusted {
                    self.trust_dialog_open = true;
                } else if !self.git_has_upstream {
                    let workspace = self.workspace.clone();
                    std::thread::spawn(move || {
                        let _ = crate::quiet_command("git")
                            .args(["push", "-u", "origin", "HEAD"])
                            .current_dir(workspace)
                            .output();
                    });
                    self.notify("Publishing branch");
                } else if self.custom_setting("git.confirmSync", true) {
                    self.confirm_git_sync = true;
                } else {
                    self.start_git_sync();
                }
            }
        }
        if let Some(problems) = strip.reserve(problems_width, false) {
            let resp = hover(
                ui,
                problems,
                "problems",
                &format!("{errors} errors and {warnings} warnings · Problems (Ctrl+Shift+M)"),
            );
            let mut x = problems.left() + 16.;
            for (icon, n) in [(icons::ERROR, errors), (icons::WARNING, warnings)] {
                p.text(
                    Pos2::new(x, problems.center().y),
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(16.),
                    fg,
                );
                p.text(
                    Pos2::new(x + 12., problems.center().y - 2.),
                    Align2::LEFT_CENTER,
                    n.to_string(),
                    font(12.),
                    fg,
                );
                x += 24. + text_width(&p, &n.to_string(), font(12.)).ceil();
            }
            if resp.clicked() {
                self.panel_visible = !(self.panel_visible && self.bottom_tab == 0);
                self.bottom_tab = 0;
                self.terminal_focused = false;
            }
        }
        if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| {
            !t.welcome
                && !t.settings_ui
                && !t.keybindings_ui
                && t.image.is_none()
                && t.webview_html.is_none()
        }) {
            let position = position_text(tab, self.tab_size, self.editor_selection_len);
            let language = Self::language_for(tab);
            let crlf = tab.crlf;
            let encoding = match tab.encoding {
                FileEncoding::Utf8 => "UTF-8",
                FileEncoding::Utf8Bom => "UTF-8 with BOM",
                FileEncoding::Utf16Le => "UTF-16 LE",
                FileEncoding::Utf16Be => "UTF-16 BE",
            };
            let path = tab.path.clone();
            let line = tab.cursor_line;
            let reserve = text_width(&p, &position, font(12.)).ceil() + 16.;
            let lang_w = text_width(&p, &language, font(12.)).ceil() + 36.;
            if strip.0.width() >= reserve + lang_w {
                if let Some(area) = strip.reserve(lang_w, true) {
                    let resp = hover(ui, area, "language", "Select Language Mode (Ctrl+K M)");
                    p.text(
                        area.left_center() + Vec2::new(7., -2.),
                        Align2::LEFT_CENTER,
                        "{ }",
                        font(11.),
                        fg,
                    );
                    p.text(
                        area.left_center() + Vec2::new(28., -2.),
                        Align2::LEFT_CENTER,
                        &language,
                        font(12.),
                        fg,
                    );
                    if resp.clicked() {
                        self.language_menu_open = true;
                        self.mark_popup_open(ui.ctx());
                    }
                }
            }
            let indent = if self.insert_spaces {
                format!("Spaces: {}", self.tab_size)
            } else {
                format!("Tab Size: {}", self.tab_size)
            };
            for (text, tip, id) in [
                (
                    if crlf { "CRLF" } else { "LF" },
                    "Select End of Line Sequence",
                    "eol",
                ),
                (encoding, "Select Encoding", "encoding"),
                (indent.as_str(), "Select Indentation", "indent"),
            ] {
                if strip.0.width() < reserve + text_width(&p, text, font(12.)).ceil() + 16. {
                    continue;
                }
                if strip.item(ui, true, text, tip, id, fg) {
                    match id {
                        "eol" => self.eol_menu_open = true,
                        "encoding" => self.encoding_menu_open = true,
                        _ => self.indentation_menu_open = true,
                    }
                    self.mark_popup_open(ui.ctx());
                }
            }
            if strip.item(
                ui,
                true,
                &position,
                "Go to Line/Column (Ctrl+G)",
                "position",
                fg,
            ) {
                self.show_picker(":");
            }
            if self.workspace_trusted
                && !self.git_branch_cache.is_empty()
                && self.custom_setting("git.blame.statusBarItem.enabled", true)
                && strip.0.width() > 110.
            {
                if let Some(path) = path {
                    let text = self.blame.current(ui.ctx(), &self.workspace, &path, line);
                    if !text.is_empty()
                        && strip.item(
                            ui,
                            true,
                            &format!("{}  {text}", icons::ACCOUNT),
                            "Open Timeline",
                            "blame",
                            fg,
                        )
                    {
                        self.reveal_in_explorer(&path);
                        self.timeline_expanded = true;
                        self.refresh_timeline();
                    }
                }
            }
        }
        if let Ok(update) = self.update_state.lock() {
            if update.update_ready
                && strip.item(
                    ui,
                    false,
                    &update.detail,
                    "Restart to Update",
                    "update",
                    ACCENT(),
                )
                && update.restart_required
            {
                if let Ok(exe) = std::env::current_exe() {
                    if crate::quiet_command(exe)
                        .arg(&self.workspace)
                        .spawn()
                        .is_ok()
                    {
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
        }
        let mut items: Vec<_> = self.extension_status_items.iter().collect();
        items.sort_by_key(|(id, _)| *id);
        for (i, (_, (text, tip, visible, command))) in items.into_iter().enumerate() {
            if *visible
                && !text.is_empty()
                && strip.item(
                    ui,
                    false,
                    &codicon_markup(text),
                    tip,
                    &format!("ext-{i}"),
                    fg,
                )
                && !command.is_empty()
            {
                self.extension_host.execute_command(command);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_tracks_tab_stops_and_utf16_columns() {
        assert_eq!(visible_column("\tX", 1, 4), 5);
        assert_eq!(visible_column("λ🦀\tX", 2, 4), 4);
        assert_eq!(visible_column("λ🦀\tX", 4, 4), 6);
    }
    #[test]
    fn reserve_never_overlaps_or_moves_on_failure() {
        let mut strip = Strip(Rect::from_min_size(Pos2::ZERO, Vec2::new(300., 24.)));
        let left = strip.reserve(160., false).unwrap();
        let right = strip.reserve(125., true).unwrap();
        assert!(strip.reserve(16., false).is_none());
        assert_eq!(strip.0.width(), 15.);
        assert!(left.right() <= right.left());
    }
}
