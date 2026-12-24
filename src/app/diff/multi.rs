//! File-by-file review. Only request blobs for files in or near the
//! viewport. Closing the last view drops its queues and stops the worker.
use super::*;
use controls::{label, scrollbar, text_width};
use scm::{Entry, Group, Node, Repository};
use std::{cell::RefCell, collections::BTreeMap, sync::mpsc};

mod paint;

#[derive(Clone)]
enum Kind {
    Group(Option<Group>),
    History(Arc<Node>),
}
impl Kind {
    fn subject(&self) -> String {
        match self {
            Self::Group(Some(g)) => g.title().to_owned(),
            Self::Group(None) => "All Changes".into(),
            Self::History(node) => node.subject.clone(),
        }
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Group(a), Self::Group(b)) => a == b,
            (Self::History(a), Self::History(b)) => a.hash == b.hash,
            _ => false,
        }
    }
    fn mutable(&self) -> bool {
        matches!(self, Self::Group(_))
    }
    fn entries(&self, repo: &Repository) -> Vec<Entry> {
        match self {
            Self::Group(group) => repo
                .entries
                .iter()
                .filter(|e| group.is_none_or(|g| g == e.group))
                .cloned()
                .collect(),
            _ => Vec::new(),
        }
    }
}

struct Contents {
    before: String,
    after: String,
    script: Script,
    trim: bool,
}
fn review_script(before: &str, after: &str, trim: bool) -> Script {
    let mut script = Script::new(before, after, trim);
    // A missing file is drawn as one empty row. Do not use that row
    // to anchor an equally empty line at EOF on the other side.
    if before.is_empty() && !after.is_empty() {
        script.changes = vec![engine::Change {
            old: 0..1,
            new: 0..script.new_count,
        }];
    } else if before.ends_with('\n')
        && after.ends_with('\n')
        && let Some(last) = script.changes.last_mut()
    {
        // Prefer the unchanged final newline when an append begins with
        // an empty line. A blank anchor before the append is ambiguous.
        if last.old.is_empty()
            && last.old.start == script.old_count
            && last.new.end == script.new_count
            && last.new.start > 0
        {
            last.old = last.old.start - 1..last.old.end - 1;
            last.new = last.new.start - 1..last.new.end - 1;
        }
    }
    script
}

const MAX_BYTES: u64 = 4 * 1024 * 1024;
fn read(
    root: &Path,
    kind: &Kind,
    entry: &Entry,
    buffer: Option<String>,
    trim: bool,
) -> Result<Contents, String> {
    let path = &entry.path;
    let old = entry.from.as_deref().unwrap_or(path);
    let blob = |path: &Path, rev: &str| files::git_text(root, path, rev);
    let disk = || {
        if let Some(text) = buffer {
            return Ok(text);
        }
        if entry.code == 'D' {
            return Ok(String::new());
        }
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("Open the file to see its contents.".to_string());
        }
        let data = fs::read(path).map_err(|e| e.to_string())?;
        decode_file_text(&data)
            .filter(|(s, _)| !s.contains('\0'))
            .map(|(s, _)| s.replace("\r\n", "\n"))
            .ok_or_else(|| "Binary file. Open the file separately.".to_owned())
    };
    let (before, after) = match kind {
        Kind::History(node) => {
            let before = if let Some(parent) = node.parents.first() {
                blob(old, parent)?
            } else {
                String::new()
            };
            (before, blob(path, &node.hash)?)
        }
        Kind::Group(_) if entry.index() => (blob(old, "HEAD")?, blob(path, "")?),
        Kind::Group(_) if entry.code == '?' => (String::new(), disk()?),
        Kind::Group(_) if entry.group == Group::Conflict => (blob(path, "HEAD")?, disk()?),
        Kind::Group(_) => (blob(old, "")?, disk()?),
    };
    if before.len().max(after.len()) > MAX_BYTES as usize {
        return Err("Open the file to review a large change.".into());
    }
    let script = review_script(&before, &after, trim);
    Ok(Contents {
        before,
        after,
        script,
        trim,
    })
}

#[derive(Default)]
struct Styles {
    before: syntax::Cache,
    after: syntax::Cache,
}
struct Loaded {
    contents: Contents,
    style: Styles,
    layout: Alignment,
    side: bool,
    folded: bool,
    expanded: HashSet<usize>,
}
impl Loaded {
    fn new(contents: Contents) -> Self {
        Self {
            contents,
            style: Default::default(),
            layout: Default::default(),
            side: false,
            folded: false,
            expanded: Default::default(),
        }
    }
    fn update(&mut self, side: bool) {
        let folded = self
            .contents
            .script
            .old_count
            .max(self.contents.script.new_count)
            > 28;
        if self.layout.rows.is_empty() || side != self.side || self.folded != folded {
            self.side = side;
            self.folded = folded;
            let fold = folded.then_some(Folding {
                context: 3,
                minimum: 6,
            });
            self.layout = self.contents.script.layout(side, fold, &self.expanded);
        }
    }
}

