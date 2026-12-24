use super::*;
use controls::{label, search_field, tool_button as button};
use matching::Query;
use std::ops::Range;

#[derive(Clone, Debug)]
struct Hit {
    cell: usize,
    output: bool,
    bytes: Range<usize>,
}

#[derive(Clone)]
pub(super) struct Search {
    pub visible: bool,
    pub input: bool,
    pub(super) replace: bool,
    template: String,
    preserve: bool,
    focus: Option<bool>,
    query: Query,
    error: String,
    hits: Vec<Hit>,
    selected: usize,
    scope: Option<Range<usize>>,
    code: bool,
    markdown: bool,
    outputs: bool,
    filters: bool,
    signature: Option<u64>,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            visible: false,
            input: false,
            replace: false,
            template: String::new(),
            preserve: false,
            focus: None,
            query: Default::default(),
            error: String::new(),
            hits: vec![],
            selected: 0,
            scope: None,
            code: true,
            markdown: true,
            outputs: true,
            filters: false,
            signature: None,
        }
    }
}

fn field(id: u64, replace: bool) -> egui::Id {
    egui::Id::unique(("notebook-search", id, replace))
}

impl Search {
    fn accepts(&self, index: usize, kind: Kind) -> bool {
        self.scope.as_ref().is_none_or(|r| r.contains(&index))
            && if kind == Kind::Markdown {
                self.markdown
            } else {
                self.code
            }
    }
    fn scan(&mut self, doc: &Document, from: (usize, usize)) {
        self.hits.clear();
        self.selected = 0;
        self.error.clear();
        let pattern = match self.query.compile() {
            Ok(p) => p,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        // Bound match storage for a zero-width pattern in a large notebook.
        const LIMIT: usize = 100_000;
        for (i, cell) in doc.cells.iter().enumerate() {
            if self.scope.as_ref().is_some_and(|r| !r.contains(&i)) {
                continue;
            }
            if self.accepts(i, cell.kind) {
                self.hits.extend(
                    pattern
                        .ranges(&cell.source)
                        .take(LIMIT - self.hits.len())
                        .map(|bytes| Hit {
                            cell: i,
                            output: false,
                            bytes,
                        }),
                );
            }
            if self.outputs && !self.replace && !cell.outputs().is_empty() {
                let text = output::full_text(cell);
                self.hits
                    .extend(
                        pattern
                            .ranges(&text)
                            .take(LIMIT - self.hits.len())
                            .map(|bytes| Hit {
                                cell: i,
                                output: true,
                                bytes,
                            }),
                    );
            }
            if self.hits.len() == LIMIT {
                break;
            }
        }
        self.selected = self
            .hits
            .iter()
            .position(|h| (h.cell, if h.output { usize::MAX } else { h.bytes.start }) >= from)
            .unwrap_or(0);
    }
    fn current(&self) -> Option<&Hit> {
        self.hits.get(self.selected)
    }
    pub fn output_hit(&self, cell: usize) -> bool {
        self.visible
            && self
                .current()
                .is_some_and(|hit| hit.output && hit.cell == cell)
    }
    pub fn paint(&self, p: &egui::Painter, r: Rect, g: &egui::Galley, i: usize) {
        if !self.visible || self.hits.is_empty() {
            return;
        }
        let start = self.hits.partition_point(|h| h.cell < i);
        let mut chars = 0;
        let mut byte = 0;
        let p = p.with_clip_rect(p.clip_rect().intersect(r.expand(1.)));
        for (n, hit) in self
            .hits
            .iter()
            .enumerate()
            .skip(start)
            .take_while(|(_, h)| h.cell == i && !h.output)
        {
            let Some(prefix) = g.job.text.get(byte..hit.bytes.start) else {
                continue;
            };
            let Some(text) = g.job.text.get(hit.bytes.clone()) else {
                continue;
            };
            chars += prefix.chars().count();
            let a = g.pos_from_cursor(egui::text::CCursor::new(chars));
            chars += text.chars().count();
            byte = hit.bytes.end;
            let b = g.pos_from_cursor(egui::text::CCursor::new(chars));
            let color = if n == self.selected {
                themed("editor.findMatchBackground", Color32::from_rgb(105, 72, 41))
            } else {
                themed(
                    "editor.findMatchHighlightBackground",
                    Color32::from_rgba_unmultiplied(225, 162, 45, 95),
                )
            };
            let min = r.min + a.min.to_vec2();
            let max = r.min + b.max.to_vec2();
            if b.top() > a.top() + 1. {
                p.rect_filled(
                    Rect::from_min_max(min, Pos2::new(r.right(), min.y + a.height())),
                    2,
                    color,
                );
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(r.left(), max.y - b.height()), max),
                    2,
                    color,
                );
                if max.y - min.y > a.height() + b.height() {
                    p.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(r.left(), min.y + a.height()),
                            Pos2::new(r.right(), max.y - b.height()),
                        ),
                        0,
                        color,
                    );
                }
            } else {
                p.rect_filled(
                    Rect::from_min_max(min, Pos2::new(max.x.max(min.x + 2.), max.y)),
                    2,
                    color,
                );
            }
        }
    }
}

