use super::*;
impl VSCodeClone {
    pub(in crate::app) fn side_direction(&self) -> Direction {
        if self.str_setting("workbench.editor.openSideBySideDirection", "right") == "down" {
            Direction::Down
        } else {
            Direction::Right
        }
    }
    pub(in crate::app) fn focus_group_number(&mut self, n: usize) {
        if n == self.grid.len() {
            self.mount(n - 1);
            self.new_group(self.side_direction());
        } else if n < self.grid.len() {
            self.focus_group(n);
        }
    }
    pub(in crate::app) fn new_group(&mut self, d: Direction) {
        let next = self.grid.insert(d);
        self.focus_group(next);
    }
    pub(in crate::app) fn split_active_editor(&mut self) {
        self.split_toward(self.side_direction());
    }
    pub(in crate::app) fn split_toward(&mut self, d: Direction) {
        let next = self.grid.insert(d);
        self.transfer_editor(next, false);
    }
    pub(in crate::app) fn transfer_editor(&mut self, target: usize, moving: bool) {
        if target == self.grid.loaded || target >= self.grid.len() {
            return;
        }
        let Some(mut copy) = self.tabs.get(self.active_tab).cloned() else {
            self.focus_group(target);
            return;
        };
        if moving {
            // The view is moving within the same window. It has not closed.
            let index = self.active_tab;
            self.tabs.remove(index);
            self.tab_mru.retain(|&i| i != index);
            for i in &mut self.tab_mru {
                *i -= usize::from(*i > index);
            }
            self.active_tab = self
                .tab_mru
                .first()
                .copied()
                .unwrap_or(index)
                .min(self.tabs.len().saturating_sub(1));
            if self.tabs.is_empty()
                && self.custom_setting("workbench.editor.closeEmptyGroups", true)
            {
                self.grid.close_empty();
            }
        } else {
            copy.view_id = session::new_editor_id();
            copy.pinned = false;
        }
        copy.preview = false;
        copy.restore_position = true;
        copy.viewport.restoring_scroll = true;
        let scroll = self.editor_scroll;
        self.focus_group(target);
        if let Some(i) = self.tabs.iter().position(|t| t.same_view_kind(&copy)) {
            copy.update_copy(&mut self.tabs[i]);
            self.select_tab(i);
        } else {
            let n = if copy.pinned {
                self.tabs.iter().take_while(|t| t.pinned).count()
            } else {
                self.tabs.len()
            };
            self.tabs.insert(n, copy);
            for i in &mut self.tab_mru {
                *i += usize::from(*i >= n);
            }
            self.select_tab(n);
            self.editor_scroll = scroll;
            self.editor_scroll_target = Some(scroll);
        }
    }
    pub(in crate::app) fn focus_destination(&mut self, path: &Path, side: bool) {
        let d = self.side_direction();
        if side {
            if let Some(next) = self.grid.neighbor(d).filter(|&i| !self.grid.locked(i)) {
                self.focus_group(next);
            } else {
                self.new_group(d);
            }
        } else if self.grid.locked(self.grid.loaded)
            && !self.tabs.iter().any(|t| t.path.as_deref() == Some(path))
        {
            let candidate = (0..self.grid.len())
                .filter(|&i| !self.grid.locked(i))
                .min_by_key(|&i| {
                    (
                        !self
                            .group(i)
                            .0
                            .iter()
                            .any(|t| t.path.as_deref() == Some(path)),
                        i.abs_diff(self.grid.loaded),
                    )
                });
            if let Some(next) = candidate {
                self.focus_group(next);
            } else {
                self.new_group(d);
            }
        }
    }
    pub(in crate::app) fn open_to_side(&mut self, path: PathBuf) {
        self.focus_destination(&path, true);
        self.open_here(path, false);
    }
    pub(in crate::app) fn run_group_action(&mut self, id: &str) {
        let d = Direction::parse(id);
        match id {
            id if id.starts_with("pair-") => self.pair_action(id),
            "save-group" => self.save_group_documents(false),
            "join-group" => self.join_active_group(),
            _ if id.starts_with("shift-group-") => {
                if let Some(other) = self.grid.neighbor(d) {
                    self.grid.swap_with(other);
                    self.focus_group(other);
                }
            }
            _ if id.starts_with("duplicate-group-") => {
                let mut copies = self.tabs.clone();
                for tab in &mut copies {
                    tab.view_id = session::new_editor_id();
                    tab.restore_position = true;
                    tab.viewport.restoring_scroll = true;
                }
                let active = self.active_tab;
                let mru = self.tab_mru.clone();
                self.new_group(d);
                self.tabs = copies;
                self.tab_mru = mru;
                self.select_tab(active);
            }
            _ if id.starts_with("move-index-") => {
                let index = id
                    .rsplit('-')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1)
                    - 1;
                if index <= self.grid.len() {
                    let target = if index == self.grid.len() {
                        let source = self.grid.id(self.grid.loaded);
                        self.mount(index - 1);
                        let next = self.grid.insert(self.side_direction());
                        self.mount(self.grid.index(source).unwrap());
                        next
                    } else {
                        index
                    };
                    self.transfer_editor(target, true);
                }
            }
            "group-one" => self.focus_group_number(0),
            "group-two" => self.focus_group_number(1),
            "group-three" => self.focus_group_number(2),
            "group-four" => self.focus_group_number(3),
            "group-five" => self.focus_group_number(4),
            "group-six" => self.focus_group_number(5),
            "group-seven" => self.focus_group_number(6),
            "group-eight" => self.focus_group_number(7),
            "group-last" => self.focus_group(self.grid.len() - 1),
            "next-group" | "previous-group" => {
                if let Some(target) = self.grid.cycle(id == "next-group", false) {
                    self.focus_group(target);
                }
            }
            "close-group" => self.close_editor_group(),
            "close-all-groups" => {
                let original = self.grid.loaded;
                for i in 0..self.grid.len() {
                    self.mount(i);
                    self.grid.close_empty();
                }
                self.mount(original);
                self.close_queue = self
                    .tabs
                    .iter()
                    .chain(self.grid.other_tabs())
                    .map(|t| t.view_id)
                    .collect();
                self.continue_closing();
            }
            "close-in-group" | "close-in-others" | "close-across" => {
                let current = self.tabs.get(self.active_tab);
                self.close_queue = (0..self.grid.len())
                    .flat_map(|i| self.group(i).0.iter().map(move |t| (i, t)))
                    .filter(|(i, t)| {
                        !t.pinned
                            && match id {
                                "close-in-group" => *i == self.grid.loaded,
                                "close-in-others" => *i != self.grid.loaded,
                                "close-across" => current
                                    .is_some_and(|u| u.same_view_kind(t) || u.view_id == t.view_id),
                                _ => true,
                            }
                    })
                    .map(|(_, t)| t.view_id)
                    .collect();
                self.continue_closing();
            }
            "next-in-group" | "previous-in-group" => self.walk_tabs(id),
            "toggle-editor-layout" => self.grid.tree.transpose(),
            "even-groups" => self.grid.tree.even(),
            "maximize-group" => self.grid.maximized = self.grid.split() && !self.grid.maximized,
            "lock-group" => self.grid.toggle_lock(self.grid.loaded),
            "single" | "join-groups" | "columns" | "rows" | "grid" | "three-columns"
            | "three-rows" | "columns-bottom" | "rows-right" => self.set_layout(id),
            "split-orthogonal" => self.split_toward(if self.side_direction() == Direction::Right {
                Direction::Down
            } else {
                Direction::Right
            }),
            _ if id.starts_with("focus-group-") => {
                if let Some(target) = self.grid.neighbor(d) {
                    self.focus_group(target);
                }
            }
            _ if id.starts_with("new-group-") => self.new_group(d),
            _ if id.starts_with("split-editor-") => self.split_toward(d),
            _ if id.starts_with("move-editor-") || id.starts_with("copy-editor-") => {
                let target = match id.rsplit('-').next() {
                    Some("first") => 0,
                    Some("last") => self.grid.len() - 1,
                    Some("next") => self.grid.loaded + 1,
                    Some("previous") => self.grid.loaded.saturating_sub(1),
                    _ => self.grid.neighbor(d).unwrap_or(self.grid.len()),
                };
                let target = if target == self.grid.len() {
                    self.grid.insert(d)
                } else {
                    target
                };
                self.transfer_editor(target, id.starts_with("move-"));
            }
            _ => {}
        }
    }
}
