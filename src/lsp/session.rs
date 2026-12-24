use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

// Language servers respond concurrently. Keep outgoing request ids unique
// across client restarts and language switches while staying in LSP's i32 range.
fn request_id() -> u64 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    u64::from(NEXT.fetch_add(1, Ordering::Relaxed) & i32::MAX as u32)
}

use std::{sync::mpsc::RecvTimeoutError, time::Instant};

pub(crate) fn from_uri(value: &str) -> Option<PathBuf> {
    let url = url::Url::parse(value).ok()?;
    if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    url.to_file_path().ok()
}

fn folder(path: &Path) -> Value {
    json!({"uri":file_uri(path),"name":path.file_name().unwrap_or_default().to_string_lossy()})
}
fn capabilities() -> Value {
    json!({
        "general":{"positionEncodings":["utf-16"]},
        "textDocument":{
            "synchronization":{"didSave":true},
            "completion":{"completionItem":{"snippetSupport":true,"insertReplaceSupport":true,
                "documentationFormat":["plaintext","markdown"],"resolveSupport":{"properties":["documentation","detail","additionalTextEdits"]}}},
            "hover":{"contentFormat":["markdown","plaintext"]},
            "signatureHelp":{"contextSupport":true,"signatureInformation":{"documentationFormat":["markdown","plaintext"],
                "parameterInformation":{"labelOffsetSupport":true},"activeParameterSupport":true}},
            "definition":{"linkSupport":true},"typeDefinition":{"linkSupport":true},"implementation":{"linkSupport":true},
            "references":{},"rename":{},"documentHighlight":{},"selectionRange":{},"formatting":{},
            "documentSymbol":{"hierarchicalDocumentSymbolSupport":true},
            "codeLens":{},"inlayHint":{},"publishDiagnostics":{"versionSupport":true},
            "foldingRange":{"rangeLimit":5000,"lineFoldingOnly":true},
            "codeAction":{"dataSupport":true,"disabledSupport":true,"isPreferredSupport":true,"honorsChangeAnnotations":true,"resolveSupport":{"properties":["edit","command"]},"codeActionLiteralSupport":{"codeActionKind":{"valueSet":["","quickfix","refactor","refactor.extract","refactor.inline","refactor.rewrite","source","source.organizeImports","source.fixAll"]}}},
            "semanticTokens":{
                "tokenTypes":["namespace","type","class","enum","interface","struct","typeParameter","parameter","variable","property","enumMember","event","function","method","macro","keyword","modifier","comment","string","number","regexp","operator","decorator"],
                "tokenModifiers":["declaration","definition","readonly","static","deprecated","abstract","async","modification","documentation","defaultLibrary"],
                "formats":["relative"],"requests":{"full":true},"overlappingTokenSupport":false,"multilineTokenSupport":false
            }
        },
        "workspace":{"codeLens":{"refreshSupport":true},"inlayHint":{"refreshSupport":true},"semanticTokens":{"refreshSupport":true},"workspaceFolders":true,"configuration":true,"applyEdit":true,"workspaceEdit":{"documentChanges":true,"resourceOperations":["create","rename","delete"],"failureHandling":"undo","changeAnnotationSupport":{"groupsOnLabel":true}}}
    })
}

