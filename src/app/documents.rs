//! Keep the on-disk baseline independent of line ending, encoding and view
//! changes. A cancelled Save As or failed save must never close a dirty editor.
use super::*;
use std::hash::{Hash, Hasher};
use std::io::{self, Write};

pub(super) fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, Default)]
struct SaveRules {
    trim_trailing: bool,
    trim_final: bool,
    insert_final: bool,
}

impl SaveRules {
    fn prepare(self, source: &str) -> String {
        let mut text = if self.trim_trailing {
            source
                .split('\n')
                .map(|s| s.trim_end_matches([' ', '\t']))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            source.to_owned()
        };
        if self.trim_final {
            let end = text.trim_end_matches('\n').len();
            if end < text.len() {
                text.truncate(if end == 0 { 0 } else { end + 1 });
            }
        }
        if self.insert_final && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }
}

impl EditorTab {
    pub(super) fn editable(&self) -> bool {
        !self.welcome
            && !self.settings_ui
            && !self.keybindings_ui
            && !self.read_only
            && (self.image.is_none() || self.vector())
            && self.webview_html.is_none()
    }

    /// Saving/recovery still belongs to the document when a non-text view
    /// is active. Only a text editor should accept typing and edit commands.
    pub(super) fn text_editable(&self) -> bool {
        self.editable()
            && self.markdown_mode == tabs::MarkdownMode::Source
            && self.image.is_none()
            && !self.trust_ui
            && !self.notebook_editor()
    }

    pub(super) fn same_document(&self, other: &Self) -> bool {
        if (self.diff_original.is_some() && self.read_only)
            || (other.diff_original.is_some() && other.read_only)
            || self.webview_html.is_some()
            || other.webview_html.is_some()
        {
            return false;
        }
        if self.path.is_some() {
            return self.path == other.path;
        }
        other.path.is_none() && self.title == other.title && self.title.starts_with("Untitled-")
    }

    pub(super) fn same_view_kind(&self, other: &Self) -> bool {
        match (&self.diff_original, &other.diff_original) {
            (Some(a), Some(b)) => a.same_source(b) && self.path == other.path,
            (None, None) => {
                self.same_document(other)
                    && (self.markdown_mode == tabs::MarkdownMode::Side)
                        == (other.markdown_mode == tabs::MarkdownMode::Side)
            }
            _ => false,
        }
    }

    pub(super) fn update_copy(&self, other: &mut Self) {
        if self.can_show_image() && !self.vector() {
            if self.modified_time != other.modified_time
                && let Some(image) = other.image.as_mut()
                && let Some(path) = other.path.as_ref()
            {
                image.refresh(path, None);
            }
            other.modified_time = self.modified_time;
            return;
        }
        if self.content != other.content {
            other.adjust_view(&self.content);
            other.content.clone_from(&self.content);
            other.update_pair();
        }
        if self.saved != other.saved {
            other.saved.clone_from(&self.saved);
        }
        other.history = self.history.clone();
        other.detected_indent = self.detected_indent;
        other.indent_override = self.indent_override;
        other.language_override.clone_from(&self.language_override);
        other.crlf = self.crlf;
        other.encoding = self.encoding;
        other.disk_format = self.disk_format;
        other.disk_fingerprint = self.disk_fingerprint;
        other.modified_time = self.modified_time;
        if other.dirty() {
            other.preview = false;
        }
    }

    fn save_to(&mut self, path: &Path, rules: SaveRules, save_as: bool) -> io::Result<()> {
        if !self.editable() {
            return Err(io::Error::other("This editor is read-only."));
        }
        let next = rules.prepare(&self.content);
        let bytes = encode_file_text(&next, self.crlf, self.encoding)?;
        let exists = path.try_exists()?;
        if exists {
            if !path.is_file() {
                return Err(io::Error::other("Choose a regular file."));
            }
            let current = fs::read(path)?;
            if !save_as && self.disk_fingerprint != Some(fingerprint(&current)) && bytes != current
            {
                return Err(io::Error::other(
                    "File changed on disk. Use Save As to keep a copy, or compare the changes.",
                ));
            }
            if current != bytes {
                // Preserve hard links, permissions and the target of symbolic links.
                let mut file = fs::OpenOptions::new().write(true).open(path)?;
                file.write_all(&bytes)?;
                file.set_len(bytes.len() as u64)?;
                file.flush()?;
            }
        } else {
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)?;
            file.write_all(&bytes)?;
            file.flush()?;
        }
        self.content = next;
        self.finish_edit();
        self.saved.clone_from(&self.content);
        self.disk_format = (self.crlf, self.encoding);
        self.disk_fingerprint = Some(fingerprint(&bytes));
        self.modified_time = fs::metadata(path).and_then(|m| m.modified()).ok();
        if save_as && self.path.as_deref() != Some(path) {
            self.diff_original = None;
        }
        if self.diff_original.is_none() {
            self.title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        self.path = Some(path.to_owned());
        self.preview = false;
        Ok(())
    }

