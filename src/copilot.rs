use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

const COPILOT_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

#[derive(Clone, Debug)]
pub struct CopilotConfig {
    pub provider: String, // "copilot" | "openai" | "anthropic" | "ollama" | "custom"
    pub model: String,
    pub api_key: String,
    pub base_url: String,
    pub github_token: String,
    pub github_user: String,
}

impl Default for CopilotConfig {
    fn default() -> Self {
        let mut cfg = Self {
            provider: "copilot".into(),
            model: "gpt-4o".into(),
            api_key: String::new(),
            base_url: "https://api.openai.com/v1/chat/completions".into(),
            github_token: String::new(),
            github_user: String::new(),
        };
        if let Ok(k) = std::env::var("OPENAI_API_KEY") {
            if !k.trim().is_empty() {
                cfg.provider = "openai".into();
                cfg.model = "gpt-4o-mini".into();
            }
        } else if let Ok(k) = std::env::var("ANTHROPIC_API_KEY") {
            if !k.trim().is_empty() {
                cfg.provider = "anthropic".into();
                cfg.model = "claude-3-5-sonnet-20241022".into();
            }
        }
        cfg
    }
}

impl CopilotConfig {
    // Resolve environment credentials only at request time, and only for
    // their original vendor. Never save those keys to the settings file.
    fn effective_key(&self) -> String {
        if !self.api_key.trim().is_empty() {
            return self.api_key.clone();
        }
        let name = match self.provider.as_str() {
            "openai" => "OPENAI_API_KEY",
            "anthropic" => "ANTHROPIC_API_KEY",
            _ => return String::new(),
        };
        std::env::var(name).unwrap_or_default()
    }

    pub fn is_configured(&self) -> bool {
        match self.provider.as_str() {
            "copilot" => !self.github_token.trim().is_empty(),
            "ollama" => !self.model.trim().is_empty(),
            _ => !self.effective_key().trim().is_empty(),
        }
    }

    pub fn load(config_dir: Option<PathBuf>) -> Self {
        let mut cfg = Self::default();
        let Some(path) = config_dir.map(|d| d.join("copilot.json")) else { return cfg; };
        let Ok(raw) = fs::read_to_string(path) else { return cfg; };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else { return cfg; };
        if let Some(s) = val.get("provider").and_then(Value::as_str) { cfg.provider = s.into(); }
        if let Some(s) = val.get("model").and_then(Value::as_str) { cfg.model = s.into(); }
        if let Some(s) = val.get("api_key").and_then(Value::as_str) { if !s.is_empty() { cfg.api_key = s.into(); } }
        if let Some(s) = val.get("base_url").and_then(Value::as_str) { if !s.is_empty() { cfg.base_url = s.into(); } }
        if let Some(s) = val.get("github_token").and_then(Value::as_str) { cfg.github_token = s.into(); }
        if let Some(s) = val.get("github_user").and_then(Value::as_str) { cfg.github_user = s.into(); }
        cfg
    }

    pub fn save(&self, config_dir: Option<PathBuf>) -> std::io::Result<()> {
        let dir = config_dir.ok_or(std::io::ErrorKind::NotFound)?;
        let val = json!({
            "provider": self.provider,
            "model": self.model,
            "api_key": self.api_key,
            "base_url": self.base_url,
            "github_token": self.github_token,
            "github_user": self.github_user,
        });
        crate::storage::write_private(&dir.join("copilot.json"), &serde_json::to_vec_pretty(&val)?)
    }
}

#[derive(Clone, Debug)]
pub struct DeviceCodeInfo {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
}

pub fn start_github_device_flow() -> Result<DeviceCodeInfo, String> {
    let resp = ureq::post("https://github.com/login/device/code")
        .set("Accept", "application/json")
        .set("User-Agent", "rust-code/1.0")
        .send_form(&[("client_id", COPILOT_CLIENT_ID), ("scope", "read:user")])
        .map_err(|e| format!("GitHub OAuth error: {e}"))?;
    let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let device_code = val.get("device_code").and_then(Value::as_str).ok_or("Missing device_code")?.to_string();
    let user_code = val.get("user_code").and_then(Value::as_str).ok_or("Missing user_code")?.to_string();
    let verification_uri = val.get("verification_uri").and_then(Value::as_str).unwrap_or("https://github.com/login/device").to_string();
    let interval = val.get("interval").and_then(Value::as_u64).unwrap_or(5);
    Ok(DeviceCodeInfo { device_code, user_code, verification_uri, interval })
}

