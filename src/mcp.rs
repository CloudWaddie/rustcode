use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct McpTool {
    pub server: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

pub struct McpClient {
    pub config: McpServerConfig,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    pub tools: Vec<McpTool>,
    pub server_info: String,
}

impl McpClient {
    pub fn spawn(config: McpServerConfig, cwd: &Path) -> Result<Self, String> {
        let mut cmd = crate::quiet_command(&config.command);
        cmd.args(&config.args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (k, v) in &config.env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().map_err(|e| format!("Failed to start MCP server '{}': {e}", config.name))?;
        let stdin = child.stdin.take().ok_or("Missing stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("Missing stdout")?);
        let mut client = Self {
            config,
            child,
            stdin,
            stdout,
            next_id: 1,
            tools: Vec::new(),
            server_info: String::new(),
        };
        client.initialize()?;
        let _ = client.refresh_tools();
        Ok(client)
    }

    fn send_json(&mut self, value: &Value) -> Result<(), String> {
        let line = serde_json::to_string(value).map_err(|e| e.to_string())?;
        writeln!(self.stdin, "{line}").map_err(|e| format!("MCP write failed: {e}"))?;
        self.stdin.flush().map_err(|e| format!("MCP flush failed: {e}"))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        self.send_json(&payload)?;
        for _ in 0..32 {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).map_err(|e| format!("MCP read failed: {e}"))?;
            if n == 0 {
                return Err("MCP server closed stdout".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() { continue; }
            if let Ok(msg) = serde_json::from_str::<Value>(trimmed) {
                if msg.get("id").and_then(Value::as_u64) == Some(id) {
                    if let Some(err) = msg.get("error") {
                        return Err(format!("MCP error: {err}"));
                    }
                    return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                }
            }
        }
        Err("MCP response timed out".into())
    }

    pub fn initialize(&mut self) -> Result<(), String> {
        let res = self.request("initialize", json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "rust-code", "version": "0.1.0" }
        }))?;
        let name = res.pointer("/serverInfo/name").and_then(Value::as_str).unwrap_or(&self.config.name);
        let ver = res.pointer("/serverInfo/version").and_then(Value::as_str).unwrap_or("unknown");
        self.server_info = format!("{name} v{ver}");
        let _ = self.send_json(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        Ok(())
    }

    pub fn refresh_tools(&mut self) -> Result<Vec<McpTool>, String> {
        let res = self.request("tools/list", json!({}))?;
        let mut out = Vec::new();
        if let Some(arr) = res.get("tools").and_then(Value::as_array) {
            for t in arr {
                let Some(name) = t.get("name").and_then(Value::as_str) else { continue; };
                out.push(McpTool {
                    server: self.config.name.clone(),
                    name: name.to_string(),
                    description: t.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                    input_schema: t.get("inputSchema").cloned().unwrap_or(json!({})),
                });
            }
        }
        self.tools = out.clone();
        Ok(out)
    }

    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<String, String> {
        let res = self.request("tools/call", json!({ "name": name, "arguments": arguments }))?;
        if let Some(arr) = res.get("content").and_then(Value::as_array) {
            let texts: Vec<&str> = arr.iter().filter_map(|item| item.get("text").and_then(Value::as_str)).collect();
            if !texts.is_empty() {
                return Ok(texts.join("\n"));
            }
        }
        Ok(serde_json::to_string_pretty(&res).unwrap_or_default())
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn load_mcp_configs(workspace: &Path) -> Vec<McpServerConfig> {
    let mut configs = Vec::new();
    let cfg_path = workspace.join(".vscode").join("mcp.json");
    let Ok(text) = std::fs::read_to_string(cfg_path) else { return configs; };
    let Ok(val) = serde_json::from_str::<Value>(&text) else { return configs; };
    let servers = val.get("servers").or_else(|| val.get("mcpServers")).and_then(Value::as_object);
    if let Some(map) = servers {
        for (name, spec) in map {
            let Some(command) = spec.get("command").and_then(Value::as_str) else { continue; };
            let args = spec.get("args").and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let mut env = HashMap::new();
            if let Some(eobj) = spec.get("env").and_then(Value::as_object) {
                for (ek, ev) in eobj {
                    if let Some(s) = ev.as_str() { env.insert(ek.clone(), s.to_string()); }
                }
            }
            configs.push(McpServerConfig { name: name.clone(), command: command.to_string(), args, env });
        }
    }
    configs
}

pub struct McpManager {
    pub clients: HashMap<String, Arc<Mutex<McpClient>>>,
    pub last_errors: HashMap<String, String>,
}

impl McpManager {
    pub fn new() -> Self {
        Self { clients: HashMap::new(), last_errors: HashMap::new() }
    }

    pub fn start_all(&mut self, workspace: &Path) -> (usize, usize) {
        let configs = load_mcp_configs(workspace);
        let mut started = 0;
        let mut failed = 0;
        for cfg in configs {
            if self.clients.contains_key(&cfg.name) {
                started += 1;
                continue;
            }
            match McpClient::spawn(cfg.clone(), workspace) {
                Ok(client) => {
                    self.last_errors.remove(&cfg.name);
                    self.clients.insert(cfg.name, Arc::new(Mutex::new(client)));
                    started += 1;
                }
                Err(err) => {
                    self.last_errors.insert(cfg.name, err);
                    failed += 1;
                }
            }
        }
        (started, failed)
    }

    pub fn all_tools(&self) -> Vec<McpTool> {
        let mut out = Vec::new();
        for client in self.clients.values() {
            if let Ok(c) = client.lock() {
                out.extend(c.tools.clone());
            }
        }
        out
    }

    pub fn call_tool(&self, server: &str, tool: &str, args: Value) -> Result<String, String> {
        let Some(client) = self.clients.get(server) else {
            return Err(format!("MCP server '{server}' is not running"));
        };
        let mut guard = client.lock().map_err(|_| "MCP lock poisoned".to_string())?;
        guard.call_tool(tool, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_stdio_handshake_lists_and_calls_tools() {
        let script = r#"
import sys, json
for line in sys.stdin:
    msg = json.loads(line)
    mid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"serverInfo":{"name":"test-mcp","version":"1.0"}}}), flush=True)
    elif method == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object"}}]}}), flush=True)
    elif method == "tools/call":
        txt = msg.get("params",{}).get("arguments",{}).get("msg","")
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"content":[{"type":"text","text":"echo:"+txt}]}}), flush=True)
"#;
        let cfg = McpServerConfig {
            name: "test".into(),
            command: "python3".into(),
            args: vec!["-c".into(), script.into()],
            env: HashMap::new(),
        };
        let mut client = McpClient::spawn(cfg, Path::new("/tmp")).expect("spawn mcp");
        assert_eq!(client.server_info, "test-mcp v1.0");
        assert_eq!(client.tools.len(), 1);
        assert_eq!(client.tools[0].name, "echo");
        let reply = client.call_tool("echo", json!({"msg": "hello"})).expect("call tool");
        assert_eq!(reply, "echo:hello");
    }
}