    pub(super) fn refresh_if_clean(&mut self, modified: std::time::SystemTime) -> bool {
        let Some(path) = self.path.clone() else {
            return false;
        };
        if self.modified_time == Some(modified) || (self.diff_original.is_some() && self.read_only)
        {
            return false;
        }
        if !self.dirty() {
            if self.can_show_image() && !self.vector() {
                if let Some(image) = self.image.as_mut() {
                    image.refresh(&path, None);
                }
                self.modified_time = Some(modified);
                return true;
            }
            let Ok(bytes) = fs::read(&path) else {
                return false;
            };
            if self.disk_fingerprint != Some(fingerprint(&bytes)) {
                let mut fresh = Self::file(path);
                if matches!(
                    self.encoding,
                    FileEncoding::Legacy(_) | FileEncoding::Latin1
                ) {
                    let _ = fresh.reopen_with(self.encoding);
                }
                fresh.language_override.clone_from(&self.language_override);
                fresh.indent_override = self.indent_override;
                fresh.update_copy(self);
                self.read_only = fresh.read_only;
                if let Some(image) = self.image.as_mut()
                    && let Some(path) = self.path.as_ref()
                {
                    image.refresh(path, Some(&self.content));
                }
                self.cursor_line = self
                    .cursor_line
                    .min(editor_line_count(&self.content).saturating_sub(1));
                self.cursor_col = self.cursor_col.min(
                    self.content
                        .split('\n')
                        .nth(self.cursor_line)
                        .unwrap_or("")
                        .chars()
                        .count(),
                );
                self.multi.clear();
            }
        }
        self.modified_time = Some(modified);
        true
    }
}

impl VSCodeClone {
    pub(super) fn save_document(&mut self, index: usize, save_as: bool, automatic: bool) -> bool {
        let Some(tab) = self.tabs.get(index).filter(|t| t.editable()) else {
            return false;
        };
        let original = tab.path.clone();
        let choose_path = save_as || original.is_none();
        let path = if choose_path {
            if automatic {
                return false;
            }
            let start = original
                .as_deref()
                .and_then(Path::parent)
                .unwrap_or(&self.workspace);
            let Some(path) = rfd::FileDialog::new()
                .set_directory(start)
                .set_file_name(&tab.title)
                .save_file()
            else {
                return false;
            };
            if self.tabs.iter().chain(self.grid.other_tabs()).any(|other| {
                other.path.as_ref() == Some(&path) && !tab.same_document(other) && other.dirty()
            }) {
                self.notify("A different editor has unsaved changes to this file.");
                return false;
            }
            path
        } else {
            original.clone().unwrap()
        };
        let rules = SaveRules {
            trim_trailing: self.custom_setting("files.trimTrailingWhitespace", false),
            trim_final: self.custom_setting("files.trimFinalNewlines", false),
            insert_final: self.custom_setting("files.insertFinalNewline", false),
        };
        let old_title = self.tabs[index].title.clone();
        let history = self.custom_setting("workbench.localHistory.enabled", true)
            && original.is_some()
            && self.tabs[index].dirty();
        let before = history.then(|| self.tabs[index].saved.clone());
        if self.format_on_save
            && self.workspace_trusted
            && index == self.active_tab
            && !automatic
            && self.tabs[index].text_editable()
        {
            self.format_active_document();
        }
        let (before_tabs, rest) = self.tabs.split_at_mut(index);
        let (tab, after_tabs) = rest.split_first_mut().unwrap();
        if let Err(error) = tab.save_to(&path, rules, choose_path) {
            self.notify(format!("Failed to save '{}'. {error}", path.display()));
            return false;
        }
        if let (Some(path), Some(before)) = (&original, before) {
            Self::record_local_history_snapshot(path, &before);
        }
        for other in before_tabs
            .iter_mut()
            .chain(after_tabs)
            .chain(self.grid.other_tabs_mut())
        {
            if original.is_none() && other.path.is_none() && old_title == other.title {
                other.path = tab.path.clone();
                other.title.clone_from(&tab.title);
            }
            if tab.same_document(other) {
                tab.update_copy(other);
            }
        }
        self.status_save_flash = 1.;
        self.git_status_dirty = true;
        if self.workspace_trusted && self.extension_host.running(){
            self.sync_extension_editor_state();
            if self.extension_host.model.get(&path.to_string_lossy()).is_some(){
                self.extension_host.broadcast(&serde_json::json!({"type":"documentSaved","file":path.to_string_lossy()}));
            }
        }
        if choose_path {
            self.recent_files.retain(|p| p != &path);
            self.recent_files.insert(0, path.clone());
            self.recent_files.truncate(20);
            self.refresh_files();
        }
        if Self::settings_file().as_ref() == Some(&path)
            || self.workspace_preferences().as_ref() == Some(&path)
        {
            self.load_user_settings();
        }
        true
    }

