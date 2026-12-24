//! Search and replace use exactly the same byte ranges, including whole-word
//! filtering, multiline regular expressions and an optional selection scope.
use super::*;
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Query {
    pub text: String,
    pub regex: bool,
    pub whole: bool,
    pub case_sensitive: bool,
}
#[derive(Clone)]
pub(super) struct Pattern {
    inner: regex::Regex,
    whole: bool,
    regex: bool,
}

impl Query {
    pub(super) fn compile(&self) -> Result<Pattern, String> {
        let pattern = if self.regex {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        if pattern.is_empty() {
            return Err(String::new());
        }
        RegexBuilder::new(&pattern)
            .multi_line(true)
            .case_insensitive(!self.case_sensitive)
            .build()
            .map(|inner| Pattern {
                inner,
                whole: self.whole,
                regex: self.regex,
            })
            .map_err(|e| {
                e.to_string()
                    .lines()
                    .last()
                    .unwrap_or("Invalid regular expression")
                    .trim_start_matches("error: ")
                    .into()
            })
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_boundaries(source: &str, range: &Range<usize>) -> bool {
    !source[..range.start]
        .chars()
        .next_back()
        .is_some_and(is_word)
        && !source[range.end..].chars().next().is_some_and(is_word)
}

fn expand(caps: &regex::Captures<'_>, template: &str) -> String {
    let mut escaped = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.peek() {
                Some('n') => {
                    chars.next();
                    escaped.push('\n');
                }
                Some('t') => {
                    chars.next();
                    escaped.push('\t');
                }
                Some('r') => {
                    chars.next();
                    escaped.push('\r');
                }
                Some('\\') => {
                    chars.next();
                    escaped.push('\\');
                }
                _ => escaped.push(c),
            },
            '$' => match chars.peek() {
                Some('$') => {
                    chars.next();
                    escaped.push('$');
                }
                Some('&') => {
                    chars.next();
                    escaped.push_str(&caps[0]);
                }
                Some('0'..='9') => {
                    let mut n = chars.next().unwrap().to_digit(10).unwrap() as usize;
                    if let Some(digit) = chars.peek().and_then(|v| v.to_digit(10)) {
                        let combined = n * 10 + digit as usize;
                        if combined < caps.len() {
                            n = combined;
                            chars.next();
                        }
                    }
                    if n >= caps.len() {
                        escaped.push('$');
                        escaped.push_str(&n.to_string());
                    } else if let Some(m) = caps.get(n) {
                        escaped.push_str(m.as_str());
                    }
                }
                Some('{') => {
                    let mut probe = chars.clone();
                    probe.next();
                    let key = probe.by_ref().take_while(|&c| c != '}').collect::<String>();
                    if let Some(m) = caps
                        .name(&key)
                        .or_else(|| key.parse().ok().and_then(|n| caps.get(n)))
                    {
                        escaped.push_str(m.as_str());
                        chars = probe;
                    } else {
                        escaped.push('$');
                    }
                }
                _ => escaped.push('$'),
            },
            _ => escaped.push(c),
        }
    }
    escaped
}

impl Pattern {
    pub(super) fn ranges<'a>(&'a self, source: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.inner
            .find_iter(source)
            .map(|m| m.range())
            .filter(|r| !self.whole || word_boundaries(source, r))
    }

    /// Expand a particular workspace preview in its original context. Anchors
    /// and capture groups must see the same surrounding text as the search.
    pub(super) fn replacement_at(
        &self,
        source: &str,
        range: Range<usize>,
        template: &str,
        preserve: bool,
    ) -> Option<String> {
        let matched = source.get(range.clone())?;
        let mut value = if self.regex {
            let captures = self.inner.captures_at(source, range.start)?;
            if captures.get(0)?.range() != range {
                return None;
            }
            expand(&captures, template)
        } else {
            template.to_owned()
        };
        if preserve {
            value = preserve_case_replacement(matched, &value);
        }
        Some(value)
    }

