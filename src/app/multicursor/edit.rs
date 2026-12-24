use super::*;
use typing::{Action, Edit, Rules};

pub(super) enum Input {
    Type(String),
    Paste(String),
    Cut,
    Enter,
    Delete { forward: bool, word: bool },
    Tab,
}

pub(super) fn clipboard(doc: &Index<'_>, spans: &[Span], empty_line: bool) -> Option<String> {
    let whole_lines = empty_line && spans.iter().all(|(a, b)| a == b);
    let mut ranges = spans.iter().copied().map(ordered).collect::<Vec<_>>();
    ranges.sort_unstable();
    if whole_lines {
        let mut lines = ranges
            .into_iter()
            .map(|p| doc.line(p.0))
            .collect::<Vec<_>>();
        lines.dedup();
        return Some(
            lines
                .into_iter()
                .map(|l| doc.row(l))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n",
        );
    }
    if ranges.iter().all(|(a, b)| a == b) {
        return None;
    }
    Some(
        ranges
            .into_iter()
            .map(|range| doc.slice(range))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn paste_line(doc: &Index<'_>, at: usize, text: &str) -> Edit {
    let start = doc.start(doc.line(at));
    let mut insertion = Edit::plain(doc.bytes((start, start)), text.to_owned());
    let next = text.chars().count() + at - start;
    insertion.selection = (next, next);
    insertion
}

fn cut_line(doc: &Index<'_>, at: usize) -> Edit {
    let line = doc.line(at);
    let range = if line < doc.last() {
        (doc.start(line), doc.start(line + 1))
    } else {
        (doc.start(line).saturating_sub(1), doc.len)
    };
    Edit::plain(doc.bytes(range), String::new())
}

fn distribute<'a>(text: &'a str, spans: &[Span]) -> Option<Vec<&'a str>> {
    let lines = if text.ends_with('\n') && text.matches('\n').count() == spans.len() {
        text.split_inclusive('\n').collect::<Vec<_>>()
    } else {
        text.split('\n').collect::<Vec<_>>()
    };
    if spans.len() != lines.len() {
        return None;
    }
    let mut indices = (0..spans.len()).collect::<Vec<_>>();
    indices.sort_unstable_by_key(|i| ordered(spans[*i]).0);
    let mut pieces = vec![""; spans.len()];
    for (i, line) in indices.into_iter().zip(lines) {
        pieces[i] = line;
    }
    Some(pieces)
}

