use super::*;
use serde_json::{Value, json};

/// The loaded group's buffers live in the workbench during input and paint.
/// Its slot retains identity and metadata, and holds no duplicate documents.
#[derive(Default)]
struct Buffers {
    tabs: Vec<EditorTab>,
    active: usize,
    mru: Vec<usize>,
    scroll: f32,
    target: Option<f32>,
}
struct Group {
    id: u64,
    locked: bool,
    close_empty: bool,
    buffers: Buffers,
}
impl Default for Group {
    fn default() -> Self {
        Self {
            id: session::new_editor_id(),
            locked: false,
            close_empty: false,
            buffers: Buffers::default(),
        }
    }
}
pub(in crate::app) struct Grid {
    pub loaded: usize,
    pub tree: Tree,
    slots: Vec<Group>,
    history: Vec<usize>,
    pub maximized: bool,
    pub drag: super::drag::Drag,
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            loaded: 0,
            tree: Tree::Leaf,
            slots: vec![Group::default()],
            history: vec![0],
            maximized: false,
            drag: Default::default(),
        }
    }
}

impl Grid {
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn split(&self) -> bool {
        self.len() > 1
    }
    pub fn min_width(&self) -> f32 {
        if self.maximized {
            220.
        } else {
            self.tree.min_width()
        }
    }
    pub fn other_tabs(&self) -> impl Iterator<Item = &EditorTab> {
        self.slots.iter().flat_map(|g| g.buffers.tabs.iter())
    }
    pub fn other_tabs_mut(&mut self) -> impl Iterator<Item = &mut EditorTab> {
        self.slots
            .iter_mut()
            .flat_map(|g| g.buffers.tabs.iter_mut())
    }
    pub fn other_active(&self) -> impl Iterator<Item = &EditorTab> {
        self.slots
            .iter()
            .filter_map(|s| s.buffers.tabs.get(s.buffers.active))
    }
    pub fn id(&self, idx: usize) -> u64 {
        self.slots[idx].id
    }
    pub(super) fn index(&self, id: u64) -> Option<usize> {
        self.slots.iter().position(|s| s.id == id)
    }
    pub fn locked(&self, index: usize) -> bool {
        self.slots.get(index).is_some_and(|s| s.locked)
    }
    pub fn toggle_lock(&mut self, index: usize) {
        self.slots[index].locked ^= true;
    }
    pub fn close_empty(&mut self) {
        self.slots[self.loaded].close_empty = true;
    }
    pub fn neighbor(&self, d: Direction) -> Option<usize> {
        self.tree.neighbor(self.loaded, d, &self.history)
    }
    pub fn cycle(&self, next: bool, nonempty: bool) -> Option<usize> {
        (1..self.len())
            .map(|step| {
                if next {
                    (self.loaded + step) % self.len()
                } else {
                    (self.loaded + self.len() - step) % self.len()
                }
            })
            .find(|&i| !nonempty || !self.slots[i].buffers.tabs.is_empty())
    }
    pub(super) fn remember(&mut self, index: usize) {
        if self.history.first() == Some(&index) {
            return;
        }
        self.history.retain(|i| *i != index);
        self.history.insert(0, index);
    }
    pub(in crate::app) fn locks(&self) -> Vec<bool> {
        self.slots.iter().map(|s| s.locked).collect()
    }
    pub(super) fn insert(&mut self, d: Direction) -> usize {
        let next = self.loaded + usize::from(!d.before());
        self.tree.insert(self.loaded, d);
        self.slots.insert(next, Group::default());
        for i in &mut self.history {
            *i += usize::from(*i >= next);
        }
        self.loaded += usize::from(d.before());
        self.maximized = false;
        next
    }
    fn erase(&mut self, i: usize) {
        debug_assert_ne!(self.loaded, i);
        self.tree.remove(i);
        self.slots.remove(i);
        self.history.retain(|&j| j != i);
        for j in &mut self.history {
            *j -= usize::from(*j > i);
        }
        self.loaded -= usize::from(self.loaded > i);
        self.maximized = false;
    }
    pub(super) fn swap_with(&mut self, index: usize) {
        let old = self.loaded;
        self.slots.swap(old, index);
        self.loaded = index;
        for i in &mut self.history {
            if *i == old {
                *i = index;
            } else if *i == index {
                *i = old;
            }
        }
    }
    pub(super) fn align_scroll(&mut self, offset: f32) {
        for slot in &mut self.slots {
            if !slot.buffers.tabs.is_empty() && (slot.buffers.scroll - offset).abs() > 0.5 {
                slot.buffers.target = Some(offset);
            }
        }
    }
}

