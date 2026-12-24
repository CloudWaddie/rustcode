//! Compute change ranges once per revision. Both views, navigation and
//! reverting use these half-open ranges. A trailing LF owns an empty final
//! line, so changing only the newline at EOF is still a real change.
use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices_deadline};
use std::{
    collections::HashSet,
    ops::Range,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

type Lines = Range<usize>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub old: Lines,
    pub new: Lines,
}

#[derive(Default, Debug)]
pub(super) struct Script {
    pub changes: Vec<Change>,
    pub old_count: usize,
    pub new_count: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Row {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub change: Option<usize>,
    pub hidden: usize,
}

#[derive(Default)]
pub(super) struct Layout {
    pub rows: Vec<Row>,
    pub spans: Vec<Lines>,
    pub original: Vec<Option<usize>>,
    pub modified: Vec<Option<usize>>,
}

impl Layout {
    fn push(&mut self, row: Row) {
        if let Some(i) = row.old {
            self.original[i] = Some(self.rows.len());
        }
        if let Some(i) = row.new {
            self.modified[i] = Some(self.rows.len());
        }
        self.rows.push(row);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Folding {
    pub context: usize,
    pub minimum: usize,
}

impl Script {
    pub fn new(old: &str, new: &str, ignore_space: bool) -> Self {
        fn lines(text: &str, ignore: bool) -> Vec<&str> {
            text.split('\n')
                .map(|s| if ignore { s.trim() } else { s })
                .collect()
        }
        let left = lines(old, ignore_space);
        let right = lines(new, ignore_space);
        // No quadratic LCS matrix and no switch to comparing by line
        // number on large inputs. Exhausting the budget yields a coarser
        // edit script whose changed ranges still cover every difference.
        let end = Instant::now() + Duration::from_millis(160);
        let ops = capture_diff_slices_deadline(Algorithm::Patience, &left, &right, Some(end));
        let mut changes = Vec::<Change>::new();
        for op in ops {
            if op.tag() == DiffTag::Equal {
                continue;
            }
            let old = op.old_range();
            let new = op.new_range();
            if let Some(last) = changes.last_mut()
                && last.old.end == old.start
                && last.new.end == new.start
            {
                last.old.end = old.end;
                last.new.end = new.end;
            } else {
                changes.push(Change { old, new });
            }
        }
        Self {
            changes,
            old_count: left.len(),
            new_count: right.len(),
        }
    }
    pub fn layout(&self, side: bool, fold: Option<Folding>, expanded: &HashSet<usize>) -> Layout {
        let mut out = Layout {
            original: vec![None; self.old_count],
            modified: vec![None; self.new_count],
            ..Default::default()
        };
        let (mut old, mut new) = (0, 0);
        for i in 0..=self.changes.len() {
            let next = self.changes.get(i);
            let until = next.map_or(self.old_count, |c| c.old.start);
            let equal = until - old;
            let gap = fold.and_then(|f| {
                let before = if i == 0 { 0 } else { f.context };
                let after = if next.is_none() { 0 } else { f.context };
                let count = equal.saturating_sub(before + after);
                (count >= f.minimum.max(1)
                    && !expanded.contains(&(new + before))
                    && !self.changes.is_empty())
                .then_some(before..before + count)
            });
            let mut line = 0;
            while line < equal {
                if let Some(gap) = gap.as_ref().filter(|range| range.start == line) {
                    out.push(Row {
                        hidden: gap.len(),
                        ..Default::default()
                    });
                    line = gap.end;
                } else {
                    out.push(Row {
                        old: Some(old + line),
                        new: Some(new + line),
                        ..Default::default()
                    });
                    line += 1;
                }
            }
            let Some(c) = next else {
                break;
            };
            let start = out.rows.len();
            let offset = if side { 0 } else { c.old.len() };
            for j in 0..c.old.len().max(offset + c.new.len()) {
                let a = c.old.start + j;
                let b = c.new.start + j.saturating_sub(offset);
                out.push(Row {
                    old: (a < c.old.end).then_some(a),
                    new: (j >= offset && b < c.new.end).then_some(b),
                    change: Some(i),
                    hidden: 0,
                });
            }
            out.spans.push(start..out.rows.len());
            old = c.old.end;
            new = c.new.end;
        }
        out
    }
    /// The accessible viewer joins changes within three context lines
    /// of each other on either side, without joining their revert buttons.
    pub fn groups(&self) -> Vec<Range<usize>> {
        let mut groups: Vec<Range<usize>> = Vec::new();
        for (i, c) in self.changes.iter().enumerate() {
            if let Some(last) = groups.last_mut()
                && c.old.start <= self.changes[i - 1].old.end + 6
            {
                last.end = i + 1;
            } else {
                groups.push(i..i + 1);
            }
        }
        groups
    }
}

impl Change {
    pub fn revert(&self, original: &str, current: &str) -> Option<String> {
        let before = original.split('\n').collect::<Vec<_>>();
        let mut after = current.split('\n').collect::<Vec<_>>();
        if self.new.end > after.len() {
            return None;
        }
        after.splice(
            self.new.clone(),
            before.get(self.old.clone())?.iter().copied(),
        );
        Some(after.join("\n"))
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Highlight {
    /// Changed Unicode scalar columns, never raw byte offsets.
    pub removed: Vec<Range<usize>>,
    pub added: Vec<Range<usize>>,
}

impl Highlight {
    pub fn between(left: &str, right: &str, trim: bool) -> Self {
        fn tokens(s: &str, trim: bool) -> (Vec<&str>, Vec<usize>) {
            let start = if trim {
                s[..s.len() - s.trim_start().len()].chars().count()
            } else {
                0
            };
            let s = if trim { s.trim() } else { s };
            // Natural-language word boundaries treat a.b as one word. In a
            // code diff the unchanged receiver must not be marked changed.
            let mut words = Vec::new();
            let mut start_byte = 0;
            let mut last = 0;
            for (at, g) in s.grapheme_indices(true) {
                let class = match g.chars().next().unwrap() {
                    c if c.is_alphanumeric() || c == '_' => 1,
                    c if c.is_whitespace() => 2,
                    _ => 0,
                };
                if at > 0 && (class != last || class == 0) {
                    words.push(&s[start_byte..at]);
                    start_byte = at;
                }
                last = class;
            }
            if start_byte < s.len() {
                words.push(&s[start_byte..]);
            }
            let mut offset = vec![start];
            for word in &words {
                offset.push(*offset.last().unwrap() + word.chars().count());
            }
            (words, offset)
        }
        let (a, x) = tokens(left, trim);
        let (b, y) = tokens(right, trim);
        let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let suffix = a[prefix..]
            .iter()
            .rev()
            .zip(b[prefix..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        let a = &a[prefix..a.len() - suffix];
        let b = &b[prefix..b.len() - suffix];
        let ops: Vec<DiffOp> = capture_diff_slices_deadline(
            Algorithm::Myers,
            a,
            b,
            Some(Instant::now() + Duration::from_millis(3)),
        );
        let mut out = Self::default();
        for op in ops {
            if op.tag() == DiffTag::Equal {
                continue;
            }
            let old = op.old_range();
            let new = op.new_range();
            if !old.is_empty() {
                out.removed.push(x[prefix + old.start]..x[prefix + old.end]);
            }
            if !new.is_empty() {
                out.added.push(y[prefix + new.start]..y[prefix + new.end]);
            }
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn rows(a: &str, b: &str, side: bool) -> Vec<(Option<usize>, Option<usize>)> {
        Script::new(a, b, false)
            .layout(side, None, &HashSet::new())
            .rows
            .into_iter()
            .map(|r| (r.old, r.new))
            .collect()
    }

    #[test]
    fn changed_rows_inline_and_parallel_keep_source_positions() {
        let (a, b) = ("a\nb\nc\n", "a\nx\nc\n");
        assert_eq!(
            rows(a, b, true),
            [
                (Some(0), Some(0)),
                (Some(1), Some(1)),
                (Some(2), Some(2)),
                (Some(3), Some(3))
            ]
        );
        assert_eq!(
            rows(a, b, false),
            [
                (Some(0), Some(0)),
                (Some(1), None),
                (None, Some(1)),
                (Some(2), Some(2)),
                (Some(3), Some(3))
            ]
        );
    }
    #[test]
    fn pure_insertion() {
        assert_eq!(
            rows("a\n", "a\nb\n", true),
            [(Some(0), Some(0)), (None, Some(1)), (Some(1), Some(2))]
        );
    }
    #[test]
    fn pure_deletion() {
        assert_eq!(
            rows("a\nb\n", "a\n", false),
            [(Some(0), Some(0)), (Some(1), None), (Some(2), Some(1))]
        );
    }
    #[test]
    fn whitespace_is_optional_and_not_changed_outside_reverted_hunk() {
        let (a, b) = ("   fn f\n \tx\nend", "fn f \ny\nend");
        assert_eq!(Script::new(a, b, false).changes[0].old, 0..2);
        let c = &Script::new(a, b, true).changes[0];
        assert_eq!(c.old, 1..2);
        assert_eq!(c.revert(a, b).unwrap(), "fn f \n \tx\nend");
    }
    #[test]
    fn changed_words_hold_unicode_scalar_positions_even_after_indentation() {
        let h = Highlight::between("    id: u32,", "  id: u64,", true);
        assert_eq!(h.removed.as_slice(), &[8..11]);
        assert_eq!(h.added.as_slice(), &[6..9]);
        let h = Highlight::between("🙂 λ.café()", "🙂 λ.clear().clone()", false);
        assert_eq!(h.removed.as_slice(), &[4..8]);
        assert_eq!(h.added.as_slice(), &[4..17]);
    }
    #[test]
    fn reconstructs_text_and_last_newline_for_all_short_edit_combinations() {
        let samples = [
            "",
            "\n",
            "\n\n",
            "a",
            "a\n",
            "a\nb",
            "a\nb\n",
            "x\na",
            "b\na\n",
            "λ\nλ\nβ",
            "a\n\nb\nc\n\n",
        ];
        for a in samples {
            for b in samples {
                let script = Script::new(a, b, false);
                let mut text = b.to_owned();
                for c in script.changes.iter().rev() {
                    text = c.revert(a, &text).unwrap();
                }
                assert_eq!(text, a);
                for side in [true, false] {
                    let layout = script.layout(side, None, &HashSet::new());
                    for pos in [&layout.original, &layout.modified] {
                        assert!(pos.iter().all(Option::is_some));
                        assert!(pos.windows(2).all(|p| p[0] < p[1]));
                    }
                }
            }
        }
    }
    #[test]
    fn large_files_align_once_instead_of_marking_the_remaining_rows_changed() {
        let before = (0..12000)
            .map(|i| format!("line {i}\n"))
            .collect::<String>();
        let after = before
            .replace("line 120\n", "inserted\nline 120\n")
            .replace("line 10945\n", "");
        let diff = Script::new(&before, &after, true);
        assert_eq!(diff.changes.len(), 2);
        assert_eq!(
            diff.changes[0],
            Change {
                old: 120..120,
                new: 120..121
            }
        );
        assert_eq!(
            diff.changes[1],
            Change {
                old: 10945..10946,
                new: 10946..10946
            }
        );
        assert_eq!(diff.groups(), vec![0..1, 1..2]);
        let fold = Some(Folding {
            context: 3,
            minimum: 3,
        });
        let view = diff.layout(true, fold, &HashSet::new());
        assert_eq!(view.rows.len(), 17);
        let open = diff.layout(true, fold, &HashSet::from([0]));
        assert_eq!(open.modified[1], Some(1));
        assert_eq!(open.modified[500], None);
    }
}
