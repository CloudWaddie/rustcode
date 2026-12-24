use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Section(Group, usize),
    Directory(Group, PathBuf, usize),
    File(usize, usize),
}

#[derive(Default)]
pub(super) struct List {
    pub tree: bool,
    pub sort: Sort,
    closed: HashSet<(Group, PathBuf)>,
    offset: f32,
    selected: Option<usize>,
    reveal: bool,
    anchor: Option<usize>,
    selection: HashSet<(Group, PathBuf)>,
    source: Option<Arc<Repository>>,
    rows: Vec<Row>,
}

#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub(super) enum Sort {
    #[default]
    Path,
    Name,
    Status,
}

impl Group {
    pub(in crate::app) fn title(self) -> &'static str {
        match self {
            Group::Conflict => "Merge Changes",
            Group::Index => "Staged Changes",
            Group::Working => "Changes",
            Group::Untracked => "Untracked Changes",
        }
    }
}
fn key(e: &Entry) -> (Group, PathBuf) {
    (e.group, e.path.clone())
}

#[derive(Default)]
struct Folder {
    sub: BTreeMap<PathBuf, Folder>,
    files: Vec<usize>,
}
impl Folder {
    fn flatten(
        &self,
        group: Group,
        level: usize,
        closed: &HashSet<(Group, PathBuf)>,
        rows: &mut Vec<Row>,
    ) {
        for (path, directory) in &self.sub {
            rows.push(Row::Directory(group, path.clone(), level));
            if !closed.contains(&(group, path.clone())) {
                directory.flatten(group, level + 1, closed, rows);
            }
        }
        rows.extend(self.files.iter().map(|i| Row::File(*i, level)));
    }
}

impl List {
    pub fn first(&mut self) {
        self.selected = Some(0);
        self.reveal = true;
        self.selection.clear();
        self.anchor = None;
    }
    pub fn refresh(&mut self) {
        self.source = None;
    }
    fn update(&mut self, repo: &Arc<Repository>) {
        if self.source.as_ref().is_some_and(|r| Arc::ptr_eq(repo, r)) {
            return;
        }
        if self.source.as_ref().is_some_and(|r| r.root != repo.root) {
            self.selection.clear();
            self.selected = None;
            self.anchor = None;
            self.offset = 0.;
        }
        let was = self
            .selected
            .and_then(|i| self.rows.get(i))
            .and_then(|row| match row {
                Row::File(i, _) => self.source.as_ref()?.entries.get(*i).map(key),
                _ => None,
            });
        self.rows.clear();
        for group in [
            Group::Conflict,
            Group::Index,
            Group::Working,
            Group::Untracked,
        ] {
            let mut files = repo
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| (e.group == group).then_some(i))
                .collect::<Vec<_>>();
            if files.is_empty() {
                continue;
            }
            self.rows.push(Row::Section(group, files.len()));
            if self.closed.contains(&(group, PathBuf::new())) {
                continue;
            }
            match self.sort {
                Sort::Path => {}
                Sort::Name => files.sort_by_cached_key(|&i| {
                    repo.entries[i]
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                }),
                Sort::Status => files.sort_by_key(|&i| repo.entries[i].badge()),
            }
            if self.tree {
                let mut tree = Folder::default();
                for index in files {
                    let mut branch = &mut tree;
                    let mut dir = PathBuf::new();
                    if let Some(parent) = repo.entries[index]
                        .path
                        .parent()
                        .and_then(|d| d.strip_prefix(&repo.root).ok())
                    {
                        for component in parent.components() {
                            dir.push(component);
                            branch = branch.sub.entry(dir.clone()).or_default();
                        }
                    }
                    branch.files.push(index);
                }
                tree.flatten(group, 0, &self.closed, &mut self.rows);
            } else {
                self.rows
                    .extend(files.into_iter().map(|index| Row::File(index, 0)));
            }
        }
        if let Some(old)=was && let Some(index)=self.rows.iter().position(|row|matches!(row,Row::File(i,_) if repo.entries[*i].group==old.0 && repo.entries[*i].path==old.1)){
            self.selected=Some(index);
        }
        self.selected = self
            .selected
            .map(|i| i.min(self.rows.len().saturating_sub(1)));
        self.anchor = self.selected;
        self.selection.retain(|(group, path)| {
            repo.entries
                .iter()
                .any(|e| &e.path == path && e.group == *group)
        });
        self.source = Some(Arc::clone(repo));
    }
    fn toggle(&mut self, group: Group, path: PathBuf, close: Option<bool>) {
        let k = (group, path);
        if close.unwrap_or(!self.closed.contains(&k)) {
            self.closed.insert(k);
        } else {
            self.closed.remove(&k);
        }
        self.refresh();
    }
    fn select(&mut self, index: usize, repo: &Repository, add: bool, shift: bool) {
        if !add {
            self.selection.clear();
        }
        let start = if shift {
            self.anchor.unwrap_or(index)
        } else {
            self.anchor = Some(index);
            index
        };
        for row in self
            .rows
            .get(start.min(index)..=start.max(index))
            .unwrap_or_default()
        {
            if let Row::File(i, _) = row {
                let k = key(&repo.entries[*i]);
                if add && !shift && self.selection.contains(&k) {
                    self.selection.remove(&k);
                } else {
                    self.selection.insert(k);
                }
            }
        }
        self.selected = Some(index);
        self.reveal = true;
    }
    pub fn selected_entries(&self, repo: &Repository, e: &Entry) -> Vec<Entry> {
        if !self.selection.contains(&key(e)) {
            return vec![e.clone()];
        }
        repo.entries
            .iter()
            .filter(|f| f.index() == e.index() && self.selection.contains(&key(f)))
            .cloned()
            .collect()
    }
}

