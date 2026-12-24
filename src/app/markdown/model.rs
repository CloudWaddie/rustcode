//! Convert CommonMark events into display blocks without losing source lines.
//! Flattening list/quote nesting keeps rendering iterative even for large files.
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;
mod front;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Style {
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    pub tip: String,
}
#[derive(Clone, Debug)]
pub(super) struct Span {
    pub text: String,
    pub style: Style,
    pub image: Option<String>,
}
pub(super) type Spans = Vec<Span>;

#[derive(Debug, Default)]
pub(super) enum Kind {
    #[default]
    Paragraph,
    Heading(u8, String),
    Code(String),
    Table(Table),
    Rule,
}
#[derive(Debug)]
pub(super) struct Table {
    pub align: Vec<Alignment>,
    pub front: bool,
    pub lines: Vec<usize>,
    pub rows: Vec<Vec<Spans>>,
}
#[derive(Debug, Default)]
pub(super) struct Block {
    pub line: usize,
    pub end: usize,
    pub kind: Kind,
    pub spans: Spans,
    pub quote: usize,
    pub indent: usize,
    pub marker: Option<String>,
}

#[derive(Default)]
pub(super) struct Document {
    pub blocks: Vec<Block>,
    pub lines: usize,
}

impl Block {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

fn name(text: &str, used: &mut HashMap<String, usize>) -> String {
    let plain = text
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|ch| {
            if ch.is_whitespace() {
                Some('-')
            } else if ch.is_alphanumeric() || ch == '-' || ch == '_' || ch as u32 >= 0x1f000 {
                Some(ch)
            } else {
                None
            }
        })
        .collect::<String>();
    let mut n = used.get(&plain).copied().unwrap_or(0);
    if n == 0 {
        used.insert(plain.clone(), 1);
        return plain;
    }
    loop {
        let candidate = format!("{plain}-{n}");
        n += 1;
        if !used.contains_key(&candidate) {
            used.insert(candidate.clone(), 1);
            used.insert(plain, n);
            return candidate;
        }
    }
}

#[derive(Default)]
struct Builder {
    document: Document,
    block: Option<Block>,
    style: Style,
    stack: Vec<Style>,
    quote: usize,
    lists: Vec<Option<u64>>,
    marker: Option<String>,
    anchors: HashMap<String, usize>,
    image: Option<Span>,
    hidden: Option<String>,
    in_table: bool,
}

