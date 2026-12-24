//! File operations used by the Explorer. No shell interpolation, implicit
//! replacement, or permanent-delete fallback when the trash is unavailable.
use super::*;
use std::io;
use std::path::Component;

fn child_path(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let relative = Path::new(name);
    if name.trim().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(io::Error::other(
            "Enter a name relative to the selected folder.",
        ));
    }
    let path = parent.join(relative);
    for dir in path.ancestors().skip(1).take_while(|p| *p != parent) {
        if dir.is_symlink() {
            return Err(io::Error::other("Choose the destination folder directly."));
        }
    }
    Ok(path)
}

pub(super) fn create_entry(parent: &Path, name: &str, folder: bool) -> io::Result<PathBuf> {
    let folder = folder || name.ends_with('/') || (cfg!(windows) && name.ends_with('\\'));
    let path = child_path(parent, name)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if folder {
        fs::create_dir(&path)?;
    } else {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
    }
    Ok(path)
}

fn available_copy(source: &Path, directory: &Path) -> io::Result<PathBuf> {
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::other("Missing file name."))?;
    let path = directory.join(name);
    if !path.try_exists()? && !path.is_symlink() {
        return Ok(path);
    }
    let (stem, extension) = if source.is_dir() {
        (name.to_string_lossy(), String::new())
    } else {
        (
            source.file_stem().unwrap_or_default().to_string_lossy(),
            source
                .extension()
                .map(|s| format!(".{}", s.to_string_lossy()))
                .unwrap_or_default(),
        )
    };
    for ordinal in 1.. {
        let suffix = if ordinal == 1 {
            String::new()
        } else {
            format!(" {ordinal}")
        };
        let candidate = directory.join(format!("{stem} copy{suffix}{extension}"));
        if !candidate.try_exists()? && !candidate.is_symlink() {
            return Ok(candidate);
        }
    }
    unreachable!()
}

fn copy_entry(source: &Path, destination: &Path) -> io::Result<()> {
    if source.is_symlink() {
        return Err(io::Error::other("Copying symbolic links is unsupported."));
    }
    if source.is_dir() {
        if destination.starts_with(source)
            || destination
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .is_some_and(|p| p.starts_with(source))
        {
            return Err(io::Error::other("A folder cannot be copied into itself."));
        }
        fs::create_dir(destination)?;
        for item in fs::read_dir(source)? {
            let item = item?;
            copy_entry(&item.path(), &destination.join(item.file_name()))?;
        }
    } else if source.is_file() {
        let mut input = fs::File::open(source)?;
        let mut output = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(destination)?;
        io::copy(&mut input, &mut output)?;
        output.set_permissions(input.metadata()?.permissions())?;
    } else {
        return Err(io::Error::other("The source is not a regular file."));
    }
    Ok(())
}

fn rename(source: &Path, destination: &Path) -> io::Result<()> {
    if destination == source {
        return Ok(());
    }
    if destination.starts_with(source) {
        return Err(io::Error::other("A folder cannot be moved into itself."));
    }
    if destination.try_exists()? || destination.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "An item with this name already exists.",
        ));
    }
    fs::rename(source, destination)
}

fn relocate(path: &mut PathBuf, from: &Path, to: &Path) {
    if let Ok(rest) = path.strip_prefix(from) {
        *path = if rest.as_os_str().is_empty() {
            to.to_owned()
        } else {
            to.join(rest)
        };
    }
}

