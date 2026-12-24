use super::*;

#[derive(Default)]
pub(super) struct Branches {
    root: PathBuf,
    purpose: Purpose,
    entries: Vec<Branch>,
    rx: Option<mpsc::Receiver<Result<Vec<Branch>, String>>>,
    create: bool,
    base: Option<String>,
    choose_base: bool,
    detach: bool,
    query: String,
    selected: usize,
    scroll: f32,
    error: String,
    first: bool,
}

struct Branch {
    name: String,
    hash: String,
    remote: bool,
    tag: bool,
    author: String,
    subject: String,
    time: String,
}

fn load(root: &Path) -> Result<Vec<Branch>, String> {
    let data = repository::read(
        root,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)%00%(objectname)%00%(authorname)%00%(subject)%00%(committerdate:relative)%00%(symref)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let data = String::from_utf8_lossy(&data);
    let mut entries = Vec::new();
    for line in data.lines() {
        let mut cols = line.split('\0');
        let Some(full) = cols.next() else {
            continue;
        };
        let remote = full.starts_with("refs/remotes/");
        let tag = full.starts_with("refs/tags/");
        let name = full
            .strip_prefix(if remote {
                "refs/remotes/"
            } else if tag {
                "refs/tags/"
            } else {
                "refs/heads/"
            })
            .unwrap_or(full);
        let (Some(hash), Some(author), Some(subject), Some(time), Some("")) = (
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
        ) else {
            continue;
        };
        entries.push(Branch {
            name: name.into(),
            hash: hash.into(),
            remote,
            tag,
            author: author.into(),
            subject: subject.into(),
            time: time.into(),
        });
    }
    entries.sort_by_key(|b| (b.tag, b.remote));
    Ok(entries)
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Purpose {
    #[default]
    Checkout,
    Rebase,
    Merge,
    CherryPick,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    New,
    From,
    Detach,
    Ref(usize),
}
impl Branches {
    fn choices(&self) -> Vec<Choice> {
        if self.create {
            return vec![];
        }
        let query = self.query.to_lowercase();
        let mut choices = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                b.name
                    .to_lowercase()
                    .contains(query.trim())
                    .then_some(Choice::Ref(i))
            })
            .collect::<Vec<_>>();
        if !self.detach && !self.choose_base && self.purpose == Purpose::Checkout {
            let actions = [Choice::New, Choice::From, Choice::Detach];
            if query.is_empty() {
                choices.splice(0..0, actions);
            } else {
                choices.extend(actions);
            }
        }
        choices
    }
    fn reset(&mut self) {
        self.query.clear();
        self.selected = 0;
        self.scroll = 0.;
        self.error.clear();
        self.first = true;
    }
}
impl VSCodeClone {
    pub(in crate::app) fn open_git_branch_picker(&mut self) {
        if !self.workspace_trusted {
            self.open_trust_editor();
            return;
        }
        let Some(repo) = self.scm.active() else {
            self.notify("Open a Git repository first.");
            return;
        };
        let root = repo.root.clone();
        let (tx, rx) = mpsc::channel();
        self.scm.view.branches = Some(Branches {
            root: root.clone(),
            rx: Some(rx),
            first: true,
            ..Default::default()
        });
        std::thread::spawn(move || {
            let _ = tx.send(load(&root));
        });
    }
    pub(super) fn git_revision_picker(&mut self, action: &str) {
        self.open_git_branch_picker();
        let Some(repo) = self.scm.active().cloned() else {
            return;
        };
        if let Some(picker) = self.scm.view.branches.as_mut() {
            picker.purpose = match action {
                "cherry-pick" => {
                    picker.rx = None;
                    picker.entries = repo
                        .graph
                        .iter()
                        .filter(|n| n.hash != repo.head)
                        .map(|n| Branch {
                            name: format!("{}  {}", n.hash.get(..8).unwrap_or(&n.hash), n.subject),
                            hash: n.hash.clone(),
                            remote: false,
                            tag: false,
                            author: n.author.clone(),
                            subject: n.date.clone(),
                            time: String::new(),
                        })
                        .collect();
                    Purpose::CherryPick
                }
                "merge" => Purpose::Merge,
                _ => Purpose::Rebase,
            };
        }
    }
    pub(super) fn create_git_branch(&mut self, base: Option<String>) {
        self.open_git_branch_picker();
        if let Some(picker) = self.scm.view.branches.as_mut() {
            picker.create = true;
            picker.base = base;
        }
    }

