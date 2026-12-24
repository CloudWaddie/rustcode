//! Undo belongs to the document. egui's input histories are per-widget and
//! include caret moves, so a split editor or an edit from Find can otherwise
//! jump over a change. Store UTF-8 deltas with character-based cursor ranges.
use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Instant};

const MAX_CHANGES: usize = 1000;
const MAX_BYTES: usize = 32 * 1024 * 1024;
type Selection = (usize, usize);
type Format = (bool, FileEncoding);

#[derive(Default, Clone)]
pub(super) struct History(Rc<RefCell<Log>>);

struct Snapshot {
    text: String,
    selection: Selection,
    extra: Vec<Selection>,
    format: Format,
}

// Weak members let closed documents release even a very large undo log.
// A group stays linked only while every document is at the same change.
type Group = Rc<[std::rc::Weak<RefCell<Log>>]>;
pub(super) fn group_edits(histories: &[History]) {
    let group: Group = histories
        .iter()
        .map(|history| Rc::downgrade(&history.0))
        .collect();
    for history in histories {
        if let Some(change) = history.0.borrow_mut().past.back_mut() {
            change.group = Some(group.clone());
        }
    }
}
impl History {
    fn group(&self, redo: bool) -> Option<Group> {
        let log = self.0.borrow();
        if redo {
            log.future.last()
        } else {
            log.past.back()
        }?
        .group
        .clone()
    }

    fn linked(&self, redo: bool) -> Option<Group> {
        let group = self.group(redo)?;
        for member in group.iter() {
            let history = History(member.upgrade()?);
            if !Rc::ptr_eq(&group, &history.group(redo)?) {
                return None;
            }
        }
        Some(group)
    }

    fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

struct Change {
    group: Option<Group>,
    offset: usize,
    removed: String,
    inserted: String,
    before: (Selection, Format),
    after: (Selection, Format),
    before_extra: Vec<Selection>,
    after_extra: Vec<Selection>,
    kind: Option<MultiChange>,
}

/// The document delta for one multi-cursor keystroke can span several
/// lines, even when the inserted text is just one character. Classify it
/// using the leftmost selection, independent of all earlier displacements.
#[derive(PartialEq, Clone, Copy)]
enum MultiChange {
    Insert,
    Space,
    Backspace,
    Delete,
}

fn multi_kind(
    old: &Snapshot,
    text: &str,
    cursor: Selection,
    extra: &[Selection],
) -> Option<MultiChange> {
    if old.extra.is_empty()
        || old.extra.len() != extra.len()
        || cursor.0 != cursor.1
        || extra.iter().any(|(a, b)| a != b)
    {
        return None;
    }
    let before = std::iter::once(&old.selection)
        .chain(&old.extra)
        .map(|(a, b)| (*a).min(*b))
        .min()?;
    let after = std::iter::once(&cursor).chain(extra).map(|p| p.1).min()?;
    if after < before {
        return Some(MultiChange::Backspace);
    }
    if after == before {
        return Some(MultiChange::Delete);
    }
    let mut typed = text.chars().skip(before).take(after - before);
    let first = typed.next()?;
    if first == '\n' || typed.any(|c| c == '\n') {
        return None;
    }
    Some(if first == ' ' {
        MultiChange::Space
    } else {
        MultiChange::Insert
    })
}

impl Change {
    fn size(&self) -> usize {
        self.removed.len()
            + self.inserted.len()
            + (self.before_extra.len() + self.after_extra.len()) * std::mem::size_of::<Selection>()
    }

