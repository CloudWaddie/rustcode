//! Language server transport and requests. Methods receiving an editor
//! position accept scalar columns, converted against the last synced text.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::Duration,
};
mod document;
mod session;
use crate::stdio as wire;
pub(crate) use session::from_uri;

pub struct LspClient {
    child: Child,
    wire: wire::Wire,
    token_types: Vec<String>,
    readonly_mask: u64,
    documents: HashMap<PathBuf, document::Document>,
    incremental: bool,
    save_text: Option<bool>,
    folder_paths: Vec<PathBuf>,
    folders: Vec<Value>,
    pending: HashMap<u64, (PathBuf, u64)>,
    capabilities: Value,
    queued: Vec<Value>,
    io_failed: bool,
}

pub(crate) fn file_uri(path: &Path) -> String {
    url::Url::from_file_path(path)
        .map(|url| url.into())
        .unwrap_or_default()
}

impl LspClient {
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
                let _ = crate::quiet_command("rustup")
                    .args(["component", "add", "rust-analyzer"])
                    .output();
                spawn_server(workspace)
                    .map_err(|error| format!("failed to start rust-analyzer: {error}"))?
            }
            Err(error) => return Err(format!("failed to start rust-analyzer: {error}")),
        };
        Self::spawn_initialized(workspace, child, "rust-analyzer")
    }

    pub fn spawn_node_server(
        workspace: &Path,
        server_script: &Path,
        server_name: &str,
    ) -> Result<Self, String> {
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

    pub fn hover(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/hover",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character}
            }),
        )
        .ok()
    }

    pub fn signature_trigger(&self, typed: char, active: bool) -> bool {
        let provider = &self.capabilities["signatureHelpProvider"];
        let has = |key: &str| {
            provider[key]
                .as_array()
                .into_iter()
                .flatten()
                .any(|ch| ch.as_str().is_some_and(|s| s.ends_with(typed)))
        };
        has("triggerCharacters") || (active && has("retriggerCharacters"))
    }
    pub fn signature_help(
        &mut self,
        path: &Path,
        line: usize,
        character: usize,
        context: Value,
    ) -> Option<u64> {
        if !self.has_provider("signatureHelpProvider") {
            return None;
        }
        let character = self.column(path, line, character);
        self.request(
            "textDocument/signatureHelp",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character},
                "context": context
            }),
        )
        .ok()
    }

    pub fn workspace_symbols(&mut self, query: &str) -> Option<u64> {
        if !self.has_provider("workspaceSymbolProvider") {
            return None;
        }
        self.request("workspace/symbol", json!({"query": query}))
            .ok()
    }

    pub fn selection_ranges(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/selectionRange",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "positions": [{"line": line, "character": character}]
            }),
        )
        .ok()
    }

    pub fn document_symbols(&mut self, path: &Path) -> Option<u64> {
        if !self.has_provider("documentSymbolProvider") {
            return None;
        }
        self.request(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": file_uri(path)}}),
        )
        .ok()
    }

    fn has_provider(&self, key: &str) -> bool {
        matches!(
            self.capabilities.get(key),
            Some(Value::Bool(true) | Value::Object(_))
        )
    }
    pub fn supports_formatting(&self) -> bool {
        self.has_provider("documentFormattingProvider")
    }

    pub fn formatting(&mut self, path: &Path, tab_size: usize, insert_spaces: bool) -> Option<u64> {
        self.request(
            "textDocument/formatting",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "options": {"tabSize": tab_size, "insertSpaces": insert_spaces}
            }),
        )
        .ok()
    }

    pub fn document_highlight(
        &mut self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Option<u64> {
        if !self.has_provider("documentHighlightProvider") {
            return None;
        }
        let character = self.column(path, line, character);
        self.request(
            "textDocument/documentHighlight",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character}
            }),
        )
        .ok()
    }

    pub fn semantic_kind(&self, index: usize, flags: u64) -> Option<String> {
        let kind = self.token_types.get(index)?;
        let name = match kind.as_str() {
            "variable" | "property" if flags & self.readonly_mask != 0 => "readonly",
            "member" => "method",
            "class" | "typeParameter" | "interface" => "type",
            name => name,
        };
        Some(name.to_owned())
    }
    pub fn semantic_tokens(&mut self, path: &Path) -> Option<u64> {
        if !self.has_provider("semanticTokensProvider") {
            return None;
        }
        self.request(
            "textDocument/semanticTokens/full",
            json!({"textDocument": {"uri": file_uri(path)}}),
        )
        .ok()
    }

    pub fn code_lenses(&mut self, path: &Path) -> Option<u64> {
        if !self.has_provider("codeLensProvider") {
            return None;
        }
        self.request(
            "textDocument/codeLens",
            json!({"textDocument":{"uri":file_uri(path)}}),
        )
        .ok()
    }

    pub fn resolve_lens(&mut self, lens: &Value) -> Option<u64> {
        if self.capabilities["codeLensProvider"]["resolveProvider"] != true {
            return None;
        }
        self.request("codeLens/resolve", lens.clone()).ok()
    }

    pub fn folding_ranges(&mut self, path: &Path) -> Option<u64> {
        if !self.has_provider("foldingRangeProvider") {
            return None;
        }
        self.request(
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": file_uri(path)}}),
        )
        .ok()
    }

    pub fn inlay_hints(&mut self, path: &Path, start_line: usize, end_line: usize) -> Option<u64> {
        if !self.has_provider("inlayHintProvider") {
            return None;
        }
        let range = self.hint_range(path, start_line, end_line)?;
        self.request(
            "textDocument/inlayHint",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "range": range
            }),
        )
        .ok()
    }

    pub fn supports_actions(&self) -> bool {
        self.has_provider("codeActionProvider")
    }

    pub fn resolves_actions(&self) -> bool {
        self.capabilities["codeActionProvider"]["resolveProvider"] == true
    }

    pub fn code_action(
        &mut self,
        path: &Path,
        range: &Value,
        diagnostics: Vec<Value>,
        only: &str,
        trigger: u8,
    ) -> Option<u64> {
        let mut context = json!({"diagnostics":diagnostics,"triggerKind":trigger});
        if !only.is_empty() {
            context["only"] = json!([only]);
        }
        self.request(
            "textDocument/codeAction",
            json!({
                "textDocument":{"uri":file_uri(path)},"range":range,"context":context
            }),
        )
        .ok()
    }

    pub fn rename(
        &mut self,
        path: &Path,
        line: usize,
        character: usize,
        new_name: &str,
    ) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/rename",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character},
                "newName": new_name
            }),
        )
        .ok()
    }

    pub fn references(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/references",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character},
                "context": {"includeDeclaration": true}
            }),
        )
        .ok()
    }

    pub fn declaration(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/declaration",
            json!({
                "textDocument":{"uri":file_uri(path)},
                "position":{"line":line,"character":character}
            }),
        )
        .ok()
    }

    pub fn definition(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/definition",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character}
            }),
        )
        .ok()
    }

    pub fn implementation(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/implementation",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character}
            }),
        )
        .ok()
    }

    pub fn type_definition(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/typeDefinition",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character}
            }),
        )
        .ok()
    }

    pub fn completion_item_resolve(&mut self, item: Value) -> Option<u64> {
        self.request("completionItem/resolve", item).ok()
    }

    pub fn execute_command(&mut self, command: &str, arguments: Vec<Value>) -> Option<u64> {
        self.request(
            "workspace/executeCommand",
            json!({"command": command, "arguments": arguments}),
        )
        .ok()
    }

    pub fn completion(&mut self, path: &Path, line: usize, character: usize) -> Option<u64> {
        let character = self.column(path, line, character);
        self.request(
            "textDocument/completion",
            json!({
                "textDocument": {"uri": file_uri(path)},
                "position": {"line": line, "character": character},
                "context": {"triggerKind": 1}
            }),
        )
        .ok()
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::LspClient;
    use serde_json::Value;
    use std::fs;
    use std::time::{Duration, Instant};

    fn node_server(script: &str) -> std::path::PathBuf {
        let root = std::env::var_os("RUST_CODE_NODE_TOOLS")
            .map(std::path::PathBuf::from)
            .or_else(|| crate::app::config_dir().map(|p| p.join("node-tools")))
            .expect("Set RUST_CODE_NODE_TOOLS to the npm installation prefix");
        let path = root.join("node_modules").join(script);
        assert!(path.is_file(), "Missing language server {}", path.display());
        path
    }

    fn wait_response(client: &mut LspClient, id: u64, seconds: u64) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < deadline {
            for message in client.poll() {
                if std::env::var_os("RUST_CODE_LSP_TEST_LOG").is_some() {
                    eprintln!(
                        "lsp test message: {}",
                        serde_json::to_string(&message)
                            .unwrap_or_default()
                            .chars()
                            .take(300)
                            .collect::<String>()
                    );
                }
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
        if crate::quiet_command("rust-analyzer")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("rust-code-lsp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"lsp_test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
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
                completion_count = result
                    .get("items")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .or_else(|| result.as_array().map(Vec::len))
                    .unwrap_or(0);
            }
            if completion_count == 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        assert!(
            completion_count > 0,
            "expected rust-analyzer completion items"
        );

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
                definition_ready = definition
                    .get("result")
                    .is_some_and(|result| !result.is_null());
            }
        }
        assert!(definition_ready, "expected definition location");

        let mut symbols_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !symbols_ready {
            let symbols_id = client.document_symbols(&file).unwrap();
            if let Some(symbols) = wait_response(&mut client, symbols_id, 2) {
                symbols_ready = symbols
                    .get("result")
                    .and_then(Value::as_array)
                    .is_some_and(|items| !items.is_empty());
            }
        }
        assert!(symbols_ready, "expected document symbols");

        let mut references_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !references_ready {
            let references_id = client.references(&file, 0, 10).unwrap();
            if let Some(references) = wait_response(&mut client, references_id, 2) {
                references_ready = references
                    .get("result")
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.len() >= 2);
            }
        }
        assert!(references_ready, "expected declaration and use references");

        let mut highlights_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !highlights_ready {
            let highlights_id = client.document_highlight(&file, 4, 30).unwrap();
            if let Some(highlights) = wait_response(&mut client, highlights_id, 2) {
                highlights_ready = highlights
                    .get("result")
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.len() >= 2);
            }
        }
        assert!(highlights_ready, "expected document highlights");

        let selection_id = client.selection_ranges(&file, 4, 30).unwrap();
        let selection = wait_response(&mut client, selection_id, 3).unwrap();
        assert!(
            selection
                .get("result")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty()),
            "expected selection ranges"
        );

        let mut tokens_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !tokens_ready {
            let tokens_id = client.semantic_tokens(&file).unwrap();
            if let Some(tokens) = wait_response(&mut client, tokens_id, 2) {
                tokens_ready = tokens
                    .get("result")
                    .and_then(|result| result.get("data"))
                    .and_then(Value::as_array)
                    .is_some_and(|items| !items.is_empty());
            }
        }
        assert!(tokens_ready, "expected semantic tokens");

        let mut folding_ready = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !folding_ready {
            let folding_id = client.folding_ranges(&file).unwrap();
            if let Some(folding) = wait_response(&mut client, folding_id, 2) {
                folding_ready = folding
                    .get("result")
                    .and_then(Value::as_array)
                    .is_some_and(|items| !items.is_empty());
            }
        }
        assert!(folding_ready, "expected folding ranges");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires Node.js and language servers in RUST_CODE_NODE_TOOLS"]
    fn typescript_language_server_completion_and_hover_respond() {
        let script = node_server("typescript-language-server/lib/cli.mjs");
        let root =
            std::env::temp_dir().join(format!("rust-code-ts-lsp-test-{}", std::process::id()));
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
                completion_count = result
                    .get("items")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .or_else(|| result.as_array().map(Vec::len))
                    .unwrap_or(0);
            }
        }
        assert!(completion_count > 0, "expected TypeScript completion items");

        let hover_id = client.hover(&file, 3, 20).unwrap();
        let hover = wait_response(&mut client, hover_id, 3).unwrap();
        assert!(
            hover.get("result").is_some_and(|result| !result.is_null()),
            "expected TypeScript hover documentation"
        );
        let formatting_id = client.formatting(&file, 4, true).unwrap();
        let formatting = wait_response(&mut client, formatting_id, 3).unwrap();
        assert!(
            formatting.get("result").and_then(Value::as_array).is_some(),
            "expected TypeScript formatting edits"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires Node.js and language servers in RUST_CODE_NODE_TOOLS"]
    fn pyright_completion_and_hover_respond() {
        let script = node_server("pyright/langserver.index.js");
        let root =
            std::env::temp_dir().join(format!("rust-code-pyright-test-{}", std::process::id()));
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
        let completion_count = result
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::len)
            .or_else(|| result.as_array().map(Vec::len))
            .unwrap_or(0);
        assert!(completion_count > 0, "expected Pyright completion items");

        let hover_id = client.hover(&file, 3, 16).unwrap();
        let hover = wait_response(&mut client, hover_id, 3).unwrap();
        assert!(
            hover.get("result").is_some_and(|result| !result.is_null()),
            "expected Pyright hover documentation"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires Node.js and language servers in RUST_CODE_NODE_TOOLS"]
    fn html_language_server_completion_responds() {
        let script = node_server("vscode-langservers-extracted/bin/vscode-html-language-server");
        let root =
            std::env::temp_dir().join(format!("rust-code-html-lsp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = "<htm
";
        let file = root.join("index.html");
        fs::write(&file, source).unwrap();
        let mut client =
            LspClient::spawn_node_server(&root, &script, "vscode-html-language-server").unwrap();
        client.did_open(&file, source);
        let completion_id = client.completion(&file, 0, 4).unwrap();
        let completion = wait_response(&mut client, completion_id, 5).unwrap();
        let result = completion.get("result").cloned().unwrap_or(Value::Null);
        let completion_count = result
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::len)
            .or_else(|| result.as_array().map(Vec::len))
            .unwrap_or(0);
        assert!(completion_count > 0, "expected HTML completion items");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires Node.js and language servers in RUST_CODE_NODE_TOOLS"]
    fn markdown_language_server_initializes() {
        let script =
            node_server("vscode-langservers-extracted/bin/vscode-markdown-language-server");
        let root =
            std::env::temp_dir().join(format!("rust-code-md-lsp-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let client =
            LspClient::spawn_node_server(&root, &script, "vscode-markdown-language-server");
        assert!(
            client.is_ok(),
            "expected Markdown language server initialization"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