    pub(super) fn draw_git_branch_picker(&mut self, ui: &mut Ui, root: Rect) {
        let Some(mut picker) = self.scm.view.branches.take() else {
            return;
        };
        let id = egui::Id::unique("checkout-git-branch");
        if !self.workspace_trusted || ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.memory_mut(|m| m.surrender_focus(id));
            return;
        }
        if let Some(rx) = picker.rx.take() {
            match rx.try_recv() {
                Ok(Ok(entries)) => picker.entries = entries,
                Ok(Err(error)) => picker.error = error,
                Err(mpsc::TryRecvError::Empty) => {
                    picker.rx = Some(rx);
                    ui.ctx().request_repaint_after(Duration::from_millis(35));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    picker.error = "Could not read Git branches.".into()
                }
            }
        }
        let first = std::mem::take(&mut picker.first);
        let p = ui.painter().clone();
        let options = picker.choices();
        let mut rows = Vec::new();
        let mut total: f32 = 0.;
        for choice in &options {
            let h = if matches!(choice, Choice::Ref(_)) {
                44.
            } else {
                22.
            };
            rows.push((total, h));
            total += h;
        }
        let width = (root.width() - 12.).clamp(100., 602.);
        let height = (total.max(20.0_f32) + 46.).min((root.height() * 0.53).max(90.));
        let panel = rect(
            (root.center().x - width * 0.5).round() + 1.,
            self.picker_top(root, height),
            width,
            height,
        );
        if !first
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| !panel.contains(pos))
            })
        {
            ui.memory_mut(|m| m.surrender_focus(id));
            return;
        }
        ui.interact(root, id.with("sink"), Sense::click());
        controls::popup(&p, panel);
        let field = rect(panel.left() + 7., panel.top() + 7., width - 14., 25.);
        let port = rect(
            field.left(),
            field.bottom() + 6.,
            field.width(),
            height - 40.,
        );
        let hint = if picker.create {
            "Branch name"
        } else if picker.choose_base {
            "Select a branch or tag to create the new branch from"
        } else if picker.detach {
            "Select a branch or tag to checkout detached"
        } else {
            match picker.purpose {
                Purpose::Checkout => "Select a branch or tag to checkout",
                Purpose::Merge => "Select a branch to merge into the current branch",
                Purpose::Rebase => "Select a branch to rebase onto",
                Purpose::CherryPick => "Choose a commit to cherry-pick",
            }
        };
        let enter = !first && ui.input_mut(|i| controls::take_plain_key(i, Key::Enter));
        let next = ui.input_mut(|i| controls::take_plain_key(i, Key::ArrowDown));
        let prev = ui.input_mut(|i| controls::take_plain_key(i, Key::ArrowUp));
        if !ui.memory(|m| m.has_focus(id)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let changed = controls::search_field(
            ui,
            field,
            &mut picker.query,
            id,
            hint,
            6.,
            first,
            &picker.error,
        );
        if first {
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
        if changed {
            picker.selected = 0;
            picker.scroll = 0.;
            picker.error.clear();
        }
        let mut chosen = None;
        if options.is_empty() {
            let info = if !picker.error.is_empty() {
                picker.error.as_str()
            } else if picker.create {
                "Please provide a new branch name (Press 'Enter' to confirm or 'Escape' to cancel)"
            } else if picker.rx.is_some() {
                "Loading…"
            } else {
                "No matching branches or tags"
            };
            label(
                &p,
                port.shrink2(Vec2::new(5., 0.))
                    .translate(Vec2::new(0., -6.)),
                info,
                font(13.),
                if picker.error.is_empty() {
                    FG()
                } else {
                    ERROR()
                },
            );
            if enter && picker.create {
                let name = picker.query.trim().to_owned();
                if name.is_empty()
                    || name.starts_with('-')
                    || name.contains(' ')
                    || name.contains("..")
                {
                    picker.error = "Please provide a valid branch name.".into();
                } else if picker
                    .entries
                    .iter()
                    .any(|b| !b.tag && !b.remote && b.name == name)
                {
                    picker.error = "A branch with this name already exists.".into();
                } else {
                    self.queue_git(
                        &picker.root,
                        Job::Branch {
                            name,
                            create: true,
                            base: picker.base,
                        },
                    );
                    ui.memory_mut(|m| m.surrender_focus(id));
                    return;
                }
            }
        } else {
            let n = options.len();
            picker.selected = picker.selected.min(n - 1);
            if next {
                picker.selected = (picker.selected + 1) % n;
            } else if prev {
                picker.selected = (picker.selected + n - 1) % n;
            }
            if next || prev {
                let (top, h) = rows[picker.selected];
                picker.scroll = picker.scroll.max(top + h - port.height()).min(top);
            }
            scroll(ui, port, &mut picker.scroll, total);
            if enter {
                if changed {
                    chosen = picker.choices().first().copied();
                } else {
                    chosen = Some(options[picker.selected]);
                }
            }
            let p = p.with_clip_rect(port);
            let mut last_group = None;
            for (index, choice) in options.iter().copied().enumerate() {
                let (top, h) = rows[index];
                let row = rect(
                    port.left(),
                    port.top() + top - picker.scroll.round(),
                    port.width(),
                    h,
                );
                let group = if picker.purpose == Purpose::CherryPick {
                    Some("commits")
                } else if let Choice::Ref(i) = choice {
                    let b = &picker.entries[i];
                    Some(if b.tag {
                        "tags"
                    } else if b.remote {
                        "remote branches"
                    } else {
                        "branches"
                    })
                } else {
                    None
                };
                let header = group.is_some() && group != last_group;
                last_group = group;
                if !row.intersects(port) {
                    continue;
                }
                let resp = ui.interact(row.intersect(port), id.with(index), Sense::click());
                let selected = index == picker.selected;
                let fg = if selected { Color32::WHITE } else { FG() };
                let dim = if selected { Color32::WHITE } else { FG_DIM() };
                if selected || resp.hovered() {
                    p.rect_filled(row, 4, if selected { BUTTON() } else { HOVER() });
                } else if header && index != 0 {
                    p.line_segment([row.left_top(), row.right_top()], Stroke::new(1., BORDER()));
                }
                if resp.clicked() {
                    chosen = Some(choice);
                }
                let (icon, title) = match choice {
                    Choice::New => (icons::ADD, "Create new branch..."),
                    Choice::From => (icons::ADD, "Create new branch from..."),
                    Choice::Detach => ('\u{eafd}', "Checkout detached..."),
                    Choice::Ref(i) => {
                        let b = &picker.entries[i];
                        let time = if b.time.contains("second") {
                            "now"
                        } else {
                            &b.time
                        };
                        let detail = format!(
                            "{} • {} • {}",
                            b.author,
                            b.hash.get(..7).unwrap_or(&b.hash),
                            b.subject
                        );
                        let left = row.left() + 35. + text_width(&p, &b.name, font(13.));
                        label(
                            &p,
                            rect(left, row.top(), row.right() - left - 95., 22.),
                            time,
                            font(12.),
                            dim,
                        );
                        label(
                            &p,
                            rect(row.left() + 9., row.top() + 21., row.width() - 20., 21.),
                            &detail,
                            font(13.),
                            dim,
                        );
                        if header {
                            p.text(
                                row.right_center() - Vec2::new(5., 0.),
                                Align2::RIGHT_CENTER,
                                group.unwrap_or_default(),
                                font(11.),
                                dim,
                            );
                        }
                        (
                            if b.tag {
                                '\u{ea66}'
                            } else {
                                icons::SOURCE_CONTROL
                            },
                            b.name.as_str(),
                        )
                    }
                };
                p.text(
                    row.min + Vec2::new(16., 10.),
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(16.),
                    fg,
                );
                label(
                    &p,
                    rect(row.left() + 29., row.top() - 1., row.width() - 45., 22.),
                    title,
                    font(13.),
                    fg,
                );
            }
            scrollbar(ui, id.with("scroll"), port, total, &mut picker.scroll);
        }
        if let Some(choice) = chosen {
            match choice {
                Choice::New => {
                    picker.create = true;
                    picker.reset();
                }
                Choice::From => {
                    picker.choose_base = true;
                    picker.reset();
                }
                Choice::Detach => {
                    picker.detach = true;
                    picker.reset();
                }
                Choice::Ref(i) => {
                    let branch = &picker.entries[i];
                    if picker.choose_base {
                        picker.base = Some(branch.hash.clone());
                        picker.create = true;
                        picker.reset();
                    } else {
                        let job = if picker.purpose == Purpose::Rebase {
                            Job::Rebase(branch.name.clone())
                        } else if picker.purpose == Purpose::Merge {
                            Job::Merge(branch.name.clone())
                        } else if picker.purpose == Purpose::CherryPick {
                            Job::CherryPick(branch.hash.clone())
                        } else if picker.detach || branch.tag {
                            Job::Detach(branch.hash.clone())
                        } else if branch.remote {
                            Job::Track(branch.name.clone())
                        } else {
                            Job::Branch {
                                name: branch.name.clone(),
                                create: false,
                                base: None,
                            }
                        };
                        self.queue_git(&picker.root, job);
                        ui.memory_mut(|m| m.surrender_focus(id));
                        return;
                    }
                }
            }
        }
        self.scm.view.branches = Some(picker);
    }
}
