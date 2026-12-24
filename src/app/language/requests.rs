//! Requests that outlive editor focus. A client can update many visible
//! documents at once. Results require the original server AND text version.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Feature {
    Symbols,
    Semantic,
    Folds,
    Hints,
    Lenses,
    ResolveLens(usize),
    Rename,
    Format,
}
use Feature::*;

#[derive(Clone, Debug)]
struct Ticket {
    path: PathBuf,
    language: String,
    version: (u64, u64),
    feature: Feature,
}
#[derive(Default)]
struct Requested {
    version: (u64, u64),
    features: HashSet<Feature>,
    range: Option<(usize, usize)>,
}
#[derive(Default)]
pub(in crate::app) struct Requests {
    pending: HashMap<u64, Ticket>,
    documents: HashMap<PathBuf, Requested>,
    symbols: HashMap<String, Option<u64>>,
    query: Option<String>,
    pub(in crate::app) lenses: HashMap<PathBuf, Vec<extension_api::Label>>,
}

impl Requests {
    pub(super) fn forget(&mut self, path: &Path) {
        self.documents.remove(path);
        self.lenses.remove(path);
        self.pending.retain(|_, entry| entry.path != path);
    }
    pub(super) fn remove_server(&mut self, language: &str) {
        self.symbols.remove(language);
        self.pending.retain(|_, entry| entry.language != language);
    }
    pub(super) fn refresh(&mut self, language: &str, feature: Feature) {
        for (path, queried) in &mut self.documents {
            if path_lsp_language(path) == Some(language) {
                queried.features.remove(&feature);
                if feature == Hints {
                    queried.range = None;
                }
                if feature == Lenses {
                    self.lenses.remove(path);
                }
            }
        }
        self.pending.retain(|_, t| {
            t.language != language
                || (t.feature != feature
                    && !(feature == Lenses && matches!(t.feature, ResolveLens(_))))
        });
    }

    fn insert(
        &mut self,
        id: u64,
        path: &Path,
        language: &str,
        feature: Feature,
        version: (u64, u64),
    ) {
        let entry = Ticket {
            path: path.to_owned(),
            language: language.into(),
            version,
            feature,
        };
        self.pending.insert(id, entry);
    }
    fn take(&mut self, id: u64, language: &str) -> Option<Ticket> {
        if self.pending.get(&id)?.language != language {
            return None;
        }
        self.pending.remove(&id)
    }

    pub(super) fn observe(
        &mut self,
        client: &mut LspClient,
        path: &Path,
        language: &str,
        version: (u64, u64),
        visible: (usize, usize),
        hints: bool,
        lenses: bool,
    ) {
        let doc = self.documents.entry(path.to_owned()).or_default();
        let changed = doc.version != version;
        let scroll = doc.range != Some(visible);
        if changed {
            *doc = Requested {
                version,
                ..Default::default()
            };
            self.lenses.remove(path);
        }
        if changed || scroll && hints {
            self.pending.retain(|&id, t| {
                if t.path == path && (changed && t.version != version || t.feature == Hints) {
                    client.cancel(id);
                    false
                } else {
                    true
                }
            });
        }
        let mut requests = vec![];
        if doc.features.insert(Symbols) {
            requests.push((Symbols, client.document_symbols(path)));
        }
        if doc.features.insert(Semantic) {
            requests.push((Semantic, client.semantic_tokens(path)));
        }
        if doc.features.insert(Folds) {
            requests.push((Folds, client.folding_ranges(path)));
        }
        if lenses && doc.features.insert(Lenses) {
            requests.push((Lenses, client.code_lenses(path)));
        }
        if hints && doc.range != Some(visible) {
            doc.range = Some(visible);
            requests.push((Hints, client.inlay_hints(path, visible.0, visible.1)));
        }
        for (feature, id) in requests {
            if let Some(id) = id {
                self.insert(id, path, language, feature, version);
            }
        }
    }
}

pub(super) fn visible_range(tab: &EditorTab) -> (usize, usize) {
    let vp = &tab.viewport;
    let row = (vp.offset.y / editor_line_height()).floor() as usize;
    let first = vp
        .lines
        .iter()
        .skip(row)
        .copied()
        .find(|&line| line < vp.first.len())
        .unwrap_or(row);
    let start = first / 20 * 20;
    let count = (tab.viewport_height / editor_line_height()).ceil() as usize;
    let end = start
        .saturating_add(count.saturating_add(59) / 20 * 20)
        .max(start.saturating_add(80));
    (start, end)
}

impl VSCodeClone {
    pub(in crate::app) fn remember_language_edit(&mut self, id: u64, path: &Path, rename: bool) {
        if let (Some(version), Some(language)) =
            (self.lsp_versions.get(path), path_lsp_language(path))
        {
            self.language_requests.insert(
                id,
                path,
                language,
                if rename { Rename } else { Format },
                *version,
            );
        }
    }
    pub(in crate::app) fn server_for(&mut self, language: &str) -> Option<&mut LspClient> {
        if self.lsp_language.as_deref() == Some(language) {
            self.lsp.as_mut()
        } else {
            self.background_servers.get_mut(language)
        }
    }

