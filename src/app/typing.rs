//! Apply editor typing rules before egui sees a key. The same action must
//! never be handled a second time after the text widget has edited its buffer.
use super::*;
use std::ops::Range;

#[derive(Clone, Debug)]
struct Pair {
    left: usize,
    right: usize,
    opener: char,
    closer: String,
}

/// VS Code distinguishes a generated closing character from one that was
/// already in the document. Track byte offsets across ordinary edits.
#[derive(Clone, Default)]
pub(super) struct Pairs(Vec<Pair>);

impl Pairs {
    fn splice(&mut self, removed: Range<usize>, added: usize) {
        let move_byte = |index: &mut usize| {
            if *index < removed.start {
                return true;
            }
            if *index < removed.end {
                return false;
            }
            *index = *index - removed.len() + added;
            true
        };
        self.0
            .retain_mut(|mark| move_byte(&mut mark.left) && move_byte(&mut mark.right));
    }
    pub fn changed(&mut self, old: &str, new: &str) {
        if self.0.is_empty() || old == new {
            return;
        }
        let left = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let tail = old
            .bytes()
            .rev()
            .zip(new.bytes().rev())
            .take(old.len().min(new.len()) - left)
            .take_while(|(a, b)| a == b)
            .count();
        self.splice(left..old.len() - tail, new.len() - left - tail);
        self.validate(new);
    }
    pub(super) fn validate(&mut self, text: &str) {
        self.0.retain(|m| {
            text.get(m.left..).is_some_and(|s| s.starts_with(m.opener))
                && text
                    .get(m.right..)
                    .is_some_and(|s| s.starts_with(&m.closer))
        });
    }
    fn insert(&mut self, mark: Pair) {
        if self.0.len() >= 128 {
            self.0.remove(0);
        }
        self.0.push(mark);
    }
    fn skip(&mut self, at: usize) {
        self.0.retain_mut(|mark| {
            if mark.right != at {
                return true;
            }
            if let Some(first) = mark.closer.chars().next() {
                mark.closer.drain(..first.len_utf8());
                mark.right += first.len_utf8();
            }
            !mark.closer.is_empty()
        });
    }
    fn closing(&self, at: usize) -> bool {
        self.0.iter().any(|mark| mark.right == at)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Policy {
    Never,
    Always,
    Auto,
    Whitespace,
}
fn policy(value: Option<&str>, enabled: bool) -> Policy {
    match value {
        Some("never" | "false" | "none") => Policy::Never,
        Some("always") => Policy::Always,
        Some("beforeWhitespace") => Policy::Whitespace,
        _ if !enabled => Policy::Never,
        _ => Policy::Auto,
    }
}

pub(super) struct Rules {
    config: Option<std::sync::Arc<crate::textmate::Configuration>>,
    ext: String,
    tab: usize,
    spaces: bool,
    use_stops: bool,
    brackets: Policy,
    quotes: Policy,
    comments: Policy,
    overtype: Policy,
    delete: Policy,
    surround: String,
    indent: String,
    colorize: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Input(char),
    Enter,
    Backspace,
}
#[derive(Debug)]
pub(super) struct Edit {
    bytes: Range<usize>,
    replacement: String,
    // Character selection relative to the start of the change.
    pub(super) selection: (usize, usize),
    pair: Option<Pair>,
}

impl Edit {
    pub(super) fn changes_text(&self) -> bool {
        !self.bytes.is_empty() || !self.replacement.is_empty()
    }

    pub(super) fn plain(bytes: Range<usize>, replacement: String) -> Self {
        let col = replacement.chars().count();
        Self {
            bytes,
            replacement,
            selection: (col, col),
            pair: None,
        }
    }
}

fn closer(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '\'' | '"' | '\u{60}' => Some(c),
        _ => None,
    }
}

impl Rules {
    pub(super) fn for_document(app: &VSCodeClone, tab: &EditorTab) -> Self {
        let mode = |id: &str| {
            policy(
                app.language_setting(id)
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| app.string_settings.get(id).map(String::as_str)),
                app.custom_setting(id, true),
            )
        };
        let (width, spaces) = app.indentation();
        let ext = VSCodeClone::syntax_extension_for(tab);
        Self {
            config: crate::textmate::language_config(&ext),
            ext,
            tab: width.max(1),
            spaces,
            use_stops: app.custom_setting("editor.useTabStops", true),
            brackets: mode("editor.autoClosingBrackets"),
            quotes: mode("editor.autoClosingQuotes"),
            comments: mode("editor.autoClosingComments"),
            delete: mode("editor.autoClosingDelete"),
            overtype: mode("editor.autoClosingOvertype"),
            surround: app.str_setting("editor.autoSurround", "languageDefined"),
            indent: app.str_setting("editor.autoIndent", "full"),
            colorize: app.custom_setting("editor.bracketPairColorization.enabled", true),
        }
    }

