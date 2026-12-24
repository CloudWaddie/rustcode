//! Normalize JSON/JSONC and XML property-list grammars before registration.
//! Read the full rule tree, preserving includes, captures, backreferences,
//! nested repositories, injection selectors and begin/while rules.
use serde_json::{Map, Value};
use std::{collections::BTreeSet, sync::Arc};

pub(super) struct TextMateGrammar {
    pub scope_name: String,
    pub file_types: Vec<String>,
    pub dependencies: BTreeSet<String>,
    pub bytes: Arc<[u8]>,
}

fn plist(node: roxmltree::Node<'_, '_>, depth: usize) -> Option<Value> {
    if depth > 96 {
        return None;
    }
    let mut children = node.children().filter(|child| child.is_element());
    let content = || node.text().unwrap_or_default();
    match node.tag_name().name() {
        "plist" => plist(children.next()?, depth + 1),
        "array" => children
            .map(|item| plist(item, depth + 1))
            .collect::<Option<Vec<_>>>()
            .map(Value::Array),
        "dict" => {
            let mut map = Map::new();
            while let Some(key) = children.next() {
                if !key.has_tag_name("key") {
                    return None;
                }
                let value = plist(children.next()?, depth + 1)?;
                map.insert(key.text()?.into(), value);
            }
            Some(Value::Object(map))
        }
        "string" | "data" | "date" => Some(Value::String(
            node.children()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect(),
        )),
        "integer" => content().trim().parse::<i64>().ok().map(Value::from),
        "real" => content().trim().parse::<f64>().ok().map(Value::from),
        "true" => Some(true.into()),
        "false" => Some(false.into()),
        _ => None,
    }
}
fn parse(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with('<') {
        return serde_json::from_slice(&irosashi::jsonc_to_json(text.as_bytes())).ok();
    }
    // Standard .tmLanguage files declare the Apple plist DTD. Skip that
    // declaration rather than loading a DTD or enabling entity resolution.
    let stripped;
    let xml = if let Some(start) = text.find("<!DOCTYPE") {
        let end = start + text[start..].find('>')?;
        let decl = &text[start..end];
        if !decl.starts_with("<!DOCTYPE plist") || decl[1..].contains(['[', '<']) {
            return None;
        }
        stripped = format!("{}{}", &text[..start], &text[end + 1..]);
        &stripped
    } else {
        text
    };
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 300_000,
            ..Default::default()
        },
    )
    .ok()?;
    plist(doc.root_element(), 0)
}
fn includes(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            if let Some(name) = map.get("include").and_then(Value::as_str)
                && let Some(target) = name.split('#').next()
                && !target.is_empty()
                && !target.starts_with('$')
                && target.len() < 256
                && out.len() < 512
            {
                out.insert(target.into());
            }
            for child in map.values() {
                includes(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                includes(child, out);
            }
        }
        _ => {}
    }
}
impl TextMateGrammar {
    pub fn read(text: &str, scope: &str, targets: &[String]) -> Option<Self> {
        let mut value = parse(text)?;
        if !value.is_object() {
            return None;
        }
        if !scope.is_empty() {
            value["scopeName"] = scope.into();
        }
        let scope_name = value["scopeName"].as_str()?.to_owned();
        if scope_name.is_empty()
            || scope_name.len() > 256
            || scope_name.chars().any(char::is_control)
        {
            return None;
        }
        if !targets.is_empty() {
            value["injectTo"] = serde_json::json!(targets);
        }
        // A top-level self include re-enters the very same list at the
        // same position. Drop only this no-op cycle. Nested $self rules
        // (e.g. the body of an interpolation) must remain recursive.
        if let Some(patterns) = value.get_mut("patterns").and_then(Value::as_array_mut) {
            patterns.retain(|rule| rule.get("include").and_then(Value::as_str) != Some("$self"));
        }
        let file_types: Vec<_> = value["fileTypes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| s.trim_start_matches('.').to_lowercase())
            .filter(|s| !s.is_empty() && s.len() < 128)
            .take(512)
            .collect();
        value["fileTypes"] = serde_json::json!(file_types);
        let mut dependencies = BTreeSet::new();
        includes(&value, &mut dependencies);
        let bytes = serde_json::to_vec(&value).ok()?.into();
        Some(Self {
            scope_name,
            file_types,
            dependencies,
            bytes,
        })
    }
    #[cfg(test)]
    pub fn from_json(text: &str) -> Option<Self> {
        Self::read(text, "", &[])
    }
    #[cfg(test)]
    pub fn tokenize_line(&self, line: &str) -> Vec<(usize, usize, String)> {
        let engine = irosashi::HighlighterBuilder::without_bundled_assets()
            .grammar("test", self.bytes.clone())
            .unwrap()
            .build()
            .unwrap();
        let mut session = engine.session("test").unwrap();
        let result =
            session.tokenize_line(line, &session.initial_state(), true, Default::default());
        result
            .tokens
            .iter()
            .filter_map(|token| {
                let scopes = session.scope_names(token.scopes);
                (scopes.len() > 1)
                    .then(|| (token.start, token.end, scopes.last().unwrap().to_string()))
            })
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xml_grammars_accept_plist_doctype_and_preserve_entities_and_captures() {
        let grammar=TextMateGrammar::read(r#"<?xml version="1.0"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>scopeName</key><string>source.xmltest</string>
<key>fileTypes</key><array><string>.XTest</string></array>
<key>patterns</key><array><dict>
<key>match</key><string>(&lt;)([a-z]+)(&gt;)</string><key>captures</key><dict><key>2</key><dict>
<key>name</key><string>entity.name.tag</string></dict></dict></dict>
</array></dict></plist>"#,"",&[]).unwrap();
        assert_eq!(grammar.file_types, ["xtest"]);
        assert_eq!(
            grammar.tokenize_line("🌼 <tag>"),
            [(6, 9, "entity.name.tag".into())]
        );
        assert!(
            TextMateGrammar::read(
                r#"<!DOCTYPE plist [<!ENTITY anything "bad">]><plist><dict/></plist>"#,
                "bad",
                &[]
            )
            .is_none()
        );
    }
    #[test]
    fn jsonc_includes_and_oniguruma_lookbehind() {
        let grammar = TextMateGrammar::read(
            r##"{ // comments and trailing commas
          "patterns":[{"include":"#word"},{"include":"source.peer#numbers"},{"include":"$self"},],
          "repository":{"word":{"name":"keyword.demo","match":"(?<=:)\\w+(?=!)"}},
        }"##,
            "source.demo",
            &[],
        )
        .unwrap();
        assert_eq!(grammar.dependencies, BTreeSet::from(["source.peer".into()]));
        assert_eq!(
            grammar.tokenize_line("idle foo:active!"),
            [(9, 15, "keyword.demo".into())]
        );
    }
}
