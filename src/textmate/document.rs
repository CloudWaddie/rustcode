//! Incremental TextMate tokenization. Only workers load grammars and evaluate
//! regexes. The UI paints the current tree-sitter or plain-text snapshot until
//! the corresponding TextMate result is ready.
use super::registry;
use crate::theme;
use egui::Color32;
use irosashi::{FontStyle, ScopeListId, Session, StateStack, Token, TokenizeOptions};
use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Range,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOKENS: usize = 200_000;
const MAX_LINES: usize = 65_536;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
    pub font: FontStyle,
    pub literal: bool,
    pub comment: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub attributes: Attributes,
}
#[derive(Default)]
pub struct Report {
    pub spans: Vec<Span>,
}
impl Report {
    fn add(&mut self, start: usize, end: usize, attributes: Attributes) {
        if end <= start {
            return;
        }
        if let Some(last) = self.spans.last_mut()
            && last.range.end == start
            && last.attributes == attributes
        {
            last.range.end = end;
        } else {
            self.spans.push(Span {
                range: start..end,
                attributes,
            });
        }
    }
}
#[derive(Clone)]
struct Line {
    state: StateStack,
    tokens: Arc<[Token]>,
}
struct Machine {
    ext: String,
    rev: u64,
    session: Session,
    text: String,
    starts: Vec<Range<usize>>,
    lines: Vec<Line>,
    colors: HashMap<ScopeListId, Attributes>,
    theme: Arc<irosashi::Theme>,
    theme_revision: u64,
    max_line: usize,
}
impl Machine {
    fn new(
        ext: &str,
        rev: u64,
        registry: &registry::Registry,
        theme: Arc<irosashi::Theme>,
        theme_revision: u64,
        max_line: usize,
    ) -> Option<Self> {
        Some(Self {
            ext: ext.into(),
            rev,
            session: registry.session(ext)?,
            text: String::new(),
            starts: vec![],
            lines: vec![],
            colors: HashMap::new(),
            theme,
            theme_revision,
            max_line,
        })
    }
    fn style(&mut self, id: ScopeListId) -> Attributes {
        if let Some(&attrs) = self.colors.get(&id) {
            return attrs;
        }
        let style = self.session.style(&self.theme, id);
        let mut attrs = Attributes {
            fg: style
                .color
                .and_then(|n| theme::parse_theme_color(self.theme.color(n))),
            bg: style
                .bg
                .filter(|n| *n != self.theme.default_background_id())
                .and_then(|n| theme::parse_theme_color(self.theme.color(n))),
            font: style.font_style,
            ..Default::default()
        };
        for scope in self.session.scope_names(id) {
            let prefix = scope.split('.').next().unwrap_or("");
            if scope.starts_with("meta.embedded")
                || scope.starts_with("meta.interpolation")
                || prefix == "source"
            {
                attrs.comment = false;
                attrs.literal = false;
            } else if prefix == "comment" {
                attrs.comment = true;
                attrs.literal = true;
            } else if matches!(prefix, "string" | "regexp")
                || scope.starts_with("constant.character.escape")
            {
                attrs.literal = true;
            }
        }
        self.colors.insert(id, attrs);
        attrs
    }
    fn tokenize(&mut self, text: String, cancel: impl Fn() -> bool) -> Option<Report> {
        let ranges = irosashi::split_lines(&text);
        if ranges.len() > MAX_LINES || cancel() {
            return None;
        }
        let first = self.session.initial_state();
        let old_len = self.starts.len();
        let new_len = ranges.len();
        // A suffix shifted up or down by a line edit can be reused as soon
        // as the incoming rule stack matches the old one again.
        let tail = self
            .starts
            .iter()
            .rev()
            .zip(ranges.iter().rev())
            .take_while(|(a, b)| self.text[a.start..a.end] == text[b.start..b.end])
            .count();
        let mut lines = Vec::with_capacity(new_len);
        let mut report = Report::default();
        let mut state = first.clone();
        let start = Instant::now();
        let mut count = 0;
        let mut frames = 0;
        for (n, range) in ranges.iter().enumerate() {
            if cancel() || start.elapsed() > Duration::from_secs(3) {
                return None;
            }
            let src = &text[range.clone()];
            let index = if n >= new_len - tail {
                old_len - (new_len - n)
            } else {
                n
            };
            let same = self
                .starts
                .get(index)
                .is_some_and(|old| self.text[old.clone()] == *src)
                && (index == 0) == (n == 0)
                && (index == 0 || self.lines[index - 1].state == state);
            let item = if same {
                self.lines[index].clone()
            } else {
                let r = self.session.tokenize_line(
                    src,
                    &state,
                    n == 0,
                    TokenizeOptions {
                        // VS Code measures the configured limit in UTF-16 units.
                        // irosashi accepts bytes, so allow multibyte lines that fit.
                        max_line_length: Some(
                            if src.len() > self.max_line
                                && src.encode_utf16().count() <= self.max_line
                            {
                                src.len()
                            } else {
                                self.max_line
                            },
                        ),
                    },
                );
                Line {
                    state: r.state,
                    tokens: r.tokens.into(),
                }
            };
            count += item.tokens.len();
            frames += item.state.depth();
            if count > MAX_TOKENS || frames > 500_000 || item.state.depth() > 256 {
                return None;
            }
            for token in &*item.tokens {
                if token.start < token.end && src.get(token.start..token.end).is_some() {
                    let attrs = self.style(token.scopes);
                    report.add(range.start + token.start, range.start + token.end, attrs);
                }
            }
            state = item.state.clone();
            lines.push(item);
        }
        self.text = text;
        self.starts = ranges;
        self.lines = lines;
        Some(report)
    }
}