    pub(super) fn for_cell(
        app: &VSCodeClone,
        tab: &EditorTab,
        ext: &str,
        width: usize,
        spaces: bool,
    ) -> Self {
        Self {
            ext: ext.into(),
            config: crate::textmate::language_config(ext),
            tab: width.max(1),
            spaces,
            ..Self::for_document(app, tab)
        }
    }

    fn indentation(&self, prefix: &str) -> String {
        let n = indentation::column(prefix, usize::MAX, self.tab);
        let target = n.saturating_sub(1) / self.tab * self.tab;
        if self.spaces {
            " ".repeat(target)
        } else {
            "\t".repeat(target / self.tab)
        }
    }

    fn newline(&self, source: &str, span: Range<usize>, cache: &syntax::Cache) -> Option<Edit> {
        if self.indent == "none" {
            return None;
        }
        let before = source[..span.start].rsplit('\n').next().unwrap_or_default();
        let base = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
        let after = source[span.end..].split('\n').next().unwrap_or_default();
        let config = self.config.as_deref();
        let prev_line = source[..span.start - before.len()]
            .strip_suffix('\n')
            .and_then(|s| s.rsplit('\n').next())
            .unwrap_or_default();
        if let Some(action) = config
            .filter(|_| matches!(self.indent.as_str(), "full" | "advanced"))
            .and_then(|c| c.enter(before, after, prev_line))
        {
            use crate::textmate::Indent;
            let prefix = &base[..base.len().saturating_sub(action.remove)];
            let mut insert = String::from("\n");
            insert.push_str(if action.indent == Indent::Outdent {
                ""
            } else {
                prefix
            });
            match action.indent {
                Indent::IndentOutdent if !action.append.is_empty() => {}
                Indent::Indent | Indent::IndentOutdent => {
                    insert.push_str(&indentation::tab_string(self.tab, self.spaces, 0))
                }
                Indent::Outdent => insert.push_str(&self.indentation(prefix)),
                Indent::None => {}
            }
            insert.push_str(&action.append);
            let caret = insert.chars().count();
            let mut span = span;
            if action.indent == Indent::IndentOutdent {
                span.end += after.len() - after.trim_start().len();
                insert.push('\n');
                insert.push_str(prefix);
            }
            let mut edit = Edit::plain(span, insert);
            edit.selection = (caret, caret);
            return Some(edit);
        }
        let mut insert = String::from("\n");
        insert.push_str(base);
        let prev = before.trim_end().chars().next_back();
        let pairs = config.and_then(|c| c.brackets.as_deref());
        let custom =
            pairs.and_then(|list| list.iter().find(|p| before.trim_end().ends_with(&p.open)));
        let opener = prev
            .and_then(closer)
            .filter(|c| pairs.is_none() && matches!(c, ')' | '}' | ']'));
        let code = (custom.is_some() || opener.is_some() || prev == Some(':'))
            && !cache.get(source, &self.ext, self.colorize).in_literal(
                span.start
                    .saturating_sub(before.len() - before.trim_end().len() + 1),
            );
        let colon = prev == Some(':') && matches!(self.ext.as_str(), "py" | "pyi" | "yaml" | "yml");
        let language_indent = config.filter(|_| self.indent == "full");
        let increase = language_indent.is_some_and(|c| {
            !c.unindented.as_ref().is_some_and(|r| r.is_match(before))
                && (c.increase.as_ref().is_some_and(|r| r.is_match(before))
                    || c.next.as_ref().is_some_and(|r| r.is_match(before)))
        });
        let indent = self.indent != "keep"
            && ((code && (opener.is_some() || custom.is_some() || colon)) || increase);
        if !indent
            && language_indent
                .is_some_and(|c| c.next.as_ref().is_some_and(|r| r.is_match(prev_line)))
        {
            insert = format!("\n{}", self.indentation(base));
        }
        if indent {
            insert.push_str(&indentation::tab_string(self.tab, self.spaces, 0));
        }
        let caret = insert.chars().count();
        let mut span = span;
        if indent
            && (opener.is_some_and(|ch| after.trim_start().starts_with(ch))
                || custom.is_some_and(|pair| after.trim_start().starts_with(&pair.close)))
        {
            span.end += after.len() - after.trim_start().len();
            insert.push('\n');
            insert.push_str(base);
        }
        let mut edit = Edit::plain(span, insert);
        edit.selection = (caret, caret);
        Some(edit)
    }

