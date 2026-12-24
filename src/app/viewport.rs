//! Map logical source positions to displayed rows. Decorations use the
//! shaped text, including tab stops, continuation indents and folds.
use super::*;
use egui::text::{ByteIndex, CharIndex, LayoutJob};
use std::sync::Arc;

#[derive(Clone, Default)]
pub(super) struct State {
    pub offset: Vec2,
    pub wrap: Option<bool>,
    pub width: f32,
    pub selection: Option<(usize, usize)>,
    pub last_cursor: Option<(usize, usize)>,
    pub seeking: bool,
    pub restoring_scroll: bool,
    pub first: Arc<[usize]>,
    pub lines: Arc<[usize]>,
    previous: Vec2,
    moved: Option<std::time::Instant>,
}

pub(super) struct Options {
    pub wrap_width: f32,
    pub tab: usize,
    pub cell: f32,
    extra: Option<usize>,
    pub hidden: HashSet<usize>,
    pub padding: f32,
    pub horizontal_padding: f32,
}

impl VSCodeClone {
    pub(super) fn toggle_word_wrap(&mut self) {
        let wrap =
            self.str_setting("editor.wordWrap", if self.word_wrap { "on" } else { "off" }) != "off";
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.viewport.wrap = Some(!tab.viewport.wrap.unwrap_or(wrap));
            tab.viewport.seeking = true;
        }
    }

    pub(super) fn viewport_options(
        &self,
        ui: &Ui,
        tab: &EditorTab,
        rect: Rect,
        folds: &[(usize, usize)],
    ) -> Options {
        let (size, _) = self.indentation();
        let cell = ui.fonts_mut(|f| f.glyph_width(&editor_mono(), 'm'));
        let mode = self.str_setting("editor.wordWrap", if self.word_wrap { "on" } else { "off" });
        let wrap = tab.viewport.wrap.unwrap_or(mode != "off");
        let wrap_width = if wrap {
            let column = self
                .num_setting("editor.wordWrapColumn", 80.)
                .clamp(1., 10000.)
                * cell;
            let width = (rect.width() / cell).floor().max(1.) * cell;
            match mode.as_str() {
                "bounded" if tab.viewport.wrap.is_none() => width.min(column),
                "wordWrapColumn" if tab.viewport.wrap.is_none() => column,
                _ => width,
            }
        } else {
            f32::INFINITY
        };
        let extra = match self.str_setting("editor.wrappingIndent", "same").as_str() {
            "none" => None,
            "indent" => Some(size),
            "deepIndent" => Some(size * 2),
            _ => Some(0),
        };
        let hidden = if self.custom_setting("editor.folding", true) && !tab.folded_lines.is_empty()
        {
            let lines: Vec<_> = tab.content.split('\n').collect();
            folded_hidden_lines_with_ranges(&lines, &tab.folded_lines, folds)
        } else {
            HashSet::new()
        };
        let padding = if self.custom_setting("editor.scrollBeyondLastLine", true) {
            (rect.height() - editor_line_height() * 3.).max(0.)
        } else {
            0.
        };
        Options {
            tab: size,
            cell,
            wrap_width,
            extra,
            hidden,
            padding,
            horizontal_padding: self
                .num_setting("editor.scrollBeyondLastColumn", 4.)
                .clamp(0., 200.)
                * cell,
        }
    }
}

