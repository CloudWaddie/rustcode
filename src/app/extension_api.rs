//! Bridge between native workbench documents and the local extension API.
//! A document is identified by URI. Views have independent selections and
//! scroll positions even when two columns share the same text and version.
mod commands;
mod decorations;
pub(super) use decorations::{Decorations, Plan as DecorationPlan};
mod files;
mod providers;
mod quick;
use super::*;
pub(super) use files::FileChanges;
pub(super) use providers::{Callback, Features, Inline, Label};
pub(super) use quick::Quick;
use serde_json::{Value, json};

const MAX_DOCUMENT: usize = 2 * 1024 * 1024;
const MAX_TOTAL: usize = 16 * 1024 * 1024;

fn at(text: &str, value: &Value) -> Option<usize> {
    let line = usize::try_from(value["line"].as_u64()?).ok()?;
    let character = usize::try_from(value["character"].as_u64()?).ok()?;
    let offset = byte_index_at_utf16(text, line, character);
    Some(text[..offset].chars().count())
}
fn selected(text: &str, value: &Value) -> Option<(usize, usize)> {
    let anchor = value.get("anchor").unwrap_or(&value["start"]);
    let active = value.get("active").unwrap_or(&value["end"]);
    Some((at(text, anchor)?, at(text, active)?))
}
pub(super) fn uri(tab: &EditorTab) -> Option<String> {
    if let Some((_, uri)) = &tab.virtual_document {
        return Some(uri.clone());
    }
    if let Some(path) = &tab.path {
        return Some(path.to_string_lossy().into_owned());
    }
    if tab.title.starts_with("Untitled-") {
        return Some(format!("untitled:{}", tab.title));
    }
    None
}

impl VSCodeClone {
    fn text_document_data(tab: &EditorTab, file: &str, language: &str) -> Value {
        json!({"file":file,"text":tab.content,"language":language,"eol":if tab.crlf{2}else{1},
            "encoding":encoding_state_name(tab.encoding),"dirty":tab.dirty()})
    }

    fn editor_data(&self, tab: &EditorTab, group: usize, file: &str) -> Value {
        let (mut size, mut spaces, detect) = self.indentation_defaults(tab);
        if detect {
            (size, spaces) = tab.detected_indent.resolve((size, spaces));
        }
        if let Some(value) = tab.indent_override {
            (size, spaces) = value;
        }
        let selection = tab
            .selection_request
            .or(tab.viewport.selection)
            .unwrap_or_else(|| tab.primary_span(0, 0));
        let text = tab.content.as_str();
        let index = tab
            .multi
            .active()
            .then(|| multicursor::TextIndex::new(text));
        let point = |at: usize| {
            let (line, character) = if let Some(index) = &index {
                let (row, col) = index.position_in_line(at);
                (
                    row,
                    index.row(row).chars().take(col).map(char::len_utf16).sum(),
                )
            } else {
                line_utf16_col_at_char(text, at)
            };
            json!({"line":line,"character":character})
        };
        let selections = std::iter::once(selection)
            .chain(tab.multi.extra.iter().copied())
            .map(|(a, b)| json!({"anchor":point(a),"active":point(b)}))
            .collect::<Vec<_>>();
        let vp = &tab.viewport;
        let row = (vp.offset.y / editor_line_height()).floor() as usize;
        // CodeLens and multiline suggestions reserve display rows without
        // source positions. Keep the public range in document coordinates.
        let height = (tab.viewport_height / editor_line_height()).ceil() as usize;
        let bottom = row.saturating_add(height.max(1)).min(vp.lines.len());
        let real_line = |line: &usize| *line < vp.first.len();
        let last = vp.lines[..bottom].iter().rev().copied().find(real_line);
        let first = vp.lines[row.min(bottom)..bottom]
            .iter()
            .copied()
            .find(real_line)
            .or(last)
            .unwrap_or(0);
        let last = last.unwrap_or(first);
        let end = text
            .split('\n')
            .nth(last)
            .map_or(0, |line| line.encode_utf16().count());
        json!({"view":tab.view_id,"file":file,"column":group+1,
            "selections":selections,"ranges":[{"start":{"line":first,"character":0},"end":{"line":last,"character":end}}],
            "options":{"tabSize":size,"indentSize":size,"insertSpaces":spaces,"cursorStyle":1,"lineNumbers":if self.str_setting("editor.lineNumbers","on")=="off"{0}else{1}}})
    }

