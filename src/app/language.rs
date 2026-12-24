//! Connect language servers to the active document and keep inactive
//! languages in sync so edits across files use the same version.
use super::*;
use serde_json::{Value, json};
use std::time::Duration;
mod connections;
mod edits;

impl VSCodeClone {
    pub(super) fn clear_lsp_session_state(&mut self) {
        self.suggest.close();
        self.lsp_code_action_last = None;
        self.lsp_workspace_symbol_query.clear();
        self.lsp_hover_request = None;
        self.lsp_hover_last = None;
        self.lsp_hover_text = None;
        self.pending_lsp_hover = None;
        self.lsp_definition_request = None;
        self.lsp_signature_request = None;
        self.lsp_signature_last = None;
        self.lsp_signature_text = None;
        self.lsp_references_request = None;
        self.lsp_rename_request = None;
        self.lsp_format_request = None;
        self.lsp_code_action_request = None;
        self.lsp_code_actions.clear();
        self.lsp_inlay_request = None;
        self.lsp_inlay_last = None;
        self.lsp_semantic_request = None;
        self.lsp_document_highlight_request = None;
        self.lsp_document_highlight_last = None;
        self.lsp_folding_request = None;
        self.lsp_symbols_request = None;
        self.lsp_workspace_symbol_request = None;
        self.lsp_workspace_symbols.clear();
        self.pending_lsp_signature = None;
        self.lsp_selection_request = None;
        self.lsp_selection_ranges.clear();
        self.lsp_selection_apply = None;
    }

