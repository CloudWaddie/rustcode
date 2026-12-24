//! Indentation belongs to a document. Opening a file never changes the defaults
//! used to create a new one. Offsets stored by the editor count Unicode scalars.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Detection {
    #[default]
    Unknown,
    Tabs,
    Spaces(usize),
}

impl Detection {
    pub(super) fn resolve(self, defaults: (usize, bool)) -> (usize, bool) {
        match self {
            Self::Tabs => (defaults.0, false),
            Self::Spaces(size) => (size, true),
            Self::Unknown => defaults,
        }
    }
}

pub(super) fn detect(text: &str) -> Detection {
    let (mut previous, mut tabs, mut spaces) = (0usize, 0usize, 0usize);
    let mut changes = [0usize; 9];
    // Count level changes, not absolute depth. Nested two-space indents
    // often put most lines at columns 4 and 8.
    for line in text.lines().take(10_000) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            previous = 0;
            continue;
        }
        let current = line.len() - line.trim_start_matches(' ').len();
        if current > 0 {
            spaces += 1;
        }
        let step = current.abs_diff(previous);
        if (1..=8).contains(&step) {
            changes[step] += 1;
        }
        previous = current;
    }
    if tabs > spaces {
        return Detection::Tabs;
    }
    if spaces == 0 || tabs == spaces {
        return Detection::Unknown;
    }
    [2, 4, 3, 8, 6, 5, 7, 1]
        .into_iter()
        .filter(|&n| changes[n] > 0)
        .reduce(|best, n| if changes[n] > changes[best] { n } else { best })
        .map(Detection::Spaces)
        .unwrap_or(Detection::Unknown)
}

pub(super) fn column(text: &str, count: usize, size: usize) -> usize {
    text.chars().take(count).fold(0, |col, c| {
        col + if c == '\t' {
            size - col % size
        } else {
            c.len_utf16()
        }
    })
}

pub(super) fn tab_string(size: usize, spaces: bool, col: usize) -> String {
    if spaces {
        " ".repeat(size - col % size)
    } else {
        "\t".into()
    }
}

fn convert(line: &str, size: usize, spaces: bool) -> String {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let width = column(&line[..line.len() - trimmed.len()], usize::MAX, size);
    let mut out = if spaces {
        " ".repeat(width)
    } else {
        format!("{}{}", "\t".repeat(width / size), " ".repeat(width % size))
    };
    out.push_str(trimmed);
    out
}

fn move_indent(line: &str, size: usize, spaces: bool, indent: bool) -> String {
    let rest = line.trim_start_matches([' ', '\t']);
    let initial = &line[..line.len() - rest.len()];
    let width = column(initial, usize::MAX, size);
    let width = if indent {
        width + size - width % size
    } else {
        width.saturating_sub(1) / size * size
    };
    if spaces {
        format!("{}{rest}", " ".repeat(width))
    } else {
        format!("{}{rest}", "\t".repeat(width / size))
    }
}

impl VSCodeClone {
    pub(super) fn indentation(&self) -> (usize, bool) {
        let defaults = (self.tab_size.clamp(1, 16), self.insert_spaces);
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return defaults;
        };
        if let Some(value) = tab.indent_override {
            return value;
        }
        let (size, spaces, detect) = self.indentation_defaults(tab);
        let defaults = (size, spaces);
        if detect {
            tab.detected_indent.resolve(defaults)
        } else {
            defaults
        }
    }

    pub(super) fn convert_indentation(&mut self, to_spaces: bool) {
        let (size, _) = self.indentation();
        let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) else {
            return;
        };
        let old = tab.content.split('\n').nth(tab.cursor_line).unwrap_or("");
        let before = old.len() - old.trim_start_matches([' ', '\t']).len();
        let line = convert(old, size, to_spaces);
        let after = line.len() - line.trim_start_matches([' ', '\t']).len();
        tab.cursor_col = after + tab.cursor_col.saturating_sub(before);
        tab.restore_position = true;
        tab.content = tab
            .content
            .split('\n')
            .map(|s| convert(s, size, to_spaces))
            .collect::<Vec<_>>()
            .join("\n");
        tab.indent_override = Some((size, to_spaces));
        if tab.dirty() {
            tab.preview = false;
        }
    }

    pub(super) fn indent_selection_lines(&mut self, indent: bool) {
        let (size, spaces) = self.indentation();
        let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) else {
            return;
        };
        let selected = self.editor_selection_len > 0;
        let line = tab.cursor_line;
        let (first, last) = if selected {
            (
                line_col_at_char(&tab.content, self.editor_selection_start).0,
                line_col_at_char(&tab.content, self.editor_selection_end.saturating_sub(1)).0,
            )
        } else {
            (line, line)
        };
        let mut next = String::with_capacity(tab.content.len() + size);
        let mut selection = (self.editor_selection_start, self.editor_selection_end);
        let mut start = 0;
        for (i, old) in tab.content.split('\n').enumerate() {
            if i > 0 {
                next.push('\n');
            }
            if !(first..=last).contains(&i) || (first != last && old.is_empty()) {
                next.push_str(old);
            } else {
                let new = move_indent(old, size, spaces, indent);
                // Only ASCII indentation changes, so byte and character deltas agree.
                let delta = new.len() as isize - old.len() as isize;
                if selected && i == first && selection.0 > start {
                    selection.0 = selection.0.saturating_add_signed(delta).max(start);
                }
                selection.1 = selection.1.saturating_add_signed(delta);
                if i == line {
                    tab.cursor_col = tab.cursor_col.saturating_add_signed(delta);
                }
                next.push_str(&new);
            }
            start += old.chars().count() + 1;
        }
        if tab.content != next {
            tab.content = next;
            tab.preview = false;
            if selected {
                tab.selection_request = Some(selection);
            } else {
                tab.restore_position = true;
            }
            self.last_edit_at = Some(std::time::Instant::now());
        }
    }

    pub(super) fn trim_trailing_whitespace(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) {
            tab.content = tab
                .content
                .split('\n')
                .map(|s| s.trim_end_matches([' ', '\t']))
                .collect::<Vec<_>>()
                .join("\n");
            if tab.dirty() {
                tab.preview = false;
            }
        }
    }
}

