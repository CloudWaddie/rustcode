use super::*;

#[derive(Default)]
pub(super) struct View {
    pub want_focus: bool,
    pub focus_list: bool,
    pub list: changes::List,
    pub changes_hidden: bool,
    pub graph_hidden: bool,
    pub no_graph: bool,
    pub no_changes: bool,
    pub repositories: Option<bool>,
    pub repositories_collapsed: bool,
    pub repositories_scroll: f32,
    pub ratio: Option<f32>,
    pub history: history::History,
    pub cancel_focus: bool,
    pub branches: Option<branches::Branches>,
}

impl VSCodeClone {
    pub(in crate::app) fn focus_source_control(&mut self, ctx: &egui::Context) {
        ctx.memory_mut(|memory| memory.stop_text_input());
        self.sidebar_visible = true;
        self.activity = Activity::SourceControl;
        self.explorer.focused = false;
        self.editor_focused = false;
        self.terminal_focused = false;
        self.scm.focus_message();
        self.git_status_dirty = true;
    }

    pub(in crate::app) fn scm_keys(&mut self, ctx: &egui::Context) -> bool {
        if !self.sidebar_visible || self.activity != Activity::SourceControl {
            return false;
        }
        let Some(repo) = self.scm.active().cloned() else {
            return false;
        };
        let id = commit_id(&repo.root);
        let keys = controls::key_modifiers(ctx);
        if ctx.memory(|m| m.has_focus(id)) {
            if keys.command && ctx.input_mut(|i| i.consume_key(keys, Key::Enter)) {
                self.start_commit(&repo, false, false);
                return true;
            }
            let down = keys.is_none()
                && ctx.input(|i| i.key_pressed(Key::ArrowDown))
                && self
                    .scm
                    .messages
                    .get(&repo.root)
                    .is_none_or(|s| !s.contains('\n'));
            if down || ctx.input_mut(|i| controls::take_plain_key(i, Key::Escape)) {
                ctx.memory_mut(|m| m.surrender_focus(id));
                if down {
                    self.scm.view.focus_list = true;
                    self.scm.view.list.first();
                } else {
                    self.editor_focused = true;
                    self.editor_cursor_restore = true;
                }
                return true;
            }
            if !keys.command
                || ctx.input(|i| {
                    [
                        Key::A,
                        Key::C,
                        Key::X,
                        Key::V,
                        Key::Z,
                        Key::Y,
                        Key::ArrowLeft,
                        Key::ArrowRight,
                        Key::Home,
                        Key::End,
                    ]
                    .iter()
                    .any(|&key| i.key_pressed(key))
                })
            {
                return true;
            }
        }
        if ctx.input(|i| i.pointer.any_pressed())
            || self.editor_focused
            || self.terminal_focused
            || ctx.egui_wants_keyboard_input()
        {
            self.scm.view.focus_list = false;
            self.scm.view.history.focused = false;
        }
        if self.scm.view.focus_list {
            self.change_keys(ctx, &repo)
        } else if self.scm.view.history.focused {
            self.history_keys(ctx, &repo)
        } else {
            false
        }
    }

