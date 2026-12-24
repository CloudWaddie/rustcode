//! Editor restoration must not go through Quick Open or the preview replacement
//! logic. Otherwise each restored file can silently replace its predecessor.
use super::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

/// A second window can have different unsaved contents for the same file.
/// Keep its recovery data separate while retaining the original state path.
pub(super) struct Slot {
    pub path: PathBuf,
    _guard: fs::File,
}
impl Slot {
    pub(super) fn claim(base: PathBuf) -> std::io::Result<Self> {
        use std::fs::TryLockError;
        let parent = base.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        for index in 0..128 {
            let path = if index == 0 {
                base.clone()
            } else {
                base.with_extension(format!("window-{index}.json"))
            };
            let lock = path.with_extension("lock");
            if lock.is_symlink() {
                return Err(std::io::Error::other("Invalid session lock."));
            }
            let guard = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(lock)?;
            match guard.try_lock() {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        _guard: guard,
                    });
                }
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(err)) => return Err(err),
            }
        }
        Err(std::io::Error::other(
            "Too many windows for this workspace.",
        ))
    }
}

#[test]
fn concurrent_sessions_get_separate_recovery_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let first = Slot::claim(path.clone()).unwrap();
    let second = Slot::claim(path.clone()).unwrap();
    assert_eq!(first.path, path);
    assert_ne!(first.path, second.path);
    drop(first);
    let replacement = Slot::claim(path.clone()).unwrap();
    assert_eq!(replacement.path, path);
}