    pub(super) fn sync_extension_editor_state(&mut self) {
        if !self.workspace_trusted || !self.extension_host.infos.iter().any(|i| i.executable) {
            return;
        }
        let mut editors = vec![];
        let mut present = HashSet::new();
        let mut changes = vec![];
        let mut active = None;
        let mut budget = MAX_TOTAL;
        let mut collect = |tab: &EditorTab, group: usize, visible: bool| {
            if (tab.virtual_document.is_none()
                && (!tab.editable()
                    || tab.trust_ui
                    || tab.image.is_some()
                    || tab.notebook_editor()))
                || tab.content.len() > MAX_DOCUMENT
            {
                return;
            }
            let Some(file) = uri(tab) else { return };
            if !present.contains(&file) {
                if tab.content.len() > budget {
                    return;
                }
                let old = self.extension_host.model.get(&file);
                if let Some(path) = tab.path.as_deref() {
                    if self.scope.root(path).is_none() {
                        return;
                    }
                    // Recheck the actual target on open or external changes.
                    if old.is_none_or(|prior| prior["text"].as_str() != Some(&tab.content))
                        && path
                            .canonicalize()
                            .is_ok_and(|p| self.scope.root(&p).is_none())
                    {
                        return;
                    }
                }
                budget -= tab.content.len();
                present.insert(file.clone());
                let lang = picker::language_id(&Self::language_for(tab))
                    .unwrap_or_else(|| Self::extension_language(Path::new(&file)));
                if old.is_none_or(|prior| {
                    prior["language"] != lang
                        || prior["dirty"] != tab.dirty()
                        || prior["encoding"] != encoding_state_name(tab.encoding)
                        || prior["eol"] != if tab.crlf { 2 } else { 1 }
                        || prior["text"].as_str() != Some(tab.content.as_str())
                }) {
                    changes.push(Self::text_document_data(tab, &file, &lang));
                }
            }
            if visible && tab.markdown_mode == tabs::MarkdownMode::Source {
                if group == self.focused_editor_group {
                    active = Some(tab.view_id)
                }
                editors.push(self.editor_data(tab, group, &file));
            }
        };
        // Visible documents take precedence over background tabs when the
        // workspace exceeds the extension transport's memory budget.
        for visible in [true, false] {
            for group in 0..self.grid.len() {
                let (tabs, index) = self.group(group);
                for (i, tab) in tabs.iter().enumerate() {
                    if (i == index) == visible {
                        collect(tab, group, visible);
                    }
                }
            }
        }
        self.decorations
            .update(&self.extension_host.model, &editors, &changes);
        if let Some(delta) =
            self.extension_host
                .model
                .update(present, changes, Value::Array(editors), active)
        {
            self.features.forget(&delta["closed"]);
            self.extension_host.broadcast(&delta);
        }
    }

    pub(super) fn extension_view(&self, file: &str, view: Option<u64>) -> Option<(usize, usize)> {
        for group in std::iter::once(self.grid.loaded).chain(0..self.grid.len()) {
            let (tabs, active) = self.group(group);
            let matches = |t: &EditorTab| {
                view.is_none_or(|id| id == t.view_id) && uri(t).as_deref() == Some(file)
            };
            if tabs.get(active).is_some_and(matches) {
                return Some((group, active));
            }
            if let Some(index) = tabs.iter().position(matches) {
                return Some((group, index));
            }
        }
        None
    }

