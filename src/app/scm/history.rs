use super::*;
use graph::Node;

const PAGE: usize = 150;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    Auto,
    Current,
    All,
}

#[derive(Default)]
pub(super) struct History {
    pub filter: Filter,
    pub go_to_head: bool,
    pub opened: HashSet<String>,
    pub focused: bool,
    root: PathBuf,
    loading: HashMap<String, mpsc::Receiver<Result<Vec<Entry>, String>>>,
    files: HashMap<String, Vec<Entry>>,
    selected: Option<usize>,
    offset: f32,
    pages: usize,
    reveal: bool,
}
impl History {
    pub fn limit(&self) -> usize {
        (self.pages + 1) * PAGE
    }
    fn height(&self, hash: &str) -> usize {
        if self.opened.contains(hash) {
            1 + self.files.get(hash).map_or(1, Vec::len)
        } else {
            1
        }
    }
    fn index(&self, repo: &Repository, index: usize) -> Option<(usize, usize)> {
        let mut base = 0;
        for (i, node) in repo.graph.iter().enumerate() {
            let h = self.height(&node.hash);
            if index < base + h {
                return Some((i, index - base));
            }
            base += h;
        }
        None
    }
    fn poll(&mut self, ctx: &egui::Context) -> Vec<String> {
        let mut errors = Vec::new();
        self.loading.retain(|hash, rx| match rx.try_recv() {
            Ok(Ok(files)) => {
                self.files.insert(hash.clone(), files);
                false
            }
            Ok(Err(error)) => {
                errors.push(error);
                self.opened.remove(hash);
                false
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(55));
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.opened.remove(hash);
                false
            }
        });
        errors
    }
}

pub(in crate::app) fn changed_files(
    root: &Path,
    hash: &str,
    parent: Option<&str>,
) -> Result<Vec<Entry>, String> {
    let mut args = vec![
        "diff-tree",
        "-r",
        "--root",
        "-M",
        "--no-commit-id",
        "--name-status",
        "-z",
    ];
    if let Some(base) = parent {
        args.push(base);
    }
    args.extend([hash, "--"]);
    let data = repository::read(root, &args)?;
    let mut values = data.split(|&b| b == 0);
    let mut files = Vec::new();
    while let Some(status) = values.next().filter(|v| !v.is_empty()) {
        let code = status[0] as char;
        let next =
            |row: Option<&[u8]>| repository::file(root, row.ok_or("Incomplete history record.")?);
        let from = if matches!(code, 'R' | 'C') {
            Some(next(values.next())?)
        } else {
            None
        };
        let path = next(values.next())?;
        files.push(Entry {
            path,
            from,
            code,
            group: Group::Index,
        });
    }
    Ok(files)
}

fn color(lane: usize) -> Color32 {
    match lane % 6 {
        0 => Color32::from_rgb(84, 166, 255),
        1 => Color32::from_rgb(255, 185, 0),
        2 => Color32::from_rgb(204, 126, 224),
        3 => Color32::from_rgb(82, 195, 153),
        4 => Color32::from_rgb(255, 118, 105),
        _ => Color32::from_rgb(75, 192, 232),
    }
}

fn lanes(p: &egui::Painter, node: &Node, x: f32, y: f32, bottom: f32, head: bool, selected: bool) {
    let at = |i: usize| x + i as f32 * 11.;
    for edge in &node.edges {
        let (x1, x2) = (at(edge.from), at(edge.to));
        let stroke = Stroke::new(1., color(edge.color));
        let last = bottom.min(y + ROW);
        if x1 == x2 {
            p.line_segment([Pos2::new(x1, y), Pos2::new(x2, bottom)], stroke);
        } else {
            let bend = if edge.from == node.lane {
                y + ROW * 0.65
            } else {
                bottom - ROW * 0.65
            };
            let start = if edge.from == node.lane {
                y
            } else {
                bottom - ROW
            };
            let end = if edge.from == node.lane { last } else { bottom };
            let shape = egui::epaint::CubicBezierShape::from_points_stroke(
                [
                    Pos2::new(x1, start),
                    Pos2::new(x1, bend),
                    Pos2::new(x2, bend),
                    Pos2::new(x2, end),
                ],
                false,
                Color32::TRANSPARENT,
                stroke,
            );
            p.add(shape);
            if start > y {
                p.line_segment([Pos2::new(x1, y), Pos2::new(x1, start)], stroke);
            }
            if end < bottom {
                p.line_segment([Pos2::new(x2, end), Pos2::new(x2, bottom)], stroke);
            }
        }
    }
    let center = Pos2::new(at(node.lane), y);
    let fg = color(node.color);
    if head || selected {
        p.circle_filled(center, 5., BG());
        p.circle_stroke(center, 5., Stroke::new(if selected { 3.5 } else { 2. }, fg));
    } else {
        p.circle_filled(center, 4., fg);
    }
}

