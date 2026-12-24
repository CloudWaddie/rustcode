//! Additional cursors belong to the editor view. The first selection remains
//! the primary one. Each keystroke edits all ranges in the same old document.
use super::*;
use index::Index;
use std::collections::VecDeque;

mod edit;
mod index;
mod input;
mod lines;
pub(super) use index::Index as TextIndex;
pub(super) use lines::{Command as LineCommand, LineOptions};
#[cfg(test)]
mod tests;
mod view;

type Span = (usize, usize);
const MAX: usize = 10000;
pub(super) const SEPARATORS: &str = "\u{60}~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";
fn ordered((a, b): Span) -> Span {
    (a.min(b), a.max(b))
}

#[derive(Clone, Default)]
pub(super) struct State {
    pub extra: Vec<Span>,
    previous: VecDeque<Vec<Span>>,
    // Keep the desired visual column while traversing shorter lines.
    vertical: Option<(isize, Span)>,
    goals: Vec<usize>,
    pub seed: Option<Span>,
    pub reveal: Option<usize>,
    pub feedback: Option<(std::time::Instant, bool, bool)>,
    mouse: Option<view::Drag>,
}

impl State {
    pub fn active(&self) -> bool {
        !self.extra.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn reset_motion(&mut self) {
        self.vertical = None;
        self.goals.clear();
        self.seed = None;
        self.feedback = None;
        self.reveal = None;
    }
    fn remember(&mut self, old: &[Span]) {
        if self.previous.back().is_some_and(|r| r == old) {
            return;
        }
        // Limit cursor-only undo memory even on select-all in a large file.
        while self.previous.len() >= 50
            || self.previous.iter().map(Vec::len).sum::<usize>() + old.len() > 50000
        {
            if self.previous.pop_front().is_none() {
                break;
            }
        }
        self.previous.push_back(old.to_vec());
    }
}

/// Coalesce overlapping selections in document order, preserving the order
/// in which cursors were added. Adjacent non-empty ranges remain independent.
fn normalize(ranges: &mut Vec<Span>, len: usize) {
    ranges.truncate(MAX);
    let mut sorted = Vec::with_capacity(ranges.len());
    for (index, (a, b)) in ranges.drain(..).enumerate() {
        let (lo, hi) = ordered((a.min(len), b.min(len)));
        sorted.push((lo, hi, index, b < a));
    }
    sorted.sort_unstable();
    let mut merged: Vec<(usize, usize, usize, bool)> = Vec::with_capacity(sorted.len());
    for (lo, hi, i, rev) in sorted {
        if let Some(last) = merged.last_mut()
            && (lo < last.1 || lo == last.1 && (lo == hi || last.0 == last.1))
        {
            last.1 = last.1.max(hi);
            if i < last.2 {
                last.2 = i;
                last.3 = rev;
            }
        } else {
            merged.push((lo, hi, i, rev));
        }
    }
    merged.sort_unstable_by_key(|v| v.2);
    ranges.extend(
        merged
            .into_iter()
            .map(|(a, b, _, rev)| if rev { (b, a) } else { (a, b) }),
    );
}

impl EditorTab {
    pub(super) fn primary_span(&self, start: usize, end: usize) -> Span {
        if let Some(request) = self.selection_request {
            return request;
        }
        let at = char_index_at_line_col(&self.content, self.cursor_line, self.cursor_col);
        if start != end && at == start {
            (end, start)
        } else if start != end && at == end {
            (start, end)
        } else {
            (at, at)
        }
    }
    fn selections(&self, start: usize, end: usize) -> Vec<Span> {
        std::iter::once(self.primary_span(start, end))
            .chain(self.multi.extra.iter().copied())
            .collect()
    }
    pub(super) fn set_spans(&mut self, mut spans: Vec<Span>, reveal: bool) {
        if spans.is_empty() {
            return;
        }
        normalize(&mut spans, self.content.chars().count());
        self.multi.reveal = if reveal {
            spans.last().map(|p| p.1)
        } else {
            None
        };
        self.selection_request = Some(spans[0]);
        self.restore_position = false;
        (self.cursor_line, self.cursor_col) = line_col_at_char(&self.content, spans[0].1);
        self.multi.extra.clear();
        self.multi.extra.extend_from_slice(&spans[1..]);
    }
}

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Pick {
    Next,
    Previous,
    All,
    Skip,
    SkipBack,
}

fn occurrences(
    doc: &Index<'_>,
    spans: &[Span],
    pick: Pick,
    word: bool,
    find: &matching::Query,
    limit: usize,
) -> Vec<Span> {
    let seed = ordered(spans[0]);
    let query = matching::Query {
        text: doc.slice(seed).into(),
        whole: word || find.whole,
        case_sensitive: word || find.case_sensitive,
        regex: false,
    };
    let Ok(pattern) = query.compile() else {
        return spans.to_vec();
    };
    let mut hits = pattern
        .ranges(doc.text)
        .map(|r| (doc.position(r.start), doc.position(r.end)));
    if pick == Pick::All {
        let mut ranges = vec![spans[0]];
        ranges.extend(hits.filter(|r| *r != seed).take(limit.saturating_sub(1)));
        return ranges;
    }
    let previous = matches!(pick, Pick::Previous | Pick::SkipBack);
    let skip = matches!(pick, Pick::Skip | Pick::SkipBack);
    let mut ranges = spans.to_vec();
    if spans.len() >= limit && !skip {
        return ranges;
    }
    let used = spans.iter().copied().map(ordered).collect::<HashSet<_>>();
    let start = ordered(*spans.last().unwrap()).0;
    let mut wrapped = None;
    let mut selected = None;
    for hit in hits.by_ref().filter(|r| !used.contains(r)) {
        if previous {
            if hit.0 < start {
                selected = Some(hit);
            } else if selected.is_some() {
                break;
            } else {
                wrapped = Some(hit);
            }
        } else if hit.0 > start {
            selected = Some(hit);
            break;
        } else if wrapped.is_none() {
            wrapped = Some(hit);
        }
    }
    if let Some(next) = selected.or(wrapped) {
        if skip {
            ranges.pop();
        }
        ranges.push(next);
    }
    ranges
}

impl VSCodeClone {
    fn selection_limit(&self) -> usize {
        self.num_setting("editor.multiCursorLimit", MAX as f32)
            .clamp(1., MAX as f32) as usize
    }
    pub(super) fn pick_occurrence(&mut self, pick: Pick) {
        let sep = self.str_setting("editor.wordSeparators", SEPARATORS);
        let limit = self.selection_limit();
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let mut spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let primary = spans[0];
        let current = ordered(primary);
        let doc = Index::new(&tab.content);
        let empty = current.0 == current.1;
        let word = empty || tab.multi.seed == Some(current);
        tab.multi.remember(&spans);
        tab.multi.reset_motion();
        if empty {
            for selected in &mut spans {
                if let Some(pair) = doc.word(selected.1, &sep) {
                    *selected = pair;
                }
            }
        }
        if spans[0].0 == spans[0].1 {
            return;
        }
        if !empty || pick == Pick::All {
            spans = occurrences(&doc, &spans, pick, word, &self.find.query, limit);
        }
        if word && !matches!(pick, Pick::Skip | Pick::SkipBack) {
            tab.multi.seed = Some(ordered(spans[0]));
        }
        tab.multi.feedback = Some((
            std::time::Instant::now(),
            word || self.find.query.case_sensitive,
            word || self.find.query.whole,
        ));
        tab.set_spans(spans, pick != Pick::All);
        self.editor_focus_request = true;
        self.editor_cursor_restore = false;
        self.suggest.close();
    }