pub fn poll_github_device_token(device_code: &str, interval: u64) -> Result<(String, String), String> {
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_secs(interval.max(5)));
        let resp = ureq::post("https://github.com/login/oauth/access_token")
            .set("Accept", "application/json")
            .set("User-Agent", "rust-code/1.0")
            .send_form(&[
                ("client_id", COPILOT_CLIENT_ID),
                ("device_code", device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .map_err(|e| e.to_string())?;
        let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if let Some(tok) = val.get("access_token").and_then(Value::as_str) {
            let user = ureq::get("https://api.github.com/user")
                .set("Authorization", &format!("token {tok}"))
                .set("User-Agent", "rust-code/1.0")
                .call()
                .ok()
                .and_then(|r| r.into_string().ok())
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.get("login").and_then(Value::as_str).map(String::from))
                .unwrap_or_else(|| "github-user".into());
            return Ok((tok.to_string(), user));
        }
        let err = val.get("error").and_then(Value::as_str).unwrap_or("");
        if err == "authorization_pending" || err == "slow_down" { continue; }
        return Err(format!("GitHub sign-in failed: {err}"));
    }
    Err("GitHub sign-in timed out".into())
}

fn fetch_copilot_bearer(github_token: &str) -> Result<String, String> {
    let resp = ureq::get("https://api.github.com/copilot_internal/v2/token")
        .set("Authorization", &format!("token {github_token}"))
        .set("Editor-Version", "vscode/1.96.0")
        .set("Editor-Plugin-Version", "copilot-chat/0.24.0")
        .set("User-Agent", "GithubCopilot/1.250.0")
        .call()
        .map_err(|e| format!("Copilot token exchange failed (ensure your GitHub account has Copilot enabled): {e}"))?;
    let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    val.get("token").and_then(Value::as_str).map(String::from).ok_or_else(|| "Missing Copilot session token".into())
}

pub fn send_chat_completion(
    cfg: &CopilotConfig,
    history: &[(String, String)],
    file_context: Option<(String, String)>,
) -> Result<String, String> {
    let mut sys = String::from("You are GitHub Copilot, an expert AI coding assistant inside a VS Code-compatible Rust IDE. Be concise, accurate, and provide clean code.");
    if let Some((filename, content)) = file_context {
        let snippet: String = content.chars().take(6000).collect();
        sys.push_str(&format!("\n\nActive file: `{filename}`\n```\n{snippet}\n```"));
    }

    if cfg.provider == "anthropic" {
        let msgs: Vec<Value> = history.iter().map(|(r, t)| {
            json!({ "role": if r == "You" { "user" } else { "assistant" }, "content": t })
        }).collect();
        let body = json!({
            "model": if cfg.model.is_empty() { "claude-3-5-sonnet-20241022" } else { &cfg.model },
            "max_tokens": 2048,
            "system": sys,
            "messages": msgs,
        });
        let resp = ureq::post("https://api.anthropic.com/v1/messages")
            .set("x-api-key", &cfg.effective_key())
            .set("anthropic-version", "2023-06-01")
            .set("Content-Type", "application/json")
            .send_bytes(&serde_json::to_vec(&body).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Anthropic API error: {e}"))?;
        let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        return val.get("content").and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| String::from("No message returned by Anthropic"));
    }

    let (url, bearer, extra_copilot) = match cfg.provider.as_str() {
        "copilot" => {
            let tok = fetch_copilot_bearer(&cfg.github_token)?;
            ("https://api.githubcopilot.com/chat/completions".to_string(), tok, true)
        }
        "ollama" => (
            if !cfg.base_url.trim().is_empty() && cfg.base_url != "https://api.openai.com/v1/chat/completions" { cfg.base_url.clone() } else { "http://localhost:11434/v1/chat/completions".into() },
            String::new(),
            false,
        ),
        "custom" => (cfg.base_url.clone(), cfg.api_key.clone(), false),
        _ => ("https://api.openai.com/v1/chat/completions".into(), cfg.effective_key(), false),
    };

    let mut msgs = vec![json!({ "role": "system", "content": sys })];
    for (r, t) in history {
        msgs.push(json!({ "role": if r == "You" { "user" } else { "assistant" }, "content": t }));
    }
    let body = json!({
        "model": if cfg.model.is_empty() { "gpt-4o" } else { &cfg.model },
        "messages": msgs,
    });
    let mut req = ureq::post(&url).set("Content-Type", "application/json");
    if !bearer.is_empty() { req = req.set("Authorization", &format!("Bearer {bearer}")); }
    if extra_copilot {
        req = req
            .set("Editor-Version", "vscode/1.96.0")
            .set("Editor-Plugin-Version", "copilot-chat/0.24.0")
            .set("Copilot-Integration-Id", "vscode-chat");
    }
    let resp = req
        .send_bytes(&serde_json::to_vec(&body).map_err(|e| e.to_string())?)
        .map_err(|e| match e {
            ureq::Error::Status(status, _) => format!("Chat API returned HTTP {status}"),
            ureq::Error::Transport(err) => format!("Chat connection failed ({})", err.kind()),
        })?;
    let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    val.get("choices").and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| String::from("No message returned by the model"))
}