    fn backspace(&self, source: &str, at: usize, marks: &Pairs) -> Option<Edit> {
        if at == 0 {
            return None;
        }
        let before = source[..at].chars().next_back()?;
        if self.delete != Policy::Never {
            let prev = at - before.len_utf8();
            if let Some(mark) = marks
                .0
                .iter()
                .find(|p| p.right == at && p.left == prev && source[at..].starts_with(&p.closer))
            {
                return Some(Edit::plain(prev..at + mark.closer.len(), String::new()));
            }
            if self.delete == Policy::Always {
                let close_len = if let Some(pairs) =
                    self.config.as_deref().and_then(|c| c.automatic())
                {
                    pairs
                        .iter()
                        .find(|p| {
                            source[..at].ends_with(&p.open) && source[at..].starts_with(&p.close)
                        })
                        .map(|p| p.close.len())
                } else {
                    closer(before)
                        .filter(|&ch| source[at..].starts_with(ch))
                        .map(char::len_utf8)
                };
                if let Some(len) = close_len {
                    return Some(Edit::plain(prev..at + len, String::new()));
                }
            }
        }
        let prefix = source[..at].rsplit('\n').next().unwrap_or_default();
        if self.use_stops && before == ' ' && prefix.trim_matches([' ', '\t']).is_empty() {
            let width = indentation::column(prefix, usize::MAX, self.tab);
            let spaces = (width.saturating_sub(1) % self.tab + 1)
                .min(prefix.bytes().rev().take_while(|ch| *ch == b' ').count());
            if spaces > 1 {
                return Some(Edit::plain(at - spaces..at, String::new()));
            }
        }
        None
    }
    fn character(
        &self,
        source: &str,
        span: Range<usize>,
        ch: char,
        marks: &Pairs,
        cache: &syntax::Cache,
    ) -> Option<Edit> {
        let ext = self.ext.as_str();
        let at = span.start;
        let left = &source[..at];
        let next = source[span.end..].chars().next();
        let quote = matches!(ch, '\'' | '"' | '\u{60}');
        if span.is_empty()
            && next == Some(ch)
            && (quote
                || matches!(ch, ')' | ']' | '}')
                || marks.closing(at)
                || self
                    .config
                    .as_deref()
                    .and_then(|c| c.automatic())
                    .is_some_and(|ps| ps.iter().any(|p| p.close.starts_with(ch))))
            && self.overtype != Policy::Never
            && (self.overtype == Policy::Always || marks.closing(at))
        {
            let mut edit = Edit::plain(span, String::new());
            edit.selection = (1, 1);
            return Some(edit);
        }
        let config = self.config.as_deref();
        if span.is_empty()
            && self.indent == "full"
            && let Some(re) = config.and_then(|c| c.decrease.as_ref())
        {
            let before = left.rsplit('\n').next().unwrap_or_default();
            let trim = before.trim_start_matches([' ', '\t']);
            let indent = &before[..before.len() - trim.len()];
            if !indent.is_empty() && !re.is_match(before) && re.is_match(&format!("{before}{ch}")) {
                return Some(Edit::plain(
                    at - before.len()..at,
                    format!("{}{trim}{ch}", self.indentation(indent)),
                ));
            }
        }
        if span.is_empty()
            && matches!(ch, ')' | ']' | '}')
            && !matches!(self.indent.as_str(), "none" | "keep")
        {
            let prefix = left.rsplit('\n').next().unwrap_or("");
            if !prefix.is_empty() && prefix.trim_matches([' ', '\t']).is_empty() {
                let previous = left[..at - prefix.len()]
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or_default();
                if previous.trim_end().chars().next_back().and_then(closer) == Some(ch)
                    || previous.starts_with(prefix)
                {
                    return Some(Edit::plain(
                        at - prefix.len()..at,
                        format!("{}{ch}", self.indentation(prefix)),
                    ));
                }
            }
        }
        if config.and_then(|c| c.automatic()).is_none()
            && ch == '*'
            && self.comments != Policy::Never
            && left.ends_with("/*")
            && !source[at..].trim_start().starts_with("*/")
            && matches!(
                ext,
                "js" | "ts" | "jsx" | "tsx" | "java" | "php" | "css" | "c" | "cpp" | "h" | "cs"
            )
            && span.is_empty()
        {
            let mut edit = Edit::plain(span, "* */".into());
            edit.selection = (2, 2);
            return Some(edit);
        }
        let declared = config.and_then(|cfg| {
            if span.is_empty() {
                cfg.automatic()
            } else {
                cfg.surrounding()
            }
        });
        let custom = declared.and_then(|pairs| pairs.iter().find(|p| p.before(ch, left)));
        let close = if let Some(pair) = custom {
            if span.is_empty() && (!pair.in_comment || !pair.in_string) && at > 0 {
                let doc = cache.get(source, ext, self.colorize);
                let comment = doc.in_comment(at - 1) && (at == source.len() || doc.in_comment(at));
                let string = !comment
                    && doc.in_literal(at - 1)
                    && (at == source.len() || doc.in_literal(at));
                if (comment && !pair.in_comment) || (string && !pair.in_string) {
                    return None;
                }
            }
            pair.close.clone()
        } else if declared.is_some() {
            return None;
        } else {
            closer(ch)?.to_string()
        };
        let mode = if quote { self.quotes } else { self.brackets };
        let supported = custom.is_some()
            || match ch {
                '\u{60}' => matches!(
                    ext,
                    "js" | "jsx"
                        | "ts"
                        | "tsx"
                        | "mjs"
                        | "cjs"
                        | "go"
                        | "sh"
                        | "bash"
                        | "md"
                        | "markdown"
                        | "sql"
                ),
                '\'' => !matches!(
                    ext,
                    "rs" | "rust" | "json" | "jsonc" | "txt" | "" | "md" | "markdown"
                ),
                '"' => !matches!(ext, "txt" | "" | "md" | "markdown"),
                _ => true,
            };
        if !span.is_empty() {
            if self.surround == "never"
                || (self.surround == "quotes" && !quote)
                || (self.surround == "brackets" && quote)
                || (!supported && self.surround == "languageDefined")
            {
                return None;
            }
            let value = &source[span.clone()];
            if value.trim().is_empty() {
                return None;
            }
            let mut edit = Edit::plain(span, format!("{ch}{value}{close}"));
            edit.selection = (1, 1 + value.chars().count());
            return Some(edit);
        }
        if mode == Policy::Never || (!supported && mode != Policy::Always) {
            return None;
        }
        if mode != Policy::Always {
            let whitespace = next.is_none_or(char::is_whitespace);
            if !whitespace
                && (mode == Policy::Whitespace
                    || !next.is_some_and(|c| {
                        if let Some(before) = config.and_then(|c| c.before.as_ref()) {
                            return before.contains(c);
                        }
                        matches!(
                            c,
                            ')' | ']' | '}' | ';' | ',' | ':' | '>' | '"' | '\'' | '\u{60}'
                        )
                    }))
            {
                return None;
            }
            if quote && custom.is_none() {
                if left.bytes().rev().take_while(|b| *b == b'\\').count() % 2 != 0 {
                    return None;
                }
                if ch == '\'' && left.ends_with(char::is_alphanumeric) {
                    return None;
                }
                if !left.is_empty() && at < source.len() {
                    let doc = cache.get(source, ext, self.colorize);
                    if doc.in_literal(at - 1) && doc.in_literal(at) && !doc.in_comment(at) {
                        return None;
                    }
                }
            }
        }
        let mut edit = Edit::plain(span, format!("{ch}{close}"));
        edit.selection = (1, 1);
        edit.pair = Some(Pair {
            left: at,
            right: at + ch.len_utf8(),
            opener: ch,
            closer: close,
        });
        Some(edit)
    }

