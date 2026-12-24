//! Editable comparisons. The modified side is an ordinary editor, including
//! its shared document history, input handling, language services and saves.
use super::*;
use engine::{Folding, Highlight, Layout as Alignment, Script};
use std::{rc::Rc, sync::Arc};

mod engine;

// Anchors (breakpoints, bookmarks) are one-based. A replacement block keeps
// offsets within the block. A deleted line moves to the next surviving line.
pub(super) fn line_map(old: &str, new: &str) -> impl Fn(usize) -> usize + use<> {
    let edits = Script::new(old, new, false);
    move |line| {
        let i = line.saturating_sub(1);
        let count = edits.changes.partition_point(|c| c.old.start <= i);
        let next = if count == 0 {
            i
        } else {
            let c = &edits.changes[count - 1];
            if c.old.contains(&i) {
                c.new.start + (i - c.old.start).min(c.new.len().saturating_sub(1))
            } else {
                c.new.end + i - c.old.end
            }
        };
        (next + 1).min(edits.new_count)
    }
}
mod files;
mod multi;
pub(super) use multi::Multi;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Source {
    File(PathBuf),
    Index,
    Staged,
    Revision(String),
    Commit(String),
    Snapshot(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Auto,
    Side,
    Inline,
}

#[derive(Clone)]
pub(super) struct State {
    source: Source,
    left: Arc<str>,
    left_syntax: syntax::Cache,
    compared: Arc<str>,
    ignore_space: bool,
    script: Rc<Script>,
    layout: Option<Rc<Alignment>>,
    highlights: HashMap<(usize, usize), Rc<Highlight>>,
    mode: Mode,
    side: bool,
    fold: Option<Folding>,
    expanded: HashSet<usize>,
    ratio: f32,
    review: Option<usize>,
    review_offset: f32,
    left_selection: Option<(usize, usize)>,
    left_focused: bool,
    pub(super) initial: bool,
}

impl State {
    pub(super) fn new(source: Source, left: String) -> Self {
        Self {
            source,
            left: left.into(),
            left_syntax: Default::default(),
            compared: "".into(),
            ignore_space: true,
            script: Default::default(),
            layout: None,
            highlights: HashMap::new(),
            mode: Mode::Auto,
            side: false,
            fold: None,
            expanded: Default::default(),
            ratio: 0.5,
            review: None,
            review_offset: 0.,
            left_selection: None,
            left_focused: false,
            initial: true,
        }
    }
    pub(super) fn snapshot(&self) -> bool {
        matches!(self.source, Source::Snapshot(_))
    }
    pub(super) fn path(&self) -> Option<&Path> {
        if let Source::File(path) = &self.source {
            Some(path)
        } else {
            None
        }
    }
    pub(super) fn same_source(&self, other: &Self) -> bool {
        self.source == other.source
    }

    fn update(&mut self, current: &str, ignore: bool) {
        if self.script.new_count != 0
            && self.ignore_space == ignore
            && self.compared.as_ref() == current
        {
            return;
        }
        self.script = Rc::new(Script::new(&self.left, current, ignore));
        self.compared = current.into();
        self.ignore_space = ignore;
        self.highlights.clear();
        self.expanded.clear();
        self.layout = None;
        self.review = None;
    }
    fn align(&mut self, side: bool, fold: Option<Folding>) -> Rc<Alignment> {
        if side != self.side || fold != self.fold {
            self.layout = None;
            self.fold = fold;
            self.side = side;
            self.expanded.clear();
        }
        self.layout
            .get_or_insert_with(|| Rc::new(self.script.layout(side, fold, &self.expanded)))
            .clone()
    }
}
impl EditorTab {
    pub(super) fn tracked_comparison(&self) -> Option<bool> {
        match &self.diff_original.as_ref()?.source {
            Source::Staged => Some(true),
            Source::Index => Some(false),
            _ => None,
        }
    }
    pub(super) fn refresh_comparison(&mut self, index: &str, head: Option<&String>) {
        let Some(staged) = self.tracked_comparison() else {
            return;
        };
        let Some(state) = self.diff_original.as_mut() else {
            return;
        };
        let before = if staged {
            let Some(text) = head else {
                return;
            };
            text.as_str()
        } else {
            index
        };
        if state.left.as_ref() == before && (!staged || self.content == index) {
            return;
        }
        if staged {
            debug_assert!(self.read_only);
            self.content = index.to_owned();
            self.saved.clone_from(&self.content);
            self.cursor_line = self
                .cursor_line
                .min(editor_line_count(&self.content).saturating_sub(1));
            self.cursor_col = 0;
            self.restore_position = true;
        }
        state.left = before.into();
        state.script = Default::default();
        state.left_selection = None;
        state.review = None;
        state.layout = None;
        state.highlights.clear();
    }
    pub(super) fn comparison(&self) -> bool {
        self.diff_original
            .as_ref()
            .is_some_and(|state| !state.snapshot())
    }
}

mod actions;
mod paint;
mod review;
mod view;
pub(super) use view::Frame;

impl VSCodeClone {
    fn comparison_folding(&self) -> Option<Folding> {
        self.custom_setting("diffEditor.hideUnchangedRegions.enabled", false)
            .then(|| Folding {
                minimum: self
                    .num_setting("diffEditor.hideUnchangedRegions.minimumLineCount", 3.)
                    .clamp(1., 10000.) as usize,
                context: self
                    .num_setting("diffEditor.hideUnchangedRegions.contextLineCount", 3.)
                    .clamp(0., 1000.) as usize,
            })
    }
    pub(super) fn draw_diff_editor(&mut self, ui: &mut Ui, rect: Rect) -> Option<Rect> {
        let ignore = self.custom_setting("diffEditor.ignoreTrimWhitespace", true);
        let tab = self.tabs.get_mut(self.active_tab)?;
        let state = tab.diff_original.as_mut()?;
        state.update(&tab.content, ignore);
        if std::mem::take(&mut state.initial)
            && let Some(change) = state.script.changes.first()
        {
            tab.cursor_line = change
                .new
                .start
                .min(state.script.new_count.saturating_sub(1));
            tab.cursor_col = 0;
            tab.restore_position = true;
        }
        if state.review.is_some() {
            self.draw_review(ui, rect);
            return None;
        }
        let frame = self.comparison_frame(ui, rect)?;
        self.draw_code_editor(ui, frame.right, Some(&frame));
        self.comparison_controls(ui, &frame);
        Some(frame.right)
    }
}
pub(super) use files::git_text;

/// Gutter marks and the diff viewer use the same alignment. Line numbers
/// for additions/changes are one based. A deletion is anchored at the gap.
pub(super) fn gutter_changes(index: &str, current: &str) -> Vec<(usize, char)> {
    let mut out = Vec::new();
    for change in Script::new(index, current, false).changes {
        if change.new.is_empty() {
            out.push((change.new.start.saturating_sub(1), '-'));
        } else {
            let code = if change.old.is_empty() { '+' } else { '~' };
            out.extend(change.new.map(|i| (i + 1, code)));
        }
    }
    out
}
