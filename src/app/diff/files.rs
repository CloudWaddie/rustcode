use super::*;

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub(in crate::app) fn git_text(root: &Path, path: &Path, revision: &str) -> Result<String, String> {
    let mut object = std::ffi::OsString::from(format!("{revision}:"));
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "File is outside the repository.")?;
    #[cfg(windows)]
    object.push(relative.to_string_lossy().replace('\\', "/"));
    #[cfg(not(windows))]
    object.push(relative);
    let result = crate::quiet_command("git")
        .args(["cat-file", "blob"])
        .arg(object)
        .current_dir(root)
        .output()
        .map_err(|err| err.to_string())?;
    // Only treat a missing path as an empty side. An unavailable Git
    // object or a corrupt index must never offer a revert to empty text.
    if !result.status.success() {
        let mut check = crate::quiet_command("git");
        check.arg("--literal-pathspecs").current_dir(root);
        if revision.is_empty() {
            check.args(["ls-files", "-z", "--cached"]);
        } else {
            if revision == "HEAD"
                && crate::quiet_command("git")
                    .args(["rev-parse", "--verify", "HEAD"])
                    .current_dir(root)
                    .output()
                    .is_ok_and(|o| !o.status.success())
            {
                return Ok(String::new());
            }
            check.args(["ls-tree", "-z", revision]);
        }
        let absent = check
            .arg("--")
            .arg(relative)
            .output()
            .is_ok_and(|o| o.status.success() && o.stdout.is_empty());
        if absent {
            return Ok(String::new());
        }
        return Err(String::from_utf8_lossy(&result.stderr).trim().to_string());
    }
    decode_file_text(&result.stdout)
        .filter(|(s, _)| !s.contains('\0'))
        .map(|(s, _)| s.replace("\r\n", "\n"))
        .ok_or_else(|| format!("Cannot compare {} as text.", path.display()))
}

impl VSCodeClone {
    fn comparison_buffer(&self, path: &Path) -> Result<EditorTab, String> {
        let mut tab = EditorTab::file(path.to_owned());
        if let Some(open) = self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .find(|t| t.path.as_deref() == Some(path) && t.editable())
        {
            open.update_copy(&mut tab);
        } else {
            if !path.is_file() {
                return Err(format!("Cannot read {}.", path.display()));
            }
            self.apply_file_association(&mut tab);
        }
        if !tab.editable() {
            return Err(format!("Cannot compare {} as text.", path.display()));
        }
        Ok(tab)
    }

    pub(in crate::app) fn compare_files(
        &mut self,
        left: &Path,
        right: &Path,
        title: Option<String>,
    ) -> Result<(), String> {
        let original = self.comparison_buffer(left)?.content;
        let current = self.comparison_buffer(right)?;
        let title = title.unwrap_or_else(|| format!("{} ↔ {}", name(left), name(right)));
        self.show_diff(
            current,
            State::new(Source::File(left.to_owned()), original),
            title,
        );
        Ok(())
    }

    fn show_diff(&mut self, mut tab: EditorTab, mut state: State, title: String) {
        let preview = state.path().is_none()
            && !tab.dirty()
            && self.custom_setting("workbench.editor.enablePreview", true);
        if !state.snapshot() {
            state.update(
                &tab.content,
                self.custom_setting("diffEditor.ignoreTrimWhitespace", true),
            );
        }
        if let Some((index, other)) = self.tabs.iter_mut().enumerate().find(|(_, other)| {
            other.path == tab.path
                && other
                    .diff_original
                    .as_ref()
                    .is_some_and(|d| d.same_source(&state))
        }) {
            if other.read_only || !other.dirty() {
                tab.update_copy(other);
                other.read_only = tab.read_only;
            }
            other.diff_original = Some(state);
            other.title = title;
            self.select_tab(index);
        } else {
            tab.title = title;
            tab.diff_original = Some(state);
            tab.preview = preview;
            if let Some(index) = self
                .tabs
                .iter()
                .position(|t| t.replaceable() && (preview || t.welcome))
            {
                self.tabs[index] = tab;
                self.select_tab(index);
            } else {
                self.tabs.push(tab);
                self.select_tab(self.tabs.len() - 1);
            }
        }
        self.editor_cursor_restore = true;
        self.editor_scroll_target = None;
        self.editor_selection_start = 0;
        self.editor_selection_end = 0;
        self.editor_selection_len = 0;
    }

