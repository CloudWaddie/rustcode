//! One source of truth for the extension host, gallery, and command line.
//! Support both unpacked VS Code directories and old RustCode VSIX installs.
use semver::Version;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub mod cli;
pub mod install;
pub mod registry;

pub const MANIFEST_LIMIT: u64 = 8 * 1024 * 1024;
pub fn directory() -> Option<PathBuf> {
    crate::cli::config()
        .extensions
        .clone()
        .or_else(|| crate::app::config_dir().map(|d| d.join("extensions")))
}

pub fn platform() -> String {
    let os = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        "linux" if cfg!(target_env = "musl") => "alpine",
        os => os,
    };
    let cpu = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "arm" => "armhf",
        "x86" => "ia32",
        arch => arch,
    };
    format!("{os}-{cpu}")
}

pub fn valid_id(id: &str) -> bool {
    let valid = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    };
    id.split_once('.')
        .is_some_and(|(publisher, name)| valid(publisher) && valid(name))
}

pub fn identity(manifest: &Value) -> Option<String> {
    let id = format!(
        "{}.{}",
        manifest.get("publisher")?.as_str()?,
        manifest.get("name")?.as_str()?
    );
    valid_id(&id).then(|| id.to_ascii_lowercase())
}

pub fn read_small(path: &Path, limit: u64) -> Option<String> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut data = String::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_string(&mut data)
        .ok()?;
    if data.starts_with('\u{feff}') {
        data.remove(0);
    }
    (data.len() as u64 <= limit).then_some(data)
}

/// Resource references in a package can never read outside its root.
pub fn resource(root: &Path, name: &str) -> Option<PathBuf> {
    let name = Path::new(name);
    if name
        .components()
        .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let resolved = root.join(name).canonicalize().ok()?;
    (resolved.starts_with(root.canonicalize().ok()?) && resolved.is_file()).then_some(resolved)
}

#[derive(Debug, Clone)]
pub struct Local {
    pub id: String,
    pub folder: PathBuf,
    pub root: PathBuf,
    pub manifest: Arc<Value>,
    pub registry: bool,
}

impl Local {
    pub fn version(&self) -> &str {
        self.manifest["version"].as_str().unwrap_or("0.0.0")
    }
    pub fn title(&self) -> &str {
        self.manifest["displayName"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| self.manifest["name"].as_str())
            .unwrap_or(&self.id)
    }
    pub fn readme(&self, change_log: bool) -> Option<String> {
        let files: &[&str] = if change_log {
            &["changelog.md", "changes.md", "changelog.txt", "changelog"]
        } else {
            &["readme.md", "readme.txt", "readme"]
        };
        let paths = fs::read_dir(&self.root)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                files
                    .iter()
                    .position(|p| p.eq_ignore_ascii_case(&name))
                    .map(|n| (n, name))
            });
        let (_, name) = paths.min()?;
        read_small(&resource(&self.root, &name)?, 2 * 1024 * 1024)
    }
    fn sort_key(&self) -> (Option<Version>, bool, &Path) {
        (
            Version::parse(self.version()).ok(),
            self.root == self.folder,
            &self.folder,
        )
    }
    fn from_folder(folder: PathBuf) -> Option<Self> {
        if fs::symlink_metadata(&folder).ok()?.file_type().is_symlink() {
            return None;
        }
        let root = if folder.join("package.json").is_file() {
            folder.clone()
        } else {
            folder.join("extension")
        };
        if root != folder && fs::symlink_metadata(&root).ok()?.file_type().is_symlink() {
            return None;
        }
        let path = resource(&root, "package.json")?;
        let mut manifest: Value = serde_json::from_str(&read_small(&path, MANIFEST_LIMIT)?).ok()?;
        let id = identity(&manifest)?;
        if let Some(nls) = resource(&root, "package.nls.json")
            .and_then(|p| read_small(&p, MANIFEST_LIMIT))
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            let mut budget = MANIFEST_LIMIT as usize;
            for key in ["displayName", "description", "contributes"] {
                if let Some(field) = manifest.get_mut(key) {
                    translate(field, &nls, &mut budget);
                }
            }
        }
        let registry = resource(&root, ".rustcode-source.json")
            .and_then(|p| read_small(&p, 1024))
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .is_some_and(|s| {
                s["id"] == id && s["source"] == "open-vsx" && s["version"] == manifest["version"]
            });
        Some(Self {
            id,
            folder,
            root,
            manifest: Arc::new(manifest),
            registry,
        })
    }
}

fn translate(item: &mut Value, nls: &Value, budget: &mut usize) {
    match item {
        Value::Array(values) => {
            for v in values {
                translate(v, nls, budget)
            }
        }
        Value::Object(values) => {
            for v in values.values_mut() {
                translate(v, nls, budget)
            }
        }
        Value::String(s) if s.starts_with('%') && s.ends_with('%') && s.len() > 2 => {
            if let Some(text) = nls
                .get(&s[1..s.len() - 1])
                .and_then(|v| v.as_str().or_else(|| v.get("message")?.as_str()))
                && text.len() <= *budget
            {
                *budget -= text.len();
                *s = text.to_owned();
            }
        }
        _ => {}
    }
}
fn all(root: &Path) -> Vec<Local> {
    if root.as_os_str().is_empty() {
        return vec![];
    }
    let Ok(files) = fs::read_dir(root) else {
        return vec![];
    };
    files
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|t| t.is_dir())
                && !entry.file_name().to_string_lossy().starts_with('.')
        })
        .filter_map(|entry| Local::from_folder(entry.path()))
        .collect()
}
pub fn scan(root: &Path) -> Vec<Local> {
    let mut unique = BTreeMap::<String, Local>::new();
    for entry in all(root) {
        if unique
            .get(&entry.id)
            .is_none_or(|old| entry.sort_key() > old.sort_key())
        {
            unique.insert(entry.id.clone(), entry);
        }
    }
    unique.into_values().collect()
}

pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}
pub fn matches_category(value: &Value, category: &str) -> bool {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|c| c.eq_ignore_ascii_case(category))
}
