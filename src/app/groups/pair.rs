//! Split in Group has a single document, tab, undo stack and language server.
//! Only caret, selection, folds and scroll state belong to individual sides.
use super::*;
use serde_json::{Value, json};

#[derive(Clone)]
pub(in crate::app) struct Pair {
    previous: String,
    second: bool,
    pub ratio: f32,
    line: usize,
    col: usize,
    height: f32,
    viewport: viewport::State,
    folded: HashSet<usize>,
    multi: multicursor::State,
    selection: Option<(usize, usize)>,
    restore: bool,
    pairs: typing::Pairs,
}
impl Pair {
    pub fn new(tab: &EditorTab) -> Self {
        Self {
            previous: tab.content.clone(),
            second: true,
            ratio: 0.5,
            line: tab.cursor_line,
            col: tab.cursor_col,
            height: tab.viewport_height,
            viewport: tab.viewport.clone(),
            folded: tab.folded_lines.clone(),
            multi: tab.multi.clone(),
            selection: tab.selection_request,
            restore: true,
            pairs: tab.pairs.clone(),
        }
    }
    pub fn save(&self) -> Value {
        json!({"focusSecond":self.second,"ratio":self.ratio,"line":self.line,"column":self.col,
                "scroll":[self.viewport.offset.x,self.viewport.offset.y],"wrap":self.viewport.wrap,"folds":self.folded})
    }
    pub fn load(tab: &EditorTab, v: &Value) -> Option<Box<Self>> {
        if !v.is_object() || !tab.editable() || tab.comparison() {
            return None;
        }
        let mut p = Self::new(tab);
        p.second = v["focusSecond"].as_bool().unwrap_or(true);
        p.ratio = v["ratio"].as_f64().unwrap_or(0.5).clamp(0.05, 0.95) as f32;
        p.line = (v["line"].as_u64().unwrap_or(0) as usize)
            .min(tab.content.split('\n').count().saturating_sub(1));
        p.col = (v["column"].as_u64().unwrap_or(0) as usize)
            .min(tab.content.split('\n').nth(p.line)?.chars().count());
        p.folded = v["folds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_u64().map(|i| i as usize))
            .collect();
        p.viewport.wrap = v["wrap"].as_bool();
        p.viewport.offset = Vec2::new(
            v["scroll"][0].as_f64().unwrap_or(0.) as f32,
            v["scroll"][1].as_f64().unwrap_or(0.) as f32,
        );
        p.viewport.restoring_scroll = true;
        Some(Box::new(p))
    }
}
impl EditorTab {
    pub(in crate::app) fn update_pair(&mut self) {
        let Some(p) = self.pair.as_mut().filter(|p| p.previous != self.content) else {
            return;
        };
        let change = super::anchors::Change::between(&p.previous, &self.content);
        let caret = char_index_at_line_col(&p.previous, p.line, p.col);
        change.selections(&mut p.selection, &mut p.viewport, &mut p.multi, caret);
        change.folds(&mut p.folded);
        p.pairs.changed(&p.previous, &self.content);
        if let Some((_, at)) = p.selection {
            (p.line, p.col) = line_col_at_char(&self.content, at);
        }
        p.previous.clone_from(&self.content);
    }
    fn flip_pair(&mut self) {
        let Some(p) = self.pair.as_mut() else { return };
        use std::mem::swap;
        swap(&mut self.cursor_line, &mut p.line);
        swap(&mut self.cursor_col, &mut p.col);
        swap(&mut self.viewport_height, &mut p.height);
        swap(&mut self.viewport, &mut p.viewport);
        swap(&mut self.folded_lines, &mut p.folded);
        swap(&mut self.multi, &mut p.multi);
        swap(&mut self.selection_request, &mut p.selection);
        swap(&mut self.restore_position, &mut p.restore);
        swap(&mut self.pairs, &mut p.pairs);
        p.second = !p.second;
    }
}

impl VSCodeClone {
    pub(in crate::app) fn pair_action(&mut self, action: &str) {
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.editable() && !t.comparison())
        else {
            return;
        };
        if action == "pair-toggle" || action == "pair-join" || action == "pair-split" {
            let create = action == "pair-split" || action == "pair-toggle" && tab.pair.is_none();
            if create {
                if tab.pair.is_some() {
                    return;
                }
                tab.markdown_mode = tabs::MarkdownMode::Source;
                tab.pair = Some(Box::new(Pair::new(tab)));
                tab.preview = false;
            } else {
                tab.pair = None;
            }
            tab.restore_position = true;
            tab.viewport.restoring_scroll = true;
        } else if let Some(pair) = &tab.pair {
            if action == "pair-other" || (action == "pair-second") != pair.second {
                tab.flip_pair();
            }
        }
        self.editor_scroll_target = None;
        self.editor_focus_request = true;
        self.terminal_focused = false;
    }

