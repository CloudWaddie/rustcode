//! Resolve a mixed edit against a virtual file tree first. No workbench
//! events are emitted until every path, document version and range is valid
//! and the filesystem phase has succeeded.
use super::*;
use std::io::{self, Write};
use std::path::Component;
use std::sync::Arc;
use std::time::SystemTime;

const EXISTS: &str = "A file or folder with that name already exists.";
const FAILED: &str = "The file operation failed. Check permissions and available disk space.";
const MISSING: &str = "A file selected by the provider is unavailable.";
const RESERVED: &str = ".rust-code-recovery-";

#[derive(Default)]
pub(super) struct Options {
    pub overwrite: bool,
    pub ignore: bool,
}

pub(super) enum Operation {
    Create {
        path: PathBuf,
        bytes: Arc<[u8]>,
        flags: Options,
    },
    Rename {
        from: PathBuf,
        to: PathBuf,
        flags: Options,
    },
    Delete {
        path: PathBuf,
        recursive: bool,
        ignore: bool,
    },
}

/// Paths are expressed as they will exist at this step in the edit.
pub(super) enum Action {
    Directory(PathBuf),
    Create(PathBuf, Arc<[u8]>),
    Rename(PathBuf, PathBuf),
    Remove(PathBuf),
}

pub(super) enum Origin {
    Disk(PathBuf, bool),
    Created(Arc<[u8]>),
    Directory,
    Missing,
}
impl Origin {
    fn exists(&self) -> bool {
        !matches!(self, Self::Missing)
    }
    fn directory(&self) -> bool {
        matches!(self, Self::Directory | Self::Disk(_, true))
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Observed {
    disk: BTreeMap<PathBuf, Option<(bool, u64, Option<SystemTime>)>>,
    pub documents: BTreeMap<PathBuf, (u64, u64, bool)>,
}

#[derive(Default)]
pub(super) struct Tree {
    pub actions: Vec<Action>,
    pub observed: Observed,
}

/// Return the path after a rename, accounting for exact file matches as
/// well as child paths when renaming a whole folder.
pub(super) fn moved(path: &Path, from: &Path, to: &Path) -> PathBuf {
    match path.strip_prefix(from) {
        Ok(rest) if rest.as_os_str().is_empty() => to.into(),
        Ok(rest) => to.join(rest),
        Err(_) => path.into(),
    }
}

fn allowed<'a>(scope: &'a workspace::Scope, path: &Path) -> Checked<&'a Path> {
    let root = scope.root(path).ok_or(OUTSIDE)?;
    if !scope.mutable_entry(path) || root.canonicalize().as_deref().ok() != Some(root) {
        return Err(OUTSIDE);
    }
    for part in path.strip_prefix(root).map_err(|_| OUTSIDE)?.components() {
        let Component::Normal(value) = part else {
            return Err(OUTSIDE);
        };
        let name = value.to_string_lossy();
        if name.eq_ignore_ascii_case(".git")
            || name.starts_with(RESERVED)
            || name.chars().any(|c| c.is_control())
            || (cfg!(windows) && (name.contains(':') || name.ends_with([' ', '.'])))
        {
            return Err(OUTSIDE);
        }
    }
    Ok(root)
}

/// Check *every* directory, including the original ancestors of a directory
/// that the provider has moved virtually. Never follow a symlink or junction
/// in a provider-supplied resource operation.
fn inspect(scope: &workspace::Scope, path: &Path) -> Checked<Option<fs::Metadata>> {
    let root = allowed(scope, path)?;
    let mut current = root.to_owned();
    let mut found = None;
    for part in path.strip_prefix(root).map_err(|_| OUTSIDE)?.components() {
        current.push(part);
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(MISSING),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(OUTSIDE);
            }
        }
        if !meta.is_file() && !meta.is_dir() {
            return Err(OUTSIDE);
        }
        if current != path && !meta.is_dir() {
            return Err(EXISTS);
        }
        found = Some(meta);
    }
    Ok(found)
}

