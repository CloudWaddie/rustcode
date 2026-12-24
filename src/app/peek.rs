//! Editor navigation. Inline peeks reserve display rows below their anchor.
//! The References view has its own tree and survives document switches.
use super::*;
use model::{Destination, Hit, Kind, Location, Query, Results, Row};
use std::time::{Duration, Instant};

mod engine;
mod keys;
mod model;
mod tree;
mod view;

#[derive(Default)]
pub(super) struct State {
    pending: Option<Query>,
    lsp_request: Option<u64>,
    started: Option<Instant>,
    search: Option<engine::Worker>,
    inline: Option<Results>,
    sidebar: Option<Results>,
    last: Option<Query>,
    side_focus: bool,
    preview: view::Preview,
    height: usize,
    fraction: f32,
    rect: Option<Rect>,
    side_rect: Option<Rect>,
}

impl State {
    pub fn has_sidebar(&self) -> bool {
        self.last.is_some()
    }
    pub fn cancel_query(&mut self) {
        self.pending = None;
        self.lsp_request = None;
        self.search = None;
        self.started = None;
    }
    fn close(&mut self) {
        self.inline = None;
        self.preview = view::Preview::default();
        self.rect = None;
    }
    pub fn contains(&self, pos: Pos2) -> bool {
        self.inline.is_some() && self.rect.is_some_and(|rect| rect.contains(pos))
    }
    pub fn opened(&self, view: u64) -> bool {
        self.inline
            .as_ref()
            .is_some_and(|results| results.query.view == view)
    }
}

impl VSCodeClone {
    pub(super) fn go_to_definition(&mut self) {
        self.lookup_symbol(Kind::Definition, Destination::Go);
    }
    pub(super) fn go_to_declaration(&mut self) {
        self.lookup_symbol(Kind::Declaration, Destination::Go);
    }
    pub(super) fn go_to_implementation(&mut self) {
        self.lookup_symbol(Kind::Implementation, Destination::Go);
    }
    pub(super) fn go_to_type_definition(&mut self) {
        self.lookup_symbol(Kind::Type, Destination::Go);
    }
    pub(super) fn peek_definition_at_cursor(&mut self) {
        self.lookup_symbol(Kind::Definition, Destination::Peek);
    }
    pub(super) fn peek_type_definition(&mut self) {
        self.lookup_symbol(Kind::Type, Destination::Peek);
    }
    pub(super) fn peek_implementation(&mut self) {
        self.lookup_symbol(Kind::Implementation, Destination::Peek);
    }
    pub(super) fn find_references(&mut self) {
        self.lookup_symbol(Kind::References, Destination::Peek);
    }
    pub(super) fn find_all_references(&mut self) {
        self.lookup_symbol(Kind::References, Destination::Sidebar);
    }
    pub(super) fn find_all_implementations(&mut self) {
        self.lookup_symbol(Kind::Implementation, Destination::Sidebar);
    }

