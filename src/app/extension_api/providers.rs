//! Passive language features. The native buffer retains its original offsets
//! while hints and CodeLens are inserted into the presentation layer only.
use super::*;
mod paint;
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Clone, Debug)]
pub(in crate::app) enum Callback {
    Extension {
        owner: String,
        message: Value,
    },
    Language {
        language: String,
        command: String,
        arguments: Vec<Value>,
    },
}
impl Callback {
    fn new(extension: &str, msg: &Value, item: &Value) -> Option<Self> {
        let index = item["action"].as_u64()?;
        Some(Self::Extension {
            owner: extension.into(),
            message: json!({
                "type":"featureCommand","id":msg["id"],"request":msg["request"],"file":msg["file"],"index":index
            }),
        })
    }
    pub(in crate::app) fn server(language: &str, value: &Value) -> Option<Self> {
        let command = value["command"].as_str()?.trim();
        if command.is_empty() {
            return None;
        }
        Some(Self::Language {
            language: language.into(),
            command: command.into(),
            arguments: value["arguments"].as_array().cloned().unwrap_or_default(),
        })
    }

    pub(in crate::app) fn run(&self, app: &mut VSCodeClone) {
        match self {
            Self::Extension { owner, message } => app.extension_host.send_to(owner, message),
            Self::Language {
                language,
                command,
                arguments,
            } => {
                if let Some(server) = app.server_for(language) {
                    server.execute_command(command, arguments.clone());
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(in crate::app) struct Label {
    pub line: usize,
    pub utf16: usize,
    pub label: String,
    pub tip: String,
    pub action: Option<Callback>,
    pub parameter: bool,
    pub left: bool,
    pub right: bool,
}
impl Label {
    fn parse(owner: &str, msg: &Value, item: &Value) -> Option<Self> {
        let label = item["label"].as_str()?.replace(['\n', '\r', '\t'], " ");
        if label.is_empty() {
            return None;
        }
        Some(Self {
            line: item["position"]["line"].as_u64()? as usize,
            utf16: item["position"]["character"].as_u64()? as usize,
            label: label.chars().take(500).collect(),
            tip: item["tooltip"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(2048)
                .collect(),
            action: Callback::new(owner, msg, item),
            parameter: item["kind"] == 2,
            left: item["left"] == true,
            right: item["right"] == true,
        })
    }
}

#[derive(Default)]
struct Results {
    version: u64,
    folds: Vec<(usize, usize)>,
    lenses: Vec<Label>,
    hints: Vec<Label>,
}

#[derive(Default)]
pub(in crate::app) struct Features {
    // File -> extension and provider. One provider cannot replace another.
    results: HashMap<String, BTreeMap<(String, u64), Results>>,
}
impl Features {
    pub(in crate::app) fn remove(&mut self, owner: &str) {
        self.results.retain(|_, providers| {
            providers.retain(|(id, _), _| id != owner);
            !providers.is_empty()
        });
    }
    pub(super) fn forget(&mut self, closed: &Value) {
        for file in closed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            self.results.remove(file);
        }
    }
    fn update(
        &mut self,
        owner: &str,
        msg: &Value,
        file: &str,
        version: u64,
        id: u64,
        items: &[Value],
    ) {
        let providers = self.results.entry(file.to_owned()).or_default();
        let key = (owner.to_owned(), id);
        if items.is_empty() {
            providers.remove(&key);
            return;
        }
        let mut result = Results {
            version,
            ..Default::default()
        };
        match msg["kind"].as_str() {
            Some("folds") => {
                result.folds = items
                    .iter()
                    .take(10000)
                    .filter_map(|range| {
                        let start = range[0].as_u64()? as usize;
                        let end = range[1].as_u64()? as usize;
                        (end > start).then_some((start, end.saturating_add(1)))
                    })
                    .collect()
            }
            Some(kind @ ("lens" | "hints")) => {
                let entries = items
                    .iter()
                    .take(3000)
                    .filter_map(|item| Label::parse(owner, msg, item))
                    .collect();
                if kind == "lens" {
                    result.lenses = entries;
                } else {
                    result.hints = entries;
                }
            }
            _ => return,
        }
        providers.insert(key, result);
    }
    fn for_tab(
        &self,
        tab: &EditorTab,
        host: &crate::exthost::ExtensionHostManager,
    ) -> Option<impl Iterator<Item = &Results>> {
        if self.results.is_empty() {
            return None;
        }
        let file = uri(tab)?;
        let entries = self.results.get(&file)?;
        let version = host.model.get(&file)?["version"].as_u64()?;
        Some(entries.values().filter(move |r| r.version == version))
    }
}

#[derive(Clone, Debug)]
struct Suggestion {
    span: Range<usize>,
    cursor: usize,
    source: String,
    display: String,
    snippet: bool,
    callback: Option<Callback>,
}

#[derive(Debug)]
pub(in crate::app) struct Inline {
    owner: String,
    id: u64,
    version: u64,
    file: String,
    view: u64,
    pub line: usize,
    pub col: usize,
    selected: usize,
    items: Vec<Suggestion>,
}
impl Inline {
    pub(in crate::app) fn text(&self) -> &str {
        &self.items[self.selected].display
    }
    fn applies(&self, tab: &EditorTab, host: &crate::exthost::ExtensionHostManager) -> bool {
        tab.view_id == self.view
            && tab.text_editable()
            && tab.cursor_line == self.line
            && tab.cursor_col == self.col
            && !tab.multi.active()
            && host.model.current(&self.file, self.version, &tab.content)
    }
    fn candidate(tab: &EditorTab, item: &Value, owner: &str, msg: &Value) -> Option<Suggestion> {
        let line = tab.cursor_line;
        let raw = item["text"].as_str()?;
        if raw.is_empty() || raw.len() > 256 * 1024 {
            return None;
        }
        let range = &item["range"];
        if range["start"]["line"] != line || range["end"]["line"] != line {
            return None;
        }
        let start = byte_index_at_utf16(
            &tab.content,
            line,
            range["start"]["character"].as_u64()? as usize,
        );
        let end = byte_index_at_utf16(
            &tab.content,
            line,
            range["end"]["character"].as_u64()? as usize,
        );
        let cursor = byte_index_at(&tab.content, line, tab.cursor_col);
        if start > cursor || cursor > end {
            return None;
        }
        let snippet = item["snippet"] == true;
        let source = raw.replace("\r\n", "\n");
        let preview = if snippet {
            suggest::preview_snippet(&source)
        } else {
            source.clone()
        };
        let before = tab.content.get(start..cursor)?;
        let after = tab.content.get(cursor..end)?;
        let display = preview
            .strip_prefix(before)?
            .strip_suffix(after)?
            .to_owned();
        if display.is_empty() {
            return None;
        }
        Some(Suggestion {
            source,
            display,
            snippet,
            span: start..end,
            cursor,
            callback: Callback::new(owner, msg, item),
        })
    }
}

impl VSCodeClone {
    pub(in crate::app) fn receive_features(&mut self, owner: &str, msg: &Value) {
        let (Some(file), Some(version), Some(id), Some(items)) = (
            msg["file"].as_str(),
            msg["version"].as_u64(),
            msg["id"].as_u64(),
            msg["items"].as_array(),
        ) else {
            return;
        };
        if !self.workspace_trusted
            || !self.extension_host.is_running(owner)
            || !self
                .extension_host
                .model
                .get(file)
                .is_some_and(|doc| doc["version"] == version)
        {
            return;
        }
        if msg["kind"] != "inline" {
            self.features.update(owner, msg, file, version, id, items);
            return;
        }
        if self
            .ghost_text
            .as_ref()
            .is_some_and(|g| g.owner == owner && g.id == id)
        {
            self.ghost_text = None;
        }
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if items.is_empty()
            || self.editor_selection_len > 0
            || !self.custom_setting("editor.inlineSuggest.enabled", true)
            || msg["view"] != tab.view_id
            || msg["position"]["line"] != tab.cursor_line
        {
            return;
        }
        let utf16 = tab
            .content
            .split('\n')
            .nth(tab.cursor_line)
            .unwrap_or_default()
            .chars()
            .take(tab.cursor_col)
            .map(char::len_utf16)
            .sum::<usize>();
        if msg["position"]["character"] != utf16 {
            return;
        }
        let items = items
            .iter()
            .take(30)
            .filter_map(|item| Inline::candidate(tab, item, owner, msg))
            .collect::<Vec<_>>();
        if items.is_empty() {
            return;
        }
        let ghost = Inline {
            owner: owner.into(),
            id,
            file: file.into(),
            view: tab.view_id,
            version,
            line: tab.cursor_line,
            col: tab.cursor_col,
            selected: 0,
            items,
        };
        if ghost.applies(tab, &self.extension_host) {
            self.ghost_text = Some(ghost);
        }
    }

    pub(in crate::app) fn active_folds(&self) -> Vec<(usize, usize)> {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return Vec::new();
        };
        let mut result = Vec::new();
        if let Some(entries) = self.features.for_tab(tab, &self.extension_host) {
            let last = editor_line_count(&tab.content).saturating_sub(1);
            for entry in entries {
                result.extend(
                    entry
                        .folds
                        .iter()
                        .copied()
                        .filter(|&(a, b)| a < last && b <= last + 1),
                );
            }
        }
        if let Some(ranges) = tab
            .path
            .as_ref()
            .and_then(|p| self.lsp_folding_ranges.get(p))
        {
            result.extend(ranges);
        }
        result
    }

    pub(in crate::app) fn inline_visible(&self) -> bool {
        self.ghost_text.as_ref().is_some_and(|g| {
            self.tabs
                .get(self.active_tab)
                .is_some_and(|tab| g.applies(tab, &self.extension_host))
        }) && self.editor_focused
            && self.snippet_tabstops.is_empty()
            && self.editor_selection_len == 0
            && !self.suggest.visible()
            && self.custom_setting("editor.inlineSuggest.enabled", true)
    }

    pub(in crate::app) fn inline_action(&mut self, action: &str) {
        match action {
            "inline-trigger" => {
                self.editor_focus_request = true;
                self.extension_host
                    .broadcast(&json!({"type":"inlineTrigger"}));
            }
            "inline-hide" => {
                self.ghost_text = None;
                self.extension_host.broadcast(&json!({"type":"inlineHide"}));
            }
            "inline-next" | "inline-prev" => {
                if let Some(g) = &mut self.ghost_text {
                    g.selected = if action == "inline-next" {
                        (g.selected + 1) % g.items.len()
                    } else {
                        (g.selected + g.items.len() - 1) % g.items.len()
                    };
                }
            }
            _ => self.accept_inline(action == "inline-word"),
        }
    }
    pub(in crate::app) fn accept_inline(&mut self, word: bool) {
        let Some(ghost) = self.ghost_text.take() else {
            return;
        };
        let Some(_) = self
            .tabs
            .get(self.active_tab)
            .filter(|tab| ghost.applies(tab, &self.extension_host))
        else {
            return;
        };
        let suggestion = &ghost.items[ghost.selected];
        if word {
            let partial = next_word(&suggestion.display);
            if partial.len() < suggestion.display.len() {
                self.insert_inline(
                    partial,
                    suggestion.cursor..suggestion.cursor,
                    suggestion.cursor,
                    false,
                );
                return;
            }
        }
        self.insert_inline(
            &suggestion.source,
            suggestion.span.clone(),
            suggestion.cursor,
            suggestion.snippet,
        );
        if let Some(callback) = &suggestion.callback {
            callback.run(self);
        }
    }
}

fn next_word(tail: &str) -> &str {
    let body = tail.trim_start();
    let mut chars = body.char_indices();
    let Some((_, first)) = chars.next() else {
        return tail;
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let end = chars
        .find(|(_, c)| word(*c) != word(first) || c.is_whitespace())
        .map_or(body.len(), |(i, _)| i);
    &tail[..tail.len() - body.len() + end]
}

#[test]
fn inline_partial_accept_includes_leading_spaces_and_handles_unicode() {
    assert_eq!(next_word("  first_word  and"), "  first_word");
    assert_eq!(next_word(" βeta.γ"), " βeta");
    assert_eq!(next_word("() => foo"), "()");
    assert_eq!(next_word("   "), "   ");
}

#[test]
fn folding_range_includes_the_last_line_specified_by_the_provider() {
    let mut features = Features::default();
    features.update(
        "hello",
        &json!({"kind":"folds"}),
        "doc",
        1,
        1,
        &[json!([0, 2])],
    );
    let ranges = &features.results["doc"].values().next().unwrap().folds;
    let lines = ["open", "text", "end", "next"];
    assert_eq!(
        folded_hidden_lines_with_ranges(&lines, &HashSet::from([0]), ranges),
        HashSet::from([1, 2])
    );
}
