use super::*;
use editor_layout::EditorLayout;
use viewport::Rows;

pub(in crate::app) struct Frame {
    pub rect: Rect,
    pub left: Option<Rect>,
    pub right: Rect,
    pub overview: Rect,
    pub gutter: f32,
    pub alignment: Rc<Alignment>,
    pub old_rows: Rows,
    pub script: Rc<Script>,
    pub original: Arc<str>,
    pub highlights: HashMap<usize, Rc<Highlight>>,
    pub line_numbers: bool,
    pub cursor: usize,
    pub left_selection: Option<(usize, usize)>,
    pub left_focused: bool,
    pub tab_size: usize,
    pub guides: bool,
}

impl Frame {
    pub fn chrome(&self, rect: Rect) -> EditorLayout {
        let mut ruler = rect;
        ruler.min.x = (rect.right() - 14.).max(rect.left());
        let mut gutter = rect;
        gutter.max.x = (gutter.left() + self.gutter).min(rect.left() + rect.width() * 0.6);
        let text = Rect::from_min_max(gutter.right_top(), ruler.left_bottom());
        EditorLayout {
            text,
            gutter,
            ruler,
            minimap: Rect::from_min_size(ruler.min, Vec2::ZERO),
        }
    }
    pub fn configure(&self, options: &mut viewport::Options) {
        options.wrap_width = f32::INFINITY;
        if options.padding > 0. {
            options.padding += editor_line_height() * 2.;
        }
        options.hidden = self
            .alignment
            .modified
            .iter()
            .enumerate()
            .filter_map(|(i, at)| at.is_none().then_some(i))
            .collect();
    }
    pub fn fits(&self, g: &egui::Galley) -> bool {
        self.alignment.modified.len() == g.rows.len()
    }
    pub fn modified_rows(&self, galley: Arc<egui::Galley>) -> Rows {
        Rows::aligned(galley, &self.alignment.modified, self.alignment.rows.len())
    }
    pub(super) fn left_text(&self) -> Rect {
        let rect = self.left.unwrap_or(self.right);
        let mut result = rect;
        result.min.x +=
            (self.gutter - if self.left.is_some() { 1. } else { 0. }).min(rect.width() * 0.6);
        result.max.x -= 14.;
        result
    }
}

pub(super) fn use_side(mode: Mode, width: f32, side: bool, auto: bool, threshold: f32) -> bool {
    width >= 300.
        && match mode {
            Mode::Auto => side && (!auto || width >= threshold),
            Mode::Side => true,
            Mode::Inline => false,
        }
}
fn geometry(rect: Rect, side: bool, ratio: f32) -> (Option<Rect>, Rect, Rect) {
    let mut overview = rect;
    overview.min.x = rect.right() - (rect.width() * 0.1).min(30.);
    let mut right = rect;
    right.max.x = overview.left();
    let left = if side {
        let mut left = right;
        let half = (right.width() * ratio)
            .round()
            .clamp(130., right.width() - 110.);
        right.min.x += half;
        left.max.x = right.min.x - 35.;
        Some(left)
    } else {
        None
    };
    (left, right, overview)
}