    fn lookup_symbol(&mut self, kind: Kind, destination: Destination) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Some(path) = tab.path.clone() else {
            return;
        };
        let (line, scalar) = (tab.cursor_line, tab.cursor_col);
        let word = word_at(&tab.content, line, scalar);
        if word.is_empty() {
            self.notify("Place the cursor on a symbol.");
            return;
        }
        let column = tab
            .content
            .split('\n')
            .nth(line)
            .unwrap_or("")
            .chars()
            .take(scalar)
            .map(char::len_utf16)
            .sum();
        let query = Query {
            view: tab.view_id,
            path,
            line,
            scalar,
            column,
            word,
            kind,
            destination,
        };
        self.begin_lookup(query);
    }
    fn begin_lookup(&mut self, query: Query) {
        self.suggest.close();
        self.peek.close();
        self.peek.cancel_query();
        self.extension_definition_request = None;
        self.extension_reference_request = None;
        if query.destination == Destination::Sidebar {
            self.sidebar_visible = true;
            self.activity = Activity::References;
            self.peek.last = Some(query.clone());
            self.peek.sidebar = None;
            self.peek.side_focus = true;
        } else {
            self.peek.side_focus = false;
        }
        self.peek.pending = Some(query.clone());
        self.peek.started = Some(Instant::now());
        let (path, line, col) = (&query.path, query.line, query.scalar);
        if self
            .tabs
            .get(self.active_tab)
            .is_some_and(|t| t.view_id == query.view)
            && match query.kind {
                Kind::Definition => self.request_extension_definition(path, line, col),
                Kind::References => self.request_extension_references(path, line, col),
                _ => false,
            }
        {
            return;
        }
        let language = path_lsp_language(path);
        let client = if language == self.lsp_language.as_deref() {
            self.lsp.as_mut()
        } else {
            None
        };
        self.peek.lsp_request = client.and_then(|server| match query.kind {
            Kind::Definition => server.definition(path, line, col),
            Kind::Declaration => server.declaration(path, line, col),
            Kind::Implementation => server.implementation(path, line, col),
            Kind::Type => server.type_definition(path, line, col),
            Kind::References => server.references(path, line, col),
        });
        if self.peek.lsp_request.is_none() {
            self.resolve_locations(None);
        }
    }

    fn resolve_locations(&mut self, locations: Option<Vec<Location>>) {
        let Some(query) = self.peek.pending.as_ref() else {
            return;
        };
        self.peek.started = None;
        self.peek.lsp_request = None;
        self.extension_definition_request = None;
        self.extension_reference_request = None;
        let mut open = HashMap::new();
        let needed = locations.as_ref().map(|list| {
            list.iter()
                .map(|l| l.path.as_path())
                .collect::<HashSet<_>>()
        });
        for tab in self
            .tabs
            .get(self.active_tab)
            .into_iter()
            .chain(&self.tabs)
            .chain(&self.right_tabs)
            .filter(|t| t.editable())
        {
            if let Some(path) = &tab.path
                && needed
                    .as_ref()
                    .map_or(tab.dirty() || path == &query.path, |files| {
                        files.contains(path.as_path())
                    })
            {
                open.entry(path.clone())
                    .or_insert_with(|| tab.content.clone());
            }
        }
        let sources = engine::Sources {
            roots: self
                .scope
                .folders
                .iter()
                .map(|root| root.path.clone())
                .collect(),
            open,
        };
        self.peek.search = Some(sources.start(query.clone(), locations));
    }
    pub(super) fn receive_locations(&mut self, value: &serde_json::Value) {
        let locations = match value.as_array() {
            Some(items) => items
                .iter()
                .filter_map(Location::from_json)
                .take(5000)
                .collect(),
            None => Location::from_json(value).into_iter().collect(),
        };
        self.resolve_locations(Some(locations));
    }
    pub(super) fn receive_lsp_locations(
        &mut self,
        id: Option<u64>,
        message: &serde_json::Value,
        stale: bool,
    ) {
        if id.is_none()
            || id != self.peek.lsp_request
            || self
                .peek
                .pending
                .as_ref()
                .and_then(|q| path_lsp_language(&q.path))
                != self.lsp_language.as_deref()
        {
            return;
        }
        if stale {
            self.peek.cancel_query();
            return;
        }
        if message.get("error").is_some() {
            self.resolve_locations(None);
        } else {
            self.receive_locations(&message["result"]);
        }
    }
    pub(super) fn poll_navigation(&mut self, ctx: &egui::Context) {
        let current = self.tabs.get(self.active_tab).map(|t| t.view_id);
        if self
            .peek
            .inline
            .as_ref()
            .is_some_and(|r| Some(r.query.view) != current)
        {
            self.peek.close();
        }
        let Some(query) = self.peek.pending.as_ref() else {
            return;
        };
        if Some(query.view) != current && query.destination != Destination::Sidebar {
            self.peek.cancel_query();
            return;
        }
        if self
            .peek
            .started
            .is_some_and(|start| start.elapsed() > Duration::from_secs(5))
        {
            self.resolve_locations(None);
        }
        ctx.request_repaint_after(Duration::from_millis(40));
        let Some(worker) = &self.peek.search else {
            return;
        };
        let rows = match worker.receive.try_recv() {
            Ok(results) => results,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {
                self.peek.cancel_query();
                self.notify("Could not read symbol locations.");
                return;
            }
        };
        self.peek.cancel_query();
        if rows.hits.is_empty() {
            if !rows.sidebar() {
                self.notify(rows.query.kind.empty(&rows.query.word));
            }
        } else if rows.sidebar() {
            self.peek.sidebar = Some(rows);
            self.peek.side_focus = true;
            self.editor_focus_request = false;
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("references-tree")));
        } else if rows.query.destination == Destination::Go && rows.hits.len() == 1 {
            self.open_location(rows.current(), false, false);
        } else {
            self.peek.inline = Some(rows);
            self.editor_focus_request = false;
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("peek-tree")));
        }
        ctx.request_repaint();
    }
    fn open_location(&mut self, location: &Location, side: bool, select: bool) {
        self.peek.close();
        self.peek.side_focus = false;
        if !location.path.is_file() {
            self.notify("This file is no longer available.");
            return;
        }
        self.open_at(location.path.clone(), Some(location.address()), side);
        if !select {
            return;
        }
        let tab = if self.focused_editor_group != self.groups_swapped as usize {
            self.right_tabs.get_mut(self.right_active_tab)
        } else {
            self.tabs.get_mut(self.active_tab)
        };
        if let Some(tab) = tab.filter(|t| t.path.as_ref() == Some(&location.path)) {
            let start = byte_index_at_utf16(&tab.content, location.line, location.col);
            let end = byte_index_at_utf16(&tab.content, location.line, location.end);
            let offset = tab.content[..start].chars().count();
            if end > start {
                tab.selection_request =
                    Some((offset, offset + tab.content[start..end].chars().count()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