impl Options {
    // Walk sections and physical lines together. Splitting at paragraph
    // boundaries avoids rescanning every folded range for every token.
    fn format_rows(&self, job: &mut LayoutJob) {
        if self.hidden.is_empty() && (!self.wrap_width.is_finite() || self.extra.is_none()) {
            return;
        }
        let mut original = std::mem::take(&mut job.sections).into_iter().peekable();
        let mut pos = 0;
        for (line, text) in job.text.split_inclusive('\n').enumerate() {
            let end = pos + text.len();
            let hidden = self.hidden.contains(&line);
            let indent = if self.wrap_width.is_finite()
                && let Some(extra) = self.extra
            {
                let prefix = text.trim_start_matches([' ', '\t']);
                let width =
                    indentation::column(&text[..text.len() - prefix.len()], usize::MAX, self.tab);
                let amount = (width + extra) as f32 * self.cell;
                if amount < self.wrap_width * 0.5 {
                    amount
                } else {
                    0.
                }
            } else {
                0.
            };
            while let Some(source) = original.peek() {
                if source.byte_range.start.0 >= end {
                    break;
                }
                let mut part = source.clone();
                part.byte_range = ByteIndex(source.byte_range.start.0.max(pos))
                    ..ByteIndex(source.byte_range.end.0.min(end));
                part.wrap_indent = indent;
                if hidden {
                    part.format.line_height = Some(0.);
                    // The atlas requires a positive glyph scale, even when
                    // layout height is zero. Keep character indices intact.
                    part.format.font_id.size = 1.;
                    part.format.color = Color32::TRANSPARENT;
                    part.format.underline = Stroke::NONE;
                    part.format.strikethrough = Stroke::NONE;
                    part.wrap_indent = 0.;
                }
                job.sections.push(part);
                if source.byte_range.end.0 <= end {
                    original.next();
                } else {
                    break;
                }
            }
            pos = end;
        }
    }

    pub fn layout(
        &self,
        ui: &Ui,
        doc: &syntax::Snapshot,
        tokens: &[(usize, usize, usize, String)],
    ) -> Arc<egui::Galley> {
        self.layout_spaced(ui, doc, tokens, &[], None)
    }

    pub fn layout_spaced(
        &self,
        ui: &Ui,
        doc: &syntax::Snapshot,
        tokens: &[(usize, usize, usize, String)],
        spaces: &[(usize, f32)],
        decorations: Option<&extension_api::DecorationPlan>,
    ) -> Arc<egui::Galley> {
        let mut job = doc.layout(tokens);
        if let Some(plan) = decorations {
            plan.apply(&mut job);
        }
        indentation::apply_tab_stops(&mut job, self.tab);
        job.wrap.max_width = self.wrap_width;
        job.keep_trailing_whitespace = true;
        self.format_rows(&mut job);
        insert_spaces(&mut job, spaces);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    }
}

/// Allocate space for inlay hints at UTF-8 boundaries. Splitting a layout
/// section keeps the text, caret indices and syntax styles unchanged.
fn insert_spaces(job: &mut LayoutJob, spaces: &[(usize, f32)]) {
    if spaces.is_empty() {
        return;
    }
    let mut positions = spaces.iter().copied().peekable();
    let mut output = Vec::with_capacity(job.sections.len() + spaces.len());
    for mut section in job.sections.drain(..) {
        while let Some(&(at, width)) = positions.peek() {
            if at >= section.byte_range.end.0 {
                break;
            }
            positions.next();
            if at < section.byte_range.start.0 || !job.text.is_char_boundary(at) {
                continue;
            }
            if at > section.byte_range.start.0 {
                let mut left = section.clone();
                left.byte_range.end = ByteIndex(at);
                output.push(left);
                section.leading_space = 0.;
                section.byte_range.start = ByteIndex(at);
            }
            section.leading_space += width;
        }
        output.push(section);
    }
    job.sections = output;
}

#[derive(Clone, Copy, Default, Debug)]
struct Row {
    index: usize,
    start: usize,
    end: usize,
}

pub(super) struct Rows {
    pub galley: Arc<egui::Galley>,
    pub lines: Arc<[usize]>,
    rows: Vec<Row>,
    pub first: Arc<[usize]>,
}