impl VSCodeClone {
    pub(super) fn edit_selections(&mut self, input: Input) {
        let (tab_width, spaces) = self.indentation();
        let sep = self.str_setting("editor.wordSeparators", SEPARATORS);
        let empty_line = self.custom_setting("editor.emptySelectionClipboard", true);
        let spread = self.str_setting("editor.multiCursorPaste", "spread") != "full";
        let Some(tab) = self.tabs.get(self.active_tab).filter(|t| t.text_editable()) else {
            return;
        };
        let rules = Rules::for_document(self, tab);
        let spans = tab.selections(self.editor_selection_start, self.editor_selection_end);
        let tab = &mut self.tabs[self.active_tab];
        let doc = Index::new(&tab.content);
        let whole_lines =
            matches!(input, Input::Cut) && empty_line && spans.iter().all(|(a, b)| a == b);
        let pieces = match &input {
            Input::Paste(text) if spread => distribute(text, &spans),
            _ => None,
        };
        if let Input::Paste(text) = &input
            && pieces.is_none()
            && text.len().saturating_mul(spans.len()) > 128 * 1024 * 1024
        {
            self.notify("This paste would add more than 128 MB. Reduce the number of cursors.");
            return;
        }
        tab.pairs.validate(&tab.content);
        let mut edits = Vec::with_capacity(spans.len());
        for (i, &selection) in spans.iter().enumerate() {
            let (a, b) = ordered(selection);
            let bytes = doc.bytes(selection);
            let plan =
                |action| rules.plan(doc.text, bytes.clone(), action, &tab.pairs, &tab.syntax);
            let edit = match &input {
                Input::Type(text) => {
                    let smart = text.len() == 1 && "()[]{}'\"\u{60}*".contains(text.as_str());
                    if smart {
                        plan(Action::Input(text.as_bytes()[0] as char))
                    } else {
                        None
                    }
                    .unwrap_or_else(|| Edit::plain(bytes, text.clone()))
                }
                Input::Paste(text)
                    if spans.len() == 1
                        && a == b
                        && self.line_clipboard.as_ref() == Some(text)
                        && empty_line =>
                {
                    paste_line(&doc, a, text)
                }
                Input::Paste(text) => {
                    let insert = pieces.as_ref().map_or(text.as_str(), |parts| parts[i]);
                    Edit::plain(bytes, insert.into())
                }
                Input::Cut if whole_lines => cut_line(&doc, a),
                Input::Cut => Edit::plain(bytes, String::new()),
                Input::Enter => {
                    plan(Action::Enter).unwrap_or_else(|| Edit::plain(bytes, "\n".into()))
                }
                Input::Delete { forward, word } => {
                    let smart = if !forward && !word && a == b {
                        plan(Action::Backspace)
                    } else {
                        None
                    };
                    smart.unwrap_or_else(|| {
                        let span = if a != b {
                            (a, b)
                        } else if *word {
                            (a, doc.word_edge(a, *forward, &sep))
                        } else {
                            (a, doc.step(a, *forward))
                        };
                        Edit::plain(doc.bytes(span), String::new())
                    })
                }
                Input::Tab => {
                    let col = doc.visual_column(a, tab_width);
                    Edit::plain(bytes, indentation::tab_string(tab_width, spaces, col))
                }
            };
            edits.push(edit);
        }
        let next = typing::apply_many(&mut tab.content, edits, &mut tab.pairs);
        tab.multi.clear();
        tab.set_spans(next, false);
        tab.preview = false;
        if let Some(path) = tab.path.as_ref() {
            self.last_edit_location = Some((path.clone(), tab.cursor_line, tab.cursor_col));
        }
        self.last_edit_at = Some(std::time::Instant::now());
        self.lsp_hover_text = None;
        self.lsp_signature_text = None;
        self.ghost_text = None;
        self.snippet_tabstops.clear();
        self.suggest.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_spreads_in_document_order_only_when_counts_match() {
        let cursors = [(8, 8), (2, 2), (5, 5)];
        assert_eq!(distribute("1\n2\n3", &cursors), Some(vec!["3", "1", "2"]));
        assert_eq!(distribute("1\n2", &cursors), None);
    }
    #[test]
    fn empty_selection_cut_and_paste_preserve_line_endings_and_scalar_column() {
        let mut text = "λx\n🙂文".to_owned();
        let mut pairs = typing::Pairs::default();
        let doc = Index::new(&text);
        assert!(clipboard(&doc, &[(5, 5)], false).is_none());
        let copied = clipboard(&doc, &[(5, 5)], true).unwrap();
        let cut = cut_line(&doc, 5);
        assert_eq!(
            typing::apply_many(&mut text, vec![cut], &mut pairs),
            [(2, 2)]
        );
        assert_eq!(text, "λx");
        let paste = paste_line(&Index::new(&text), 1, &copied);
        assert_eq!(
            typing::apply_many(&mut text, vec![paste], &mut pairs),
            [(4, 4)]
        );
        assert_eq!(text, "🙂文\nλx");
    }
    #[test]
    fn line_copy_deduplicates_same_line_carets() {
        let doc = Index::new("one\ntwo\nthree");
        assert_eq!(
            clipboard(&doc, &[(3, 3), (0, 0), (11, 11)], true).unwrap(),
            "one\nthree\n"
        );
        assert_eq!(clipboard(&doc, &[(7, 4), (1, 3)], true).unwrap(), "ne\ntwo");
    }
}
