use super::*;
use serde_json::json;

fn kind(n: u64) -> &'static str {
    match n {
        2 => "method",
        3 => "function",
        4 => "constructor",
        5 => "field",
        6 => "variable",
        7 => "class",
        8 => "interface",
        9 => "module",
        10 => "property",
        12 => "value",
        13 => "enum",
        14 => "keyword",
        15 => "snippet",
        17 => "file",
        19 => "folder",
        20 => "enum-member",
        21 => "constant",
        22 => "struct",
        23 => "event",
        24 => "operator",
        25 => "type-parameter",
        _ => "word",
    }
}

impl Item {
    fn update(&mut self, value: &Value) {
        if let Some(text) = value.get("insertText").and_then(Value::as_str) {
            self.insert = Some(text.into());
        }
        if let Some(text) = value.get("filterText").and_then(Value::as_str) {
            self.filter = Some(text.into());
        }
        if let Some(text) = value.get("sortText").and_then(Value::as_str) {
            self.sort = Some(text.into());
        }
        if let Some(text) = value.get("detail").and_then(Value::as_str) {
            self.detail = text.into();
        }
        if let Some(doc) = value.get("documentation") {
            self.documentation = plain_hover_text(&lsp_markup_text(doc));
        }
        if let Some(format) = value.get("insertTextFormat").and_then(Value::as_u64) {
            self.snippet = format == 2;
        }
        if let Some(edit) = value.get("textEdit").filter(|edit| edit.is_object()) {
            self.edit = Some(edit.clone());
        }
        if let Some(extra) = value.get("additionalTextEdits").and_then(Value::as_array) {
            self.additional.clone_from(extra);
        }
    }
    fn from_value(value: &Value, extension: bool, defaults: Option<&Value>) -> Option<Self> {
        let label = value.get("label")?.as_str()?;
        if label.is_empty() {
            return None;
        }
        let code = value.get("kind").and_then(Value::as_u64).unwrap_or(0);
        let mut item = Self::new(
            label,
            if extension {
                extension_completion_kind(code)
            } else {
                kind(code)
            },
        );
        if let Some(defaults) = defaults {
            item.snippet = defaults.get("insertTextFormat").and_then(Value::as_u64) == Some(2);
            if let Some(edit) = defaults.get("editRange") {
                item.edit = Some(if edit.get("start").is_some() {
                    json!({"range":edit})
                } else {
                    edit.clone()
                });
                item.insert = value
                    .get("textEditText")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
        }
        item.update(value);
        if !extension {
            item.resolve = Some(Arc::new(value.clone()));
        }
        Some(item)
    }
}

impl State {
    pub(in crate::app) fn receive_lsp(&mut self, id: Option<u64>, message: &Value) {
        let Some(id) = id else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.lsp_request == Some(id) {
            session.lsp_request = None;
            let result = &message["result"];
            let defaults = result.get("itemDefaults");
            let list = result
                .as_array()
                .or_else(|| result.get("items")?.as_array());
            let mut rows: Vec<_> = list
                .into_iter()
                .flatten()
                .take(items::LIMIT)
                .filter_map(|v| Item::from_value(v, false, defaults))
                .collect();
            if !rows.is_empty() {
                rows.append(&mut session.providers);
                session.providers = rows;
                session.refresh();
            }
        } else if session.resolving.as_ref().is_some_and(|(i, _)| *i == id) {
            let (_, label) = session.resolving.take().unwrap();
            if let Some(value) = message.get("result").filter(|v| v.is_object()) {
                for item in session
                    .providers
                    .iter_mut()
                    .chain(&mut session.items)
                    .filter(|item| item.label == label && item.resolve.is_some())
                {
                    item.update(value);
                }
            }
        }
    }
    pub(in crate::app) fn receive_extension(&mut self, event: &Value) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(id) = event.get("requestId").and_then(Value::as_u64) else {
            return;
        };
        if session.extension_request != Some(id) {
            return;
        }
        session.providers.extend(
            event["items"]
                .as_array()
                .into_iter()
                .flatten()
                .take(items::LIMIT)
                .filter_map(|v| Item::from_value(v, true, None)),
        );
        session.refresh();
    }
}

impl VSCodeClone {
    // Runs immediately after syncing textDocument/didChange, so providers see
    // exactly the document used to compute the completion position.
    pub(in crate::app) fn query_suggestions(&mut self) {
        if !self.workspace_trusted {
            return;
        }
        let Some(session) = self.suggest.session.as_mut() else {
            return;
        };
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| session.applies_to(t))
        else {
            return;
        };
        let Some(path) = session
            .path
            .as_ref()
            .filter(|p| self.scope.root(p).is_some())
        else {
            return;
        };
        let language = picker::language_id(&Self::language_for(tab))
            .unwrap_or_else(|| Self::extension_language(path));
        let active = self.lsp.is_some() && self.lsp_language.as_deref() == path_lsp_language(path);
        if !session.sent {
            let line = session.position.0;
            let before = &tab.content[..session.cursor];
            let column = before
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .encode_utf16()
                .count();
            if active && let Some(lsp) = self.lsp.as_mut() {
                session.lsp_request = lsp.completion(path, line, session.position.1);
            }
            let providers: Vec<_> = self
                .extension_completion_providers
                .iter()
                .filter(|(_, _, languages)| {
                    languages
                        .iter()
                        .any(|lang| lang == "*" || lang == &language)
                })
                .collect();
            if !providers.is_empty() {
                self.extension_completion_sequence += 1;
                let id = self.extension_completion_sequence;
                session.extension_request = Some(id);
                for (extension, provider, _) in providers {
                    self.extension_host.send_to(
                        extension,
                        &json!({
                            "type":"completionRequest","requestId":id,"providerId":provider,
                            "file":path.to_string_lossy(),"language":language,"text":tab.content,
                            "line":line,"character":column,"offset":before.encode_utf16().count(),
                            "triggerKind":0
                        }),
                    );
                }
            }
            session.sent = true;
        }
        if !active || session.resolving.is_some() {
            return;
        }
        if let Some(item) = session.items.get(session.selected)
            && let Some(raw) = &item.resolve
            && session.resolved.insert(item.label.clone())
            && let Some(lsp) = self.lsp.as_mut()
            && let Some(id) = lsp.completion_item_resolve((**raw).clone())
        {
            session.resolving = Some((id, item.label.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_results_stay_bound_to_their_request() {
        let mut state = State {
            session: Some(Session {
                lsp_request: Some(3),
                prefix: "ba".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let message = json!({"result":{"items":[{"label":"banana","kind":3,"sortText":"2"},{"label":"bass","kind":6,"sortText":"1"}]}});
        state.receive_lsp(Some(2), &message);
        assert!(state.session.as_ref().unwrap().items.is_empty());
        state.receive_lsp(Some(3), &message);
        let rows = &state.session.as_ref().unwrap().items;
        assert_eq!(rows[0].label, "bass");
        assert_eq!(rows[1].kind, "function");
        state.close();
        state.receive_lsp(Some(3), &message);
        assert!(!state.visible());
    }
    #[test]
    fn extension_keeps_human_label_separate_from_the_inserted_snippet() {
        let value =
            json!({"kind":14,"label":"Method","insertText":"fn $1($2) {}","insertTextFormat":2});
        let item = Item::from_value(&value, true, None).unwrap();
        assert_eq!(item.label, "Method");
        assert_eq!(item.insert.as_deref(), Some("fn $1($2) {}"));
        assert!(item.snippet);
    }
}