    pub(super) fn plan(
        &self,
        text: &str,
        range: Range<usize>,
        action: Action,
        marks: &Pairs,
        cache: &syntax::Cache,
    ) -> Option<Edit> {
        match action {
            Action::Enter => self.newline(text, range, cache),
            Action::Backspace if range.is_empty() => self.backspace(text, range.start, marks),
            Action::Backspace => None,
            Action::Input(ch) => self.character(text, range, ch, marks, cache),
        }
    }
}

/// Compose simultaneous replacements in one pass over the source. Every
/// edit was planned against the same immutable input. Return the resulting
/// selections in creation order, independent of the order in the file.
pub(super) fn apply_many(
    source: &mut String,
    mut edits: Vec<Edit>,
    marks: &mut Pairs,
) -> Vec<(usize, usize)> {
    let mut indexed = edits.drain(..).enumerate().collect::<Vec<_>>();
    indexed.sort_by_key(|(_, e)| (e.bytes.start, e.bytes.end));
    let mut selected = vec![None; indexed.len()];
    let mut new = String::with_capacity(source.len());
    let mut at = 0;
    let mut scalar = 0;
    for (i, edit) in indexed {
        let span = edit.bytes;
        if span.start < at {
            // Two word deletes may remove overlapping text. Delete their
            // union only once and coalesce the affected carets.
            if edit.replacement.is_empty() {
                at = at.max(span.end);
            }
            continue;
        }
        let chunk = &source[at..span.start];
        scalar += chunk.chars().count();
        new.push_str(chunk);
        selected[i] = Some((scalar + edit.selection.0, scalar + edit.selection.1));
        let start = new.len();
        if span.is_empty() && edit.replacement.is_empty() {
            marks.skip(start);
        } else {
            marks.splice(start..start + span.len(), edit.replacement.len());
            if let Some(mut pair) = edit.pair {
                pair.left = start + (pair.left - span.start);
                pair.right = start + (pair.right - span.start);
                marks.insert(pair);
            }
            scalar += edit.replacement.chars().count();
            new.push_str(&edit.replacement);
        }
        at = span.end;
    }
    new.push_str(&source[at..]);
    *source = new;
    selected.into_iter().flatten().collect()
}