pub(super) fn new_editor_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl EditorTab {
    pub(super) fn replaceable(&self) -> bool {
        self.preview && !self.pinned && !self.dirty()
    }

    fn session_entry(&self) -> Option<Value> {
        // Don't persist generated reports, webviews, or other transient editors as files.
        let compare = self.diff_original.as_ref().and_then(diff::State::path);
        let kind = if self.diff_original.is_some()
            && (self.read_only || (compare.is_none() && !self.dirty()))
            || self.webview_html.is_some()
        {
            return None;
        } else if self.welcome {
            "welcome"
        } else if self.trust_ui {
            "trust"
        } else if self.settings_ui {
            "settings"
        } else if self.keybindings_ui {
            "keybindings"
        } else if self.path.is_some() {
            "file"
        } else if self
            .title
            .strip_prefix("Untitled-")?
            .trim_end_matches(".ipynb")
            .parse::<usize>()
            .is_ok()
        {
            "untitled"
        } else {
            return None;
        };
        Some(json!({
            "kind":kind,"path": self.path, "title":self.title,"compareWith":compare,
            "line":self.cursor_line, "col":self.cursor_col,
            "indentation":self.indent_override, "language":self.language_override, "crlf":self.crlf, "encoding":encoding_state_name(self.encoding),
            "scrollX":self.viewport.offset.x, "scrollY":self.viewport.offset.y,
            "wordWrapOverride":self.viewport.wrap,
            "foldedLines":self.folded_lines,"pinned":self.pinned,"preview":self.replaceable(),
            "unsavedContent": self.dirty().then_some(self.content.as_str()),
            "diskFingerprint": self.disk_fingerprint,
            "editorPair":self.pair.as_ref().map(|pair|pair.save()),
            "notebookView":self.notebook.as_ref().map(|v|v.session()),
            "notebookSource":self.notebook_source,
            "imagePreview":self.image.as_ref().map(media::ImageView::session),
            "markdownScroll":self.md.scroll,"markdownLocked":self.md.locked,
            "markdownMode": match self.markdown_mode {tabs::MarkdownMode::Preview=>"preview",tabs::MarkdownMode::Side=>"side",_=>"source"},
        }))
    }

    fn restore(entry: &Value) -> Option<Self> {
        let mut tab = match entry.get("kind").and_then(Value::as_str).unwrap_or("file") {
            "welcome" => Self::welcome(),
            "trust" => Self::trust(),
            "settings" => Self::settings(),
            "keybindings" => Self::keybindings(),
            "untitled" => Self::untitled(
                entry
                    .get("title")?
                    .as_str()?
                    .strip_prefix("Untitled-")?
                    .trim_end_matches(".ipynb")
                    .parse()
                    .ok()?,
            ),
            "file" => {
                let path = PathBuf::from(entry.as_str().or_else(|| entry.get("path")?.as_str())?);
                if !path.is_file() && !entry.get("unsavedContent").is_some_and(Value::is_string) {
                    return None;
                }
                let mut tab = Self::file(path);
                if let Some(encoding @ (FileEncoding::Latin1 | FileEncoding::Legacy(_))) = entry
                    .get("encoding")
                    .and_then(Value::as_str)
                    .and_then(encoding_from_state_name)
                {
                    let _ = tab.reopen_with(encoding);
                }
                tab
            }
            _ => return None,
        };
        if tab.path.is_none()
            && tab.title.starts_with("Untitled-")
            && entry["title"]
                .as_str()
                .is_some_and(|t| t.ends_with(".ipynb"))
        {
            tab.title.push_str(".ipynb");
        }
        if tab.has_notebook_path() {
            tab.notebook_source = entry["notebookSource"] == true;
            if entry["notebookView"].is_object() {
                tab.notebook = Some(Box::new(notebook::View::restored(&entry["notebookView"])));
            }
        }
        if let Some(content) = entry
            .get("unsavedContent")
            .and_then(Value::as_str)
            .filter(|_| !tab.read_only)
        {
            // Keep the original, decoded disk contents as the undo/revert baseline.
            tab.content = content.replace("\r\n", "\n");
            if let Some(hash) = entry.get("diskFingerprint").and_then(Value::as_u64) {
                tab.disk_fingerprint = Some(hash);
            }
        }
        if let Some(path) = entry
            .get("compareWith")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
        {
            let original = Self::file(path.clone());
            if original.editable() && tab.editable() {
                let mut state = diff::State::new(diff::Source::File(path), original.content);
                state.initial = false;
                tab.diff_original = Some(state);
                if let Some(title) = entry.get("title").and_then(Value::as_str) {
                    tab.title = title.into();
                }
            }
        }
        if let Some(view) = entry.get("imagePreview") {
            if view.is_null() {
                tab.image_editor(false);
            } else if let Some(image) = tab.image.as_mut() {
                image.restore(view);
            }
        }
        let mut lines = tab.content.split('\n');
        tab.cursor_line = entry.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
        tab.cursor_line = tab
            .cursor_line
            .min(editor_line_count(&tab.content).saturating_sub(1));
        tab.cursor_col = entry.get("col").and_then(Value::as_u64).unwrap_or(0) as usize;
        tab.cursor_col = tab
            .cursor_col
            .min(lines.nth(tab.cursor_line).unwrap_or("").chars().count());
        if let Some(settings) = entry.get("indentation").and_then(Value::as_array) {
            if let (Some(size), Some(spaces)) = (
                settings.first().and_then(Value::as_u64),
                settings.get(1).and_then(Value::as_bool),
            ) {
                tab.indent_override = Some((size.clamp(1, 16) as usize, spaces));
            }
        }
        tab.language_override = entry
            .get("language")
            .and_then(Value::as_str)
            .map(String::from);
        tab.md.scroll = entry
            .get("markdownScroll")
            .and_then(Value::as_f64)
            .unwrap_or(0.)
            .max(0.) as f32;
        tab.md.locked = entry
            .get("markdownLocked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        tab.markdown_mode = match entry.get("markdownMode").and_then(Value::as_str) {
            Some("preview") => tabs::MarkdownMode::Preview,
            Some("side") => tabs::MarkdownMode::Side,
            _ => tabs::MarkdownMode::Source,
        };
        if tab.path.is_none() || entry.get("unsavedContent").is_some_and(Value::is_string) {
            tab.crlf = entry
                .get("crlf")
                .and_then(Value::as_bool)
                .unwrap_or(tab.crlf);
            if let Some(encoding) = entry
                .get("encoding")
                .and_then(Value::as_str)
                .and_then(encoding_from_state_name)
            {
                tab.encoding = encoding;
            }
        }
        tab.folded_lines = entry
            .get("foldedLines")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .map(|n| n as usize)
            .collect();
        tab.pinned = entry
            .get("pinned")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        tab.preview = entry
            .get("preview")
            .and_then(Value::as_bool)
            .unwrap_or(tab.preview)
            && !tab.pinned
            && !tab.dirty();
        tab.viewport.wrap = entry.get("wordWrapOverride").and_then(Value::as_bool);
        if let Some(y) = entry.get("scrollY").and_then(Value::as_f64) {
            let x = entry
                .get("scrollX")
                .and_then(Value::as_f64)
                .unwrap_or_default();
            tab.viewport.offset = Vec2::new(x.max(0.) as f32, y.max(0.) as f32);
            tab.viewport.restoring_scroll = true;
        }
        tab.restore_position = true;
        tab.pair = groups::Pair::load(&tab, &entry["editorPair"]);
        Some(tab)
    }
}

