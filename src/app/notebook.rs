//! Notebook editors share the ordinary file, undo, save and recovery paths.
//! Every editor view has its own cursor and viewport. A kernel belongs to a
//! document and is stopped when the last notebook view closes.
use super::*;
use serde_json::{Value, json};
use std::time::Instant;
mod actions;
mod commands;
mod find;
mod kernel;
mod keys;
mod menu;
mod model;
mod output;
#[cfg(test)]
mod tests;
mod view;
pub(super) use commands::{COMMANDS, Choice, Pick};

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Toolbar,
    Cell,
    Output,
    Settings,
}

use kernel::{Job, Python, Session};
use model::{Cell, Document, Kind};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Owner {
    File(PathBuf),
    Untitled(String),
}
impl Owner {
    fn of(tab: &EditorTab) -> Self {
        tab.path.as_ref().map_or_else(
            || Self::Untitled(tab.title.clone()),
            |p| Self::File(p.clone()),
        )
    }
    fn folder(&self, scope: &workspace::Scope) -> Option<(PathBuf, PathBuf)> {
        match self {
            Self::File(path) => {
                let resolved = path.canonicalize().ok()?;
                let root = scope.root(path)?.canonicalize().ok()?;
                if !resolved.starts_with(&root) {
                    return None;
                }
                Some((root, resolved.parent()?.to_path_buf()))
            }
            Self::Untitled(_) => {
                let root = scope.folders.first()?.path.canonicalize().ok()?;
                Some((root.clone(), root))
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Manager {
    sessions: HashMap<Owner, Session>,
    pending: Option<(Owner, Vec<Job>)>,
    clipboard: Vec<Cell>,
}
impl Manager {
    pub fn stop(&mut self) {
        self.pending = None;
        self.sessions.clear()
    }
}

#[derive(Clone)]
pub(super) struct View {
    doc: Document,
    cards: HashMap<String, view::Card>,
    heights: Vec<Option<(f32, f32)>>,
    budget: media::ImageBudget,
    action: Option<(&'static str, usize)>,
    menu: Option<(Menu, Pos2)>,
    menu_opening: bool,
    open_link: Option<PathBuf>,
    signature: Option<u64>,
    error: Option<String>,
    selected: usize,
    anchor: usize,
    editing: bool,
    focus: bool,
    cursor: Option<(usize, usize)>,
    selection: (usize, usize),
    scroll: f32,
    reveal: bool,
    folded: HashSet<String>,
    modified: bool,
    typing: bool,
    focused: bool,
    find: find::Search,
}
impl Default for View {
    fn default() -> Self {
        Self {
            doc: Document::new(),
            cards: HashMap::new(),
            heights: Vec::new(),
            budget: Default::default(),
            action: None,
            menu: None,
            menu_opening: false,
            open_link: None,
            signature: None,
            error: None,
            selected: 0,
            anchor: 0,
            editing: false,
            focus: false,
            cursor: None,
            selection: (0, 0),
            scroll: 0.,
            reveal: false,
            folded: HashSet::new(),
            modified: false,
            typing: false,
            focused: false,
            find: Default::default(),
        }
    }
}
impl View {
    pub fn session(&self) -> Value {
        json!({"cell":self.selected,"scroll":self.scroll})
    }
    pub fn restored(state: &Value) -> Self {
        let selected = state["cell"].as_u64().unwrap_or(0) as usize;
        Self {
            selected,
            anchor: selected,
            scroll: state["scroll"].as_f64().unwrap_or(0.) as f32,
            ..Self::default()
        }
    }
    pub fn status(&self) -> String {
        let n = self.doc.cells.len();
        if n == 0 {
            return "No Cells".into();
        }
        format!("Cell {} of {n}", self.selected + 1)
    }
    pub fn number(&self) -> usize {
        self.selected + 1
    }
    pub fn source(&self) -> &str {
        self.doc
            .cells
            .get(self.selected)
            .map_or("", |c| c.source.as_str())
    }
    pub fn crumbs(&self) -> Vec<(usize, String, String)> {
        self.doc
            .breadcrumbs(self.selected)
            .into_iter()
            .map(|i| {
                let c = &self.doc.cells[i];
                (
                    i,
                    c.title().chars().take(120).collect(),
                    c.language(&self.doc.language).to_owned(),
                )
            })
            .collect()
    }
    pub fn show_settings(&mut self, pos: Pos2) {
        self.menu = Some((Menu::Settings, pos));
        self.menu_opening = true;
    }
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn editing(&self) -> bool {
        self.editing
    }
    pub fn focused(&self) -> bool {
        self.focused
    }
    fn refresh(&mut self, tab: &EditorTab) {
        let signature = documents::fingerprint(tab.content.as_bytes());
        if self.signature == Some(signature) {
            return;
        }
        self.error = None;
        match Document::parse(&tab.content) {
            Ok(doc) => self.doc = doc,
            Err(message) => {
                self.error = Some(message);
                self.doc = Document::new();
            }
        }
        let keys: HashSet<_> = self.doc.cells.iter().map(|c| &c.key).collect();
        self.cards.retain(|k, _| keys.contains(k));
        self.clamp();
        self.signature = Some(signature);
        self.modified = false;
        self.typing = false;
    }
    fn clamp(&mut self) {
        let end = self.doc.cells.len().saturating_sub(1);
        self.selected = self.selected.min(end);
        self.anchor = self.anchor.min(end);
        if self.doc.cells.is_empty() {
            self.editing = false
        }
    }
    fn range(&self) -> std::ops::Range<usize> {
        self.selected.min(self.anchor)
            ..(self.selected.max(self.anchor) + 1).min(self.doc.cells.len())
    }
    fn select(&mut self, at: usize, extend: bool) {
        if self.selected != at {
            self.selection = (0, 0);
        }
        self.selected = at.min(self.doc.cells.len().saturating_sub(1));
        if !extend {
            self.anchor = self.selected
        }
        self.cursor = None;
        self.editing = false;
        self.reveal = true;
        self.focus = true;
        self.focused = true;
    }
    fn edit(&mut self, at: usize, cursor: Option<usize>) {
        self.select(at, false);
        if let Some(cell) = self.doc.cells.get_mut(self.selected) {
            if cell.input_hidden() {
                cell.collapse(true, false);
                self.modified = true;
            }
            self.editing = true;
            self.selection = cursor.map_or(self.selection, |pos| (pos, pos));
            self.cursor = Some(self.selection);
        }
    }
    fn change(&mut self) {
        self.modified = true;
        self.reveal = true;
        self.typing = false;
    }
}
impl EditorTab {
    pub(super) fn has_notebook_path(&self) -> bool {
        let p = self
            .path
            .as_deref()
            .unwrap_or_else(|| Path::new(&self.title));
        self.virtual_document.is_none()
            && self.diff_original.is_none()
            && self.multi_diff.is_none()
            && self.webview_html.is_none()
            && !self.welcome
            && !self.settings_ui
            && self.extension_ui.is_none()
            && p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("ipynb"))
    }
    pub(super) fn notebook_editor(&self) -> bool {
        !self.notebook_source && self.has_notebook_path()
    }
    fn take_book(&mut self) -> Box<View> {
        let mut view = self.notebook.take().unwrap_or_default();
        view.refresh(self);
        view
    }
    fn store_book(&mut self, mut view: Box<View>) -> bool {
        let mut changed = false;
        if view.modified && view.error.is_none() && self.editable() {
            let text = view.doc.serialize();
            if text != self.content {
                self.record_edit(None, false);
                self.content = text;
                self.preview = false;
                self.selection_request = None;
                view.signature = Some(documents::fingerprint(self.content.as_bytes()));
                self.record_edit(None, view.typing);
                if !view.typing {
                    self.finish_edit()
                }
                changed = true;
            }
        }
        if self.read_only && view.modified {
            view.signature = None;
        }
        view.modified = false;
        view.typing = false;
        self.notebook = Some(view);
        changed
    }
}

impl VSCodeClone {
    pub(super) fn new_notebook(&mut self) {
        self.new_untitled();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        tab.title.push_str(".ipynb");
        let mut view = Box::<View>::default();
        view.doc.insert(0, Kind::Code, "");
        view.edit(0, Some(0));
        view.modified = true;
        tab.store_book(view);
        tab.history = history::History::default();
        tab.finish_edit();
    }
    pub(super) fn poll_notebooks(&mut self, ctx: &egui::Context) {
        if !self.command_palette {
            self.notebooks.pending = None;
        }
        if !self.workspace_trusted {
            self.notebooks.stop();
            return;
        }
        if self.notebooks.sessions.is_empty() {
            return;
        }
        let mut messages = vec![];
        let mut editors: Vec<_> = self
            .tabs
            .iter_mut()
            .chain(self.grid.other_tabs_mut())
            .collect();
        if self.active_tab < editors.len() {
            editors.swap(0, self.active_tab);
        }
        self.notebooks.sessions.retain(|owner, session| {
            let Some(index) = editors.iter().position(|tab| {
                tab.notebook_editor() && tab.editable() && Owner::of(tab) == *owner
            }) else {
                return false;
            };
            let (before, after) = editors.split_at_mut(index);
            let (tab, after) = after.split_first_mut().unwrap();
            if owner
                .folder(&self.scope)
                .is_none_or(|(_, dir)| dir != session.folder)
            {
                return false;
            }
            let mut view = tab.take_book();
            let keep = if view.error.is_some() {
                false
            } else {
                match session.poll(ctx, &mut view.doc) {
                    Ok(changed) => {
                        view.modified = changed;
                        true
                    }
                    Err(error) => {
                        messages.push(error);
                        false
                    }
                }
            };
            if tab.store_book(view) {
                // A background kernel may finish while the raw JSON view has focus.
                for peer in before.iter_mut().chain(after) {
                    if tab.same_document(peer) {
                        tab.update_copy(peer);
                    }
                }
                self.last_edit_at = Some(Instant::now());
                ctx.request_repaint();
            }
            keep
        });
        for msg in messages {
            self.notify(msg)
        }
    }
}
