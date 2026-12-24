//! Stage a provider's workspace edit in memory. A failure in the last
//! file must leave the first file untouched. Closed files join the workbench
//! as dirty editors so save, undo, conflicts, encoding and hot exit still work.
use super::*;
use std::collections::BTreeMap;

type Checked<T> = Result<T, &'static str>;
const INVALID: &str = "The provider returned an invalid edit.";
const OUTSIDE: &str = "The edit includes a file outside this trusted workspace.";
const CHANGED: &str = "The document changed after the request was sent.";
mod protocol;
mod resources;
mod stages;
use protocol::{Change, Edit, Version};
use resources::{Action, Origin, Tree};

fn operations(message: &Value) -> Checked<Vec<Value>> {
    message["operations"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .filter(|operation| operation["kind"] != "eol")
        .map(|operation| {
            let kind = operation["kind"].as_str().ok_or(INVALID)?;
            let range = match kind {
                "insert" => {
                    let p = operation.get("position").ok_or(INVALID)?;
                    json!({"start":p,"end":p})
                }
                "replace" | "delete" => operation.get("range").ok_or(INVALID)?.clone(),
                _ => return Err(INVALID),
            };
            let text = if kind == "delete" {
                ""
            } else {
                operation["value"].as_str().ok_or(INVALID)?
            };
            Ok(json!({"range":range,"newText":text}))
        })
        .collect()
}

struct Source<'a> {
    text: &'a str,
    lines: Vec<usize>,
}
impl<'a> Source<'a> {
    fn new(text: &'a str) -> Self {
        let lines = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, lines }
    }
    fn offset(&self, point: &Value) -> Checked<usize> {
        let (line, mut units) = json_position(point).ok_or(INVALID)?;
        let start = *self.lines.get(line).ok_or(INVALID)?;
        let end = self
            .lines
            .get(line + 1)
            .map_or(self.text.len(), |next| next - 1);
        let slice = &self.text[start..end];
        if slice.is_ascii() {
            return if units <= slice.len() {
                Ok(start + units)
            } else {
                Err(INVALID)
            };
        }
        for (i, ch) in slice.char_indices() {
            if units == 0 {
                return Ok(start + i);
            }
            units = units.checked_sub(ch.len_utf16()).ok_or(INVALID)?;
        }
        if units == 0 { Ok(end) } else { Err(INVALID) }
    }
}

struct Replacement {
    start: usize,
    end: usize,
    text: String,
}
struct Prepared {
    text: String,
    // Ranges relative to the original document, in editor character units.
    shifts: Vec<Vec<(usize, usize, usize)>>,
}
impl Prepared {
    fn new(original: &str, edits: &[Value]) -> Checked<Self> {
        let source = Source::new(original);
        let mut deltas = Vec::with_capacity(edits.len());
        for edit in edits {
            let range = &edit["range"];
            let start = source.offset(&range["start"])?;
            let end = source.offset(&range["end"])?;
            if end < start {
                return Err(INVALID);
            }
            let text = edit["newText"]
                .as_str()
                .ok_or(INVALID)?
                .replace("\r\n", "\n");
            deltas.push(Replacement { start, end, text });
        }
        // Stable ordering keeps multiple insertions at one offset in the
        // order supplied by the provider, ahead of a following replacement.
        deltas.sort_by_key(|edit| (edit.start, edit.end));
        let mut text = String::with_capacity(original.len());
        let mut shifts = Vec::with_capacity(deltas.len());
        let (mut at, mut chars) = (0, 0);
        for delta in deltas {
            if delta.start < at {
                return Err("The provider returned overlapping edits.");
            }
            let prefix = &original[at..delta.start];
            text.push_str(prefix);
            text.push_str(&delta.text);
            let start = chars + prefix.chars().count();
            chars = start + original[delta.start..delta.end].chars().count();
            shifts.push((start, chars, delta.text.chars().count()));
            at = delta.end;
        }
        text.push_str(&original[at..]);
        Ok(Self {
            text,
            shifts: vec![shifts],
        })
    }

    fn cursor(&self, old: usize) -> usize {
        self.shifts.iter().fold(old, |old, stage| {
            let (mut previous, mut at) = (0, 0);
            for &(start, end, len) in stage {
                if old < start {
                    break;
                }
                at += start - previous;
                if old < end {
                    return at + (old - start).min(len);
                }
                at += len;
                previous = end;
            }
            at + old.saturating_sub(previous)
        })
    }

    fn apply(self, tab: &mut EditorTab, eol: Option<bool>) {
        let crlf = eol.unwrap_or(tab.crlf);
        if self.text == tab.content && tab.crlf == crlf {
            return;
        }
        tab.selection_request = tab.selection_request.or(tab.viewport.selection);
        tab.finish_edit();
        tab.crlf = crlf;
        let caret = char_index_at_line_col(&tab.content, tab.cursor_line, tab.cursor_col);
        let (anchor, head) = tab.selection_request.unwrap_or((caret, caret));
        let next = (self.cursor(anchor), self.cursor(head));
        for (a, b) in &mut tab.multi.extra {
            *a = self.cursor(*a);
            *b = self.cursor(*b);
        }
        tab.selection_request = Some(next);
        tab.content = self.text;
        (tab.cursor_line, tab.cursor_col) = line_col_at_char(&tab.content, next.1);
        tab.pairs = typing::Pairs::default();
        tab.restore_position = false;
        tab.preview = false;
        tab.finish_edit();
    }
}

