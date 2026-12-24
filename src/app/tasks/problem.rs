//! Consume PTY bytes before the terminal wraps or drops them. In particular,
//! a diagnostic can span two reads, contain color escapes, or scroll offscreen.
use super::*;
use catalog::{one_or_many, text};
use regex::Regex;
use std::sync::LazyLock;

type Diagnostic = (usize, usize, usize, usize, String, u64);
type Issues = HashMap<PathBuf, Vec<Diagnostic>>;
static ESC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))").unwrap()
});
static GCC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(.+?):(\d+):(\d+):\s*(fatal error|error|warning|note|info)(?:\s+([^: ]+))?:\s*(.*)$",
    )
    .unwrap()
});
static TSC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(.+)\((\d+),(\d+)\):\s*(?:fatal )?(error|warning|note|info)\s*([^:]*):\s*(.*)$",
    )
    .unwrap()
});
static RUST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-->\s+(.+):(\d+):(\d+)$").unwrap());
static LINT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+):(\d+)\s+(error|warning)\s+(.+)$").unwrap());
static TS_PRETTY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(.+?):(\d+):(\d+)\s*-\s*(error|warning)\s*([^:]+):\s*(.*)$").unwrap()
});

#[derive(Default, Clone)]
struct Captured {
    file: String,
    line: usize,
    col: usize,
    end: usize,
    end_col: usize,
    severity: String,
    message: String,
    code: String,
}
fn number(c: &regex::Captures, i: usize) -> usize {
    c.get(i)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or_default()
}
struct Pattern {
    regex: Regex,
    fields: Value,
}
struct Custom {
    patterns: Vec<Pattern>,
    step: usize,
    previous: Captured,
    root: PathBuf,
    default_severity: String,
}
impl Custom {
    fn new(spec: &Value, root: &Path) -> Result<Option<Self>, String> {
        let data = one_or_many(&spec["pattern"]);
        if data.is_empty() || data[0].is_string() {
            return Ok(None);
        }
        let mut patterns = Vec::new();
        for fields in data {
            let expr = fields["regexp"]
                .as_str()
                .ok_or("Problem matcher has no regular expression.")?;
            let regex = Regex::new(expr).map_err(|e| format!("Invalid problem matcher. {e}"))?;
            patterns.push(Pattern {
                regex,
                fields: fields.clone(),
            });
        }
        let root = if let Some(path) = spec["fileLocation"][1].as_str() {
            root.join(path)
        } else {
            root.to_owned()
        };
        Ok(Some(Self {
            patterns,
            root,
            step: 0,
            previous: Default::default(),
            default_severity: text(&spec["severity"]).into(),
        }))
    }
    fn capture(&mut self, line: &str) -> Option<Captured> {
        let mut pattern = &self.patterns[self.step];
        let captures = if let Some(c) = pattern.regex.captures(line) {
            c
        } else if self.step > 0 {
            self.step = 0;
            self.previous = Default::default();
            pattern = &self.patterns[0];
            pattern.regex.captures(line)?
        } else {
            return None;
        };
        let get = |field: &str| {
            captures
                .get(pattern.fields[field].as_u64()? as usize)
                .map(|m| m.as_str().trim())
        };
        let mut value = self.previous.clone();
        if let Some(s) = get("file") {
            value.file = s.into();
        }
        if let Some(s) = get("message") {
            value.message = s.into();
        }
        if let Some(s) = get("severity") {
            value.severity = s.into();
        }
        if let Some(s) = get("code") {
            value.code = s.into();
        }
        for (field, index) in [
            ("line", &mut value.line),
            ("column", &mut value.col),
            ("endLine", &mut value.end),
            ("endColumn", &mut value.end_col),
        ] {
            if let Some(n) = get(field).and_then(|v| v.parse::<usize>().ok()) {
                *index = n;
            }
        }
        if let Some(location) = get("location") {
            let mut parts = location.split(',').filter_map(|v| v.trim().parse().ok());
            value.line = parts.next().unwrap_or(1);
            value.col = parts.next().unwrap_or(1);
            value.end = parts.next().unwrap_or_default();
            value.end_col = parts.next().unwrap_or_default();
        }
        if self.step + 1 < self.patterns.len() {
            self.previous = value;
            self.step += 1;
            return None;
        }
        if pattern.fields["loop"] != true {
            self.step = 0;
            self.previous = Captured::default();
        }
        if value.severity.is_empty() {
            value.severity = self.default_severity.clone();
        }
        Some(value)
    }
}
pub(in crate::app) struct Parser {
    buffer: Vec<u8>,
    rust: Option<(String, u8)>,
    eslint: Option<String>,
    root: PathBuf,
    builtin: bool,
    custom: Vec<Custom>,
    ready: Option<Regex>,
    pub background_ready: bool,
    count: usize,
}