    pub(in crate::app) fn reset_symbol_search(&mut self) {
        if self.language_requests.query.take().is_none() {
            return;
        }
        for (language, id) in std::mem::take(&mut self.language_requests.symbols) {
            if let Some(id) = id
                && let Some(client) = self.server_for(&language)
            {
                client.cancel(id);
            }
        }
        self.lsp_workspace_symbols.clear();
    }
    pub(in crate::app) fn query_workspace_symbols(&mut self, query: &str) {
        let state = &mut self.language_requests;
        let changed = state.query.as_deref() != Some(query);
        if changed {
            self.lsp_workspace_symbols.clear();
            state.query = Some(query.to_owned());
        }
        for (lang, client) in self
            .lsp_language
            .as_ref()
            .zip(self.lsp.as_mut())
            .into_iter()
            .chain(self.background_servers.iter_mut())
        {
            if changed && let Some(Some(id)) = state.symbols.remove(lang) {
                client.cancel(id);
            }
            state
                .symbols
                .entry(lang.clone())
                .or_insert_with(|| client.workspace_symbols(query));
        }
    }

    pub(super) fn receive_document_response(
        &mut self,
        language: &str,
        id: u64,
        message: &Value,
    ) -> bool {
        let state = &mut self.language_requests;
        if state.symbols.get(language) == Some(&Some(id)) {
            state.symbols.insert(language.to_owned(), None);
            let items = workspace_symbols(&message["result"]);
            let mut entries = std::mem::take(&mut self.lsp_workspace_symbols);
            for item in items {
                if self.scope.root(&item.1).is_some() {
                    entries.push(item);
                }
            }
            entries.sort();
            entries.dedup();
            entries.truncate(500);
            self.lsp_workspace_symbols = entries;
            self.picker.dirty = true;
            return true;
        }
        let Some(ticket) = state.take(id, language) else {
            return false;
        };
        let path = ticket.path;
        let feature = ticket.feature;
        if self.lsp_versions.get(&path) != Some(&ticket.version) {
            return true;
        }
        let value = &message["result"];
        if let Some(error) = message.get("error") {
            if matches!(feature, Rename | Format)
                && let Some(reason) = error["message"].as_str()
            {
                self.notify(format!(
                    "{} cancelled. {reason}",
                    if feature == Rename {
                        "Rename"
                    } else {
                        "Formatting"
                    }
                ));
            }
            return true;
        }
        match feature {
            Symbols => {
                self.lsp_symbols.insert(path, document_symbols(value));
                self.picker.dirty = true;
            }
            Semantic => {
                if let Some(server) = self.server_for(language) {
                    let tokens = semantic(value, server);
                    self.lsp_semantic_requested
                        .insert(path.clone(), ticket.version.1);
                    self.lsp_semantic_tokens.insert(path, tokens);
                }
            }
            Folds => {
                self.lsp_folding_ranges.insert(path, folds(value));
            }
            Hints => {
                self.lsp_inlay_hints.insert(path, hints(value));
            }
            Lenses => {
                let mut items = vec![];
                let mut resolving = vec![];
                if let Some(server) = self.server_for(language) {
                    for item in values(value).iter().take(2000) {
                        if let Some(label) = lens(language, item) {
                            items.push(label);
                        } else if let Some(line) =
                            item.pointer("/range/start/line").and_then(Value::as_u64)
                            && resolving.len() < 80
                            && let Some(next) = server.resolve_lens(item)
                        {
                            resolving.push((next, line as usize));
                        }
                    }
                }
                for (next, line) in resolving {
                    self.language_requests.insert(
                        next,
                        &path,
                        language,
                        ResolveLens(line),
                        ticket.version,
                    );
                }
                self.language_requests.lenses.insert(path, items);
            }
            ResolveLens(line) => {
                if let Some(mut label) = lens(language, value) {
                    label.line = line;
                    self.language_requests
                        .lenses
                        .entry(path)
                        .or_default()
                        .push(label);
                }
            }
            Format => {
                if let Some(edits) = value.as_array() {
                    self.apply_text_edits(&path, edits);
                }
            }
            Rename => {
                if !value.is_null() {
                    self.apply_server_edit(language, None, value);
                }
            }
        }
        true
    }
}

