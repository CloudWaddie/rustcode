//! Evaluate all workspaceContains events in one walk, off the UI thread.
//! A replaced job loses both its receiver and permission to keep walking.
use super::*;
use globset::{GlobBuilder, GlobSetBuilder};
use std::path::{Component, Path};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Scan {
    cancel: Arc<AtomicBool>,
    ready: Receiver<String>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl ExtensionHostManager {
    pub(super) fn scan_workspace(&mut self) {
        self.scan = None;
        let Some(folder) = self.workspace.as_ref() else {
            return;
        };
        let mut roots = self
            .folders
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value["path"].as_str().map(PathBuf::from))
            .collect::<Vec<_>>();
        if roots.is_empty() {
            roots.push(folder.clone());
        }
        let events = self
            .infos
            .iter()
            .filter(|info| info.executable && !self.is_running(&info.id))
            .flat_map(|info| {
                info.activation_events.iter().filter_map(move |event| {
                    let pattern = event
                        .strip_prefix("workspaceContains:")?
                        .trim_start_matches("./");
                    let path = Path::new(pattern);
                    (!pattern.is_empty()
                        && path.components().all(|c| matches!(c, Component::Normal(_))))
                    .then(|| (info.id.clone(), pattern.to_owned()))
                })
            })
            .collect::<Vec<_>>();
        if events.is_empty() {
            return;
        }
        let (tx, ready) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.scan = Some(Scan {
            cancel: cancel.clone(),
            ready,
        });
        std::thread::spawn(move || discover(&roots, events, tx, &cancel));
    }

    pub(super) fn activate_discovered(&mut self) {
        let Some(scan) = &self.scan else { return };
        let ids = scan.ready.try_iter().collect::<Vec<_>>();
        for id in ids {
            if let Some(info) = self.infos.iter().find(|i| i.id == id).cloned() {
                self.start(&info);
            }
        }
    }
}

fn discover(
    roots: &[PathBuf],
    events: Vec<(String, String)>,
    tx: Sender<String>,
    cancel: &AtomicBool,
) {
    let mut active = HashSet::new();
    let mut search = GlobSetBuilder::new();
    let mut ids = Vec::new();
    for (id, pattern) in events {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if active.contains(&id) {
            continue;
        }
        if pattern.contains(['*', '?', '{', '[']) {
            if let Ok(glob) = GlobBuilder::new(&pattern)
                .literal_separator(true)
                .case_insensitive(cfg!(windows) || cfg!(target_os = "macos"))
                .build()
            {
                ids.push(id);
                search.add(glob);
            }
        } else if roots.iter().any(|root| root.join(&pattern).exists()) {
            active.insert(id.clone());
            if tx.send(id).is_err() {
                return;
            }
        }
    }
    let mut missing: HashSet<_> = ids.iter().filter(|id| !active.contains(*id)).collect();
    if missing.is_empty() {
        return;
    }
    let Ok(search) = search.build() else { return };
    let mut matched = Vec::new();
    for root in roots {
        let walk = ignore::WalkBuilder::new(root)
            .standard_filters(false)
            .follow_links(false)
            .filter_entry(|entry| !entry.path().ends_with(".git/objects"))
            .build();
        for item in walk {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Ok(item) = item else { continue };
            let Ok(relative) = item.path().strip_prefix(root) else {
                continue;
            };
            if relative.as_os_str().is_empty() {
                continue;
            }
            search.matches_into(relative, &mut matched);
            for i in &matched {
                let id = &ids[*i];
                if missing.remove(id) && (tx.send(id.clone()).is_err() || missing.is_empty()) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activation_is_once_per_extension_across_folders_and_patterns() {
        let temp = tempfile::tempdir().unwrap();
        let folders = [temp.path().join("one"), temp.path().join("two")];
        fs::create_dir_all(folders[0].join(".vscode")).unwrap();
        fs::write(folders[0].join(".vscode/settings.json"), "{}").unwrap();
        fs::create_dir_all(folders[1].join("lib/sub")).unwrap();
        fs::write(folders[1].join("lib/sub/main.ts"), "").unwrap();
        let mut host = ExtensionHostManager::new(temp.path().to_owned());
        host.infos = vec![
            ("a", vec![".vscode/settings.json", "**/*.ts"]),
            ("b", vec!["**/main.{js,ts}", "**/*.ts"]),
            ("c", vec!["lib/*.ts", "../two", "**/*.js"]),
        ]
        .into_iter()
        .map(|(id, events)| ExtensionInfo {
            id: id.into(),
            root: PathBuf::new(),
            executable: true,
            commands: vec![],
            keybindings: vec![],
            tree_views: vec![],
            activation_events: events
                .into_iter()
                .map(|pattern| format!("workspaceContains:{pattern}"))
                .collect(),
        })
        .collect();
        host.folders = serde_json::json!([{"path":folders[0]},{"path":folders[1]}]);
        host.scan_workspace();
        assert!(host.scan.is_none());
        host.set_workspace(folders[0].clone());
        let mut found = host.scan.as_ref().unwrap().ready.iter().collect::<Vec<_>>();
        found.sort();
        assert_eq!(found, ["a", "b"]);
        host.shutdown();
        assert!(host.scan.is_none());
    }
}