impl Rows {
    pub fn new(galley: Arc<egui::Galley>, hidden: &HashSet<usize>) -> Self {
        let mut first = Vec::new();
        let mut lines = Vec::new();
        let mut rows = Vec::with_capacity(galley.rows.len());
        let (mut line, mut start) = (0, 0);
        for (index, row) in galley.rows.iter().enumerate() {
            if first.len() <= line {
                first.push(rows.len());
            }
            let end = start + row.glyphs.len();
            if !hidden.contains(&line) {
                lines.push(line);
                rows.push(Row { index, start, end });
            }
            if row.ends_with_newline {
                line += 1;
                start = 0;
            } else {
                start = end;
            }
        }
        Self {
            galley,
            lines: lines.into(),
            rows,
            first: first.into(),
        }
    }
    /// Align an unwrapped galley to a comparison without inserting fake
    /// newlines into the editable text. A missing visual row is represented
    /// by an index one past the last source line.
    pub fn aligned(
        mut galley: Arc<egui::Galley>,
        positions: &[Option<usize>],
        height: usize,
    ) -> Self {
        let mut rows = vec![Row::default(); height];
        let mut lines = vec![positions.len(); height];
        let mut first = vec![height; positions.len()];
        let h = editor_line_height();
        let g = Arc::make_mut(&mut galley);
        let mut last = 0;
        for (i, placed) in g.rows.iter_mut().enumerate() {
            if let Some(y) = positions.get(i).copied().flatten().filter(|&y| y < height) {
                last = y;
                rows[y] = Row {
                    index: i,
                    start: 0,
                    end: placed.glyphs.len(),
                };
                lines[y] = i;
                first[i] = y;
            }
            placed.pos.y = last as f32 * h;
        }
        g.rect.max.y = h * height as f32;
        g.mesh_bounds = g.rect.expand(h);
        Self {
            galley,
            lines: lines.into(),
            rows,
            first: first.into(),
        }
    }
    /// Reserve one display row per visible CodeLens group in a single pass.
    /// A synthetic row has no source line and never enters TextEdit's buffer.
    pub fn reserve_lenses(&mut self, lines: &std::collections::BTreeSet<usize>) {
        if lines.is_empty() {
            return;
        }
        let mut added = 0usize;
        let mut next = Vec::with_capacity(self.lines.len() + lines.len());
        let mut rows = Vec::with_capacity(next.capacity());
        let galley = Arc::make_mut(&mut self.galley);
        let first = Arc::make_mut(&mut self.first);
        for (line, start) in first.iter_mut().enumerate() {
            let visible = self.lines.get(*start) == Some(&line);
            if visible && lines.contains(&line) {
                added += 1;
            }
            *start += added;
        }
        let mut previous = None;
        let mut extra = 0usize;
        for (&line, row) in self.lines.iter().zip(self.rows.iter()) {
            if previous != Some(line) && lines.contains(&line) {
                extra += 1;
                next.push(first.len());
                rows.push(Row::default());
            }
            previous = Some(line);
            galley.rows[row.index].pos.y += extra as f32 * editor_line_height();
            next.push(line);
            rows.push(*row);
        }
        galley.rect.max.y += added as f32 * editor_line_height();
        galley.mesh_bounds = galley.rect.expand(editor_line_height());
        self.rows = rows;
        self.lines = next.into();
    }