pub(super) fn save_group(tabs: &[EditorTab], active: usize) -> (Vec<Value>, usize) {
    let mut entries = Vec::new();
    let mut current = 0;
    for (index, tab) in tabs.iter().enumerate() {
        if tab
            .diff_original
            .as_ref()
            .is_some_and(|d| d.path().is_none())
            && tabs
                .iter()
                .any(|other| other.diff_original.is_none() && tab.same_document(other))
        {
            continue;
        }
        if let Some(item) = tab.session_entry() {
            if index <= active {
                current = entries.len();
            }
            entries.push(item);
        }
    }
    (entries, current)
}

pub(super) fn load_group(saved: &Value, secondary: bool) -> Option<(Vec<EditorTab>, usize)> {
    let (list, active_key) = if secondary {
        ("rightFiles", "rightActiveFile")
    } else {
        ("files", "activeFile")
    };
    let entries = saved.get(list)?.as_array()?;
    let active = saved.get(active_key).and_then(Value::as_u64).unwrap_or(0) as usize;
    let legacy = saved.get("version").and_then(Value::as_u64).unwrap_or(1) < 2;
    let mut tabs = Vec::new();
    if legacy
        && !secondary
        && saved
            .get("welcomeVisible")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        tabs.push(EditorTab::welcome());
    }
    let mut current = 0;
    for (i, entry) in entries.iter().enumerate() {
        if let Some(mut tab) = EditorTab::restore(entry) {
            if i <= active {
                current = tabs.len();
            }
            if legacy && i != active {
                tab.preview = false;
            }
            tabs.push(tab);
        }
    }
    if legacy && tabs.is_empty() {
        return None;
    }
    // Previous sessions didn't distinguish permanent/preview tabs. Keep at most one.
    let preview = if tabs.get(current).is_some_and(EditorTab::replaceable) {
        Some(current)
    } else {
        tabs.iter().rposition(EditorTab::replaceable)
    };
    for (i, tab) in tabs.iter_mut().enumerate() {
        tab.preview = Some(i) == preview;
    }
    Some((tabs, current))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_preview_pin_untitled_and_selection() {
        let mut one = EditorTab::untitled(42);
        one.content = "first\nλ🚀\n".into();
        one.cursor_line = 1;
        one.cursor_col = 2;
        one.pinned = true;
        one.viewport.offset = Vec2::new(47., 312.);
        one.viewport.wrap = Some(false);
        one.folded_lines.insert(0);
        let mut preview = EditorTab::welcome();
        preview.preview = true;
        let (files, active) = save_group(&[one, EditorTab::settings(), preview], 1);
        let value = json!({"version":2,"files":files,"activeFile":active});
        let (tabs, index) = load_group(&value, false).unwrap();
        assert_eq!(index, 1);
        assert!(tabs[1].settings_ui && tabs[2].replaceable());
        assert!(tabs[0].pinned && tabs[0].dirty() && tabs[0].folded_lines.contains(&0));
        assert_eq!(tabs[0].title, "Untitled-42");
        assert_eq!(tabs[0].viewport.offset, Vec2::new(47., 312.));
        assert_eq!(tabs[0].viewport.wrap, Some(false));
        assert_eq!((tabs[0].cursor_line, tabs[0].cursor_col), (1, 2));
        assert_eq!(tabs[0].content, "first\nλ🚀\n");
    }

    #[test]
    fn keeps_all_legacy_files_and_restores_active_one() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"));
        let state = json!({"files":[base.join("Cargo.toml"),base.join("src/icons.rs"),base.join("src/main.rs")],
            "activeFile":1,"welcomeVisible":true});
        let (tabs, active) = load_group(&state, false).unwrap();
        assert_eq!(tabs.len(), 4);
        assert_eq!(&tabs[active].title, "icons.rs");
        assert_eq!(tabs.iter().filter(|t| t.replaceable()).count(), 1);
    }

    #[test]
    fn keeps_unsaved_text_when_disk_file_was_removed() {
        let value = json!({"version":2,"rightFiles":[{"path":"missing-nonexistent-test.rs","unsavedContent":"unsaved","preview":true}]});
        let (tabs, _) = load_group(&value, true).unwrap();
        assert_eq!(tabs[0].content, "unsaved");
        assert!(tabs[0].dirty() && !tabs[0].replaceable());
    }
}