    pub(super) fn add_cursor_direction(&mut self, direction: isize) {
        let (tab_size, _) = self.indentation();
        let limit = self.selection_limit();
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let mut spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let doc = Index::new(&tab.content);
        tab.multi.remember(&spans);
        let previous = tab.multi.vertical.take();
        tab.multi.reset_motion();
        if let Some((dir, cols)) = previous
            && dir == -direction
            && spans.len() > 1
        {
            spans.pop();
            if spans.len() > 1 {
                tab.multi.vertical = Some((dir, cols));
            }
        } else {
            let current = *spans.last().unwrap();
            let cols = previous.map(|p| p.1).unwrap_or_else(|| {
                (
                    doc.visual_column(current.0, tab_size),
                    doc.visual_column(current.1, tab_size),
                )
            });
            let line = doc.line(current.1);
            if (direction < 0 && line == 0)
                || (direction > 0 && line == doc.last())
                || spans.len() >= limit
            {
                return;
            }
            let mut offset = direction;
            // Folded rows do not receive a hidden caret.
            let visible = &tab.viewport.lines;
            if !visible.is_empty() && !tab.folded_lines.is_empty() {
                if let Some(target) = if direction < 0 {
                    visible.iter().rev().copied().find(|l| *l < line)
                } else {
                    visible.iter().copied().find(|l| *l > line)
                } {
                    offset = target as isize - line as isize;
                } else {
                    return;
                }
            }
            spans.push((
                doc.vertical(current.0, offset, cols.0, tab_size),
                doc.vertical(current.1, offset, cols.1, tab_size),
            ));
            tab.multi.vertical = Some((direction, cols));
        }
        tab.set_spans(spans, true);
        self.editor_focus_request = true;
        self.suggest.close();
    }

    pub(super) fn add_cursors_to_top_bottom(&mut self, bottom: bool) {
        let (tab_size, _) = self.indentation();
        let limit = self.selection_limit();
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let mut spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let doc = Index::new(&tab.content);
        let current = *spans.last().unwrap();
        let line = doc.line(current.1);
        let cols = (
            doc.visual_column(current.0, tab_size),
            doc.visual_column(current.1, tab_size),
        );
        tab.multi.remember(&spans);
        tab.multi.reset_motion();
        let count = if bottom { doc.last() - line } else { line };
        for n in 1..=count.min(limit.saturating_sub(spans.len())) {
            let step = if bottom { n as isize } else { -(n as isize) };
            spans.push((
                doc.vertical(current.0, step, cols.0, tab_size),
                doc.vertical(current.1, step, cols.1, tab_size),
            ));
        }
        tab.set_spans(spans, true);
        self.editor_focus_request = true;
    }

    pub(super) fn add_cursors_to_line_ends(&mut self) {
        let limit = self.selection_limit();
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let old = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let doc = Index::new(&tab.content);
        let mut spans = vec![];
        for &range in &old {
            let (a, b) = ordered(range);
            let first = doc.line(a);
            let last = doc.line(b);
            for line in first..=last {
                if line != first && line == last && b == doc.start(last) {
                    break;
                }
                let end = if a != b && line == last {
                    b
                } else {
                    doc.end(line)
                };
                spans.push((end, end));
                if spans.len() >= limit {
                    break;
                }
            }
            if spans.len() >= limit {
                break;
            }
        }
        tab.multi.remember(&old);
        tab.multi.reset_motion();
        tab.set_spans(spans, false);
        self.editor_focus_request = true;
    }
    pub(super) fn undo_cursor(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        tab.multi.reset_motion();
        while let Some(old) = tab.multi.previous.pop_back() {
            if old != spans {
                tab.set_spans(old, true);
                return;
            }
        }
        tab.multi.extra.pop();
    }
}