/// Keep each tab one source character so egui's hit testing, cursor, and undo
/// offsets all agree. The layout uses a font with a matching advance width.
pub(super) fn apply_tab_stops(job: &mut egui::text::LayoutJob, size: usize) {
    if !job.text.contains('\t') {
        return;
    }
    let mut col = 0;
    let mut sections = Vec::with_capacity(job.sections.len());
    for section in job.sections.drain(..) {
        let mut start = section.byte_range.start;
        for (offset, ch) in
            job.text[section.byte_range.start.0..section.byte_range.end.0].char_indices()
        {
            match ch {
                '\n' => col = 0,
                '\t' => {
                    let width = size - col % size;
                    let at = section.byte_range.start + offset;
                    if start < at {
                        let mut segment = section.clone();
                        segment.byte_range = start..at;
                        sections.push(segment);
                    }
                    let mut stop = section.clone();
                    stop.byte_range = at..at + 1;
                    stop.format.font_id.family = FontFamily::Name(format!("tab-{width}").into());
                    sections.push(stop);
                    start = at + 1;
                    col += width;
                }
                _ => col += ch.len_utf16(),
            }
        }
        if start < section.byte_range.end {
            let mut rest = section;
            rest.byte_range.start = start;
            sections.push(rest);
        }
    }
    job.sections = sections;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_survive_ambiguous_or_empty_documents() {
        let defaults = (8, false);
        assert_eq!(detect("plain\ntext").resolve(defaults), defaults);
        assert_eq!(
            detect("  fn\n    level\n    level\n  back\n").resolve(defaults),
            (2, true)
        );
        assert_eq!(detect("\tleft\n\t\tright\n").resolve((3, true)), (3, false));
        assert_eq!(
            detect("start\n    a\n        b\n    a\n").resolve((2, false)),
            (4, true)
        );
    }
    #[test]
    fn convert_only_leading_whitespace_at_real_tab_stops() {
        assert_eq!(convert("  \t  \t λ\t1", 4, true), "         λ\t1");
        assert_eq!(convert("\t  \t λ\t1", 4, false), "\t\t λ\t1");
        assert_eq!(move_indent("     thing", 4, true, false), "    thing");
        assert_eq!(move_indent("\t\tthing", 4, false, false), "\tthing");
        assert_eq!(tab_string(4, true, 5), "   ");
    }
    #[test]
    fn layout_preserves_source_indices_and_uses_next_tab_stop() {
        let text = "λ\tabc\t\n\tend";
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.into(), editor_mono(), Color32::WHITE);
        apply_tab_stops(&mut job, 4);
        let mut parts = vec![];
        let mut output = String::new();
        for section in job.sections {
            let fragment = &text[section.byte_range.start.0..section.byte_range.end.0];
            output.push_str(fragment);
            if fragment == "\t" {
                parts.push(section.format.font_id.family);
            }
        }
        assert_eq!(output, text);
        assert_eq!(
            parts,
            [3, 1, 4].map(|n| FontFamily::Name(format!("tab-{n}").into()))
        );
    }
}
