//! Resolve links relative to the Markdown document, with the same root for
//! absolute workspace paths. A preview never executes a command or loads URLs.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Target {
    Anchor(String),
    File(PathBuf, String),
    External(String),
}
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Base {
    pub file: Option<PathBuf>,
    pub root: Option<PathBuf>,
}

fn unescape(value: &str) -> Option<String> {
    let mut bytes = value.as_bytes().iter().copied();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            b
        });
    }
    let decoded = String::from_utf8(out).ok()?;
    (!decoded.chars().any(char::is_control)).then_some(decoded)
}

impl Base {
    pub fn target(&self, raw: &str) -> Option<Target> {
        let href = raw.trim();
        if href.is_empty()
            || href.starts_with("//")
            || href.starts_with('\\')
            || href.chars().any(char::is_control)
        {
            return None;
        }
        if let Ok(url) = url::Url::parse(href) {
            return match url.scheme() {
                "https" | "http" if url.has_host() => Some(Target::External(url.into())),
                "mailto" if !url.path().is_empty() => Some(Target::External(url.into())),
                "file" if url.host_str().is_none() => {
                    let fragment = unescape(url.fragment().unwrap_or_default())?;
                    Some(Target::File(url.to_file_path().ok()?, fragment))
                }
                _ => None,
            };
        }
        let (path, hash) = href.split_once('#').unwrap_or((href, ""));
        let fragment = unescape(hash)?;
        if path.is_empty() {
            return Some(Target::Anchor(fragment));
        }
        let path = unescape(path.split('?').next()?)?;
        if path.contains(':') || path.contains('\\') || path.starts_with("//") {
            return None;
        }
        let path = if let Some(rel) = path.strip_prefix('/') {
            self.root.as_deref()?.join(rel)
        } else {
            self.file
                .as_deref()
                .and_then(Path::parent)
                .or(self.root.as_deref())?
                .join(path)
        };
        Some(Target::File(path, fragment))
    }
    pub fn resolve(&self, raw: &str) -> Option<Target> {
        let target = self.target(raw)?;
        let Target::File(path, hash) = target else {
            return Some(target);
        };
        let path = path.canonicalize().ok()?;
        if !path.is_file() {
            return None;
        }
        let root = self
            .root
            .as_deref()
            .or_else(|| self.file.as_deref()?.parent())?
            .canonicalize()
            .ok()?;
        if !path.starts_with(root) {
            return None;
        }
        if self
            .file
            .as_deref()
            .and_then(|p| p.canonicalize().ok())
            .as_ref()
            == Some(&path)
        {
            return Some(Target::Anchor(hash));
        }
        Some(Target::File(path, hash))
    }
}

pub(super) fn source_position(fragment: &str) -> Option<picker::Address> {
    let first = fragment.split('-').next()?.trim_start_matches(['l', 'L']);
    let (line, col) = first.split_once([',', ':']).unwrap_or((first, "1"));
    Some(picker::Address::new(line.parse().ok()?, col.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_links_percent_escapes_and_anchors_without_commands() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("home.md");
        let guide = dir.path().join("A + B#.md");
        fs::write(&file, "").unwrap();
        fs::write(&guide, "").unwrap();
        let base = Base {
            file: Some(file),
            root: Some(dir.path().into()),
        };
        let expected = Some(Target::File(
            guide.canonicalize().unwrap(),
            "intro".to_owned(),
        ));
        assert_eq!(base.resolve("./A%20+%20B%23.md#intro"), expected);
        assert_eq!(base.resolve("/A%20+%20B%23.md#intro"), expected);
        assert_eq!(
            base.resolve("home.md#%C3%A9"),
            Some(Target::Anchor("é".into()))
        );
        for link in [
            "command:run",
            "javascript:void(0)",
            "vscode:open",
            "data:text/html,x",
            "//example.com",
            "%2F%2Fserver",
            "%00",
            "invalid%",
        ] {
            assert_eq!(base.resolve(link), None, "{link}");
        }
        assert!(matches!(
            base.resolve("https://example.org/#here"),
            Some(Target::External(_))
        ));
        assert_eq!(
            source_position("L45,2-L50"),
            Some(picker::Address::new(45, 2))
        );
    }
    #[test]
    fn local_image_paths_stay_in_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let outside = dir.path().join("outside.png");
        fs::write(&outside, CODE_ICON_PNG).unwrap();
        let base = Base {
            file: Some(root.join("home.md")),
            root: Some(root.clone()),
        };
        assert_eq!(base.resolve("../outside.png"), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside, root.join("alias.png")).unwrap();
            assert_eq!(base.resolve("alias.png"), None);
        }
    }
}