impl VSCodeClone {
    pub(super) fn change_keys(&mut self, ctx: &egui::Context, repo: &Arc<Repository>) -> bool {
        let mods = controls::key_modifiers(ctx);
        let list = &mut self.scm.view.list;
        list.update(repo);
        let i = list.selected.unwrap_or(0);
        let mut index = None;
        let input = |key| ctx.input(|input| input.key_pressed(key));
        if mods.command && input(Key::A) {
            list.selection = repo.entries.iter().map(key).collect();
        } else if mods.command {
            return false;
        } else if input(Key::ArrowUp) && i == 0 {
            self.scm.focus_message();
        } else if input(Key::ArrowUp) {
            index = Some(i - 1);
        } else if input(Key::ArrowDown) {
            index = Some(i + 1);
        } else if input(Key::Home) {
            index = Some(0);
        } else if input(Key::End) {
            index = Some(list.rows.len().saturating_sub(1));
        } else if input(Key::Escape) {
            self.scm.view.focus_list = false;
            self.editor_focused = true;
            self.editor_cursor_restore = true;
            return true;
        } else if let Some(row) = list.rows.get(i).cloned() {
            let collapse = if input(Key::ArrowLeft) {
                Some(true)
            } else if input(Key::ArrowRight) {
                Some(false)
            } else {
                None
            };
            match row {
                Row::File(file, _) => {
                    let e = &repo.entries[file];
                    if input(Key::Enter) || input(Key::Space) {
                        self.open_change(e, !mods.alt, input(Key::Space));
                    } else if input(Key::Delete) && !e.index() {
                        self.queue_git(&repo.root, Job::Discard(e.clone()));
                    } else if input(Key::ArrowLeft) {
                        let group = e.group;
                        index = list.rows[..i]
                            .iter()
                            .rposition(|row| matches!(row,Row::Section(g,_) if *g==group));
                    } else {
                        return false;
                    }
                }
                Row::Section(g, _) | Row::Directory(g, _, _)
                    if collapse.is_some() || input(Key::Space) || input(Key::Enter) =>
                {
                    let path = if let Row::Directory(_, p, _) = row {
                        p
                    } else {
                        PathBuf::new()
                    };
                    self.scm.view.list.toggle(g, path, collapse);
                }
                _ => return false,
            }
        } else {
            return false;
        }
        if let Some(index) = index {
            let list = &mut self.scm.view.list;
            let last = list.rows.len().saturating_sub(1);
            list.select(index.min(last), repo, false, mods.shift);
            if let Some(Row::File(id, _)) = list.rows.get(index).cloned() {
                self.open_change(&repo.entries[id], true, true);
            }
        }
        true
    }

