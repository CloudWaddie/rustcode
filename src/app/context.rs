//! VS Code context expressions are data, not JavaScript. Parse contributions
//! once, then evaluate them against the active view and item on each use.
use super::*;
use serde_json::Value;
use std::borrow::Cow;

pub(super) type Keys = HashMap<String, Value>;

pub(super) fn set_resource(keys: &mut Keys, path: &Path) {
    keys.insert("resourceScheme".into(), Value::from("file"));
    keys.insert(
        "resource".into(),
        Value::from(
            url::Url::from_file_path(path)
                .map(|u| u.to_string())
                .unwrap_or_default(),
        ),
    );
    keys.insert(
        "resourcePath".into(),
        Value::from(path.to_string_lossy().as_ref()),
    );
    keys.insert(
        "resourceDirname".into(),
        Value::from(
            path.parent()
                .unwrap_or(Path::new(""))
                .to_string_lossy()
                .as_ref(),
        ),
    );
    keys.insert(
        "resourceFilename".into(),
        Value::from(
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref(),
        ),
    );
    keys.insert(
        "resourceExtname".into(),
        Value::from(
            path.extension()
                .map(|ext| format!(".{}", ext.to_string_lossy()))
                .unwrap_or_default(),
        ),
    );
}

#[derive(Clone)]
pub(super) enum When {
    Constant(bool),
    Key(String),
    Not(Box<Self>),
    Any(Vec<Self>),
    All(Vec<Self>),
    Equals(String, String),
    Pattern(String, regex::Regex),
    In(String, String),
    Number(String, std::cmp::Ordering, bool, f64),
}

