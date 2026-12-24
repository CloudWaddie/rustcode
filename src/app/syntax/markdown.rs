use super::*;
use std::sync::LazyLock;

pub(super) fn paint(p: &mut Painter<'_>) {
    let mut offset = 0;
    let mut fence: Option<(u8, usize, usize, &str)> = None;
    let mut headings: Vec<(usize, usize)> = Vec::new();
    for line in p.source.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let content = line.trim_end_matches('\n');
        let trimmed = content.trim_start();
        let marker = trimmed.as_bytes().first().copied().unwrap_or(b' ');
        let count = trimmed.bytes().take_while(|c| *c == marker).count();
        if let Some((ch, size, code, lang)) = fence {
            if marker == ch && count >= size && trimmed[count..].trim().is_empty() {
                block(p, code..start, lang);
                p.span(start..offset, Role::Text);
                fence = None;
            }
            continue;
        }
        if matches!(marker, b'\x60' | b'~') && count >= 3 {
            fence = Some((
                marker,
                count,
                offset,
                trimmed[count..].split_whitespace().next().unwrap_or(""),
            ));
            p.span(start..offset, Role::Text);
            continue;
        }
        let heading = marker == b'#'
            && (1..=6).contains(&count)
            && (trimmed.len() == count || trimmed[count..].starts_with(char::is_whitespace));
        if heading {
            while let Some(&(level, from)) = headings.last()
                && level >= count
            {
                p.scope(from, start);
                headings.pop();
            }
            headings.push((count, start));
        }
        inline(p, start, content, heading);
        p.append(offset, p.style.palette.editor_fg);
    }
    if let Some((_, _, code, lang)) = fence {
        block(p, code..offset, lang);
    }
    for (_, start) in headings {
        p.scope(start, offset);
    }
}

fn block(p: &mut Painter<'_>, range: Range<usize>, lang: &str) {
    let code = &p.source[range.clone()];
    let ext = lang.to_ascii_lowercase();
    if let Some(tree) = grammar::parse(code, &ext, None, p.started) {
        p.stack.clear();
        grammar::paint(p, &ext, &tree, range.start);
        p.stack.clear();
    }
    p.append(range.end, p.style.palette.editor_fg);
}

fn inline(p: &mut Painter<'_>, offset: usize, line: &str, heading: bool) {
    static LITERALS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\x60[^\x60]+\x60|\]\(([^)]+)\)").unwrap());
    static LIST: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^\s*([-+*>]|\d+[.)])\s").unwrap());
    if line.len() > 10_000 {
        p.append(offset + line.len(), p.style.palette.editor_fg);
        return;
    }
    let mut edges = vec![0, line.len()];
    let list = LIST
        .captures(line)
        .and_then(|caps| caps.get(1))
        .map(|m| m.range());
    if let Some(marker) = &list {
        edges.extend([marker.start, marker.end]);
    }
    let literals: Vec<_> = LITERALS
        .captures_iter(line)
        .map(|caps| {
            let url = caps.get(1);
            let span = url.unwrap_or_else(|| caps.get(0).unwrap()).range();
            edges.extend([span.start, span.end]);
            (span, url.is_some())
        })
        .collect();
    let inline = markdown_inline_spans(line);
    for &(start, end, ..) in &inline {
        edges.extend([start, end]);
    }
    edges.sort_unstable();
    edges.dedup();
    let mut active = Vec::new();
    let mut spans = inline.iter().peekable();
    let mut literal = 0;
    for pair in edges.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        while let Some(&&(start, end, bold, italics, strike)) = spans.peek()
            && start <= a
        {
            active.push((end, bold, italics, strike));
            spans.next();
        }
        active.retain(|&(end, ..)| end > a);
        let (_, bold, italic, strike) = active.last().copied().unwrap_or_default();
        while literal < literals.len() && literals[literal].0.end <= a {
            literal += 1;
        }
        let literal = literals
            .get(literal)
            .filter(|(span, _)| span.contains(&a))
            .map(|(_, link)| *link);
        let code = literal == Some(false);
        let color = if code || heading {
            p.style.palette.syn_md_heading
        } else if list.as_ref().is_some_and(|r| r.contains(&a)) {
            p.colors.get(Role::Selector)
        } else if line.trim_start().starts_with('>') {
            p.colors.get(Role::StringKey)
        } else {
            p.style.palette.editor_fg
        };
        let font = if heading || bold && !code {
            editor_mono_bold()
        } else {
            p.style.font.clone()
        };
        p.output.job.sections.push(LayoutSection {
            leading_space: 0.,
            wrap_indent: 0.,
            byte_range: ByteIndex(offset + a)..ByteIndex(offset + b),
            format: TextFormat {
                font_id: font,
                line_height: Some(p.style.height),
                color,
                italics: italic && !code,
                underline: if literal == Some(true) {
                    Stroke::new(1., color)
                } else {
                    Stroke::NONE
                },
                strikethrough: if strike && !code {
                    Stroke::new(1., color)
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            },
        });
        p.cursor = offset + b;
    }
}