    pub(super) fn poll_lsp(&mut self, ctx: &egui::Context) {
        self.sync_language_servers(ctx);
        self.query_suggestions();
        if self
            .lsp_definition_request
            .as_ref()
            .is_some_and(|(_, started)| started.elapsed() > std::time::Duration::from_millis(1200))
        {
            self.lsp_definition_request = None;
            self.fallback_go_to_definition();
        }
        for client in self.lsp_suspended.values_mut() {
            for message in client.poll() {
                if let Some((path, diagnostics)) = lsp_publish_diagnostics(&message) {
                    self.lsp_diagnostics.insert(path, diagnostics);
                } else if message["method"] == "workspace/applyEdit"
                    && let Some(id) = message.get("id")
                {
                    let _ = client.respond(
                        id.clone(),
                        json!({"applied":false,"failureReason":"The active editor has changed."}),
                    );
                }
            }
        }
        let Some(client) = self.lsp.as_mut() else {
            return;
        };
        let messages = client.poll();
        if messages.is_empty() {
            return;
        }
        ctx.request_repaint();
        for message in messages {
            if std::env::var_os("RUST_CODE_LSP_LOG").is_some() {
                eprintln!(
                    "lsp message: {}",
                    serde_json::to_string(&message)
                        .unwrap_or_default()
                        .chars()
                        .take(500)
                        .collect::<String>()
                );
            }
            if message.get("method").and_then(Value::as_str) == Some("workspace/applyEdit") {
                let applied = message
                    .get("params")
                    .and_then(|params| params.get("edit"))
                    .is_some_and(|edit| self.apply_rename_workspace_edit(edit));
                if let Some(request_id) = message.get("id").cloned() {
                    if let Some(lsp) = &mut self.lsp {
                        let _ = lsp.respond(request_id, json!({"applied": applied}));
                    }
                }
                continue;
            }
            if let Some((path, diagnostics)) = lsp_publish_diagnostics(&message) {
                self.lsp_diagnostics.insert(path, diagnostics);
            }
            let id = message.get("id").and_then(Value::as_u64);
            if message.get("method").is_some() {
                continue;
            }
            let stale = message.pointer("/error/code").and_then(Value::as_i64) == Some(-32801);
            self.suggest.receive_lsp(id, &message);
            if let Some((request_id, path, line, col)) = self.lsp_hover_request.clone() {
                if id == Some(request_id) {
                    if message.get("error").is_some() {
                        self.lsp_hover_text = None;
                    } else {
                        let result = message.get("result").cloned().unwrap_or(Value::Null);
                        let contents = result.get("contents").cloned().unwrap_or(Value::Null);
                        let text = plain_hover_text(&lsp_markup_text(&contents));
                        let empty = text.is_empty();
                        if std::env::var_os("RUST_CODE_LSP_LOG").is_some() {
                            eprintln!("hover response {line}:{col} empty={empty}");
                        }
                        self.lsp_hover_text = if empty {
                            None
                        } else {
                            Some((path, line, col, text))
                        };
                    }
                    self.lsp_hover_request = None;
                }
            }
            if let Some((request_id, path, line, col)) = self.lsp_signature_request.clone() {
                if id == Some(request_id) {
                    if message.get("error").is_some() {
                        self.lsp_signature_text = None;
                    } else {
                        let result = message.get("result").cloned().unwrap_or(Value::Null);
                        let signatures = result
                            .get("signatures")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        let active = result
                            .get("activeSignature")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as usize;
                        if let Some(signature) =
                            signatures.get(active).or_else(|| signatures.first())
                        {
                            let label = signature
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let docs = plain_hover_text(&lsp_markup_text(
                                &signature
                                    .get("documentation")
                                    .cloned()
                                    .unwrap_or(Value::Null),
                            ));
                            let parameter = result
                                .get("activeParameter")
                                .or_else(|| signature.get("activeParameter"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0)
                                + 1;
                            let info = if docs.is_empty() {
                                format!("parameter {parameter}")
                            } else {
                                format!(
                                    "parameter {parameter} — {}",
                                    docs.lines().next().unwrap_or("")
                                )
                            };
                            self.lsp_signature_text = if label.is_empty() {
                                None
                            } else {
                                Some((path, line, col, label, info))
                            };
                        } else {
                            self.lsp_signature_text = None;
                        }
                    }
                    self.lsp_signature_request = None;
                }
            }
            if let Some((request_id, query)) = self.lsp_workspace_symbol_request.clone() {
                if id == Some(request_id) {
                    let mut symbols = Vec::new();
                    for symbol in message
                        .get("result")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let Some(name) = symbol.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        let Some(uri) = symbol
                            .get("location")
                            .and_then(|location| location.get("uri"))
                            .and_then(Value::as_str)
                        else {
                            continue;
                        };
                        let Some(path) = path_from_file_uri(uri) else {
                            continue;
                        };
                        let start = symbol
                            .get("location")
                            .and_then(|location| location.get("range"))
                            .and_then(|range| range.get("start"))
                            .cloned()
                            .unwrap_or_default();
                        let line = start.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let col =
                            start.get("character").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let kind = symbol.get("kind").and_then(Value::as_u64).unwrap_or(13);
                        symbols.push((name.to_string(), path, line, col, kind));
                        if symbols.len() >= 30 {
                            break;
                        }
                    }
                    self.lsp_workspace_symbols = symbols;
                    self.picker.dirty = true;
                    self.lsp_workspace_symbol_query = query;
                    self.lsp_workspace_symbol_request = None;
                }
            }
            if let Some((request_id, path, hash)) = self.lsp_symbols_request.clone() {
                if id == Some(request_id) {
                    let mut symbols = Vec::new();
                    if let Some(result) = message.get("result").and_then(Value::as_array) {
                        if result
                            .first()
                            .is_some_and(|symbol| symbol.get("location").is_some())
                        {
                            for symbol in result {
                                let name = symbol
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                let kind = symbol.get("kind").and_then(Value::as_u64).unwrap_or(13);
                                let line = symbol
                                    .get("location")
                                    .and_then(|location| location.get("range"))
                                    .and_then(|range| range.get("start"))
                                    .and_then(|start| start.get("line"))
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0)
                                    as usize;
                                if !name.is_empty() {
                                    symbols.push((line, name, kind, 0));
                                }
                            }
                        } else {
                            flatten_document_symbols(result, 0, &mut symbols);
                        }
                    }
                    symbols.sort_by_key(|(line, _, _, _)| *line);
                    self.lsp_symbols.insert(path.clone(), symbols);
                    self.picker.dirty = true;
                    self.lsp_symbols_requested.insert(path, hash);
                    self.lsp_symbols_request = None;
                }
            }
            if let Some((request_id, path, hash)) = self.lsp_semantic_request.clone() {
                if id == Some(request_id) {
                    let mut tokens = Vec::new();
                    let data = message
                        .get("result")
                        .and_then(|result| result.get("data"))
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let mut line = 0usize;
                    let mut col = 0usize;
                    for chunk in data.chunks_exact(5) {
                        let delta_line = chunk[0].as_u64().unwrap_or(0) as usize;
                        let delta_start = chunk[1].as_u64().unwrap_or(0) as usize;
                        let length = chunk[2].as_u64().unwrap_or(0) as usize;
                        let type_index = chunk[3].as_u64().unwrap_or(0) as usize;
                        line = line.saturating_add(delta_line);
                        col = if delta_line == 0 {
                            col.saturating_add(delta_start)
                        } else {
                            delta_start
                        };
                        let kind = self
                            .lsp
                            .as_ref()
                            .and_then(|lsp| lsp.token_types.get(type_index))
                            .cloned()
                            .unwrap_or_default();
                        tokens.push((line, col, length, kind));
                    }
                    self.lsp_semantic_tokens.insert(path.clone(), tokens);
                    self.lsp_semantic_requested.insert(path, hash);
                    self.lsp_semantic_request = None;
                }
            }
            if let Some((request_id, path, _, _)) = self.lsp_document_highlight_request.clone() {
                if id == Some(request_id) {
                    let mut highlights = Vec::new();
                    for highlight in message
                        .get("result")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let Some(range) = highlight.get("range") else {
                            continue;
                        };
                        let start = range.get("start").cloned().unwrap_or_default();
                        let end = range.get("end").cloned().unwrap_or_default();
                        let line = start.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let col =
                            start.get("character").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let end_col =
                            end.get("character").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let end_line =
                            end.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                        if end_line == line && end_col > col {
                            highlights.push((line, col, end_col - col));
                        }
                    }
                    self.lsp_document_highlights.insert(path, highlights);
                    self.lsp_document_highlight_request = None;
                }
            }
            if let Some((request_id, path, hash)) = self.lsp_folding_request.clone() {
                if id == Some(request_id) {
                    let mut ranges = Vec::new();
                    for range in message
                        .get("result")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let start =
                            range.get("startLine").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let end =
                            range.get("endLine").and_then(Value::as_u64).unwrap_or(0) as usize;
                        if end > start {
                            ranges.push((start, end.saturating_add(1)));
                        }
                    }
                    ranges.sort_unstable();
                    ranges.dedup();
                    self.lsp_folding_ranges.insert(path.clone(), ranges);
                    self.lsp_folding_requested.insert(path, hash);
                    self.lsp_folding_request = None;
                }
            }
            if self.lsp_inlay_request.is_some() && self.lsp_inlay_request == id {
                if message.get("error").is_none() {
                    if let Some((path, _, _)) = self.lsp_inlay_last.clone() {
                        let mut hints = Vec::new();
                        for hint in message
                            .get("result")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let position = hint.get("position").cloned().unwrap_or_default();
                            let line =
                                position.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let col = position
                                .get("character")
                                .and_then(Value::as_u64)
                                .unwrap_or(0) as usize;
                            let label = hint.get("label").cloned().unwrap_or(Value::Null);
                            let text = if let Some(text) = label.as_str() {
                                text.to_string()
                            } else {
                                label
                                    .as_array()
                                    .map(|parts| {
                                        parts
                                            .iter()
                                            .filter_map(|part| {
                                                part.get("value").and_then(Value::as_str)
                                            })
                                            .collect::<String>()
                                    })
                                    .unwrap_or_default()
                            };
                            if !text.is_empty() {
                                hints.push((line, col, text));
                            }
                        }
                        if std::env::var_os("RUST_CODE_LSP_LOG").is_some() {
                            eprintln!("stored {} inlay hints for {:?}", hints.len(), path);
                        }
                        self.lsp_inlay_hints.insert(path, hints);
                    }
                }
                self.lsp_inlay_request = None;
            }
            if self.lsp_code_action_request.is_some() && self.lsp_code_action_request == id {
                let mut actions = Vec::new();
                for action in message
                    .get("result")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(title) = action.get("title").and_then(Value::as_str) else {
                        continue;
                    };
                    if let Some(edit) = action.get("edit") {
                        actions.push((title.to_string(), json!({"edit": edit.clone()})));
                    } else if let Some(command) = action.get("command") {
                        actions.push((title.to_string(), json!({"command": command.clone()})));
                    }
                    if actions.len() >= 8 {
                        break;
                    }
                }
                for action in actions {
                    if !self
                        .lsp_code_actions
                        .iter()
                        .any(|(title, _)| title == &action.0)
                    {
                        self.lsp_code_actions.push(action);
                    }
                }
                self.lsp_code_action_request = None;
            }
            if self.lsp_rename_request.is_some() && self.lsp_rename_request == id {
                if message.get("error").is_none() {
                    let result = message.get("result").cloned().unwrap_or(Value::Null);
                    if !result.is_null() {
                        self.apply_rename_workspace_edit(&result);
                    }
                } else if let Some(error) =
                    message.pointer("/error/message").and_then(Value::as_str)
                {
                    self.notify(format!("Rename cancelled. {error}"));
                }
                self.lsp_rename_request = None;
            }
            if let Some((request_id, path, expand)) = self.lsp_selection_request.clone() {
                if id == Some(request_id) {
                    let mut positions = Vec::new();
                    if let Some(first) = message
                        .get("result")
                        .and_then(Value::as_array)
                        .and_then(|items| items.first())
                    {
                        flatten_selection_ranges(first, &mut positions);
                    }
                    let mut ranges = Vec::new();
                    if let Some(tab) = self
                        .tabs
                        .iter()
                        .find(|tab| tab.path.as_ref() == Some(&path))
                    {
                        for (start_line, start_col, end_line, end_col) in positions {
                            let start_byte =
                                byte_index_at_utf16(&tab.content, start_line, start_col);
                            let end_byte = byte_index_at_utf16(&tab.content, end_line, end_col);
                            if end_byte > start_byte {
                                ranges.push((
                                    tab.content[..start_byte].chars().count(),
                                    tab.content[..end_byte].chars().count(),
                                ));
                            }
                        }
                    }
                    ranges.sort_by_key(|(start, end)| end - start);
                    ranges.dedup();
                    self.lsp_selection_ranges = ranges;
                    self.lsp_selection_apply = Some(expand);
                    self.lsp_selection_request = None;
                }
            }
            if let Some((request_id, path)) = self.lsp_format_request.clone() {
                if id == Some(request_id) {
                    if let Some(edits) = message["result"].as_array() {
                        self.apply_text_edits(&path, edits);
                    } else if let Some(error) =
                        message.pointer("/error/message").and_then(Value::as_str)
                    {
                        self.notify(format!("Formatting cancelled. {error}"));
                    }
                    self.lsp_format_request = None;
                }
            }
            if self.lsp_references_request.is_some() && self.lsp_references_request == id {
                let mut results = Vec::new();
                for location in message
                    .get("result")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(uri) = location.get("uri").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(path) = path_from_file_uri(uri) else {
                        continue;
                    };
                    let start = location
                        .get("range")
                        .and_then(|range| range.get("start"))
                        .cloned()
                        .unwrap_or_default();
                    let line = start.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let line_text = self
                        .tabs
                        .iter()
                        .find(|tab| tab.path.as_ref() == Some(&path))
                        .and_then(|tab| tab.content.lines().nth(line).map(str::to_string))
                        .or_else(|| {
                            fs::read_to_string(&path)
                                .ok()
                                .and_then(|content| content.lines().nth(line).map(str::to_string))
                        })
                        .unwrap_or_default();
                    results.push((path, line + 1, line_text));
                }
                results.sort();
                results.dedup();
                if self.peek_references_pending {
                    self.peek_references_pending = false;
                    let word = self.reference_query.clone();
                    if results.is_empty() {
                        self.peek_references = Some((word, Vec::new()));
                    } else {
                        self.peek_references = Some((word, results));
                    }
                } else {
                    self.peek_references = Some((self.reference_query.clone(), results));
                }
                self.lsp_references_request = None;
            }
            if let Some((request_id, _)) = self.lsp_definition_request {
                if id == Some(request_id) {
                    self.lsp_definition_request = None;
                    if stale {
                        continue;
                    }
                    let result = message.get("result").cloned().unwrap_or(Value::Null);
                    let first = if result.is_array() {
                        result
                            .as_array()
                            .and_then(|items| items.first())
                            .cloned()
                            .unwrap_or(Value::Null)
                    } else {
                        result
                    };
                    let uri = first
                        .get("targetUri")
                        .or_else(|| first.get("uri"))
                        .and_then(Value::as_str);
                    let range = first
                        .get("targetSelectionRange")
                        .or_else(|| first.get("targetRange"))
                        .or_else(|| first.get("range"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    if let Some(path) = uri.and_then(path_from_file_uri) {
                        if path.is_file() {
                            let start = range.get("start").cloned().unwrap_or_default();
                            let line =
                                start.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let col = start.get("character").and_then(Value::as_u64).unwrap_or(0)
                                as usize;
                            self.open_at(path, Some(picker::Address::from_lsp(line, col)), false);
                        } else {
                            self.fallback_go_to_definition();
                        }
                    } else {
                        self.fallback_go_to_definition();
                    }
                }
            }
        }
    }
}