    /// Reserve a display-only zone after a logical line without adding
    /// characters to the editor. This also handles wrapped continuation rows.
    pub fn reserve_after(&mut self, line: usize, count: usize) -> Option<usize> {
        let at = self.first(line)? + self.count(line);
        if count == 0 {
            return Some(at);
        }
        let last = self.rows.get(at.checked_sub(1)?)?.index;
        let h = count as f32 * editor_line_height();
        let galley = Arc::make_mut(&mut self.galley);
        for row in galley.rows.iter_mut().skip(last + 1) {
            row.pos.y += h;
        }
        galley.rect.max.y += h;
        galley.mesh_bounds = galley.rect.expand(editor_line_height());
        for start in &mut Arc::make_mut(&mut self.first)[line + 1..] {
            *start += count;
        }
        let mut lines = self.lines.to_vec();
        lines.splice(at..at, std::iter::repeat_n(self.first.len(), count));
        self.lines = lines.into();
        self.rows
            .splice(at..at, std::iter::repeat_n(Row::default(), count));
        Some(at)
    }
    pub fn first(&self, line: usize) -> Option<usize> {
        let row = *self.first.get(line)?;
        (self.lines.get(row) == Some(&line)).then_some(row)
    }
    pub fn count(&self, line: usize) -> usize {
        self.first(line).map_or(0, |at| {
            self.lines[at..].iter().take_while(|&&v| v == line).count()
        })
    }
    pub fn at(&self, line: usize, col: usize) -> Option<usize> {
        let mut row = self.first(line)?;
        while self.lines.get(row + 1) == Some(&line) && col >= self.rows[row].end {
            row += 1;
        }
        Some(row)
    }
    pub fn columns(&self, row: usize) -> std::ops::Range<usize> {
        self.rows.get(row).map_or(0..0, |r| r.start..r.end)
    }
    pub fn x(&self, index: usize, col: usize) -> f32 {
        let Some(row) = self.rows.get(index) else {
            return 0.;
        };
        let placed = &self.galley.rows[row.index];
        placed.pos.x
            + placed.x_offset(CharIndex(
                col.saturating_sub(row.start).min(row.end - row.start),
            ))
    }
    pub fn column_at(&self, index: usize, x: f32) -> usize {
        let Some(row) = self.rows.get(index) else {
            return 0;
        };
        let placed = &self.galley.rows[row.index];
        let inside = placed
            .glyphs
            .partition_point(|g| g.pos.x + placed.pos.x + g.advance_width * 0.5 <= x);
        row.start + inside
    }
    pub fn content_size(&self, rect: Rect, opts: &Options) -> Vec2 {
        let extent = if opts.hidden.is_empty() {
            self.galley.size().x
        } else {
            self.rows
                .iter()
                .map(|row| {
                    let r = &self.galley.rows[row.index];
                    r.pos.x + r.size.x
                })
                .fold(0.0_f32, f32::max)
        };
        let width = if extent > rect.width() {
            extent + opts.horizontal_padding
        } else {
            rect.width()
        };
        Vec2::new(
            width,
            (self.rows.len() as f32 * editor_line_height() + opts.padding).max(rect.height()),
        )
    }
    pub fn cursor(&self, line: usize, col: usize) -> (usize, f32) {
        let row = self.at(line, col).unwrap_or(0);
        (row, self.x(row, col))
    }
}