enum ResultItem {
    Entries(Result<Vec<Entry>, String>),
    File(usize, Result<Contents, String>),
}
type Request = (usize, Entry, Option<String>);
struct Cache {
    files: Vec<Entry>,
    error: String,
    values: BTreeMap<usize, Result<Loaded, String>>,
    heights: HashMap<usize, usize>,
    sent: HashSet<usize>,
    send: mpsc::Sender<Request>,
    rx: mpsc::Receiver<ResultItem>,
    pending: bool,
}
impl Cache {
    fn new(root: PathBuf, kind: Kind, files: Vec<Entry>, trim: bool) -> Self {
        let pending = matches!(kind, Kind::History(_));
        let (send, requests) = mpsc::channel::<Request>();
        let (tx, rx) = mpsc::sync_channel(4);
        std::thread::spawn(move || {
            if let Kind::History(node) = &kind {
                let entries =
                    scm::changed_files(&root, &node.hash, node.parents.first().map(String::as_str));
                if tx.send(ResultItem::Entries(entries)).is_err() {
                    return;
                }
            }
            while let Ok((index, e, buffer)) = requests.recv() {
                let result = read(&root, &kind, &e, buffer, trim);
                if tx.send(ResultItem::File(index, result)).is_err() {
                    return;
                }
            }
        });
        Self {
            files,
            error: String::new(),
            values: BTreeMap::new(),
            heights: Default::default(),
            sent: HashSet::new(),
            send,
            rx,
            pending,
        }
    }
    fn collect(&mut self, side: bool) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                ResultItem::Entries(result) => {
                    self.pending = false;
                    match result {
                        Ok(files) => self.files = files,
                        Err(err) => self.error = err,
                    }
                }
                ResultItem::File(index, value) => {
                    self.sent.remove(&index);
                    self.values.insert(index, value.map(Loaded::new));
                }
            }
        }
        for (i, value) in &mut self.values {
            let lines = if let Ok(model) = value {
                model.update(side);
                model.layout.rows.len()
            } else {
                2
            };
            self.heights.insert(*i, lines);
        }
    }
}

#[derive(Clone)]
pub(in crate::app) struct Multi {
    root: PathBuf,
    kind: Kind,
    data: Rc<RefCell<Cache>>,
    revision: u64,
    trim: bool,
    offset: f32,
    horizontal: f32,
    list_offset: f32,
    collapsed: HashSet<(Group, PathBuf)>,
    list_hidden: bool,
    selected: usize,
    reveal: bool,
    split_width: f32,
    focus: bool,
}

impl Multi {
    fn new(root: PathBuf, kind: Kind, files: Vec<Entry>, trim: bool, revision: u64) -> Self {
        let data = Rc::new(RefCell::new(Cache::new(
            root.clone(),
            kind.clone(),
            files,
            trim,
        )));
        Self {
            root,
            kind,
            data,
            revision,
            trim,
            offset: 0.,
            horizontal: 0.,
            list_offset: 0.,
            collapsed: HashSet::new(),
            list_hidden: false,
            selected: 0,
            reveal: false,
            split_width: 260.,
            focus: true,
        }
    }
    fn title(&self) -> String {
        let data = self.data.borrow();
        let n = data.files.len();
        let title = self.kind.subject();
        if data.pending {
            format!("Git: {title}")
        } else {
            format!(
                "Git: {title} ({n} {})",
                if n == 1 { "file" } else { "files" }
            )
        }
    }
    pub(super) fn actions(&self) -> Vec<(char, &'static str, &'static str)> {
        let collapse = if self.collapsed.is_empty() {
            (icons::COLLAPSE_ALL, "Collapse All", "multi-fold")
        } else {
            ('\u{eb95}', "Expand All", "multi-fold")
        };
        vec![
            (icons::LIST_TREE, "Toggle File List", "multi-list"),
            collapse,
            (icons::ARROW_DOWN, "Next Change (Alt+F5)", "multi-next"),
            (
                icons::ARROW_UP,
                "Previous Change (Shift+Alt+F5)",
                "multi-prev",
            ),
        ]
    }
    fn navigate(&mut self, action: &str) {
        let data = self.data.borrow();
        let n = data.files.len();
        match action {
            "multi-list" => self.list_hidden = !self.list_hidden,
            "multi-fold" => {
                if self.collapsed.is_empty() {
                    self.collapsed = data
                        .files
                        .iter()
                        .map(|e| (e.group, e.path.clone()))
                        .collect();
                } else {
                    self.collapsed.clear();
                }
            }
            "multi-next" | "multi-prev" if n > 0 => {
                self.selected =
                    (self.selected + if action == "multi-next" { 1 } else { n - 1 }) % n;
                self.reveal = true;
                let e = &data.files[self.selected];
                self.collapsed.remove(&(e.group, e.path.clone()));
            }
            _ => {}
        }
    }
}