    fn between(
        old: &Snapshot,
        new: &str,
        cursor: Selection,
        extra: &[Selection],
        format: Format,
    ) -> Self {
        let a = old.text.as_bytes();
        let b = new.as_bytes();
        let mut prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        while !new.is_char_boundary(prefix) || !old.text.is_char_boundary(prefix) {
            prefix -= 1;
        }
        // At a repeated character adjacent insertions are ambiguous. Anchor
        // the delta to the previous selection when its surrounding text is
        // unchanged. Otherwise a typed word can split into several undos.
        let (left, right) = (
            old.selection.0.min(old.selection.1),
            old.selection.0.max(old.selection.1),
        );
        let mut selection_suffix = None;
        if left <= prefix && right <= a.len() {
            let before = old
                .text
                .char_indices()
                .nth(left)
                .map(|(i, _)| i)
                .unwrap_or(a.len());
            let end = if left == right {
                before
            } else {
                old.text
                    .char_indices()
                    .nth(right)
                    .map(|(i, _)| i)
                    .unwrap_or(a.len())
            };
            if before <= prefix && b.len() >= before + (a.len() - end) && b.ends_with(&a[end..]) {
                prefix = before;
                selection_suffix = Some(a.len() - end);
            }
        }
        let mut suffix = a[prefix..]
            .iter()
            .rev()
            .zip(b[prefix..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        if let Some(end) = selection_suffix {
            suffix = end;
        }
        while !new.is_char_boundary(b.len() - suffix)
            || !old.text.is_char_boundary(a.len() - suffix)
        {
            suffix -= 1;
        }
        Self {
            group: None,
            offset: prefix,
            removed: old.text[prefix..a.len() - suffix].to_string(),
            inserted: new[prefix..b.len() - suffix].to_string(),
            before: (old.selection, old.format),
            after: (cursor, format),
            kind: multi_kind(old, new, cursor, extra),
            before_extra: old.extra.clone(),
            after_extra: extra.to_vec(),
        }
    }

    fn extend(&mut self, next: &Change, mid: &str, text: &str) -> bool {
        if self.after != next.before
            || self.after_extra != next.before_extra
            || self.after.1 != next.after.1
        {
            return false;
        }
        if !self.after_extra.is_empty() || !next.after_extra.is_empty() {
            if self.kind.is_none() || self.kind != next.kind {
                return false;
            }
            // Both intervals are measured in the intermediate snapshot.
            // Include unchanged gaps between cursors exactly once.
            let left = self.offset.min(next.offset);
            let right = (self.offset + self.inserted.len()).max(next.offset + next.removed.len());
            self.removed.insert_str(0, &mid[left..self.offset]);
            self.removed
                .push_str(&mid[self.offset + self.inserted.len()..right]);
            self.inserted.clear();
            self.inserted
                .push_str(&text[left..right - next.removed.len() + next.inserted.len()]);
            self.offset = left;
            self.after = next.after;
            self.after_extra.clone_from(&next.after_extra);
            return true;
        }
        if self.after != next.before || self.after.1 != next.after.1 || next.inserted.contains('\n')
        {
            return false;
        }
        if next.removed.is_empty()
            && self.offset + self.inserted.len() == next.offset
            && !self.inserted.is_empty()
        {
            // The first space starts a new word group. A run of spaces
            // forms an independent group, as does pressing Enter and
            // typing on the newly created line.
            let spaces = self.inserted.bytes().all(|b| b == b' ');
            if (next.inserted.starts_with(' ') && !spaces)
                || (spaces && self.inserted.len() > 1 && !next.inserted.starts_with(' '))
            {
                return false;
            }
            self.inserted.push_str(&next.inserted);
        } else if next.inserted.is_empty()
            && self.inserted.is_empty()
            && self.offset == next.offset + next.removed.len()
        {
            self.removed.insert_str(0, &next.removed);
            self.offset = next.offset;
        } else if next.inserted.is_empty() && self.inserted.is_empty() && self.offset == next.offset
        {
            self.removed.push_str(&next.removed);
        } else {
            return false;
        }
        self.after = next.after;
        true
    }
}

#[derive(Default)]
struct Log {
    latest: Option<Snapshot>,
    past: VecDeque<Change>,
    future: Vec<Change>,
    bytes: usize,
    typing: bool,
}

impl Log {
    fn observe(
        &mut self,
        text: &str,
        selection: Option<Selection>,
        extra: &[Selection],
        format: Format,
        typing: bool,
    ) {
        let Some(latest) = self.latest.as_mut() else {
            self.latest = Some(Snapshot {
                text: text.to_owned(),
                selection: selection.unwrap_or_default(),
                extra: extra.to_vec(),
                format,
            });
            return;
        };
        let cursor = selection.unwrap_or(latest.selection);
        if latest.text == text && latest.format == format {
            if latest.selection != cursor || selection.is_some() && latest.extra != extra {
                self.typing = false;
            }
            if selection.is_some() && latest.extra != extra {
                latest.extra.clear();
                latest.extra.extend_from_slice(extra);
            }
            latest.selection = cursor;
            return;
        }
        let change = Change::between(latest, text, cursor, extra, format);
        let can_group = typing && self.typing;
        self.future.clear();
        self.typing = typing;
        let mut extended = false;
        if can_group && let Some(previous) = self.past.back_mut() {
            let before = previous.size();
            extended = previous.extend(&change, &latest.text, text);
            if extended {
                self.bytes = self.bytes - before + previous.size();
            }
        }
        if !extended {
            self.bytes += change.size();
            self.past.push_back(change);
        }
        while self.past.len() > 1 && (self.past.len() > MAX_CHANGES || self.bytes > MAX_BYTES) {
            if let Some(drop) = self.past.pop_front() {
                self.bytes -= drop.size();
            }
        }
        latest.text.clear();
        latest.text.push_str(text);
        latest.selection = cursor;
        latest.format = format;
        latest.extra.clear();
        latest.extra.extend_from_slice(extra);
    }

    fn step(&mut self, redo: bool) -> Option<&Snapshot> {
        let snapshot = self.latest.as_mut()?;
        let change = if redo {
            self.future.pop()?
        } else {
            self.past.pop_back()?
        };
        let (remove, insert, after) = if redo {
            (&change.removed, &change.inserted, change.after)
        } else {
            (&change.inserted, &change.removed, change.before)
        };
        let range = change.offset..change.offset + remove.len();
        if snapshot.text.get(range.clone()) != Some(remove.as_str()) {
            self.past.clear();
            self.future.clear();
            self.bytes = 0;
            return None;
        }
        snapshot.text.replace_range(range, insert);
        (snapshot.selection, snapshot.format) = after;
        snapshot.extra.clone_from(if redo {
            &change.after_extra
        } else {
            &change.before_extra
        });
        self.typing = false;
        if redo {
            self.bytes += change.size();
            self.past.push_back(change);
        } else {
            self.bytes -= change.size();
            self.future.push(change);
        }
        Some(snapshot)
    }
}

impl EditorTab {
    pub(super) fn record_edit(&self, selection: Option<Selection>, typing: bool) {
        if !self.editable() {
            return;
        }
        let mut log = self.history.0.borrow_mut();
        let selection = selection.or_else(|| {
            if log
                .latest
                .as_ref()
                .is_none_or(|old| old.text != self.content)
            {
                let caret =
                    char_index_at_line_col(&self.content, self.cursor_line, self.cursor_col);
                Some((caret, caret))
            } else {
                None
            }
        });
        log.observe(
            &self.content,
            selection,
            &self.multi.extra,
            (self.crlf, self.encoding),
            typing,
        );
    }

    pub(super) fn finish_edit(&self) {
        self.record_edit(self.selection_request, false);
        self.history.0.borrow_mut().typing = false;
    }

    pub(super) fn undo_edit(&mut self, redo: bool) -> bool {
        if !self.editable() {
            return false;
        }
        self.finish_edit();
        let mut log = self.history.0.borrow_mut();
        let Some(snapshot) = log.step(redo) else {
            return false;
        };
        self.content.clone_from(&snapshot.text);
        (self.crlf, self.encoding) = snapshot.format;
        self.selection_request = Some(snapshot.selection);
        (self.cursor_line, self.cursor_col) = line_col_at_char(&self.content, snapshot.selection.1);
        self.multi.clear();
        self.multi.extra.clone_from(&snapshot.extra);
        self.pairs = typing::Pairs::default();
        self.restore_position = false;
        self.preview = false;
        true
    }
}

impl VSCodeClone {
    pub(super) fn record_editor_frame(&self, typing: bool) {
        if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) {
            let selected = tab.selection_request.or_else(|| {
                (self.editor_focused && !self.editor_cursor_restore && !tab.restore_position).then(
                    || {
                        if self.editor_selection_start == self.editor_selection_end {
                            (self.editor_selection_start, self.editor_selection_end)
                        } else {
                            tab.primary_span(self.editor_selection_start, self.editor_selection_end)
                        }
                    },
                )
            });
            tab.record_edit(selected, typing && self.editor_focused);
        }
    }

    fn step_linked_documents(&mut self, redo: bool) {
        let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.editable()) else {
            return;
        };
        tab.finish_edit();
        let Some(group) = tab.history.linked(redo) else {
            return;
        };
        let mut peers = Vec::new();
        for member in group.iter() {
            let Some(history) = member.upgrade().map(History) else {
                return;
            };
            if history.same(&tab.history) {
                continue;
            }
            let Some(peer) = self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .find(|p| p.editable() && p.history.same(&history))
            else {
                return;
            };
            if !history.0.borrow().latest.as_ref().is_some_and(|last| {
                last.text == peer.content && last.format == (peer.crlf, peer.encoding)
            }) {
                return;
            }
            peers.push(history);
        }
        for history in peers {
            let mut views = self
                .tabs
                .iter_mut()
                .chain(self.grid.other_tabs_mut())
                .filter(|p| p.editable() && p.history.same(&history));
            if let Some(peer) = views.next()
                && peer.undo_edit(redo)
            {
                for view in views {
                    peer.update_copy(view);
                }
            }
        }
    }