impl Tree {
    pub fn origin(&mut self, scope: &workspace::Scope, path: &Path) -> Checked<Origin> {
        allowed(scope, path)?;
        let mut at = path.to_owned();
        for action in self.actions.iter().rev() {
            match action {
                Action::Directory(p) if p == &at => return Ok(Origin::Directory),
                Action::Directory(p) if at.starts_with(p) => return Ok(Origin::Missing),
                Action::Create(p, bytes) if p == &at => return Ok(Origin::Created(bytes.clone())),
                Action::Create(p, _) if at.starts_with(p) => return Err(EXISTS),
                Action::Remove(p) if at.starts_with(p) => return Ok(Origin::Missing),
                Action::Rename(from, to) if at.starts_with(to) => {
                    at = moved(&at, to, from);
                }
                Action::Rename(from, _) if at.starts_with(from) => return Ok(Origin::Missing),
                _ => {}
            }
        }
        let meta = inspect(scope, &at)?;
        self.observed.disk.insert(
            at.clone(),
            meta.as_ref()
                .map(|m| (m.is_dir(), m.len(), m.modified().ok())),
        );
        Ok(match meta {
            Some(meta) => Origin::Disk(at, meta.is_dir()),
            None => Origin::Missing,
        })
    }

    fn parents(&mut self, scope: &workspace::Scope, path: &Path) -> Checked<()> {
        let root = allowed(scope, path)?;
        let mut at = root.to_owned();
        for part in path
            .parent()
            .ok_or(OUTSIDE)?
            .strip_prefix(root)
            .map_err(|_| OUTSIDE)?
            .components()
        {
            at.push(part);
            // Unmovable parents of another workspace root already exist and
            // were checked by inspect when resolving the child path.
            if !scope.mutable_entry(&at) {
                continue;
            }
            match self.origin(scope, &at)? {
                Origin::Missing => self.actions.push(Action::Directory(at.clone())),
                origin if !origin.directory() => return Err(EXISTS),
                _ => {}
            }
        }
        Ok(())
    }

    fn destination(
        &mut self,
        scope: &workspace::Scope,
        path: &Path,
        dir: bool,
        flags: &Options,
    ) -> Checked<bool> {
        let target = self.origin(scope, path)?;
        if target.exists() {
            if !flags.overwrite {
                return if flags.ignore { Ok(false) } else { Err(EXISTS) };
            }
            if target.directory() != dir {
                return Err(EXISTS);
            }
            self.actions.push(Action::Remove(path.into()));
        } else {
            self.parents(scope, path)?;
        }
        Ok(true)
    }

    pub fn plan(&mut self, scope: &workspace::Scope, op: &Operation) -> Checked<()> {
        match op {
            Operation::Create { path, bytes, flags } => {
                if self.destination(scope, path, false, flags)? {
                    self.actions
                        .push(Action::Create(path.clone(), bytes.clone()));
                }
            }
            Operation::Rename { from, to, flags } => {
                let source = self.origin(scope, from)?;
                if !source.exists() {
                    return Err(MISSING);
                }
                if from == to {
                    return Ok(());
                }
                if from.starts_with(to) || to.starts_with(from) {
                    return Err(INVALID);
                }
                if self.destination(scope, to, source.directory(), flags)? {
                    self.actions.push(Action::Rename(from.clone(), to.clone()));
                }
            }
            Operation::Delete {
                path,
                recursive,
                ignore,
            } => {
                let target = self.origin(scope, path)?;
                if !target.exists() {
                    return if *ignore { Ok(()) } else { Err(MISSING) };
                }
                if !*recursive && target.directory() {
                    let mut children = HashSet::new();
                    if let Origin::Disk(original, true) = target {
                        for file in fs::read_dir(original).map_err(|_| FAILED)? {
                            children.insert(path.join(file.map_err(|_| FAILED)?.file_name()));
                        }
                    }
                    // Include new or moved-in children even for a folder which
                    // started empty. Also account for earlier removed children.
                    for (i, action) in self.actions.iter().enumerate() {
                        let p = match action {
                            Action::Create(p, _) | Action::Directory(p) | Action::Rename(_, p) => p,
                            Action::Remove(_) => continue,
                        };
                        let mut now = p.clone();
                        for later in &self.actions[i + 1..] {
                            if let Action::Rename(from, to) = later {
                                now = moved(&now, from, to);
                            }
                        }
                        if now.parent() == Some(path) {
                            children.insert(now);
                        }
                    }
                    for child in children {
                        if self.origin(scope, &child)?.exists() {
                            return Err("The folder is not empty.");
                        }
                    }
                }
                self.actions.push(Action::Remove(path.clone()));
            }
        }
        Ok(())
    }
}
// Prefer the kernel's no-replace operation over a check-then-move race.
fn move_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        if to.try_exists()? || to.is_symlink() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        fs::rename(from, to)
    }
}

