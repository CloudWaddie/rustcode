//! A result is ordered by file, line and UTF-16 column. The file row and
//! the selected reference have independent focus, just like a tree control.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Definition,
    Declaration,
    Implementation,
    Type,
    References,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Definition => "Definitions",
            Self::Declaration => "Declarations",
            Self::Implementation => "Implementations",
            Self::Type => "Type Definitions",
            Self::References => "References",
        }
    }
    pub fn empty(self, word: &str) -> String {
        let what = match self {
            Self::Definition => "definition",
            Self::Declaration => "declaration",
            Self::Implementation => "implementation",
            Self::Type => "type definition",
            Self::References => "references",
        };
        format!("No {what} found for '{word}'.")
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Destination {
    Go,
    Peek,
    Sidebar,
}

#[derive(Clone)]
pub(super) struct Query {
    pub view: u64,
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub scalar: usize,
    pub word: String,
    pub kind: Kind,
    pub destination: Destination,
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone)]
pub(super) struct Location {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub end: usize,
}

impl Location {
    pub fn from_json(location: &serde_json::Value) -> Option<Self> {
        let path = location
            .get("targetUri")
            .or_else(|| location.get("uri"))
            .and_then(|u| path_from_file_uri(u.as_str()?))
            .or_else(|| location.get("file")?.as_str().map(PathBuf::from))?;
        if !path.is_absolute() {
            return None;
        }
        let range = location
            .get("targetSelectionRange")
            .or_else(|| location.get("selectionRange"))
            .or_else(|| location.get("range"))
            .or_else(|| location.get("targetRange"))?;
        let (line, col) = json_position(&range["start"])?;
        let end = json_position(&range["end"])
            .filter(|(n, _)| *n == line)
            .map_or(col, |(_, c)| c);
        if line > i32::MAX as usize || col > i32::MAX as usize || end > i32::MAX as usize {
            return None;
        }
        Some(Self {
            path,
            line,
            col,
            end: end.max(col),
        })
    }
    pub fn address(&self) -> picker::Address {
        picker::Address::from_lsp(self.line, self.col)
    }
}

#[derive(Clone)]
pub(super) struct Hit {
    pub location: Location,
    pub text: String,
    pub highlight: std::ops::Range<usize>,
}
impl Hit {
    pub fn new(location: Location, line: &str, word: &str) -> Self {
        let start = scalar_at_utf16_col(line, location.col);
        let end = scalar_at_utf16_col(line, location.end);
        // Include the full word intersecting the eight-character lead-in.
        // Cap the spill for minified sources and generated identifiers.
        let prior: Vec<_> = line.chars().take(start).collect();
        let mut from = prior.len().saturating_sub(8);
        while from > 0
            && prior.len() - from < 48
            && (prior[from - 1].is_alphanumeric() || matches!(prior[from - 1], '_' | '$'))
        {
            from -= 1;
        }
        let mut text = prior[from..]
            .iter()
            .skip_while(|ch| ch.is_whitespace())
            .copied()
            .collect::<String>();
        let a = text.len();
        text.extend(line.chars().skip(start).take((end - start).min(200)));
        if text.len() == a {
            text.push_str(word);
        }
        let b = text.len();
        text.extend(line.chars().skip(end).take(200));
        Self {
            location,
            text,
            highlight: a..b,
        }
    }
}