fn report(out: &mut Issues, root: &Path, cap: Captured, count: &mut usize) {
    if cap.file.is_empty() || cap.message.is_empty() || *count >= 10000 {
        return;
    }
    let severity = match cap.severity.to_ascii_lowercase().as_str() {
        "w" | "warn" | "warning" => 2,
        "info" | "note" | "i" | "information" => 3,
        "hint" => 4,
        _ => 1,
    };
    let start = cap.line.saturating_sub(1);
    let col = cap.col.saturating_sub(1);
    let end = cap.end.saturating_sub(1).max(start);
    let end_col = cap
        .end_col
        .saturating_sub(1)
        .max(if start == end { col + 1 } else { 0 });
    let message = if cap.code.is_empty() {
        cap.message
    } else {
        format!("{}: {}", cap.code, cap.message)
    };
    let diagnostic = (
        start,
        col,
        end,
        end_col,
        format!("task: {message}"),
        severity,
    );
    let entries = out.entry(root.join(cap.file.trim())).or_default();
    if !entries.contains(&diagnostic) {
        entries.push(diagnostic);
        *count += 1;
    }
}
impl Parser {
    pub fn new(spec: &Value, root: &Path) -> Result<Self, String> {
        let mut custom = Vec::new();
        let mut ready = None;
        let mut builtin = spec.is_null();
        for item in one_or_many(spec) {
            if let Some(pattern) = Custom::new(item, root)? {
                custom.push(pattern);
            } else if item.is_string() || item.is_object() {
                builtin = true;
            }
            let background = item.get("background").or_else(|| item.get("watching"));
            let end = background.and_then(|b| b.get("endsPattern"));
            if let Some(expr) = end.and_then(|v| v.as_str().or_else(|| v["regexp"].as_str())) {
                ready = Some(
                    Regex::new(expr)
                        .map_err(|e| format!("Invalid background task pattern. {e}"))?,
                );
            } else if item == "$tsc-watch" || item["base"] == "$tsc-watch" {
                ready = Regex::new("(?i)watching for file changes").ok();
            }
        }
        Ok(Self {
            root: root.to_owned(),
            buffer: vec![],
            custom,
            builtin,
            ready,
            background_ready: false,
            rust: None,
            eslint: None,
            count: 0,
        })
    }
    pub fn feed(&mut self, bytes: &[u8], finish: bool, out: &mut Issues) {
        for &b in bytes {
            if matches!(b, b'\r' | b'\n') {
                if !self.buffer.is_empty() {
                    self.flush(out);
                }
            } else if self.buffer.len() < 65536 {
                self.buffer.push(b);
            }
        }
        if finish && !self.buffer.is_empty() {
            self.flush(out);
        }
    }
    fn flush(&mut self, out: &mut Issues) {
        let raw = String::from_utf8_lossy(&self.buffer);
        let line = ESC.replace_all(&raw, "");
        if let Some(re) = &self.ready
            && re.is_match(&line)
        {
            self.background_ready = true;
        }
        for m in &mut self.custom {
            if let Some(cap) = m.capture(&line) {
                report(out, &m.root, cap, &mut self.count);
            }
        }
        if self.builtin {
            let trimmed = line.trim();
            if trimmed.starts_with("warning") || trimmed.starts_with("error") {
                self.rust = Some((trimmed.to_owned(), 3));
            } else if let Some((msg, remaining)) = &mut self.rust {
                if let Some(c) = RUST.captures(trimmed) {
                    report(
                        out,
                        &self.root,
                        Captured {
                            file: c[1].to_owned(),
                            line: number(&c, 2),
                            col: number(&c, 3),
                            message: msg.clone(),
                            severity: if msg.starts_with("warning") {
                                "warning"
                            } else {
                                "error"
                            }
                            .into(),
                            ..Default::default()
                        },
                        &mut self.count,
                    );
                    self.rust = None;
                } else if *remaining == 0 {
                    self.rust = None;
                } else {
                    *remaining -= 1;
                }
            }
            if let Some(c) = GCC
                .captures(trimmed)
                .or_else(|| TSC.captures(trimmed))
                .or_else(|| TS_PRETTY.captures(trimmed))
            {
                report(
                    out,
                    &self.root,
                    Captured {
                        file: c[1].to_string(),
                        line: number(&c, 2),
                        col: number(&c, 3),
                        severity: c[4].to_string(),
                        code: c
                            .get(5)
                            .map(|m| m.as_str().trim())
                            .unwrap_or_default()
                            .into(),
                        message: c[6].to_string(),
                        ..Default::default()
                    },
                    &mut self.count,
                );
            } else if Path::new(trimmed).is_absolute() {
                self.eslint = Some(trimmed.to_owned());
            } else if let Some(file) = &self.eslint
                && let Some(c) = LINT.captures(trimmed)
            {
                report(
                    out,
                    &self.root,
                    Captured {
                        file: file.clone(),
                        line: number(&c, 1),
                        col: number(&c, 2),
                        severity: c[3].to_string(),
                        message: c[4].to_string(),
                        ..Default::default()
                    },
                    &mut self.count,
                );
            }
        }
        self.buffer.clear();
    }
}