    /// A restricted range limits complete matches without introducing artificial
    /// line or word boundaries at either edge of the selected text.
    pub(super) fn replace(
        &self,
        source: &str,
        scope: Range<usize>,
        template: &str,
        preserve: bool,
        first_only: bool,
    ) -> (String, usize, usize) {
        let mut output = String::with_capacity(source.len());
        let mut copied = 0;
        let mut count = 0;
        let mut next = scope.start;
        for caps in self.inner.captures_iter(source) {
            let found = caps.get(0).unwrap();
            let range = found.range();
            if range.start > scope.end {
                break;
            }
            if range.start < scope.start
                || range.end > scope.end
                || (self.whole && !word_boundaries(source, &range))
            {
                continue;
            }
            output.push_str(&source[copied..range.start]);
            let value = if self.regex {
                expand(&caps, template)
            } else {
                template.to_owned()
            };
            if preserve {
                output.push_str(&preserve_case_replacement(found.as_str(), &value));
            } else {
                output.push_str(&value);
            }
            next = output.len();
            if range.is_empty() {
                next += source[range.end..].chars().next().map_or(1, char::len_utf8);
            }
            copied = range.end;
            count += 1;
            if first_only {
                break;
            }
        }
        output.push_str(&source[copied..]);
        (output, count, next)
    }
}

/// Translate sorted match offsets in one pass. The GUI uses scalar indices,
/// the search engine uses byte offsets, and the status bar uses UTF-16.
#[derive(Default)]
pub(super) struct Position {
    byte: usize,
    pub line: usize,
    pub column: usize,
    pub index: usize,
    pub line_start: usize,
}
impl Position {
    pub(super) fn advance(&mut self, text: &str, target: usize) {
        debug_assert!(target >= self.byte);
        let slice = &text[self.byte..target];
        self.index += slice.chars().count();
        if let Some(newline) = slice.rfind('\n') {
            self.line += slice.matches('\n').count();
            self.line_start = self.byte + newline + 1;
            self.column = slice[newline + 1..].chars().count();
        } else {
            self.column += slice.chars().count();
        }
        self.byte = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn regex(text: &str) -> Pattern {
        Query {
            text: text.into(),
            regex: true,
            ..Default::default()
        }
        .compile()
        .unwrap()
    }
    #[test]
    fn literal_replacement_preserves_dollar_and_slash() {
        let pattern = Query {
            text: "a.".into(),
            ..Default::default()
        }
        .compile()
        .unwrap();
        assert_eq!(
            pattern.replace("A.b AX", 0..6, r"$1\n", false, false).0,
            r"$1\nb AX"
        );
    }
    #[test]
    fn same_ranges_for_multiline_counts_and_replacement() {
        let text = "aλ\nβ\nAλ\nβ\n";
        let pattern = regex(r"^a(λ)\n(β)$");
        assert_eq!(pattern.ranges(text).collect::<Vec<_>>(), [0..6, 7..13]);
        assert_eq!(
            pattern.replace(text, 0..text.len(), r"$2:$1!\n", false, false),
            ("β:λ!\n\nβ:λ!\n\n".into(), 2, 15)
        );
        assert_eq!(
            pattern.replace(text, 7..13, r"$$1 $0", false, true).0,
            "aλ\nβ\n$1 Aλ\nβ\n"
        );
    }
    #[test]
    fn scope_and_word_boundaries_apply_to_replacements_too() {
        let text = "fox FOX Fox foxes αfox fox_";
        let pattern = Query {
            text: "fox".into(),
            whole: true,
            ..Default::default()
        }
        .compile()
        .unwrap();
        assert_eq!(pattern.ranges(text).count(), 3);
        assert_eq!(
            pattern.replace(text, 4..text.len(), "red", true, false).0,
            "fox RED Red foxes αfox fox_"
        );
    }
    #[test]
    fn invalid_regex_is_a_user_error() {
        assert!(
            Query {
                text: "(".into(),
                regex: true,
                ..Default::default()
            }
            .compile()
            .is_err()
        );
        let mut pos = Position::default();
        pos.advance("😀\naλ", 8);
        assert_eq!((pos.line, pos.column, pos.index), (1, 2, 4));
    }
}
