use super::*;

impl EditorTab {
    fn side_preview(&self, id: u64, locked: bool) -> Self {
        let mut tab = self.clone();
        tab.view_id = id;
        tab.pinned = false;
        tab.preview = false;
        tab.pair = None;
        tab.markdown_mode = Side;
        tab.md = State {
            locked,
            source_id: Some(self.view_id),
            seek: Some(self.top_line()),
            last_source: Some(self.top_line()),
            ..Default::default()
        };
        tab
    }
    fn inline_preview(&mut self) {
        self.markdown_mode = Preview;
        self.md = State {
            seek: Some(self.top_line()),
            ..Default::default()
        };
    }
}

impl VSCodeClone {
    pub(in crate::app) fn toggle_markdown_preview(&mut self, side: bool) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if tab.markdown_mode != Source {
            if !side {
                self.markdown_reveal(None);
            }
            return;
        }
        if !tab.markdown_source() {
            return;
        }
        self.find.visible = false;
        if side {
            self.markdown_side(false);
        } else {
            self.tabs[self.active_tab].inline_preview();
            self.editor_focus_request = true;
        }
        self.editor_focused = false;
    }
    pub(in crate::app) fn markdown_side(&mut self, locked: bool) {
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.markdown_source())
        else {
            return;
        };
        let mut preview = tab.side_preview(session::new_editor_id(), locked);
        let path = tab.path.clone().unwrap_or_default();
        // Reflow on split must keep the same logical source line at the top.
        self.tabs[self.active_tab].md.source_seek = preview.md.seek;
        self.focus_destination(&path, true);
        let reusable = self.tabs.iter().position(|t| {
            t.markdown_mode == Side
                && (t.same_document(&preview) || (!locked && !t.md.locked && !t.dirty()))
        });
        let index = if let Some(index) = reusable {
            preview.view_id = self.tabs[index].view_id;
            self.tabs[index] = preview;
            index
        } else {
            self.tabs.push(preview);
            self.tabs.len() - 1
        };
        self.select_tab(index);
        self.editor_focused = false;
        self.find.visible = false;
    }
    pub(in crate::app) fn markdown_reveal(&mut self, line: Option<usize>) {
        let Some(preview) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.markdown_mode != Source)
        else {
            return;
        };
        let top = preview.md.line();
        let side = preview.markdown_mode == Side;
        let source = if side {
            (0..self.grid.len())
                .flat_map(|group| {
                    self.group(group)
                        .0
                        .iter()
                        .enumerate()
                        .map(move |(index, t)| (group, index, t))
                })
                .filter(|(_, _, t)| t.markdown_source() && t.same_document(preview))
                .min_by_key(|(_, _, t)| Some(t.view_id) != preview.md.source_id)
                .map(|(group, index, _)| (group, index))
        } else {
            None
        };
        if let Some((group, index)) = source {
            self.focus_group(group);
            self.select_tab(index);
        } else {
            let tab = &mut self.tabs[self.active_tab];
            tab.markdown_mode = Source;
            tab.md = State::default();
        }
        self.find.visible = false;
        if let Some(line) = line {
            self.goto_address(picker::Address::new(line as i64 + 1, 1));
        } else if self.custom_setting("markdown.preview.scrollEditorWithPreview", true) {
            // Inline preview restores a little leading context, including
            // enough room for sticky source headings.
            let context = if side { 0. } else { 6. };
            self.tabs[self.active_tab].md.source_seek = Some((top - context).max(0.));
        }
        self.editor_focus_request = true;
        self.editor_cursor_restore = true;
    }
    pub(in crate::app) fn lock_markdown_preview(&mut self) {
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.markdown_mode == Side)
        {
            tab.md.locked = !tab.md.locked;
        } else {
            self.markdown_side(true);
        }
    }
    pub(in crate::app) fn refresh_markdown(&mut self) {
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.markdown_mode != Source)
        {
            tab.md.model = None;
            tab.md.assets.clear();
        }
    }
    pub(super) fn markdown_link(&mut self, ctx: &egui::Context, href: &str) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let mode = tab.markdown_mode;
        let open_preview =
            self.str_setting("markdown.preview.openMarkdownLinks", "inPreview") != "inEditor";
        match tab.md.base.resolve(href) {
            Some(links::Target::Anchor(hash)) => {
                self.tabs[self.active_tab].md.fragment = Some(hash);
                ctx.request_repaint();
            }
            Some(links::Target::External(url)) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            Some(links::Target::File(path, hash)) => {
                let markdown = path_lsp_language(&path) == Some("markdown");
                if markdown && open_preview {
                    if mode == Side {
                        let mut next = if let Some(copy) = self
                            .tabs
                            .iter()
                            .chain(self.grid.other_tabs())
                            .find(|t| t.path.as_ref() == Some(&path) && t.markdown_source())
                        {
                            copy.side_preview(tab.view_id, tab.md.locked)
                        } else {
                            EditorTab::file(path).side_preview(tab.view_id, tab.md.locked)
                        };
                        next.md.fragment = Some(hash);
                        if tab.dirty() && !self.grid.other_tabs().any(|t| tab.same_document(t)) {
                            next.view_id = session::new_editor_id();
                            self.tabs.push(next);
                            self.select_tab(self.tabs.len() - 1);
                        } else {
                            self.tabs[self.active_tab] = next;
                        }
                    } else {
                        self.open_here(path, false);
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            if tab.markdown_mode == Source {
                                tab.inline_preview();
                            }
                            tab.md.fragment = Some(hash);
                        }
                    }
                } else {
                    let address = links::source_position(&hash);
                    self.open_at(path, address, false);
                    if let Some(tab) = self
                        .tabs
                        .get_mut(self.active_tab)
                        .filter(|t| t.markdown_mode == Preview)
                    {
                        tab.markdown_mode = Source;
                        tab.md = State::default();
                    }
                    if markdown
                        && !hash.is_empty()
                        && address.is_none()
                        && let Some(tab) = self.tabs.get(self.active_tab)
                    {
                        let doc = model::parse(&tab.content, false);
                        let target = hash.to_lowercase();
                        if let Some(heading) = doc.blocks.iter().find(
                            |b| matches!(&b.kind, model::Kind::Heading(_, slug) if slug == &target),
                        ) {
                            self.goto_address(picker::Address::new(heading.line as i64 + 1, 1));
                        }
                    }
                }
                self.editor_focus_request = true;
                ctx.request_repaint();
            }
            None => self.notify(format!(
                "Could not open '{href}'. Local links must point to files in this workspace."
            )),
        }
    }

    /// Run after the grid synchronizes document edits. Only the panel the
    /// user scrolled drives the next frame, avoiding a scroll feedback loop.
    pub(in crate::app) fn synchronize_markdown(&mut self, ctx: &egui::Context) {
        if !self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(|t| t.markdown_mode == Side)
        {
            return;
        }
        let mark = self.custom_setting("markdown.preview.markEditorSelection", false);
        let from_preview = self.custom_setting("markdown.preview.scrollEditorWithPreview", true);
        let from_editor = self.custom_setting("markdown.preview.scrollPreviewWithEditor", true);
        let mut requests = Vec::new();
        for tab in self
            .tabs
            .iter_mut()
            .chain(self.grid.other_tabs_mut())
            .filter(|t| t.markdown_mode == Side)
        {
            if let Some(line) = tab.md.source_update.take()
                && from_preview
            {
                tab.md.last_source = Some(line);
                requests.push((tab.md.source_id, tab.path.clone(), line));
            }
        }
        for (id, path, line) in requests {
            let mut sources = self
                .tabs
                .iter_mut()
                .chain(self.grid.other_tabs_mut())
                .filter(|t| t.markdown_source() && t.path == path);
            if let Some(tab) = sources.find(|t| id.is_none() || id == Some(t.view_id)) {
                tab.md.source_seek = Some(line);
                ctx.request_repaint();
            }
        }
        if !self
            .tabs
            .get(self.active_tab)
            .is_some_and(EditorTab::markdown_source)
        {
            return;
        }
        // Never recycle the last view of a dirty file. A source in the same
        // group can own it too (for example, after following a workspace link).
        let protected: HashSet<_> = self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .filter(|t| t.markdown_mode == Side && t.dirty())
            .filter(|preview| {
                !self
                    .tabs
                    .iter()
                    .chain(self.grid.other_tabs())
                    .any(|t| t.markdown_source() && t.same_document(preview))
            })
            .map(|t| t.view_id)
            .collect();
        let (before, rest) = self.tabs.split_at_mut(self.active_tab);
        let (source, after) = rest.split_first_mut().unwrap();
        let top = source.top_line();
        for tab in before
            .iter_mut()
            .chain(after)
            .chain(self.grid.other_tabs_mut())
            .filter(|t| t.markdown_mode == Side)
        {
            if !tab.same_document(source) {
                if !tab.md.locked && !protected.contains(&tab.view_id) {
                    *tab = source.side_preview(tab.view_id, false);
                    ctx.request_repaint();
                }
                continue;
            }
            tab.md.source_id = Some(source.view_id);
            tab.md.mark = mark.then_some(source.cursor_line);
            if from_editor
                && tab
                    .md
                    .last_source
                    .is_none_or(|prev| (prev - top).abs() > 0.01)
                && source.md.source_seek.is_none()
            {
                tab.md.seek = Some(top);
                tab.md.last_source = Some(top);
                ctx.request_repaint();
            }
        }
    }
}
