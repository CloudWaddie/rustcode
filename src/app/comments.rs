//! Line commands work on every selected row. The last row is excluded when
//! the selection ends at column one. Store edits in character coordinates so
//! the post-command selection is correct even for non-ASCII source text.
use super::*;

use crate::textmate::Configuration;
pub(super) fn block_markers<'a>(
    ext: &str,
    config: Option<&'a Configuration>,
) -> Option<(&'a str, &'a str)> {
    if let Some(comments) = config.and_then(|c| c.comments.as_ref()) {
        return comments
            .block
            .as_ref()
            .map(|(a, b)| (a.as_str(), b.as_str()));
    }
    match ext {
        "html" | "htm" | "xml" | "svg" | "md" | "markdown" | "vue" | "svelte" => {
            Some(("<!--", "-->"))
        }
        "lua" => Some(("--[[", "]]")),
        "ps1" => Some(("<#", "#>")),
        "fs" => Some(("(*", "*)")),
        "hbs" => Some(("{{!--", "--}}")),
        "cshtml" => Some(("@*", "*@")),
        "jl" => Some(("#=", "=#")),
        "tex" | "sty" | "bib" | "ini" | "bat" | "makefile" | "dockerfile" | "properties"
        | "gitignore" | "git-commit" | "env" | "vb" | "r" | "pl" | "pyw" | "zsh" => None,
        "py" | "pyi" | "yaml" | "toml" | "yml" | "sh" | "bash" | "rb" | "txt" => None,
        _ => Some(("/*", "*/")),
    }
}

fn line_marker<'a>(ext: &str, config: Option<&'a Configuration>) -> Option<&'a str> {
    if let Some(comments) = config.and_then(|c| c.comments.as_ref()) {
        return comments.line.as_deref();
    }
    match ext {
        "py" | "pyi" | "bash" | "sh" | "zsh" | "yaml" | "toml" | "yml" | "rb" | "ps1" | "r"
        | "dockerfile" | "pl" | "makefile" | "pyw" | "cmake" | "gitignore" | "git-commit"
        | "env" | "jl" | "graphql" | "properties" | "coffee" | "compose.yaml" => "#".into(),
        "bat" => "REM".into(),
        "vb" => "'".into(),
        "cshtml" | "hbs" => None,
        "lua" | "sql" | "hs" => "--".into(),
        "tex" | "sty" | "bib" => "%".into(),
        "ini" | "asm" | "clj" => ";".into(),
        "html" | "htm" | "xml" | "svg" | "md" | "markdown" | "vue" | "svelte" | "css" | "txt" => {
            None
        }
        _ => Some("//"),
    }
}

pub(super) fn line_edit(
    source: &str,
    range: (usize, usize),
    ext: &str,
    mode: Option<bool>,
    spaces: bool,
    ignore_empty: bool,
    tab_size: usize,
) -> Option<(String, (usize, usize))> {
    let (start, end) = range;
    let first = line_col_at_char(source, start).0;
    let last = line_col_at_char(source, end.saturating_sub(usize::from(start != end))).0;
    let lines = source.split('\n').collect::<Vec<_>>();
    let selected = lines.get(first..=last)?;
    let config = crate::textmate::language_config(ext);
    let (open, close) = if let Some(line) = line_marker(ext, config.as_deref()) {
        (line, "")
    } else {
        block_markers(ext, config.as_deref())?
    };
    let eligible = |line: &str| first == last || !ignore_empty || !line.trim().is_empty();
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let column = selected
        .iter()
        .filter(|s| eligible(s))
        .map(|s| indentation::column(&s[..indent(s)], usize::MAX, tab_size))
        .min()?;
    let column = column - column % tab_size;
    let wrapped = |line: &str| {
        line.trim()
            .strip_prefix(open)
            .is_some_and(|s| s.ends_with(close))
    };
    let add = mode.unwrap_or_else(|| !selected.iter().filter(|s| eligible(s)).all(|s| wrapped(s)));
    let blank = if spaces { " " } else { "" };
    let mut out = String::with_capacity(source.len());
    let mut origin = 0;
    let mut cursor = [(start, 0isize), (end, 0isize)];
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let len = line.chars().count();
        if (first..=last).contains(&i) && eligible(line) && (add || wrapped(line)) {
            let col = if add {
                let mut width = 0;
                line.chars()
                    .take_while(|ch| {
                        if width >= column {
                            return false;
                        }
                        width += if *ch == '\t' {
                            tab_size - width % tab_size
                        } else {
                            1
                        };
                        true
                    })
                    .count()
            } else {
                indent(line)
            };
            let (head, text) = line.split_at(col);
            let before = out.len();
            out.push_str(head);
            let lead;
            if add {
                out.push_str(open);
                out.push_str(blank);
                lead = (open.chars().count() + blank.len()) as isize;
                out.push_str(text);
                if !close.is_empty() {
                    out.push_str(blank);
                    out.push_str(close);
                }
            } else {
                let rest = text.strip_prefix(open)?;
                let inner = rest.strip_prefix(' ').unwrap_or(rest);
                lead = -(text[..text.len() - inner.len()].chars().count() as isize);
                if close.is_empty() {
                    out.push_str(inner);
                } else {
                    let text = inner.trim_end();
                    let body = text.strip_suffix(close)?;
                    out.push_str(body.strip_suffix(' ').unwrap_or(body));
                    out.push_str(&inner[text.len()..]);
                }
            }
            let delta = out[before..].chars().count() as isize - len as isize;
            for (index, offset) in &mut cursor {
                if *index > origin + len || *index == origin + len && start != end {
                    *offset += delta;
                } else if *index >= origin + col
                    && (*index != start || start == end || *index > origin + col)
                {
                    *offset += lead.max(-((*index - origin - col) as isize));
                }
            }
        } else {
            out.push_str(line);
        }
        origin += len + 1;
    }
    let [a, b] = cursor.map(|(at, delta)| at.saturating_add_signed(delta));
    (source != out).then_some((out, (a, b)))
}

