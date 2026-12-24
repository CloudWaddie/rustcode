//! A provider's imports and primary edit refer to the same UTF-16 snapshot.
use super::*;

fn position(text: &str, value: &Value) -> Option<usize> {
    let (line, units) = json_position(value)?;
    let start: usize = text.split('\n').take(line).map(|s| s.len() + 1).sum();
    let row = text.get(start..)?.split('\n').next()?;
    let mut count = 0;
    for (i, c) in row.char_indices() {
        if count == units {
            return Some(start + i);
        }
        count += c.len_utf16();
        if count > units {
            return None;
        }
    }
    (count == units).then_some(start + row.len())
}
fn range(text: &str, value: &Value) -> Option<Range<usize>> {
    let start = position(text, value.get("start")?)?;
    let end = position(text, value.get("end")?)?;
    (start <= end).then_some(start..end)
}

#[derive(Default, Debug)]
struct Snippet {
    text: String,
    stops: Vec<(usize, usize, usize)>,
}
impl Snippet {
    fn parse(raw: &str) -> Self {
        let mut value = Self::default();
        value.parse_part(raw, 0);
        value.stops.sort_by_key(|&(i, start, _)| (i == 0, i, start));
        value.stops.dedup();
        value
    }
    fn parse_part(&mut self, raw: &str, depth: usize) {
        if depth > 16 {
            self.text.push_str(raw);
            return;
        }
        let mut it = raw.char_indices().peekable();
        while let Some((offset, c)) = it.next() {
            if self.text.len() > 4 * 1024 * 1024 || self.stops.len() > 1024 {
                return;
            }
            if c == '\\'
                && it
                    .peek()
                    .is_some_and(|(_, ch)| matches!(ch, '\\' | '$' | '}' | ',' | '|'))
            {
                self.text.push(it.next().unwrap().1);
                continue;
            }
            if c != '$' {
                self.text.push(c);
                continue;
            }
            let saved = it.clone();
            let braced = it.next_if(|(_, ch)| *ch == '{').is_some();
            let start = offset + 1 + braced as usize;
            while it.next_if(|(_, c)| c.is_ascii_digit()).is_some() {}
            let end = it.peek().map_or(raw.len(), |(i, _)| *i);
            let Ok(number) = raw[start..end].parse::<usize>() else {
                it = saved;
                self.text.push('$');
                continue;
            };
            let mut default = None;
            if braced {
                match it.next() {
                    Some((_, '}')) => {}
                    Some((from, sep @ (':' | '|'))) => {
                        let mut nesting = 1usize;
                        let mut closed = false;
                        let mut choice = None;
                        while let Some((pos, ch)) = it.next() {
                            match ch {
                                '\\' => {
                                    it.next();
                                }
                                '{' => nesting += 1,
                                '}' => {
                                    nesting -= 1;
                                    if nesting == 0 {
                                        let rest = &raw[from + 1..pos];
                                        default = Some(if sep == '|' {
                                            choice.unwrap_or_else(|| {
                                                rest.strip_suffix('|').unwrap_or(rest)
                                            })
                                        } else {
                                            rest
                                        });
                                        closed = true;
                                        break;
                                    }
                                }
                                ',' if sep == '|' && choice.is_none() => {
                                    choice = Some(&raw[from + 1..pos])
                                }
                                _ => {}
                            }
                        }
                        if !closed {
                            it = saved;
                            self.text.push('$');
                            continue;
                        }
                    }
                    _ => {
                        it = saved;
                        self.text.push('$');
                        continue;
                    }
                }
            }
            let from = self.text.len();
            if let Some(default) = default {
                self.parse_part(default, depth + 1);
            } else if number != 0
                && let Some(&(_, pos, len)) = self.stops.iter().find(|&&(i, _, _)| i == number)
            {
                self.text.extend_from_within(pos..pos + len);
            }
            self.stops.push((number, from, self.text.len() - from));
        }
    }
}