impl VSCodeClone {
    fn exchange_buffers(&mut self, index: usize) {
        use std::mem::swap;
        let buf = &mut self.grid.slots[index].buffers;
        swap(&mut self.tabs, &mut buf.tabs);
        swap(&mut self.active_tab, &mut buf.active);
        swap(&mut self.tab_mru, &mut buf.mru);
        swap(&mut self.editor_scroll, &mut buf.scroll);
        swap(&mut self.editor_scroll_target, &mut buf.target);
    }
    /// Temporary access for drawing, Save All and document-wide edits. This
    /// leaves keyboard focus and navigation history untouched.
    pub(in crate::app) fn mount(&mut self, index: usize) {
        if self.grid.loaded == index || index >= self.grid.len() {
            return;
        }
        self.exchange_buffers(self.grid.loaded);
        self.exchange_buffers(index);
        self.grid.loaded = index;
    }
    pub(in crate::app) fn group(&self, index: usize) -> (&[EditorTab], usize) {
        if self.grid.loaded == index {
            (&self.tabs, self.active_tab)
        } else if let Some(s) = self.grid.slots.get(index) {
            (&s.buffers.tabs, s.buffers.active)
        } else {
            (&[], 0)
        }
    }
    pub(in crate::app) fn group_of_view(&self, view: u64) -> Option<usize> {
        (0..self.grid.len()).find(|&i| self.group(i).0.iter().any(|t| t.view_id == view))
    }
    pub(in crate::app) fn focus_group(&mut self, index: usize) {
        if index >= self.grid.len() {
            return;
        }
        self.mount(index);
        self.focused_editor_group = index;
        self.grid.remember(index);
        self.terminal_focused = false;
        self.explorer.focused = false;
        self.editor_focus_request = true;
        self.suggest.close();
    }
    pub(in crate::app) fn prune_groups(&mut self) {
        self.mount(self.focused_editor_group);
        for i in (0..self.grid.len()).rev() {
            if !self.grid.slots[i].close_empty {
                continue;
            }
            self.grid.slots[i].close_empty = false;
            if !self.group(i).0.is_empty() {
                continue;
            }
            self.grid.slots[i].locked = false;
            if !self.grid.split() {
                continue;
            }
            if i == self.grid.loaded {
                let other = self
                    .grid
                    .history
                    .iter()
                    .find(|&&j| j != i)
                    .copied()
                    .unwrap_or(i.saturating_sub(1).max(usize::from(i == 0)));
                self.focus_group(other);
            }
            self.grid.erase(i);
            self.focused_editor_group = self.grid.loaded;
        }
    }

    pub(super) fn join_active_group(&mut self) {
        if !self.grid.split() {
            return;
        }
        let from = self.grid.loaded;
        let target = if from > 0 { from - 1 } else { 1 };
        let selection = self
            .tabs
            .get(self.active_tab)
            .map(|t| (t.view_id, t.path.clone(), t.title.clone()));
        let moved = std::mem::take(&mut self.tabs);
        self.grid.close_empty();
        self.focus_group(target);
        merge_views(&mut self.tabs, moved);
        self.tab_mru.clear();
        if let Some((view, path, title)) = selection {
            let index = self
                .tabs
                .iter()
                .position(|t| t.view_id == view)
                .or_else(|| {
                    self.tabs
                        .iter()
                        .position(|t| t.path == path && t.title == title)
                })
                .unwrap_or(0);
            self.select_tab(index);
        }
        self.prune_groups();
    }
    pub(in crate::app) fn set_layout(&mut self, preset: &str) {
        self.apply_layout(Tree::preset(preset));
    }

