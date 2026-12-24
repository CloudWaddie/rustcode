use super::*;

const DIRTY: &str = "Save or close unsaved changes before deleting or replacing this item.";
const UNEDITABLE: &str = "This document cannot be edited.";

#[derive(Default)]
pub(super) struct Plan {
    pub tree: Tree,
    pub staged: BTreeMap<PathBuf, Staged>,
}

#[derive(Default)]
struct Views<'a> {
    docs: BTreeMap<PathBuf, &'a EditorTab>,
    dirty: HashSet<PathBuf>,
}
impl<'a> Views<'a> {
    fn load(tabs: impl Iterator<Item = &'a EditorTab>) -> Self {
        let mut views = Self::default();
        for tab in tabs {
            let Some(path) = tab.path.clone().or_else(|| {
                extension_api::uri(tab)
                    .filter(|s| s.starts_with("untitled:"))
                    .map(PathBuf::from)
            }) else {
                continue;
            };
            if tab.dirty() {
                views.dirty.insert(path.clone());
            }
            if tab.editable() {
                views.docs.entry(path).or_insert(tab);
            }
        }
        views
    }
    fn process(&mut self, action: &Action, staged: &mut BTreeMap<PathBuf, Staged>) -> Checked<()> {
        match action {
            Action::Remove(path) => {
                if self
                    .dirty
                    .iter()
                    .chain(staged.keys())
                    .any(|p| p.starts_with(path))
                {
                    return Err(DIRTY);
                }
                self.docs.retain(|p, _| !p.starts_with(path));
            }
            Action::Rename(from, to) => {
                if self
                    .docs
                    .keys()
                    .chain(self.dirty.iter())
                    .any(|p| p.starts_with(to))
                {
                    return Err(DIRTY);
                }
                self.docs = relocate(std::mem::take(&mut self.docs), from, to);
                self.dirty = self
                    .dirty
                    .drain()
                    .map(|p| resources::moved(&p, from, to))
                    .collect();
                *staged = relocate(std::mem::take(staged), from, to);
            }
            Action::Create(path, _) | Action::Directory(path) => {
                if self.docs.contains_key(path) || self.dirty.contains(path) {
                    return Err(DIRTY);
                }
            }
        }
        Ok(())
    }
}

fn relocate<T>(values: BTreeMap<PathBuf, T>, from: &Path, to: &Path) -> BTreeMap<PathBuf, T> {
    values
        .into_iter()
        .map(|(p, v)| (resources::moved(&p, from, to), v))
        .collect()
}

impl Plan {
    pub(super) fn prepare<'a>(
        scope: &workspace::Scope,
        tabs: impl Iterator<Item = &'a EditorTab>,
        batch: &Edit,
        current: impl Fn(&Version, &EditorTab) -> bool,
    ) -> Checked<Self> {
        let mut plan = Self::default();
        let mut views = Views::load(tabs);
        for step in &batch.changes {
            match step {
                Change::File(op) => {
                    let first = plan.tree.actions.len();
                    plan.tree.plan(scope, op)?;
                    for action in &plan.tree.actions[first..] {
                        views.process(action, &mut plan.staged)?;
                    }
                }
                Change::Text {
                    path,
                    version,
                    edits,
                    crlf,
                } => {
                    let open = views.docs.get(path).copied();
                    if let Some(version) = version
                        && !open.is_some_and(|tab| current(version, tab))
                    {
                        return Err(CHANGED);
                    }
                    if let Some(prior) = plan.staged.get_mut(path) {
                        let next = Prepared::new(&prior.edit.text, edits)?;
                        prior.edit.shifts.extend(next.shifts);
                        prior.edit.text = next.text;
                        prior.crlf = crlf.or(prior.crlf);
                        continue;
                    }

                    let untitled = path.to_str().is_some_and(|s| s.starts_with("untitled:"));
                    let origin = if untitled {
                        if !open.is_some_and(|t| t.path.is_none() && t.text_editable()) {
                            return Err(OUTSIDE);
                        }
                        None
                    } else {
                        Some(plan.tree.origin(scope, path)?)
                    };
                    let target = if let Some(tab) = open {
                        if !untitled
                            && (!matches!(origin, Some(Origin::Disk(_, false)))
                                || tab.disk_fingerprint.is_none())
                        {
                            return Err(UNEDITABLE);
                        }
                        plan.tree.observed.documents.insert(
                            path.clone(),
                            (
                                tab.view_id,
                                documents::fingerprint(tab.content.as_bytes()),
                                tab.crlf,
                            ),
                        );
                        Target::Existing(tab.view_id)
                    } else {
                        let tab = match origin {
                            Some(Origin::Disk(file, false)) => EditorTab::file(file),
                            Some(Origin::Created(bytes)) => {
                                EditorTab::from_file_result(path.clone(), Ok(bytes.to_vec()))
                            }
                            _ => return Err(UNEDITABLE),
                        };
                        if !tab.editable() || tab.disk_fingerprint.is_none() {
                            return Err(UNEDITABLE);
                        }
                        Target::Closed(Box::new(tab))
                    };
                    let source = match &target {
                        Target::Existing(_) => open.ok_or(CHANGED)?,
                        Target::Closed(tab) => tab,
                    };
                    let edit = Prepared::new(&source.content, edits)?;
                    if edit.text != source.content || crlf.is_some_and(|value| value != source.crlf)
                    {
                        plan.staged.insert(
                            path.clone(),
                            Staged {
                                target,
                                edit,
                                crlf: *crlf,
                            },
                        );
                    }
                }
            }
        }
        Ok(plan)
    }

    pub(super) fn review(&self, scope: &workspace::Scope, batch: &Edit) -> Option<String> {
        if batch.confirmations.is_empty()
            && !self
                .tree
                .actions
                .iter()
                .any(|a| matches!(a, Action::Remove(_)))
        {
            return None;
        }
        let name = |p: &Path| scope.label_path(p).display().to_string();
        let mut lines = batch.confirmations.clone();
        for change in &self.tree.actions {
            lines.push(match change {
                Action::Create(path, _) => format!("Create {}", name(path)),
                Action::Directory(_) => continue,
                Action::Remove(path) => format!("Move {} to Trash", name(path)),
                Action::Rename(from, to) => format!("Rename {} to {}", name(from), name(to)),
            });
        }
        for path in self.staged.keys() {
            lines.push(format!("Edit {}", name(path)));
        }
        Some(lines.join("\n"))
    }
}