impl View {
    fn rescan(&mut self, from: (usize, usize), reveal: bool) {
        self.find.scan(&self.doc, from);
        self.find.signature = self.signature;
        if reveal {
            self.jump(0);
        }
    }
    fn jump(&mut self, delta: isize) {
        let n = self.find.hits.len();
        if n == 0 {
            return;
        }
        self.find.selected = (self.find.selected as isize + delta).rem_euclid(n as isize) as usize;
        let Some(hit) = self.find.current().cloned() else {
            return;
        };
        for idx in self.doc.breadcrumbs(hit.cell) {
            if let Some(cell) = self.doc.cells.get(idx) {
                self.folded.remove(&cell.key);
            }
        }
        let Some(cell) = self.doc.cells.get(hit.cell) else {
            return;
        };
        if hit.output || cell.input_hidden() {
            self.select(hit.cell, false);
        } else {
            let Some(before) = cell.source.get(..hit.bytes.start) else {
                return;
            };
            let Some(found) = cell.source.get(hit.bytes) else {
                return;
            };
            let a = before.chars().count();
            let end = a + found.chars().count();
            self.select(hit.cell, false);
            self.selection = (a, end);
            self.cursor = Some(self.selection);
            self.editing = true;
        }
        self.focus = !self.find.input;
    }
    fn replace_hits(&mut self, all: bool) {
        let Ok(pattern) = self.find.query.compile() else {
            return;
        };
        let Some(hit) = self.find.current().cloned() else {
            return;
        };
        let mut from = (hit.cell, hit.bytes.start);
        let mut changed = false;
        if all {
            for (i, c) in self.doc.cells.iter_mut().enumerate() {
                if !self.find.accepts(i, c.kind) {
                    continue;
                }
                let (text, n, _) = pattern.replace(
                    &c.source,
                    0..c.source.len(),
                    &self.find.template,
                    self.find.preserve,
                    false,
                );
                if n > 0 && text != c.source {
                    c.source = text;
                    changed = true
                }
            }
        } else if !hit.output
            && let Some(c) = self.doc.cells.get_mut(hit.cell)
            && let Some(text) = pattern.replacement_at(
                &c.source,
                hit.bytes.clone(),
                &self.find.template,
                self.find.preserve,
            )
        {
            from.1 += text.len() + usize::from(hit.bytes.is_empty());
            c.source.replace_range(hit.bytes, &text);
            changed = true;
        }
        if changed {
            self.change();
        }
        self.rescan(from, true);
    }
    fn close_search(&mut self) {
        self.find.visible = false;
        self.find.input = false;
        self.find.filters = false;
        self.find.scope = None;
        self.find.hits.clear();
        self.focus = true;
        self.focused = true;
        if self.editing {
            self.cursor = Some(self.selection);
        }
    }
    fn toggle_scope(&mut self) {
        self.find.scope = if self.find.scope.is_some() {
            None
        } else {
            Some(self.range())
        };
        self.rescan((0, 0), true);
    }
    pub(super) fn ensure_find(&mut self) {
        if self.find.visible && self.find.signature != self.signature {
            let from = self
                .find
                .current()
                .map(|h| (h.cell, h.bytes.start))
                .unwrap_or((self.selected, 0));
            self.rescan(from, false);
        }
    }
}
impl VSCodeClone {
    pub(in crate::app) fn begin_notebook_find(&mut self, replace: bool) {
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|tab| tab.notebook_editor())
        else {
            return;
        };
        let mut v = tab.take_book();
        if v.error.is_none() {
            if v.editing && !v.find.input {
                let (a, b) = v.selection;
                let text = v
                    .source()
                    .chars()
                    .skip(a.min(b))
                    .take(a.abs_diff(b))
                    .collect::<String>();
                if !text.is_empty() && !text.contains('\n') {
                    v.find.query.text = text
                }
            }
            v.find.visible = true;
            v.find.input = true;
            v.find.replace = replace && tab.editable();
            v.find.focus = Some(false);
            v.focus = false;
            v.focused = true;
            let i = v.selected;
            v.rescan((i, 0), false);
            self.editor_focus_request = false;
            self.explorer.focused = false;
        }
        tab.store_book(v);
    }
    pub(in crate::app) fn notebook_find_keys(&mut self, ctx: &egui::Context) -> bool {
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.notebook_editor())
        else {
            return false;
        };
        if !tab.notebook.as_ref().is_some_and(|v| v.find.visible) {
            return false;
        }
        let mut v = tab.take_book();
        v.ensure_find();
        let edit = tab.editable();
        let repl = ctx.memory(|m| m.has_focus(field(tab.view_id, true)));
        let focused =
            v.find.input || repl || ctx.memory(|m| m.has_focus(field(tab.view_id, false)));
        let k = |key| ctx.input(|i| i.key_pressed(key));
        let m = controls::key_modifiers(ctx);
        let cmd = m.ctrl || m.command;
        let mut consume = true;
        if k(Key::Escape) && (focused || v.focused) {
            if v.find.filters {
                v.find.filters = false;
            } else {
                v.close_search();
            }
        } else if k(Key::F3) || (focused && k(Key::Enter) && !repl && !cmd) {
            v.jump(if m.shift { -1 } else { 1 });
        } else if focused && k(Key::Tab) {
            if v.find.replace {
                v.find.focus = Some(!repl)
            }
        } else if focused && edit && v.find.replace && k(Key::Enter) && (repl || cmd && m.alt) {
            v.replace_hits(cmd && m.alt);
            v.find.focus = Some(repl);
        } else if focused && cmd && !m.shift && (k(Key::F) || k(Key::H)) {
            v.find.replace = edit && k(Key::H);
            v.find.focus = Some(false);
            v.rescan((0, 0), true);
        } else if focused
            && m.alt
            && (k(Key::C) || k(Key::W) || k(Key::R) || k(Key::P) || k(Key::L))
        {
            if k(Key::C) {
                v.find.query.case_sensitive ^= true
            }
            if k(Key::W) {
                v.find.query.whole ^= true
            }
            if k(Key::R) {
                v.find.query.regex ^= true
            }
            if k(Key::P) {
                v.find.preserve ^= true
            }
            if k(Key::L) {
                v.toggle_scope()
            }
            v.rescan((0, 0), true);
        } else {
            consume = false
        }
        if tab.store_book(v) {
            self.last_edit_at = Some(Instant::now())
        }
        if consume {
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }
                    )
                })
            });
            ctx.request_repaint();
            return true;
        }
        focused && !(cmd && (k(Key::S) || k(Key::P) || k(Key::W)))
    }
}
impl View {
    pub(super) fn draw_search(&mut self, ui: &mut Ui, editor: Rect, id: u64, bar: f32, edit: bool) {
        let width = (editor.width() - 22.).clamp(90., 427.);
        let pos = Pos2::new(
            (editor.right() - 19. - width).max(editor.left()),
            editor.top() + bar,
        );
        let size = Vec2::new(width, if self.find.replace { 63. } else { 34. });
        let area = Rect::from_min_size(pos, size);
        let p = ui.painter().clone();
        let first = field(id, false);
        let second = field(id, true);
        ui.interact(area, first.with("bar"), Sense::click_and_drag());
        controls::popup(&p, area);
        let x = area.right();
        let y = area.top() + 17.;
        let tools = width >= 185.;
        let count = width >= 316.;
        let margin = if width < 160. { 5. } else { 25. };
        let mut input_width = width - margin - if tools { 98. } else { 27. };
        if count {
            input_width -= 70.
        }
        let bounds = Rect::from_min_size(pos + Vec2::new(margin, 4.), Vec2::new(input_width, 26.));
        let options = input_width > 148.;
        let focus = self.find.focus.take();
        let mut changed = search_field(
            ui,
            bounds,
            &mut self.find.query.text,
            first,
            "Find",
            if options { 92. } else { 5. },
            focus == Some(false),
            &self.find.error,
        );
        if margin > 5.
            && button(
                ui,
                Pos2::new(pos.x + 13., area.center().y),
                if self.find.replace {
                    icons::CHEVRON_DOWN
                } else {
                    icons::CHEVRON_RIGHT
                },
                "Toggle Replace",
                false,
                edit,
            )
        {
            self.find.replace ^= true;
            self.find.focus = Some(false);
            changed = true;
        }
        if options {
            for (i, (icon, tip, on)) in [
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
                (
                    icons::FILTER,
                    "Filter",
                    self.find.filters
                        || !self.find.code
                        || !self.find.markdown
                        || !self.find.outputs,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                if button(
                    ui,
                    Pos2::new(bounds.right() - 78. + i as f32 * 22., y),
                    icon,
                    tip,
                    on,
                    true,
                ) {
                    match i {
                        0 => self.find.query.case_sensitive ^= true,
                        1 => self.find.query.whole ^= true,
                        2 => self.find.query.regex ^= true,
                        _ => self.find.filters ^= true,
                    }
                    changed |= i < 3;
                    self.find.focus = Some(false);
                }
            }
        }
        if changed {
            self.find.input = true;
            self.rescan((0, 0), true);
            ui.ctx().request_repaint();
        }
        let has = !self.find.hits.is_empty();
        if count {
            let title = if !has {
                "No results".to_owned()
            } else {
                format!("{} of {}", self.find.selected + 1, self.find.hits.len())
            };
            let color = if has || self.find.query.text.is_empty() {
                FG()
            } else {
                Color32::from_rgb(244, 135, 113)
            };
            label(
                &p,
                Rect::from_min_size(bounds.right_top() + Vec2::new(2., -1.), Vec2::new(68., 26.)),
                &title,
                font(13.),
                color,
            );
        }
        if tools {
            for (delta, offset, icon, tip) in [
                (-1, 86., icons::ARROW_UP, "Previous Match (Shift+Enter)"),
                (1, 63., icons::ARROW_DOWN, "Next Match (Enter)"),
            ] {
                if button(ui, Pos2::new(x - offset, y), icon, tip, false, has) {
                    self.jump(delta);
                    self.find.focus = Some(false);
                }
            }
            if button(
                ui,
                Pos2::new(x - 41., y),
                '\0',
                "Find in Selection (Alt+L)",
                self.find.scope.is_some(),
                true,
            ) {
                self.toggle_scope();
                self.find.focus = Some(false);
            }
        }
        if button(
            ui,
            Pos2::new(x - 18., y),
            icons::CLOSE,
            "Close (Escape)",
            false,
            true,
        ) {
            self.close_search();
            ui.ctx().request_repaint();
            return;
        }
        if self.find.replace {
            let area = bounds.translate(Vec2::Y * 29.);
            search_field(
                ui,
                area,
                &mut self.find.template,
                second,
                "Replace",
                if options { 28. } else { 5. },
                focus == Some(true),
                "",
            );
            if options
                && button(
                    ui,
                    area.right_center() - Vec2::X * 12.,
                    icons::PRESERVE_CASE,
                    "Preserve Case (Alt+P)",
                    self.find.preserve,
                    true,
                )
            {
                self.find.preserve ^= true;
                self.find.focus = Some(true);
            }
            for (i, icon, tip) in [
                (0, icons::REPLACE, "Replace (Enter)"),
                (1, icons::REPLACE_ALL, "Replace All (Ctrl+Alt+Enter)"),
            ] {
                if area.right() + 24. * (i + 1) as f32 > x {
                    continue;
                }
                if button(
                    ui,
                    area.right_center() + Vec2::X * (15. + i as f32 * 23.),
                    icon,
                    tip,
                    false,
                    has && edit,
                ) {
                    self.replace_hits(i == 1);
                    self.find.focus = Some(true);
                }
            }
        }
        if self.find.filters {
            let at = Pos2::new(
                (bounds.right() - 152.).max(editor.left()),
                area.bottom() + 2.,
            );
            let popup = Rect::from_min_size(at, Vec2::new(165., 82.));
            ui.interact(popup, first.with("filter"), Sense::click_and_drag());
            controls::popup(&p, popup);
            for (i, (on, name)) in [
                (self.find.markdown, "Markdown Source"),
                (self.find.code, "Code Cell Source"),
                (self.find.outputs, "Code Cell Output"),
            ]
            .into_iter()
            .enumerate()
            {
                let row = Rect::from_min_size(
                    at + Vec2::new(5., 5. + i as f32 * 24.),
                    Vec2::new(155., 24.),
                );
                let allowed = i != 2 || !self.find.replace;
                let response = ui.interact(row, first.with(i), Sense::click());
                if allowed && response.hovered() {
                    p.rect_filled(row, 3, HOVER());
                }
                if on && allowed {
                    p.text(
                        row.left_center() + Vec2::X * 10.,
                        Align2::CENTER_CENTER,
                        icons::CHECK.to_string(),
                        font(14.),
                        FG(),
                    );
                }
                label(
                    &p,
                    Rect::from_min_max(row.min + Vec2::X * 23., row.max),
                    name,
                    font(13.),
                    if allowed { FG() } else { FG_DISABLED() },
                );
                if response.clicked() && allowed {
                    match i {
                        0 => self.find.markdown ^= true,
                        1 => self.find.code ^= true,
                        _ => self.find.outputs ^= true,
                    }
                    self.rescan((0, 0), true);
                    self.find.focus = Some(false);
                }
            }
            if ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !popup.contains(p) && !area.contains(p))
            }) {
                self.find.filters = false;
            }
        }
        let typing = ui.memory(|m| m.has_focus(first) || m.has_focus(second));
        self.find.input = typing || self.find.focus.is_some() || self.find.filters;
        if self.find.input {
            self.focus = false;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> View {
        let mut v = View::default();
        v.doc.insert(0, Kind::Markdown, "# Term 10");
        v.doc.insert(1, Kind::Code, "éterm = 2\nterm = 9");
        v.doc.cells[1].raw["outputs"] =
            json!([{"output_type":"stream","name":"stdout","text":["Term 15\n"]}]);
        v.doc.insert(2, Kind::Raw, "term\n");
        v.find.visible = true;
        v.find.input = true;
        v.find.query.text = "term".into();
        v.rescan((0, 0), true);
        v
    }
    #[test]
    fn matches_inputs_and_outputs_in_display_order() {
        let mut v = fixture();
        assert_eq!(v.find.hits.len(), 5);
        assert_eq!((v.selected, v.selection), (0, (2, 6)));
        v.jump(1);
        assert_eq!((v.selected, v.selection), (1, (1, 5)));
        v.jump(2);
        assert!(v.find.output_hit(1));
        v.jump(2);
        assert_eq!(v.selected, 0);
        v.jump(-1);
        assert_eq!(v.selected, 2);
        v.find.query.whole = true;
        v.rescan((0, 0), false);
        assert_eq!(v.find.hits.len(), 4);
        v.find.query.case_sensitive = true;
        v.rescan((0, 0), false);
        assert_eq!(v.find.hits.len(), 2);
    }

    #[test]
    fn source_replacements_preserve_outputs_and_honor_scope() {
        let mut v = fixture();
        v.find.replace = true;
        v.find.query.regex = true;
        v.find.query.text = r"(term) = (\d+)".into();
        v.find.template = "$1=$2+1".into();
        v.rescan((0, 0), true);
        v.replace_hits(false);
        assert_eq!(v.source(), "éterm=2+1\nterm = 9");
        v.replace_hits(true);
        assert_eq!(v.source(), "éterm=2+1\nterm=9+1");
        v.find.query.regex = false;
        v.find.query.text = "term".into();
        v.find.template = "Σ".into();
        v.find.scope = Some(0..2);
        v.rescan((0, 0), true);
        v.replace_hits(true);
        assert_eq!(v.doc.cells[0].source, "# Σ 10");
        assert_eq!(v.doc.cells[1].source, "éΣ=2+1\nΣ=9+1");
        assert_eq!(v.doc.cells[2].source, "term\n");
        assert_eq!(output::full_text(&v.doc.cells[1]), "Term 15\n");
    }
}
