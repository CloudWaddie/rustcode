//! Declarative file and product icon themes. Read only files contained in the
//! installed extension. Never resolve URLs or execute extension entry points.
use super::*;
use crate::extensions::{Local, read_small, resource};
use std::io::{Cursor, Read};
use std::sync::OnceLock;

#[derive(Clone)]
pub(super) enum Source {
    Disabled,
    Seti,
    Shipped(&'static str),
    Package { root: PathBuf, path: PathBuf },
}
#[derive(Clone)]
pub(in crate::app) struct Choice {
    pub id: String,
    pub label: String,
    pub owner: Option<String>,
    pub kind: Kind,
    pub(super) source: Source,
}

pub(super) fn bundled(name: &str) -> Option<&'static [u8]> {
    static BUNDLE: OnceLock<HashMap<String, Vec<u8>>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            let data = include_bytes!("../../../assets/fileicons.zip");
            let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(data.as_slice())) else {
                return HashMap::new();
            };
            let mut files = HashMap::new();
            for i in 0..zip.len() {
                let Ok(mut file) = zip.by_index(i) else {
                    continue;
                };
                let mut data = Vec::new();
                if file.read_to_end(&mut data).is_ok() {
                    if let Ok(name) = file.name() {
                        files.insert(name.into_owned(), data);
                    }
                }
            }
            files
        })
        .get(name)
        .map(Vec::as_slice)
}

impl Source {
    pub(super) fn document(&self) -> Option<Value> {
        let data;
        let text = match self {
            Self::Disabled => return Some(serde_json::json!({})),
            Self::Seti => include_str!("../../../assets/vs-seti-icon-theme.json"),
            Self::Shipped(path) => std::str::from_utf8(bundled(path)?).ok()?,
            Self::Package { path, .. } => {
                data = read_small(path, 8 * 1024 * 1024)?;
                &data
            }
        };
        jsonc_parser::parse_to_serde_value(text, &Default::default()).ok()
    }

    pub(super) fn asset(&self, name: &str, limit: u64) -> Option<Vec<u8>> {
        if name.len() > 1024 || name.contains(':') || Path::new(name).is_absolute() {
            return None;
        }
        match self {
            Self::Shipped(path) => {
                let (folder, _) = path.split_once('/')?;
                let name = name.strip_prefix("./").unwrap_or(name);
                Some(bundled(&format!("{folder}/{name}"))?.to_vec())
            }
            Self::Package { root, path } => {
                // Themes frequently use ../icons relative to their own file.
                let path = path.parent()?.join(name).canonicalize().ok()?;
                if !path.starts_with(root) || !path.is_file() {
                    return None;
                }
                let file = fs::File::open(path).ok()?;
                if file.metadata().ok()?.len() > limit {
                    return None;
                }
                let mut data = Vec::new();
                file.take(limit + 1).read_to_end(&mut data).ok()?;
                (data.len() as u64 <= limit).then_some(data)
            }
            _ => None,
        }
    }
}

fn entry(kind: Kind, id: &str, label: &str, owner: Option<&str>, source: Source) -> Choice {
    Choice {
        kind,
        id: id.into(),
        label: label.into(),
        owner: owner.map(str::to_owned),
        source,
    }
}

pub(super) fn list<'a>(packages: impl IntoIterator<Item = &'a Local>) -> Vec<Choice> {
    use Kind::*;
    let mut choices = vec![
        entry(File, "none", "None", None, Source::Disabled),
        entry(
            File,
            "vs-minimal",
            "Minimal (Visual Studio Code)",
            Some("vscode.theme-defaults"),
            Source::Shipped("theme-defaults/vs_minimal-icon-theme.json"),
        ),
        entry(
            File,
            "vs-seti",
            "Seti (Visual Studio Code)",
            Some("vscode.theme-seti"),
            Source::Seti,
        ),
        entry(
            File,
            "vscode-modern-icons",
            "VS Code Modern Icons",
            Some("vscode.vscode-modern-icons"),
            Source::Shipped("theme-modern-icons/vscode-modern-icons-icon-theme.json"),
        ),
        entry(
            File,
            "vscode-modern-color-icons",
            "VS Code Modern Color Icons",
            Some("vscode.vscode-modern-icons"),
            Source::Shipped("theme-modern-icons/vscode-modern-color-icons-icon-theme.json"),
        ),
        entry(Product, "Default", "Default", None, Source::Disabled),
    ];
    let mut seen: HashSet<_> = choices
        .iter()
        .map(|c| (c.kind, c.id.to_lowercase()))
        .collect();
    for package in packages {
        let Some(root) = package.root.canonicalize().ok() else {
            continue;
        };
        for (kind, key) in [(File, "iconThemes"), (Product, "productIconThemes")] {
            for item in package.manifest["contributes"][key]
                .as_array()
                .into_iter()
                .flatten()
                .take(256)
            {
                let valid =
                    |v: &str| !v.is_empty() && v.len() <= 256 && !v.contains(char::is_control);
                let Some(id) = item["id"].as_str().filter(|s| valid(s)) else {
                    continue;
                };
                let label = item["label"].as_str().filter(|s| valid(s)).unwrap_or(id);
                let Some(path) = item["path"].as_str().and_then(|s| resource(&root, s)) else {
                    continue;
                };
                if seen.insert((kind, id.to_lowercase())) {
                    choices.push(entry(
                        kind,
                        id,
                        label,
                        Some(&package.id),
                        Source::Package {
                            root: root.clone(),
                            path,
                        },
                    ));
                }
            }
        }
    }
    choices.sort_by_cached_key(|c| (c.owner.is_some(), c.label.to_lowercase()));
    choices
}