impl VSCodeClone {
    pub(super) fn comparison_frame(&mut self, ui: &mut Ui, rect: Rect) -> Option<Frame> {
        let tab = self.tabs.get(self.active_tab)?;
        let state = tab.diff_original.as_ref()?;
        let side = use_side(
            state.mode,
            rect.width(),
            self.custom_setting("diffEditor.renderSideBySide", true),
            self.custom_setting("diffEditor.useInlineViewWhenSpaceIsLimited", true),
            self.num_setting("diffEditor.renderSideBySideInlineBreakpoint", 900.),
        );
        let fold = self.comparison_folding();
        let (left, right, overview) = geometry(rect, side, state.ratio);
        let mut options = self.viewport_options(ui, tab, left.unwrap_or(right), &[]);
        let line_numbers = self.str_setting("editor.lineNumbers", "on") != "off";
        let digits = state
            .script
            .old_count
            .max(state.script.new_count)
            .max(1)
            .ilog10();
        let extra = digits.saturating_sub(2) as f32 * options.cell;
        let gutter = match (side, line_numbers) {
            (true, true) => 61. + extra,
            (false, true) => 120. + extra * 2.,
            (true, false) => 29.,
            _ => 45.,
        };
        let guides = self.custom_setting("editor.guides.indentation", true);
        let colorize = self.custom_setting("editor.bracketPairColorization.enabled", true);
        let ext = Self::syntax_extension_for(tab);
        let wheel = self
            .num_setting("editor.mouseWheelScrollSensitivity", 1.)
            .clamp(0.01, 100.)
            * if cfg!(target_os = "linux") { 0.625 } else { 1. };
        let tab = &mut self.tabs[self.active_tab];
        if ui.rect_contains_pointer(rect) && !ui.rect_contains_pointer(right) {
            let delta = ui.input(|i| i.smooth_scroll_delta);
            tab.viewport.offset = (tab.viewport.offset - delta * wheel).max(Vec2::ZERO);
        }
        let state = tab.diff_original.as_mut()?;
        let mut alignment = state.align(side, fold);
        // Navigation, Find and edits may land inside a collapsed region.
        if alignment.modified.get(tab.cursor_line) == Some(&None) {
            let mut begin = tab.cursor_line;
            while begin > 0 && alignment.modified[begin - 1].is_none() {
                begin -= 1;
            }
            state.expanded.insert(begin);
            state.layout = None;
            alignment = state.align(side, fold);
        }
        let left_ext = state
            .path()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .unwrap_or(&ext);
        let old = state.left_syntax.get(&state.left, left_ext, colorize);
        let mut positions = alignment.original.clone();
        if !side {
            for row in &alignment.rows {
                if row.change.is_none()
                    && let Some(i) = row.old
                {
                    positions[i] = None;
                }
            }
        }
        options.wrap_width = f32::INFINITY;
        options.hidden = positions
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.is_none().then_some(i))
            .collect();
        let old_rows = Rows::aligned(
            options.layout(ui, &old, &[]),
            &positions,
            alignment.rows.len(),
        );
        let mut highlights = HashMap::new();
        if !state.script.changes.is_empty() {
            let new = tab.syntax.get(&tab.content, &ext, colorize);
            let top = (tab.viewport.offset.y / editor_line_height()).floor() as usize;
            let end = top + (rect.height() / editor_line_height()).ceil() as usize + 7;
            for (at, row) in alignment
                .rows
                .iter()
                .enumerate()
                .take(end)
                .skip(top.saturating_sub(6))
            {
                let Some(i) = row.change else {
                    continue;
                };
                let c = &state.script.changes[i];
                let j = row
                    .old
                    .map(|n| n - c.old.start)
                    .or_else(|| row.new.map(|n| n - c.new.start))
                    .unwrap_or(0);
                if j >= c.old.len().min(c.new.len()) {
                    continue;
                }
                let highlight = state.highlights.entry((i, j)).or_insert_with(|| {
                    let a = old.line_bytes(c.old.start + j).unwrap_or_default();
                    let b = new.line_bytes(c.new.start + j).unwrap_or_default();
                    Rc::new(Highlight::between(
                        &state.left[a],
                        &tab.content[b],
                        state.ignore_space,
                    ))
                });
                highlights.insert(at, highlight.clone());
            }
        }
        Some(Frame {
            rect,
            left,
            right,
            overview,
            gutter,
            alignment,
            old_rows,
            script: state.script.clone(),
            original: state.left.clone(),
            highlights,
            line_numbers,
            cursor: tab.cursor_line,
            left_selection: state.left_selection,
            left_focused: state.left_focused,
            tab_size: options.tab,
            guides,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_by_side_uses_available_editor_width_and_manual_override() {
        assert!(!use_side(Mode::Auto, 899., true, true, 900.));
        assert!(use_side(Mode::Auto, 900., true, true, 900.));
        assert!(use_side(Mode::Side, 600., false, true, 1000.));
        assert!(!use_side(Mode::Inline, 1800., true, true, 900.));
        for width in [300., 650., 1920.] {
            let rect = Rect::from_min_size(Pos2::new(20., 80.), Vec2::new(width, 600.));
            for ratio in [0., 0.25, 0.5, 1.] {
                let (left, right, overview) = geometry(rect, true, ratio);
                assert!(left.unwrap().is_positive() && right.is_positive());
                assert_eq!(right.left() - left.unwrap().right(), 35.);
                assert_eq!(right.right(), overview.left());
            }
        }
    }
}
