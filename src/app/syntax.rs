//! A single token stream drives glyphs, bracket matching and the minimap.
//! Every range in this module is a half-open UTF-8 byte range. Conversion to
//! scalar columns (egui) or UTF-16 code units (LSP) is confined to the edges.
use super::*;
use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use std::{cell::RefCell, ops::Range, rc::Rc, time::Instant};
use tree_sitter::Tree;

mod grammar;
pub(super) use grammar::parse as parse_tree;
mod markdown;
mod styles;
mod textmate;
use styles::{ColorScheme, Role};

#[derive(Clone, Default)]
pub(super) struct Cache(
    Rc<RefCell<Option<Cached>>>,
    Rc<RefCell<crate::textmate::Document>>,
);

thread_local! {
    static OPTIONS: std::cell::Cell<(usize,bool)> = const{std::cell::Cell::new((20_000,false))};
}
pub(super) fn set_options(max_line: usize, inspect: bool) {
    OPTIONS.set((max_line, inspect));
}

#[derive(PartialEq)]
struct Style {
    options: (usize, bool),
    grammars: u64,
    theme: u64,
    palette: Palette,
    font: FontId,
    height: f32,
    colorize: bool,
}

struct Cached {
    extension: String,
    tree: Option<Tree>,
    style: Style,
    snapshot: Rc<Snapshot>,
}

#[derive(Debug)]
struct Bracket {
    byte: usize,
    partner: Option<usize>,
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub job: LayoutJob,
    line_starts: Vec<usize>,
    brackets: Vec<Bracket>,
    literals: Vec<Range<usize>>,
    comments: Vec<Range<usize>>,
    pub scopes: Vec<(usize, usize)>,
    pub diagnostics: Vec<(usize, usize, String)>,
}

impl Cache {
    pub(super) fn inspect(
        &self,
        text: &str,
        ext: &str,
        byte: usize,
    ) -> Option<crate::textmate::Inspected> {
        self.1.borrow().inspect(text, ext, byte)
    }
    pub(super) fn current(&self, text: &str, ext: &str) -> Option<Rc<Snapshot>> {
        self.0
            .borrow()
            .as_ref()
            .filter(|item| {
                item.extension == ext
                    && item.style.grammars == crate::textmate::revision()
                    && item.style.theme == theme_revision()
                    && item.snapshot.job.text == text
            })
            .map(|item| item.snapshot.clone())
    }

    pub fn get(&self, text: &str, ext: &str, colorize: bool) -> Rc<Snapshot> {
        let mut entry = self.0.borrow_mut();
        let style = Style {
            options: OPTIONS.get(),
            grammars: crate::textmate::revision(),
            theme: theme_revision(),
            palette: current_palette(),
            font: editor_mono(),
            height: editor_line_height(),
            colorize,
        };
        let previous = entry.as_mut().filter(|item| item.extension == ext);
        let mut old_tree = None;
        if let Some(last) = previous {
            let old = &last.snapshot.job.text;
            if old == text && style == last.style {
                if let Some(report) = self.1.borrow_mut().poll() {
                    last.snapshot = Rc::new(textmate::render(
                        &last.snapshot,
                        &style,
                        report,
                        last.tree.is_some(),
                    ));
                }
                return last.snapshot.clone();
            }
            if let Some(mut tree) = last.tree.take() {
                if text != old {
                    tree.edit(&grammar::edit(old, text));
                }
                old_tree = Some(tree);
            }
        }
        self.1.borrow_mut().request(
            text,
            ext,
            style.grammars,
            style.theme,
            style.options.0,
            style.options.1,
        );
        let (snapshot, tree) = render(text, ext, &style, old_tree.as_ref());
        let snapshot = Rc::new(snapshot);
        *entry = Some(Cached {
            extension: ext.to_owned(),
            tree,
            style,
            snapshot: snapshot.clone(),
        });
        snapshot
    }
}

impl Snapshot {
    fn line(&self, byte: usize) -> usize {
        self.line_starts
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    }

    fn position(&self, byte: usize) -> (usize, usize) {
        let line = self.line(byte);
        (
            line,
            self.job.text[self.line_starts[line]..byte].chars().count(),
        )
    }