fn block_edit(
    source: &str,
    (start, end): (usize, usize),
    ext: &str,
    spaces: bool,
) -> Option<(String, (usize, usize))> {
    let config = crate::textmate::language_config(ext);
    let (open, close) = block_markers(ext, config.as_deref())?;
    let (a, b) = (start.min(end), end.max(start));
    let byte = |i| {
        source
            .char_indices()
            .nth(i)
            .map_or(source.len(), |(byte, _)| byte)
    };
    let (left, rest) = source.split_at(byte(a));
    let (text, right) = rest.split_at(byte(b) - left.len());
    if let Some(inner) = text.strip_prefix(open).and_then(|t| t.strip_suffix(close)) {
        let inner = inner.strip_prefix(' ').unwrap_or(inner);
        let inner = inner.strip_suffix(' ').unwrap_or(inner);
        return Some((
            format!("{left}{inner}{right}"),
            (a, a + inner.chars().count()),
        ));
    }
    // A second toggle may have only the original payload selected.
    let pre = left.strip_suffix(' ').unwrap_or(left);
    let post = right.strip_prefix(' ').unwrap_or(right);
    if let (Some(prefix), Some(suffix)) = (pre.strip_suffix(open), post.strip_prefix(close)) {
        let begin = prefix.chars().count();
        return Some((format!("{prefix}{text}{suffix}"), (begin, begin + b - a)));
    }
    let gap = if spaces { " " } else { "" };
    let n = open.chars().count() + gap.len();
    Some((
        format!("{left}{open}{gap}{text}{gap}{close}{right}"),
        (a + n, b + n),
    ))
}

impl VSCodeClone {
    pub(super) fn toggle_active_line_comment(&mut self) {
        self.set_line_comments(None);
    }
    pub(super) fn set_line_comments(&mut self, mode: Option<bool>) {
        self.comment(false, mode);
    }
    pub(super) fn toggle_block_comment(&mut self) {
        self.comment(true, None);
    }
    fn comment(&mut self, block: bool, mode: Option<bool>) {
        if self
            .tabs
            .get(self.active_tab)
            .is_some_and(|tab| tab.multi.active())
        {
            if block {
                self.block_selections();
            } else {
                self.comment_selections(mode);
            }
            return;
        }
        let (tab_size, _) = self.indentation();
        let spaces = self.custom_setting("editor.comments.insertSpace", true);
        let ignore = self.custom_setting("editor.comments.ignoreEmptyLines", true);
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.text_editable())
        else {
            return;
        };
        let ext = Self::syntax_extension_for(tab);
        let cursor = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col);
        let range = if self.editor_selection_len > 0 {
            (self.editor_selection_start, self.editor_selection_end)
        } else {
            (cursor, cursor)
        };
        let edit = if block {
            block_edit(&tab.content, range, &ext, spaces)
        } else {
            line_edit(&tab.content, range, &ext, mode, spaces, ignore, tab_size)
        };
        if let Some((new, selection)) = edit {
            tab.content = new;
            tab.selection_request = Some(selection);
            tab.preview = false;
            self.last_edit_at = Some(std::time::Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_comment_uses_common_indent() {
        let text = "  é\n    x\n\nnext";
        let (new, sel) = line_edit(text, (0, 11), "rs", None, true, true, 2).unwrap();
        assert_eq!(new, "  // é\n  //   x\n\nnext");
        assert_eq!(
            line_edit(&new, sel, "rs", None, true, true, 2).unwrap(),
            (text.to_owned(), (0, 11))
        );
    }
    #[test]
    fn comment_alignment_respects_visual_tab_stops() {
        assert_eq!(
            line_edit("  a", (2, 3), "rs", None, true, true, 4)
                .unwrap()
                .0,
            "//   a"
        );
        assert_eq!(
            line_edit("\ta\n    b", (0, 8), "rs", None, true, true, 4)
                .unwrap()
                .0,
            "\t// a\n    // b"
        );
    }
    #[test]
    fn explicit_comment_and_uncomment_are_distinct() {
        let source = "// a\n b\n";
        let add = line_edit(source, (0, 8), "rs", Some(true), true, true, 2).unwrap();
        assert_eq!(add.0, "// // a\n//  b\n");
        assert_eq!(
            line_edit(source, (0, 8), "rs", Some(false), true, true, 2)
                .unwrap()
                .0,
            "a\n b\n"
        );
        assert_eq!(
            line_edit("", (0, 0), "rs", None, true, true, 2).unwrap(),
            ("// ".into(), (3, 3))
        );
    }
    #[test]
    fn block_comment_caret_and_selection_round_trip() {
        for range in [(3, 3), (0, 4)] {
            let text = "😀foo";
            let (new, sel) = block_edit(text, range, "rs", true).unwrap();
            assert_eq!(
                block_edit(&new, sel, "rs", true).unwrap(),
                (text.to_owned(), range)
            );
        }
    }
}