fn scalar(value: &Value) -> Option<Cow<'_, str>> {
    match value {
        Value::String(v) => Some(Cow::Borrowed(v)),
        Value::Bool(_) | Value::Number(_) => Some(Cow::Owned(value.to_string())),
        _ => None,
    }
}
impl When {
    pub fn parse(text: &str) -> Self {
        if text.trim().is_empty() {
            return Self::Constant(true);
        }
        if text.len() > 8192 {
            return Self::Constant(false);
        }
        let mut p = Parser(text);
        match p.any(0) {
            Some(expr) if p.0.trim().is_empty() => expr,
            _ => Self::Constant(false),
        }
    }
    fn not(self) -> Self {
        Self::Not(Box::new(self))
    }
    pub fn matches(&self, keys: &Keys) -> bool {
        let get = |key: &str| keys.get(key).unwrap_or(&Value::Null);
        match self {
            Self::Constant(v) => *v,
            Self::Key(k) => match get(k) {
                Value::Bool(b) => *b,
                Value::String(s) => !s.is_empty(),
                Value::Number(n) => n.as_f64() != Some(0.),
                Value::Null => false,
                _ => true,
            },
            Self::Not(expr) => !expr.matches(keys),
            Self::Any(args) => args.iter().any(|e| e.matches(keys)),
            Self::All(args) => args.iter().all(|e| e.matches(keys)),
            Self::Equals(key, value) => scalar(get(key)).as_deref() == Some(value.as_str()),
            Self::Pattern(key, re) => scalar(get(key)).is_some_and(|v| re.is_match(&v)),
            Self::In(key, other) => match get(other) {
                Value::Array(items) => items.contains(get(key)),
                Value::Object(values) => get(key).as_str().is_some_and(|s| values.contains_key(s)),
                _ => false,
            },
            Self::Number(key, ordering, equal, n) => {
                let value = get(key);
                value
                    .as_f64()
                    .or_else(|| value.as_str()?.parse::<f64>().ok())
                    .is_some_and(|v| v.partial_cmp(n) == Some(*ordering) || (*equal && v == *n))
            }
        }
    }
}
struct Parser<'a>(&'a str);
impl<'a> Parser<'a> {
    fn eat(&mut self, token: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn word(&mut self) -> Option<&'a str> {
        self.0 = self.0.trim_start();
        let index = self
            .0
            .find(|c: char| c.is_whitespace() || "()&|!=<>".contains(c))
            .unwrap_or(self.0.len());
        if index == 0 {
            return None;
        }
        let (token, rest) = self.0.split_at(index);
        self.0 = rest;
        Some(token)
    }
    fn quoted(&mut self, end: char) -> Option<String> {
        let mut text = String::new();
        let mut chars = self.0.chars();
        while let Some(c) = chars.next() {
            if c == end {
                self.0 = chars.as_str();
                return Some(text);
            }
            if c == '\\' {
                let escaped = chars.next()?;
                if escaped != end && (end == '/' || escaped != '\\') {
                    text.push(c);
                }
                text.push(escaped);
            } else {
                text.push(c);
            }
        }
        None
    }
    fn value(&mut self) -> Option<String> {
        if self.eat("'") {
            self.quoted('\'')
        } else if self.eat("\"") {
            self.quoted('"')
        } else {
            Some(self.word()?.to_owned())
        }
    }
    fn any(&mut self, depth: u8) -> Option<When> {
        let first = self.all(depth)?;
        if !self.eat("||") {
            return Some(first);
        }
        let mut args = vec![first];
        loop {
            args.push(self.all(depth)?);
            if !self.eat("||") {
                break;
            }
        }
        Some(When::Any(args))
    }
    fn all(&mut self, depth: u8) -> Option<When> {
        let first = self.one(depth)?;
        if !self.eat("&&") {
            return Some(first);
        }
        let mut args = vec![first];
        loop {
            args.push(self.one(depth)?);
            if !self.eat("&&") {
                break;
            }
        }
        Some(When::All(args))
    }
    fn one(&mut self, depth: u8) -> Option<When> {
        if depth > 32 {
            return None;
        }
        if self.eat("!") {
            return Some(self.one(depth + 1)?.not());
        }
        if self.eat("(") {
            let expr = self.any(depth + 1)?;
            return self.eat(")").then_some(expr);
        }
        let name = self.word()?.to_owned();
        if self.eat("===") || self.eat("==") {
            return Some(When::Equals(name, self.value()?));
        }
        if self.eat("!==") || self.eat("!=") {
            return Some(When::Equals(name, self.value()?).not());
        }
        if self.eat("=~") {
            if !self.eat("/") {
                return None;
            }
            let pattern = self.quoted('/')?;
            let flags = self
                .0
                .bytes()
                .take_while(|c| c.is_ascii_alphabetic())
                .count();
            let (opts, rest) = self.0.split_at(flags);
            self.0 = rest;
            let regex = RegexBuilder::new(&pattern)
                .case_insensitive(opts.contains('i'))
                .multi_line(opts.contains('m'))
                .dot_matches_new_line(opts.contains('s'))
                .size_limit(1024 * 1024)
                .dfa_size_limit(2 * 1024 * 1024)
                .build()
                .ok()?;
            return Some(When::Pattern(name, regex));
        }
        for (op, ordering) in [
            ("<", std::cmp::Ordering::Less),
            (">", std::cmp::Ordering::Greater),
        ] {
            if self.eat(op) {
                let equal = self.eat("=");
                let n = self.value()?.parse::<f64>().ok()?;
                return n
                    .is_finite()
                    .then_some(When::Number(name, ordering, equal, n));
            }
        }
        let neg = self.eat("not ");
        if self.eat("in ") {
            let val = When::In(name, self.word()?.to_owned());
            return Some(if neg { val.not() } else { val });
        }
        if neg {
            return None;
        }
        Some(match name.as_str() {
            "true" => When::Constant(true),
            "false" => When::Constant(false),
            _ => When::Key(name),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn menus_and_keybindings_share_grouping_literals_and_regular_expressions() {
        let keys: Keys = serde_json::from_value(json!({
            "view":"records", "viewItem":"File 1", "enabled":true,"n":2,
            "resourcePath":"src/a.RS","many":["records","tasks"],"known":{"records":0}
        }))
        .unwrap();
        for input in [
            "view == records && viewItem == 'File 1'",
            "!missing && (view !== task || !enabled)",
            "view in many && view in known",
            "viewItem not in known && n>=2 && n < 3",
            "resourcePath =~ /src\\/.*\\.rs$/i",
            "view == tasks || enabled && viewItem",
            "!(!enabled || n > 2)",
        ] {
            assert!(When::parse(input).matches(&keys), "{input}");
        }
        for input in [
            "viewItem == 'File 1' && !enabled",
            "missing || !(view == records)",
            "(enabled",
            "enabled ||",
            "resourcePath =~ /[/",
            "enabled && true extra",
            "viewItem in many",
        ] {
            assert!(!When::parse(input).matches(&keys), "{input}");
        }
        assert!(!When::parse(&"!".repeat(8000)).matches(&keys));
    }
}