    pub(in crate::app) fn draw_source_control_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let (x, y, w) = (rect.left(), rect.top(), rect.width());
        label(
            &p,
            super::rect(x + 13., y, w - 46., 34.),
            "Source Control",
            bold(12.),
            FG(),
        );
        let Some(repo) = self.scm.active().cloned() else {
            self.scm_welcome(ui, rect);
            return;
        };
        let at = Pos2::new(rect.right() - 16., y + 17.);
        if tool_button(
            ui,
            at,
            icons::ELLIPSIS,
            "Views and More Actions",
            false,
            true,
        ) {
            self.open_scm_menu(ui, at + Vec2::new(-11., 11.), Target::Views);
        }
        let mut top = y + 34.;
        if self
            .scm
            .view
            .repositories
            .unwrap_or(self.scm.repos.len() > 1)
        {
            top = self.repository_list(ui, rect, top);
        }
        let bottom = rect.bottom();
        let height = (bottom - top).max(0.);
        let view = &self.scm.view;
        let split = !(view.no_changes || view.no_graph || view.changes_hidden || view.graph_hidden);
        let graph_y = if view.no_changes {
            top
        } else if view.no_graph {
            bottom
        } else if view.changes_hidden {
            top + 26.
        } else if view.graph_hidden {
            bottom - 26.
        } else {
            let initial = view
                .ratio
                .map_or(top + height * 0.5 - 0.5, |ratio| top + height * ratio);
            initial.max(top + 136.).min(bottom - 48.).round()
        };
        if !view.no_changes {
            self.changes_view(ui, super::rect(x, top, w, graph_y - top), &repo);
        }
        if !self.scm.view.no_graph {
            if !self.scm.view.no_changes {
                p.line_segment(
                    [
                        Pos2::new(x + 9., graph_y - 0.5),
                        Pos2::new(rect.right() - 9., graph_y - 0.5),
                    ],
                    Stroke::new(1., BORDER()),
                );
            }
            self.history_view(ui, super::rect(x, graph_y, w, bottom - graph_y), &repo);
        }
        if split && height > 184. {
            let sash = super::rect(x + 8., graph_y - 3., w - 16., 6.);
            let response = ui
                .interact(
                    sash,
                    ui.scope_id().with("scm-sash"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeVertical);
            if response.hovered() || response.dragged() {
                p.rect_filled(sash.shrink2(Vec2::new(0., 1.)), 0, ACCENT());
            }
            if response.double_clicked() {
                self.scm.view.ratio = None;
            } else if response.dragged()
                && let Some(pointer) = response.interact_pointer_pos()
            {
                self.scm.view.ratio = Some(((pointer.y - top) / height).clamp(0., 1.));
            }
        }
    }

    fn repository_list(&mut self, ui: &mut Ui, r: Rect, top: f32) -> f32 {
        let head = rect(r.left(), top, r.width(), 26.);
        let collapsed = self.scm.view.repositories_collapsed;
        if header(ui, head, "Repositories", collapsed) {
            self.scm.view.repositories_collapsed = !collapsed;
        }
        if collapsed {
            return head.bottom();
        }
        let total = ROW * self.scm.repos.len() as f32;
        let port = rect(
            r.left() + 5.,
            top + 26.,
            r.width() - 10.,
            total.min(ROW * 4.).min(r.height() * 0.2),
        );
        scroll(ui, port, &mut self.scm.view.repositories_scroll, total);
        let p = ui.painter().with_clip_rect(port);
        let mut selected = None;
        for (index, repo) in self.scm.repos.iter().enumerate() {
            let bounds = rect(
                port.left(),
                port.top() + ROW * index as f32 - self.scm.view.repositories_scroll,
                port.width(),
                ROW,
            );
            if !bounds.intersects(port) {
                continue;
            }
            let response = ui
                .interact(
                    bounds.intersect(port),
                    ui.scope_id().with(("repository", &repo.root)),
                    Sense::click(),
                )
                .on_hover_text(repo.root.display().to_string());
            if response.clicked() {
                selected = Some(repo.root.clone());
            }
            if Some(&repo.root) == self.scm.selected.as_ref() {
                p.rect_filled(bounds, 4, ACTIVE());
            } else if response.hovered() {
                p.rect_filled(bounds, 4, HOVER());
            }
            let count = badge(
                &p,
                bounds.right() - 16.,
                bounds.center().y,
                repo.entries.len(),
            );
            p.text(
                bounds.left_center() + Vec2::new(15., 0.),
                Align2::CENTER_CENTER,
                "\u{ea62}",
                font(16.),
                FG_DIM(),
            );
            let name = repo.root.file_name().unwrap_or_default().to_string_lossy();
            label(
                &p,
                rect(
                    bounds.left() + 28.,
                    bounds.top(),
                    bounds.width() - 56. - count,
                    ROW,
                ),
                &name,
                font(13.),
                FG(),
            );
            let x = bounds.left() + 34. + text_width(&p, &name, font(13.));
            label(
                &p,
                rect(x, bounds.top(), bounds.right() - x - 15. - count, ROW),
                &repo.branch_label(),
                font(12.),
                FG_DIM(),
            );
        }
        scrollbar(
            ui,
            ui.scope_id().with("repos-scroll"),
            port,
            total,
            &mut self.scm.view.repositories_scroll,
        );
        if let Some(root) = selected {
            self.scm.selected = Some(root);
            self.scm.focus_message();
            self.scm.view.history = Default::default();
            self.scm.view.list = Default::default();
        }
        port.bottom() + 5.
    }

