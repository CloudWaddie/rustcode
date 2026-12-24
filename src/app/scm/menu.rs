use super::*;

#[derive(Clone)]
pub(super) enum Target {
    Views,
    Actions,
    Sort,
    Commit,
    Initialize,
    File(Entry),
    Group(Group),
    Graph,
    Node(String),
    Filter,
}
pub(super) struct Menu {
    root: Option<PathBuf>,
    anchor: Pos2,
    target: Target,
}

const SEP: controls::MenuItem<'static> = ("", "sep", "", false);
impl VSCodeClone {
    pub(super) fn open_scm_menu(&mut self, ui: &Ui, anchor: Pos2, target: Target) {
        self.mark_popup_open(ui.ctx());
        self.scm.menu = Some(Menu {
            root: self.scm.active().map(|r| r.root.clone()),
            anchor,
            target,
        });
        ui.memory_mut(|m| m.stop_text_input());
    }
    pub(in crate::app) fn draw_scm_overlay(&mut self, ui: &mut Ui, root: Rect) {
        if self.scm.confirm.is_some() {
            self.git_confirm(ui, root);
            return;
        }
        if self.scm.view.branches.is_some() {
            self.draw_git_branch_picker(ui, root);
            return;
        }
        let Some(menu) = self.scm.menu.take() else {
            return;
        };
        let repo = self.scm.active().cloned();
        if menu.root.as_ref() != repo.as_ref().map(|r| &r.root) {
            return;
        }
        let not_busy = self.scm.running.is_none();
        let staged = repo.as_ref().is_some_and(|r| r.staged());
        let changes = repo
            .as_ref()
            .is_some_and(|r| r.entries.iter().any(|e| !e.index()));
        let upstream = repo.as_ref().is_some_and(|r| !r.upstream.is_empty());
        let view = &self.scm.view;
        let list = &view.list;
        let check = |yes| if yes { "✓" } else { "" };
        let mut salt = "scm-actions";
        let folders = self
            .scope
            .folders
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.display().to_string(), format!("init:{i}")))
            .collect::<Vec<_>>();
        let mut items: Vec<controls::MenuItem> = vec![];
        match &menu.target {
            Target::Initialize => {
                for (folder, id) in &folders {
                    items.push((folder, id, "", true));
                }
            }
            Target::Views => {
                salt = "scm-view";
                items.extend([
                    (
                        "Repositories",
                        "repos",
                        check(view.repositories.unwrap_or(self.scm.repos.len() > 1)),
                        true,
                    ),
                    (
                        "Changes",
                        "changes",
                        check(!view.no_changes),
                        !view.no_graph,
                    ),
                    ("Graph", "graph", check(!view.no_graph), !view.no_changes),
                ]);
            }
            Target::File(e) => {
                salt = "scm-file";
                items.extend([
                    ("Open Changes", "open-changes", "", true),
                    ("Open File", "open", "", e.path.is_file()),
                    ("Open File (HEAD)", "head", "", !matches!(e.code, '?' | 'A')),
                    SEP,
                ]);
                if !e.index() {
                    if e.group != Group::Conflict {
                        items.push(("Discard Changes", "discard", "", not_busy));
                    }
                    items.push(("Stage Changes", "index", "", not_busy));
                    if e.code == '?' {
                        items.push(("Add to .gitignore", "ignore", "", not_busy));
                    }
                } else {
                    items.push(("Unstage Changes", "index", "", not_busy));
                }
                items.extend([
                    SEP,
                    ("Open Containing Folder", "folder", "", true),
                    ("Reveal in Explorer View", "reveal", "", true),
                ]);
            }
            Target::Actions => {
                items.extend([
                    (
                        if list.tree {
                            "View as List"
                        } else {
                            "View as Tree"
                        },
                        "tree",
                        "",
                        true,
                    ),
                    ("View & Sort", "sort", "›", true),
                    SEP,
                    ("Pull", "pull", "", not_busy),
                    ("Push", "push", "", not_busy),
                    ("Clone", "clone", "", true),
                    ("Checkout to…", "checkout", "", not_busy),
                    ("Fetch", "fetch", "", not_busy),
                    SEP,
                    ("Commit", "commit-menu", "›", not_busy),
                    ("Commit All", "commit-all", "", not_busy && changes),
                    ("Stage All Changes", "stage-all", "", not_busy && changes),
                    ("Unstage All Changes", "unstage-all", "", not_busy && staged),
                    SEP,
                    (
                        if upstream {
                            "Synchronize Changes"
                        } else {
                            "Publish Branch"
                        },
                        if upstream { "sync" } else { "publish" },
                        "",
                        not_busy,
                    ),
                    ("Create Branch…", "new-branch", "", not_busy),
                    ("Merge…", "merge", "", not_busy),
                    ("Rebase Branch…", "rebase", "", not_busy),
                    ("Stash", "stash", "", not_busy && (staged || changes)),
                    ("Pop Stash", "stash-pop", "", not_busy),
                    SEP,
                    ("Show Git Output", "output", "", true),
                ]);
            }
            Target::Sort => {
                items.extend([
                    (
                        "Path",
                        "by-path",
                        check(list.sort == changes::Sort::Path),
                        true,
                    ),
                    (
                        "Name",
                        "by-name",
                        check(list.sort == changes::Sort::Name),
                        true,
                    ),
                    (
                        "Status",
                        "by-status",
                        check(list.sort == changes::Sort::Status),
                        true,
                    ),
                ]);
            }
            Target::Group(g) => {
                if *g == Group::Index {
                    items.push(("Unstage All Changes", "group-stage", "", not_busy));
                } else {
                    if *g != Group::Conflict {
                        items.push(("Discard All Changes", "discard-all", "", not_busy));
                    }
                    items.push(("Stage All Changes", "group-stage", "", not_busy));
                }
                items.extend([
                    SEP,
                    ("Collapse All", "collapse", "", true),
                    ("Expand All", "expand", "", true),
                ]);
            }
            Target::Commit => {
                salt = "scm-commit";
                items.extend([
                    ("Commit", "commit", "", not_busy),
                    ("Commit (Amend)", "amend", "", not_busy),
                    SEP,
                    ("Commit & Push", "commit-push", "", not_busy),
                    ("Commit & Sync", "commit-sync", "", not_busy),
                ]);
            }
            Target::Node(hash) => {
                items.extend([
                    ("Open Changes", "node-open", "", true),
                    ("Copy Commit ID", "copy-id", "", true),
                    ("Copy Commit Message", "copy-message", "", true),
                    ("Cherry Pick", "cherry", "", not_busy),
                    SEP,
                    (
                        "Create Branch From…",
                        "branch-from",
                        "",
                        not_busy && hash.len() >= 7,
                    ),
                ]);
            }
            Target::Filter => {
                let filter = view.history.filter;
                items.extend([
                    (
                        "Auto",
                        "filter-auto",
                        check(filter == history::Filter::Auto),
                        true,
                    ),
                    (
                        "Current Branch",
                        "filter-branch",
                        check(filter == history::Filter::Current),
                        true,
                    ),
                    (
                        "All Branches",
                        "filter-all",
                        check(filter == history::Filter::All),
                        true,
                    ),
                ]);
            }
            Target::Graph => {
                items.extend([
                    ("Go to Current Commit", "current", "", true),
                    ("Collapse All", "collapse-commits", "", true),
                    SEP,
                    ("Fetch", "fetch", "", not_busy),
                    ("Pull", "pull", "", not_busy),
                    ("Push", "push", "", not_busy),
                    ("Checkout to…", "checkout", "", not_busy),
                ]);
            }
        }
        let Some(action) = controls::context_menu(
            ui,
            root,
            menu.anchor,
            salt,
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            self.scm.menu = Some(menu);
            return;
        };
        if action.is_empty() {
            return;
        }
        if let Some(index) = action
            .strip_prefix("init:")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if let Some(folder) = self.scope.folders.get(index) {
                self.queue_git(&folder.path.clone(), Job::Init);
            }
            return;
        }
        let Some(repo) = repo else {
            return;
        };
        if let Target::File(e) = menu.target {
            match action {
                "open-changes" => self.open_git_diff(e.path.clone(), e.index()),
                "open" => self.open_editor(e.path, false),
                "head" => {
                    self.open_git_snapshot(&repo.root, e.from.as_deref().unwrap_or(&e.path), "HEAD")
                }
                "folder" => Self::open_folder_in_os(e.path.parent().unwrap_or(&repo.root)),
                "reveal" => self.reveal_in_explorer(&e.path),
                "index" => self.change_index(&repo, &e),
                "discard" => self.queue_git(&repo.root, Job::Discard(e)),
                "ignore" => self.queue_git(&repo.root, Job::Ignore(e.path)),
                _ => {}
            }
            return;
        }
        if let Target::Node(hash) = menu.target {
            if let Some(node) = repo.graph.iter().find(|n| n.hash == hash) {
                match action {
                    "node-open" => self.open_commit_review(&repo.root, node),
                    "copy-id" => ui.ctx().copy_text(hash),
                    "copy-message" => ui.ctx().copy_text(node.subject.clone()),
                    "branch-from" => self.create_git_branch(Some(hash)),
                    "cherry" => self.queue_git(&repo.root, Job::CherryPick(hash)),
                    _ => {}
                }
            }
            return;
        }
        let view = &mut self.scm.view;
        match action {
            "changes" => view.no_changes = !view.no_changes,
            "graph" => view.no_graph = !view.no_graph,
            "repos" => {
                view.repositories = Some(!view.repositories.unwrap_or(self.scm.repos.len() > 1))
            }
            "tree" => {
                view.list.tree = !view.list.tree;
                view.list.refresh();
            }
            "sort" => self.open_scm_menu(ui, menu.anchor, Target::Sort),
            "by-status" | "by-name" | "by-path" => {
                view.list.sort = match action {
                    "by-status" => changes::Sort::Status,
                    "by-name" => changes::Sort::Name,
                    _ => changes::Sort::Path,
                };
                view.list.refresh();
            }
            "commit-menu" => self.open_scm_menu(ui, menu.anchor, Target::Commit),
            "commit-push" => self.commit_then(&repo, false, false, Some(operations::After::Push)),
            "commit-sync" => self.commit_then(&repo, false, false, Some(operations::After::Sync)),
            "clone" => self.show_clone(),
            "checkout" => self.open_git_branch_picker(),
            "new-branch" => self.create_git_branch(None),
            "discard-all" => {
                if let Target::Group(g) = menu.target {
                    self.discard_all(&repo, g);
                }
            }
            "group-stage" => {
                if let Target::Group(g) = menu.target {
                    let files = repo
                        .entries
                        .iter()
                        .filter(|e| e.group == g)
                        .cloned()
                        .collect();
                    self.queue_git(
                        &repo.root,
                        if g == Group::Index {
                            Job::Unstage(files)
                        } else {
                            Job::Stage(files)
                        },
                    );
                }
            }
            "collapse" | "expand" => view.list.set_collapsed(action == "collapse"),
            "output" => self.focus_panel(ui.ctx(), 1),
            "collapse-commits" => view.history.opened.clear(),
            "current" => view.history.go_to_head = true,
            "filter-auto" | "filter-branch" | "filter-all" => {
                view.history.filter = match action {
                    "filter-branch" => history::Filter::Current,
                    "filter-all" => history::Filter::All,
                    _ => history::Filter::Auto,
                };
                view.history.go_to_head = true;
                self.git_status_dirty = true;
            }
            _ => self.scm_command(action),
        }
    }

    fn git_confirm(&mut self, ui: &mut Ui, root: Rect) {
        let Some(prompt) = self.scm.confirm.take() else {
            return;
        };
        let width = (root.width() - 40.).clamp(160., 476.);
        let p = ui.painter().clone();
        let message = p.layout(prompt.question.clone(), font(13.), FG(), width - 48.);
        let size = Vec2::new(width, 121. + message.size().y);
        let bounds = Rect::from_center_size(root.center(), size);
        ui.interact(root, ui.scope_id().with("git-confirm"), Sense::click());
        p.rect_filled(root, 0, Color32::from_black_alpha(136));
        controls::popup(&p, bounds);
        p.text(
            bounds.min + Vec2::new(24., 27.),
            Align2::LEFT_CENTER,
            prompt.job.label(),
            bold(16.),
            FG_BRIGHT(),
        );
        p.galley(bounds.min + Vec2::new(24., 52.), message, FG());
        let cancel = rect(bounds.right() - 106., bounds.bottom() - 45., 84., 26.);
        let width = (text_width(&p, prompt.accept, font(13.)) + 26.).max(80.);
        let confirm = rect(cancel.left() - 8. - width, cancel.top(), width, 26.);
        let yes = Self::text_button(ui, confirm, prompt.accept, "git-accept", true);
        let no = Self::text_button(ui, cancel, "Cancel", "git-cancel", false);
        if ui.input(|i| {
            i.key_pressed(Key::Tab)
                || i.key_pressed(Key::ArrowLeft)
                || i.key_pressed(Key::ArrowRight)
        }) {
            self.scm.view.cancel_focus = !self.scm.view.cancel_focus;
        }
        let cancel_focus = self.scm.view.cancel_focus;
        let focus = if cancel_focus { cancel } else { confirm };
        p.rect_stroke(
            focus.expand(2.),
            5,
            Stroke::new(1., controls::focus_border()),
            StrokeKind::Outside,
        );
        let enter = ui.input_mut(|i| controls::take_plain_key(i, Key::Enter));
        if no || ui.input(|i| i.key_pressed(Key::Escape)) || (enter && cancel_focus) {
            return;
        }
        if yes || enter {
            self.launch_git(prompt.root, prompt.job);
        } else {
            self.scm.confirm = Some(prompt);
        }
    }
}