    pub fn line_bytes(&self, line: usize) -> Option<Range<usize>> {
        Some(
            *self.line_starts.get(line)?
                ..self
                    .line_starts
                    .get(line + 1)
                    .map_or(self.job.text.len(), |b| b - 1),
        )
    }

    pub fn matching_bracket(
        &self,
        line: usize,
        col: usize,
    ) -> Option<(usize, usize, usize, usize)> {
        let bytes = self.line_bytes(line)?;
        let cursor = bytes.start
            + self.job.text[bytes.clone()]
                .char_indices()
                .nth(col)
                .map_or(bytes.len(), |(i, _)| i);
        let key = match self
            .brackets
            .binary_search_by_key(&cursor, |bracket| bracket.byte)
        {
            Ok(idx) => idx,
            Err(idx) if idx > 0 && self.brackets[idx - 1].byte + 1 == cursor => idx - 1,
            _ => return None,
        };
        let start = &self.brackets[key];
        let (l1, c1) = self.position(start.byte);
        let (l2, c2) = self.position(start.partner?);
        Some((l1, c1, l2, c2))
    }

    pub fn in_comment(&self, byte: usize) -> bool {
        let index = self.comments.partition_point(|span| span.end <= byte);
        self.comments
            .get(index)
            .is_some_and(|span| span.contains(&byte))
    }

    pub fn in_literal(&self, byte: usize) -> bool {
        let index = self.literals.partition_point(|s| s.end <= byte);
        self.literals
            .get(index)
            .is_some_and(|span| span.contains(&byte))
    }

    pub fn call_at(&self, row: usize, col: usize) -> Option<(&str, usize)> {
        let line = self.line_bytes(row)?;
        let source = &self.job.text;
        let cursor = line.start
            + source[line.clone()]
                .char_indices()
                .nth(col)
                .map_or(line.len(), |(i, _)| i);
        let prior = self.brackets.partition_point(|b| b.byte < cursor);
        let opening = self.brackets[..prior]
            .iter()
            .rev()
            .take_while(|b| b.byte >= line.start)
            .find(|b| {
                source.as_bytes()[b.byte] == b'(' && b.partner.is_none_or(|end| end >= cursor)
            })?;
        let before = source[line.start..opening.byte].trim_end();
        let name = before
            .rsplit(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '!')
            .next()?;
        if name.is_empty() {
            return None;
        }
        let decl = before[..before.len() - name.len()]
            .split_whitespace()
            .next_back()
            .unwrap_or_default();
        if matches!(
            decl,
            "function" | "fn" | "def" | "func" | "class" | "struct"
        ) {
            return None;
        }
        let mut nested = 0;
        let mut arg = 1;
        for (offset, ch) in source[opening.byte + 1..cursor].char_indices() {
            if self.in_literal(opening.byte + 1 + offset) {
                continue;
            }
            match ch {
                '(' | '[' | '{' => nested += 1,
                ')' | ']' | '}' => nested -= 1,
                ',' if nested == 0 => arg += 1,
                _ => {}
            }
        }
        Some((name, arg))
    }

    fn collect_diagnostics(&mut self, ext: &str) {
        let source = &self.job.text;
        match ext {
            "json" | "jsonc" | "code-workspace" => {
                let comments = ext != "json";
                let options = jsonc_parser::ParseOptions {
                    allow_comments: comments,
                    allow_trailing_commas: comments,
                    allow_missing_commas: false,
                    allow_loose_object_property_names: false,
                    allow_single_quoted_strings: false,
                    allow_hexadecimal_numbers: false,
                    allow_unary_plus_numbers: false,
                    allow_bare_decimal_point_numbers: false,
                    allow_non_finite_numbers: false,
                    allow_extended_string_escapes: false,
                };
                if let Err(error) =
                    jsonc_parser::parse_to_ast(source, &Default::default(), &options)
                {
                    let (line, col) = self.position(
                        source.floor_char_boundary(error.range().start.min(source.len())),
                    );
                    self.diagnostics
                        .push((line, col, format!("JSON: {}", error.kind())));
                }
            }
            "rs" | "py" | "pyi" | "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
            | "css" | "go" | "java" | "c" | "h" | "cpp" | "cc" | "hpp" | "cs" | "lua" => {
                for bracket in self
                    .brackets
                    .iter()
                    .filter(|b| b.partner.is_none())
                    .take(100)
                {
                    let (line, col) = self.position(bracket.byte);
                    let ch = source.as_bytes()[bracket.byte] as char;
                    let problem = if matches!(ch, '(' | '[' | '{') {
                        "Unclosed"
                    } else {
                        "Unmatched closing"
                    };
                    self.diagnostics
                        .push((line, col, format!("{problem} delimiter '{ch}'")));
                }
            }
            _ => {}
        }
    }

