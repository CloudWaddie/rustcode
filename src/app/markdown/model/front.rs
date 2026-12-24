//! Read front matter from the existing YAML syntax tree. No object decoding,
//! arbitrary tags, references or alias expansion are needed to display it.
use super::*;
use crate::app::syntax;
use tree_sitter::Node;

fn strip(text: &str) -> String {
    let text = text.trim();
    if text.starts_with('"') && text.ends_with('"') {
        if let Ok(s) = serde_json::from_str::<String>(text) {
            return s;
        }
    } else if let Some(s) = text.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return s.replace("''", "'");
    }
    text.into()
}
fn value(source: &str, node: Node<'_>) -> String {
    let mut inner = node;
    if matches!(node.kind(), "block_node" | "flow_node")
        && let Some(first) = node.named_child(0)
    {
        inner = first;
    }
    if matches!(inner.kind(), "block_sequence" | "flow_sequence") {
        let mut cursor = inner.walk();
        inner
            .named_children(&mut cursor)
            .filter(|n| n.kind() != "comment")
            .map(|item| {
                let raw = &source[item.byte_range()];
                let v = if item.kind() == "block_sequence_item" {
                    raw.trim_start_matches('-')
                } else {
                    raw
                };
                format!("•  {}", strip(v))
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        strip(&source[node.byte_range()])
    }
}
fn cell(text: String) -> Spans {
    vec![Span {
        text,
        style: Style::default(),
        image: None,
    }]
}

pub(super) fn table(source: &str, line: usize) -> Option<Table> {
    let tree = syntax::parse_tree(source, "yaml", None, std::time::Instant::now())?;
    let mut node = tree.root_node();
    if node.has_error() {
        return None;
    }
    while node.kind() != "block_mapping" {
        if !matches!(node.kind(), "stream" | "document" | "block_node") {
            return None;
        }
        let mut cursor = node.walk();
        node = node
            .named_children(&mut cursor)
            .find(|n| n.kind() != "comment")?;
    }
    let mut output = Table {
        align: vec![Alignment::Left; 2],
        front: true,
        lines: Vec::new(),
        rows: Vec::new(),
    };
    let mut cursor = node.walk();
    for pair in node
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "block_mapping_pair")
    {
        let key = pair.child_by_field_name("key")?;
        let val = pair
            .child_by_field_name("value")
            .map(|v| value(source, v))
            .unwrap_or_default();
        output.lines.push(line + pair.start_position().row);
        output
            .rows
            .push(vec![cell(strip(&source[key.byte_range()])), cell(val)]);
    }
    (!output.rows.is_empty()).then_some(output)
}
