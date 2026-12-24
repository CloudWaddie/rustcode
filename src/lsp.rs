use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub struct LspClient {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: u64,
    pub token_types: Vec<String>,
}

fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '/' | '-' | '_' | '.' | '~') { out.push(ch); }
        else { out.push_str(&format!("%{byte:02X}")); }
    }
    out
}

impl LspClient {
    fn spawn_initialized(workspace: &Path, mut child: Child, server_name: &str) -> Result<Self, String> {
        let stdin = child.stdin.take().ok_or_else(|| format!("missing {server_name} stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| format!("missing {server_name} stdout"))?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut content_length = None;
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => return,
                        Ok(_) => {
                            let line = line.trim_end();
                            if line.is_empty() { break; }
                            if let Some(value) = line.strip_prefix("Content-Length: ") {
                                content_length = value.parse::<usize>().ok();
                            }
                        }
                        Err(_) => return,
                    }
                }
                let Some(length) = content_length else { continue; };
                let mut body = vec![0u8; length];
                if reader.read_exact(&mut body).is_err() { return; }
                if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                    if tx.send(value).is_err() { return; }
                }
            }
        });
        let mut client = Self { child, stdin, rx, next_id: 1, token_types: Vec::new() };
        let root_uri = file_uri(workspace);
        let initialize_id = client.request("initialize", json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "capabilities": {
                "textDocument": {
                    "synchronization": {"didOpen": true, "didChange": 1},
                    "completion": {"completionItem": {"snippetSupport": true, "insertReplaceSupport": true, "documentationFormat": ["plaintext", "markdown"], "resolveSupport": {"properties": ["documentation", "detail", "additionalTextEdits"]}}},
                    "hover": {"contentFormat": ["plaintext", "markdown"]},
                    "documentHighlight": {},
                    "selectionRange": {},
                    "formatting": {},
                    "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                    "inlayHint": {},
                    "publishDiagnostics": {},
                    "foldingRange": {"rangeLimit": 5000, "lineFoldingOnly": true},
                    "semanticTokens": {"tokenTypes": [], "tokenModifiers": [], "formats": ["relative"], "requests": {"full": true}, "overlappingTokenSupport": false, "multilineTokenSupport": false}
                },
                "workspace": {"workspaceFolders": true}
            },
            "workspaceFolders": [{"uri": root_uri, "name": workspace.file_name().unwrap_or_default().to_string_lossy()}]
        }))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline {
            match client.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(message) if message.get("id").and_then(Value::as_u64) == Some(initialize_id) => {
                    client.token_types = message.get("result")
                        .and_then(|result| result.get("capabilities"))
                        .and_then(|capabilities| capabilities.get("semanticTokensProvider"))
                        .and_then(|provider| provider.get("legend"))
                        .and_then(|legend| legend.get("tokenTypes"))
                        .and_then(Value::as_array)
                        .map(|types| types.iter().filter_map(Value::as_str).map(str::to_string).collect())
                        .unwrap_or_default();
                    client.notify("initialized", json!({}))?;
                    return Ok(client);
                }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        Err(format!("{server_name} initialization timed out"))
    }

    pub fn spawn(workspace: &Path) -> Result<Self, String> {
        let spawn_server = |workspace: &Path| {
            crate::quiet_command("rust-analyzer")
                .current_dir(workspace)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        };
        let child = match spawn_server(workspace) {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let _ = crate::quiet_command("rustup").args(["component", "add", "rust-analyzer"]).output();
                spawn_server(workspace).map_err(|error| format!("failed to start rust-analyzer: {error}"))?
            }
            Err(error) => return Err(format!("failed to start rust-analyzer: {error}")),
        };
        Self::spawn_initialized(workspace, child, "rust-analyzer")
    }

    pub fn spawn_node_server(workspace: &Path, server_script: &Path, server_name: &str) -> Result<Self, String> {
        let child = crate::quiet_command("node")
            .arg(server_script)
            .arg("--stdio")
            .current_dir(workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("failed to start {server_name}: {error}"))?;
        Self::spawn_initialized(workspace, child, server_name)
    }

    pub fn spawn_typescript(workspace: &Path, server_script: &Path) -> Result<Self, String> {
        Self::spawn_node_server(workspace, server_script, "typescript-language-server")
    }

    pub fn spawn_pyright(workspace: &Path, server_script: &Path) -> Result<Self, String> {
        Self::spawn_node_server(workspace, server_script, "pyright")
    }

    fn write_message(&mut self, value: &Value) -> Result<(), String> {
        let body = serde_json::to_vec(value).map_err(|error| error.to_string())?;
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len()).map_err(|error| error.to_string())?;
        self.stdin.write_all(&body).map_err(|error| error.to_string())?;
        self.stdin.flush().map_err(|error| error.to_string())
    }

    pub fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.write_message(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.write_message(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    pub fn respond(&mut self, id: u64, result: Value) -> Result<(), String> {
        let body = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).and_then(|_| self.stdin.flush()).map_err(|error| error.to_string())
    }

    pub fn poll(&mut self) -> Vec<Value> {
        let mut messages = Vec::new();
        while let Ok(message) = self.rx.try_recv() { messages.push(message); }
        if matches!(self.child.try_wait(), Ok(Some(_))) { }
        messages
    }

    pub fn did_open(&mut self, path: &Path, text: &str) {
        let uri = file_uri(path);
        let lower = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let language_id = if lower.ends_with(".tsx") { "typescriptreact" }
            else if lower.ends_with(".jsx") { "javascriptreact" }
            else if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") { "typescript" }
            else if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") { "javascript" }
            else if lower.ends_with(".py") || lower.ends_with(".pyi") { "python" }
            else if lower.ends_with(".html") || lower.ends_with(".htm") { "html" }
            else if lower.ends_with(".css") { "css" }
            else if lower.ends_with(".scss") { "scss" }
            else if lower.ends_with(".less") { "less" }
            else if lower.ends_with(".json") || lower.ends_with(".jsonc") { "json" }
            else if lower.ends_with(".md") || lower.ends_with(".markdown") { "markdown" }
            else { "rust" };
        let _ = self.notify("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": language_id, "version": 1, "text": text}}));
    }

    pub fn did_close(&mut self, path: &Path) {
        let _ = self.notify("textDocument/didClose", json!({"textDocument": {"uri": file_uri(path)}}));
    }

    pub fn did_change(&mut self, path: &Path, text: &str, version: u64) {
        let uri = file_uri(path);
        let _ = self.notify("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}));
    }

    pub fn hover(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/hover", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character}
        })).ok()
    }

    pub fn signature_help(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/signatureHelp", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character},
            "context": {"triggerKind": 1, "isRetrigger": false}
        })).ok()
    }

    pub fn workspace_symbols(&mut self, query: &str) -> Option<u64> {
        self.request("workspace/symbol", json!({"query": query})).ok()
    }

    pub fn selection_ranges(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/selectionRange", json!({
            "textDocument": {"uri": file_uri(path)},
            "positions": [{"line": line, "character": character}]
        })).ok()
    }

    pub fn document_symbols(&mut self, path: &Path) -> Option<u64> {
        self.request("textDocument/documentSymbol", json!({"textDocument": {"uri": file_uri(path)}})).ok()
    }

    pub fn formatting(&mut self, path: &Path, tab_size: usize, insert_spaces: bool) -> Option<u64> {
        self.request("textDocument/formatting", json!({
            "textDocument": {"uri": file_uri(path)},
            "options": {"tabSize": tab_size, "insertSpaces": insert_spaces}
        })).ok()
    }

    pub fn document_highlight(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/documentHighlight", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character}
        })).ok()
    }

    pub fn semantic_tokens(&mut self, path: &Path) -> Option<u64> {
        self.request("textDocument/semanticTokens/full", json!({"textDocument": {"uri": file_uri(path)}})).ok()
    }

    pub fn folding_ranges(&mut self, path: &Path) -> Option<u64> {
        self.request("textDocument/foldingRange", json!({"textDocument": {"uri": file_uri(path)}})).ok()
    }

    pub fn inlay_hints(&mut self, path: &Path, start_line: usize, end_line: usize) -> Option<u64> {
        self.request("textDocument/inlayHint", json!({
            "textDocument": {"uri": file_uri(path)},
            "range": {"start": {"line": start_line, "character": 0}, "end": {"line": end_line, "character": 0}}
        })).ok()
    }

    pub fn code_action(&mut self, path: &Path, line: usize, character: usize, diagnostics: Vec<Value>) -> Option<u64> {
        self.request("textDocument/codeAction", json!({
            "textDocument": {"uri": file_uri(path)},
            "range": {"start": {"line": line, "character": character}, "end": {"line": line, "character": character}},
            "context": {"diagnostics": diagnostics}
        })).ok()
    }

    pub fn rename(&mut self, path: &Path, line: usize, character: usize, new_name: &str) -> Option<u64> {
        self.request("textDocument/rename", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character},
            "newName": new_name
        })).ok()
    }

    pub fn references(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/references", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character},
            "context": {"includeDeclaration": true}
        })).ok()
    }

    pub fn declaration(&mut self,path:&Path,line:usize,character:usize)->Option<u64>{
        self.request("textDocument/declaration",json!({
            "textDocument":{"uri":file_uri(path)},
            "position":{"line":line,"character":character}
        })).ok()
    }

    pub fn definition(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/definition", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character}
        })).ok()
    }

    pub fn implementation(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/implementation", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character}
        })).ok()
    }

    pub fn type_definition(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/typeDefinition", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character}
        })).ok()
    }

    pub fn completion_item_resolve(&mut self, item: Value) -> Option<u64> {
        self.request("completionItem/resolve", item).ok()
    }

    pub fn execute_command(&mut self, command: &str, arguments: Vec<Value>) -> Option<u64> {
        self.request("workspace/executeCommand", json!({"command": command, "arguments": arguments})).ok()
    }

    pub fn completion(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        self.request("textDocument/completion", json!({
            "textDocument": {"uri": file_uri(path)},
            "position": {"line": line, "character": character},
            "context": {"triggerKind": 1}
        })).ok()
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}


