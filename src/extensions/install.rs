//! Unpack in a new directory on the extension volume. Only switch the live
//! directory after every file and the package identity have been checked.
use super::*;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Seek};

pub const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const MAX_EXPANDED: u64 = 768 * 1024 * 1024;
const MAX_ENTRIES: usize = 65_536;

#[derive(Debug, Clone, Default)]
pub struct Expected {
    pub id: String,
    pub version: String,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn component(part: &str) -> bool {
    if part.is_empty()
        || part == "."
        || part == ".."
        || part.ends_with(['.', ' '])
        || part
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return false;
    }
    let base = part.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !["COM", "LPT"].into_iter().any(|prefix| {
        base.strip_prefix(prefix)
            .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
    })
}

fn unpack(reader: impl Read + Seek, stage: &Path) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(reader)?;
    if archive.len() > MAX_ENTRIES || archive.has_overlapping_files()? {
        return Err(invalid(
            "The VSIX has too many entries or overlapping files.",
        ));
    }
    let mut written = HashSet::new();
    let mut remaining = MAX_EXPANDED;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        let trimmed = name.strip_suffix('/').unwrap_or(&name);
        if name.len() > 4096
            || !trimmed.split('/').all(component)
            || entry.enclosed_name().is_none()
            || entry.is_symlink()
            || entry.encrypted()
        {
            return Err(invalid(format!("Invalid VSIX entry: {name:?}")));
        }
        let Some(relative) = trimmed.strip_prefix("extension/") else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        if !entry.is_file()
            || relative.eq_ignore_ascii_case(".rustcode-source.json")
            || !written.insert(relative.to_lowercase())
        {
            return Err(invalid(format!(
                "Invalid or duplicate VSIX file: {relative:?}"
            )));
        }
        let size = entry.size();
        if size > remaining || (relative == "package.json" && size > MANIFEST_LIMIT) {
            return Err(invalid("The unpacked extension is too large."));
        }
        remaining -= size;
        let path = stage.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = File::create_new(&path)?;
        let n = io::copy(&mut entry.by_ref().take(size + 1), &mut file)?;
        if n != size {
            return Err(invalid(format!("Incomplete VSIX file: {relative:?}")));
        }
        #[cfg(unix)]
        if entry.unix_mode().unwrap_or_default() & 0o111 != 0 {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

fn validate(stage: &Path, expected: Option<&Expected>) -> io::Result<(String, String)> {
    let manifest = resource(stage, "package.json")
        .and_then(|p| read_small(&p, MANIFEST_LIMIT))
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .ok_or_else(|| invalid("The VSIX has no valid extension/package.json."))?;
    let id = identity(&manifest).ok_or_else(|| invalid("Invalid extension publisher or name."))?;
    let version = manifest["version"]
        .as_str()
        .filter(|s| s.len() < 96 && Version::parse(s).is_ok())
        .ok_or_else(|| invalid("Invalid or missing extension version."))?
        .to_owned();
    if let Some(wanted) = expected {
        if id != wanted.id || version != wanted.version {
            return Err(invalid(
                "The downloaded VSIX does not match the requested extension and version.",
            ));
        }
        let source = serde_json::json!({"id":id, "version":version, "source":"open-vsx"});
        fs::write(stage.join(".rustcode-source.json"), source.to_string())?;
    }
    if let Some(main) = manifest["main"].as_str() {
        let main = main.replace('\\', "/");
        if ![
            main.clone(),
            format!("{main}.js"),
            format!("{main}.cjs"),
            format!("{main}.json"),
            format!("{main}/index.js"),
        ]
        .iter()
        .any(|p| resource(stage, p).is_some())
        {
            return Err(invalid(
                "The extension's main entry must exist inside the VSIX.",
            ));
        }
    }
    Ok((id, version))
}

pub fn local(root: &Path, package: &Path, force: bool) -> Result<Local, String> {
    if !package.is_file() {
        return Err(format!("Not a regular VSIX file: {}", package.display()));
    }
    let file = File::open(package).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_PACKAGE {
        return Err("The VSIX exceeds 256 MB.".into());
    }
    install(root, file, None, force).map_err(|e| e.to_string())
}

pub(super) fn download(
    root: &Path,
    data: &[u8],
    expected: &Expected,
    force: bool,
) -> Result<Local, String> {
    install(root, io::Cursor::new(data), Some(expected), force).map_err(|e| e.to_string())
}

fn install(
    root: &Path,
    reader: impl Read + Seek,
    expected: Option<&Expected>,
    force: bool,
) -> io::Result<Local> {
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(root)?;
    unpack(reader, stage.path())?;
    let (id, version) = validate(stage.path(), expected)?;
    let _lock = lock(root)?;
    let previous = existing(root, &id)?;
    if !force
        && let Some(old) = previous
            .iter()
            .max_by_key(|item| Version::parse(item.version()).ok())
    {
        if old.version() == version {
            return Ok(old.clone());
        }
        if Version::parse(old.version()).ok() > Version::parse(&version).ok() {
            return Err(invalid(format!(
                "{id} v{} is newer. Use --force to install v{version}.",
                old.version()
            )));
        }
    }
    let destination = root.join(format!("{id}-{version}"));
    if fs::symlink_metadata(&destination).is_ok()
        && !previous.iter().any(|l| l.folder == destination)
    {
        return Err(invalid("The extension directory is already in use."));
    }
    swap(root, &previous, || {
        fs::rename(stage.path(), &destination)?;
        if let Some(package) = Local::from_folder(destination.clone()) {
            return Ok(package);
        }
        fs::rename(&destination, stage.path())?;
        Err(invalid("Cannot read the installed extension manifest."))
    })
}

fn lock(root: &Path) -> io::Result<File> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".rustcode-install.lock"))?;
    lock.try_lock()
        .map_err(|_| io::Error::other("Another extension operation is in progress."))?;
    Ok(lock)
}