impl VSCodeClone {
    pub(super) fn prepare_workspace_edit(&self, batch: &Edit) -> Checked<Plan> {
        if !self.workspace_trusted || crate::cli::config().disable_extensions {
            return Err(OUTSIDE);
        }
        Plan::prepare(
            &self.scope,
            self.tabs.iter().chain(self.grid.other_tabs()),
            batch,
            |version, tab| match version {
                Version::Server(id) => tab
                    .path
                    .as_ref()
                    .and_then(|p| self.lsp_versions.get(p))
                    .is_some_and(|(v, fp)| {
                        v == id && *fp == documents::fingerprint(tab.content.as_bytes())
                    }),
                Version::Extension(id) => extension_api::uri(tab).is_some_and(|file| {
                    self.extension_host.model.current(&file, *id, &tab.content)
                }),
            },
        )
    }

    pub(super) fn commit_plan(&mut self, plan: Plan) -> Checked<()> {
        let retained = plan.tree.commit(&self.scope)?;
        for action in &plan.tree.actions {
            match action {
                Action::Create(path, _) => self.file_operation("create", None, path),
                Action::Directory(_) => (),
                Action::Rename(from, to) => self.update_moved_paths(from, to),
                Action::Remove(path) => self.forget_deleted_paths(path),
            }
        }
        for backup in retained {
            self.notify(format!(
                "Trash was unavailable. The original was kept at {}.",
                backup.display()
            ));
        }
        if !plan.tree.actions.is_empty() {
            self.refresh_files();
        }
        let count = plan.staged.len();
        let mut group = Vec::with_capacity(count);
        let original = self.grid.loaded;
        for (path, Staged { target, edit, crlf }) in plan.staged {
            let index = match target {
                Target::Existing(id) => {
                    let (group, index) = (0..self.grid.len())
                        .find_map(|group| {
                            self.group(group)
                                .0
                                .iter()
                                .position(|t| t.view_id == id)
                                .map(|index| (group, index))
                        })
                        .expect("a validated target cannot be deleted by a later operation");
                    self.mount(group);
                    index
                }
                Target::Closed(mut tab) => {
                    self.mount(original);
                    tab.title = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    tab.modified_time = fs::metadata(&path).and_then(|m| m.modified()).ok();
                    tab.path = Some(path);
                    self.tabs.push(*tab);
                    self.tabs.len() - 1
                }
            };
            let (tabs, others) = (&mut self.tabs, self.grid.other_tabs_mut());
            let (before, rest) = tabs.split_at_mut(index);
            let (tab, after) = rest.split_first_mut().expect("validated workspace edit");
            edit.apply(tab, crlf);
            group.push(tab.history.clone());
            for peer in before.iter_mut().chain(after).chain(others) {
                if tab.same_document(peer) {
                    tab.update_copy(peer);
                }
            }
        }
        self.mount(original);
        if count > 1 {
            history::group_edits(&group);
            self.notify(format!("Applied changes to {count} files."));
        }
        if count > 0 || !plan.tree.actions.is_empty() {
            self.last_edit_at = Some(std::time::Instant::now());
            self.suggest.close();
            self.snippet_tabstops.clear();
            self.search.invalidate();
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::file_uri;

    fn fixture() -> (tempfile::TempDir, workspace::Scope) {
        let home = tempfile::tempdir().unwrap();
        let mut scope = workspace::Scope::default();
        scope.add(home.path(), None).unwrap();
        (home, scope)
    }
    fn text(path: &Path, start: usize, end: usize, text: &str) -> Value {
        json!({"textDocument":{"uri":file_uri(path),"version":null},
            "edits":[{"range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},"newText":text}]})
    }
    fn server(changes: Value) -> Edit {
        Edit::server(&json!({"documentChanges":changes})).unwrap()
    }
    fn stage(scope: &workspace::Scope, edit: &Edit) -> Checked<Plan> {
        Plan::prepare(scope, std::iter::empty(), edit, |_, _| false)
    }

    #[test]
    fn file_then_text_then_folder_move_then_text_share_one_undo() {
        let (_home, scope) = fixture();
        let old = scope.main_path().join("mod/old #.txt");
        let at = scope.main_path().join("new/nested");
        let file = at.join("old #.txt");
        let batch = server(json!([
            {"kind":"create","uri":file_uri(&old)},
            text(&old,0,0,"🦀 project"),
            {"kind":"rename","oldUri":file_uri(old.parent().unwrap()),"newUri":file_uri(&at)},
            text(&file,3,10,"module"),
        ]));
        let plan = stage(&scope, &batch).unwrap();
        assert!(!old.exists() && !file.exists());
        assert_eq!(plan.staged[&file].edit.text, "🦀 module");
        assert!(plan.tree.commit(&scope).unwrap().is_empty());
        assert!(!old.exists());
        assert!(fs::read(&file).unwrap().is_empty());
        let mut tab = EditorTab::file(file);
        for (_, staged) in plan.staged {
            staged.edit.apply(&mut tab, staged.crlf);
        }
        assert_eq!(tab.content, "🦀 module");
        assert!(tab.undo_edit(false));
        assert!(tab.content.is_empty());
        assert!(tab.undo_edit(true));
        assert_eq!(tab.content, "🦀 module");
    }

    #[test]
    fn a_bad_last_range_does_not_create_or_move_anything() {
        let (_home, scope) = fixture();
        let dir = scope.main_path();
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        fs::write(&a, "value").unwrap();
        let batch = server(json!([
            {"kind":"create","uri":file_uri(&b)},
            {"kind":"rename","oldUri":file_uri(&a),"newUri":file_uri(&c)},
            text(&c,0,99,"x"),
        ]));
        assert!(stage(&scope, &batch).is_err());
        assert_eq!(fs::read_to_string(a).unwrap(), "value");
        assert!(!b.exists() && !c.exists());
    }

    #[test]
    fn protect_unsaved_views_across_renames_and_refuse_stale_versions() {
        let (_home, scope) = fixture();
        let (a, b) = (scope.main_path().join("a"), scope.main_path().join("b"));
        fs::write(&a, "saved").unwrap();
        let mut tab = EditorTab::file(a.clone());
        tab.content = "changed".into();
        let rename = json!({"kind":"rename","oldUri":file_uri(&a),"newUri":file_uri(&b)});
        let plan = Plan::prepare(
            &scope,
            [&tab].into_iter(),
            &server(json!([rename, text(&b, 0, 7, "preserved")])),
            |_, _| false,
        )
        .unwrap();
        assert!(matches!(plan.staged[&b].target,Target::Existing(id) if id==tab.view_id));
        let remove = json!({"kind":"delete","uri":file_uri(&b)});
        let replace = json!({"kind":"create","uri":file_uri(&b),"options":{"overwrite":true}});
        let mut stale = text(&b, 0, 7, "conflict");
        stale["textDocument"]["version"] = 12.into();
        for op in [remove, replace, stale] {
            assert!(
                Plan::prepare(
                    &scope,
                    [&tab].into_iter(),
                    &server(json!([rename, op])),
                    |_, _| false
                )
                .is_err()
            );
        }
        assert_eq!(tab.content, "changed");
        assert_eq!(fs::read_to_string(a).unwrap(), "saved");
    }

    #[test]
    fn extension_contents_eol_and_confirmation_are_retained() {
        let (_home, scope) = fixture();
        let file = scope.main_path().join("a.txt");
        let edit=Edit::extension(&json!({"entries":[
            {"kind":"create","file":file,"options":{"contents":"QQpC"}},
            {"file":file,"operations":[{"kind":"eol","eol":2,"metadata":{"label":"Switch endings","needsConfirmation":true}}]}
        ]})).unwrap();
        let plan = stage(&scope, &edit).unwrap();
        assert!(
            plan.review(&scope, &edit)
                .unwrap()
                .contains("Switch endings")
        );
        assert_eq!(plan.staged[&file].edit.text, "A\nB");
        assert_eq!(plan.staged[&file].crlf, Some(true));
        assert!(!file.exists());
        assert!(plan.tree.commit(&scope).unwrap().is_empty());
        assert_eq!(fs::read(file).unwrap(), b"A\nB");
    }

    #[test]
    fn extension_can_edit_an_existing_untitled_editor_only() {
        let (_home, scope) = fixture();
        let tab = EditorTab::untitled(3);
        let edit=Edit::extension(&json!({"entries":[{"file":"untitled:Untitled-3",
            "operations":[{"kind":"insert","position":{"line":0,"character":0},"value":"draft"}]}]})).unwrap();
        assert!(stage(&scope, &edit).is_err());
        let plan = Plan::prepare(&scope, [&tab].into_iter(), &edit, |_, _| false).unwrap();
        assert_eq!(plan.staged.values().next().unwrap().edit.text, "draft");
    }
}