pub struct Inspected {
    pub range: Range<usize>,
    pub scopes: Vec<String>,
    pub attributes: Attributes,
}

impl Machine {
    fn inspect(&self, byte: usize) -> Option<Inspected> {
        let index = self
            .starts
            .partition_point(|r| r.start <= byte)
            .checked_sub(1)?;
        let range = self.starts.get(index)?;
        let tokens = &self.lines.get(index)?.tokens;
        let column = byte - range.start;
        // At a token boundary the token on the right wins, except at EOL.
        let pos = tokens.partition_point(|t| t.end <= column);
        let token = tokens.get(pos).or_else(|| tokens.last())?;
        Some(Inspected {
            range: range.start + token.start..range.start + token.end,
            scopes: self
                .session
                .scope_names(token.scopes)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            attributes: *self.colors.get(&token.scopes)?,
        })
    }
}

thread_local! {
    static WAKE:RefCell<Option<egui::Context>>=const{RefCell::new(None)};
}
pub fn install_wake(context: &egui::Context) {
    WAKE.with(|slot| *slot.borrow_mut() = Some(context.clone()));
}

struct Work {
    doc: Arc<Mutex<Option<Machine>>>,
    epoch: Arc<AtomicU64>,
    ticket: u64,
    ext: String,
    rev: u64,
    theme: u64,
    text: String,
    max_line: usize,
    reply: SyncSender<Report>,
    context: egui::Context,
}
impl Work {
    fn stale(&self) -> bool {
        self.epoch.load(Ordering::Acquire) != self.ticket
            || registry::revision() != self.rev
            || theme::theme_revision() != self.theme
    }
    fn run(mut self) {
        if self.stale() {
            return;
        }
        let Ok(mut doc) = self.doc.lock() else {
            return;
        };
        if self.stale() {
            return;
        }
        if doc.as_ref().is_none_or(|m| {
            m.ext != self.ext
                || m.rev != self.rev
                || m.theme_revision != self.theme
                || m.max_line != self.max_line
        }) {
            let (Some(registry), Some(theme)) =
                (registry::snapshot(), theme::textmate_theme(self.theme))
            else {
                return;
            };
            *doc = Machine::new(
                &self.ext,
                self.rev,
                &registry,
                theme,
                self.theme,
                self.max_line,
            );
        }
        let Some(machine) = &mut *doc else {
            return;
        };
        if self.stale() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        let report = machine.tokenize(text, || self.stale());
        let footprint = machine.session.footprint();
        if footprint.dynamic_patterns > 512
            || footprint.scope_lists > 65536
            || (report.is_none() && !self.stale())
        {
            *doc = None;
        }
        drop(doc);
        if let Some(result) = report
            && !self.stale()
            && self.reply.send(result).is_ok()
        {
            self.context.request_repaint();
        }
    }
}
fn queue() -> &'static SyncSender<Work> {
    static JOBS: OnceLock<SyncSender<Work>> = OnceLock::new();
    JOBS.get_or_init(|| {
        let (send, receive) = mpsc::sync_channel::<Work>(32);
        let receive = Arc::new(Mutex::new(receive));
        for i in 0..2 {
            let rx = receive.clone();
            let _ = std::thread::Builder::new()
                .name(format!("textmate-{i}"))
                .stack_size(12 * 1024 * 1024)
                .spawn(move || {
                    loop {
                        let Ok(work) = rx.lock().unwrap().recv() else {
                            break;
                        };
                        let _ =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work.run()));
                    }
                });
        }
        send
    })
}
#[derive(Default)]
pub struct Document {
    doc: Arc<Mutex<Option<Machine>>>,
    epoch: Arc<AtomicU64>,
    waiting: Option<Receiver<Report>>,
    retry: Option<Work>,
}
impl Document {
    pub fn inspect(&self, text: &str, ext: &str, byte: usize) -> Option<Inspected> {
        // Reading one scope stack on demand avoids duplicating the full
        // tokenizer state in every render snapshot. Never wait for the worker.
        let guard = self.doc.try_lock().ok()?;
        let m = guard.as_ref().filter(|m| {
            m.rev == registry::revision()
                && m.theme_revision == theme::theme_revision()
                && m.ext == ext
                && m.text == text
        })?;
        m.inspect(byte)
    }
    pub fn request(
        &mut self,
        text: &str,
        ext: &str,
        revision: u64,
        theme: u64,
        max_line: usize,
        inspect: bool,
    ) {
        let ticket = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.waiting = None;
        self.retry = None;
        if ext.is_empty()
            || text.is_empty()
            || text.len() > MAX_BYTES
            || (!inspect
                && matches!(
                    ext,
                    "md" | "markdown" | "mdx" | "diff" | "patch" | "txt" | "plaintext"
                )
                && !registry::has_rules_for(ext)
                && !theme::has_custom_tokens())
        {
            return;
        }
        let Some(context) = WAKE.with(|slot| slot.borrow().clone()) else {
            return;
        };
        let (reply, waiting) = mpsc::sync_channel(1);
        self.waiting = Some(waiting);
        self.submit(Work {
            doc: self.doc.clone(),
            epoch: self.epoch.clone(),
            ticket,
            ext: ext.to_owned(),
            rev: revision,
            theme,
            max_line,
            text: text.into(),
            reply,
            context,
        });
    }
    fn submit(&mut self, job: Work) {
        if let Err(mpsc::TrySendError::Full(job)) = queue().try_send(job) {
            job.context.request_repaint_after(Duration::from_millis(50));
            self.retry = Some(job);
        }
    }
    pub fn poll(&mut self) -> Option<Report> {
        if let Some(job) = self.retry.take() {
            self.submit(job);
        }
        match self.waiting.as_ref()?.try_recv() {
            Ok(r) => {
                self.waiting = None;
                Some(r)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.waiting = None;
                None
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}
impl Drop for Document {
    fn drop(&mut self) {
        self.epoch.fetch_add(1, Ordering::Release);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn machine(ext: &str) -> Machine {
        let theme=irosashi::Theme::parse(br##"{
          "colors":{"editor.foreground":"#AAAAAA","editor.background":"#000000"},
          "tokenColors":[
            {"scope":"comment","settings":{"foreground":"#110000"}},
            {"scope":"source.rust comment.block","settings":{"foreground":"#123456","fontStyle":"bold italic"}},
            {"scope":"string","settings":{"foreground":"#FF2211"}}
          ]}"##).unwrap();
        Machine::new(
            ext,
            1,
            &registry::Registry::default(),
            Arc::new(theme),
            1,
            20_000,
        )
        .unwrap()
    }
    fn at(report: &Report, text: &str, needle: &str) -> Attributes {
        let pos = text.find(needle).unwrap();
        report
            .spans
            .iter()
            .find(|s| s.range.contains(&pos))
            .unwrap()
            .attributes
    }
    #[test]
    fn multiline_comments_rebuild_only_until_the_stack_matches_after_a_line_edit() {
        let mut m = machine("rs");
        let original =
            "fn main() {\n    /*\n       🦀 comment\n     */\n    let msg=\"Café\";\n}\n";
        let result = m.tokenize(original.into(), || false).unwrap();
        let comment = at(&result, original, "🦀");
        assert!(comment.comment && comment.literal);
        assert_eq!(comment.fg, Some(Color32::from_rgb(0x12, 0x34, 0x56)));
        assert!(comment.font.is_bold() && comment.font.is_italic());
        assert!(at(&result, original, "Café").literal);
        assert!(!at(&result, original, "let").literal);
        m.session.reset_stats();
        let expanded = original.replace("🦀", "/* nested */\n       🦀");
        let update = m.tokenize(expanded.clone(), || false).unwrap();
        assert!(m.session.stats().lines < 4, "{:?}", m.session.stats());
        assert_eq!(
            update.spans,
            machine("rs").tokenize(expanded, || false).unwrap().spans
        );
        let changed = original.replace("/*", "//");
        let cleared = m.tokenize(changed.clone(), || false).unwrap();
        assert!(!at(&cleared, &changed, "🦀").comment);
        assert_eq!(
            cleared.spans,
            machine("rs")
                .tokenize(changed.clone(), || false)
                .unwrap()
                .spans
        );
        for item in cleared.spans {
            assert!(changed.get(item.range).is_some());
        }
    }
    #[test]
    fn inspection_uses_whole_tokens_and_utf16_limits() {
        let mut m = machine("rs");
        m.max_line = 6;
        let text = "// 🦀é\n1234567\nfn hi";
        let result = m.tokenize(text.into(), || false).unwrap();
        assert!(at(&result, text, "🦀").comment);
        assert_eq!(
            m.inspect(text.find("é").unwrap()).unwrap().range.end,
            text.find('\n').unwrap()
        );
        assert!(m.inspect(text.find("123").unwrap()).unwrap().scopes.len() <= 1);
        assert_eq!(&text[m.inspect(text.len()).unwrap().range], "hi");
    }
    #[test]
    fn cancelled_work_never_installs_a_partial_document() {
        let mut m = machine("py");
        let text = "text = '''line 1\n  🦉 line 2\n'''\nprint(text)\n";
        let first = m.tokenize(text.into(), || false).unwrap();
        assert!(at(&first, text, "🦉").literal);
        let modified = format!("# extra\n{text}");
        assert!(m.tokenize(modified, || true).is_none());
        assert_eq!(m.text, text);
        m.session.reset_stats();
        let next = m.tokenize(text.into(), || false).unwrap();
        assert_eq!(m.session.stats().lines, 0);
        assert_eq!(first.spans, next.spans);
    }
}
