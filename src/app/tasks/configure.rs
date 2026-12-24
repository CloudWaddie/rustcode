//! Configure a task by patching just its JSONC properties. Never replace a
//! dirty tasks editor or apply a stale selection to a different task.
use super::*;
use preferences::{as_input, parse_document};

const EMPTY: &str = "{\n    \"version\": \"2.0.0\",\n    \"tasks\": []\n}\n";

pub(super) fn patch(raw: &str, task: &Task, group: Option<&str>) -> Result<String, String> {
    let doc = parse_document(raw)?;
    let obj = doc
        .object_value_or_create()
        .ok_or("Expected a JSON object.")?;
    let obj = if task.file.extension().is_some_and(|s| s == "code-workspace") {
        obj.object_value_or_create("tasks")
            .ok_or("Expected a workspace tasks object.")?
    } else {
        obj
    };
    let array = obj
        .array_value_or_create("tasks")
        .ok_or("Expected a tasks array.")?;
    let row = if let Some(i) = task.index {
        let item = array
            .elements()
            .get(i)
            .and_then(|item| item.as_object())
            .ok_or("Task no longer exists.")?;
        if item.to_serde_value().as_ref() != Some(&task.definition) {
            return Err("The task changed. Choose it again.".into());
        }
        item
    } else {
        let mut value = task.definition.clone();
        value["label"] = task.label.clone().into();
        if !task.detail.is_empty() {
            value["detail"] = task.detail.clone().into();
        }
        if list(&obj.to_serde_value().unwrap_or_default()["tasks"])
            .any(|v| v["label"] == task.label)
        {
            return Err("A task with this name already exists. Choose it again.".into());
        }
        array
            .append(as_input(&value))
            .as_object()
            .ok_or("Could not add task.")?
    };
    if let Some(group) = group {
        for node in array.elements() {
            let Some(task) = node.as_object() else {
                continue;
            };
            let Some(existing) = task.object_value("group") else {
                continue;
            };
            if let Some(v) = existing.to_serde_value()
                && v["kind"] == group
                && v["isDefault"] == true
                && let Some(prop) = existing.get("isDefault")
            {
                prop.set_value(as_input(&json!(false)));
            }
        }
        let set = |obj: &jsonc_parser::cst::CstObject, key: &str, value: Value| {
            if let Some(prop) = obj.get(key) {
                prop.set_value(as_input(&value));
            } else {
                obj.append(key, as_input(&value));
            }
        };
        let config = row.object_value_or_set("group");
        set(&config, "kind", json!(group));
        set(&config, "isDefault", json!(true));
    }
    let mut result = doc.to_string();
    if raw.starts_with('\u{feff}') {
        result.insert(0, '\u{feff}');
    }
    parse_document(&result)?;
    Ok(result)
}

impl VSCodeClone {
    pub(super) fn open_task_config(&mut self) {
        let folder = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| t.path.as_deref())
            .and_then(|p| self.scope.root(p));
        let path = if self.scope.is_empty() {
            let Some(dir) = config_dir() else {
                self.notify("User settings directory unavailable.");
                return;
            };
            dir.join("tasks.json")
        } else {
            folder.unwrap_or(&self.workspace).join(".vscode/tasks.json")
        };
        if !path.exists() {
            use std::io::Write;
            let result = fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| fs::File::create_new(&path))
                .and_then(|mut f| f.write_all(EMPTY.as_bytes()));
            if let Err(e) = result {
                self.notify(format!("Cannot create tasks.json. {e}"));
                return;
            }
            self.refresh_files();
        }
        self.open_file(path);
    }
    pub(super) fn configure_task(
        &mut self,
        task: &Task,
        group: Option<&str>,
    ) -> Result<(), String> {
        if !self.workspace_trusted {
            return Err("Trust this workspace to configure tasks.".into());
        }
        let file = &task.file;
        if self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .any(|t| t.path.as_ref() == Some(file) && t.dirty())
        {
            return Err("Save your changes in the task configuration before updating it.".into());
        }
        if task.index.is_none() || group.is_some() {
            let base = match fs::read_to_string(file) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => EMPTY.into(),
                Err(e) => return Err(e.to_string()),
            };
            let new = patch(&base, task, group)?;
            crate::storage::write_private(file, new.as_bytes()).map_err(|e| e.to_string())?;
            if let Some(time) = fs::metadata(file).ok().and_then(|m| m.modified().ok()) {
                for tab in self
                    .tabs
                    .iter_mut()
                    .chain(self.grid.other_tabs_mut())
                    .filter(|t| t.path.as_ref() == Some(file))
                {
                    tab.refresh_if_clean(time);
                }
            }
            self.refresh_files();
        }
        self.open_file(file.clone());
        if let Some(tab) = self.tabs.get(self.active_tab)
            && let Some(line) = tab.content.lines().position(|s| s.contains(&task.label))
        {
            self.goto_address(super::super::picker::Address::new((line + 1) as i64, 1));
        }
        Ok(())
    }
}