    pub(super) fn save_active(&mut self) {
        self.save_document(self.active_tab, false, false);
    }
    pub(super) fn open_save_as_picker(&mut self) {
        self.save_document(self.active_tab, true, false);
    }
    pub(super) fn save_before_closing(&mut self, index: usize) -> bool {
        self.save_document(index, false, false)
    }
    pub(super) fn save_all(&mut self) {
        self.save_dirty(false);
    }

    pub(super) fn save_group_documents(&mut self, automatic: bool) {
        for index in 0..self.tabs.len() {
            if self.tabs[index].dirty()
                && self.tabs[index].editable()
                && (!automatic || self.tabs[index].path.is_some())
            {
                self.save_document(index, false, automatic);
            }
        }
    }

    pub(super) fn save_dirty(&mut self, automatic: bool) {
        let original = self.grid.loaded;
        for group in 0..self.grid.len() {
            self.mount(group);
            self.save_group_documents(automatic);
        }
        self.mount(original);
        if automatic {
            self.last_edit_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_preserves_bom_tabs_eol_and_missing_final_newline() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("text.txt");
        for encoding in [
            FileEncoding::Utf8,
            FileEncoding::Utf8Bom,
            FileEncoding::Utf16Le,
            FileEncoding::Utf16Be,
        ] {
            let original = encode_file_text("\tfirst\nλ🚀  \nend", true, encoding).unwrap();
            fs::write(&file, &original).unwrap();
            let mut tab = EditorTab::file(file.clone());
            tab.save_to(&file, SaveRules::default(), false).unwrap();
            assert_eq!(fs::read(&file).unwrap(), original);
            tab.content = "short".into();
            tab.save_to(&file, SaveRules::default(), false).unwrap();
            assert_eq!(
                fs::read(&file).unwrap(),
                encode_file_text("short", true, encoding).unwrap()
            );
        }
    }

    #[test]
    fn rejects_changed_or_read_only_files_without_losing_edits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("external");
        fs::write(&file, "old").unwrap();
        let mut tab = EditorTab::file(file.clone());
        tab.content = "my changes".into();
        fs::write(&file, "other process").unwrap();
        assert!(tab.save_to(&file, SaveRules::default(), false).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "other process");
        assert_eq!(tab.content, "my changes");
        assert!(tab.dirty());
        tab.read_only = true;
        assert!(tab.save_to(&file, SaveRules::default(), true).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "other process");
    }

    #[test]
    fn trims_whitespace_only_on_request() {
        let rules = SaveRules {
            trim_trailing: true,
            trim_final: true,
            insert_final: false,
        };
        assert_eq!(rules.prepare(" a  \n\tb\t\n\n\n"), " a\n\tb\n");
        assert_eq!(rules.prepare(" a  \n\tb\t"), " a\n\tb");
        assert_eq!(
            SaveRules {
                insert_final: true,
                ..rules
            }
            .prepare("x"),
            "x\n"
        );
        assert_eq!(
            SaveRules {
                insert_final: true,
                ..rules
            }
            .prepare(""),
            ""
        );
    }
}
