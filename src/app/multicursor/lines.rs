//! Line edits operate on logical rows, excluding a terminal column-one
//! boundary. Newlines are separators so moving the last line can't join it
//! to the previous line, even when the file has no trailing newline.
use super::*;

#[derive(Copy, Clone)]
pub(in crate::app) enum Command {
    Duplicate(bool),
    Move(bool),
    Insert(bool),
    Delete,
    Select,
    Indent(bool),
    Comment(Option<bool>),
}

fn touched(doc: &Index<'_>, range: Span) -> Span {
    let (a, b) = ordered(range);
    (doc.line(a), doc.line(b.saturating_sub(usize::from(a != b))))
}
fn blocks(doc: &Index<'_>, spans: &[Span], join: bool) -> Vec<Span> {
    let mut selected = spans.iter().map(|s| touched(doc, *s)).collect::<Vec<_>>();
    selected.sort_unstable();
    let mut out: Vec<Span> = vec![];
    for (a, b) in selected {
        if let Some(previous) = out.last_mut()
            && a <= previous.1 + usize::from(join)
        {
            previous.1 = previous.1.max(b);
        } else {
            out.push((a, b));
        }
    }
    out
}

fn expand(doc: &Index<'_>, spans: &[Span]) -> Vec<Span> {
    spans
        .iter()
        .map(|&s| {
            let (a, b) = ordered(s);
            let (first, last) = touched(doc, s);
            let start = doc.start(first);
            let mut end = doc.start(last + 1);
            if a == start && b == end && b > a {
                end = doc.start(last + 2);
            }
            (start, end)
        })
        .collect()
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

#[derive(Clone, Copy, Default)]
struct Mapping {
    line: usize,
    edge: usize,
    delta: isize,
    indent: bool,
}

fn map_spans(doc: &Index<'_>, next: &str, spans: &[Span], mapping: &[Mapping]) -> Vec<Span> {
    let new = Index::new(next);
    spans
        .iter()
        .map(|&span| {
            let (a, b) = ordered(span);
            let last = touched(doc, span).1;
            let position = |pos: usize| {
                let (line, col) = doc.position_in_line(pos);
                if pos == b && line > last {
                    return new.start(mapping[last].line + 1);
                }
                let Mapping {
                    line: row,
                    edge,
                    delta,
                    indent,
                } = mapping[line];
                let next_col =
                    if col < edge || (indent && a != b && pos == a && col == edge && delta > 0) {
                        col
                    } else {
                        col.saturating_add_signed(delta).max(edge.min(col))
                    };
                (new.start(row) + next_col).min(new.end(row))
            };
            (position(span.0), position(span.1))
        })
        .collect()
}

fn prefixes(
    doc: &Index<'_>,
    spans: &[Span],
    cmd: Command,
    tab: usize,
    spaces: bool,
    ext: &str,
    gap: bool,
    ignore_empty: bool,
) -> (String, Vec<Span>) {
    let mut rows = doc.text.split('\n').map(str::to_owned).collect::<Vec<_>>();
    let mut mapping = (0..rows.len())
        .map(|line| Mapping {
            line,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    for (first, last) in blocks(doc, spans, false) {
        let edited = match cmd {
            Command::Comment(mode) => {
                let source = doc.slice((doc.start(first), doc.end(last)));
                let Some((new, _)) = comments::line_edit(
                    source,
                    (0, source.chars().count()),
                    ext,
                    mode,
                    gap,
                    ignore_empty,
                    tab,
                ) else {
                    continue;
                };
                new.split('\n').map(str::to_owned).collect::<Vec<_>>()
            }
            Command::Indent(increase) => (first..=last)
                .map(|i| {
                    let line = doc.row(i);
                    if first != last && line.is_empty() {
                        String::new()
                    } else {
                        indentation::move_indent(line, tab, spaces, increase)
                    }
                })
                .collect(),
            _ => unreachable!(),
        };
        for (i, new) in (first..=last).zip(edited) {
            let old = doc.row(i);
            let before = indent_of(old).len();
            let after = indent_of(&new).len();
            let indent = matches!(cmd, Command::Indent(_));
            let mut delta = new.len() as isize - old.len() as isize;
            let edge = if indent {
                before.min(after)
            } else {
                let left = old
                    .bytes()
                    .zip(new.bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                let left = left.min(before.min(after));
                let (short, long) = if delta > 0 {
                    (old, new.as_str())
                } else {
                    (new.as_str(), old)
                };
                if !short[left..].is_empty()
                    && let Some(offset) = long[left..].find(&short[left..])
                {
                    delta = delta.signum() * offset as isize;
                }
                left
            };
            mapping[i] = Mapping {
                line: i,
                edge,
                delta,
                indent,
            };
            rows[i] = new;
        }
    }
    let next = rows.join("\n");
    let moved = map_spans(doc, &next, spans, &mapping);
    (next, moved)
}

fn delete(doc: &Index<'_>, spans: &[Span]) -> (String, Vec<Span>) {
    let mut removed = vec![false; doc.last() + 1];
    for (a, b) in blocks(doc, spans, true) {
        removed[a..=b].fill(true);
    }
    let mut kept = vec![];
    let mut positions = vec![];
    for (i, skip) in removed.into_iter().enumerate() {
        positions.push(kept.len());
        if !skip {
            kept.push(doc.row(i));
        }
    }
    let next = kept.join("\n");
    let new = Index::new(&next);
    let moved = spans
        .iter()
        .map(|&span| {
            let (first, _) = touched(doc, span);
            let (_, column) = doc.position_in_line(span.1);
            let target = positions[first].min(new.last());
            let pos = (new.start(target) + column).min(new.end(target));
            (pos, pos)
        })
        .collect();
    (next, moved)
}

fn insert(
    doc: &Index<'_>,
    spans: &[Span],
    below: bool,
    indent: bool,
    unit: &str,
) -> (String, Vec<Span>) {
    let mut actions = spans
        .iter()
        .enumerate()
        .map(|(i, s)| (doc.line(s.1) + usize::from(below), i))
        .collect::<Vec<_>>();
    actions.sort_unstable();
    let mut next = String::with_capacity(doc.text.len() + spans.len());
    let mut carets = vec![(0, 0); spans.len()];
    let mut row = 0;
    let mut chars = 0;
    for (before, i) in actions {
        while row < before {
            if row > 0 {
                next.push('\n');
                chars += 1;
            }
            let line = doc.row(row);
            next.push_str(line);
            chars += line.chars().count();
            row += 1;
        }
        if row > 0 {
            next.push('\n');
            chars += 1;
        }
        let from = if before > 0 {
            doc.row(before - 1)
        } else {
            doc.row(0)
        };
        if indent {
            let prefix = indent_of(from);
            next.push_str(prefix);
            chars += prefix.len();
            if before > 0 && from.trim_end().ends_with(['(', '[', '{']) {
                next.push_str(unit);
                chars += unit.len();
            }
        }
        carets[i] = (chars, chars);
        if before == 0 {
            next.push('\n');
            chars += 1;
        }
    }
    while row <= doc.last() {
        if row > 0 {
            next.push('\n');
        }
        next.push_str(doc.row(row));
        row += 1;
    }
    (next, carets)
}
fn reorder(
    doc: &Index<'_>,
    spans: &[Span],
    cmd: Command,
    smart: bool,
    unit: &str,
) -> (String, Vec<Span>) {
    let mut mapping = (0..=doc.last())
        .map(|line| Mapping {
            line,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut order = (0..=doc.last()).collect::<Vec<_>>();
    let mut adjusted = HashMap::new();
    let mut kept = vec![];
    let mut stationary = HashSet::new();
    match cmd {
        Command::Duplicate(below) => {
            order.clear();
            let mut row = 0;
            for (a, b) in blocks(doc, spans, false) {
                while row < a {
                    mapping[row].line = order.len();
                    order.push(row);
                    row += 1;
                }
                if below {
                    order.extend(a..=b);
                }
                for r in a..=b {
                    mapping[r].line = order.len();
                    order.push(r);
                }
                if !below {
                    order.extend(a..=b);
                }
                row = b + 1;
            }
            while row <= doc.last() {
                mapping[row].line = order.len();
                order.push(row);
                row += 1;
            }
        }
        Command::Move(down) => {
            // A move edits both the selected rows and their neighbor.
            // When those operations overlap, retain the first command in
            // the cluster. A second caret on the same row must not swap it
            // straight back again.
            let mut taken = vec![false; doc.last() + 1];
            for &s in spans {
                let (a, b) = touched(doc, s);
                if down && b == doc.last() || !down && a == 0 {
                    stationary.insert(s);
                    kept.push(s);
                    continue;
                }
                let side = if down { b + 1 } else { a - 1 };
                let low = a.min(side);
                let high = b.max(side);
                let conflict = taken[low..=high].iter().any(|v| *v);
                taken[low..=high].fill(true);
                if conflict {
                    continue;
                }
                kept.push(s);
                if down {
                    order[a..=side].rotate_right(1);
                } else {
                    order[side..=b].rotate_left(1);
                }
                if smart && a == b {
                    let mut prefix = String::new();
                    for row in (0..low).rev() {
                        let prev = doc.row(row);
                        if prev.trim().is_empty() {
                            continue;
                        }
                        prefix = indent_of(prev).into();
                        if prev.trim_end().ends_with(['(', '[', '{']) {
                            prefix.push_str(unit);
                        }
                        break;
                    }
                    for row in low..=if down { high } else { low } {
                        let old = order[row];
                        let line = doc.row(old);
                        if line.trim().is_empty() {
                            continue;
                        }
                        if line.trim_start().starts_with(['}', ']', ')']) {
                            prefix.truncate(prefix.len().saturating_sub(unit.len()));
                        }
                        if indent_of(line) != prefix {
                            adjusted.insert(
                                old,
                                format!("{prefix}{}", line.trim_start_matches([' ', '\t'])),
                            );
                            mapping[old].delta =
                                prefix.len() as isize - indent_of(line).len() as isize;
                        }
                        if line.trim_end().ends_with(['(', '[', '{']) {
                            prefix.push_str(unit);
                        }
                    }
                }
            }
            for (line, &old) in order.iter().enumerate() {
                mapping[old].line = line;
            }
        }
        _ => unreachable!(),
    }
    let next = order
        .into_iter()
        .map(|n| {
            adjusted
                .get(&n)
                .map(String::as_str)
                .unwrap_or_else(|| doc.row(n))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let ranges = if kept.is_empty() { spans } else { &kept };
    let mut moved = map_spans(doc, &next, ranges, &mapping);
    if !stationary.is_empty() {
        let result = Index::new(&next);
        for (&s, range) in ranges.iter().zip(&mut moved) {
            if !stationary.contains(&s) {
                continue;
            }
            let at = |n| {
                let (r, col) = doc.position_in_line(n);
                (result.start(r) + col).min(result.end(r))
            };
            *range = (at(s.0), at(s.1));
        }
    }
    (next, moved)
}

pub(in crate::app) struct LineOptions {
    size: usize,
    spaces: bool,
    gap: bool,
    ignore: bool,
    auto: String,
}
impl LineOptions {
    pub fn new(app: &VSCodeClone, size: usize, spaces: bool) -> Self {
        Self {
            size,
            spaces,
            gap: app.custom_setting("editor.comments.insertSpace", true),
            ignore: app.custom_setting("editor.comments.ignoreEmptyLines", true),
            auto: app.str_setting("editor.autoIndent", "full"),
        }
    }
    pub fn apply(
        &self,
        source: &str,
        spans: &[Span],
        cmd: Command,
        ext: &str,
    ) -> (String, Vec<Span>) {
        let Self {
            size,
            spaces,
            gap,
            ignore,
            ref auto,
        } = *self;
        let doc = Index::new(source);
        match cmd {
            Command::Select => (source.to_string(), expand(&doc, spans)),
            Command::Insert(below) => insert(
                &doc,
                spans,
                below,
                auto != "none",
                &indentation::tab_string(size, spaces, 0),
            ),
            Command::Delete => delete(&doc, spans),
            Command::Duplicate(_) | Command::Move(_) => reorder(
                &doc,
                spans,
                cmd,
                auto == "full"
                    && matches!(
                        ext,
                        "rs" | "ts"
                            | "js"
                            | "tsx"
                            | "jsx"
                            | "cpp"
                            | "c"
                            | "java"
                            | "cs"
                            | "go"
                            | "json"
                            | "jsonc"
                    ),
                &indentation::tab_string(size, spaces, 0),
            ),
            Command::Indent(_) | Command::Comment(_) => {
                prefixes(&doc, spans, cmd, size, spaces, ext, gap, ignore)
            }
        }
    }
}
impl VSCodeClone {
    fn line_command(&mut self, cmd: Command) {
        let (size, spaces) = self.indentation();
        let options = LineOptions::new(self, size, spaces);
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let ext = Self::syntax_extension_for(tab);
        let doc = Index::new(&tab.content);
        if matches!(cmd, Command::Select) {
            tab.multi.remember(&spans);
            tab.multi.reset_motion();
            tab.set_spans(expand(&doc, &spans), true);
            return;
        }
        let (next, selected) = options.apply(&tab.content, &spans, cmd, &ext);
        if next != tab.content {
            tab.pairs.changed(&tab.content, &next);
            tab.content = next;
            tab.preview = false;
            self.last_edit_at = Some(std::time::Instant::now());
        }
        tab.multi.clear();
        tab.set_spans(selected, false);
        self.editor_focus_request = true;
        self.suggest.close();
    }
    pub(in crate::app) fn insert_line_relative(&mut self, below: bool) {
        self.line_command(Command::Insert(below));
    }
    pub(in crate::app) fn delete_active_line(&mut self) {
        self.line_command(Command::Delete);
    }
    pub(in crate::app) fn copy_active_line(&mut self, direction: i32) {
        self.line_command(Command::Duplicate(direction > 0));
    }
    pub(in crate::app) fn move_active_line(&mut self, direction: i32) {
        self.line_command(Command::Move(direction > 0));
    }
    pub(in crate::app) fn select_current_lines(&mut self) {
        self.line_command(Command::Select);
    }
    pub(in crate::app) fn indent_selection_lines(&mut self, increase: bool) {
        self.line_command(Command::Indent(increase));
    }
    pub(in crate::app) fn comment_selections(&mut self, mode: Option<bool>) {
        self.line_command(Command::Comment(mode));
    }

    pub(in crate::app) fn block_selections(&mut self) {
        let spaces = self.custom_setting("editor.comments.insertSpace", true);
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let ext = Self::syntax_extension_for(tab);
        let config = crate::textmate::language_config(&ext);
        let Some((open, close)) = comments::block_markers(&ext, config.as_deref()) else {
            return;
        };
        let doc = Index::new(&tab.content);
        let mut edits = vec![];
        for span in spans {
            let bytes = doc.bytes(span);
            let selected = &doc.text[bytes.clone()];
            let left = &doc.text[..bytes.start];
            let right = &doc.text[bytes.end..];
            let pre = left.strip_suffix(' ').unwrap_or(left);
            let post = right.strip_prefix(' ').unwrap_or(right);
            let (range, text, offset, len) = if let Some(inner) = selected
                .strip_prefix(open)
                .and_then(|s| s.strip_suffix(close))
            {
                let inner = inner.strip_prefix(' ').unwrap_or(inner);
                let inner = inner.strip_suffix(' ').unwrap_or(inner);
                (bytes, inner.to_owned(), 0, inner.chars().count())
            } else if let (Some(prefix), Some(suffix)) =
                (pre.strip_suffix(open), post.strip_prefix(close))
            {
                (
                    prefix.len()..doc.text.len() - suffix.len(),
                    selected.to_owned(),
                    0,
                    selected.chars().count(),
                )
            } else {
                let gap = if spaces { " " } else { "" };
                (
                    bytes,
                    format!("{open}{gap}{selected}{gap}{close}"),
                    open.chars().count() + gap.len(),
                    selected.chars().count(),
                )
            };
            let mut edit = typing::Edit::plain(range, text);
            edit.selection = if span.0 <= span.1 {
                (offset, offset + len)
            } else {
                (offset + len, offset)
            };
            edits.push(edit);
        }
        let after = typing::apply_many(&mut tab.content, edits, &mut tab.pairs);
        tab.preview = false;
        tab.multi.clear();
        tab.set_spans(after, false);
        self.last_edit_at = Some(std::time::Instant::now());
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn movement_preserves_missing_final_newline_and_unicode_positions() {
        let doc = Index::new("abc\n文é");
        let (new, spans) = reorder(&doc, &[(5, 5)], Command::Move(false), false, "    ");
        assert_eq!(new, "文é\nabc");
        assert_eq!(spans, [(1, 1)]);
        let (new, spans) = reorder(&doc, &[(0, 4)], Command::Move(true), false, "    ");
        assert_eq!(new, "文é\nabc");
        assert_eq!(spans, [(3, 6)]);
    }
    #[test]
    fn copy_once_per_line_and_insert_once_per_selection() {
        let doc = Index::new("abc\ndef");
        let (text, cursors) = reorder(
            &doc,
            &[(0, 1), (3, 3)],
            Command::Duplicate(true),
            false,
            "  ",
        );
        assert_eq!(text, "abc\nabc\ndef");
        assert_eq!(cursors, [(4, 5), (7, 7)]);
        let (text, cursors) = insert(&doc, &[(0, 1), (3, 3)], true, true, "  ");
        assert_eq!(text, "abc\n\n\ndef");
        assert_eq!(cursors, [(4, 4), (5, 5)]);
        let (text, cursors) = insert(&doc, &[(0, 1), (3, 3)], false, true, "  ");
        assert_eq!(text, "\n\nabc\ndef");
        assert_eq!(cursors, [(0, 0), (1, 1)]);
    }
    #[test]
    fn adjacent_commands_do_not_move_or_delete_a_shared_row_twice() {
        let doc = Index::new("aa\nbb\ncc\ndd");
        let (text, cursors) = reorder(&doc, &[(3, 3), (6, 6)], Command::Move(true), false, "    ");
        assert_eq!(text, "aa\ncc\nbb\ndd");
        assert_eq!(cursors, [(6, 6)]);
        let (text, _) = delete(&doc, &[(0, 3), (3, 3), (4, 4)]);
        assert_eq!(text, "cc\ndd");
    }
    #[test]
    fn insertion_and_deletion_do_not_consume_unselected_empty_rows() {
        let doc = Index::new("x\n\ny\n");
        assert_eq!(delete(&doc, &[(0, 0)]).0, "\ny\n");
        assert_eq!(delete(&doc, &[(3, 3)]).0, "x\n\n");
        assert_eq!(delete(&doc, &[(5, 5)]).0, "x\n\ny");
        assert_eq!(delete(&doc, &[(0, 5)]).0, "");
        assert_eq!(insert(&doc, &[(5, 5)], true, true, "    ").0, "x\n\ny\n\n");
    }
    #[test]
    fn indent_keeps_new_leading_spaces_inside_word_selection() {
        let doc = Index::new("    hello\n  world");
        let (text, ranges) = prefixes(
            &doc,
            &[(4, 9), (12, 17)],
            Command::Indent(true),
            4,
            true,
            "rs",
            true,
            true,
        );
        assert_eq!(text, "        hello\n    world");
        assert_eq!(ranges, [(4, 13), (16, 23)]);
    }
}