pub(super) fn apply(source: &mut String, edit: Edit, marks: &mut Pairs) -> (usize, usize) {
    let index = source[..edit.bytes.start].chars().count();
    if edit.bytes.is_empty() && edit.replacement.is_empty() {
        marks.skip(edit.bytes.start);
    } else {
        marks.splice(edit.bytes.clone(), edit.replacement.len());
        source.replace_range(edit.bytes, &edit.replacement);
        if let Some(mark) = edit.pair {
            marks.insert(mark);
        }
    }
    (index + edit.selection.0, index + edit.selection.1)
}

impl VSCodeClone {
    pub(super) fn smart_typing(&mut self, ctx: &egui::Context) {
        if !self.editor_focused
            || self.command_palette
            || self.terminal_focused
            || self.inline_chat_open
        {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let action = events.iter().enumerate().find_map(|(index, event)| {
            let action = match event {
                egui::Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none() => Action::Backspace,
                egui::Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none() && !self.suggest.visible() => Action::Enter,
                egui::Event::Text(t) if t.chars().count() == 1 => Action::Input(t.chars().next()?),
                _ => return None,
            };
            Some((index, action))
        });
        let Some((index, action)) = action else {
            return;
        };
        // If a frame contains multiple typed characters, keep the original
        // event order. A bulk paste belongs to the normal text buffer.
        if events
            .iter()
            .enumerate()
            .any(|(i, e)| i != index && matches!(e, egui::Event::Text(_) | egui::Event::Paste(_)))
        {
            return;
        }
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.text_editable() && !t.multi.active())
        else {
            return;
        };
        if let Action::Input(ch) = action
            && !"()[]{}'\"\u{60}*".contains(ch)
            && crate::textmate::language_config(&Self::syntax_extension_for(tab)).is_none()
        {
            return;
        }
        let rules = Rules::for_document(self, tab);
        let tab = &mut self.tabs[self.active_tab];
        let range = if self.editor_selection_len > 0 {
            let byte = |index| {
                tab.content
                    .char_indices()
                    .nth(index)
                    .map_or(tab.content.len(), |(byte, _)| byte)
            };
            byte(self.editor_selection_start)..byte(self.editor_selection_end)
        } else {
            let at = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
            at..at
        };
        tab.pairs.validate(&tab.content);
        let Some(edit) = rules.plan(&tab.content, range, action, &tab.pairs, &tab.syntax) else {
            return;
        };
        let changed = !edit.bytes.is_empty() || !edit.replacement.is_empty();
        let before = (!self.snippet_tabstops.is_empty()).then(|| tab.content.clone());
        let selected = apply(&mut tab.content, edit, &mut tab.pairs);
        if let Some(before) = before {
            self.suggest.edit_placeholders(
                tab,
                &before,
                &mut self.snippet_tabstops,
                self.snippet_tabstop_index,
            );
        }
        tab.selection_request = Some(selected);
        (tab.cursor_line, tab.cursor_col) = line_col_at_char(&tab.content, selected.1);
        if changed {
            tab.preview = false;
            self.last_edit_at = Some(std::time::Instant::now());
            self.ghost_text = None;
        }
        ctx.input_mut(|i| {
            i.events.remove(index);
        });
        ctx.request_repaint();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn rules(ext: &str) -> Rules {
        Rules {
            ext: ext.into(),
            config: None,
            tab: 4,
            spaces: true,
            use_stops: true,
            brackets: Policy::Auto,
            quotes: Policy::Auto,
            comments: Policy::Auto,
            delete: Policy::Auto,
            overtype: Policy::Auto,
            surround: "languageDefined".into(),
            indent: "full".into(),
            colorize: true,
        }
    }
    fn plan(rules: &Rules, text: &str, span: Range<usize>, action: Action) -> Option<Edit> {
        rules.plan(
            text,
            span,
            action,
            &Pairs::default(),
            &syntax::Cache::default(),
        )
    }

    #[test]
    fn contributed_pairs_track_multibyte_and_multicharacter_delimiters() {
        let mut r = rules("sample");
        let mut config = crate::textmate::Configuration::default();
        config
            .merge(
                r#"{
            "autoClosingPairs":[["«","»"],["/*","*/"],["<",">"]],
            "surroundingPairs":[["|","|"]],"autoCloseBefore":"@"
        }"#,
            )
            .unwrap();
        r.config = Some(config.into());
        let mut marks = Pairs::default();
        let mut text = String::from("é");
        let left = text.len();
        let insert = plan(&r, &text, left..left, Action::Input('«')).unwrap();
        assert_eq!(apply(&mut text, insert, &mut marks), (2, 2));
        assert_eq!(text, "é«»");
        marks.validate(&text);
        let del = r.backspace(&text, 4, &marks).unwrap();
        assert_eq!(apply(&mut text, del, &mut marks), (1, 1));
        assert_eq!(text, "é");
        let mut text = String::from("/");
        let insert = plan(&r, &text, 1..1, Action::Input('*')).unwrap();
        apply(&mut text, insert, &mut marks);
        assert_eq!(text, "/**/");
        for (i, ch) in [(2, '*'), (3, '/')] {
            let edit = r
                .character(&text, i..i, ch, &marks, &syntax::Cache::default())
                .unwrap();
            apply(&mut text, edit, &mut marks);
            assert_eq!(text, "/**/");
        }
        assert!(marks.0.is_empty());
        assert_eq!(
            plan(&r, "abc", 0..3, Action::Input('|'))
                .unwrap()
                .replacement,
            "|abc|"
        );
        assert!(plan(&r, "abc", 0..3, Action::Input('<')).is_none());
        assert!(plan(&r, "@", 0..0, Action::Input('<')).is_some());
        assert!(plan(&r, ";", 0..0, Action::Input('<')).is_none());
    }
    #[test]
    fn declarative_enter_and_indent_rules_take_effect() {
        let mut r = rules("demo");
        let mut c = crate::textmate::Configuration::default();
        c.merge(r#"{
            "indentationRules":{"increaseIndentPattern":"then$","decreaseIndentPattern":"^\\s*end$"},
            "onEnterRules":[
                {"beforeText":"^\\s*%%","action":{"indent":"none","appendText":"%% "}},
                {"beforeText":"^\\s*\\(\\*$","action":{"indent":"indentOutdent","appendText":"* "}}
            ]
        }"#).unwrap();
        r.config = Some(c.into());
        let enter = |s: &str| {
            plan(&r, s, s.len()..s.len(), Action::Enter)
                .unwrap()
                .replacement
        };
        assert_eq!(enter("  %% hello"), "\n  %% ");
        assert_eq!(enter("(*"), "\n* \n");
        assert_eq!(enter("if condition then"), "\n    ");
        let mut source = "    en".to_owned();
        let decrease = plan(&r, &source, 6..6, Action::Input('d')).unwrap();
        apply(&mut source, decrease, &mut Pairs::default());
        assert_eq!(source, "end");
    }
    #[test]
    fn generated_closers_follow_edits_without_swallowing_existing_characters() {
        let r = rules("rs");
        let mut marks = Pairs::default();
        let mut text = String::from("f");
        let edit = plan(&r, &text, 1..1, Action::Input('(')).unwrap();
        assert_eq!(apply(&mut text, edit, &mut marks), (2, 2));
        assert_eq!(text, "f()");
        assert!(plan(&r, &text, 2..2, Action::Backspace).is_none());
        assert!(plan(&r, &text, 2..2, Action::Input(')')).is_none());
        assert!(r.backspace(&text, 2, &marks).is_some());
        let changed = "🍎f(π)";
        marks.changed(&text, "🍎f()");
        marks.changed("🍎f()", changed);
        text = changed.into();
        let end = text.len() - 1;
        let edit = r
            .character(&text, end..end, ')', &marks, &syntax::Cache::default())
            .unwrap();
        assert_eq!(apply(&mut text, edit, &mut marks), (5, 5));
        assert_eq!(text, changed);
        assert!(marks.0.is_empty());
    }

