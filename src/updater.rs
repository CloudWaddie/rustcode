use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

const REPOSITORY: &str = "CloudWaddie/rustcode";
const USER_AGENT: &str = concat!("rust-code/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug)]
pub struct UpdateState {
    pub detail: String,
    pub restart_required: bool,
    pub update_ready: bool,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            detail: "Checking for updates".into(),
            restart_required: false,
            update_ready: false,
        }
    }
}

pub fn spawn() -> Arc<Mutex<UpdateState>> {
    let state = Arc::new(Mutex::new(UpdateState::default()));
    let thread_state = Arc::clone(&state);
    thread::spawn(move || {
        let result = check_and_install();
        let mut state = thread_state.lock().unwrap();
        match result {
            Ok(UpdateOutcome::Current) => {
                state.detail.clear();
            }
            Ok(UpdateOutcome::Installed(version)) => {
                state.detail = format!("Updated to {version}; restart rust-code");
                state.restart_required = true;
                state.update_ready = true;
            }
            Ok(UpdateOutcome::DevelopmentBuild) => {
                state.detail.clear();
            }
            Err(error) => {
                if std::env::var_os("RUST_CODE_UPDATE_LOG").is_some() { eprintln!("rust-code update check failed: {error}"); }
                // Update failure must never interrupt editing. Keep the status quiet unless verbose diagnostics are requested.
                state.detail.clear();
                if std::env::var_os("RUST_CODE_UPDATE_LOG").is_some() {
                    state.detail = format!("Update check failed: {error}");
                }
            }
        }
    });
    state
}

enum UpdateOutcome {
    Current,
    Installed(String),
    DevelopmentBuild,
}

fn check_and_install() -> Result<UpdateOutcome, String> {
    if std::env::var_os("RUST_CODE_DISABLE_UPDATE").is_some() {
        return Ok(UpdateOutcome::Current);
    }
    // Local builds must not be silently replaced by an unrelated release
    // after the user copies the executable out of the target directory.
    let Some(current) = option_env!("RUST_CODE_VERSION") else {
        return Ok(UpdateOutcome::DevelopmentBuild);
    };
    let release = latest_release()?;
    let tag = release.get("tag_name").and_then(Value::as_str).unwrap_or_default();
    let latest = tag.trim_start_matches('v');
    if latest.is_empty() || !version_is_newer(latest, current) {
        return Ok(UpdateOutcome::Current);
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    if is_cargo_target_executable(&executable) {
        return Ok(UpdateOutcome::DevelopmentBuild);
    }
    let asset_name = platform_asset_name();
    let asset = release
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|assets| assets.iter().find(|asset| asset.get("name").and_then(Value::as_str) == Some(asset_name)))
        .ok_or_else(|| format!("release asset {asset_name} is missing"))?;
    let url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("release asset {asset_name} has no download URL"))?;
    let new_path = sibling_path(&executable, ".new");
    download(url, &new_path)?;
    if fs::metadata(&new_path).map(|m| m.len()).unwrap_or(0) < 1_000_000 {
        let _ = fs::remove_file(&new_path);
        return Err("downloaded update is unexpectedly small".into());
    }
    install(&executable, &new_path)?;
    Ok(UpdateOutcome::Installed(format!("v{latest}")))
}

fn latest_release() -> Result<Value, String> {
    let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let response = ureq::get(&url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&response.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn download(url: &str, destination: &Path) -> Result<(), String> {
    let response = ureq::get(url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())?;
    let mut reader = response.into_reader();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let mut file = fs::File::create(destination).map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = file.metadata().map_err(|e| e.to_string())?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(destination, permissions).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn install(executable: &Path, new_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        install_windows(executable, new_path)
    }
    #[cfg(not(windows))]
    {
        install_unix(executable, new_path)
    }
}

#[cfg(not(windows))]
fn install_unix(executable: &Path, new_path: &Path) -> Result<(), String> {
    let backup = sibling_path(executable, ".old");
    let _ = fs::remove_file(&backup);
    fs::rename(executable, &backup).map_err(|e| e.to_string())?;
    if let Err(error) = fs::rename(new_path, executable) {
        let _ = fs::rename(&backup, executable);
        return Err(error.to_string());
    }
    let _ = fs::remove_file(&backup);
    Ok(())
}

#[cfg(windows)]
fn install_windows(executable: &Path, new_path: &Path) -> Result<(), String> {
    let script = sibling_path(executable, "-update.cmd");
    let pid = std::process::id();
    let contents = format!(
        "@echo off\r\n:wait\r\ntasklist /FI \"PID eq {pid}\" | find \"{pid}\" >nul\r\nif %errorlevel%==0 (\r\n  timeout /t 1 /nobreak >nul\r\n  goto wait\r\n)\r\nmove /y \"{}\" \"{}\" >nul\r\nstart \"\" \"{}\"\r\ndel \"%~f0\"\r\n",
        new_path.display(),
        executable.display(),
        executable.display()
    );
    fs::write(&script, contents).map_err(|e| e.to_string())?;
    crate::quiet_command("cmd")
        .args(["/C"])
        .arg(&script)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn sibling_path(executable: &Path, suffix: &str) -> PathBuf {
    let mut name = executable.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    executable.with_file_name(name)
}

fn is_cargo_target_executable(executable: &Path) -> bool {
    executable.components().any(|component| component.as_os_str() == "target")
}

fn platform_asset_name() -> &'static str {
    if cfg!(windows) {
        "rust-code-windows-x86_64.exe"
    } else {
        "rust-code-linux-x86_64"
    }
}

fn version_is_newer(latest: &str, current: &str) -> bool {
    let latest = semver_parts(latest);
    let current = semver_parts(current.trim_start_matches('v'));
    latest > current
}

fn semver_parts(version: &str) -> [u64; 3] {
    let base = version.split(['-', '+']).next().unwrap_or(version);
    let mut parts = [0u64; 3];
    for (index, part) in base.split('.').take(3).enumerate() {
        parts[index] = part.parse().unwrap_or(0);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{platform_asset_name, semver_parts, version_is_newer};

    #[test]
    fn compares_numeric_semver_parts() {
        assert!(version_is_newer("0.1.1", "0.1.0"));
        assert!(version_is_newer("0.2.0", "0.1.9"));
        assert!(!version_is_newer("0.1.0", "0.1.0"));
        assert!(!version_is_newer("0.1.0", "0.1.1"));
    }

    #[test]
    fn ignores_version_prefixes_and_suffixes() {
        assert_eq!(semver_parts("1.2.3-beta+4"), [1, 2, 3]);
    }

    #[test]
    fn selects_platform_asset_name() {
        if cfg!(windows) {
            assert_eq!(platform_asset_name(), "rust-code-windows-x86_64.exe");
        } else {
            assert_eq!(platform_asset_name(), "rust-code-linux-x86_64");
        }
    }
}