pub(super) fn trash(path: &Path) -> io::Result<()> {
    #[cfg(all(unix, not(target_os = "macos")))]
    let output = crate::quiet_command("gio")
        .args(["trash", "--"])
        .arg(path)
        .output()?;
    #[cfg(target_os = "macos")]
    let output = crate::quiet_command("/usr/bin/trash").arg(path).output()?;
    #[cfg(windows)]
    let output=crate::quiet_command("powershell.exe")
        .env("RUST_CODE_TRASH_PATH",path)
        .args(["-NoProfile","-NonInteractive","-Command",r#"
        $ErrorActionPreference = 'Stop'
        Add-Type -AssemblyName Microsoft.VisualBasic
        $path = $env:RUST_CODE_TRASH_PATH
        if ([System.IO.Directory]::Exists($path)) {
            [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($path, 'OnlyErrorDialogs','SendToRecycleBin')
        } else {
            [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($path, 'OnlyErrorDialogs','SendToRecycleBin')
        }
        "#]).output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

impl VSCodeClone {
    pub(super) fn update_moved_paths(&mut self, from: &Path, to: &Path) {
        self.file_operation("rename", Some(from), to);
        for tab in self.tabs.iter_mut().chain(self.grid.other_tabs_mut()) {
            if let Some(path) = tab.path.as_mut().filter(|p| p.starts_with(from)) {
                relocate(path, from, to);
                if tab.diff_original.is_none() {
                    tab.title = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                }
            }
        }
        for path in self.recent_files.iter_mut().chain(&mut self.closed_files) {
            relocate(path, from, to);
        }
        self.expanded = self
            .expanded
            .drain()
            .map(|mut path| {
                relocate(&mut path, from, to);
                path
            })
            .collect();
        self.breakpoint_conditions = self
            .breakpoint_conditions
            .drain()
            .map(|(mut path, conditions)| {
                relocate(&mut path, from, to);
                (path, conditions)
            })
            .collect();
        for map in [&mut self.breakpoints, &mut self.disabled_breakpoints] {
            *map = map
                .drain()
                .map(|(mut path, lines)| {
                    relocate(&mut path, from, to);
                    (path, lines)
                })
                .collect();
        }
    }

    pub(super) fn rename_entry(&mut self, path: &Path, name: &str) -> io::Result<PathBuf> {
        if !self.scope.mutable_entry(path) {
            return Err(io::Error::other(
                "Choose an item inside a workspace folder.",
            ));
        }
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing parent folder."))?;
        let target = child_path(parent, name)?;
        rename(path, &target)?;
        self.update_moved_paths(path, &target);
        Ok(target)
    }

    pub(super) fn paste_explorer_clipboard(&mut self, target: PathBuf) {
        let Some((source, cut)) = self.explorer_clipboard.clone() else {
            return;
        };
        let directory = if target.is_dir() {
            target
        } else {
            target.parent().unwrap_or(&self.workspace).to_owned()
        };
        if !self.scope.mutable_entry(&source) || self.scope.root(&directory).is_none() {
            return;
        }
        if cut && source.parent() == Some(directory.as_path()) {
            return;
        }
        let result = available_copy(&source, &directory).and_then(|destination| {
            if cut {
                rename(&source, &destination)?;
            } else {
                copy_entry(&source, &destination)?;
            }
            Ok(destination)
        });
        match result {
            Ok(destination) => {
                if cut {
                    self.update_moved_paths(&source, &destination);
                    self.explorer_clipboard = None;
                } else {
                    self.file_operation("create", None, &destination);
                }
                self.refresh_files();
                self.reveal_in_explorer(&destination);
            }
            Err(e) => self.notify(format!("Paste failed. {e}")),
        }
    }

    pub(super) fn draw_delete_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let Some(path) = self.explorer.delete.clone() else {
            return;
        };
        let p = ui.painter().clone();
        let width = (root.width() - 30.).clamp(275., 456.);
        let rect = Rect::from_center_size(root.center(), Vec2::new(width, 146.));
        p.rect_filled(root, 0, Color32::from_black_alpha(110));
        ui.interact(
            root,
            ui.scope_id().with("delete-backdrop"),
            Sense::click_and_drag(),
        );
        controls::popup(&p, rect);
        let title = if path.is_dir() {
            "Move this folder and its contents to Trash?"
        } else {
            "Move this file to Trash?"
        };
        let label =
            |y| Rect::from_min_size(rect.min + Vec2::new(20., y), Vec2::new(width - 40., 25.));
        controls::label(&p, label(17.), title, bold(14.), FG_BRIGHT());
        let name = path
            .strip_prefix(&self.workspace)
            .unwrap_or(&path)
            .to_string_lossy();
        controls::label(&p, label(52.), &name, font(13.), FG());
        let cancel = Rect::from_min_size(
            rect.right_bottom() - Vec2::new(238., 46.),
            Vec2::new(80., 28.),
        );
        let remove = Rect::from_min_size(
            rect.right_bottom() - Vec2::new(148., 46.),
            Vec2::new(130., 28.),
        );
        if Self::text_button(ui, cancel, "Cancel", "delete-cancel", false)
            || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.explorer.delete = None;
        } else if Self::text_button(ui, remove, "Move to Trash", "delete-confirm", true)
            || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
        {
            self.explorer.delete = None;
            if let Err(e) = self.move_entry_to_trash(&path) {
                self.notify(e);
            }
        }
    }

    pub(super) fn move_entry_to_trash(&mut self, path: &Path) -> Result<(), String> {
        if !self.scope.mutable_entry(path) {
            return Err("Choose an item inside the workspace.".into());
        }
        if self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(|t| t.dirty() && t.path.as_ref().is_some_and(|p| p.starts_with(path)))
        {
            return Err("Save or close unsaved changes before deleting this item.".into());
        }
        trash(path).map_err(|e| format!("Could not move to Trash. {e}"))?;
        self.forget_deleted_paths(path);
        self.refresh_files();
        Ok(())
    }

    pub(super) fn forget_deleted_paths(&mut self, path: &Path) {
        self.file_operation("delete", None, path);
        let original = self.grid.loaded;
        for group in 0..self.grid.len() {
            self.mount(group);
            for index in (0..self.tabs.len()).rev() {
                if self.tabs[index]
                    .path
                    .as_ref()
                    .is_some_and(|p| p.starts_with(path))
                {
                    self.remove_tab(index);
                }
            }
        }
        self.mount(original);
        self.expanded.retain(|p| !p.starts_with(path));
        self.explorer.selected = None;
        self.closed_files.retain(|p| !p.starts_with(path));
        self.recent_files.retain(|p| !p.starts_with(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_files_and_rename_never_replace_existing_content() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let original = create_entry(base, "nested/sample.rs", false).unwrap();
        fs::write(&original, "keep this").unwrap();
        let second = create_entry(base, "nested/sample2.rs", false).unwrap();
        assert!(create_entry(base, "nested/sample.rs", false).is_err());
        assert!(rename(&second, &original).is_err());
        assert!(create_entry(base, "../outside", false).is_err());
        assert!(create_entry(base, "", false).is_err());
        assert!(second.is_file());
        assert_eq!(fs::read_to_string(original).unwrap(), "keep this");
    }

    #[test]
    fn duplicate_names_increment_and_recursive_paste_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = create_entry(tmp.path(), "my.folder", true).unwrap();
        let file = create_entry(&folder, "file.txt", false).unwrap();
        assert!(copy_entry(&folder, &folder.join("copy")).is_err());
        for expected in ["file copy.txt", "file copy 2.txt", "file copy 3.txt"] {
            let destination = available_copy(&file, &folder).unwrap();
            assert_eq!(destination, folder.join(expected));
            copy_entry(&file, &destination).unwrap();
        }
    }

    #[test]
    fn renaming_a_directory_remaps_descendants_only() {
        let mut path = PathBuf::from("root/old/src/lib.rs");
        relocate(&mut path, Path::new("root/old"), Path::new("root/app"));
        assert_eq!(path, PathBuf::from("root/app/src/lib.rs"));
        relocate(&mut path, Path::new("root/ap"), Path::new("root/bad"));
        assert_eq!(path, PathBuf::from("root/app/src/lib.rs"));
    }
}
