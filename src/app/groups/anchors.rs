//! Preserve inactive caret/selection anchors when a sibling view changes
//! the text. All editor offsets are Unicode scalar indices.
use super::*;

pub(super) struct Change {
    start: usize,
    old_end: usize,
    new_end: usize,
    first_line: usize,
    old_line: usize,
    new_line: usize,
}
impl Change {
    pub fn between(old: &str, new: &str) -> Self {
        let start = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let n = old.chars().count();
        let m = new.chars().count();
        let suffix = old
            .chars()
            .rev()
            .zip(new.chars().rev())
            .take(n.min(m) - start)
            .take_while(|(a, b)| a == b)
            .count();
        Self {
            start,
            old_end: n - suffix,
            new_end: m - suffix,
            first_line: line_col_at_char(old, start).0,
            old_line: line_col_at_char(old, n - suffix).0,
            new_line: line_col_at_char(new, m - suffix).0,
        }
    }
    fn anchor(&self, i: usize) -> usize {
        if i <= self.start {
            i
        } else if i < self.old_end {
            self.new_end
        } else {
            i - self.old_end + self.new_end
        }
    }
    fn map(&self, (a, b): (usize, usize)) -> (usize, usize) {
        (self.anchor(a), self.anchor(b))
    }
    pub fn selections(
        &self,
        pending: &mut Option<(usize, usize)>,
        viewport: &mut viewport::State,
        multi: &mut multicursor::State,
        caret: usize,
    ) {
        let prior = pending.or(viewport.selection).unwrap_or((caret, caret));
        let next = self.map(prior);
        if next != prior || pending.is_some() {
            *pending = Some(next);
        }
        viewport.selection = Some(next);
        for span in &mut multi.extra {
            *span = self.map(*span);
        }
    }
    pub fn folds(&self, folded: &mut HashSet<usize>) {
        if self.old_line == self.new_line {
            return;
        }
        *folded = folded
            .drain()
            .filter_map(|n| {
                if n <= self.first_line {
                    Some(n)
                } else if n < self.old_line {
                    None
                } else {
                    Some(n - self.old_line + self.new_line)
                }
            })
            .collect();
    }
}
impl EditorTab {
    pub(in crate::app) fn adjust_view(&mut self, new: &str) {
        let change = Change::between(&self.content, new);
        let caret = char_index_at_line_col(&self.content, self.cursor_line, self.cursor_col);
        change.selections(
            &mut self.selection_request,
            &mut self.viewport,
            &mut self.multi,
            caret,
        );
        change.folds(&mut self.folded_lines);
        self.pairs.changed(&self.content, new);
        if let Some((_, at)) = self.selection_request {
            (self.cursor_line, self.cursor_col) = line_col_at_char(new, at);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_in_another_group_move_secondary_selections_and_folds() {
        let mut doc = EditorTab::untitled(7);
        doc.content = "abc\n東京\nxyz\n".into();
        doc.folded_lines.insert(2);
        doc.viewport.selection = Some((6, 4));
        doc.multi.extra = vec![(8, 10)];
        let mut peer = doc.clone();
        peer.content.insert_str(0, "🙂\n");
        peer.update_copy(&mut doc);
        assert_eq!(doc.selection_request, Some((8, 6)));
        assert_eq!(doc.multi.extra, vec![(10, 12)]);
        assert_eq!(doc.folded_lines, HashSet::from([3]));
        assert_eq!((doc.cursor_line, doc.cursor_col), (2, 0));
        peer.content.replace_range(..5, "");
        peer.update_copy(&mut doc);
        assert_eq!(doc.selection_request, Some((6, 4)));
        assert_eq!(doc.multi.extra, vec![(8, 10)]);
        assert_eq!(doc.folded_lines, HashSet::from([2]));
    }
}