/// Never recursively remove a development directory or a folder whose name
/// merely shares a prefix with the requested extension.
fn managed(item: &Local) -> bool {
    let Some(name) = item
        .folder
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
    else {
        return false;
    };
    if name == item.id {
        return true;
    }
    let prefix = format!("{}-{}", item.id, item.version().to_ascii_lowercase());
    if name == prefix {
        return true;
    }
    name.strip_prefix(&prefix)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "universal"
                    | "web"
                    | "linux-x64"
                    | "linux-armhf"
                    | "linux-arm64"
                    | "alpine-x64"
                    | "alpine-arm64"
                    | "win32-x64"
                    | "win32-arm64"
                    | "win32-ia32"
                    | "darwin-x64"
                    | "darwin-arm64"
            )
        })
}

fn existing(root: &Path, id: &str) -> io::Result<Vec<Local>> {
    let items: Vec<_> = all(root)
        .into_iter()
        .filter(|item| item.id.eq_ignore_ascii_case(id))
        .collect();
    if let Some(item) = items.iter().find(|item| !managed(item)) {
        return Err(invalid(format!(
            "The unpacked extension in {} is managed outside RustCode.",
            item.folder.display()
        )));
    }
    Ok(items)
}

fn swap<T>(root: &Path, old: &[Local], apply: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let trash = tempfile::Builder::new()
        .prefix(".previous-")
        .tempdir_in(root)?;
    let mut moved = Vec::new();
    let result = (|| {
        for (index, item) in old.iter().enumerate() {
            let backup = trash.path().join(index.to_string());
            fs::rename(&item.folder, &backup)?;
            moved.push((backup, &item.folder));
        }
        apply()
    })();
    if let Err(err) = result {
        for (backup, original) in moved.into_iter().rev() {
            if let Err(failure) = fs::rename(backup, original) {
                let retained = trash.keep();
                return Err(io::Error::other(format!(
                    "{err}. Recovery failed ({failure}). Backup retained in {}.",
                    retained.display()
                )));
            }
        }
        return Err(err);
    }
    result
}

