use serde_json::{Value, json};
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
        let Some(path) = config_dir.map(|d| d.join("sync_state.json")) else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return Self::default();
        };
        Self {
            enabled: val.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            gist_id: val
                .get("gist_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            last_synced: val
                .get("last_synced")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
        }
    }

    pub fn save(&self, config_dir: Option<PathBuf>) {
        let Some(dir) = config_dir else {
            return;
        };
        let _ = fs::create_dir_all(&dir);
        let val = json!({
            "enabled": self.enabled,
            "gist_id": self.gist_id,
            "last_synced": self.last_synced,
        });
        let _ = crate::storage::write_private(
            &dir.join("sync_state.json"),
            serde_json::to_string_pretty(&val)
                .unwrap_or_default()
                .as_bytes(),
        );
    }
}

fn snapshot(config_dir: &std::path::Path) -> Result<String, String> {
    let read = |name: &str, fallback: &str| match fs::read_to_string(config_dir.join(name)) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(fallback.to_string()),
        Err(error) => Err(format!("Failed to read {name}. {error}")),
    };
    let bundle = json!({
        "settings.json":read("settings.json","{}")?,
        "keybindings.json":read("keybindings.json","[]")?,
    });
    let text = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    Ok(text)
}

fn save_snapshot(config_dir: &std::path::Path) -> Result<String, String> {
    let text = snapshot(config_dir)?;
    crate::storage::write_private(&config_dir.join("sync_bundle.json"), text.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(text)
}

pub(crate) fn backup_local(config_dir: PathBuf) -> Result<String, String> {
    save_snapshot(&config_dir)?;
    Ok(format!(
        "Settings and keyboard shortcuts saved to {}",
        config_dir.join("sync_bundle.json").display()
    ))
}

pub fn push_settings_sync(
    config_dir: PathBuf,
    github_token: &str,
    state: &mut SyncState,
) -> Result<String, String> {
    let bundle_str = save_snapshot(&config_dir)?;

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
        ureq::request(
            "PATCH",
            &format!("https://api.github.com/gists/{}", state.gist_id),
        )
        .set("Authorization", &format!("token {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "rust-code/1.0")
        .set("Content-Type", "application/json")
        .send_bytes(&payload)
    }
    .map_err(|e| format!("Settings Sync push failed: {e}"))?;

    let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if let Some(id) = val.get("id").and_then(Value::as_str) {
        state.gist_id = id.to_string();
    }
    state.enabled = true;
    state.last_synced = format!(
        "Synced to GitHub Gist ({})",
        &state.gist_id.chars().take(8).collect::<String>()
    );
    state.save(Some(config_dir));
    Ok(state.last_synced.clone())
}

pub fn pull_settings_sync(
    config_dir: PathBuf,
    github_token: &str,
    state: &mut SyncState,
) -> Result<String, String> {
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
        let val: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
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

    restore(&config_dir, &bundle_raw)?;
    state.last_synced = "Pulled settings & keybindings".into();
    state.save(Some(config_dir));
    Ok(state.last_synced.clone())
}

pub(crate) fn cloud_available(token: &str) -> bool {
    !token.trim().is_empty() || std::env::var("GITHUB_TOKEN").is_ok_and(|s| !s.trim().is_empty())
}

// Check both documents before touching the live preferences. Retain the
// original JSONC rather than serializing and losing comments.
fn restore(dir: &std::path::Path, raw: &str) -> Result<(), String> {
    use jsonc_parser::{ParseOptions, cst::CstRootNode};
    let bundle: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let read = |name: &str, object: bool| {
        let text = bundle
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Missing {name} in backup."))?;
        let value = CstRootNode::parse(
            text.trim_start_matches('\u{feff}'),
            &ParseOptions::default(),
        )
        .map_err(|e| format!("Invalid {name}. {e}"))?
        .to_serde_value();
        if !value
            .as_ref()
            .is_some_and(|v| if object { v.is_object() } else { v.is_array() })
        {
            return Err(format!("Invalid {name} in backup."));
        }
        Ok(text)
    };
    let settings = read("settings.json", true)?;
    let keys = read("keybindings.json", false)?;
    let before = snapshot(dir)?;
    let save = |name: &str, text: &str| {
        crate::storage::write_private(&dir.join(name), text.as_bytes())
            .map_err(|e| format!("Could not save {name}. {e}"))
    };
    save("before-restore.json", &before)?;
    save("settings.json", settings)?;
    if let Err(error) = save("keybindings.json", keys) {
        let old: Value = serde_json::from_str(&before).map_err(|e| e.to_string())?;
        if let Some(original) = old.get("settings.json").and_then(Value::as_str) {
            save("settings.json", original)?;
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_backup_validates_both_files_and_keeps_the_previous_version() {
        let dir = std::env::temp_dir().join(format!(
            "rust-code-settings-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let text = "{\n// font\n\"editor.fontSize\": 18,\n}\n";
        fs::write(&path, text).unwrap();
        backup_local(dir.clone()).unwrap();
        let stored = fs::read_to_string(dir.join("sync_bundle.json")).unwrap();
        fs::write(&path, "{}").unwrap();
        let invalid = json!({"settings.json":text,"keybindings.json":"{}"});
        assert!(restore(&dir, &invalid.to_string()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        restore(&dir, &stored).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let backup: Value =
            serde_json::from_slice(&fs::read(dir.join("before-restore.json")).unwrap()).unwrap();
        assert_eq!(backup["settings.json"], "{}");
        fs::remove_dir_all(dir).unwrap();
    }
}