fn values(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn n(value: &Value) -> usize {
    value.as_u64().unwrap_or_default() as usize
}

fn workspace_symbols(value: &Value) -> Vec<(String, PathBuf, usize, usize, u64)> {
    values(value)
        .iter()
        .filter_map(|item| {
            let at = &item["location"];
            let pos = &at["range"]["start"];
            Some((
                item["name"].as_str()?.to_string(),
                path_from_file_uri(at["uri"].as_str()?)?,
                n(&pos["line"]),
                n(&pos["character"]),
                item["kind"].as_u64().unwrap_or(13),
            ))
        })
        .take(250)
        .collect()
}

fn document_symbols(value: &Value) -> Vec<(usize, String, u64, usize)> {
    let items = values(value);
    let mut symbols = vec![];
    if items.first().is_some_and(|s| s.get("location").is_some()) {
        for s in items {
            if let Some(name) = s["name"].as_str().filter(|name| !name.is_empty()) {
                symbols.push((
                    n(&s["location"]["range"]["start"]["line"]),
                    name.to_string(),
                    s["kind"].as_u64().unwrap_or(13),
                    0,
                ));
            }
        }
    } else {
        flatten_document_symbols(items, 0, &mut symbols);
    }
    symbols.sort_by_key(|(line, _, _, _)| *line);
    symbols
}

fn semantic(value: &Value, server: &LspClient) -> Vec<(usize, usize, usize, String)> {
    let (mut row, mut col) = (0usize, 0usize);
    values(&value["data"])
        .chunks_exact(5)
        .filter_map(|chunk| {
            let delta = n(&chunk[0]);
            row = row.saturating_add(delta);
            col = if delta == 0 {
                col.saturating_add(n(&chunk[1]))
            } else {
                n(&chunk[1])
            };
            let kind = server.semantic_kind(n(&chunk[3]), chunk[4].as_u64().unwrap_or(0))?;
            Some((row, col, n(&chunk[2]), kind))
        })
        .collect()
}

fn folds(value: &Value) -> Vec<(usize, usize)> {
    let mut list = values(value)
        .iter()
        .filter_map(|v| {
            let start = v["startLine"].as_u64()? as usize;
            let end = v["endLine"].as_u64()? as usize;
            (end > start).then_some((start, end.saturating_add(1)))
        })
        .collect::<Vec<_>>();
    list.sort_unstable();
    list.dedup();
    list
}
fn hints(value: &Value) -> Vec<extension_api::Label> {
    values(value)
        .iter()
        .filter_map(|hint| {
            let label = hint["label"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    values(&hint["label"])
                        .iter()
                        .filter_map(|p| p["value"].as_str())
                        .collect::<String>()
                });
            if label.is_empty() {
                return None;
            }
            let pos = &hint["position"];
            Some(extension_api::Label {
                line: n(&pos["line"]),
                utf16: n(&pos["character"]),
                label,
                parameter: hint["kind"] == 2,
                left: hint["paddingLeft"] == true,
                right: hint["paddingRight"] == true,
                tip: hint["tooltip"]
                    .as_str()
                    .or_else(|| hint["tooltip"]["value"].as_str())
                    .unwrap_or_default()
                    .to_string(),
                ..Default::default()
            })
        })
        .collect()
}
fn lens(language: &str, item: &Value) -> Option<extension_api::Label> {
    let cmd = &item["command"];
    let title = cmd["title"].as_str()?.replace(['\n', '\r', '\t'], " ");
    if title.is_empty() {
        return None;
    }
    Some(extension_api::Label {
        line: n(&item["range"]["start"]["line"]),
        label: title.chars().take(500).collect(),
        tip: cmd["tooltip"].as_str().unwrap_or_default().to_owned(),
        action: extension_api::Callback::server(language, cmd),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies_cannot_cross_language_or_reopened_document_boundaries() {
        let mut state = Requests::default();
        let a = Path::new("alpha.rs");
        let b = Path::new("beta.py");
        state.insert(1, a, "rust", Symbols, (1, 7));
        state.insert(2, b, "python", Rename, (2, 4));
        assert!(state.take(2, "rust").is_none());
        assert_eq!(state.take(2, "python").unwrap().feature, Rename);
        state.forget(a);
        assert!(state.take(1, "rust").is_none());
    }
    #[test]
    fn passive_features_use_protocol_coordinates_and_preserve_order() {
        let list = hints(
            &json!([{"position":{"line":4,"character":5},"label":[{"value":"λ"},{"value":": "}],"kind":2}]),
        );
        assert_eq!(
            (list[0].line, list[0].utf16, list[0].label.as_str()),
            (4, 5, "λ: ")
        );
        let found = folds(
            &json!([{"startLine":2,"endLine":4},{"startLine":1,"endLine":2},{"startLine":2,"endLine":4}]),
        );
        assert_eq!(found, vec![(1, 3), (2, 5)]);
        let resolved=lens("rust",&json!({"range":{"start":{"line":3}},"command":{"title":"3 references","command":"demo"}})).unwrap();
        assert_eq!(
            (resolved.line, resolved.label.as_str()),
            (3, "3 references")
        );
        assert!(resolved.action.is_some());
    }
}