enum Undo {
    Move(PathBuf, PathBuf),
    Directory(PathBuf),
    Created(PathBuf, Arc<[u8]>),
}

#[derive(Default)]
struct Journal {
    undo: Vec<Undo>,
    recovery: Vec<(PathBuf, PathBuf)>,
}

impl Journal {
    fn apply(&mut self, scope: &workspace::Scope, action: &Action) -> Checked<()> {
        match action {
            Action::Directory(path) => {
                if inspect(scope, path)?.is_some() {
                    return Err(CHANGED);
                }
                fs::create_dir(path).map_err(|_| FAILED)?;
                self.undo.push(Undo::Directory(path.clone()));
            }
            Action::Create(path, bytes) => {
                if inspect(scope, path)?.is_some() {
                    return Err(CHANGED);
                }
                let mut file = fs::File::create_new(path).map_err(|_| FAILED)?;
                self.undo.push(Undo::Created(path.clone(), bytes.clone()));
                file.write_all(bytes)
                    .and_then(|_| file.flush())
                    .map_err(|_| FAILED)?;
            }
            Action::Rename(from, to) => {
                if inspect(scope, from)?.is_none() || inspect(scope, to)?.is_some() {
                    return Err(CHANGED);
                }
                move_exclusive(from, to).map_err(|_| FAILED)?;
                self.undo.push(Undo::Move(to.clone(), from.clone()));
            }
            Action::Remove(path) => {
                if inspect(scope, path)?.is_none() {
                    return Err(CHANGED);
                }
                // Keep a recoverable original on the same volume until every
                // remaining operation has succeeded, including other roots.
                let root = scope.root(path).ok_or(OUTSIDE)?;
                let dir = tempfile::Builder::new()
                    .prefix(RESERVED)
                    .tempdir_in(root)
                    .map_err(|_| FAILED)?;
                let backup = dir.path().join(path.file_name().ok_or(INVALID)?);
                move_exclusive(path, &backup).map_err(|_| FAILED)?;
                self.recovery.push((dir.keep(), backup.clone()));
                self.undo.push(Undo::Move(backup, path.clone()));
            }
        }
        Ok(())
    }
    fn rollback(mut self) -> bool {
        let mut ok = true;
        for undo in self.undo.into_iter().rev() {
            let result = match undo {
                Undo::Move(from, to) => move_exclusive(&from, &to),
                Undo::Directory(path) => fs::remove_dir(path),
                Undo::Created(path, bytes) => {
                    // Never unlink a new file someone edited concurrently.
                    if !path.is_symlink()
                        && fs::read(&path).is_ok_and(|b| b.as_slice() == bytes.as_ref())
                    {
                        fs::remove_file(path)
                    } else {
                        Err(io::Error::other(CHANGED))
                    }
                }
            };
            ok &= result.is_ok();
        }
        for (dir, _) in self.recovery.drain(..) {
            let _ = fs::remove_dir(dir);
        }
        ok
    }
    fn finish(self) -> Vec<PathBuf> {
        let mut retained = vec![];
        for (dir, backup) in self.recovery {
            if file_ops::trash(&backup).is_err() {
                retained.push(backup);
            } else {
                let _ = fs::remove_dir(dir);
            }
        }
        retained
    }
}

impl Tree {
    pub fn commit(&self, scope: &workspace::Scope) -> Checked<Vec<PathBuf>> {
        let mut journal = Journal::default();
        for action in &self.actions {
            if let Err(error) = journal.apply(scope, action) {
                return if journal.rollback() {
                    Err(error)
                } else {
                    Err(
                        "Rollback was incomplete. Check the workspace and its .rust-code-recovery- folders before continuing.",
                    )
                };
            }
        }
        Ok(journal.finish())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, workspace::Scope) {
        let home = tempfile::tempdir().unwrap();
        let mut scope = workspace::Scope::default();
        scope.add(home.path(), None).unwrap();
        (home, scope)
    }
    fn create(path: &Path) -> Operation {
        Operation::Create {
            path: path.into(),
            bytes: Arc::from(b"test".as_slice()),
            flags: Options::default(),
        }
    }
    #[test]
    fn rollback_restores_overwritten_files_on_late_disk_conflicts() {
        let (_home, scope) = fixture();
        let root = scope.main_path();
        let src = root.join("a");
        let dest = root.join("b");
        let created = root.join("nested/new");
        let clash = root.join("late");
        fs::write(&src, "first").unwrap();
        fs::write(&dest, "second").unwrap();
        let mut tree = Tree::default();
        tree.plan(
            &scope,
            &Operation::Rename {
                from: src.clone(),
                to: dest.clone(),
                flags: Options {
                    overwrite: true,
                    ignore: true,
                },
            },
        )
        .unwrap();
        tree.plan(&scope, &create(&created)).unwrap();
        tree.plan(&scope, &create(&clash)).unwrap();
        fs::write(&clash, "external").unwrap();
        assert!(tree.commit(&scope).is_err());
        assert_eq!(fs::read_to_string(src).unwrap(), "first");
        assert_eq!(fs::read_to_string(dest).unwrap(), "second");
        assert_eq!(fs::read_to_string(clash).unwrap(), "external");
        assert!(!created.parent().unwrap().exists());
        assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    }