pub(super) struct Group {
    pub first: usize,
    pub count: usize,
    pub expanded: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Row {
    File(usize),
    Hit(usize),
}

pub(super) struct Results {
    pub query: Query,
    pub hits: Vec<Hit>,
    pub groups: Vec<Group>,
    pub selected: usize,
    pub focus: Row,
    pub reveal: bool,
    pub offset: f32,
    pub scroll_to: bool,
}

impl Results {
    pub fn new(query: Query, mut hits: Vec<Hit>) -> Self {
        hits.sort_by(|a, b| a.location.cmp(&b.location));
        hits.dedup_by(|a, b| {
            a.location.path == b.location.path
                && a.location.line == b.location.line
                && a.location.col == b.location.col
        });
        let selected = hits
            .iter()
            .enumerate()
            .filter(|(_, h)| h.location.path == query.path)
            .min_by_key(|(_, h)| {
                let l = &h.location;
                (
                    l.line.abs_diff(query.line),
                    query
                        .column
                        .saturating_sub(l.end)
                        .max(l.col.saturating_sub(query.column)),
                )
            })
            .map_or(0, |(i, _)| i);
        let mut result = Self {
            query,
            hits,
            groups: Vec::new(),
            selected,
            focus: Row::Hit(selected),
            offset: 0.,
            reveal: true,
            scroll_to: true,
        };
        result.regroup();
        result
    }
    pub fn sidebar(&self) -> bool {
        self.query.destination == Destination::Sidebar
    }
    fn regroup(&mut self) {
        self.groups.clear();
        let mut first = 0;
        while first < self.hits.len() {
            let count = self.hits[first..]
                .iter()
                .take_while(|h| h.location.path == self.hits[first].location.path)
                .count();
            self.groups.push(Group {
                first,
                count,
                expanded: (first..first + count).contains(&self.selected),
            });
            first += count;
        }
    }
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (index, group) in self.groups.iter().enumerate() {
            if self.groups.len() > 1 || self.sidebar() {
                rows.push(Row::File(index));
            }
            if group.expanded {
                rows.extend((group.first..group.first + group.count).map(Row::Hit));
            }
        }
        rows
    }
    pub fn current(&self) -> &Location {
        &self.hits[self.selected].location
    }
    fn group_for(&self, index: usize) -> usize {
        self.groups
            .partition_point(|g| g.first <= index)
            .saturating_sub(1)
    }
    pub fn select(&mut self, index: usize) {
        if index >= self.hits.len() {
            return;
        }
        self.selected = index;
        self.focus = Row::Hit(index);
        self.reveal = true;
        let group = self.group_for(index);
        self.groups[group].expanded = true;
    }
    pub fn navigate(&mut self, dir: isize) {
        if self.hits.is_empty() {
            return;
        }
        let index = (self.selected as isize + dir).rem_euclid(self.hits.len() as isize) as usize;
        self.select(index);
        self.scroll_to = true;
    }
    pub fn choose(&mut self, row: Row, activate: bool) {
        self.focus = row;
        match row {
            Row::File(i) => {
                if activate {
                    self.groups[i].expanded ^= true
                }
            }
            Row::Hit(i) => self.select(i),
        }
        self.reveal = true;
    }
    pub fn remove(&mut self, row: Row) {
        let range = match row {
            Row::Hit(i) => i..i + 1,
            Row::File(i) => self.groups[i].first..self.groups[i].first + self.groups[i].count,
        };
        self.selected = range.start;
        self.hits.drain(range);
        self.selected = self.selected.min(self.hits.len().saturating_sub(1));
        self.focus = Row::Hit(self.selected);
        self.regroup();
        self.reveal = true;
    }
    pub fn move_tree(&mut self, key: Key) {
        let rows = self.rows();
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let at = rows.iter().position(|row| *row == self.focus).unwrap_or(0);
        let row = match key {
            Key::Home => rows[0],
            Key::End => rows[last],
            Key::ArrowUp => rows[at.saturating_sub(1)],
            Key::ArrowDown => rows[(at + 1).min(last)],
            Key::PageUp => rows[at.saturating_sub(8)],
            Key::PageDown => rows[(at + 8).min(last)],
            Key::ArrowLeft => match self.focus {
                Row::File(i) => {
                    self.groups[i].expanded = false;
                    self.focus
                }
                Row::Hit(i) if self.groups.len() > 1 || self.sidebar() => {
                    Row::File(self.group_for(i))
                }
                _ => return,
            },
            Key::ArrowRight => match self.focus {
                Row::File(i) if self.groups[i].expanded => Row::Hit(self.groups[i].first),
                Row::File(i) => {
                    self.groups[i].expanded = true;
                    self.focus
                }
                _ => return,
            },
            _ => return,
        };
        self.choose(row, false);
    }
}