impl VSCodeClone {
    pub(super) fn history_toggle(&mut self, repo: &Repository, node: &Node, expand: bool) {
        let view = &mut self.scm.view.history;
        if !expand && view.opened.remove(&node.hash) {
            return;
        }
        view.opened.insert(node.hash.clone());
        if view.files.contains_key(&node.hash) || view.loading.contains_key(&node.hash) {
            return;
        }
        let root = repo.root.clone();
        let hash = node.hash.clone();
        let parent = node.parents.first().cloned();
        let (tx, rx) = mpsc::channel();
        view.loading.insert(hash.clone(), rx);
        std::thread::spawn(move || {
            let _ = tx.send(changed_files(&root, &hash, parent.as_deref()));
        });
    }
    pub(super) fn history_keys(&mut self, ctx: &egui::Context, repo: &Repository) -> bool {
        let view = &mut self.scm.view.history;
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let n = repo
            .graph
            .iter()
            .map(|n| view.height(&n.hash))
            .sum::<usize>();
        let last = n.saturating_sub(1);
        let selected = view.selected.unwrap_or_default().min(last);
        if key(Key::Escape) {
            view.focused = false;
            self.editor_focused = true;
            self.editor_cursor_restore = true;
            return true;
        }
        if key(Key::ArrowDown) {
            view.selected = Some((selected + 1).min(last));
        } else if key(Key::ArrowUp) {
            view.selected = Some(selected.saturating_sub(1));
        } else if key(Key::Home) {
            view.selected = Some(0);
        } else if key(Key::End) {
            view.selected = Some(last);
        } else if let Some((i, offset)) = view.index(repo, selected) {
            let node = &repo.graph[i];
            if key(Key::C) && controls::key_modifiers(ctx).command {
                ctx.copy_text(node.hash.clone());
                return true;
            }
            if key(Key::ArrowLeft) {
                if offset != 0 {
                    view.selected = Some(selected - offset);
                } else {
                    view.opened.remove(&node.hash);
                }
            } else if key(Key::Enter) || key(Key::Space) || key(Key::ArrowRight) {
                if offset == 0 {
                    self.history_toggle(repo, node, key(Key::ArrowRight));
                } else if let Some(file) = view
                    .files
                    .get(&node.hash)
                    .and_then(|v| v.get(offset - 1))
                    .cloned()
                {
                    self.open_commit_file(&repo.root, node, &file);
                }
                return true;
            } else {
                return false;
            }
        } else {
            return false;
        }
        view.reveal = true;
        true
    }