    /// Overlay semantic colors in one forward pass without dropping any
    /// existing format boundaries between language-server tokens.
    pub fn layout(&self, tokens: &[(usize, usize, usize, String)]) -> LayoutJob {
        if tokens.is_empty() {
            return self.job.clone();
        }
        let mut job = LayoutJob {
            text: self.job.text.clone(),
            first_row_min_height: self.job.first_row_min_height,
            ..Default::default()
        };
        let mut spans = tokens
            .iter()
            .filter_map(|(row, col, len, kind)| {
                let range = self.line_bytes(*row)?;
                let line = &self.job.text[range.clone()];
                let index = |c: usize| {
                    if line.is_ascii() {
                        c.min(line.len())
                    } else {
                        byte_index_at_utf16(line, 0, c)
                    }
                };
                let start = range.start + index(*col);
                let end = range.start + index(col.saturating_add(*len));
                (start < end).then(|| (start..end, semantic_token_color(kind)))
            })
            .peekable();
        for section in &self.job.sections {
            let mut pos = section.byte_range.start.0;
            let end = section.byte_range.end.0;
            while pos < end {
                let mut part = section.clone();
                let mut next = end;
                if let Some((span, color)) = spans.peek() {
                    if span.end <= pos {
                        spans.next();
                        continue;
                    }
                    if span.start > pos {
                        next = next.min(span.start);
                    } else {
                        next = next.min(span.end);
                        part.format.color = *color;
                    }
                }
                part.byte_range = ByteIndex(pos)..ByteIndex(next);
                job.sections.push(part);
                pos = next;
            }
        }
        job
    }
}

struct Painter<'a> {
    source: &'a str,
    style: &'a Style,
    colors: ColorScheme,
    output: Snapshot,
    stack: Vec<(u8, usize)>,
    cursor: usize,
    started: Instant,
}

impl Painter<'_> {
    fn append(&mut self, end: usize, color: Color32) {
        if end <= self.cursor {
            return;
        }
        let sections = &mut self.output.job.sections;
        if let Some(last) = sections.last_mut()
            && last.format.color == color
            && last.format.font_id == self.style.font
            && last.format.background == Color32::TRANSPARENT
            && !last.format.italics
            && last.format.underline == Stroke::NONE
            && last.format.strikethrough == Stroke::NONE
        {
            last.byte_range.end = ByteIndex(end);
        } else {
            sections.push(LayoutSection {
                leading_space: 0.,
                wrap_indent: 0.,
                byte_range: ByteIndex(self.cursor)..ByteIndex(end),
                format: TextFormat {
                    font_id: self.style.font.clone(),
                    line_height: Some(self.style.height),
                    color,
                    ..Default::default()
                },
            });
        }
        self.cursor = end;
    }

    fn span(&mut self, range: Range<usize>, role: Role) {
        if range.is_empty() || range.end <= self.cursor || self.source.get(range.clone()).is_none()
        {
            return;
        }
        self.append(range.start, self.style.palette.editor_fg);
        if role == Role::Comment {
            self.output.comments.push(range.clone());
        }
        if matches!(
            role,
            Role::String | Role::Comment | Role::Regex | Role::Escape | Role::StringKey
        ) {
            if let Some(last) = self.output.literals.last_mut()
                && last.end == range.start
            {
                last.end = range.end;
            } else {
                self.output.literals.push(range.clone());
            }
        }
        self.append(range.end, self.colors.get(role));
    }

    fn scope(&mut self, start: usize, end: usize) {
        let first = self.output.line(start);
        let last = self.output.line(end.saturating_sub(1));
        if last > first + 1 {
            self.output.scopes.push((first, last));
        }
    }

    fn bracket(&mut self, byte: usize, ch: u8) {
        let i = self.output.brackets.len();
        let mut bracket = Bracket {
            byte,
            partner: None,
        };
        let mut depth = self.stack.len();
        match ch {
            b'(' | b'[' | b'{' => self.stack.push((ch, i)),
            b')' | b']' | b'}' => {
                let expected = match ch {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if let Some(&(opening, other)) = self.stack.last()
                    && opening == expected
                {
                    self.stack.pop();
                    depth -= 1;
                    let first = &mut self.output.brackets[other];
                    first.partner = Some(byte);
                    bracket.partner = Some(first.byte);
                    if ch == b'}' {
                        self.scope(bracket.partner.unwrap(), byte + 1);
                    }
                } else {
                    depth = usize::MAX;
                }
            }
            _ => return,
        }
        self.output.brackets.push(bracket);
        let role = if !self.style.colorize {
            Role::Operator
        } else if depth == usize::MAX {
            Role::Invalid
        } else {
            Role::Bracket(depth % 3)
        };
        self.span(byte..byte + 1, role);
    }

    fn plain(&mut self, range: Range<usize>) {
        for (i, c) in self.source.as_bytes()[range.clone()].iter().enumerate() {
            if matches!(c, b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                self.bracket(range.start + i, *c);
            }
        }
        self.append(range.end, self.style.palette.editor_fg);
    }
}