    #[test]
    fn selected_text_is_preserved_and_remains_selected() {
        let mut text = String::from("aδ文b");
        let edit = plan(&rules("js"), &text, 1..6, Action::Input('[')).unwrap();
        assert_eq!(apply(&mut text, edit, &mut Pairs::default()), (2, 4));
        assert_eq!(text, "a[δ文]b");
    }
    #[test]
    fn mode_language_and_lookahead_control_pairing() {
        let mut r = rules("rs");
        assert!(plan(&r, "id", 0..0, Action::Input('(')).is_none());
        assert!(plan(&r, "", 0..0, Action::Input('\'')).is_none());
        r.brackets = Policy::Never;
        assert!(plan(&r, "", 0..0, Action::Input('[')).is_none());
        r.brackets = Policy::Always;
        assert!(plan(&r, "id", 0..0, Action::Input('(')).is_some());
        assert!(plan(&rules("txt"), "", 0..0, Action::Input('"')).is_none());
        assert_eq!(
            plan(&rules("ts"), "", 0..0, Action::Input('\u{60}'))
                .unwrap()
                .replacement,
            "\u{60}\u{60}"
        );
        assert_eq!(
            plan(&rules("py"), "if a:", 5..5, Action::Enter)
                .unwrap()
                .replacement,
            "\n    "
        );
    }
    #[test]
    fn indent_between_braces_and_backspace_to_tab_stop() {
        let edit = plan(&rules("rs"), "    { }", 5..5, Action::Enter).unwrap();
        assert_eq!(edit.bytes, 5..6);
        assert_eq!(edit.replacement, "\n        \n    ");
        assert_eq!(edit.selection, (9, 9));
        let delete = plan(&rules("rs"), "      xx", 6..6, Action::Backspace).unwrap();
        assert_eq!(delete.bytes, 4..6);
        assert_eq!(
            plan(&rules("rs"), "// {", 4..4, Action::Enter)
                .unwrap()
                .replacement,
            "\n"
        );
    }
}