    pub(super) fn history_view(&mut self, ui: &mut Ui, r: Rect, repo: &Repository) {
        let (x, y, w, end) = (r.left(), r.top(), r.width(), r.right());
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
        let view = &mut self.scm.view;
        if view.history.root != repo.root {
            view.history = History {
                root: repo.root.clone(),
                filter: view.history.filter,
                ..Default::default()
            };
        }
        let closed = view.graph_hidden;
        if view::header(ui, rect(x, y, 82., 26.), "Graph", closed) {
            view.graph_hidden = !closed;
        }
        let at = |dx| Pos2::new(end - dx, y + 13.);
        let enabled = self.scm.running.is_none();
        if w > 263. {
            let auto = rect(end - 202., y + 3., 52., 20.);
            let response = ui
                .interact(auto, ui.scope_id().with("graph-filter"), Sense::click())
                .on_hover_text("Pick History Item References");
            if response.hovered() {
                p.rect_filled(auto, 4, HOVER());
            }
            let filter = match view.history.filter {
                Filter::Auto => "Auto",
                Filter::Current => "HEAD",
                Filter::All => "All",
            };
            p.text(
                auto.left_center() + Vec2::new(10., 0.),
                Align2::CENTER_CENTER,
                icons::SOURCE_CONTROL.to_string(),
                font(16.),
                FG_DIM(),
            );
            label(
                &p,
                rect(auto.left() + 18., y + 1., 34., 24.),
                filter,
                font(11.),
                FG_DIM(),
            );
            if response.clicked() {
                self.open_scm_menu(ui, auto.left_bottom(), Target::Filter);
            }
        }
        if w > 236.
            && tool_button(
                ui,
                at(139.),
                '\u{ebf8}',
                "Go to Current Commit",
                false,
                true,
            )
        {
            self.scm.view.history.go_to_head = true;
        }
        if w > 213.
            && tool_button(
                ui,
                at(115.),
                '\u{eb40}',
                "Pull",
                false,
                enabled && !repo.upstream.is_empty(),
            )
        {
            self.scm_command("pull");
        }
        if w > 186.
            && tool_button(
                ui,
                at(91.),
                '\u{eb41}',
                "Push",
                false,
                enabled && !repo.upstream.is_empty(),
            )
        {
            self.scm_command("push");
        }
        if w > 166. {
            let (icon, title, action) = if repo.upstream.is_empty() {
                (icons::CLOUD_UPLOAD, "Publish Branch", "publish")
            } else {
                (icons::SYNC, "Synchronize Changes", "sync")
            };
            if tool_button(ui, at(67.), icon, title, false, enabled) {
                self.scm_command(action);
            }
        }
        if w > 137. && tool_button(ui, at(43.), icons::REFRESH, "Refresh Graph", false, true) {
            self.git_status_dirty = true;
        }
        if tool_button(ui, at(19.), icons::ELLIPSIS, "Graph Actions", false, true) {
            self.open_scm_menu(ui, at(30.) + Vec2::new(0., 11.), Target::Graph);
        }
        if closed {
            return;
        }
        let port = rect(x + 5., y + 27., w - 10., r.height() - 28.);
        if !port.is_positive() {
            return;
        }
        let p = p.with_clip_rect(port);
        if repo.graph.is_empty() {
            label(
                &p,
                rect(x + 21., port.top() + 6., w - 42., ROW),
                "No commits yet.",
                font(13.),
                FG_DIM(),
            );
            return;
        }
        for error in self.scm.view.history.poll(ui.ctx()) {
            self.notify(format!("Git: {error}"));
        }
        let mut view = std::mem::take(&mut self.scm.view.history);
        let count = repo
            .graph
            .iter()
            .map(|n| view.height(&n.hash))
            .sum::<usize>();
        let more = repo.graph.len() >= view.limit();
        let total = (count + usize::from(more)) as f32 * ROW;
        if std::mem::take(&mut view.go_to_head) {
            let row = repo
                .graph
                .iter()
                .take_while(|n| n.hash != repo.head)
                .map(|n| view.height(&n.hash))
                .sum::<usize>();
            view.offset = row as f32 * ROW;
            view.selected = Some(row);
        }
        if std::mem::take(&mut view.reveal)
            && let Some(index) = view.selected
        {
            let top = ROW * index as f32;
            view.offset = view.offset.min(top).max(top + ROW - port.height());
        }
        scroll(ui, port, &mut view.offset, total);
        let origin = port.top() - view.offset.round();
        let mut index = 0usize;
        let mut review = None;
        let mut toggle = None;
        let mut open = None;
        let mut menu = None;
        for node in &repo.graph {
            let rows = view.height(&node.hash);
            let height = rows as f32 * ROW;
            let top = origin + index as f32 * ROW;
            let width = node.width.min(9) as f32 * 11.;
            if top > port.bottom() {
                break;
            }
            if top + height + ROW * 0.5 < port.top() {
                index += rows;
                continue;
            }
            let head = repo.head == node.hash;
            let current = view.selected == Some(index);
            for sub in 0..rows {
                let bounds = rect(port.left(), top + sub as f32 * ROW, port.width(), ROW);
                if !port.intersects(bounds) {
                    continue;
                }
                let mid = bounds.center().y;
                let id = ui.scope_id().with(("git-log", &node.hash, sub));
                let resp = ui.interact(bounds.intersect(port), id, Sense::click());
                let selected = view.selected == Some(index + sub);
                let hover = ui.rect_contains_pointer(bounds.intersect(port));
                if selected || hover {
                    p.rect_filled(bounds, 4, if selected { ACTIVE() } else { HOVER() });
                }
                if selected && view.focused {
                    p.rect_stroke(
                        bounds,
                        4,
                        Stroke::new(1., controls::focus_border()),
                        StrokeKind::Inside,
                    );
                }
                if resp.clicked() || resp.secondary_clicked() {
                    ui.memory_mut(|m| m.stop_text_input());
                    view.focused = true;
                    view.selected = Some(index + sub);
                    self.scm.view.focus_list = false;
                    self.editor_focus_request = false;
                    self.editor_focused = false;
                    self.terminal_focused = false;
                }
                let left = x + 16. + width.max(22.);
                if sub > 0 {
                    if let Some(file) = view
                        .files
                        .get(&node.hash)
                        .and_then(|v| v.get(sub - 1))
                        .cloned()
                    {
                        if resp.clicked() {
                            open = Some((node, file.clone(), resp.double_clicked()));
                        }
                        self.entry_label(
                            &p,
                            &repo.root,
                            &file,
                            left + 9.,
                            mid,
                            end - 29.,
                            end - 16.,
                            true,
                        );
                        resp.on_hover_text(file.path.display().to_string());
                    } else {
                        label(
                            &p,
                            rect(left, mid - 11., end - left - 8., ROW),
                            "Loading…",
                            font(12.),
                            FG_DIM(),
                        );
                    }
                    continue;
                }
                if resp.clicked() {
                    toggle = Some(node);
                }
                if resp.secondary_clicked() {
                    menu = Some((
                        resp.interact_pointer_pos().unwrap_or(bounds.center()),
                        node.hash.clone(),
                    ));
                }
                let mut right = end - 9.;
                if hover {
                    if changes::action(
                        ui,
                        &p,
                        port,
                        id,
                        right - 10.,
                        mid,
                        '\u{ec23}',
                        "Show Commit Changes",
                    ) {
                        review = Some(node);
                    }
                    right -= 24.;
                }
                let branch = if head {
                    repo.on_branch()
                } else if view.filter == Filter::All {
                    node.refs.split(", ").next().unwrap_or_default().to_owned()
                } else {
                    String::new()
                };
                if !branch.is_empty() && w > 147. {
                    let width = (text_width(&p, &branch, font(12.)) + 22.).min(w * 0.47);
                    let badge = rect(right - width, mid - 9., width, 18.);
                    let fg = if head {
                        Color32::from_rgb(20, 29, 42)
                    } else {
                        FG()
                    };
                    p.rect_filled(badge, 10, if head { color(node.color) } else { ACTIVE() });
                    p.text(
                        badge.left_center() + Vec2::new(9., 0.),
                        Align2::CENTER_CENTER,
                        if head {
                            '\u{ebf8}'
                        } else {
                            icons::SOURCE_CONTROL
                        }
                        .to_string(),
                        font(15.),
                        fg,
                    );
                    label(
                        &p,
                        rect(badge.left() + 18., mid - 10., width - 18., 18.),
                        &branch,
                        font(12.),
                        fg,
                    );
                    right = badge.left() - 6.;
                }
                let face = if head { bold(13.) } else { font(13.) };
                label(
                    &p,
                    rect(left, mid - 12., right - left, ROW),
                    &node.subject,
                    face.clone(),
                    FG(),
                );
                let author = left + text_width(&p, &node.subject, face) + 6.;
                label(
                    &p,
                    rect(author, mid - 11., right - author, ROW),
                    &node.author,
                    if head { bold(12.) } else { font(12.) },
                    FG_DIM(),
                );
                resp.on_hover_text(format!(
                    "{} • {}\n{}\n{}\n{}",
                    node.author, node.date, node.subject, node.hash, node.refs
                ));
            }
            lanes(
                &p.with_clip_rect(rect(port.left(), port.top(), width + 11., port.height())),
                node,
                x + 16.,
                top + 11.,
                top + 11. + height,
                head,
                current,
            );
            index += rows;
        }
        if more {
            let bounds = rect(port.left(), origin + count as f32 * ROW, port.width(), ROW);
            if port.intersects(bounds) {
                let resp = ui.interact(
                    bounds.intersect(port),
                    ui.scope_id().with("more-commits"),
                    Sense::click(),
                );
                p.text(
                    bounds.center(),
                    Align2::CENTER_CENTER,
                    "Load More",
                    font(13.),
                    LINK(),
                );
                if resp.clicked() {
                    view.pages += 1;
                    self.git_status_dirty = true;
                }
            }
        }
        scrollbar(
            ui,
            ui.scope_id().with("graph-scroll"),
            port,
            total,
            &mut view.offset,
        );
        self.scm.view.history = view;
        if let Some(node) = review {
            self.open_commit_review(&repo.root, node);
        }
        if let Some(node) = toggle {
            self.history_toggle(repo, node, false);
        }
        if let Some((node, file, keep)) = open {
            self.open_commit_file(&repo.root, node, &file);
            if keep {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.preview = false;
                }
            } else {
                self.editor_focus_request = false;
                self.editor_focused = false;
                self.scm.view.history.focused = true;
            }
        }
        if let Some((pos, hash)) = menu {
            self.open_scm_menu(ui, pos, Target::Node(hash));
        }
    }
}