#[derive(Debug)]
struct Applied {
    selection: (usize, usize),
    tabstops: Vec<(usize, usize)>,
    mirrors: Vec<(usize, usize, usize)>,
}
fn apply(
    text: &mut String,
    item: &Item,
    fallback: Range<usize>,
    caret: usize,
    replace: bool,
) -> Option<Applied> {
    let mut primary = fallback;
    let mut raw = item.insert.as_deref().unwrap_or(&item.label);
    if let Some(edit) = &item.edit {
        let preferred = if replace { "replace" } else { "insert" };
        let r = edit
            .get("range")
            .or_else(|| edit.get(preferred))
            .or_else(|| edit.get("insert"))
            .or_else(|| edit.get("replace"))?;
        primary = range(text, r)?;
        raw = edit.get("newText").and_then(Value::as_str).unwrap_or(raw);
    }
    if !(primary.start <= caret && caret <= primary.end)
        || (text.get(primary.clone())?.contains('\n') && item.edit.is_some())
    {
        return None;
    }
    let mut additional = Vec::new();
    let mut shift = 0isize;
    for edit in &item.additional {
        let span = range(text, edit.get("range")?)?;
        let insert = edit.get("newText")?.as_str()?.replace("\r\n", "\n");
        if span.end <= primary.start {
            shift += insert.len() as isize - span.len() as isize;
        } else if span.start < primary.end {
            return None;
        }
        additional.push((span, insert));
    }
    additional.sort_by_key(|(r, _)| (r.start, r.end));
    if additional.windows(2).any(|p| p[0].0.end > p[1].0.start) {
        return None;
    }
    let raw = raw.replace("\r\n", "\n");
    let mut snippet = if item.snippet {
        Snippet::parse(&raw)
    } else {
        Snippet {
            text: raw,
            stops: vec![],
        }
    };
    if snippet.text.len() > 4 * 1024 * 1024 || snippet.stops.len() > 1024 {
        return None;
    }
    let offset = primary.start.checked_add_signed(shift)?;
    let tail = snippet.text.len();
    if !snippet.stops.is_empty() && !snippet.stops.iter().any(|&(n, _, _)| n == 0) {
        snippet.stops.push((0, tail, 0));
    }
    additional.push((primary, snippet.text));
    additional.sort_by_key(|(r, _)| (r.start, r.end));
    for (r, insert) in additional.into_iter().rev() {
        text.replace_range(r, &insert);
    }
    let mut tabstops = vec![];
    let mut mirrors = vec![];
    let mut last = None;
    let baseline = text[..offset].chars().count();
    for &(n, pos, len) in &snippet.stops {
        let start = baseline + text[offset..offset + pos].chars().count();
        let length = text[offset + pos..offset + pos + len].chars().count();
        if last == Some(n) {
            if n != 0 {
                mirrors.push((tabstops.len() - 1, start, length));
            }
        } else {
            tabstops.push((start, length));
            last = Some(n);
        }
    }
    let (pos, len) = tabstops
        .first()
        .copied()
        .unwrap_or_else(|| (text[..offset + tail].chars().count(), 0));
    if tabstops.len() < 2 {
        tabstops.clear();
    }
    Some(Applied {
        selection: (pos, pos + len),
        tabstops,
        mirrors,
    })
}

pub(in crate::app) fn preview_snippet(source: &str) -> String {
    Snippet::parse(source).text
}

