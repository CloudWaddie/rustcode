//! Git status and branch history are read outside the paint pass. Each
//! action targets the exact repository and entry seen by the user.
use super::*;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
mod graph;
mod operations;
mod patch;
use operations::{Confirm, Job, Running};
mod repository;
pub(super) use graph::Node;
pub(super) use repository::Entry;
pub(super) use repository::{Group, Repository};
mod refresh;
use refresh::Scan;
mod branches;
mod changes;
mod commit;
mod history;
pub(super) use history::changed_files;
mod menu;
mod view;
use controls::{label, scrollbar, text_width, tool_button};
use menu::{Menu, Target};
use view::View;
const ROW: f32 = 22.;
const REMOVE: char = '\u{eb3b}';
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w.max(0.), h.max(0.)))
}
fn commit_id(root: &Path) -> egui::Id {
    egui::Id::unique(("commit-message", root))
}
fn scroll(ui: &mut Ui, port: Rect, offset: &mut f32, height: f32) {
    if ui.rect_contains_pointer(port) {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        *offset -= dy;
    }
    *offset = offset.clamp(0., (height - port.height()).max(0.));
}

#[derive(Default)]
pub(super) struct State {
    pub revision: u64,
    repos: Vec<Arc<Repository>>,
    selected: Option<PathBuf>,
    scan: Option<mpsc::Receiver<Scan>>,
    last_scan: Option<Instant>,
    scan_error: Option<String>,
    last_focused: Option<PathBuf>,
    last_paths: Vec<PathBuf>,
    bases: HashMap<PathBuf, String>,
    marked: HashMap<PathBuf, u64>,
    messages: HashMap<PathBuf, String>,
    running: Option<Running>,
    confirm: Option<Confirm>,
    menu: Option<Menu>,
    view: View,
}

impl State {
    pub(super) fn modal(&self) -> bool {
        self.confirm.is_some() || self.view.branches.is_some()
    }
    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }
    pub(super) fn focus_message(&mut self) {
        self.view.want_focus = true;
        self.view.focus_list = false;
        self.view.changes_hidden = false;
        self.view.no_changes = false;
    }
    pub(super) fn active(&self) -> Option<&Arc<Repository>> {
        self.repos
            .iter()
            .find(|r| Some(&r.root) == self.selected.as_ref())
            .or_else(|| self.repos.first())
    }
    pub(super) fn for_file(&self, path: &Path) -> Option<&Arc<Repository>> {
        self.repos
            .iter()
            .filter(|r| path.starts_with(&r.root))
            .max_by_key(|r| r.root.components().count())
    }
    pub(super) fn count(&self) -> usize {
        self.repos.iter().map(|r| r.entries.len()).sum()
    }
    pub(super) fn decoration(&self, path: &Path) -> Option<(char, Color32)> {
        let entry = self.for_file(path)?.entry(path)?;
        Some((entry.badge(), entry.color()))
    }
}