impl LspClient {
    pub(super) fn spawn_initialized(
        workspace: &Path,
        mut child: Child,
        server_name: &str,
    ) -> Result<Self, String> {
        let wire = match wire::Wire::attach(&mut child) {
            Ok(wire) => wire,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
        };
        let mut client = Self {
            child,
            wire,
            token_types: vec![],
            readonly_mask: 0,
            documents: Default::default(),
            incremental: false,
            save_text: None,
            folder_paths: vec![workspace.to_owned()],
            folders: vec![folder(workspace)],
            pending: HashMap::new(),
            capabilities: Value::Null,
            queued: vec![],
            io_failed: false,
        };
        let id = client.request(
            "initialize",
            json!({
                "processId":std::process::id(),
                "clientInfo":{"name":"RustCode","version":env!("CARGO_PKG_VERSION")},
                "rootUri":file_uri(workspace),
                "workspaceFolders":client.folders,
                "capabilities":capabilities()
            }),
        )?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match client.wire.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(message)
                    if message.get("method").is_none()
                        && message.get("id").and_then(Value::as_u64) == Some(id) =>
                {
                    if let Some(error) = message.get("error") {
                        return Err(format!("{server_name} could not start: {error}"));
                    }
                    let caps = message
                        .pointer("/result/capabilities")
                        .cloned()
                        .ok_or_else(|| format!("{server_name} sent no capabilities."))?;
                    if let Some(encoding) = caps.get("positionEncoding").and_then(Value::as_str)
                        && !encoding.eq_ignore_ascii_case("utf-16")
                    {
                        return Err(format!(
                            "{server_name} requires unsupported positions in {encoding}."
                        ));
                    }
                    let sync = &caps["textDocumentSync"];
                    client.incremental = sync
                        .as_u64()
                        .or_else(|| sync.get("change").and_then(Value::as_u64))
                        == Some(2);
                    client.save_text = match sync.get("save") {
                        Some(Value::Bool(true)) => Some(false),
                        Some(Value::Object(settings)) => Some(
                            settings
                                .get("includeText")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        ),
                        _ => None,
                    };
                    client.token_types = caps
                        .pointer("/semanticTokensProvider/legend/tokenTypes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    client.readonly_mask = caps
                        .pointer("/semanticTokensProvider/legend/tokenModifiers")
                        .and_then(Value::as_array)
                        .and_then(|modifiers| modifiers.iter().position(|v| v == "readonly"))
                        .and_then(|index| 1u64.checked_shl(index as u32))
                        .unwrap_or(0);
                    client.capabilities = caps;
                    client.notify("initialized", json!({}))?;
                    return Ok(client);
                }
                Ok(message) => {
                    if !client.answer(&message) {
                        client.queued.push(message);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("{server_name} disconnected during initialization."));
                }
            }
        }
        Err(format!("{server_name} initialization timed out."))
    }

    pub fn set_folders<'a>(&mut self, paths: impl Iterator<Item = &'a Path> + Clone) {
        if paths
            .clone()
            .eq(self.folder_paths.iter().map(PathBuf::as_path))
        {
            return;
        }
        self.folder_paths = paths.map(Path::to_owned).collect();
        let next: Vec<_> = self.folder_paths.iter().map(|path| folder(path)).collect();
        let added = next
            .iter()
            .filter(|v| !self.folders.contains(v))
            .collect::<Vec<_>>();
        let removed = self
            .folders
            .iter()
            .filter(|v| !next.contains(v))
            .collect::<Vec<_>>();
        if self
            .capabilities
            .pointer("/workspace/workspaceFolders/supported")
            .and_then(Value::as_bool)
            == Some(true)
        {
            let params = json!({"event":{"added":added,"removed":removed}});
            let _ = self.notify("workspace/didChangeWorkspaceFolders", params);
        }
        self.folders = next;
    }

    pub fn on_receive(&self, callback: impl Fn() + Send + Sync + 'static) {
        let _ = self.wire.wake.set(Box::new(callback));
    }
    // Never drop a didChange and keep sending higher versions. Retire a
    // failed transport so reconnect always starts with fresh didOpen text.
    fn send(&mut self, message: Value) -> Result<(), String> {
        if self.io_failed {
            return Err("The language server disconnected.".into());
        }
        let result = self.wire.write(message);
        self.io_failed = result.is_err();
        result
    }

    pub fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<u64, String> {
        let id = request_id();
        if let Some(path) = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .and_then(from_uri)
        {
            let doc = self
                .documents
                .get(&path)
                .ok_or("This document is not open on this server.")?;
            self.pending.insert(id, (path, doc.version));
        }
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        Ok(id)
    }
    pub fn cancel(&mut self, id: u64) {
        self.pending.remove(&id);
        let _ = self.notify("$/cancelRequest", json!({"id":id}));
    }

    pub fn respond(&mut self, id: impl Into<Value>, result: Value) -> Result<(), String> {
        self.send(json!({"jsonrpc":"2.0","id":id.into(),"result":result}))
    }
    fn answer(&mut self, message: &Value) -> bool {
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return false;
        };
        let Some(id) = message.get("id") else {
            return false;
        };
        let result = match method {
            "workspace/configuration" => Value::Array(
                message
                    .pointer("/params/items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|_| Value::Null)
                    .collect(),
            ),
            "workspace/workspaceFolders" => Value::Array(self.folders.clone()),
            "window/workDoneProgress/create"
            | "client/registerCapability"
            | "client/unregisterCapability" => Value::Null,
            "workspace/semanticTokens/refresh"
            | "workspace/codeLens/refresh"
            | "workspace/inlayHint/refresh"
            | "workspace/applyEdit" => return false,
            _ => {
                let _=self.wire.write(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not supported"}}));
                return true;
            }
        };
        let _ = self.respond(id.clone(), result);
        true
    }

    pub fn poll(&mut self) -> Vec<Value> {
        let mut messages = std::mem::take(&mut self.queued);
        for _ in 0..256 {
            let mut message = match self.wire.rx.try_recv() {
                Ok(message) => message,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.io_failed = true;
                    break;
                }
            };
            if self.answer(&message) {
                continue;
            }
            if message.get("method").is_none()
                && let Some(id) = message.get("id").and_then(Value::as_u64)
                && let Some((path, version)) = self.pending.remove(&id)
                && self
                    .documents
                    .get(&path)
                    .is_none_or(|d| d.version != version)
            {
                // Complete the request without ever applying edits computed
                // for a different version of this document.
                message = json!({"jsonrpc":"2.0","id":id,"error":{"code":-32801,"message":"Document changed."}});
            }
            if message.get("method").and_then(Value::as_str)
                == Some("textDocument/publishDiagnostics")
                && let Some(version) = message.pointer("/params/version").and_then(Value::as_u64)
                && let Some(path) = message
                    .pointer("/params/uri")
                    .and_then(Value::as_str)
                    .and_then(from_uri)
                && self
                    .documents
                    .get(&path)
                    .is_some_and(|doc| version < doc.version)
            {
                continue;
            }
            messages.push(message);
        }
        messages
    }
    pub fn exited(&mut self) -> bool {
        self.io_failed || self.child.try_wait().is_ok_and(|result| result.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_servers_use_distinct_lsp_integer_ids() {
        let threads: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(|| (0..400).map(|_| request_id()).collect::<Vec<_>>()))
            .collect();
        let ids = threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(ids.len(), 1600);
        assert!(ids.iter().all(|&id| id <= i32::MAX as u64));
    }
    #[test]
    fn round_trip_file_uris_with_spaces_hash_and_unicode() {
        let root = std::env::temp_dir();
        let file = root.join("a #b% 新").join("c.rs");
        let uri = file_uri(&file);
        assert!(uri.starts_with("file:///"));
        assert!(uri.contains("%23") && uri.contains("%25") && !uri.contains(' '));
        assert_eq!(from_uri(&uri), Some(file));
        assert_eq!(from_uri("https://example.com/file"), None);
    }
}