impl VSCodeClone {
    pub(in crate::app) fn insert_inline(
        &mut self,
        source: &str,
        span: Range<usize>,
        cursor: usize,
        snippet: bool,
    ) {
        let mut item = Item::new("", "inline");
        item.insert = Some(source.to_owned());
        item.snippet = snippet;
        self.apply_item(&item, span, cursor, true);
    }
    pub(super) fn accept_suggestion(&mut self, ctx: &egui::Context, invert_mode: bool) {
        let Some(session) = self.suggest.session.take() else {
            return;
        };
        let Some(item) = session.items.get(session.selected) else {
            return;
        };
        let replace =
            (self.str_setting("editor.suggest.insertMode", "insert") == "replace") ^ invert_mode;
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| session.applies_to(t))
        else {
            return;
        };
        if documents::fingerprint(tab.content.as_bytes()) != session.fingerprint {
            return;
        }
        let end = if replace
            || item.kind == "word"
                && item
                    .label
                    .ends_with(&tab.content[session.cursor..session.token.end])
        {
            session.token.end
        } else {
            session.cursor
        };
        let mut item = item.clone();
        if item.template {
            item.insert = Some(self.expand_template(
                item.insert.as_deref().unwrap_or(""),
                session.token.start,
                "",
            ));
        }
        self.apply_item(&item, session.token.start..end, session.cursor, replace);
        ctx.request_repaint();
    }

    pub(super) fn apply_item(
        &mut self,
        item: &Item,
        span: Range<usize>,
        cursor: usize,
        replace: bool,
    ) {
        let tab = &mut self.tabs[self.active_tab];
        tab.finish_edit();
        let Some(applied) = apply(&mut tab.content, item, span, cursor, replace) else {
            return;
        };
        self.snippet_tabstops = applied.tabstops;
        self.suggest.mirrors = applied.mirrors;
        self.snippet_tabstop_index = 0;
        self.suggest.snippet_owner = Some(tab.view_id);
        tab.selection_request = Some(applied.selection);
        (tab.cursor_line, tab.cursor_col) = line_col_at_char(&tab.content, applied.selection.1);
        tab.preview = false;
        tab.restore_position = false;
        tab.pairs = Default::default();
        tab.finish_edit();
        self.last_edit_at = Some(std::time::Instant::now());
        self.editor_focus_request = true;
        self.editor_cursor_restore = false;
        self.ghost_text = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn edit(line: usize, start: usize, end: usize, s: &str) -> Value {
        json!({"range":{"start":{"line":line,"character":start},"end":{"line":line,"character":end}},"newText":s})
    }
    #[test]
    fn placeholder_indices_are_sorted_and_escaped_dollars_are_literal() {
        let s = Snippet::parse("call(\\\u{24}{1}, \u{24}{2:β}, \u{24}{1|one,two|}, $1)$0");
        assert_eq!(s.text, "call(\u{24}{1}, β, one, one)");
        assert_eq!(s.stops.len(), 4);
        assert_eq!(&s.text[s.stops[0].1..s.stops[0].1 + s.stops[0].2], "one");
        assert_eq!(s.stops.last().unwrap().1, s.text.len());
        assert_eq!(
            Snippet::parse("€$12345678901234567890123456789").text,
            "€$12345678901234567890123456789"
        );
    }
    #[test]
    fn primary_snippet_and_imports_apply_in_original_utf16_coordinates() {
        let mut text = "😺fi result".to_owned();
        let mut item = Item::new("find", "method");
        item.snippet = true;
        item.edit = Some(edit(0, 2, 4, "find(\u{24}{1:é})$0"));
        item.additional = vec![edit(0, 0, 0, "use foo;\r\n"), edit(0, 5, 11, "ok")];
        let done = apply(&mut text, &item, 4..6, 6, false).unwrap();
        assert_eq!(text, "use foo;\n😺find(é) ok");
        assert_eq!(done.selection, (15, 16));
        assert_eq!(done.tabstops, [(15, 1), (17, 0)]);
    }
    #[test]
    fn invalid_edits_never_leave_partial_changes_or_split_a_surrogate() {
        for span in [(1, 2), (0, 3), (4, 7), (8, 8)] {
            let mut text = "😺abc".to_owned();
            let mut item = Item::new("cat", "word");
            item.additional = vec![edit(0, span.0, span.1, "z")];
            assert!(apply(&mut text, &item, 4..7, 7, false).is_none());
            assert_eq!(text, "😺abc");
        }
    }
    #[test]
    fn do_not_expand_dollar_signs_in_plain_text() {
        let mut text = "a".to_owned();
        let item = Item::new("$1 and $2", "word");
        apply(&mut text, &item, 0..1, 1, false).unwrap();
        assert_eq!(text, "$1 and $2");
    }
}
fn index(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// The first occurrence is the editable tab stop. Other occurrences mirror
/// its full contents, including deletions, pastes and multi-byte characters.
fn mirror(
    text: &mut String,
    old: &str,
    stops: &mut [(usize, usize)],
    links: &mut [(usize, usize, usize)],
    active: usize,
) -> Option<()> {
    let &(from, len) = stops.get(active)?;
    let start = index(old, from);
    let suffix = &old[index(old, from + len)..];
    let value = text
        .strip_prefix(&old[..start])?
        .strip_suffix(suffix)?
        .to_owned();
    let new_len = value.chars().count();
    let mut changes = vec![(from, len, new_len, None)];
    for (n, &(group, pos, chars)) in links.iter().enumerate() {
        if group == active {
            if pos < from + len || pos + chars > old.chars().count() {
                return None;
            }
            changes.push((pos, chars, new_len, Some(n)));
        }
    }
    if changes.len().saturating_mul(value.len()) > 4 * 1024 * 1024 {
        return None;
    }
    changes.sort_by_key(|change| change.0);
    if changes.windows(2).any(|p| p[0].0 + p[0].1 > p[1].0) {
        return None;
    }
    let mut shift = 0isize;
    for (base, removed, added, link) in changes {
        let begin = base.saturating_add_signed(shift);
        let end = begin + removed;
        let delta = added as isize - removed as isize;
        if link.is_some() {
            let range = index(text, begin)..index(text, end);
            text.replace_range(range, &value);
        }
        for (id, (start, len)) in stops.iter_mut().enumerate() {
            if id == active && link.is_none() {
                *len = added;
            } else if *start >= end && (*start != begin || id > active) {
                *start = start.saturating_add_signed(delta);
            } else if *start < begin && *start + *len >= end {
                *len = len.saturating_add_signed(delta);
            } else if *start >= begin && *start < end {
                *start = begin + added;
                *len = 0;
            }
        }
        for (i, (_, pos, len)) in links.iter_mut().enumerate() {
            if link == Some(i) {
                *len = added;
            } else if *pos >= end {
                *pos = pos.saturating_add_signed(delta);
            }
        }
        shift += delta;
    }
    Some(())
}

impl State {
    pub(in crate::app) fn edit_placeholders(
        &mut self,
        tab: &mut EditorTab,
        before: &str,
        stops: &mut Vec<(usize, usize)>,
        active: usize,
    ) {
        if !stops.is_empty()
            && self.snippet_owner == Some(tab.view_id)
            && mirror(&mut tab.content, before, stops, &mut self.mirrors, active).is_none()
        {
            stops.clear();
            self.mirrors.clear();
        }
    }
}

#[test]
fn repeated_placeholders_rebase_all_later_tab_stops() {
    let mut text = "".to_owned();
    let mut item = Item::new("\u{24}{1:a} $1 + $1 = \u{24}{2:b} $2$0", "snippet");
    item.snippet = true;
    let mut state = apply(&mut text, &item, 0..0, 0, false).unwrap();
    assert_eq!(text, "a a + a = b b");
    for (active, value, expected) in [
        (0, "😺xx", "😺xx 😺xx + 😺xx = b b"),
        (1, "résumé", "😺xx 😺xx + 😺xx = résumé résumé"),
        (0, "", "  +  = résumé résumé"),
    ] {
        let (from, len) = state.tabstops[active];
        let old = text.clone();
        text.replace_range(index(&old, from)..index(&old, from + len), value);
        mirror(
            &mut text,
            &old,
            &mut state.tabstops,
            &mut state.mirrors,
            active,
        )
        .unwrap();
        assert_eq!(text, expected);
        assert_eq!(state.tabstops.last(), Some(&(text.chars().count(), 0)));
    }
}