pub fn uninstall(root: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Expected an extension ID such as publisher.name.".into());
    }
    if !root.is_dir() {
        return Err(format!("Extension '{id}' is not installed."));
    }
    let _lock = lock(root).map_err(|e| e.to_string())?;
    let items = existing(root, id).map_err(|e| e.to_string())?;
    if items.is_empty() {
        return Err(format!("Extension '{id}' is not installed."));
    }
    swap(root, &items, || Ok(())).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};
    fn package(version: &str, entry: Option<&str>) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("[Content_Types].xml", options).unwrap();
        writer.write_all(b"<Types/>").unwrap();
        writer
            .start_file("extension/package.json", options)
            .unwrap();
        writer.write_all(serde_json::json!({
            "publisher":"Example","name":"Tiny","version":version,"displayName":"%name%","main":"./src/main",
            "contributes":{"commands":[{"command":"tiny.run","title":"%label%"}]}
        }).to_string().as_bytes()).unwrap();
        writer
            .start_file("extension/package.nls.json", options)
            .unwrap();
        writer
            .write_all(br#"{"name":"Tiny Example","label":{"message":"Test Command"}}"#)
            .unwrap();
        writer.start_file("extension/src/main.js", options).unwrap();
        writer.write_all(version.as_bytes()).unwrap();
        if let Some(path) = entry {
            writer.start_file(path, options).unwrap();
            writer.write_all(b"test").unwrap();
        }
        writer.finish().unwrap().into_inner()
    }
    #[test]
    fn upgrades_downgrades_and_removes_only_matching_managed_packages() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("extensions");
        let add =
            |version: &str, force| install(&root, Cursor::new(package(version, None)), None, force);
        let first = add("1.2.3", false).unwrap();
        assert_eq!(first.id, "example.tiny");
        assert_eq!(first.title(), "Tiny Example");
        assert_eq!(
            first.manifest["contributes"]["commands"][0]["title"],
            "Test Command"
        );
        let later = add("1.10.0", false).unwrap();
        assert!(!first.folder.exists());
        assert!(later.folder.is_dir());
        assert!(add("1.2.3", false).is_err());
        assert_eq!(scan(&root)[0].version(), "1.10.0");
        let again = add("1.2.3", true).unwrap();
        assert!(!later.folder.exists());
        let neighbor = root.join("example.tiny-extra");
        fs::create_dir(&neighbor).unwrap();
        fs::write(neighbor.join("keep.txt"), "user file").unwrap();
        uninstall(&root, "EXAMPLE.tiny").unwrap();
        assert!(!again.folder.exists());
        assert!(neighbor.join("keep.txt").is_file());
        assert!(uninstall(&root, "example.tiny").is_err());
    }
    #[test]
    fn bad_package_keeps_the_previous_install_and_disposes_staging_contents() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("extensions");
        let first = install(&root, Cursor::new(package("1.0.0", None)), None, false).unwrap();
        for entry in [
            "extension/../bad",
            "extension/C:/path",
            "extension/tmp\\bad",
            "extension/.rustcode-source.json",
            "extension/PACKAGE.JSON",
        ] {
            let bad = package("2.0.0", Some(entry));
            assert!(
                install(&root, Cursor::new(bad), None, true).is_err(),
                "{entry}"
            );
        }
        assert!(
            download(
                &root,
                &package("2.0.0", None),
                &Expected {
                    id: "other.name".into(),
                    version: "2.0.0".into()
                },
                true
            )
            .is_err()
        );
        assert!(install(&root, Cursor::new(package("not-semver", None)), None, true).is_err());
        assert_eq!(
            fs::read_to_string(first.root.join("src/main.js")).unwrap(),
            "1.0.0"
        );
        assert_eq!(scan(&root).len(), 1);
        assert!(
            fs::read_dir(&root)
                .unwrap()
                .flatten()
                .all(|f| !f.file_name().to_string_lossy().starts_with(".install-"))
        );
    }
    #[test]
    fn interrupted_switch_rolls_back_and_never_deletes_external_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let installed = install(root, Cursor::new(package("1.0.0", None)), None, false).unwrap();
        let failed: io::Result<()> =
            swap(root, &scan(root), || Err(io::Error::other("interrupted")));
        assert!(failed.is_err());
        assert!(installed.root.join("package.json").is_file());
        let development = root.join("development");
        fs::rename(installed.root, &development).unwrap();
        assert!(uninstall(root, &installed.id).is_err());
        assert!(development.join("package.json").exists());
    }
    #[test]
    fn busy_profile_is_not_modified() {
        let tmp = tempfile::tempdir().unwrap();
        let _busy = lock(tmp.path()).unwrap();
        assert!(install(tmp.path(), Cursor::new(package("1.0.0", None)), None, false).is_err());
        assert!(scan(tmp.path()).is_empty());
    }
}