impl VSCodeClone {
    pub(in crate::app) fn open_multi_diff_editor(&mut self) {
        let Some(repo) = self.scm.active().cloned() else {
            self.notify("Open a Git repository first.");
            return;
        };
        self.open_change_group(&repo, None);
    }
    pub(in crate::app) fn open_change_group(&mut self, repo: &Repository, group: Option<Group>) {
        let kind = Kind::Group(group);
        let files = kind.entries(repo);
        self.review_files(repo.root.clone(), kind, files);
    }
    pub(in crate::app) fn open_commit_review(&mut self, root: &Path, node: &Node) {
        self.review_files(root.into(), Kind::History(Arc::new(node.clone())), vec![]);
    }
    fn review_files(&mut self, root: PathBuf, kind: Kind, files: Vec<Entry>) {
        if !self.workspace_trusted || self.scope.root(&root).is_none() {
            self.open_trust_editor();
            return;
        }
        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.multi_diff
                .as_ref()
                .is_some_and(|m| m.root == root && m.kind.same(&kind))
        }) {
            self.select_tab(index);
            return;
        }
        let preview = self.custom_setting("workbench.editor.enablePreview", true);
        let trim = self.custom_setting("diffEditor.ignoreTrimWhitespace", true);
        let model = Multi::new(root, kind, files, trim, self.scm.revision);
        let mut tab = EditorTab::untitled(0);
        tab.title = model.title();
        tab.multi_diff = Some(model);
        tab.read_only = true;
        tab.preview = preview;
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.replaceable() && (preview || t.welcome))
        {
            self.tabs[i] = tab;
            self.select_tab(i);
        } else {
            self.tabs.push(tab);
            self.select_tab(self.tabs.len() - 1);
        }
    }
    pub(in crate::app) fn multi_diff_action(&mut self, action: &str) {
        if let Some(multi) = self
            .tabs
            .get_mut(self.active_tab)
            .and_then(|t| t.multi_diff.as_mut())
        {
            multi.navigate(action);
        }
    }
    pub(in crate::app) fn draw_multi_diff(&mut self, ui: &mut Ui, r: Rect) {
        let index = self.active_tab;
        if !self.workspace_trusted {
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "Manage Workspace Trust to review Git changes.",
                font(13.),
                FG(),
            );
            return;
        }
        let Some(mut view) = self.tabs[index].multi_diff.take() else {
            return;
        };
        let trim = self.custom_setting("diffEditor.ignoreTrimWhitespace", true);
        if (view.kind.mutable() && view.revision != self.scm.revision) || view.trim != trim {
            if let Some(repo) = self
                .scm
                .for_file(&view.root)
                .filter(|repo| repo.root == view.root)
            {
                let files = view.kind.entries(repo);
                view.revision = self.scm.revision;
                view.trim = trim;
                view.data = Rc::new(RefCell::new(Cache::new(
                    view.root.clone(),
                    view.kind.clone(),
                    files,
                    trim,
                )));
            }
        }
        let action = self.paint_change_group(ui, r, &mut view);
        self.tabs[index].title = view.title();
        self.tabs[index].multi_diff = Some(view);
        if let Some((i, action)) = action {
            self.review_action(index, i, action);
        }
    }
}
enum Action {
    File,
    Open(Option<usize>),
    Toggle,
    Index(usize),
    Revert(usize),
    Fold(usize),
}

