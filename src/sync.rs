use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct SyncState {
    pub enabled: bool,
    pub gist_id: String,
    pub last_synced: String,
}

impl SyncState {
    pub fn load(config_dir: Option<PathBuf>) -> Self {
        let Some(path) = config_dir.map(|d| d.join("sync_state.json")) else { return Self::default(); };
        let Ok(raw) = fs::read_to_string(path) else { return Self::default(); };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else { return Self::default(); };
        Self {
            enabled: val.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            gist_id: val.get("gist_id").and_then(Value::as_str).unwrap_or("").into(),
            last_synced: val.get("last_synced").and_then(Value::as_str).unwrap_or("").into(),
        }
    }

    pub fn save(&self, config_dir: Option<PathBuf>) {
        let Some(dir) = config_dir else { return; };
        let _ = fs::create_dir_all(&dir);
        let val = json!({
            "enabled": self.enabled,
            "gist_id": self.gist_id,
            "last_synced": self.last_synced,
        });
        let _ = fs::write(dir.join("sync_state.json"), serde_json::to_string_pretty(&val).unwrap_or_default());
    }
}

pub fn push_settings_sync(config_dir: PathBuf, github_token: &str, state: &mut SyncState) -> Result<String, String> {
    let settings = fs::read_to_string(config_dir.join("settings.json")).unwrap_or_else(|_| "{}".into());
    let keybindings = fs::read_to_string(config_dir.join("keybindings.json")).unwrap_or_else(|_| "[]".into());
    let bundle = json!({
        "settings.json": settings,
        "keybindings.json": keybindings,
    });
    let bundle_str = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    let _ = fs::write(config_dir.join("sync_bundle.json"), &bundle_str);

    let token = if !github_token.trim().is_empty() {
        github_token.trim().to_string()
    } else {
        std::env::var("GITHUB_TOKEN").unwrap_or_default()
    };

    if token.is_empty() {
        state.enabled = true;
        state.last_synced = "Local snapshot saved (Sign in with GitHub for cloud Gist sync)".into();
        state.save(Some(config_dir));
        return Ok(state.last_synced.clone());
    }

    let body = json!({
        "description": "Rust Code Settings Sync",
        "public": false,
        "files": {
            "rust-code-settings-sync.json": { "content": bundle_str }
        }
    });
    let payload = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let resp = if state.gist_id.is_empty() {
        ureq::post("https://api.github.com/gists")
            .set("Authorization", &format!("token {token}"))
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", "rust-code/1.0")
            .set("Content-Type", "application/json")
            .send_bytes(&payload)
    } else {
        ureq::request("PATCH", &format!("https://api.github.com/gists/{}", state.gist_id))
            .set("Authorization", &format!("token {token}"))
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", "rust-code/1.0")
            .set("Content-Type", "application/json")
            .send_bytes(&payload)
    }.map_err(|e| format!("Settings Sync push failed: {e}"))?;

    let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if let Some(id) = val.get("id").and_then(Value::as_str) {
        state.gist_id = id.to_string();
    }
    state.enabled = true;
    state.last_synced = format!("Synced to GitHub Gist ({})", &state.gist_id.chars().take(8).collect::<String>());
    state.save(Some(config_dir));
    Ok(state.last_synced.clone())
}

pub fn pull_settings_sync(config_dir: PathBuf, github_token: &str, state: &mut SyncState) -> Result<String, String> {
    let token = if !github_token.trim().is_empty() {
        github_token.trim().to_string()
    } else {
        std::env::var("GITHUB_TOKEN").unwrap_or_default()
    };

    let bundle_raw = if !token.is_empty() && !state.gist_id.is_empty() {
        let resp = ureq::get(&format!("https://api.github.com/gists/{}", state.gist_id))
            .set("Authorization", &format!("token {token}"))
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", "rust-code/1.0")
            .call()
            .map_err(|e| format!("Settings Sync pull failed: {e}"))?;
        let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        val.get("files")
            .and_then(|f| f.get("rust-code-settings-sync.json"))
            .and_then(|f| f.get("content"))
            .and_then(Value::as_str)
            .ok_or("Synced gist missing rust-code-settings-sync.json")?
            .to_string()
    } else {
        fs::read_to_string(config_dir.join("sync_bundle.json"))
            .map_err(|_| "No cloud Gist or local sync snapshot found yet. Run 'Settings Sync: Sync Now' first.".to_string())?
    };

    let bundle: Value = serde_json::from_str(&bundle_raw).map_err(|e| e.to_string())?;
    if let Some(s) = bundle.get("settings.json").and_then(Value::as_str) {
        let _ = fs::write(config_dir.join("settings.json"), s);
    }
    if let Some(k) = bundle.get("keybindings.json").and_then(Value::as_str) {
        let _ = fs::write(config_dir.join("keybindings.json"), k);
    }
    state.last_synced = "Pulled settings & keybindings".into();
    state.save(Some(config_dir));
    Ok(state.last_synced.clone())
}