    fn extension_file(&self, raw: &str) -> Result<PathBuf, String> {
        let path = self.workspace.join(raw);
        let target = path
            .canonicalize()
            .map_err(|e| format!("Cannot open {}. {e}", path.display()))?;
        if self.scope.root(&path).is_none()
            || self.scope.root(&target).is_none()
            || !target.is_file()
        {
            return Err("Open a file in a trusted workspace folder.".into());
        }
        if target
            .metadata()
            .is_ok_and(|m| m.len() > (MAX_DOCUMENT * 2) as u64)
        {
            return Err("This file exceeds the extension document size limit.".into());
        }
        Ok(path)
    }
    pub(super) fn extension_selection(&mut self, request: &Value, reveal: bool) {
        let Some(file) = request["file"].as_str() else {
            return;
        };
        let Some((group, index)) = self.extension_view(file, request["view"].as_u64()) else {
            return;
        };
        let original = self.grid.loaded;
        self.mount(group);
        let tab = &mut self.tabs[index];
        if request["version"]
            .as_u64()
            .is_none_or(|v| self.extension_host.model.current(file, v, &tab.content))
        {
            if reveal {
                if let Some(line) = request["range"]["start"]["line"].as_u64() {
                    let line = (line as usize).min(tab.viewport.first.len().saturating_sub(1));
                    let first = tab.viewport.first.get(line).copied().unwrap_or(line);
                    let h = editor_line_height();
                    let height = tab.viewport_height.max(h);
                    let y = first as f32 * h;
                    let offset = tab.viewport.offset.y;
                    let outside = y < offset || y + h > offset + height;
                    let scroll = match request["how"].as_u64() {
                        Some(3) => y,
                        Some(1) => y - height * 0.5,
                        Some(2) if outside => y - height * 0.5,
                        _ if outside => {
                            if y < offset {
                                y
                            } else {
                                y + h - height
                            }
                        }
                        _ => offset,
                    }
                    .max(0.);
                    tab.viewport.offset.y = scroll;
                    if self.active_tab == index {
                        self.editor_scroll_target = Some(scroll)
                    }
                }
            } else if let Some(ranges) = request["selections"].as_array() {
                let spans = ranges
                    .iter()
                    .take(10000)
                    .filter_map(|value| selected(&tab.content, value))
                    .collect::<Vec<_>>();
                if !spans.is_empty() {
                    tab.set_spans(spans, true);
                    tab.viewport.selection = tab.selection_request;
                    if index == self.active_tab && group == self.focused_editor_group {
                        self.editor_cursor_restore = true;
                    }
                }
            }
        }
        self.mount(original);
    }
}
impl VSCodeClone {
    pub(super) fn extension_document_request(&mut self, extension: &str, request: &Value) {
        let id = &request["id"];
        let response = match self.handle_document_request(extension, request) {
            Ok(result) => json!({"type":"documentResponse","id":id,"result":result}),
            Err(message) => json!({"type":"documentResponse","id":id,"error":message}),
        };
        // Resolve a promise only after the extension has seen the new model.
        self.sync_extension_editor_state();
        self.extension_host.send_to(extension, &response);
    }
    fn handle_document_request(
        &mut self,
        extension: &str,
        request: &Value,
    ) -> Result<Value, String> {
        if !self.workspace_trusted {
            return Err("The workspace is restricted.".into());
        }
        let file = request["file"].as_str().unwrap_or_default();
        let content = request["content"].as_str().unwrap_or("");
        let language = request["language"].as_str().unwrap_or("plaintext");
        if content.len() > MAX_DOCUMENT {
            return Err("This document is too large for the extension host.".into());
        }
        let original = self.grid.loaded;
        match request["action"].as_str().unwrap_or_default() {
            "trash" => self.extension_trash(file, request["recursive"] == true),
            "open" => {
                if let Some(data) = self.extension_host.model.get(file) {
                    return Ok(data.clone());
                }
                if file.is_empty() || file.starts_with("untitled:") {
                    self.untitled_count += 1;
                    let title = format!("untitled:Untitled-{}", self.untitled_count);
                    return Ok(
                        json!({"file":title,"language":language,"text":content,"dirty":!content.is_empty(),"version":1,"eol":1}),
                    );
                }
                let path = self.extension_file(file)?;
                let mut tab = EditorTab::file(path.clone());
                if let Some(codec) = request["encoding"]
                    .as_str()
                    .and_then(encoding_from_state_name)
                {
                    tab.reopen_with(codec).map_err(|e| e.to_string())?;
                }
                self.apply_file_association(&mut tab);
                if !tab.editable() || tab.content.len() > MAX_DOCUMENT {
                    return Err("This file cannot be opened as an extension text document.".into());
                }
                let lang = picker::language_id(&Self::language_for(&tab))
                    .unwrap_or_else(|| Self::extension_language(&path));
                Ok(Self::text_document_data(&tab, file, &lang))
            }
            "show" => {
                let options = &request["options"];
                let column = options["viewColumn"].as_i64().unwrap_or(-1);
                let existing = self.extension_view(file, None);
                let preserve = options["preserveFocus"] == true;
                let previous = self.grid.id(self.focused_editor_group);
                let preview = options["preview"] == true;
                let path = if Path::new(file).is_absolute() {
                    Some(self.extension_file(file)?)
                } else {
                    None
                };
                if column == -2 {
                    if let Some(path) = &path {
                        self.focus_destination(path, true)
                    } else {
                        self.new_group(self.side_direction());
                    }
                } else if column > 0 {
                    self.focus_group_number(((column - 1) as usize).min(self.grid.len()));
                } else if let Some((group, _)) = existing {
                    self.focus_group(group)
                }
                if let Some(path) = path {
                    self.open_here(path, preview);
                    let tab = &mut self.tabs[self.active_tab];
                    if tab.has_notebook_path() {
                        tab.notebook_source = true;
                    }
                    if tab.vector() {
                        tab.image = None
                    }
                } else if let Some(index) = self
                    .tabs
                    .iter()
                    .position(|t| uri(t).as_deref() == Some(file))
                {
                    self.select_tab(index);
                } else {
                    let mut tab = if let Some((group, index)) = existing {
                        let mut copy = self.group(group).0[index].clone();
                        copy.view_id = session::new_editor_id();
                        copy
                    } else if let Some(id) = file
                        .strip_prefix("untitled:Untitled-")
                        .and_then(|s| s.parse::<usize>().ok())
                        .filter(|i| *i <= self.untitled_count)
                    {
                        let mut tab = EditorTab::untitled(id);
                        tab.content = content.replace("\r\n", "\n");
                        tab
                    } else {
                        let parsed =
                            url::Url::parse(file).map_err(|_| "Invalid virtual document URI.")?;
                        if matches!(parsed.scheme(), "file" | "untitled") {
                            return Err("Invalid virtual document URI.".into());
                        }
                        let mut tab = EditorTab::untitled(0);
                        tab.virtual_document = Some((extension.into(), file.to_owned()));
                        tab.title = parsed
                            .path_segments()
                            .and_then(|mut parts| parts.next_back())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(parsed.scheme())
                            .chars()
                            .take(160)
                            .collect();
                        tab.content = content.replace("\r\n", "\n");
                        tab.saved.clone_from(&tab.content);
                        tab.read_only = true;
                        tab.preview = preview;
                        tab
                    };
                    tab.language_override = picker::language_label(language);
                    self.tabs.push(tab);
                    self.select_tab(self.tabs.len() - 1);
                }
                let tab = self
                    .tabs
                    .get_mut(self.active_tab)
                    .ok_or("Could not open a text editor.")?;
                if let Some(span) = selected(&tab.content, &options["selection"]) {
                    tab.set_spans(vec![span], true);
                    tab.viewport.selection = Some(span);
                }
                let view = tab.view_id;
                if preserve
                    && let Some(index) = (0..self.grid.len()).find(|&i| self.grid.id(i) == previous)
                {
                    self.focus_group(index);
                }
                Ok(json!(view))
            }
            "save" => {
                let Some((group, index)) = self.extension_view(file, None) else {
                    return Ok(json!(false));
                };
                let tab = &self.group(group).0[index];
                if !tab.editable()
                    || request["version"]
                        .as_u64()
                        .is_none_or(|v| !self.extension_host.model.current(file, v, &tab.content))
                {
                    return Ok(json!(false));
                }
                if !tab.dirty() {
                    return Ok(json!(true));
                }
                self.mount(group);
                let success = self.save_document(index, false, false);
                self.mount(original);
                Ok(json!(success))
            }
            "saveAll" => {
                let mut success = true;
                for group in 0..self.grid.len() {
                    self.mount(group);
                    for index in 0..self.tabs.len() {
                        let tab = &self.tabs[index];
                        if tab.editable()
                            && tab.dirty()
                            && (tab.path.is_some() || request["includeUntitled"] == true)
                            && uri(tab)
                                .is_some_and(|file| self.extension_host.model.get(&file).is_some())
                        {
                            success &= self.save_document(index, false, false);
                        }
                    }
                }
                self.mount(original);
                Ok(json!(success))
            }
            "language" => {
                let label = picker::language_label(language).ok_or("Unknown language mode.")?;
                if self.extension_host.model.get(file).is_none() {
                    return Err("The document is not open.".into());
                }
                for tab in self
                    .tabs
                    .iter_mut()
                    .chain(self.grid.other_tabs_mut())
                    .filter(|t| uri(t).as_deref() == Some(file))
                {
                    tab.language_override = Some(label.clone());
                }
                self.activate_language_ids(&[language]);
                Ok(json!(true))
            }
            "snippet" => {
                let Some(tab) = self
                    .tabs
                    .get_mut(self.active_tab)
                    .filter(|tab| tab.text_editable() && request["view"] == tab.view_id)
                else {
                    return Ok(json!(false));
                };
                if request["version"]
                    .as_u64()
                    .is_none_or(|v| !self.extension_host.model.current(file, v, &tab.content))
                {
                    return Ok(json!(false));
                }
                let ranges = request["ranges"]
                    .as_array()
                    .ok_or("Expected a snippet insertion range.")?;
                let spans: Vec<_> = ranges
                    .iter()
                    .filter_map(|r| selected(&tab.content, r))
                    .collect();
                if spans.len() != 1 {
                    return Ok(json!(false));
                }
                let (a, b) = spans[0];
                tab.set_spans(spans, true);
                self.editor_selection_start = a.min(b);
                self.editor_selection_end = a.max(b);
                self.editor_selection_len = a.abs_diff(b);
                self.insert_template(
                    request["snippet"].as_str().ok_or("Expected a snippet.")?,
                    None,
                );
                Ok(json!(true))
            }
            _ => Err("Unknown extension document request.".into()),
        }
    }
    pub(super) fn update_virtual_document(&mut self, extension: &str, msg: &Value) {
        let Some(file) = msg["file"].as_str() else {
            return;
        };
        let Some(text) = msg["text"].as_str().filter(|s| s.len() <= MAX_DOCUMENT) else {
            return;
        };
        for tab in self.tabs.iter_mut().chain(self.grid.other_tabs_mut()) {
            if tab
                .virtual_document
                .as_ref()
                .is_some_and(|(owner, key)| owner == extension && key == file)
            {
                tab.content = text.replace("\r\n", "\n");
                tab.saved.clone_from(&tab.content);
            }
        }
    }
}
impl VSCodeClone {
    fn merge_extension_problems(&mut self, path: PathBuf) {
        let items = self.extension_host.diagnostics.extension_problems(&path);
        if items.is_empty() {
            self.extension_diagnostics.remove(&path);
        } else {
            self.extension_diagnostics.insert(path, items);
        }
    }
    pub(super) fn clear_extension_problems(&mut self, extension: &str, id: Option<u64>) {
        for path in self.extension_host.clear_diagnostics(extension, id) {
            self.merge_extension_problems(path);
        }
    }
    pub(super) fn set_extension_problems(&mut self, extension: &str, event: &Value) {
        if !self.workspace_trusted {
            return;
        }
        let Some(file) = event["file"].as_str() else {
            return;
        };
        let path = PathBuf::from(file);
        if self.scope.root(&path).is_none()
            || path
                .canonicalize()
                .is_ok_and(|p| self.scope.root(&p).is_none())
        {
            return;
        }
        let items = event["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                ["start", "end"].iter().all(|k| {
                    let point = &item["range"][k];
                    point["line"].as_u64().is_some() && point["character"].as_u64().is_some()
                })
            })
            .take(10000)
            .cloned()
            .collect();
        self.extension_host.set_diagnostics(
            extension,
            event["id"].as_u64().unwrap_or(0),
            &path,
            Value::Array(items),
        );
        self.merge_extension_problems(path);
    }
}