impl State {
    pub fn scroll(
        &mut self,
        size: Vec2,
        rect: Rect,
        cursor: (usize, usize),
        row: usize,
        x: f32,
        cell: f32,
    ) {
        let previous = self.last_cursor.replace(cursor);
        let changed = previous != Some(cursor);
        if self.restoring_scroll {
            self.seeking = false;
            self.restoring_scroll = false;
        } else if changed || self.seeking {
            let margin = (cell * 2.).min(rect.width() / 4.);
            if x < self.offset.x + margin && self.offset.x > 0. {
                self.offset.x = x - cell * 4.;
            }
            if x > self.offset.x + rect.width() - margin {
                self.offset.x = x + margin - rect.width();
            }
            let height = editor_line_height();
            let y = row as f32 * height;
            if self.seeking && (y < self.offset.y || y + height > self.offset.y + rect.height()) {
                self.offset.y = (y - rect.height() * 0.35).max(0.);
            } else if changed && y < self.offset.y {
                self.offset.y = y;
            } else if previous.is_some_and(|(old, _)| old + 2 < cursor.0)
                && y + height * 2. > self.offset.y + rect.height()
            {
                self.offset.y = y + (height * 6.).min(rect.height()) - rect.height();
            } else if changed && y + height > self.offset.y + rect.height() {
                let margin = if y > self.offset.y + rect.height() + height * 2. {
                    5.5
                } else {
                    1.5
                };
                self.offset.y = y + (height * margin).min(rect.height()) - rect.height();
            }
            self.seeking = false;
        }
        self.width = size.x;
        self.offset.x = self.offset.x.clamp(0., (size.x - rect.width()).max(0.));
        self.offset.y = self.offset.y.clamp(0., (size.y - rect.height()).max(0.));
    }
}
impl VSCodeClone {
    pub(super) fn fold_at_cursor(&mut self, fold: bool) {
        let ranges = self.active_folds();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let lines: Vec<_> = tab.content.split('\n').collect();
        let line = tab.cursor_line.min(lines.len() - 1);
        let target = (0..=line).rev().find(|i| {
            if tab.folded_lines.contains(i) == fold {
                return false;
            }
            folding_region_end(&lines, *i, &ranges).is_some_and(|end| end > line)
        });
        if let Some(index) = target {
            if fold {
                tab.folded_lines.insert(index);
                if line > index {
                    tab.cursor_line = index;
                    tab.cursor_col = lines[index].chars().count();
                    tab.restore_position = true;
                }
                tab.viewport.seeking = true;
            } else {
                tab.folded_lines.remove(&index);
            }
        }
    }
}
impl State {
    pub fn visual_line(&self, logical: usize) -> usize {
        self.first.get(logical).copied().unwrap_or(logical)
    }
    pub fn show_scrollbars(&self, ctx: &egui::Context) -> bool {
        if self
            .moved
            .is_some_and(|start| start.elapsed().as_secs_f32() < 1.05)
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            true
        } else {
            false
        }
    }
    pub fn horizontal_scrollbar(&mut self, ui: &mut Ui, rect: Rect, view: u64) {
        if self.previous != self.offset {
            self.previous = self.offset;
            self.moved = Some(std::time::Instant::now());
        }
        let visible = rect.width();
        let max = self.width - visible;
        if max <= 0.5 || visible < 20. {
            return;
        }
        let id = ui.scope_id().with(("editor-horizontal-scroll", view));
        let track =
            Rect::from_min_max(rect.left_bottom() - Vec2::new(0., 12.), rect.right_bottom());
        let pointer = ui.input(|i| i.pointer.hover_pos());
        if !pointer.is_some_and(|p| rect.contains(p))
            && !self.show_scrollbars(ui.ctx())
            && !ui.ctx().is_being_dragged(id)
        {
            return;
        }
        let width = (visible * visible / self.width).clamp(18., visible);
        let travel = visible - width;
        let left = rect.left() + travel * (self.offset.x / max).clamp(0., 1.);
        let thumb = Rect::from_min_size(Pos2::new(left, track.top()), Vec2::new(width, 12.));
        let resp = ui.interact(track, id, Sense::click_and_drag());
        let alpha = if resp.dragged() {
            0.64
        } else if pointer.is_some_and(|p| thumb.contains(p)) {
            0.52
        } else {
            0.36
        };
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        p.rect_filled(thumb, 3, mix(EDITOR_BG(), FG_DIM(), alpha));
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.drag_started() {
                let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                let grab = if thumb.contains(at) {
                    at.x - left
                } else {
                    width * 0.5
                };
                ui.data_mut(|d| d.insert_temp(id, grab));
            }
            if resp.dragged() || (resp.clicked() && !thumb.contains(pos)) {
                let grab = if resp.clicked() {
                    width * 0.5
                } else {
                    ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(width * 0.5)
                };
                self.offset.x =
                    ((pos.x - track.left() - grab) / travel.max(1.)).clamp(0., 1.) * max;
                ui.ctx().request_repaint();
            }
        }
    }
}

