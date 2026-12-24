use super::*;

pub(super) struct Scan {
    repos: Vec<Arc<Repository>>,
    bases: HashMap<PathBuf, String>,
    head: HashMap<PathBuf, String>,
    errors: Vec<String>,
}

impl Scan {
    fn run(
        folders: Vec<PathBuf>,
        depth: usize,
        paths: Vec<PathBuf>,
        comparisons: Vec<(PathBuf, bool)>,
        untracked: String,
        filter: history::Filter,
        limit: usize,
    ) -> Self {
        let mut result = Scan {
            repos: vec![],
            head: HashMap::new(),
            bases: HashMap::new(),
            errors: Vec::new(),
        };
        for root in repository::roots(&folders, depth) {
            match repository::inspect(&root, &untracked) {
                Ok(mut repo) => {
                    if !repo.head.is_empty() {
                        repo.graph = graph::load(&root, filter, &repo.upstream, limit);
                    }
                    for path in &paths {
                        // A clean file's disk baseline is already available
                        // in its EditorTab. Only query modified tracked blobs.
                        if let Some(entry) = repo.entry(path)
                            && entry.group == Group::Working
                            && entry.code != '?'
                            && let Ok(text) = diff::git_text(&repo.root, path, "")
                        {
                            result.bases.insert(path.clone(), text);
                        }
                    }
                    result.repos.push(Arc::new(repo));
                }
                Err(error) => result.errors.push(format!("{}: {error}", root.display())),
            }
        }
        for (path, staged) in comparisons {
            let Some(repo) = result
                .repos
                .iter()
                .filter(|r| path.starts_with(&r.root))
                .max_by_key(|r| r.root.components().count())
            else {
                continue;
            };
            if !result.bases.contains_key(&path)
                && let Ok(text) = diff::git_text(&repo.root, &path, "")
            {
                result.bases.insert(path.clone(), text);
            }
            if staged {
                let from = repo
                    .entries
                    .iter()
                    .find(|e| e.index() && e.path == path)
                    .and_then(|e| e.from.as_deref())
                    .unwrap_or(&path);
                if let Ok(text) = diff::git_text(&repo.root, from, "HEAD") {
                    result.head.insert(path, text);
                }
            }
        }
        result
    }
}