    pub(super) fn open_change(&mut self, e: &Entry, preview: bool, stay: bool) {
        if (e.code == '?'
            || e.group == Group::Conflict
            || !self.custom_setting("git.openDiffOnClick", true))
            && e.path.is_file()
        {
            self.open_editor(e.path.clone(), preview);
        } else {
            self.open_git_diff(e.path.clone(), e.index());
            if !preview && let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.preview = false;
            }
        }
        self.scm.view.focus_list = stay;
        self.editor_focused = !stay;
        self.editor_focus_request = !stay;
        self.terminal_focused = false;
    }

    pub(super) fn change_index(&mut self, repo: &Repository, e: &Entry) {
        let entries = self.scm.view.list.selected_entries(repo, e);
        self.queue_git(
            &repo.root,
            if e.index() {
                Job::Unstage(entries)
            } else {
                Job::Stage(entries)
            },
        );
    }

    pub(super) fn changes_view(&mut self, ui: &mut Ui, r: Rect, repo: &Arc<Repository>) {
        let (x, y, w, end) = (r.left(), r.top(), r.width(), r.right());
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let closed = self.scm.view.changes_hidden;
        if view::header(ui, rect(x, y, w - 80., 26.), "Changes", closed) {
            self.scm.view.changes_hidden = !closed;
        }
        let enabled = self.scm.running.is_none();
        let at = |dx| Pos2::new(end - dx, y + 13.);
        if w > 175.
            && tool_button(
                ui,
                at(67.),
                icons::CHECK,
                "Commit (Ctrl+Enter)",
                false,
                enabled,
            )
        {
            self.start_commit(repo, false, false);
        }
        if tool_button(ui, at(43.), icons::REFRESH, "Refresh", false, true) {
            self.git_status_dirty = true;
        }
        if tool_button(ui, at(19.), icons::ELLIPSIS, "More Actions", false, true) {
            self.open_scm_menu(ui, at(30.) + Vec2::new(0., 11.), Target::Actions);
        }
        if closed || r.height() < 58. {
            return;
        }
        let field_top = y + 31.;
        let top = self.commit_box(
            ui,
            repo,
            rect(x + 13., field_top, w - 26., r.bottom() - field_top),
        );
        let port = rect(x + 5., top, w - 10., r.bottom() - top - 1.);
        if !port.is_positive() {
            return;
        }
        let p = p.with_clip_rect(port);
        let list = &mut self.scm.view.list;
        list.update(repo);
        let total = ROW * list.rows.len() as f32;
        if std::mem::take(&mut list.reveal)
            && let Some(index) = list.selected
        {
            let top = ROW * index as f32;
            list.offset = list.offset.min(top).max(top + ROW - port.height());
        }
        scroll(ui, port, &mut list.offset, total);
        let offset = list.offset;
        let start = (offset / ROW) as usize;
        let count = (port.height() / ROW).ceil() as usize + 1;
        for index in start..(start + count).min(list.rows.len()) {
            let row = self.scm.view.list.rows[index].clone();
            let bounds = rect(
                port.left(),
                port.top() + index as f32 * ROW - offset.round(),
                port.width(),
                ROW,
            );
            if !bounds.intersects(port) {
                continue;
            }
            let id = ui.scope_id().with(("scm-change", index));
            let resp = ui.interact(bounds.intersect(port), id, Sense::click());
            let hover = ui.rect_contains_pointer(bounds.intersect(port));
            let list = &self.scm.view.list;
            let current = list.selected == Some(index);
            let selected = match &row {
                Row::File(i, _) => list.selection.contains(&key(&repo.entries[*i])),
                _ => current,
            };
            if selected || hover {
                p.rect_filled(
                    bounds,
                    4,
                    if selected {
                        ACTIVE()
                    } else {
                        mix(BG(), FG(), 0.08)
                    },
                );
            }
            if current && self.scm.view.focus_list {
                p.rect_stroke(
                    bounds,
                    4,
                    Stroke::new(1., controls::focus_border()),
                    StrokeKind::Inside,
                );
            }
            let clicked = resp.clicked();
            if clicked || resp.secondary_clicked() {
                self.scm.view.focus_list = true;
                self.editor_focused = false;
                self.editor_focus_request = false;
                self.terminal_focused = false;
                ui.memory_mut(|m| m.stop_text_input());
                if clicked || !selected {
                    let mods = ui.input(|i| i.modifiers);
                    self.scm
                        .view
                        .list
                        .select(index, repo, mods.command, mods.shift);
                }
            }
            let mid = bounds.center().y;
            match row {
                Row::Section(group, count) => {
                    let closed = self.scm.view.list.closed.contains(&(group, PathBuf::new()));
                    let icon = if closed {
                        icons::CHEVRON_RIGHT
                    } else {
                        icons::CHEVRON_DOWN
                    };
                    p.text(
                        Pos2::new(x + 24., mid),
                        Align2::CENTER_CENTER,
                        icon.to_string(),
                        font(14.),
                        FG(),
                    );
                    let badge = view::badge(&p, end - 21., mid, count);
                    let mut right = end - 19. - badge;
                    if hover && group != Group::Conflict {
                        let staged = group == Group::Index;
                        let (icon, title) = if staged {
                            (REMOVE, "Unstage All Changes")
                        } else {
                            (icons::ADD, "Stage All Changes")
                        };
                        if action(ui, &p, port, id, right - 8., mid, icon, title) {
                            let items = repo
                                .entries
                                .iter()
                                .filter(|e| e.group == group)
                                .cloned()
                                .collect();
                            self.queue_git(
                                &repo.root,
                                if staged {
                                    Job::Unstage(items)
                                } else {
                                    Job::Stage(items)
                                },
                            );
                        }
                        right -= 22.;
                        if !staged {
                            if action(
                                ui,
                                &p,
                                port,
                                id,
                                right - 8.,
                                mid,
                                icons::DISCARD,
                                "Discard All Changes",
                            ) {
                                self.discard_all(repo, group);
                            }
                            right -= 22.;
                        }
                        if action(
                            ui,
                            &p,
                            port,
                            id,
                            right - 8.,
                            mid,
                            '\u{ec23}',
                            "Open All Changes",
                        ) {
                            self.open_change_group(repo, Some(group));
                        }
                        right -= 22.;
                    }
                    label(
                        &p,
                        rect(x + 35., mid - 12., right - x - 35., ROW),
                        group.title(),
                        font(13.),
                        FG(),
                    );
                    if clicked {
                        self.scm.view.list.toggle(group, PathBuf::new(), None);
                    }
                    if resp.secondary_clicked() {
                        self.open_scm_menu(
                            ui,
                            resp.interact_pointer_pos().unwrap_or(bounds.center()),
                            Target::Group(group),
                        );
                    }
                }
                Row::Directory(group, path, level) => {
                    let closed = self.scm.view.list.closed.contains(&(group, path.clone()));
                    let icon = if closed {
                        icons::CHEVRON_RIGHT
                    } else {
                        icons::CHEVRON_DOWN
                    };
                    let left = x + 30. + level as f32 * 10.;
                    p.text(
                        Pos2::new(left, mid),
                        Align2::CENTER_CENTER,
                        icon.to_string(),
                        font(14.),
                        FG(),
                    );
                    label(
                        &p,
                        rect(left + 12., mid - 12., end - left - 22., ROW),
                        &path.file_name().unwrap_or_default().to_string_lossy(),
                        font(13.),
                        FG(),
                    );
                    if clicked {
                        self.scm.view.list.toggle(group, path, None);
                    }
                }
                Row::File(i, level) => {
                    let e = &repo.entries[i];
                    let mut right = end - 33.;
                    if hover {
                        let (icon, title) = if e.index() {
                            (REMOVE, "Unstage Changes")
                        } else {
                            (icons::ADD, "Stage Changes")
                        };
                        if action(ui, &p, port, id, right - 11., mid, icon, title) {
                            self.change_index(repo, e);
                        }
                        right -= 22.;
                        if !e.index() && e.group != Group::Conflict {
                            if action(
                                ui,
                                &p,
                                port,
                                id,
                                right - 11.,
                                mid,
                                icons::DISCARD,
                                "Discard Changes",
                            ) {
                                self.queue_git(&repo.root, Job::Discard(e.clone()));
                            }
                            right -= 23.;
                        }
                        if e.code != 'D' {
                            if action(
                                ui,
                                &p,
                                port,
                                id,
                                right - 11.,
                                mid,
                                icons::GO_TO_FILE,
                                "Open File",
                            ) {
                                self.open_editor(e.path.clone(), false);
                            }
                            right -= 22.;
                        }
                    }
                    self.entry_label(
                        &p,
                        &repo.root,
                        e,
                        x + 31. + level as f32 * 10.,
                        mid,
                        right,
                        end - 21.,
                        !self.scm.view.list.tree,
                    );
                    if clicked && !ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                        self.open_change(e, !resp.double_clicked(), !resp.double_clicked());
                    }
                    if resp.secondary_clicked() {
                        self.open_scm_menu(
                            ui,
                            resp.interact_pointer_pos().unwrap_or(bounds.center()),
                            Target::File(e.clone()),
                        );
                    }
                    let hint = if let Some(old) = &e.from {
                        format!("{} → {} • {}", old.display(), e.path.display(), e.label())
                    } else {
                        format!("{} • {}", e.path.display(), e.label())
                    };
                    resp.on_hover_text(hint);
                }
            }
        }
        scrollbar(
            ui,
            ui.scope_id().with("scm-changes-scroll"),
            port,
            total,
            &mut self.scm.view.list.offset,
        );
    }

    pub(in crate::app) fn entry_label(
        &self,
        p: &egui::Painter,
        root: &Path,
        e: &Entry,
        x: f32,
        y: f32,
        right: f32,
        badge: f32,
        show_folder: bool,
    ) {
        let name = e
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace(['\r', '\n'], " ");
        let folder = e
            .path
            .strip_prefix(root)
            .unwrap_or(&e.path)
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_string_lossy();
        let (icon, color) = self.workbench_file_icon(&name);
        let text =
            p.with_clip_rect(rect(x - 9., y - 11., right - x + 9., ROW).intersect(p.clip_rect()));
        text.text(
            Pos2::new(x, y),
            Align2::CENTER_CENTER,
            icon.to_string(),
            seti_font(18.),
            color,
        );
        let start = x + 12.;
        label(
            &text,
            rect(start, y - 12., right - start, ROW),
            &name,
            font(13.),
            FG(),
        );
        let end = start + text_width(&text, &name, font(13.));
        if !folder.is_empty() && show_folder {
            label(
                &text,
                rect(end + 6., y - 11., right - end - 6., ROW),
                &folder,
                font(12.),
                FG_DIM(),
            );
        }
        if e.code == 'D' {
            let end = end
                + if show_folder && !folder.is_empty() {
                    6. + text_width(&text, &folder, font(12.))
                } else {
                    0.
                };
            text.line_segment(
                [Pos2::new(start, y - 1.), Pos2::new(end.min(right), y - 1.)],
                Stroke::new(1., FG()),
            );
        }
        p.text(
            Pos2::new(badge, y - 1.),
            Align2::CENTER_CENTER,
            e.badge().to_string(),
            bold(11.),
            e.color(),
        );
    }
}

pub(super) fn action(
    ui: &mut Ui,
    p: &egui::Painter,
    port: Rect,
    id: egui::Id,
    x: f32,
    y: f32,
    icon: char,
    title: &str,
) -> bool {
    let bounds = rect(x - 10., y - 10., 20., 20.);
    let response = ui
        .interact(bounds.intersect(port), id.with(title), Sense::click())
        .on_hover_text(title);
    if response.hovered() {
        p.rect_filled(bounds, 4, mix(BG(), FG(), 0.15));
    }
    p.text(
        Pos2::new(x, y),
        Align2::CENTER_CENTER,
        icon.to_string(),
        font(16.),
        FG(),
    );
    response.clicked()
}
impl List {
    pub fn set_collapsed(&mut self, closed: bool) {
        self.closed.clear();
        if closed {
            for g in [
                Group::Conflict,
                Group::Index,
                Group::Working,
                Group::Untracked,
            ] {
                self.closed.insert((g, PathBuf::new()));
            }
        }
        self.refresh();
    }
}