    #[test]
    fn roots_traversal_and_metadata_are_out_of_bounds() {
        let (_home, mut scope) = fixture();
        let root = scope.main_path();
        let nested = root.join("outer/nested");
        fs::create_dir_all(&nested).unwrap();
        scope.add(&nested, None).unwrap();
        let mut valid = Tree::default();
        valid
            .plan(&scope, &create(&root.join("outer/sibling")))
            .unwrap();
        valid.plan(&scope, &create(&nested.join("new"))).unwrap();
        assert!(valid.commit(&scope).unwrap().is_empty());
        for path in [
            &root,
            &nested,
            &root.join("outer"),
            &root.join("nested/../test"),
            &root.join(".git/index"),
            &root.parent().unwrap().join("some-other-file"),
        ] {
            let mut tree = Tree::default();
            assert!(tree.plan(&scope, &create(path)).is_err());
            assert!(
                tree.plan(
                    &scope,
                    &Operation::Delete {
                        path: path.to_owned(),
                        recursive: true,
                        ignore: true
                    }
                )
                .is_err()
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn replacing_the_workspace_root_invalidates_the_request() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("workspace");
        let other = home.path().join("other");
        fs::create_dir(&root).unwrap();
        let mut scope = workspace::Scope::default();
        scope.add(&root, None).unwrap();
        let mut plan = Tree::default();
        plan.plan(&scope, &create(&scope.main_path().join("file")))
            .unwrap();
        fs::rename(&root, &other).unwrap();
        std::os::unix::fs::symlink(&other, &root).unwrap();
        assert!(plan.commit(&scope).is_err());
        assert!(!other.join("file").exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_rejected_even_after_parent_move() {
        let (_home, scope) = fixture();
        let root = scope.main_path();
        let outside = tempfile::tempdir().unwrap();
        let from = root.join("folder");
        let to = root.join("renamed");
        fs::create_dir(&from).unwrap();
        std::os::unix::fs::symlink(outside.path(), from.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("new"), from.join("dangling")).unwrap();
        let mut tree = Tree::default();
        tree.plan(
            &scope,
            &Operation::Rename {
                from,
                to: to.clone(),
                flags: Options::default(),
            },
        )
        .unwrap();
        assert!(tree.plan(&scope, &create(&to.join("link/new"))).is_err());
        assert!(tree.plan(&scope, &create(&to.join("dangling"))).is_err());
        assert!(!outside.path().join("new").exists());
    }

    #[test]
    fn empty_directory_requirement_and_ignore_flags_see_prior_steps() {
        let (_home, scope) = fixture();
        let dir = scope.main_path().join("nested");
        let file = dir.join("new");
        let mut tree = Tree::default();
        tree.plan(&scope, &create(&file)).unwrap();
        let delete = |path: &Path| Operation::Delete {
            path: path.into(),
            recursive: false,
            ignore: false,
        };
        assert!(tree.plan(&scope, &delete(&dir)).is_err());
        assert!(tree.plan(&scope, &create(&file)).is_err());
        let mut skip = create(&file);
        if let Operation::Create { flags, .. } = &mut skip {
            flags.ignore = true;
        }
        tree.plan(&scope, &skip).unwrap();
        assert_eq!(tree.actions.len(), 2);
        tree.plan(&scope, &delete(&file)).unwrap();
        tree.plan(&scope, &delete(&dir)).unwrap();
        tree.plan(
            &scope,
            &Operation::Delete {
                path: dir.clone(),
                recursive: true,
                ignore: true,
            },
        )
        .unwrap();
        assert!(matches!(tree.origin(&scope, &dir), Ok(Origin::Missing)));
        assert_eq!(tree.actions.len(), 4);
    }
}