impl Rows {
    // Skip collapsed text while keeping the original line and character
    // indices for copying and extending a selection across a fold.
    pub fn visible_cursor(
        &self,
        line: usize,
        col: usize,
        old_line: usize,
        old_col: usize,
        horizontal: bool,
    ) -> Option<(usize, usize)> {
        let nearest = *self.first.get(line)?;
        if self.lines.get(nearest) == Some(&line) {
            return None;
        }
        let down = old_line < line && nearest < self.lines.len();
        let source = |n: &usize| self.lines[*n] < self.first.len();
        let row = if down {
            (nearest..self.lines.len()).find(source)?
        } else {
            (0..nearest).rev().find(source)?
        };
        let dest = *self.lines.get(row)?;
        let cols = self.columns(row);
        let column = if horizontal {
            if down { cols.start } else { cols.end }
        } else if down && line == old_line + 1 {
            self.at(old_line, old_col)
                .map_or(col, |start| self.column_at(row, self.x(start, old_col)))
        } else if old_line > line {
            self.at(old_line, old_col)
                .map_or(col, |start| self.column_at(row, self.x(start, old_col)))
        } else {
            cols.end
        };
        Some((dest, column.clamp(cols.start, cols.end)))
    }

    fn sticky_headers(
        &self,
        scopes: &[(usize, usize)],
        offset: f32,
        limit: usize,
    ) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        if offset <= 0. || limit == 0 {
            return out;
        }
        let height = editor_line_height();
        for &(line, end) in scopes {
            let y = offset + out.len() as f32 * height;
            if self.first.get(line).is_none_or(|r| *r as f32 * height >= y) {
                break;
            }
            if out.last().is_some_and(|&(prev, _)| prev == line) {
                continue;
            }
            let Some(row) = self.first(line) else {
                continue;
            };
            let last = self.first.get(end).copied().unwrap_or(self.rows.len());
            if last as f32 * height <= y || last <= row + 1 {
                continue;
            }
            out.push((line, row));
            if out.len() >= limit {
                break;
            }
        }
        out
    }
}