enum Target {
    Existing(u64),
    Closed(Box<EditorTab>),
}

struct Staged {
    target: Target,
    edit: Prepared,
    crlf: Option<bool>,
}

impl VSCodeClone {
    pub(in crate::app) fn apply_text_edits(&mut self, path: &Path, edits: &[Value]) {
        let mut batch = Edit::default();
        batch.text(path.to_owned(), None, edits.to_vec(), None);
        self.submit_workspace_edit(Ok(batch), Reply::None);
    }

    pub(in crate::app) fn apply_extension_edit(&mut self, extension: &str, value: &Value) {
        let original = self.grid.loaded;
        let result = operations(value).and_then(|ops| {
            if !self.workspace_trusted {
                return Err(OUTSIDE);
            }
            let file = value["file"].as_str().ok_or(INVALID)?;
            let (group, index) = self
                .extension_view(file, value["view"].as_u64())
                .ok_or(CHANGED)?;
            self.mount(group);
            let (before, rest) = self.tabs.split_at_mut(index);
            let (tab, after) = rest.split_first_mut().ok_or(CHANGED)?;
            if !tab.text_editable() || self.extension_host.model.get(file).is_none() {
                return Err(OUTSIDE);
            }
            if let Some(version) = value["version"].as_u64()
                && !self
                    .extension_host
                    .model
                    .current(file, version, &tab.content)
            {
                return Err(CHANGED);
            }
            let eol = protocol::eol(value)?;
            Prepared::new(&tab.content, &ops)?.apply(tab, eol);
            for peer in before
                .iter_mut()
                .chain(after)
                .chain(self.grid.other_tabs_mut())
            {
                if tab.same_document(peer) {
                    tab.update_copy(peer);
                }
            }
            self.last_edit_at = Some(std::time::Instant::now());
            Ok(())
        });
        self.mount(original);
        self.sync_extension_editor_state();
        if let Err(error) = result {
            self.notify(format!("Could not apply changes. {error}"));
        }
        self.extension_host.send_to(
            extension,
            &json!({"type":"editResult","id":value["id"],"success":result.is_ok()}),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edit(start: usize, end: usize, value: &str) -> Value {
        json!({"range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},"newText":value})
    }
    #[test]
    fn multiple_insertions_preserve_order_and_utf16_offsets() {
        let source = "🦀 old name\nend";
        let prepared = Prepared::new(
            source,
            &[
                edit(7, 11, "title"),
                edit(3, 3, "first "),
                edit(3, 3, "second "),
                edit(3, 6, "new"),
            ],
        )
        .unwrap();
        assert_eq!(prepared.text, "🦀 first second new title\nend");
        assert_eq!(prepared.cursor(2), 15);
        assert_eq!(prepared.cursor(10), 24);
        let mut tab = EditorTab::untitled(1);
        tab.content = source.into();
        tab.selection_request = Some((2, 10));
        prepared.apply(&mut tab, None);
        assert_eq!(tab.selection_request, Some((15, 24)));
        assert!(tab.undo_edit(false));
        assert_eq!(tab.content, source);
        assert_eq!(tab.selection_request, Some((2, 10)));
        assert!(tab.undo_edit(true));
        assert_eq!(tab.content, "🦀 first second new title\nend");
    }
    #[test]
    fn invalid_ranges_cannot_be_silently_clamped() {
        let source = "🦀 ab\nc";
        for set in [
            vec![edit(1, 3, "X")],
            vec![edit(0, 1, "X")],
            vec![edit(3, 2, "X")],
            vec![edit(2, 900, "X")],
            vec![edit(0, 3, "X"), edit(2, 4, "Y")],
            vec![edit(2, 5, "X"), edit(3, 3, "Y")],
            vec![json!({"newText":"missing range"})],
        ] {
            assert!(Prepared::new(source, &set).is_err());
        }
    }
    #[test]
    fn multiline_edits_and_final_empty_line() {
        let source = "one\n🦀 two\n";
        let value = json!({"range":{"start":{"line":1,"character":2},"end":{"line":2,"character":0}},"newText":"\r\nnew\r\n"});
        let prepared = Prepared::new(source, &[value]).unwrap();
        assert_eq!(prepared.text, "one\n🦀\nnew\n");
    }
    #[test]
    fn resource_operations_and_annotations_retain_document_order() {
        let path = std::env::temp_dir().join("sandbox #文.rs");
        let uri = crate::lsp::file_uri(&path);
        let change =
            json!({"textDocument":{"uri":uri,"version":7},"edits":[edit(0,0,"use item;\n")]});
        let value = json!({"documentChanges":[change,{"kind":"delete","uri":uri,"annotationId":"id"}],
            "changeAnnotations":{"id":{"label":"Remove original","needsConfirmation":true}}});
        let plan = Edit::server(&value).unwrap();
        assert!(matches!(
            &plan.changes[..],
            [
                Change::Text {
                    version: Some(Version::Server(7)),
                    ..
                },
                Change::File(resources::Operation::Delete { .. })
            ]
        ));
        assert_eq!(plan.confirmations, ["Remove original"]);
        assert!(
            Edit::server(&json!({"changes":{"https://example.org/":[edit(0,0,"X")]}})).is_err()
        );
        assert!(
            Edit::server(&json!({"documentChanges":[change,{"kind":"unknown","uri":uri}]}))
                .is_err()
        );
    }
}
// The request outlives the frame in which it arrived. Remember the actual
// provider so focus changes cannot route a response to another process.
enum Reply {
    None,
    Extension(String, Option<Value>, Value),
    Server(String, Option<Value>, Value),
}

pub(in crate::app) struct Review {
    batch: Edit,
    reply: Reply,
    observed: resources::Observed,
}

impl Reply {
    fn owner(&self) -> String {
        match self {
            Self::Extension(owner, ..) => owner.clone(),
            Self::Server(language, ..) => format!("lsp:{language}"),
            Self::None => "workspace-edit".to_owned(),
        }
    }
}

impl VSCodeClone {
    fn submit_workspace_edit(&mut self, batch: Checked<Edit>, reply: Reply) {
        let plan = batch.and_then(|batch| {
            self.prepare_workspace_edit(&batch)
                .map(|plan| (plan, batch))
        });
        let result = match plan {
            Err(e) => Err(e),
            Ok((plan, batch)) => {
                if let Some(detail) = plan.review(&self.scope, &batch) {
                    let owner = reply.owner();
                    self.request_edit_review(
                        owner,
                        detail,
                        Review {
                            batch,
                            reply,
                            observed: plan.tree.observed,
                        },
                    );
                    return;
                }
                self.commit_plan(plan)
            }
        };
        self.respond_workspace_edit(reply, result);
    }
    pub(in crate::app) fn finish_workspace_review(&mut self, review: Review, approved: bool) {
        let Review {
            batch,
            reply,
            observed,
        } = review;
        let result = if approved {
            self.prepare_workspace_edit(&batch).and_then(|plan| {
                if observed != plan.tree.observed {
                    return Err(CHANGED);
                }
                self.commit_plan(plan)
            })
        } else {
            Err("Edit cancelled.")
        };
        self.respond_workspace_edit(reply, result);
    }

    fn respond_workspace_edit(&mut self, reply: Reply, result: Checked<()>) {
        if let Err(error) = result
            && error != "Edit cancelled."
        {
            self.notify(format!("Could not apply changes. {error}"));
        }
        self.sync_extension_editor_state();
        let success = result.is_ok();
        match reply {
            Reply::None => {}
            Reply::Extension(owner, id, command) => {
                if let Some(id) = id {
                    self.extension_host.send_to(
                        &owner,
                        &json!({"type":"editResult","id":id,"success":success}),
                    );
                }
                if success
                    && let Some(name) = command["command"].as_str().filter(|name| !name.is_empty())
                {
                    let args = command["arguments"].as_array().cloned().unwrap_or_default();
                    self.extension_host.send_to(
                        &owner,
                        &json!({"type":"codeActionCommand","command":name,"args":args}),
                    );
                }
            }
            Reply::Server(language, id, command) => {
                if let Some(client) = self.server_for(&language) {
                    if let Some(id) = id {
                        let mut answer = json!({"applied":success});
                        if let Err(e) = result {
                            answer["failureReason"] = e.into();
                        }
                        let _ = client.respond(id, answer);
                    }
                    if success
                        && let Some(name) =
                            command["command"].as_str().filter(|name| !name.is_empty())
                    {
                        let args = command["arguments"].as_array().cloned().unwrap_or_default();
                        let _ = client.execute_command(name, args);
                    }
                }
            }
        }
    }

    pub(in crate::app) fn apply_server_edit(
        &mut self,
        language: &str,
        id: Option<Value>,
        value: &Value,
    ) {
        self.submit_workspace_edit(
            Edit::server(value),
            Reply::Server(language.into(), id, Value::Null),
        );
    }
    pub(in crate::app) fn apply_extension_workspace_edit(&mut self, owner: &str, value: &Value) {
        self.submit_workspace_edit(
            Edit::extension(value),
            Reply::Extension(owner.into(), value.get("id").cloned(), Value::Null),
        );
    }
    pub(in crate::app) fn apply_code_action(&mut self, payload: &Value) {
        let command = if payload["command"].is_string() {
            payload.clone()
        } else {
            payload["command"].clone()
        };
        if let Some(owner) = payload["provider"].as_str() {
            self.submit_workspace_edit(
                Edit::extension(payload),
                Reply::Extension(owner.into(), None, command),
            );
        } else if let Some(language) = payload["language"].as_str() {
            let edit = payload
                .get("edit")
                .map(Edit::server)
                .unwrap_or_else(|| Ok(Edit::default()));
            self.submit_workspace_edit(edit, Reply::Server(language.into(), None, command));
        }
    }
}
