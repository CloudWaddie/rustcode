//! The editor Find widget. One match list drives selection, decorations, the
//! minimap and both replacement actions. Indices in a selection count chars.
use super::*;
use controls::{focus_border, label, search_field, tool_button as button};
use matching::{Position, Query};
use std::ops::Range;

fn field_id(replace: bool) -> egui::Id {
    egui::Id::unique(("editor-find", replace))
}

#[derive(Clone, Debug)]
struct Hit {
    bytes: Range<usize>,
    chars: Range<usize>,
    start: (usize, usize),
    end: (usize, usize),
}

#[derive(Default)]
pub(super) struct Find {
    pub visible: bool,
    pub focus: Option<bool>,
    pub query: Query,
    replacement: String,
    preserve: bool,
    replacing: bool,
    owner: u64,
    initial_selection: Option<Range<usize>>,
    selected: Option<(usize, usize)>,
    scope: Option<Range<usize>>,
    anchor: usize,
    hits: Vec<Hit>,
    current: usize,
    cached: Option<(Query, u64, Option<Range<usize>>)>,
    error: String,
    show_unknown: bool,
    preview: bool,
}

fn byte_at(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(i, _)| i)
}
impl Find {
    fn refresh(&mut self, text: &str) -> bool {
        let hash = documents::fingerprint(text.as_bytes());
        let query = if self.preview {
            Query {
                text: self.query.text.clone(),
                ..Default::default()
            }
        } else {
            self.query.clone()
        };
        if self.cached.as_ref().is_some_and(|(cached, old, scope)| {
            cached == &query && *old == hash && scope == &self.scope
        }) {
            return false;
        }
        self.hits.clear();
        self.current = 0;
        self.error.clear();
        self.cached = Some((query.clone(), hash, self.scope.clone()));
        self.show_unknown = false;
        let pattern = match query.compile() {
            Ok(pattern) => pattern,
            Err(err) => {
                self.error = err;
                return true;
            }
        };
        let mut position = Position::default();
        let scope = self.scope.clone().unwrap_or(0..text.len());
        for bytes in pattern.ranges(text) {
            if bytes.start < scope.start || bytes.end > scope.end {
                continue;
            }
            position.advance(text, bytes.start);
            let start = (position.line, position.column);
            let index = position.index;
            position.advance(text, bytes.end);
            let end = (position.line, position.column);
            self.hits.push(Hit {
                bytes,
                chars: index..position.index,
                start,
                end,
            });
        }
        self.current = self
            .hits
            .iter()
            .position(|h| h.bytes.start >= self.anchor)
            .unwrap_or(0);
        true
    }