impl VSCodeClone {
    pub(super) fn draw_sticky_rows(
        &mut self,
        ui: &mut Ui,
        chrome: &editor_layout::EditorLayout,
        doc: &syntax::Snapshot,
        rows: &Rows,
    ) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if !self.custom_setting("editor.stickyScroll.enabled", true)
            || self.editor_scroll <= 0.
            || doc.job.text != tab.content
        {
            return;
        }
        let h = editor_line_height();
        let count = self
            .num_setting("editor.stickyScroll.maxLineCount", 5.)
            .clamp(1., 10.) as usize;
        let limit = count.min((chrome.text.height() / h / 4.) as usize);
        let headers = rows.sticky_headers(&doc.scopes, self.editor_scroll, limit);
        if headers.is_empty() {
            return;
        }
        let text = chrome.text;
        let bounds = Rect::from_min_max(chrome.gutter.min, text.max);
        let p = ui
            .painter()
            .with_clip_rect(bounds.intersect(ui.clip_rect()));
        let mut y = bounds.top();
        let mut jump = None;
        for (line, row) in headers {
            let strip =
                Rect::from_min_size(Pos2::new(bounds.left(), y), Vec2::new(bounds.width(), h));
            let resp = ui
                .interact(
                    strip,
                    ui.scope_id().with(("editor-sticky", tab.view_id, line)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(strip, 0, if resp.hovered() { HOVER() } else { EDITOR_BG() });
            if self.str_setting("editor.lineNumbers", "on") != "off" {
                p.text(
                    Pos2::new(chrome.gutter.right() - 26., strip.center().y),
                    Align2::RIGHT_CENTER,
                    (line + 1).to_string(),
                    editor_mono(),
                    FG_DIM(),
                );
            }
            let left = text.left() - tab.viewport.offset.x;
            p.with_clip_rect(strip.intersect(text).intersect(p.clip_rect()))
                .galley(
                    Pos2::new(
                        left,
                        strip.top() - rows.galley.rows[rows.rows[row].index].pos.y,
                    ),
                    rows.galley.clone(),
                    EDITOR_FG(),
                );
            if resp.clicked() {
                let col = resp
                    .interact_pointer_pos()
                    .filter(|point| point.x >= text.left())
                    .map_or(0, |point| rows.column_at(row, point.x - left));
                jump = Some((picker::Address::from_scalar(&tab.content, line, col), row));
            }
            y += h;
        }
        p.line_segment(
            [
                Pos2::new(bounds.left(), y + 0.5),
                Pos2::new(bounds.right(), y + 0.5),
            ],
            Stroke::new(1., BORDER()),
        );
        if let Some((at, row)) = jump {
            self.goto_address(at);
            self.editor_scroll_target = Some(row.saturating_sub(1) as f32 * h);
            ui.ctx().request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn layout(text: &str, width: f32, hidden: &[usize]) -> Rows {
        let ctx = egui::Context::default();
        let mut result = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let font = FontId::monospace(14.);
            let cell = ui.fonts_mut(|f| f.glyph_width(&font, 'm'));
            let options = Options {
                wrap_width: cell * width,
                cell,
                hidden: hidden.iter().copied().collect(),
                extra: Some(0),
                tab: 4,
                padding: 0.,
                horizontal_padding: 0.,
            };
            let mut job = LayoutJob::simple(text.into(), font, Color32::WHITE, options.wrap_width);
            for section in &mut job.sections {
                section.format.line_height = Some(editor_line_height());
            }
            options.format_rows(&mut job);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            result = Some(Rows::new(galley, &options.hidden));
        });
        frame.textures_delta.clear();
        result.unwrap()
    }

    #[test]
    fn wrapping_keeps_character_offsets_with_continuation_indent() {
        let rows = layout("    αβγ δεζ ηθι κλμ νξο πρσ τυφ\nend\n", 15., &[]);
        assert!(rows.count(0) >= 3);
        assert_eq!(rows.first(1), Some(rows.count(0)));
        assert_eq!(rows.first(2), Some(rows.count(0) + 1));
        assert_eq!(rows.columns(rows.count(0)).len(), 3);
        for i in 1..rows.count(0) {
            let col = rows.columns(i).start;
            assert_eq!(rows.at(0, col), Some(i));
            // The font engine snaps the two independent origins to pixels.
            assert!((rows.x(i, col) - rows.x(0, 4)).abs() <= 1.);
            assert_eq!(rows.column_at(i, rows.x(i, col + 1)), col + 1);
        }
    }

    #[test]
    fn inline_zone_shifts_rows_without_mutating_source_or_wrapping() {
        let mut rows = layout(
            "fn demo() { long long long long long }\nfoo\nbar\nbaz",
            12.,
            &[2],
        );
        let text = rows.galley.job.text.clone();
        let before = rows.first(1).unwrap();
        assert!(before > 1);
        let x = rows.x(before, 2);
        let original_y = rows.galley.rows[rows.rows[before].index].pos.y;
        assert_eq!(rows.reserve_after(0, 7), Some(before));
        assert_eq!(rows.first(1), Some(before + 7));
        assert_eq!(rows.first(2), None);
        assert_eq!(rows.first(3), Some(before + 8));
        assert_eq!(rows.x(before + 7, 2), x);
        assert_eq!(
            rows.galley.rows[rows.rows[before + 7].index].pos.y,
            original_y + 7. * editor_line_height()
        );
        assert_eq!(rows.galley.job.text, text);
    }
    #[test]
    fn collapsed_ranges_keep_indices_but_never_hide_the_caret() {
        let rows = layout("fn foo() {\n  a()\n  b()\n}\n", f32::INFINITY, &[1, 2]);
        assert_eq!(rows.lines.as_ref(), &[0, 3, 4]);
        assert_eq!(rows.first(1), None);
        assert_eq!(rows.first(3), Some(1));
        assert_eq!(rows.galley.rows[3].pos.y, editor_line_height());
        assert_eq!(rows.visible_cursor(1, 0, 0, 0, false), Some((3, 0)));
        assert_eq!(rows.visible_cursor(2, 0, 3, 1, true), Some((0, 10)));
        assert_eq!(rows.visible_cursor(3, 0, 0, 1, false), None);
        assert!(
            rows.sticky_headers(&[(0, 3)], editor_line_height(), 5)
                .is_empty()
        );
    }
    #[test]
    fn sticky_headers_follow_ancestors_and_release_at_scope_exit() {
        let rows = layout(
            "fn f(){\n x\n if y{\n a\n b\n c\n }\n more\n }\n",
            f32::INFINITY,
            &[],
        );
        let scopes = [(0, 8), (0, 8), (2, 6)];
        let h = editor_line_height();
        assert!(rows.sticky_headers(&scopes, 0., 5).is_empty());
        assert_eq!(
            rows.sticky_headers(&scopes, 3. * h, 5),
            vec![(0, 0), (2, 2)]
        );
        assert_eq!(rows.sticky_headers(&scopes, 3. * h, 1), vec![(0, 0)]);
        assert_eq!(rows.sticky_headers(&scopes, 5. * h, 5), vec![(0, 0)]);
        assert!(rows.sticky_headers(&scopes, 8. * h, 5).is_empty());
    }
    #[test]
    fn inlay_spacing_keeps_utf8_and_pointer_offsets() {
        let text = "éa😀: z";
        let after = "éa😀".len();
        let ctx = egui::Context::default();
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let job = LayoutJob::simple(
                text.into(),
                FontId::monospace(14.),
                Color32::WHITE,
                f32::INFINITY,
            );
            let original = Rows::new(ui.fonts_mut(|f| f.layout_job(job.clone())), &HashSet::new());
            let mut spaced = job;
            insert_spaces(&mut spaced, &[(after, 42.)]);
            assert_eq!(spaced.sections[0].byte_range.end.0, after);
            assert_eq!(spaced.sections[1].leading_space, 42.);
            let shifted = Rows::new(ui.fonts_mut(|f| f.layout_job(spaced)), &HashSet::new());
            assert_eq!(shifted.galley.job.text, text);
            assert_eq!(shifted.x(0, 2), original.x(0, 2));
            assert!((shifted.x(0, 3) - original.x(0, 3) - 42.).abs() < 0.1);
            assert_eq!(shifted.column_at(0, shifted.x(0, 4)), 4);
        });
        frame.textures_delta.clear();
    }

    #[test]
    fn lens_rows_do_not_change_text_indices_or_resurrect_folded_lines() {
        let text = "one\ntwo\nthree\nfour";
        let mut rows = layout(text, 200., &[1]);
        rows.reserve_lenses(&std::collections::BTreeSet::from([0, 1, 3]));
        assert_eq!(rows.galley.job.text, text);
        assert_eq!(&*rows.lines, &[4, 0, 2, 4, 3]);
        assert_eq!(rows.first(0), Some(1));
        assert_eq!(rows.first(1), None);
        assert_eq!(rows.first(2), Some(2));
        assert_eq!(rows.at(3, 1), Some(4));
        assert_eq!(rows.galley.rows[3].pos.y, 4. * editor_line_height());
    }

    #[test]
    fn nested_folds_do_not_double_count_and_rust_attributes_are_not_headings() {
        let lines = [
            "#[test]",
            "fn check() {",
            "  if x {",
            "    y",
            "  }",
            "}",
            "# Header",
            "paragraph",
            "# end",
        ];
        assert_eq!(fold_region_end(&lines, 0), None);
        assert_eq!(fold_region_end(&lines, 6), Some(8));
        assert_eq!(
            folded_hidden_lines_with_ranges(&lines, &HashSet::from([1, 2]), &[]),
            HashSet::from([2, 3, 4])
        );
    }
}
