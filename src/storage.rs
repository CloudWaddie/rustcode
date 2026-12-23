//! Keep hot-exit contents and local credentials private, including on first launch.
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// Write in the destination directory and replace only after a complete write.
/// Keep symlinks intact for dotfile-managed settings.
pub(crate) fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let resolved;
    let path = if path.is_symlink() {
        resolved = path.canonicalize()?;
        resolved.as_path()
    } else {
        path
    };
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".rust-code-")
        .tempfile_in(parent)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_subdirectories_and_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config/settings.json");
        write_private(&file, b"{\"old\":1}").unwrap();
        write_private(&file, b"{}").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"{}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    #[cfg(unix)]
    fn settings_symlink_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("link.json");
        let target = dir.path().join("target.json");
        fs::write(&target, "{}").unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        write_private(&file, b"[]").unwrap();
        assert!(file.is_symlink());
        assert_eq!(fs::read(target).unwrap(), b"[]");
    }
}