    pub(in crate::app) fn open_working_tree_diff(&mut self, path: PathBuf) {
        self.open_git_diff(path, false)
    }
    pub(in crate::app) fn open_git_diff(&mut self, path: PathBuf, staged: bool) {
        let source = if staged {
            Source::Staged
        } else {
            Source::Index
        };
        if let Err(msg) = self.compare_git(&path, source) {
            self.notify(msg);
        }
    }

    pub(in crate::app) fn open_timeline_diff(&mut self, hash: &str) {
        if !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return;
        }
        let Some(path) = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.path.clone())
        else {
            return;
        };
        if let Err(msg) = self.compare_git(&path, Source::Revision(hash.into())) {
            self.notify(msg);
        }
    }

    fn compare_git(&mut self, path: &Path, source: Source) -> Result<(), String> {
        if !self.workspace_trusted {
            return Err("Trust this workspace before viewing Git revisions.".into());
        }
        let repo = self.scm.for_file(path).cloned();
        let root = repo
            .as_ref()
            .map(|repo| repo.root.as_path())
            .or_else(|| self.scope.root(path))
            .ok_or("Open a repository folder first.")?
            .to_owned();
        let entry = repo.as_ref().and_then(|r| {
            r.entries
                .iter()
                .find(|e| e.path == path && e.index() == (source == Source::Staged))
        });
        if let Some(entry) = entry
            && matches!(source, Source::Index | Source::Staged)
        {
            let revision = if entry.index() { "HEAD" } else { "" };
            if entry.code == 'D' {
                let text = git_text(&root, path, revision)?;
                self.snapshot(path, text, revision, "Deleted");
                return Ok(());
            }
            if entry.index() && entry.code == 'A' {
                let text = git_text(&root, path, "")?;
                self.snapshot(path, text, "", "Index");
                return Ok(());
            }
        }
        let (revision, label) = match &source {
            Source::Staged => ("HEAD", "Index".into()),
            Source::Revision(hash) => (hash.as_str(), format!("{hash} ↔ Working Tree")),
            _ => ("", "Working Tree".into()),
        };
        let before = if source == Source::Staged {
            entry.and_then(|e| e.from.as_deref()).unwrap_or(path)
        } else {
            path
        };
        let original = git_text(&root, before, revision)?;
        let current = if source != Source::Staged && path.is_file() {
            self.comparison_buffer(path)?
        } else {
            let mut tab = EditorTab::untitled(0);
            tab.path = Some(path.into());
            if source == Source::Staged {
                tab.content = git_text(&root, path, "")?;
                tab.saved.clone_from(&tab.content);
            }
            tab.read_only = true;
            tab
        };
        self.show_diff(
            current,
            State::new(source, original),
            format!("{} ({label})", name(path)),
        );
        Ok(())
    }

    fn snapshot(&mut self, path: &Path, text: String, revision: &str, label: &str) {
        let tab = self.immutable_file(path, text);
        self.show_diff(
            tab,
            State::new(
                Source::Snapshot(format!("{revision}:{label}")),
                String::new(),
            ),
            format!("{} ({label})", name(path)),
        );
    }
    fn immutable_file(&self, path: &Path, text: String) -> EditorTab {
        let mut tab = EditorTab::untitled(0);
        tab.path = Some(path.to_owned());
        tab.content = text;
        tab.saved.clone_from(&tab.content);
        tab.read_only = true;
        self.apply_file_association(&mut tab);
        tab
    }
    pub(in crate::app) fn open_git_snapshot(&mut self, root: &Path, path: &Path, revision: &str) {
        if self.workspace_trusted && self.scope.root(root).is_some() {
            match git_text(root, path, revision) {
                Ok(text) => self.snapshot(path, text, revision, revision),
                Err(err) => self.notify(err),
            }
        }
    }
    pub(in crate::app) fn open_commit_file(
        &mut self,
        root: &Path,
        node: &scm::Node,
        e: &scm::Entry,
    ) {
        if !self.workspace_trusted || self.scope.root(root).is_none() {
            return;
        }
        let before = e.from.as_deref().unwrap_or(&e.path);
        let old = if let Some(parent) = node.parents.first() {
            git_text(root, before, parent)
        } else {
            Ok(String::new())
        };
        let new = git_text(root, &e.path, &node.hash);
        let hash = node.hash.get(..8).unwrap_or(&node.hash);
        match (old, new) {
            (Err(error), _) | (_, Err(error)) => self.notify(error),
            (Ok(_), Ok(new)) if e.code == 'A' => self.snapshot(&e.path, new, &node.hash, hash),
            (Ok(old), Ok(_)) if e.code == 'D' => {
                self.snapshot(before, old, &node.hash, &format!("{hash}, Deleted"))
            }
            (Ok(old), Ok(new)) => {
                let tab = self.immutable_file(&e.path, new);
                let state = State::new(Source::Commit(node.hash.clone()), old);
                self.show_diff(tab, state, format!("{} ({hash})", name(&e.path)));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn head_index_and_worktree_are_distinct_with_unicode_paths() {
        if crate::quiet_command("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("space [π].txt");
        let git = |args: &[&str]| {
            let status = crate::quiet_command("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(
                status.status.success(),
                "{}",
                String::from_utf8_lossy(&status.stderr)
            );
        };
        git(&["init", "-q"]);
        fs::write(&path, "before\r\n").unwrap();
        git(&["add", "-A"]);
        git(&[
            "-c",
            "user.email=example@example.invalid",
            "-c",
            "user.name=Example",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=disabled",
            "commit",
            "-qm",
            "first",
        ]);
        fs::write(&path, "index\r\n").unwrap();
        git(&["add", "-A"]);
        fs::write(&path, "working\r\n").unwrap();
        assert_eq!(git_text(root, &path, "HEAD").unwrap(), "before\n");
        assert_eq!(git_text(root, &path, "").unwrap(), "index\n");
        assert_eq!(EditorTab::file(path.clone()).content, "working\n");
        assert!(git_text(root, &path, "0000000000").is_err());
        assert_eq!(git_text(root, &root.join("untracked.txt"), "").unwrap(), "");
        assert_eq!(fs::read_to_string(&path).unwrap(), "working\r\n");
    }

    #[test]
    fn comparison_shares_modified_contents_and_history_with_a_plain_editor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("right.txt");
        fs::write(&path, "right").unwrap();
        let mut tab = EditorTab::file(path.clone());
        tab.title = "left.txt ↔ right.txt".into();
        tab.diff_original = Some(State::new(
            Source::File(dir.path().join("left.txt")),
            "left".into(),
        ));
        let mut plain = EditorTab::file(path);
        assert!(tab.editable() && tab.same_document(&plain) && !tab.same_view_kind(&plain));
        tab.record_edit(None, false);
        tab.content.push('!');
        tab.finish_edit();
        tab.update_copy(&mut plain);
        assert_eq!(plain.content, "right!");
        assert!(plain.diff_original.is_none());
        assert!(plain.undo_edit(false));
        assert_eq!(plain.content, "right");
        tab.read_only = true;
        assert!(!tab.same_document(&plain));
        assert!(!tab.editable());
    }
}