    pub(in crate::app) fn set_extension_layout(&mut self, layout: &Value) -> Result<(), String> {
        let tree = Tree::from_api(layout).ok_or("Invalid editor group layout.")?;
        self.apply_layout(tree);
        Ok(())
    }

    fn apply_layout(&mut self, tree: Tree) {
        let n = tree.count();
        let focus = self.grid.loaded.min(n - 1);
        let old = self
            .tabs
            .get(self.active_tab)
            .map(|t| (t.view_id, t.path.clone(), t.title.clone()));
        self.mount(focus);
        self.grid.tree = tree;
        self.grid.maximized = false;
        self.grid.history.retain(|&i| i < n);
        if self.grid.len() > n {
            for extra in self.grid.slots.drain(n..) {
                merge_views(&mut self.tabs, extra.buffers.tabs);
            }
            self.active_tab = old
                .and_then(|(id, path, title)| {
                    self.tabs.iter().position(|t| t.view_id == id).or_else(|| {
                        self.tabs
                            .iter()
                            .position(|t| t.path == path && t.title == title)
                    })
                })
                .unwrap_or(0);
            self.tab_mru.clear();
            self.record_tab_mru();
        }
        self.grid.slots.resize_with(n, Group::default);
        self.focus_group(focus);
    }

    pub(in crate::app) fn save_editor_group(&self, index: usize) -> (Vec<Value>, usize) {
        let (tabs, active) = self.group(index);
        session::save_group(tabs, active)
    }
    pub(in crate::app) fn extra_groups(&self) -> Vec<Value> {
        (2..self.grid.len())
            .map(|i| {
                let (files, active) = self.save_editor_group(i);
                json!({"version":2,"files":files,"activeFile":active})
            })
            .collect()
    }
    pub(in crate::app) fn restore_groups(&mut self, value: &Value) {
        let layout = value
            .get("editorLayout")
            .and_then(|v| serde_json::from_value::<Tree>(v.clone()).ok())
            .filter(Tree::valid);
        let mut groups = vec![Group::default()];
        if value["editorSplit"] == true || layout.as_ref().is_some_and(|t| t.count() > 1) {
            let (tabs, active) = session::load_group(value, true).unwrap_or_default();
            if !tabs.is_empty() || layout.is_some() {
                groups.push(Group {
                    buffers: Buffers {
                        tabs,
                        active,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
        }
        if let Some(additional) = value["editorGroups"].as_array() {
            for entry in additional {
                let (tabs, active) = session::load_group(entry, false).unwrap_or_default();
                groups.push(Group {
                    buffers: Buffers {
                        tabs,
                        active,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
        }
        for (group, locked) in groups
            .iter_mut()
            .zip(value["editorGroupLocks"].as_array().into_iter().flatten())
        {
            group.locked = *locked == true;
        }
        let rows = value["editorSplitHorizontal"] == true;
        let ratio = value["editorSplitRatio"]
            .as_f64()
            .unwrap_or(0.5)
            .clamp(0.05, 0.95) as f32;
        let tree = layout
            .filter(|tree| tree.count() == groups.len())
            .unwrap_or_else(|| {
                if groups.len() == 2 {
                    Tree::pair(rows, ratio)
                } else {
                    Tree::row(rows, groups.len())
                }
            });
        let focus =
            (value["focusedEditorGroup"].as_u64().unwrap_or(0) as usize).min(groups.len() - 1);
        self.grid = Grid {
            tree,
            slots: groups,
            history: vec![focus],
            loaded: 0,
            maximized: value["editorGroupMaximized"] == true,
            drag: Default::default(),
        };
        self.focused_editor_group = focus;
        self.mount(focus);
        // Split views in restored groups should share undo history immediately.
        for i in 0..self.grid.len() {
            let current = self.grid.loaded;
            self.mount(i);
            for tab in &self.tabs {
                for peer in self.grid.other_tabs_mut() {
                    if tab.same_document(peer) && tab.content == peer.content {
                        peer.history = tab.history.clone();
                    }
                }
            }
            self.mount(current);
        }
    }
}