    pub(in crate::app) fn draw_pair(&mut self, ui: &mut Ui, rect: Rect) {
        let direction = self.str_setting("workbench.editor.splitInGroupLayout", "horizontal");
        let rows = direction == "vertical" || direction == "auto" && rect.height() > rect.width();
        let tab = &mut self.tabs[self.active_tab];
        tab.update_pair();
        let pair = tab.pair.as_mut().unwrap();
        let tree = Tree::pair(rows, pair.ratio);
        let mut layout = tree.layout(rect);
        let sash = layout.sashes.pop().unwrap();
        let hit = sash.hit_rect();
        if ui.input(|i| i.pointer.any_pressed())
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
            && rect.contains(pos)
            && !hit.contains(pos)
            && pair.second != layout.groups[1].contains(pos)
        {
            tab.flip_pair();
            self.editor_scroll_target = None;
            self.editor_focus_request = true;
        }
        let focused = self.grid.loaded == self.focused_editor_group;
        let active = usize::from(tab.pair.as_ref().unwrap().second);
        let target = self.editor_scroll_target.take();
        // Temporarily mount the other view first, leaving the active one
        // installed for Find, editor actions, LSP and the status bar.
        for part in [1 - active, active] {
            self.tabs[self.active_tab].flip_pair();
            let area = layout.groups[part];
            let is_active = part == active && focused;
            if part == active {
                self.editor_scroll_target = target;
            }
            if area.width() < 16. || area.height() < 16. {
                continue;
            }
            ui.push_id(("paired-editor", part), |ui| {
                ui.set_clip_rect(area.intersect(ui.clip_rect()));
                self.paint_source(ui, area, None, is_active);
                self.draw_editor_chrome(ui, area);
                if is_active && self.find.visible {
                    self.draw_find_widget(ui, area);
                }
            });
        }
        let response = ui.interact(
            hit,
            ui.scope_id().with("pair-sash"),
            Sense::click_and_drag(),
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(sash.cursor());
        }
        let active = response.dragged() || response.hovered();
        ui.painter().rect_filled(
            sash.line.expand(if active { 1.5 } else { 0.5 }),
            0,
            if active { LINK() } else { BORDER() },
        );
        let Some(pair) = self
            .tabs
            .get_mut(self.active_tab)
            .and_then(|t| t.pair.as_mut())
        else {
            return;
        };
        if response.double_clicked() {
            pair.ratio = 0.5;
        } else if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let mut split = tree;
            split.resize(&sash, Some(sash.value(pos)));
            pair.ratio = split.ratio();
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alternate_editor_swaps_only_view_state() {
        let mut doc = EditorTab::untitled(1);
        doc.content = "one\ntwo\nthree\n".into();
        doc.cursor_line = 1;
        doc.viewport.offset.y = 25.;
        doc.pair = Some(Box::new(Pair::new(&doc)));
        doc.cursor_line = 2;
        doc.viewport.offset.y = 55.;
        doc.content.push('x');
        doc.flip_pair();
        assert_eq!(doc.cursor_line, 1);
        assert_eq!(doc.viewport.offset.y, 25.);
        assert!(doc.content.ends_with('x'));
        doc.flip_pair();
        assert_eq!(doc.cursor_line, 2);
        let (files, active) = session::save_group(&[doc], 0);
        let (mut tabs, _) = session::load_group(
            &json!({"files":files,"activeFile":active,"version":2}),
            false,
        )
        .unwrap();
        tabs[0].flip_pair();
        assert_eq!(tabs[0].cursor_line, 1);
        assert_eq!(tabs[0].viewport.offset.y, 25.);
    }
}
