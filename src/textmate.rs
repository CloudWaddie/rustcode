use egui::Color32;
use regex::Regex;
use serde_json::Value;
mod registry;
pub use registry::*;

#[derive(Clone, Debug)]
pub struct TmRule {
    pub regex: Regex,
    pub scope: String,
}

#[derive(Clone, Debug)]
pub struct TextMateGrammar {
    pub scope_name: String,
    pub file_types: Vec<String>,
    pub rules: Vec<TmRule>,
}

impl TextMateGrammar {
    pub fn from_json(text: &str) -> Option<Self> {
        let val: Value = serde_json::from_str(text).ok()?;
        let scope_name = val.get("scopeName").and_then(Value::as_str)?.to_string();
        let file_types = val
            .get("fileTypes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim_start_matches('.').to_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        let mut rules = Vec::new();
        let repo = val.get("repository").and_then(Value::as_object);
        let mut visited = std::collections::HashSet::new();
        if let Some(patterns) = val.get("patterns").and_then(Value::as_array) {
            Self::collect_patterns(patterns, repo, &mut visited, &mut rules);
        }
        Some(Self {
            scope_name,
            file_types,
            rules,
        })
    }

    fn collect_patterns(
        patterns: &[Value],
        repo: Option<&serde_json::Map<String, Value>>,
        visited: &mut std::collections::HashSet<String>,
        out: &mut Vec<TmRule>,
    ) {
        for pat in patterns {
            if out.len() >= 128 || visited.len() >= 128 {
                return;
            }
            if let Some(inc) = pat.get("include").and_then(Value::as_str) {
                if let Some(key) = inc.strip_prefix('#') {
                    if visited.insert(key.to_string()) {
                        if let Some(entry) = repo.and_then(|r| r.get(key)) {
                            if let Some(m) = entry.get("match").and_then(Value::as_str) {
                                Self::push_rule(m, entry.get("name").and_then(Value::as_str), out);
                            }
                            if let Some(sub) = entry.get("patterns").and_then(Value::as_array) {
                                Self::collect_patterns(sub, repo, visited, out);
                            }
                        }
                    }
                }
                continue;
            }
            if let Some(m) = pat.get("match").and_then(Value::as_str) {
                Self::push_rule(m, pat.get("name").and_then(Value::as_str), out);
            } else if let Some(b) = pat.get("begin").and_then(Value::as_str) {
                if let Some(e) = pat.get("end").and_then(Value::as_str) {
                    let combined = format!("{b}[^\\n]*?{e}");
                    Self::push_rule(&combined, pat.get("name").and_then(Value::as_str), out);
                }
            }
            if let Some(sub) = pat.get("patterns").and_then(Value::as_array) {
                Self::collect_patterns(sub, repo, visited, out);
            }
        }
    }

    fn push_rule(pattern: &str, name: Option<&str>, out: &mut Vec<TmRule>) {
        let Some(scope) = name else {
            return;
        };
        if pattern.len() <= 8192
            && scope.len() <= 256
            && let Ok(re) = regex::RegexBuilder::new(pattern)
                .size_limit(512 * 1024)
                .build()
        {
            out.push(TmRule {
                regex: re,
                scope: scope.to_string(),
            });
        }
    }

    pub fn tokenize_line(&self, line: &str) -> Vec<(usize, usize, String)> {
        let mut spans: Vec<(usize, usize, String)> = Vec::new();
        for rule in &self.rules {
            for m in rule
                .regex
                .find_iter(line)
                .take(4096usize.saturating_sub(spans.len()))
            {
                if m.start() < m.end() {
                    spans.push((m.start(), m.end(), rule.scope.clone()));
                }
            }
        }
        spans.sort_by_key(|(s, e, _)| (*s, std::cmp::Reverse(*e)));
        let mut out = Vec::new();
        let mut cursor = 0usize;
        for (s, e, scope) in spans {
            if s >= cursor {
                out.push((s, e, scope));
                cursor = e;
            }
        }
        out
    }
}

pub fn scope_color(scope: &str) -> Color32 {
    if let Some(color) = crate::theme::token_color(scope) {
        return color;
    }
    if scope.starts_with("comment") {
        crate::theme::SYN_COMMENT()
    } else if scope.starts_with("string") {
        crate::theme::SYN_STRING()
    } else if scope.starts_with("keyword.control") {
        crate::theme::SYN_CONTROL()
    } else if scope.starts_with("keyword") || scope.starts_with("storage") {
        crate::theme::SYN_KEYWORD()
    } else if scope.starts_with("constant.numeric") {
        crate::theme::SYN_NUMBER()
    } else if scope.starts_with("entity.name.function") || scope.starts_with("support.function") {
        crate::theme::SYN_FUNCTION()
    } else if scope.starts_with("entity.name.type")
        || scope.starts_with("entity.name.class")
        || scope.starts_with("support.type")
    {
        crate::theme::SYN_TYPE()
    } else if scope.starts_with("variable") {
        crate::theme::SYN_VARIABLE()
    } else if scope.starts_with("punctuation") || scope.starts_with("keyword.operator") {
        crate::theme::SYN_OPERATOR()
    } else {
        crate::theme::EDITOR_FG()
    }
}

pub fn tokenize_with_global(text: &str, ext: &str) -> Option<Vec<(usize, usize, Color32)>> {
    registry::with_grammar(ext, |grammar| {
        let mut out = Vec::new();
        let mut offset = 0usize;
        let start = std::time::Instant::now();
        for line in text.split_inclusive('\n') {
            if out.len() > 32768 || start.elapsed() > std::time::Duration::from_millis(80) {
                break;
            }
            if line.len() > 8192 {
                offset += line.len();
                continue;
            }
            for (s, e, scope) in grammar.tokenize_line(line) {
                out.push((offset + s, offset + e, scope_color(&scope)));
            }
            offset += line.len();
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_tokenizes_tmlanguage_json() {
        let json = r##"{
            "scopeName": "source.demo",
            "fileTypes": ["demo"],
            "patterns": [
                { "include": "#comments" },
                { "name": "keyword.control.demo", "match": "\\b(if|else|return)\\b" },
                { "name": "constant.numeric.demo", "match": "\\b[0-9]+\\b" },
                { "name": "string.quoted.double.demo", "begin": "\"", "end": "\"" }
            ],
            "repository": {
                "comments": {
                    "name": "comment.line.double-slash.demo",
                    "match": "//.*$"
                }
            }
        }"##;
        let g = TextMateGrammar::from_json(json).expect("parse grammar");
        let tokens = g.tokenize_line("if x == 42 return \"ok\" // done");
        assert!(
            tokens
                .iter()
                .any(|(_, _, s)| s.starts_with("keyword.control"))
        );
        assert!(
            tokens
                .iter()
                .any(|(_, _, s)| s.starts_with("constant.numeric"))
        );
        assert!(
            tokens
                .iter()
                .any(|(_, _, s)| s.starts_with("string.quoted"))
        );
        assert!(tokens.iter().any(|(_, _, s)| s.starts_with("comment.line")));
    }
}