    pub(super) fn preview_hits(
        &self,
        start: usize,
        end: usize,
    ) -> impl Iterator<Item = (&Range<usize>, bool)> {
        let first = self.hits.partition_point(|h| h.chars.end <= start);
        self.hits
            .iter()
            .enumerate()
            .skip(first)
            .take_while(move |(_, h)| h.chars.start < end)
            .map(|(i, h)| (&h.chars, i == self.current))
    }
    pub(super) fn belongs_to(&self, view: u64) -> bool {
        self.visible && self.owner == view
    }
    pub(super) fn has_match(&self, line: usize) -> bool {
        let first = self.hits.partition_point(|h| h.end.0 < line);
        self.hits.get(first).is_some_and(|h| h.start.0 <= line)
    }
    pub(super) fn lines(&self) -> impl Iterator<Item = usize> + '_ {
        let mut previous = None;
        self.hits.iter().filter_map(move |hit| {
            let line = hit.start.0;
            (previous.replace(line) != Some(line)).then_some(line)
        })
    }

    pub(super) fn highlights(
        &self,
        p: &egui::Painter,
        view: u64,
        line: usize,
        columns: std::ops::Range<usize>,
        y: f32,
        at: impl Fn(usize) -> f32,
    ) {
        if !self.belongs_to(view) {
            return;
        }
        let first = self.hits.partition_point(|hit| hit.end.0 < line);
        for (i, hit) in self
            .hits
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, h)| h.start.0 <= line)
        {
            let start = if hit.start.0 == line { hit.start.1 } else { 0 };
            let end = if hit.end.0 == line {
                hit.end.1
            } else {
                columns.end
            };
            if start > columns.end
                || end < columns.start
                || (start != end && (start == columns.end || end == columns.start))
            {
                continue;
            }
            let a = at(start.max(columns.start));
            let b = at(end.min(columns.end));
            let active = i == self.current && !self.show_unknown;
            let area = Rect::from_min_size(
                Pos2::new(a, y - editor_line_height() / 2.),
                Vec2::new((b - a).max(2.), editor_line_height()),
            );
            let color = if EDITOR_BG().r() > 128 {
                Color32::from_rgba_unmultiplied(255, 190, 51, 100)
            } else {
                Color32::from_rgba_unmultiplied(0x27, 0x67, 0x82, if active { 144 } else { 128 })
            };
            p.rect_filled(area, 0, color);
            if active {
                p.rect_stroke(area, 0, Stroke::new(1., focus_border()), StrokeKind::Inside);
            }
        }
    }
}
impl VSCodeClone {
    pub(super) fn begin_find(&mut self, replace: bool) {
        if self
            .tabs
            .get(self.active_tab)
            .is_some_and(EditorTab::notebook_editor)
        {
            self.find.visible = false;
            self.begin_notebook_find(replace);
            return;
        }
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| !t.welcome && !t.settings_ui && !t.keybindings_ui && t.image.is_none())
        else {
            return;
        };
        if tab.markdown_mode != tabs::MarkdownMode::Source {
            self.find.owner = tab.view_id;
            self.find.visible = true;
            self.find.replacing = false;
            self.find.selected = None;
            self.find.scope = None;
            self.find.initial_selection = None;
            self.find.anchor = 0;
            self.find.cached = None;
            self.find.focus = Some(false);
            self.editor_focus_request = false;
            return;
        }
        let opening = !self.find.belongs_to(tab.view_id);
        let selection = self.selected_editor_text();
        if self.find.owner != tab.view_id {
            self.find.replacing = false;
        }
        if opening || self.editor_focused {
            self.find.selected = None;
            self.find.scope = None;
            self.find.initial_selection = selection.as_ref().map(|_| {
                byte_at(&tab.content, self.editor_selection_start)
                    ..byte_at(&tab.content, self.editor_selection_end)
            });
            self.find.anchor = self.find.initial_selection.as_ref().map_or_else(
                || byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col),
                |r| r.start,
            );
            if let Some(text) = selection.as_ref().filter(|s| !s.contains('\n')) {
                self.find.query.text = text.clone();
            } else if selection.is_none() {
                let word = word_at(&tab.content, tab.cursor_line, tab.cursor_col);
                if !word.is_empty() {
                    self.find.query.text = word;
                }
            }
            self.find.cached = None;
            self.find.owner = tab.view_id;
        }
        self.find.visible = true;
        self.find.replacing |= replace && tab.editable();
        self.find.focus = Some(replace && (!opening || selection.is_some()) && tab.editable());
        self.suggest.close();
        self.editor_focus_request = false;
        self.terminal_focused = false;
    }

    fn close_find(&mut self, ctx: &egui::Context) {
        // egui collapses selections while another input owns the IME. Queue
        // the selected result again on the frame focus returns to the editor.
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| self.find.belongs_to(t.view_id) && !self.editor_focused)
        {
            if tab.selection_request.is_none() {
                tab.selection_request = self.find.selected.take();
            }
        }
        self.find.visible = false;
        self.find.focus = None;
        self.find.cached = None;
        self.find.hits.clear();
        ctx.memory_mut(|m| {
            m.surrender_focus(field_id(false));
            m.surrender_focus(field_id(true));
        });
        self.editor_focus_request = true;
        ctx.request_repaint();
    }

    pub(super) fn prepare_find(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if !self.find.visible {
            return;
        }
        if self.find.owner != tab.view_id {
            self.find.owner = tab.view_id;
            self.find.cached = None;
            self.find.selected = None;
            self.find.initial_selection = None;
            self.find.scope = None;
            self.find.anchor = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
        }
        self.find.preview = tab.markdown_mode != tabs::MarkdownMode::Source;
        let text = if self.find.preview {
            self.find.replacing = false;
            tab.md.search_text()
        } else {
            &tab.content
        };
        if self.find.refresh(text) && self.find.focus.is_some() {
            self.select_find_hit();
        }
    }

    fn select_find_hit(&mut self) {
        let Some(hit) = self.find.hits.get(self.find.current) else {
            return;
        };
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| self.find.belongs_to(t.view_id))
        else {
            return;
        };
        self.find.show_unknown = false;
        if tab.markdown_mode != tabs::MarkdownMode::Source {
            tab.md.find_hit(hit.chars.start);
            self.find.selected = None;
            return;
        }
        let line = hit.start.0;
        self.find.selected = Some((hit.chars.start, hit.chars.end));
        tab.selection_request = self.find.selected;
        tab.restore_position = false;
        self.editor_cursor_restore = false;
        tab.multi.clear();
        (tab.cursor_line, tab.cursor_col) = hit.end;
        if !tab.folded_lines.is_empty() {
            let lines = tab.content.lines().collect::<Vec<_>>();
            tab.folded_lines.retain(|start| {
                *start >= line || fold_region_end(&lines, *start).is_none_or(|end| end <= line)
            });
        }
        let y = line as f32 * editor_line_height();
        if y < self.editor_scroll + editor_line_height() * 2.
            || y + editor_line_height() * 2.
                > self.editor_scroll + tab.viewport_height.max(4. * editor_line_height())
        {
            self.editor_scroll_target = Some((y - 6. * editor_line_height()).max(0.));
        }
    }

    pub(super) fn jump_to_find_match(&mut self, dir: isize) {
        self.prepare_find();
        let len = self.find.hits.len();
        if len == 0 {
            return;
        }
        let shift = if self.find.show_unknown && dir > 0 {
            dir - 1
        } else {
            dir
        };
        self.find.current = (self.find.current as isize + shift).rem_euclid(len as isize) as usize;
        self.select_find_hit();
        self.find.anchor = self.find.hits[self.find.current].bytes.start;
    }

    fn refresh_find_options(&mut self) {
        let previous = self.find.selected;
        self.prepare_find();
        if let Some((start, end)) = previous {
            if let Some(index) = self
                .find
                .hits
                .iter()
                .position(|h| h.chars.start == start && h.chars.end == end)
            {
                self.find.current = index;
            } else {
                self.find.selected = previous;
                self.find.show_unknown = true;
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.selection_request = previous;
                }
                return;
            }
        }
        self.select_find_hit();
    }

    fn toggle_find_scope(&mut self) {
        if self.find.scope.take().is_none() {
            if self.find.initial_selection.is_none() {
                if let Some(tab) = self
                    .tabs
                    .get(self.active_tab)
                    .filter(|_| self.editor_selection_len > 0)
                {
                    self.find.initial_selection = Some(
                        byte_at(&tab.content, self.editor_selection_start)
                            ..byte_at(&tab.content, self.editor_selection_end),
                    );
                }
            }
            self.find.scope = self.find.initial_selection.clone();
            if self.find.scope.is_none() {
                self.notify("Select text to find within a selection.");
            }
        }
        self.find.cached = None;
    }

    fn replace_find_match(&mut self, all: bool) {
        self.prepare_find();
        if !all && self.find.show_unknown {
            self.select_find_hit();
            return;
        }
        let Some(hit) = self.find.hits.get(self.find.current) else {
            return;
        };
        let Ok(pattern) = self.find.query.compile() else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| {
            t.editable()
                && t.markdown_mode == tabs::MarkdownMode::Source
                && self.find.belongs_to(t.view_id)
        }) else {
            return;
        };
        let range = if all {
            self.find.scope.clone().unwrap_or(0..tab.content.len())
        } else {
            hit.bytes.clone()
        };
        let (text, count, next) = pattern.replace(
            &tab.content,
            range,
            &self.find.replacement,
            self.find.preserve,
            !all,
        );
        if count == 0 {
            return;
        }
        if let Some(scope) = &mut self.find.scope {
            scope.end = scope
                .end
                .saturating_add_signed(text.len() as isize - tab.content.len() as isize);
            self.find.initial_selection = Some(scope.clone());
        }
        self.find.anchor = next.min(text.len());
        tab.record_edit(self.find.selected, false);
        tab.content = text;
        tab.preview = false;
        self.last_edit_at = Some(std::time::Instant::now());
        self.find.cached = None;
        self.find.refresh(&tab.content);
        if !all && !self.find.hits.is_empty() {
            self.select_find_hit();
        } else {
            let end = tab.content[..self.find.anchor].chars().count();
            self.find.selected = Some((end, end));
            tab.selection_request = self.find.selected;
        }
        if let Some(tab) = self.tabs.get(self.active_tab) {
            tab.finish_edit();
        }
        self.find.focus = Some(true);
    }

    fn find_select_all(&mut self, ctx: &egui::Context) {
        if self
            .tabs
            .get(self.active_tab)
            .is_some_and(|t| t.markdown_mode != tabs::MarkdownMode::Source)
        {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if let Some(first) = self.find.hits.first() {
                tab.selection_request = Some((first.chars.start, first.chars.end));
                tab.multi.clear();
                tab.multi.extra = self
                    .find
                    .hits
                    .iter()
                    .skip(1)
                    .take(9999)
                    .map(|h| (h.chars.start, h.chars.end))
                    .collect();
                self.close_find(ctx);
            }
        }
    }

    /// Consume input owned by Find before egui or the editor binds it to a
    /// newline, workbench menu, or an edit in the underlying document.
    pub(super) fn find_keys(&mut self, ctx: &egui::Context) -> bool {
        if !self.find.visible {
            return false;
        }
        let (query, repl) =
            ctx.memory(|m| (m.has_focus(field_id(false)), m.has_focus(field_id(true))));
        let focused = query || repl;
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let mods = controls::key_modifiers(ctx);
        if key(Key::Escape) {
            self.close_find(ctx);
            return true;
        }
        if key(Key::F3) {
            self.jump_to_find_match(if mods.shift { -1 } else { 1 });
            return true;
        }
        if mods.alt && !self.find.preview {
            let mut toggle = true;
            if key(Key::C) {
                self.find.query.case_sensitive ^= true;
            } else if key(Key::W) {
                self.find.query.whole ^= true;
            } else if key(Key::R) {
                self.find.query.regex ^= true;
            } else if key(Key::L) {
                self.toggle_find_scope();
            } else if key(Key::P) {
                self.find.preserve ^= true;
            } else if key(Key::Enter) && !mods.ctrl {
                self.find_select_all(ctx);
                return true;
            } else {
                toggle = false;
            }
            if toggle {
                if !focused {
                    self.find.focus = Some(false);
                }
                self.refresh_find_options();
                ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
                return true;
            }
        }
        if !focused {
            return false;
        }
        if mods.ctrl && key(Key::H) && !mods.shift {
            self.begin_find(true);
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::CTRL, Key::H);
            });
            return true;
        }
        if mods.ctrl && key(Key::F) && !mods.shift {
            self.find.focus = Some(false);
            return true;
        }
        if key(Key::Tab) && !mods.ctrl {
            self.find.focus = Some(self.find.replacing && !repl);
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, egui::Event::Key { key: Key::Tab, .. }))
            });
            return true;
        }
        if key(Key::Enter) {
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key {
                            key: Key::Enter,
                            ..
                        }
                    )
                })
            });
            if self.find.replacing && (repl || mods.ctrl && mods.alt) {
                self.replace_find_match(mods.ctrl && mods.alt);
            } else {
                self.jump_to_find_match(if mods.shift { -1 } else { 1 });
            }
            return true;
        }
        !(mods.ctrl
            && (key(Key::S)
                || key(Key::P)
                || key(Key::W)
                || key(Key::N)
                || key(Key::Tab)
                || mods.shift && (key(Key::F) || key(Key::H))))
    }
}
impl VSCodeClone {
    pub(super) fn draw_preview_find(&mut self, ui: &mut Ui, editor: Rect) {
        if editor.width() < 74. {
            return;
        }
        let right = editor.right() - 28.;
        let width = (right - editor.left()).min(263.);
        let bar = Rect::from_min_size(
            Pos2::new(right - width, editor.top()),
            Vec2::new(width, 35.),
        );
        let border = CornerRadius {
            nw: 0,
            ne: 0,
            sw: 4,
            se: 4,
        };
        ui.interact(bar, field_id(false).with("bar"), Sense::click_and_drag());
        ui.painter().rect_filled(bar, border, PANEL_ALT());
        ui.painter()
            .rect_stroke(bar, border, Stroke::new(1., BORDER()), StrokeKind::Inside);
        let arrows = width > 120.;
        let input = Rect::from_min_size(
            bar.min + Vec2::splat(5.),
            Vec2::new((width - if arrows { 79. } else { 35. }).max(20.), 25.),
        );
        let focus = self.find.focus.take().is_some();
        if search_field(
            ui,
            input,
            &mut self.find.query.text,
            field_id(false),
            "Find",
            5.,
            focus,
            "",
        ) {
            self.find.anchor = 0;
            self.prepare_find();
            self.select_find_hit();
            ui.ctx().request_repaint();
        }
        let center = bar.right_center() - Vec2::X * 15.;
        if button(ui, center, icons::CLOSE, "Close (Escape)", false, true) {
            self.close_find(ui.ctx());
            return;
        }
        if arrows {
            for (dir, dx, glyph, title) in [
                (-1, 45., icons::ARROW_UP, "Previous Match (Shift+Enter)"),
                (1, 22., icons::ARROW_DOWN, "Next Match (Enter)"),
            ] {
                if button(
                    ui,
                    center - Vec2::X * dx,
                    glyph,
                    title,
                    false,
                    !self.find.hits.is_empty(),
                ) {
                    self.jump_to_find_match(dir);
                    ui.memory_mut(|m| m.request_focus(field_id(false)));
                }
            }
        }
    }
    pub(super) fn draw_find_widget(&mut self, ui: &mut Ui, editor: Rect) {
        if editor.width() < 75. {
            return;
        }
        let layout = self.editor_layout(editor);
        let right = if self
            .tabs
            .get(self.active_tab)
            .is_some_and(|t| t.diff_original.is_some())
        {
            editor.right() - 28.
        } else if layout.minimap.width() > 0. && layout.minimap.left() > layout.text.left() {
            layout.text.right() - 14.
        } else {
            layout.text.right() - 4.
        };
        let available = (right - editor.left()).max(64.);
        let width = available.min(419.);
        let replace = self.find.replacing;
        let h = if replace { 62. } else { 33. };
        let pos = Pos2::new((right - width).max(editor.left()), editor.top() + 4.);
        let area = Rect::from_min_size(pos, Vec2::new(width, h));
        let p = ui
            .painter()
            .with_clip_rect(ui.clip_rect().intersect(editor));
        ui.interact(area, field_id(false).with("bar"), Sense::click_and_drag());
        controls::popup(&p, area);
        let focus = self.find.focus.take();
        let editable = self
            .tabs
            .get(self.active_tab)
            .is_some_and(|t| t.editable() && t.markdown_mode == tabs::MarkdownMode::Source);
        let y = pos.y + 16.5;
        let show_count = width >= 306.;
        let show_arrows = width >= 158.;
        let show_scope = width >= 167.;
        let tools = if show_scope {
            101.
        } else if show_arrows {
            76.
        } else {
            26.
        };
        let margin = if width >= 245. {
            27.
        } else if width > 130. {
            22.
        } else {
            5.
        };
        let count_width = if show_count { 75. } else { 4. };
        let input_width = (width - margin - count_width - tools).max(20.);
        let options = input_width >= 130.;
        let input = Rect::from_min_size(pos + Vec2::new(margin, 4.), Vec2::new(input_width, 25.));
        let pad = if options { 69. } else { 5. };
        let changed = search_field(
            ui,
            input,
            &mut self.find.query.text,
            field_id(false),
            "Find",
            pad,
            focus == Some(false),
            &self.find.error,
        );
        if margin > 10.
            && button(
                ui,
                Pos2::new(pos.x + 15., area.center().y),
                if replace {
                    icons::CHEVRON_DOWN
                } else {
                    icons::CHEVRON_RIGHT
                },
                "Toggle Replace",
                false,
                editable,
            )
        {
            self.find.replacing ^= true;
            self.find.focus = Some(false);
        }
        if options {
            for (i, (icon, tip, active)) in [
                (
                    icons::CASE_SENSITIVE,
                    "Match Case (Alt+C)",
                    self.find.query.case_sensitive,
                ),
                (
                    icons::WHOLE_WORD,
                    "Match Whole Word (Alt+W)",
                    self.find.query.whole,
                ),
                (
                    icons::REGEX,
                    "Use Regular Expression (Alt+R)",
                    self.find.query.regex,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                if button(
                    ui,
                    Pos2::new(input.right() - 56. + i as f32 * 22., y),
                    icon,
                    tip,
                    active,
                    true,
                ) {
                    match i {
                        0 => self.find.query.case_sensitive ^= true,
                        1 => self.find.query.whole ^= true,
                        _ => self.find.query.regex ^= true,
                    }
                    self.find.focus = Some(false);
                    self.refresh_find_options();
                    ui.ctx().request_repaint();
                }
            }
        }
        if changed {
            self.prepare_find();
            self.select_find_hit();
            ui.ctx().request_repaint();
        }
        let total = self.find.hits.len();
        if show_count {
            let (summary, color) = if total == 0 {
                (
                    "No results".to_string(),
                    if self.find.query.text.is_empty() {
                        FG()
                    } else {
                        Color32::from_rgb(244, 135, 113)
                    },
                )
            } else if self.find.show_unknown {
                (format!("? of {total}"), FG())
            } else {
                (format!("{} of {total}", self.find.current + 1), FG())
            };
            label(
                &p,
                Rect::from_min_size(
                    Pos2::new(input.right() + 5., input.top()),
                    Vec2::new(count_width - 6., 24.),
                ),
                &summary,
                font(12.),
                color,
            );
        }
        let end = area.right() - 16.;
        if button(
            ui,
            Pos2::new(end, y),
            icons::CLOSE,
            "Close (Escape)",
            false,
            true,
        ) {
            self.close_find(ui.ctx());
            return;
        }
        if show_arrows {
            let x = end - if show_scope { 73. } else { 49. };
            if button(
                ui,
                Pos2::new(x, y),
                icons::ARROW_UP,
                "Previous Match (Shift+Enter)",
                false,
                total > 0,
            ) {
                self.jump_to_find_match(-1);
                self.find.focus = Some(false);
            }
            if button(
                ui,
                Pos2::new(x + 25., y),
                icons::ARROW_DOWN,
                "Next Match (Enter)",
                false,
                total > 0,
            ) {
                self.jump_to_find_match(1);
                self.find.focus = Some(false);
            }
        }
        if show_scope
            && button(
                ui,
                Pos2::new(end - 24., y),
                '\0',
                "Find in Selection (Alt+L)",
                self.find.scope.is_some(),
                true,
            )
        {
            self.toggle_find_scope();
            self.find.focus = Some(false);
        }
        if replace {
            let mut other = input.translate(Vec2::new(0., 28.));
            if !show_arrows {
                other.max.x = (area.right() - 5.).max(other.right());
            }
            let preserve = other.width() >= 55.;
            search_field(
                ui,
                other,
                &mut self.find.replacement,
                field_id(true),
                "Replace",
                if preserve { 25. } else { 4. },
                focus == Some(true),
                "",
            );
            if preserve
                && button(
                    ui,
                    Pos2::new(other.right() - 12., other.center().y),
                    icons::PRESERVE_CASE,
                    "Preserve Case (Alt+P)",
                    self.find.preserve,
                    true,
                )
            {
                self.find.preserve ^= true;
                self.find.focus = Some(true);
            }
            if show_arrows {
                for (i, icon, tip) in [
                    (0, icons::REPLACE, "Replace (Enter)"),
                    (1, icons::REPLACE_ALL, "Replace All (Ctrl+Alt+Enter)"),
                ] {
                    if button(
                        ui,
                        Pos2::new(other.right() + 13. + 25. * i as f32, other.center().y),
                        icon,
                        tip,
                        false,
                        editable && total > 0,
                    ) {
                        self.replace_find_match(i == 1);
                    }
                }
            }
        }
        if !self.find.error.is_empty() {
            let error =
                Rect::from_min_size(area.left_bottom() + Vec2::Y * 3., Vec2::new(width, 26.));
            p.rect_filled(error, 4, PANEL_ALT());
            label(
                &p,
                error.shrink2(Vec2::new(7., 0.)),
                &self.find.error,
                font(12.),
                Color32::from_rgb(244, 135, 113),
            );
        }
        if self.find.focus.is_some() {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_hits_use_distinct_byte_and_editor_positions() {
        let mut find = Find::default();
        find.query.text = "é\nB".into();
        let text = "😀é\nb  é\nB";
        assert!(find.refresh(text));
        assert_eq!(find.hits.len(), 2);
        let first = &find.hits[0];
        assert_eq!(first.start, (0, 1));
        assert_eq!(first.end, (1, 1));
        assert_eq!(first.bytes, 4..8);
        assert_eq!(first.chars, 1..4);
        assert!(!find.refresh(text));
        find.query.case_sensitive = true;
        assert!(find.refresh(text));
        assert_eq!(find.hits.len(), 1);
        find.scope = Some(4..8);
        find.refresh(text);
        assert!(find.hits.is_empty());
    }
}