impl VSCodeClone {
    fn review_action(&mut self, tab: usize, i: usize, action: Action) {
        let Some(view) = self.tabs.get_mut(tab).and_then(|t| t.multi_diff.as_mut()) else {
            return;
        };
        let mut data = view.data.borrow_mut();
        let Some(e) = data.files.get(i).cloned() else {
            return;
        };
        let root = view.root.clone();
        let kind = view.kind.clone();
        let model = data.values.get_mut(&i).and_then(|v| v.as_mut().ok());
        match action {
            Action::Fold(at) => {
                if let Some(model) = model {
                    model.expanded.insert(at);
                    model.layout = Default::default();
                }
            }
            Action::Toggle => {
                drop(data);
                if kind.mutable() {
                    self.toggle_git_entry(&root, &e);
                }
            }
            Action::File => {
                drop(data);
                if e.path.is_file() {
                    self.open_editor(e.path, false);
                } else if let Kind::History(node) = &kind {
                    self.open_commit_file(&root, node, &e);
                } else {
                    self.open_git_diff(e.path.clone(), e.index());
                }
            }
            Action::Open(line) => {
                drop(data);
                self.tabs[tab].preview = false;
                if let Kind::History(node) = &kind {
                    self.open_commit_file(&root, node, &e);
                } else if e.code == '?' || e.group == Group::Conflict {
                    self.open_editor(e.path.clone(), true);
                } else {
                    self.open_git_diff(e.path.clone(), e.index());
                }
                if let Some(at) = line
                    && self.active_tab != tab
                    && let Some(current) = self.tabs.get_mut(self.active_tab)
                {
                    let line = at.min(editor_line_count(&current.content).saturating_sub(1));
                    current.cursor_line = line;
                    current.cursor_col = 0;
                    if let Some(diff) = current.diff_original.as_mut() {
                        diff.initial = false;
                    }
                    let pos = char_index_at_line_col(&current.content, line, 0);
                    current.selection_request = Some((pos, pos));
                    self.editor_scroll_target =
                        Some((line.saturating_sub(4)) as f32 * editor_line_height());
                    self.editor_focus_request = true;
                }
            }
            Action::Index(change) => {
                let Some(model) = model else {
                    return;
                };
                let text = &model.contents;
                let Some(c) = text.script.changes.get(change) else {
                    return;
                };
                let (base, replacement) = if e.index() {
                    (text.after.as_str(), c.revert(&text.before, &text.after))
                } else {
                    let reverse = engine::Change {
                        old: c.new.clone(),
                        new: c.old.clone(),
                    };
                    (
                        text.before.as_str(),
                        reverse.revert(&text.after, &text.before),
                    )
                };
                let base: Arc<str> = base.into();
                drop(data);
                if let Some(next) = replacement {
                    self.git_patch(e.path.clone(), !e.index(), base, next);
                }
            }
            Action::Revert(change) => {
                let Some(model) = model else {
                    return;
                };
                let text = &model.contents;
                let Some(c) = text.script.changes.get(change) else {
                    return;
                };
                let Some(next) = c.revert(&text.before, &text.after) else {
                    return;
                };
                let before = text.after.clone();
                let at = c.new.start;
                drop(data);
                self.tabs[tab].preview = false;
                self.open_editor(e.path.clone(), false);
                let Some(current) = self.tabs.get_mut(self.active_tab).filter(|t| {
                    t.editable() && t.path.as_ref() == Some(&e.path) && t.content == before
                }) else {
                    self.notify("The file has changed. Review the updated comparison first.");
                    return;
                };
                current.finish_edit();
                current.content = next;
                current.cursor_line = at.min(editor_line_count(&current.content).saturating_sub(1));
                current.cursor_col = 0;
                let offset = char_index_at_line_col(&current.content, current.cursor_line, 0);
                current.selection_request = Some((offset, offset));
                current.multi.clear();
                current.finish_edit();
                self.editor_focus_request = true;
                self.last_edit_at = Some(std::time::Instant::now());
                self.scm.revision = self.scm.revision.wrapping_add(1);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn added_file_and_final_newline_occupy_distinct_rows() {
        let script = review_script("", "first\n", false);
        let parallel = script.layout(true, None, &HashSet::new());
        assert_eq!(parallel.original, vec![Some(0)]);
        assert_eq!(parallel.modified, vec![Some(0), Some(1)]);
        let inline = script.layout(false, None, &HashSet::new());
        assert_eq!(inline.rows.len(), 3);
        assert_eq!(inline.original, vec![Some(0)]);
        assert_eq!(inline.modified, vec![Some(1), Some(2)]);
        assert_eq!(script.changes[0].revert("", "first\n"), Some("".into()));
    }
    #[test]
    fn append_does_not_highlight_the_final_empty_line() {
        let before = "title\n";
        let after = "title\n\nNew paragraph\n";
        let script = review_script(before, after, false);
        assert_eq!(script.changes[0].old, 1..1);
        assert_eq!(script.changes[0].new, 1..3);
        assert_eq!(script.changes[0].revert(before, after), Some(before.into()));
        assert_eq!(script.layout(false, None, &HashSet::new()).rows.len(), 4);
    }
}