    pub(super) fn step_history(&mut self, redo: bool) {
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.notebook_editor())
        {
            if tab.undo_edit(redo) {
                self.last_edit_at = Some(Instant::now());
                tab.selection_request = None;
                self.editor_focus_request = true;
            }
            return;
        }
        if !self
            .tabs
            .get(self.active_tab)
            .is_some_and(EditorTab::text_editable)
        {
            return;
        }
        self.step_linked_documents(redo);
        if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) {
            if tab.undo_edit(redo) {
                self.last_edit_at = Some(Instant::now());
                self.editor_cursor_restore = false;
                let y = tab.cursor_line as f32 * editor_line_height();
                if y < self.editor_scroll || y > self.editor_scroll + editor_line_height() * 22. {
                    self.editor_scroll_target = Some((y - editor_line_height() * 6.).max(0.));
                }
            }
            self.editor_focus_request = true;
            self.suggest.close();
            self.snippet_tabstops.clear();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspace_undo_links_only_unmodified_participants() {
        let mut one = EditorTab::untitled(1);
        let mut two = EditorTab::untitled(2);
        for tab in [&mut one, &mut two] {
            tab.finish_edit();
            tab.content.push_str("rename");
            tab.finish_edit();
        }
        group_edits(&[one.history.clone(), two.history.clone()]);
        assert!(one.history.linked(false).is_some());
        two.content.push('!');
        two.finish_edit();
        assert!(one.history.linked(false).is_none());
        assert!(two.undo_edit(false));
        assert!(one.history.linked(false).is_some());
        assert!(one.undo_edit(false));
        assert!(two.undo_edit(false));
        assert!(one.history.linked(true).is_some());
        drop(two);
        assert!(one.history.linked(true).is_none());
        assert!(one.undo_edit(true));
        assert_eq!(one.content, "rename");
    }

    #[test]
    fn undo_and_redo_restore_all_ranges_during_grouped_edits() {
        let mut tab = EditorTab::untitled(1);
        tab.content = "a → alpha".into();
        tab.multi.extra = vec![(1, 0)];
        tab.record_edit(Some((4, 9)), false);
        for word in ["h", "hé", "héy"] {
            let n = word.chars().count();
            tab.content = format!("{word} → {word}");
            tab.multi.extra = vec![(n, n)];
            tab.record_edit(Some((2 * n + 3, 2 * n + 3)), true);
        }
        assert!(tab.undo_edit(false));
        assert_eq!(tab.content, "a → alpha");
        assert_eq!(tab.selection_request, Some((4, 9)));
        assert_eq!(tab.multi.extra, [(1, 0)]);
        assert!(tab.undo_edit(true));
        assert_eq!(tab.content, "héy → héy");
        assert_eq!(tab.multi.extra, [(3, 3)]);
        assert_eq!(tab.selection_request, Some((9, 9)));
    }

    #[test]
    fn delta_boundaries_do_not_split_a_codepoint() {
        let mut doc = EditorTab::untitled(1);
        let texts = ["prefix🟦é後", "prefix🟪è後", "prefix🟪éé後", "prefixç", ""];
        for text in texts {
            doc.content = text.to_string();
            doc.finish_edit();
        }
        for expect in texts[..texts.len() - 1].iter().rev() {
            assert!(doc.undo_edit(false));
            assert_eq!(&doc.content, expect);
        }
        assert!(!doc.undo_edit(false));
        for expect in &texts[1..] {
            assert!(doc.undo_edit(true));
            assert_eq!(&doc.content, expect);
        }
        assert!(!doc.undo_edit(true));
    }
    #[test]
    fn separate_transactions_and_text_format_survive_save() {
        let mut tab = EditorTab::untitled(1);
        tab.content = "foo bar".into();
        tab.record_edit(Some((0, 3)), false);
        tab.content = "wow bar".into();
        tab.record_edit(Some((4, 7)), false);
        tab.content = "wow foo".into();
        tab.record_edit(Some((7, 7)), false);
        tab.crlf = true;
        tab.finish_edit();
        tab.saved.clone_from(&tab.content);
        tab.disk_format = (true, FileEncoding::Utf8);
        assert!(tab.undo_edit(false));
        assert!(!tab.crlf && tab.dirty());
        assert!(tab.undo_edit(false));
        assert_eq!(&tab.content, "wow bar");
        assert_eq!(tab.selection_request, Some((4, 7)));
        assert!(tab.undo_edit(false));
        assert_eq!(&tab.content, "foo bar");
        assert_eq!(tab.selection_request, Some((0, 3)));
        assert!(tab.undo_edit(true));
        tab.content.push('!');
        tab.finish_edit();
        assert!(!tab.undo_edit(true));
    }
    #[test]
    fn typing_words_and_replacing_multiple_lines_follow_editor_groups() {
        for (text, expected) in [
            ("Replaced", "initial\nwords\n"),
            ("One Two Three", "One Two"),
            ("one  two", "one  "),
            ("one\ntwo", "one"),
            ("a.b", "initial\nwords\n"),
        ] {
            let mut tab = EditorTab::untitled(1);
            tab.content = "initial\nwords\n".into();
            tab.record_edit(Some((0, tab.content.chars().count())), false);
            tab.content.clear();
            for (i, c) in text.chars().enumerate() {
                tab.content.push(c);
                tab.record_edit(Some((i + 1, i + 1)), true);
            }
            assert!(tab.undo_edit(false));
            assert_eq!(tab.content, expected, "{text}");
        }
    }

    #[test]
    fn typing_next_to_repeated_characters_uses_the_real_cursor() {
        let mut tab = EditorTab::untitled(1);
        tab.content = "abc".to_string();
        tab.record_edit(Some((0, 0)), false);
        for (i, c) in "abc".chars().enumerate() {
            tab.content.insert(i, c);
            tab.record_edit(Some((i + 1, i + 1)), true);
        }
        tab.undo_edit(false);
        assert_eq!(tab.content, "abc");
    }

    #[test]
    fn consecutive_typing_is_one_step_until_the_caret_moves() {
        let mut tab = EditorTab::untitled(1);
        tab.finish_edit();
        for (i, c) in "abc".chars().enumerate() {
            tab.content.push(c);
            tab.record_edit(Some((i + 1, i + 1)), true);
        }
        tab.record_edit(Some((1, 1)), false);
        tab.content.insert(1, '1');
        tab.record_edit(Some((2, 2)), true);
        let mut other = tab.clone();
        assert!(other.undo_edit(false));
        assert_eq!(&other.content, "abc");
        other.update_copy(&mut tab);
        assert!(tab.undo_edit(false));
        assert_eq!(&tab.content, "");
        tab.update_copy(&mut other);
        assert!(other.undo_edit(true));
        assert_eq!(&other.content, "abc");
    }
}