    fn scm_welcome(&mut self, ui: &mut Ui, r: Rect) {
        let (x, w) = (r.left() + 21., r.width() - 42.);
        let mut y = r.top() + 46.;
        let button = |ui: &mut Ui, y: f32, title: &str| {
            Self::text_button(ui, rect(x, y, w, 26.), title, title, true)
        };
        let message =
            |ui: &mut Ui, y: f32, s: &str| explorer::prompt(ui, x, y, w, s, "", "").0 + 14.;
        if self.scope.is_empty() {
            y = message(ui, y, "You have not yet opened a folder.");
            if button(ui, y, "Open Folder") {
                self.open_folder_picker();
            }
            y = message(ui, y + 39., "You can clone a repository locally.");
            if button(ui, y, "Clone Repository") {
                self.show_clone();
            }
        } else if !self.workspace_trusted {
            y = message(
                ui,
                y,
                "None of the registered source control providers work in Restricted Mode.",
            );
            if button(ui, y, "Manage Workspace Trust") {
                self.open_trust_editor();
            }
        } else if !self.custom_setting("git.enabled", true) {
            y = message(ui, y, "Git is disabled in Settings.");
            if button(ui, y, "Open Settings") {
                self.open_settings();
            }
        } else if let Some(error) = self.scm.scan_error.clone() {
            y = message(ui, y, &error);
            if button(ui, y, "Refresh") {
                self.git_status_dirty = true;
            }
        } else if self.scm.scan.is_some() || self.scm.last_scan.is_none() {
            message(ui, y, "Scanning folder for Git repositories…");
        } else {
            y = message(
                ui,
                y,
                "The folder currently open doesn't have a Git repository. You can initialize a repository which will enable source control features powered by Git.",
            );
            if button(ui, y, "Initialize Repository") {
                if self.scope.multi() {
                    self.open_scm_menu(ui, Pos2::new(x, y + 26.), Target::Initialize);
                } else {
                    self.queue_git(&self.workspace.clone(), Job::Init);
                }
            }
            let (end, docs) = explorer::prompt(
                ui,
                x,
                y + 39.,
                w,
                "To learn more about how to use Git and source control in VS Code",
                "read our docs.",
                "",
            );
            if docs {
                ui.ctx().open_url(egui::OpenUrl::new_tab(
                    "https://code.visualstudio.com/docs/sourcecontrol/overview",
                ));
            }
            y = message(
                ui,
                end + 12.,
                "You can also clone a Git repository and start working with its files.",
            );
            if button(ui, y, "Clone Repository") {
                self.show_clone();
            }
        }
    }
}

pub(super) fn header(ui: &mut Ui, bounds: Rect, title: &str, closed: bool) -> bool {
    let response = ui.interact(
        bounds,
        ui.scope_id().with(("scm-heading", title)),
        Sense::click(),
    );
    let p = ui.painter();
    p.text(
        bounds.left_center() + Vec2::new(19., 0.),
        Align2::CENTER_CENTER,
        if closed {
            icons::CHEVRON_RIGHT
        } else {
            icons::CHEVRON_DOWN
        }
        .to_string(),
        font(14.),
        FG(),
    );
    label(
        p,
        Rect::from_min_max(bounds.min + Vec2::new(29., 0.), bounds.max),
        title,
        bold(12.),
        FG(),
    );
    response.clicked()
}

pub(super) fn badge(p: &egui::Painter, x: f32, y: f32, count: usize) -> f32 {
    let text = count.to_string();
    let width = (text_width(p, &text, font(11.)) + 11.).max(18.);
    let badge = Rect::from_center_size(Pos2::new(x + 9. - width / 2., y), Vec2::new(width, 18.));
    p.rect_filled(badge, 10, BADGE());
    p.text(
        badge.center(),
        Align2::CENTER_CENTER,
        text,
        font(11.),
        Color32::WHITE,
    );
    width
}