#[cfg(test)]
mod tests {
    use super::LspClient;
    use serde_json::Value;
    use std::fs;
    use std::time::{Duration, Instant};

    fn wait_response(client: &mut LspClient, id: u64, seconds: u64) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < deadline {
            for message in client.poll() {
                if std::env::var_os("RUST_CODE_LSP_TEST_LOG").is_some() { eprintln!("lsp test message: {}", serde_json::to_string(&message).unwrap_or_default().chars().take(300).collect::<String>()); }
                if message.get("method").is_some() {
                    if let Some(request_id) = message.get("id").and_then(Value::as_u64) {
                        let _ = client.respond(request_id, Value::Null);
                    }
                } else if message.get("id").and_then(Value::as_u64) == Some(id) {
                    return Some(message);
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        None
    }

    #[test]
    fn rust_analyzer_completion_hover_and_definition_respond() {
        if crate::quiet_command("rust-analyzer").arg("--version").output().is_err() { return; }
        let root = std::env::temp_dir().join(format!("rust-code-lsp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("Cargo.toml"), "[package]\nname = \"lsp_test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        let source = "pub fn target_function(value: i32) -> i32 {\n    value + 1\n}\nfn main() {\n    let result = target_function(2);\n    println!(\"{:?}\", result);\n}\nfn incomplete() { target }\n";
        let file = root.join("src/main.rs");
        fs::write(&file, source).unwrap();
        let mut client = LspClient::spawn(&root).unwrap();
        client.did_open(&file, source);

        let mut completion_count = 0;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline && completion_count == 0 {
            let completion_id = client.completion(&file, 7, 24).unwrap();
            if let Some(completion) = wait_response(&mut client, completion_id, 3) {
                let result = completion.get("result").cloned().unwrap_or(Value::Null);
                completion_count = result.get("items").and_then(Value::as_array).map(Vec::len).or_else(|| result.as_array().map(Vec::len)).unwrap_or(0);
            }
            if completion_count == 0 { std::thread::sleep(Duration::from_millis(300)); }
        }
        assert!(completion_count > 0, "expected rust-analyzer completion items");

        let mut hover_ready = false;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline && !hover_ready {
            let hover_id = client.hover(&file, 0, 10).unwrap();
            if let Some(hover) = wait_response(&mut client, hover_id, 2) {
                hover_ready = hover.get("result").is_some_and(|result| !result.is_null());
            }
        }
        assert!(hover_ready, "expected hover documentation");

        let mut definition_ready = false;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline && !definition_ready {
            let definition_id = client.definition(&file, 4, 30).unwrap();
            if let Some(definition) = wait_response(&mut client, definition_id, 2) {
                definition_ready = definition.get("result").is_some_and(|result| !result.is_null());
            }
        }
        assert!(definition_ready, "expected definition location");

        let mut symbols_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !symbols_ready {
            let symbols_id = client.document_symbols(&file).unwrap();
            if let Some(symbols) = wait_response(&mut client, symbols_id, 2) {
                symbols_ready = symbols.get("result").and_then(Value::as_array).is_some_and(|items| !items.is_empty());
            }
        }
        assert!(symbols_ready, "expected document symbols");

        let mut references_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !references_ready {
            let references_id = client.references(&file, 0, 10).unwrap();
            if let Some(references) = wait_response(&mut client, references_id, 2) {
                references_ready = references.get("result").and_then(Value::as_array).is_some_and(|items| items.len() >= 2);
            }
        }
        assert!(references_ready, "expected declaration and use references");

        let mut highlights_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !highlights_ready {
            let highlights_id = client.document_highlight(&file, 4, 30).unwrap();
            if let Some(highlights) = wait_response(&mut client, highlights_id, 2) {
                highlights_ready = highlights.get("result").and_then(Value::as_array).is_some_and(|items| items.len() >= 2);
            }
        }
        assert!(highlights_ready, "expected document highlights");

        let selection_id = client.selection_ranges(&file, 4, 30).unwrap();
        let selection = wait_response(&mut client, selection_id, 3).unwrap();
        assert!(selection.get("result").and_then(Value::as_array).is_some_and(|items| !items.is_empty()), "expected selection ranges");

        let mut tokens_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !tokens_ready {
            let tokens_id = client.semantic_tokens(&file).unwrap();
            if let Some(tokens) = wait_response(&mut client, tokens_id, 2) {
                tokens_ready = tokens.get("result").and_then(|result| result.get("data")).and_then(Value::as_array).is_some_and(|items| !items.is_empty());
            }
        }
        assert!(tokens_ready, "expected semantic tokens");

        let mut folding_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !folding_ready {
            let folding_id = client.folding_ranges(&file).unwrap();
            if let Some(folding) = wait_response(&mut client, folding_id, 2) {
                folding_ready = folding.get("result").and_then(Value::as_array).is_some_and(|items| !items.is_empty());
            }
        }
        assert!(folding_ready, "expected folding ranges");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn typescript_language_server_completion_and_hover_respond() {
        let script = std::path::PathBuf::from("/tmp/ts-lsp-test5/node_modules/typescript-language-server/lib/cli.mjs");
        if !script.is_file() || crate::quiet_command("node").arg("--version").output().is_err() { return; }
        let root = std::env::temp_dir().join(format!("rust-code-ts-lsp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
        let source = "export function targetFunction(value: number): number {\n    return value + 1;\n}\nconst result = targetFunction(2);\nconsole.log(result);\ntarg\n";
        let file = root.join("main.ts");
        fs::write(&file, source).unwrap();
        let mut client = LspClient::spawn_typescript(&root, &script).unwrap();
        client.did_open(&file, source);

        let mut completion_count = 0;
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline && completion_count == 0 {
            let completion_id = client.completion(&file, 5, 4).unwrap();
            if let Some(completion) = wait_response(&mut client, completion_id, 2) {
                let result = completion.get("result").cloned().unwrap_or(Value::Null);
                completion_count = result.get("items").and_then(Value::as_array).map(Vec::len).or_else(|| result.as_array().map(Vec::len)).unwrap_or(0);
            }
        }
        assert!(completion_count > 0, "expected TypeScript completion items");

        let hover_id = client.hover(&file, 3, 20).unwrap();
        let hover = wait_response(&mut client, hover_id, 3).unwrap();
        assert!(hover.get("result").is_some_and(|result| !result.is_null()), "expected TypeScript hover documentation");
        let formatting_id = client.formatting(&file, 4, true).unwrap();
        let formatting = wait_response(&mut client, formatting_id, 3).unwrap();
        assert!(formatting.get("result").and_then(Value::as_array).is_some(), "expected TypeScript formatting edits");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pyright_completion_and_hover_respond() {
        let script = std::path::PathBuf::from("/tmp/pyright-test/node_modules/pyright/langserver.index.js");
        if !script.is_file() || crate::quiet_command("node").arg("--version").output().is_err() { return; }
        let root = std::env::temp_dir().join(format!("rust-code-pyright-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = "def target_function(value: int) -> int:
    return value + 1

result = target_function(2)
print(result)
targ
";
        let file = root.join("main.py");
        fs::write(&file, source).unwrap();
        let mut client = LspClient::spawn_pyright(&root, &script).unwrap();
        client.did_open(&file, source);

        let completion_id = client.completion(&file, 5, 4).unwrap();
        let completion = wait_response(&mut client, completion_id, 5).unwrap();
        let result = completion.get("result").cloned().unwrap_or(Value::Null);
        let completion_count = result.get("items").and_then(Value::as_array).map(Vec::len).or_else(|| result.as_array().map(Vec::len)).unwrap_or(0);
        assert!(completion_count > 0, "expected Pyright completion items");

        let hover_id = client.hover(&file, 3, 16).unwrap();
        let hover = wait_response(&mut client, hover_id, 3).unwrap();
        assert!(hover.get("result").is_some_and(|result| !result.is_null()), "expected Pyright hover documentation");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn html_language_server_completion_responds() {
        let script = std::path::PathBuf::from("/tmp/vls-test/node_modules/vscode-langservers-extracted/bin/vscode-html-language-server");
        if !script.is_file() || crate::quiet_command("node").arg("--version").output().is_err() { return; }
        let root = std::env::temp_dir().join(format!("rust-code-html-lsp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = "<htm
";
        let file = root.join("index.html");
        fs::write(&file, source).unwrap();
        let mut client = LspClient::spawn_node_server(&root, &script, "vscode-html-language-server").unwrap();
        client.did_open(&file, source);
        let completion_id = client.completion(&file, 0, 4).unwrap();
        let completion = wait_response(&mut client, completion_id, 5).unwrap();
        let result = completion.get("result").cloned().unwrap_or(Value::Null);
        let completion_count = result.get("items").and_then(Value::as_array).map(Vec::len).or_else(|| result.as_array().map(Vec::len)).unwrap_or(0);
        assert!(completion_count > 0, "expected HTML completion items");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn markdown_language_server_initializes() {
        let script = std::path::PathBuf::from("/tmp/vls-test/node_modules/vscode-langservers-extracted/bin/vscode-markdown-language-server");
        if !script.is_file() || crate::quiet_command("node").arg("--version").output().is_err() { return; }
        let root = std::env::temp_dir().join(format!("rust-code-md-lsp-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let client = LspClient::spawn_node_server(&root, &script, "vscode-markdown-language-server");
        assert!(client.is_ok(), "expected Markdown language server initialization");
        let _ = fs::remove_dir_all(&root);
    }
}