fn render(
    text: &str,
    ext: &str,
    style: &Style,
    old_tree: Option<&Tree>,
) -> (Snapshot, Option<Tree>) {
    let mut p = Painter {
        source: text,
        style,
        colors: ColorScheme::new(style.palette),
        output: Snapshot {
            job: LayoutJob {
                text: text.to_owned(),
                first_row_min_height: style.height,
                ..Default::default()
            },
            line_starts: std::iter::once(0)
                .chain(text.match_indices('\n').map(|(n, _)| n + 1))
                .collect(),
            ..Default::default()
        },
        stack: Vec::new(),
        cursor: 0,
        started: Instant::now(),
    };
    let tree = if text.len() > 2 * 1024 * 1024 {
        // Bound memory use on generated/minified documents.
        None
    } else if matches!(ext, "md" | "markdown" | "mdx") {
        markdown::paint(&mut p);
        None
    } else if ext == "diff" || ext == "patch" {
        for line in text.split_inclusive('\n') {
            let color = if line.starts_with('+') && !line.starts_with("+++") {
                Color32::from_rgb(0x7d, 0xb5, 0x88)
            } else if line.starts_with('-') && !line.starts_with("---") {
                style.palette.error
            } else if line.starts_with("@@") {
                style.palette.syn_keyword
            } else if ["diff ", "index ", "+++", "---"]
                .into_iter()
                .any(|prefix| line.starts_with(prefix))
            {
                style.palette.fg_dim
            } else {
                style.palette.editor_fg
            };
            p.append(p.cursor + line.len(), color);
        }
        None
    } else if let Some(tree) = grammar::parse(text, ext, old_tree, p.started) {
        grammar::paint(&mut p, ext, &tree, 0);
        Some(tree)
    } else {
        if ext == "sql" {
            grammar::sql(&mut p);
        } else {
            p.plain(0..text.len());
        }
        None
    };
    p.append(text.len(), style.palette.editor_fg);
    if tree.is_some() {
        p.output.collect_diagnostics(ext);
    }
    p.output.scopes.sort_unstable();
    p.output.scopes.dedup();
    (p.output, tree)
}

pub(super) fn preview_job(text: &str, extension: &str, size: f32, height: f32) -> LayoutJob {
    let palette = if EDITOR_BG().r() > 140 {
        THEME_LIGHT_PLUS
    } else {
        THEME_DARK_PLUS
    };
    render(
        text,
        extension,
        &Style {
            options: OPTIONS.get(),
            grammars: crate::textmate::revision(),
            theme: theme_revision(),
            palette,
            font: mono(size),
            height,
            colorize: false,
        },
        None,
    )
    .0
    .job
}
pub(super) fn highlight_job(text: &str, extension: &str) -> LayoutJob {
    render(
        text,
        extension,
        &Style {
            options: OPTIONS.get(),
            grammars: crate::textmate::revision(),
            theme: theme_revision(),
            palette: current_palette(),
            font: editor_mono(),
            height: editor_line_height(),
            colorize: true,
        },
        None,
    )
    .0
    .job
}
#[cfg(test)]
mod tests;
