//! Declarative contributions from contributes.languages[].configuration.
//! Configurations are data. No JavaScript runs to register these rules.
use regex::{Regex, RegexBuilder};
use serde_json::Value;

pub(super) fn pattern(v: &Value) -> Option<Regex> {
    let flags = v["flags"].as_str().unwrap_or_default();
    let source = v.as_str().or_else(|| v["pattern"].as_str())?;
    if source.is_empty() || source.len() > 4096 {
        return None;
    }
    RegexBuilder::new(source)
        .case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .size_limit(1 << 19)
        .dfa_size_limit(1 << 19)
        .build()
        .ok()
}

fn delimiter(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains(['\0', '\n', '\r']))
}

#[derive(Clone, Debug)]
pub struct Pair {
    pub open: String,
    pub close: String,
    pub in_comment: bool,
    pub in_string: bool,
}
impl Pair {
    fn parse(value: &Value) -> Option<Self> {
        let open = delimiter(&value[0]).or_else(|| delimiter(&value["open"]))?;
        let close = delimiter(&value[1]).or_else(|| delimiter(&value["close"]))?;
        let allowed = |kind: &str| {
            !value["notIn"]
                .as_array()
                .is_some_and(|list| list.iter().any(|s| s == kind))
        };
        Some(Self {
            open: open.into(),
            close: close.into(),
            in_comment: allowed("comment"),
            in_string: allowed("string") && allowed("regex"),
        })
    }
    pub fn before(&self, ch: char, left: &str) -> bool {
        self.open
            .strip_suffix(ch)
            .is_some_and(|prefix| left.ends_with(prefix))
    }
}
fn pairs(v: &Value) -> Option<Vec<Pair>> {
    let mut list = v
        .as_array()?
        .iter()
        .take(256)
        .filter_map(Pair::parse)
        .collect::<Vec<_>>();
    list.sort_by_key(|pair| std::cmp::Reverse(pair.open.len()));
    Some(list)
}

#[derive(Default, Debug)]
pub struct Comment {
    pub line: Option<String>,
    pub block: Option<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Indent {
    None,
    Indent,
    Outdent,
    IndentOutdent,
}

#[derive(Debug)]
pub struct Action {
    pub indent: Indent,
    pub append: String,
    pub remove: usize,
}
#[derive(Debug)]
struct Enter {
    before: Regex,
    after: Option<Regex>,
    previous: Option<Regex>,
    action: Action,
}
impl Enter {
    fn parse(rule: &Value) -> Option<Self> {
        let action = &rule["action"];
        let indent = match action["indent"].as_str()? {
            "none" => Indent::None,
            "indent" => Indent::Indent,
            "outdent" => Indent::Outdent,
            "indentOutdent" => Indent::IndentOutdent,
            _ => return None,
        };
        let optional = |name: &str| match rule.get(name) {
            Some(v) => pattern(v).map(Some),
            None => Some(None),
        };
        Some(Self {
            before: pattern(&rule["beforeText"])?,
            after: optional("afterText")?,
            previous: optional("previousLineText")?,
            action: Action {
                indent,
                append: delimiter(&action["appendText"]).unwrap_or_default().into(),
                remove: action["removeText"].as_u64().unwrap_or_default().min(1024) as usize,
            },
        })
    }
}
#[derive(Default, Debug)]
pub struct Configuration {
    pub comments: Option<Comment>,
    pub brackets: Option<Vec<Pair>>,
    pub closing: Option<Vec<Pair>>,
    pub surround: Option<Vec<Pair>>,
    pub before: Option<String>,
    pub increase: Option<Regex>,
    pub decrease: Option<Regex>,
    pub next: Option<Regex>,
    pub unindented: Option<Regex>,
    enter: Vec<Enter>,
}

impl Configuration {
    pub(crate) fn merge(&mut self, raw: &str) -> Option<()> {
        let v: Value = serde_json::from_slice(&irosashi::jsonc_to_json(
            raw.trim_start_matches('\u{feff}').as_bytes(),
        ))
        .ok()?;
        if !v.is_object() {
            return None;
        }
        if let Some(comments) = v.get("comments").filter(|v| v.is_object()) {
            let line = &comments["lineComment"];
            self.comments = Some(Comment {
                line: delimiter(line)
                    .or_else(|| delimiter(&line["comment"]))
                    .map(str::to_owned),
                block: Pair::parse(&comments["blockComment"]).map(|p| (p.open, p.close)),
            });
        }
        if let Some(list) = pairs(&v["brackets"]) {
            self.brackets = Some(list);
        }
        if let Some(list) = pairs(&v["autoClosingPairs"]) {
            self.closing = Some(list);
        }
        if let Some(list) = pairs(&v["surroundingPairs"]) {
            self.surround = Some(list);
        }
        if let Some(before) = v["autoCloseBefore"].as_str().filter(|v| v.len() <= 1024) {
            self.before = Some(before.into());
        }
        if let Some(rules) = v.get("indentationRules") {
            self.increase = pattern(&rules["increaseIndentPattern"]);
            self.decrease = pattern(&rules["decreaseIndentPattern"]);
            self.next = pattern(&rules["indentNextLinePattern"]);
            self.unindented = pattern(&rules["unIndentedLinePattern"]);
        }
        if let Some(rules) = v["onEnterRules"].as_array() {
            self.enter = rules.iter().take(128).filter_map(Enter::parse).collect();
        }
        Some(())
    }
    pub fn automatic(&self) -> Option<&[Pair]> {
        self.closing.as_deref().or(self.brackets.as_deref())
    }
    pub fn surrounding(&self) -> Option<&[Pair]> {
        self.surround.as_deref().or_else(|| self.automatic())
    }
    pub fn enter(&self, before: &str, after: &str, previous: &str) -> Option<&Action> {
        self.enter
            .iter()
            .find(|rule| {
                rule.before.is_match(before)
                    && rule.after.as_ref().is_none_or(|r| r.is_match(after))
                    && rule.previous.as_ref().is_none_or(|r| r.is_match(previous))
            })
            .map(|rule| &rule.action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_configuration_handles_comments_objects_flags_and_ordered_pairs() {
        let mut c = Configuration::default();
        c.merge(r##"{ // a data-only contribution
            "brackets":[["<",">"], ["<<",">>"], {"open":"x"}, ["","y"]],
            "comments":{"lineComment":{"comment":"#"},"blockComment":["(*","*)"]},
            "onEnterRules":[
                {"beforeText":".","afterText":"[","action":{"indent":"outdent"}},
                {"beforeText":{"pattern":"^foo","flags":"i"},"action":{"indent":"indent","appendText":"* "}},
            ]
        }"##).unwrap();
        assert_eq!(c.comments.as_ref().unwrap().line.as_deref(), Some("#"));
        let pairs = c.automatic().unwrap();
        assert_eq!(pairs.len(), 2);
        assert!(pairs[0].before('<', "<") && !pairs[0].before('<', ""));
        assert_eq!(c.enter("Foo", "", "").unwrap().indent, Indent::Indent);
        assert!(c.enter("Other", "", "").is_none());
        c.merge(r#"{"autoClosingPairs":[]}"#).unwrap();
        assert!(c.automatic().unwrap().is_empty());
        assert!(c.comments.is_some());
    }
}
