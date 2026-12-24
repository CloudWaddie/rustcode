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
    1 + indentation::column(line, col, tab_size.max(1))
}

fn position_text(tab: &EditorTab, tab_size: usize, selected: usize) -> String {
    let col = visible_column(
        tab.content.split('\n').nth(tab.cursor_line).unwrap_or(""),
        tab.cursor_col,
        tab_size,
    );
    let mut text = format!("Ln {}, Col {}", tab.cursor_line + 1, col);
    if tab.multi.active() {
        text = format!("{} selections", tab.multi.extra.len() + 1);
        let count = selected
            + tab
                .multi
                .extra
                .iter()
                .map(|&(a, b)| a.abs_diff(b))
                .sum::<usize>();
        if count > 0 {
            text.push_str(&format!(" ({count} characters selected)"));
        }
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
    pub(super) fn draw_statusbar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let bg = if self.debug_active {
            themed(
                "statusBar.debuggingBackground",
                WORKBENCH_2026_DARK.status_bar_debugging_background,
            )
        } else if !focused {
            themed("statusBar.inactiveBackground", EDITOR_BG())
        } else if self.scope.is_empty() {
            themed(
                "statusBar.noFolderBackground",
                themed("statusBar.background", BG()),
            )
        } else {
            themed("statusBar.background", BG())
        };
        let fg = if self.debug_active {
            themed("statusBar.debuggingForeground", Color32::WHITE)
        } else {
            themed("statusBar.foreground", FG_DIM())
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
        if self.restricted_window() {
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
                        themed("statusBarItem.prominentHoverBackground", BUTTON_HOVER())
                    } else {
                        themed("statusBarItem.prominentBackground", ACTIVE())
                    },
                );
                p.text(
                    chip.left_center() + Vec2::new(16., 0.),
                    Align2::CENTER_CENTER,
                    icons::SHIELD.to_string(),
                    font(16.),
                    themed("statusBarItem.prominentForeground", fg),
                );
                if full {
                    p.text(
                        chip.left_center() + Vec2::new(28., -2.),
                        Align2::LEFT_CENTER,
                        "Restricted Mode",
                        font(12.),
                        themed("statusBarItem.prominentForeground", fg),
                    );
                }
                if resp.clicked() {
                    self.trust_dialog_open = true;
                }
            }
        }
        let image = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| t.image.as_ref())
            .map(media::ImageView::status);
        for (i, icon, title) in [
            (0, self.notices.bell(), "Notifications"),
            (1, icons::COPILOT, "Toggle Chat (Ctrl+Alt+B)"),
        ] {
            if i == 1
                && let Some((bytes, _)) = &image
            {
                strip.item(ui, true, bytes, "Image Size", "image-size", fg);
            }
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

        if let Some((_, Some((dimensions, zoom)))) = image {
            strip.item(
                ui,
                true,
                &dimensions,
                "Image Dimensions",
                "image-dimensions",
                fg,
            );
            if strip.item(ui, true, &zoom, "Select Zoom Level", "image-zoom", fg) {
                self.show_document_picker(picker::DocumentPicker::ImageZoom);
                self.mark_popup_open(ui.ctx());
            }
        }
        let active_repo = self.scm.active().cloned();
        let (errors, warnings) = self.problem_totals();
        let problems_width = 56.
            + text_width(&p, &errors.to_string(), font(12.)).ceil()
            + text_width(&p, &warnings.to_string(), font(12.)).ceil();
        if let Some(repo) = active_repo.as_ref()
            && strip.0.width() > problems_width + 172.
        {
            let name = repo.branch_label();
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
            let status = if repo.upstream.is_empty() {
                icons::CLOUD_UPLOAD.to_string()
            } else if repo.ahead + repo.behind > 0 {
                format!("{} {}↓ {}↑", icons::SYNC, repo.behind, repo.ahead)
            } else {
                icons::SYNC.to_string()
            };
            if strip.0.width() > problems_width + 190.
                && strip.item(ui, false, &status, "Synchronize Changes", "sync", fg)
            {
                if !self.workspace_trusted {
                    self.trust_dialog_open = true;
                } else if repo.upstream.is_empty() {
                    self.scm_command("publish");
                } else {
                    self.scm_command("sync");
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
                self.toggle_panel_tab(ui.ctx(), 0);
            }
        }
        if self.tasks.running() && strip.0.width() > 204. {
            let indicator = format!("{} {}", '\u{eb6d}', self.tasks.active_count());
            if strip.item(
                ui,
                false,
                &indicator,
                &self.tasks.status(),
                "running-tasks",
                fg,
            ) {
                self.task_action("show-task");
            }
        }
        if self.debug_active
            && let Some(launch) = &self.debugger.session
            && strip.0.width() > 240.
        {
            let label_text = format!(
                "{} ({})",
                launch.name,
                launch
                    .root
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            );
            let width = (text_width(&p, &label_text, font(12.)) + 36.).min(strip.0.width() - 190.);
            if let Some(area) = strip.reserve(width, false) {
                let response = hover(ui, area, "debug", "Show Run and Debug");
                p.text(
                    area.left_center() + Vec2::new(15., 0.),
                    Align2::CENTER_CENTER,
                    icons::RUN.to_string(),
                    font(16.),
                    fg,
                );
                label(
                    &p,
                    Rect::from_min_max(
                        area.min + Vec2::new(28., -2.),
                        area.max - Vec2::new(4., 2.),
                    ),
                    &label_text,
                    font(12.),
                    fg,
                );
                if response.clicked() {
                    self.activity = Activity::Run;
                    self.sidebar_visible = true;
                }
            }
        }
        if let Some(book) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.notebook_editor())
            .and_then(|t| t.notebook.as_deref())
        {
            let text = book.status();
            if let Some(area) = strip.reserve(text_width(&p, &text, font(12.)).ceil() + 16., true) {
                let resp = hover(ui, area, "notebook-cell", "Go to Cell");
                p.text(
                    area.center() - Vec2::Y * 2.,
                    Align2::CENTER_CENTER,
                    text,
                    font(12.),
                    fg,
                );
                if resp.clicked() {
                    self.book_action(ui.ctx(), "nb-goto", None);
                }
            }
        } else if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| {
            !t.notebook_editor()
                && !t.welcome
                && !t.settings_ui
                && !t.keybindings_ui
                && t.extension_ui.is_none()
                && t.image.is_none()
                && t.markdown_mode == tabs::MarkdownMode::Source
                && t.webview_html.is_none()
        }) {
            let (tab_size, insert_spaces) = self.indentation();
            let position = position_text(tab, tab_size, self.editor_selection_len);
            let language = Self::language_for(tab);
            let crlf = tab.crlf;
            let encoding = tab.encoding.label();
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
                        self.show_document_picker(picker::DocumentPicker::Language);
                        self.mark_popup_open(ui.ctx());
                    }
                }
            }
            let indent = if insert_spaces {
                format!("Spaces: {}", tab_size)
            } else {
                format!("Tab Size: {}", tab_size)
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
                        "eol" => self.show_document_picker(picker::DocumentPicker::Eol),
                        "encoding" => self.show_document_picker(picker::DocumentPicker::Encoding),
                        _ => self.show_document_picker(picker::DocumentPicker::Indent),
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
                && active_repo.is_some()
                && self.custom_setting("git.blame.statusBarItem.enabled", true)
                && strip.0.width() > 110.
            {
                if let Some(path) = path {
                    let root = self
                        .scm
                        .for_file(&path)
                        .map_or(self.workspace.as_path(), |r| r.root.as_path());
                    let text = self.blame.current(ui.ctx(), root, &path, line);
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
        if let Some(hint) = self.bindings.chord_hint() {
            controls::label(&p, strip.0.shrink2(Vec2::new(8., 0.)), &hint, font(12.), fg);
            return;
        }
        if let Some(text) = self.notices.window_status() {
            let short = text.chars().take(36).collect::<String>();
            if strip.item(
                ui,
                false,
                &format!("{} {}", icons::SYNC, short),
                text,
                "extension-progress",
                fg,
            ) {
                self.notification_center_open = true;
            }
        }
        let mut items: Vec<_> = self.extension_status_items.iter().collect();
        items.sort_by(|(a, x), (b, y)| {
            let right = x["right"] == true;
            let other = y["right"] == true;
            let order = x["priority"]
                .as_f64()
                .unwrap_or(0.)
                .total_cmp(&y["priority"].as_f64().unwrap_or(0.));
            right
                .cmp(&other)
                .then(if right { order } else { order.reverse() })
                .then(a.cmp(b))
        });
        for ((owner, id), item) in items {
            let text = codicon_markup(item["text"].as_str().unwrap_or_default());
            if text.is_empty() || item["visible"] == false {
                continue;
            }
            let width = text_width(&p, &text, font(12.)).ceil() + 16.;
            let Some(rect) = strip.reserve(width, item["right"] == true) else {
                continue;
            };
            let tip = item["tooltip"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| item["name"].as_str())
                .unwrap_or_default();
            let mut color = fg;
            if let Some(key) = item["background"].as_str() {
                let bg = match key {
                    "statusBarItem.errorBackground" => ERROR(),
                    "statusBarItem.warningBackground" => WARNING(),
                    _ => bg,
                };
                p.rect_filled(rect, 2, themed(key, bg));
                color = Color32::WHITE;
            }
            if let Some(value) = item["color"].as_str() {
                color = parse_theme_color(value).unwrap_or_else(|| themed(value, color));
            }
            let response = hover(ui, rect, &format!("status-{owner}-{id}"), tip);
            p.text(
                rect.left_center() + Vec2::new(8., -2.),
                Align2::LEFT_CENTER,
                text,
                font(12.),
                color,
            );
            if response.clicked() && item["clickable"] == true {
                self.extension_host
                    .send_to(owner, &serde_json::json!({"type":"statusClick","id":id}));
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