impl VSCodeClone {
    pub(in crate::app) fn poll_git(&mut self, ctx: &egui::Context) {
        if !self.workspace_trusted
            || self.scope.is_empty()
            || !self.custom_setting("git.enabled", true)
        {
            if self.scm.scan.is_some() || self.scm.last_scan.is_some() {
                self.scm = State::default();
                self.git_diff_cache.clear();
                self.git_status_dirty = true;
            }
            return;
        }
        if let Some(rx) = &self.scm.scan {
            match rx.try_recv() {
                Ok(scan) => {
                    self.scm.scan = None;
                    if self.scm.repos.len() != scan.repos.len()
                        || self.scm.repos.iter().zip(&scan.repos).any(|(a, b)| {
                            a.root != b.root || a.head != b.head || a.entries != b.entries
                        })
                    {
                        self.scm.revision = self.scm.revision.wrapping_add(1);
                    }
                    self.scm.repos = scan.repos;
                    self.scm.bases = scan.bases;
                    for tab in self.tabs.iter_mut().chain(&mut self.right_tabs) {
                        if let Some(path) = tab.path.as_ref()
                            && let Some(index) = self.scm.bases.get(path)
                        {
                            tab.refresh_comparison(index, scan.head.get(path));
                        }
                    }
                    self.scm.marked.clear();
                    self.git_diff_cache.clear();
                    self.scm.scan_error = scan.errors.first().cloned();
                    if self
                        .scm
                        .selected
                        .as_ref()
                        .is_none_or(|root| !self.scm.repos.iter().any(|r| &r.root == root))
                    {
                        self.scm.selected = self.scm.repos.first().map(|r| r.root.clone());
                        self.scm.last_focused = None;
                    }
                    for repo in &self.scm.repos {
                        if let Some(message) = &repo.merge {
                            self.scm
                                .messages
                                .entry(repo.root.clone())
                                .or_insert_with(|| message.clone());
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.scm.scan = None,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80))
                }
            }
        }
        let tabs = [
            self.tabs.get(self.active_tab),
            self.right_tabs.get(self.right_active_tab),
        ];
        let focused = tabs[usize::from(self.editor_split && self.focused_editor_group == 1)]
            .and_then(|t| t.path.as_ref());
        if self.scm.last_focused.as_ref() != focused {
            if let Some(path) = focused
                && let Some(repo) = self.scm.for_file(path)
            {
                self.scm.selected = Some(repo.root.clone());
            }
            self.scm.last_focused = focused.cloned();
        }
        let mut paths = Vec::new();
        for tab in tabs.into_iter().flatten().filter(|t| t.editable()) {
            let Some(path) = tab.path.as_ref() else {
                continue;
            };
            if paths.contains(path) {
                continue;
            }
            paths.push(path.clone());
            let Some(repo) = self.scm.for_file(path) else {
                continue;
            };
            if repo.entry(path).is_some_and(|e| e.code == '?') {
                continue;
            }
            let base = self.scm.bases.get(path).unwrap_or(&tab.saved);
            if tab.content == *base {
                self.git_diff_cache.remove(path);
                self.scm.marked.remove(path);
                continue;
            }
            if self
                .last_edit_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(150))
            {
                ctx.request_repaint_after(Duration::from_millis(150));
                continue;
            }
            let stamp = documents::fingerprint(tab.content.as_bytes());
            if self.scm.marked.get(path) != Some(&stamp) {
                self.scm.marked.insert(path.clone(), stamp);
                self.git_diff_cache
                    .insert(path.clone(), diff::gutter_changes(base, &tab.content));
            }
        }
        if paths != self.scm.last_paths {
            if paths.iter().any(|p| {
                !self.scm.last_paths.contains(p)
                    && self.scm.for_file(p).is_some_and(|r| r.entry(p).is_some())
            }) {
                self.git_status_dirty = true;
            }
            self.scm.last_paths = paths.clone();
        }
        let elapsed = self
            .scm
            .last_scan
            .map(|last| last.elapsed())
            .unwrap_or(Duration::MAX);
        let active = self.sidebar_visible && self.activity == Activity::SourceControl;
        let interval = Duration::from_secs(if active { 6 } else { 30 });
        if self.scm.scan.is_none() && (self.git_status_dirty || elapsed > interval) {
            if elapsed < Duration::from_millis(180) {
                ctx.request_repaint_after(Duration::from_millis(180) - elapsed);
                return;
            }
            if self.git_status_dirty {
                self.scm.revision = self.scm.revision.wrapping_add(1);
            }
            self.git_status_dirty = false;
            self.scm.last_scan = Some(Instant::now());
            let depth = if self.custom_setting("git.autoRepositoryDetection", true) {
                self.num_setting("git.repositoryScanMaxDepth", 1.)
                    .clamp(0., 8.) as usize
            } else {
                0
            };
            let comparisons = self
                .tabs
                .iter()
                .chain(&self.right_tabs)
                .filter_map(|t| Some((t.path.clone()?, t.tracked_comparison()?)))
                .collect();
            let folders = self
                .scope
                .folders
                .iter()
                .map(|f| f.path.clone())
                .collect::<Vec<_>>();
            let filter = self.scm.view.history.filter;
            let limit = self.scm.view.history.limit();
            let mode = self.str_setting("git.untrackedChanges", "mixed");
            let (tx, rx) = mpsc::channel();
            self.scm.scan = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Scan::run(
                    folders,
                    depth,
                    paths,
                    comparisons,
                    mode,
                    filter,
                    limit,
                ));
                ctx.request_repaint();
            });
        }
    }
}
