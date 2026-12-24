use super::*;
use unicode_segmentation::UnicodeSegmentation;

/// Cursor positions are Unicode scalar offsets. Translate to UTF-8 once per
/// operation instead of walking from the beginning for every caret.
pub(in crate::app) struct Index<'a> {
    pub text: &'a str,
    offsets: Vec<usize>,
    starts: Vec<usize>,
    pub len: usize,
}

impl<'a> Index<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut offsets = Vec::new();
        let mut starts = vec![0];
        let len = if text.is_ascii() {
            starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
            text.len()
        } else {
            for (i, ch) in text.char_indices() {
                offsets.push(i);
                if ch == '\n' {
                    starts.push(offsets.len());
                }
            }
            offsets.len()
        };
        Self {
            text,
            offsets,
            starts,
            len,
        }
    }

    pub fn byte(&self, at: usize) -> usize {
        if self.offsets.is_empty() {
            at.min(self.text.len())
        } else {
            self.offsets.get(at).copied().unwrap_or(self.text.len())
        }
    }
    pub fn position(&self, byte: usize) -> usize {
        if self.offsets.is_empty() {
            byte.min(self.len)
        } else {
            self.offsets.partition_point(|b| *b < byte)
        }
    }
    pub fn bytes(&self, selection: Span) -> std::ops::Range<usize> {
        let (a, b) = ordered(selection);
        self.byte(a)..self.byte(b)
    }
    pub fn slice(&self, selection: Span) -> &'a str {
        &self.text[self.bytes(selection)]
    }
    pub fn last(&self) -> usize {
        self.starts.len() - 1
    }
    pub fn line(&self, pos: usize) -> usize {
        self.starts.partition_point(|s| *s <= pos).saturating_sub(1)
    }
    pub fn start(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(self.len)
    }
    pub fn end(&self, line: usize) -> usize {
        self.starts.get(line + 1).map_or(self.len, |p| p - 1)
    }
    pub fn row(&self, line: usize) -> &'a str {
        self.slice((self.start(line), self.end(line)))
    }
    pub fn position_in_line(&self, at: usize) -> Span {
        let line = self.line(at);
        (line, at.min(self.len) - self.start(line))
    }
    pub fn visual_column(&self, at: usize, tab: usize) -> usize {
        let (line, col) = self.position_in_line(at);
        indentation::column(self.row(line), col, tab.max(1))
    }
    pub fn at_column(&self, line: usize, column: usize, tab: usize) -> usize {
        let mut x = 0;
        for (i, ch) in self.row(line).chars().enumerate() {
            if x >= column {
                return self.start(line) + i;
            }
            let next = if ch == '\t' {
                x + tab.max(1) - x % tab.max(1)
            } else {
                x + ch.len_utf16()
            };
            if next > column && next - column > column - x {
                return self.start(line) + i;
            }
            x = next;
        }
        self.end(line)
    }
    pub fn vertical(&self, position: usize, delta: isize, column: usize, tab: usize) -> usize {
        let line = self.line(position);
        let new = line.saturating_add_signed(delta);
        if delta < 0 && line < delta.unsigned_abs() {
            0
        } else if new > self.last() {
            self.len
        } else {
            self.at_column(new, column, tab)
        }
    }
    pub fn home(&self, position: usize) -> usize {
        let line = self.line(position);
        let start = self.start(line);
        let first = start
            + self
                .row(line)
                .chars()
                .take_while(|c| c.is_whitespace())
                .count();
        if first == position { start } else { first }
    }
    pub fn step(&self, position: usize, forward: bool) -> usize {
        let byte = self.byte(position);
        if forward {
            position
                + self.text[byte..]
                    .graphemes(true)
                    .next()
                    .map_or(0, |s| s.chars().count())
        } else {
            position.saturating_sub(
                self.text[..byte]
                    .graphemes(true)
                    .next_back()
                    .map_or(0, |s| s.chars().count()),
            )
        }
    }
    pub fn word(&self, pos: usize, sep: &str) -> Option<Span> {
        let offset = self.byte(pos);
        let is_word = |c: &char| !c.is_whitespace() && !sep.contains(*c);
        let left = self.text[..offset]
            .chars()
            .rev()
            .take_while(is_word)
            .count();
        let right = self.text[offset..].chars().take_while(is_word).count();
        if left + right == 0 {
            None
        } else {
            Some((pos.saturating_sub(left), pos + right))
        }
    }
    /// The previous word starts before the caret. The next word ends after
    /// the caret. Keep separators distinct from runs of letters.
    pub fn word_edge(&self, pos: usize, forward: bool, sep: &str) -> usize {
        fn width(mut chars: impl Iterator<Item = char>, sep: &str) -> usize {
            let mut spaces = 0;
            let first = loop {
                match chars.next() {
                    Some('\n') if spaces == 0 => return 1,
                    Some('\n') | None => return spaces,
                    Some(' ' | '\t') => spaces += 1,
                    Some(c) => break c,
                }
            };
            let separator = sep.contains(first);
            spaces
                + 1
                + chars
                    .take_while(|c| !c.is_whitespace() && sep.contains(*c) == separator)
                    .count()
        }
        let byte = self.byte(pos);
        if forward {
            pos + width(self.text[byte..].chars(), sep)
        } else {
            pos.saturating_sub(width(self.text[..byte].chars().rev(), sep))
        }
    }
}
