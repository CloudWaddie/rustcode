use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(super) enum Runner {
    Pytest,
    Unittest,
    Node,
    Vitest,
    Jest,
    Cargo,
    Go,
}

impl Runner {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pytest => "pytest",
            Self::Unittest => "unittest",
            Self::Node => "Node.js",
            Self::Vitest => "Vitest",
            Self::Jest => "Jest",
            Self::Cargo => "Cargo",
            Self::Go => "Go",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(super) enum Source {
    Extension(String, String),
    Native(PathBuf, Runner),
}

impl Source {
    pub fn label(&self) -> &str {
        match self {
            Self::Extension(id, _) => id,
            Self::Native(_, runner) => runner.label(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(super) struct Id {
    pub source: Source,
    pub ids: Vec<String>,
}

impl Id {
    pub fn parent(&self) -> Option<Self> {
        if self.ids.len() <= 1 {
            return None;
        }
        let mut parent = self.clone();
        parent.ids.pop();
        Some(parent)
    }
    pub fn under(&self, parent: &Self) -> bool {
        self.source == parent.source && self.ids.starts_with(&parent.ids)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Item {
    pub id: Id,
    pub label: String,
    pub description: String,
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub column: usize,
    pub end: usize,
    pub tags: Vec<String>,
    pub branch: bool,
    pub lazy: bool,
    pub selector: String,
}

impl Item {
    pub fn new(id: Id, label: String, file: Option<PathBuf>) -> Self {
        Self {
            id,
            label,
            description: String::new(),
            file,
            line: None,
            column: 0,
            end: 0,
            tags: Vec::new(),
            branch: false,
            lazy: false,
            selector: String::new(),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Unset,
    Queued,
    Running,
    Passed,
    Skipped,
    Failed,
    Errored,
}

impl Status {
    pub fn failed(self) -> bool {
        matches!(self, Self::Failed | Self::Errored)
    }
    pub fn busy(self) -> bool {
        matches!(self, Self::Running | Self::Queued)
    }
    pub fn priority(self) -> u8 {
        match self {
            Self::Running => 6,
            Self::Errored => 5,
            Self::Failed => 4,
            Self::Queued => 3,
            Self::Passed => 2,
            Self::Skipped => 1,
            Self::Unset => 0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Unset => "Not yet run",
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::Passed => "Passed",
            Self::Skipped => "Skipped",
            Self::Failed => "Failed",
            Self::Errored => "Errored",
        }
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(super) struct Message {
    pub text: String,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl Message {
    pub fn values(&self) -> Option<(&str, &str)> {
        Some((self.expected.as_deref()?, self.actual.as_deref()?))
    }
    pub fn summary(&self) -> String {
        if let Some((expected, actual)) = self
            .values()
            .filter(|(e, a)| !e.contains('\n') && !a.contains('\n'))
        {
            format!("{actual} != {expected}")
        } else {
            self.text.lines().next().unwrap_or_default().to_owned()
        }
    }
}

#[derive(Default, Clone, Debug)]
pub(super) struct Case {
    pub status: Status,
    pub duration: Option<f64>,
    pub messages: Vec<Message>,
    pub output: String,
}
impl Case {
    pub fn duration_text(&self) -> String {
        self.duration.map(duration_text).unwrap_or_default()
    }
    pub fn combine(&mut self, other: &Self) {
        if other.status.priority() > self.status.priority() {
            self.status = other.status;
        }
        if let Some(d) = other.duration {
            *self.duration.get_or_insert(0.) += d;
        }
    }
}

pub(super) fn duration_text(ms: f64) -> String {
    if ms >= 1000. {
        format!("{:.1}s", ms / 1000.)
    } else if ms < 1. && ms > 0. {
        "< 1ms".into()
    } else {
        format!("{ms:.0}ms")
    }
}

pub(super) fn append(target: &mut String, text: &str, limit: usize) {
    if target.len() >= limit {
        return;
    }
    let end = (limit - target.len()).min(text.len());
    target.push_str(&text[..text.floor_char_boundary(end)]);
    if end < text.len() {
        target.push_str("\n… Output truncated\n");
    }
}

#[derive(Default)]
pub(super) struct Report {
    pub label: String,
    pub cases: HashMap<Id, Case>,
    pub order: Vec<Id>,
    pub selection: Vec<Id>,
    pub output: String,
    pub duration: f64,
    pub canceled: bool,
    pub error: bool,
}
impl Report {
    pub fn record(&mut self, id: Id) -> &mut Case {
        self.cases.entry(id.clone()).or_insert_with(|| {
            self.order.push(id);
            Case::default()
        })
    }
    pub fn counts(&self) -> (usize, usize, usize) {
        self.cases.values().fold((0, 0, 0), |(p, f, s), case| {
            (
                p + (case.status == Status::Passed) as usize,
                f + case.status.failed() as usize,
                s + (case.status == Status::Skipped) as usize,
            )
        })
    }
    pub fn output(&mut self, text: &str) {
        append(&mut self.output, text, 2_000_000);
    }
}

#[derive(Debug)]
pub(super) enum Update {
    Status(Id, Status, Option<f64>, Vec<Message>),
    Output(Option<Id>, String),
    Error(String),
    End,
}
