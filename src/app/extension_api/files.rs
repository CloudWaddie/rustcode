//! Keep user-initiated file operations separate from raw filesystem events.
//! Native backends can deliver From, To and Both for a single rename.
use super::*;
use notify::event::{EventKind, ModifyKind, RenameMode};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::app) struct FileChanges {
    positions: HashMap<PathBuf, usize>,
    events: Vec<(&'static str, PathBuf)>,
}
impl FileChanges {
    pub(in crate::app) fn record(&mut self, event: &notify::Event) {
        for (index, path) in event.paths.iter().enumerate() {
            let kind = match event.kind {
                EventKind::Access(_) => continue,
                EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
                    "create"
                }
                EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                    "delete"
                }
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
                    if index == 0 {
                        "delete"
                    } else {
                        "create"
                    }
                }
                EventKind::Modify(ModifyKind::Name(_)) => {
                    if path.exists() {
                        "create"
                    } else {
                        "delete"
                    }
                }
                _ => "change",
            };
            if let Some(&slot) = self.positions.get(path) {
                let previous = &mut self.events[slot].0;
                *previous = match (*previous, kind) {
                    ("delete", "create") => "change",
                    ("create" | "delete", "change") => *previous,
                    _ => kind,
                };
            } else {
                self.positions.insert(path.clone(), self.events.len());
                self.events.push((kind, path.clone()));
            }
        }
    }
    pub(in crate::app) fn publish(self, host: &mut crate::exthost::ExtensionHostManager) {
        for events in self.events.chunks(512) {
            host.broadcast(&json!({"type":"fileEvents","events":events}));
        }
    }
}

impl VSCodeClone {
    pub(in crate::app) fn file_operation(&mut self, kind: &str, from: Option<&Path>, to: &Path) {
        if !self.extension_host.running() {
            return;
        }
        let files = if let Some(source) = from {
            json!([[source, to]])
        } else {
            json!([to])
        };
        self.extension_host
            .broadcast(&json!({"type":"fileOperation","kind":kind,"files":files}));
    }

    pub(super) fn extension_trash(&mut self, file: &str, recursive: bool) -> Result<Value, String> {
        let path = Path::new(file);
        // Canonicalize the parent, preserving the last component so moving
        // a symbolic link never moves its target.
        let parent = path
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .ok_or("Unknown parent folder.")?;
        let path = parent.join(path.file_name().ok_or("Invalid file name.")?);
        if !self.scope.mutable_entry(&path) {
            return Err("Choose an item in the trusted workspace.".into());
        }
        if !recursive
            && path.is_dir()
            && !path.is_symlink()
            && path.read_dir().map_err(|e| e.to_string())?.next().is_some()
        {
            return Err("Directory is not empty.".into());
        }
        self.move_entry_to_trash(&path)?;
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn individual_and_paired_rename_events_are_only_published_once() {
        let mut changes = FileChanges::default();
        let rename = |mode| notify::Event::new(EventKind::Modify(ModifyKind::Name(mode)));
        changes.record(&rename(RenameMode::From).add_path("a".into()));
        changes.record(&rename(RenameMode::To).add_path("b".into()));
        changes.record(
            &rename(RenameMode::Both)
                .add_path("a".into())
                .add_path("b".into()),
        );
        changes.record(&notify::Event::new(EventKind::Any).add_path("b".into()));
        assert_eq!(
            changes.events,
            vec![("delete", "a".into()), ("create", "b".into())]
        );
    }
}