impl Builder {
    fn start(&mut self, line: usize, end: usize, kind: Kind) {
        self.finish();
        self.block = Some(Block {
            line,
            end,
            kind,
            quote: self.quote,
            indent: self.lists.len(),
            marker: self.marker.take(),
            ..Default::default()
        });
    }
    fn finish(&mut self) {
        if let Some(mut block) = self.block.take() {
            if let Kind::Heading(n, _) = block.kind {
                block.kind = Kind::Heading(n, name(&block.text(), &mut self.anchors));
            }
            if !block.spans.is_empty() || !matches!(block.kind, Kind::Paragraph) {
                self.document.blocks.push(block);
            }
        }
    }
    fn table(&mut self) -> Option<&mut Table> {
        if let Kind::Table(table) = &mut self.block.as_mut()?.kind {
            Some(table)
        } else {
            None
        }
    }
    fn append(&mut self, span: Span, line: usize, end: usize) {
        if self.hidden.is_some() {
            return;
        }
        if let Some(image) = &mut self.image {
            image.text.push_str(&span.text);
            return;
        }
        if self.in_table {
            if let Some(cell) = self
                .table()
                .and_then(|t| t.rows.last_mut())
                .and_then(|r| r.last_mut())
            {
                cell.push(span);
            }
            return;
        }
        if self.block.is_none() {
            self.start(line, end, Kind::Paragraph);
        }
        let block = self.block.as_mut().unwrap();
        block.end = block.end.max(end);
        if let Some(last) = block.spans.last_mut()
            && last.image.is_none()
            && span.image.is_none()
            && last.style == span.style
        {
            last.text.push_str(&span.text);
        } else {
            block.spans.push(span);
        }
    }
    fn push(&mut self, text: &str, line: usize, end: usize, code: bool) {
        let mut style = self.style.clone();
        style.code |= code;
        self.append(
            Span {
                text: text.to_owned(),
                style,
                image: None,
            },
            line,
            end,
        );
    }
    fn enter(&mut self, f: impl FnOnce(&mut Style)) {
        self.stack.push(self.style.clone());
        f(&mut self.style);
    }
    fn leave(&mut self) {
        self.style = self.stack.pop().unwrap_or_default();
    }
    fn tag(&mut self, tag: Tag<'_>, line: usize, end: usize) {
        match tag {
            Tag::Heading { level, .. } => {
                self.start(line, end, Kind::Heading(level as u8, String::new()))
            }
            Tag::Paragraph => self.start(line, end, Kind::Paragraph),
            Tag::CodeBlock(info) => {
                let language = match info {
                    CodeBlockKind::Fenced(text) => text
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase(),
                    _ => String::new(),
                };
                self.start(line, end, Kind::Code(language));
            }
            Tag::Table(align) => {
                self.start(
                    line,
                    end,
                    Kind::Table(Table {
                        front: false,
                        align,
                        lines: Vec::new(),
                        rows: Vec::new(),
                    }),
                );
                self.in_table = true;
            }
            Tag::TableRow | Tag::TableHead => {
                if let Some(table) = self.table() {
                    table.lines.push(line);
                    table.rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.table().and_then(|t| t.rows.last_mut()) {
                    row.push(Vec::new());
                }
            }
            Tag::BlockQuote(_) => {
                self.finish();
                self.quote += 1;
            }
            Tag::List(first) => {
                self.finish();
                self.lists.push(first);
            }
            Tag::Item => {
                self.finish();
                self.marker = Some(if let Some(Some(number)) = self.lists.last_mut() {
                    let s = format!("{number}.");
                    *number = number.saturating_add(1);
                    s
                } else {
                    match self.lists.len() {
                        1 => "•",
                        2 => "◦",
                        _ => "▪",
                    }
                    .into()
                });
            }
            Tag::Link {
                dest_url, title, ..
            } => self.enter(|style| {
                let url = dest_url.into_string();
                style.link = Some(
                    if !url.contains(':') && url.contains('@') && !url.contains('/') {
                        format!("mailto:{url}")
                    } else {
                        url
                    },
                );
                style.tip = title.into_string();
            }),
            Tag::Image {
                dest_url, title, ..
            } => {
                let mut style = self.style.clone();
                style.tip = title.into_string();
                self.image = Some(Span {
                    text: String::new(),
                    style,
                    image: Some(dest_url.into_string()),
                });
            }
            Tag::Strong => self.enter(|s| s.strong = true),
            Tag::Emphasis => self.enter(|s| s.emphasis = true),
            Tag::Strikethrough => self.enter(|s| s.strike = true),
            _ => {}
        }
    }
    fn end(&mut self, tag: TagEnd, line: usize, last: usize) {
        match tag {
            TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                self.finish()
            }
            TagEnd::Table => {
                self.in_table = false;
                self.finish();
            }
            TagEnd::List(_) => {
                self.finish();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.finish();
                self.marker = None;
            }
            TagEnd::BlockQuote(_) => {
                self.finish();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::Strong | TagEnd::Emphasis | TagEnd::Link | TagEnd::Strikethrough => {
                self.leave()
            }
            TagEnd::Image => {
                if let Some(span) = self.image.take() {
                    self.append(span, line, last);
                }
            }
            _ => {}
        }
    }
    // Raw HTML never enters a web engine. Render a small set of inert inline
    // tags used in READMEs. All links and images go through the normal resolver.
    fn html(&mut self, raw: &str, line: usize, end: usize) {
        let mut rest = raw;
        while let Some((before, tail)) = rest.split_once('<') {
            if !before.trim().is_empty() {
                self.push(before, line, end, false);
            }
            let Some((tag, after)) = tail.split_once('>') else {
                return;
            };
            rest = after;
            let tag = tag.trim();
            let close = tag.starts_with('/');
            let name = tag
                .trim_start_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/')
                .to_lowercase();
            if let Some(hidden) = &self.hidden {
                if close && hidden == &name {
                    self.hidden = None;
                }
                continue;
            }
            match (name.as_str(), close) {
                ("script" | "style" | "iframe" | "object" | "svg" | "noscript", false) => {
                    if !tag.ends_with('/') {
                        self.hidden = Some(name);
                    }
                }
                ("br", false) => self.push("\n", line, end, false),
                ("hr", false) => {
                    self.start(line, end, Kind::Rule);
                    self.finish();
                }
                ("img", false) => {
                    if let Some(path) = attribute(tag, "src") {
                        self.append(
                            Span {
                                text: attribute(tag, "alt").unwrap_or_default(),
                                style: self.style.clone(),
                                image: Some(path),
                            },
                            line,
                            end,
                        );
                    }
                }
                ("b" | "strong", false) => self.enter(|s| s.strong = true),
                ("i" | "em", false) => self.enter(|s| s.emphasis = true),
                ("del" | "s", false) => self.enter(|s| s.strike = true),
                ("kbd" | "code", false) => self.enter(|s| s.code = true),
                ("a", false) => self.enter(|s| s.link = attribute(tag, "href")),
                ("b" | "strong" | "i" | "em" | "del" | "s" | "kbd" | "code" | "a", true) => {
                    self.leave()
                }
                ("p" | "div" | "section" | "summary", _) if !self.in_table => self.finish(),
                _ => {}
            }
        }
        if !rest.trim().is_empty() {
            self.push(rest.trim_end_matches('\n'), line, end, false);
        }
    }
}

fn attribute(tag: &str, key: &str) -> Option<String> {
    static ATTR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\s([a-z-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap()
    });
    let m = ATTR
        .captures_iter(tag)
        .find(|m| m[1].eq_ignore_ascii_case(key))?;
    (2..=4).find_map(|i| m.get(i).map(|v| v.as_str().to_owned()))
}

pub(super) fn parse(source: &str, breaks: bool) -> Document {
    configured(source, breaks, true, false, "table")
}

pub(super) fn configured(
    source: &str,
    breaks: bool,
    linkify: bool,
    smart: bool,
    front: &str,
) -> Document {
    let lines = source
        .match_indices('\n')
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    let line_at = |at| lines.partition_point(|&i| i < at);
    let mut builder = Builder::default();
    builder.document.lines = lines.len() + 1;
    let mut options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    options.set(Options::ENABLE_SMART_PUNCTUATION, smart);
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        let line = line_at(range.start);
        let end = line_at(range.end.saturating_sub(1)).max(line);
        match event {
            Event::Start(Tag::MetadataBlock(_)) => {
                builder.start(line, end, Kind::Code("yaml".into()))
            }
            Event::End(TagEnd::MetadataBlock(_)) => {
                if front == "hide" {
                    builder.block = None;
                } else if front != "codeBlock"
                    && let Some(block) = builder.block.as_mut()
                    && let Some(table) = front::table(&block.text(), block.line + 1)
                {
                    block.kind = Kind::Table(table);
                    block.spans.clear();
                }
                builder.finish();
            }
            Event::Start(tag) => builder.tag(tag, line, end),
            Event::End(tag) => builder.end(tag, line, end),
            Event::Text(t) => builder.push(&t, line, end, false),
            Event::Code(t) => builder.push(&t, line, end, true),
            Event::HardBreak => builder.push("\n", line, end, false),
            Event::SoftBreak => builder.push(if breaks { "\n" } else { " " }, line, end, false),
            Event::Rule => {
                builder.start(line, end, Kind::Rule);
                builder.finish();
            }
            Event::Html(t) | Event::InlineHtml(t) => builder.html(&t, line, end),
            _ => {}
        }
    }
    builder.finish();
    if linkify {
        for block in &mut builder.document.blocks {
            if let Kind::Table(table) = &mut block.kind {
                for cell in table.rows.iter_mut().flatten() {
                    automatic_links(cell);
                }
            } else if !matches!(block.kind, Kind::Code(_)) {
                automatic_links(&mut block.spans);
            }
        }
    }
    builder.document
}
fn automatic_links(spans: &mut Spans) {
    static URL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(?:https?://|www\.)[^\s<>"']+"#).unwrap()
    });
    if !spans.iter().any(|s| URL.is_match(&s.text)) {
        return;
    }
    for span in std::mem::take(spans) {
        if span.style.code || span.style.link.is_some() || span.image.is_some() {
            spans.push(span);
            continue;
        }
        let mut cursor = 0;
        for m in URL.find_iter(&span.text) {
            let mut link = m
                .as_str()
                .trim_end_matches(['.', ',', ':', ';', '!', '?', ']', '}']);
            if link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
                link = &link[..link.len() - 1];
            }
            let address = if link.to_lowercase().starts_with("www.") {
                format!("https://{link}")
            } else {
                link.to_owned()
            };
            if !url::Url::parse(&address).is_ok_and(|url| url.has_host()) {
                continue;
            }
            if cursor < m.start() {
                spans.push(Span {
                    text: span.text[cursor..m.start()].into(),
                    style: span.style.clone(),
                    image: None,
                });
            }
            spans.push(Span {
                text: link.to_owned(),
                image: None,
                style: Style {
                    link: Some(address),
                    ..span.style.clone()
                },
            });
            cursor = m.start() + link.len();
        }
        if cursor < span.text.len() {
            spans.push(Span {
                text: span.text[cursor..].into(),
                ..span
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_keep_source_lines_and_stable_unique_fragments() {
        let doc = parse("# A *café*!\n\n## A café-1\n## A café\n## A café\n", false);
        let anchors: Vec<_> = doc
            .blocks
            .iter()
            .filter_map(|b| {
                let Kind::Heading(_, slug) = &b.kind else {
                    return None;
                };
                Some((b.line, slug.as_str()))
            })
            .collect();
        assert_eq!(
            anchors,
            [
                (0, "a-café"),
                (2, "a-café-1"),
                (3, "a-café-2"),
                (4, "a-café-3")
            ]
        );
        assert_eq!(doc.lines, 6);
    }

    #[test]
    fn front_matter_can_show_a_table_or_source_or_be_hidden() {
        let src = "---\nname: 'Sample title'\nitems:\n  - Rust\n  - Go\n---\n\n# Hello";
        let doc = parse(src, false);
        let Kind::Table(table) = &doc.blocks[0].kind else {
            panic!("Expected front matter")
        };
        assert!(table.front);
        assert_eq!(table.lines, [1, 2]);
        assert_eq!(table.rows[0][1][0].text, "Sample title");
        assert_eq!(table.rows[1][1][0].text, "•  Rust\n•  Go");
        let raw = configured(src, false, true, false, "codeBlock");
        assert!(matches!(&raw.blocks[0].kind, Kind::Code(lang) if lang == "yaml"));
        assert!(raw.blocks[0].text().contains("name: 'Sample title'"));
        let hidden = configured(src, false, true, false, "hide");
        assert_eq!(hidden.blocks.len(), 1);
        assert_eq!(hidden.blocks[0].line, 7);
        assert_eq!(hidden.blocks[0].text(), "Hello");
    }

    #[test]
    fn markdown_and_inline_html_images_keep_their_paths_and_links() {
        let doc = parse(
            "[![logo](a.png)](target.md) <img src=\"b.png\" alt=\"icon\" />\n",
            false,
        );
        let images: Vec<_> = doc
            .blocks
            .iter()
            .flat_map(|b| &b.spans)
            .filter(|s| s.image.is_some())
            .collect();
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].text, "logo");
        assert_eq!(images[0].image.as_deref(), Some("a.png"));
        assert_eq!(images[0].style.link.as_deref(), Some("target.md"));
        assert_eq!(images[1].text, "icon");
        assert_eq!(images[1].image.as_deref(), Some("b.png"));
        assert!(images[1].style.link.is_none());
    }

    #[test]
    fn autolinks_exclude_code_and_preserve_surrounding_punctuation() {
        let src = "Try www.example.org, (https://example.org/wiki/A_(B)).\n\u{60}https://example.org\u{60}\n\n~~~js\nhttps://example.org\n~~~\n";
        let doc = parse(src, true);
        let links: Vec<_> = doc
            .blocks
            .iter()
            .flat_map(|b| &b.spans)
            .filter_map(|s| s.style.link.as_deref())
            .collect();
        assert_eq!(
            links,
            ["https://www.example.org", "https://example.org/wiki/A_(B)"]
        );
        assert!(doc.blocks[0].text().contains(")).\n"));
        let plain = configured(src, false, false, false, "table");
        assert!(plain.blocks[0].text().contains(")). https://"));
        assert!(plain.blocks[0].spans.iter().all(|s| s.style.link.is_none()));
    }

    #[test]
    fn ignores_script_style_and_frame_contents_without_losing_visible_text() {
        let doc = parse(
            "<script>private()</script>\n\n<style>*{display:none}</style>\n\n<iframe>private</iframe>\n\nA <kbd>Ctrl</kbd> key.\n",
            false,
        );
        let visible = doc.blocks.iter().map(Block::text).collect::<String>();
        assert_eq!(visible, "A Ctrl key.");
        assert!(
            doc.blocks[0]
                .spans
                .iter()
                .any(|s| s.style.code && s.text == "Ctrl")
        );
    }

    #[test]
    fn lists_tables_and_code_keep_source_order() {
        let doc = parse(
            "9. One\n10. Two\n    - Nested\n\n|A|B|\n|:--|--:|\n|42|ok|\n\n~~~rust\nfn main() {}\n~~~",
            false,
        );
        assert_eq!(doc.blocks[0].marker.as_deref(), Some("9."));
        assert_eq!(doc.blocks[1].marker.as_deref(), Some("10."));
        assert_eq!(doc.blocks[2].indent, 2);
        let Kind::Table(t) = &doc.blocks[3].kind else {
            panic!("Expected table")
        };
        assert_eq!(t.lines, [4, 6]);
        assert_eq!(t.align, [Alignment::Left, Alignment::Right]);
        assert_eq!(t.rows[1][1][0].text, "ok");
        assert!(matches!(&doc.blocks[4].kind, Kind::Code(lang) if lang=="rust"));
        assert_eq!(doc.blocks[4].text(), "fn main() {}\n");
    }
}
