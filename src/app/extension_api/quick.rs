//! An extension can keep the same picker open and update it after every
//! keystroke. Native row indices always refer to the unfiltered item array.
use super::*;
use std::collections::BTreeSet;
mod view;

#[derive(Default)]
pub(in crate::app) struct Quick {
    pub(in crate::app) owner: String,
    id: u64,
    version: u64,
    pick: bool,
    options: Value,
    value: String,
    active: Option<usize>,
    selected: BTreeSet<usize>,
    rows: Vec<Row>,
    height: f32,
    scroll: f32,
    reveal: bool,
    select_text: bool,
    first: bool,
    list_focus: bool,
    changed: bool,
    restore_editor: bool,
}
struct Row {
    item: usize,
    group: Option<usize>,
    y: f32,
    height: f32,
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn index(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| n.try_into().ok())
}

impl Quick {
    fn matches(&self, owner: &str, id: u64) -> bool {
        self.owner == owner && self.id == id
    }
    fn many(&self) -> bool {
        self.options["canSelectMany"] == true
    }
    fn enabled(&self) -> bool {
        self.options["enabled"] != false
    }
    fn validation(&self) -> (&str, u64) {
        let message = &self.options["validationMessage"];
        let text = message
            .as_str()
            .unwrap_or_else(|| string(&message["message"]));
        (text, message["severity"].as_u64().unwrap_or(3))
    }
    fn apply(&mut self, event: &Value) {
        let version = event["version"].as_u64().unwrap_or(0);
        if version < self.version {
            return;
        }
        self.version = version;
        let Some(data) = event["data"].as_object() else {
            return;
        };
        if let Some(value) = data.get("value") {
            self.value = string(value).to_string();
        }
        self.select_text |= data.contains_key("value") || data.contains_key("valueSelection");
        if data.contains_key("items") {
            if self.options["keepScrollPosition"] != true {
                self.scroll = 0.;
            }
            self.active = None;
            self.selected.clear();
        }
        if let Some(indices) = data.get("selectedItems") {
            self.selected = array(indices).iter().filter_map(index).collect();
        }
        if let Some(indices) = data.get("activeItems") {
            self.active = array(indices).first().and_then(index);
        }
        if !self.options.is_object() {
            self.options = json!({});
        }
        for (key, value) in data {
            if key != "value" {
                self.options[key] = value.clone();
            }
        }
        if self.pick
            && [
                "items",
                "value",
                "activeItems",
                "canSelectMany",
                "matchOnDetail",
                "matchOnDescription",
            ]
            .iter()
            .any(|key| data.contains_key(*key))
        {
            self.filter();
        }
    }
    fn filter(&mut self) {
        let items = array(&self.options["items"]);
        let query = self.value.trim().to_lowercase();
        let mut group = None;
        let mut found = vec![];
        let description = self.options["matchOnDescription"] == true;
        let detail = self.options["matchOnDetail"] == true;
        for (i, item) in items.iter().enumerate() {
            if item["separator"] == true {
                group = Some(i);
                continue;
            }
            let label = string(&item["label"]);
            let score = if query.is_empty() {
                Some(0)
            } else {
                picker::command_score(&query, &codicon_markup(label))
                    .or_else(|| {
                        description
                            .then(|| picker::command_score(&query, string(&item["description"])))
                            .flatten()
                            .map(|s| s + 400)
                    })
                    .or_else(|| {
                        detail
                            .then(|| picker::command_score(&query, string(&item["detail"])))
                            .flatten()
                            .map(|s| s + 800)
                    })
                    .or_else(|| (item["alwaysShow"] == true).then_some(usize::MAX))
            };
            if let Some(score) = score {
                found.push((score, i, group));
            }
            group = None;
        }
        if !query.is_empty() {
            found.sort_by_key(|entry| entry.0);
        }
        self.height = 0.;
        self.rows = found
            .into_iter()
            .map(|(_, item, group)| {
                let height = if string(&items[item]["detail"]).is_empty() {
                    22.
                } else {
                    44.
                };
                let y = self.height;
                self.height += height;
                Row {
                    item,
                    group,
                    y,
                    height,
                }
            })
            .collect();
        self.selected
            .retain(|&i| items.get(i).is_some_and(|v| v["separator"] != true));
        if self
            .active
            .is_none_or(|i| !self.rows.iter().any(|row| row.item == i))
        {
            let active = if self.many() && !self.list_focus {
                None
            } else {
                self.rows.first().map(|r| r.item)
            };
            self.set_active(active);
        }
    }

    fn set_active(&mut self, next: Option<usize>) {
        if next != self.active {
            self.active = next;
            self.changed = true;
            self.reveal = true;
        }
    }
    fn navigate(&mut self, key: Key, page: usize) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        self.list_focus = true;
        let current = self.rows.iter().position(|r| Some(r.item) == self.active);
        let to = match key {
            Key::Home => 0,
            Key::End => n - 1,
            Key::PageDown => (current.unwrap_or(0) + page).min(n - 1),
            Key::PageUp => current.unwrap_or(n - 1).saturating_sub(page),
            Key::ArrowUp => current.map_or(n - 1, |i| (i + n - 1) % n),
            _ => current.map_or(0, |i| (i + 1) % n),
        };
        self.set_active(Some(self.rows[to].item));
    }
    fn toggle(&mut self, item: usize) {
        if !self.selected.insert(item) {
            self.selected.remove(&item);
        }
        self.list_focus = true;
        self.set_active(Some(item));
    }
    fn toggle_all(&mut self) {
        let clear = self.rows.iter().all(|r| self.selected.contains(&r.item));
        for r in &self.rows {
            if clear {
                self.selected.remove(&r.item);
            } else {
                self.selected.insert(r.item);
            }
        }
    }
    fn send(&self, app: &mut VSCodeClone, action: &str, mut payload: Value) {
        payload["type"] = "quickEvent".into();
        payload["id"] = self.id.into();
        payload["version"] = self.version.into();
        payload["action"] = action.into();
        app.extension_host.send_to(&self.owner, &payload);
    }
    fn close(&self, app: &mut VSCodeClone, ctx: &egui::Context, notify: bool) {
        if notify {
            self.send(app, "hide", json!({}));
        }
        ctx.memory_mut(|m| m.stop_text_input());
        if self.restore_editor {
            app.editor_focus_request = true;
        }
        ctx.request_repaint();
    }
}

impl VSCodeClone {
    pub(in crate::app) fn extension_quick_event(
        &mut self,
        ctx: &egui::Context,
        owner: &str,
        event: &Value,
    ) {
        let Some(id) = event["id"].as_u64() else {
            return;
        };
        if !self.workspace_trusted {
            return;
        }
        match string(&event["action"]) {
            "show" => {
                if let Some(previous) = self.extension_quick.take() {
                    previous.close(self, ctx, true);
                }
                if self.command_palette {
                    self.dismiss_picker(ctx, true);
                }
                self.suggest.close();
                let mut q = Quick {
                    id,
                    owner: owner.to_owned(),
                    pick: event["pick"] == true,
                    first: true,
                    restore_editor: self.editor_focused || self.editor_focus_request,
                    ..Default::default()
                };
                q.apply(event);
                self.editor_focused = false;
                self.editor_focus_request = false;
                self.extension_quick = Some(q);
                self.mark_popup_open(ctx);
                ctx.memory_mut(|m| m.stop_text_input());
            }
            "update"
                if let Some(q) = self
                    .extension_quick
                    .as_mut()
                    .filter(|q| q.matches(owner, id)) =>
            {
                q.apply(event)
            }
            "hide"
                if self
                    .extension_quick
                    .as_ref()
                    .is_some_and(|q| q.matches(owner, id)) =>
            {
                if let Some(q) = self.extension_quick.take() {
                    q.close(self, ctx, false);
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }
    pub(in crate::app) fn draw_extension_quick(&mut self, ui: &mut Ui, root: Rect) {
        let Some(mut q) = self.extension_quick.take() else {
            return;
        };
        if !self.workspace_trusted || !self.extension_host.is_running(&q.owner) {
            q.close(self, ui.ctx(), false);
        } else if q.draw(self, ui, root) {
            self.extension_quick = Some(q);
        } else {
            q.close(self, ui.ctx(), true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picker() -> Quick {
        let mut q = Quick {
            pick: true,
            ..Default::default()
        };
        q.apply(&json!({"version":2,"data":{"items":[
            {"label":"First","separator":true},{"label":"$(file) Alpha","detail":"Info"},
            {"label":"Beta","description":"beta.js"},{"label":"Heading","separator":true},
            {"label":"Other","alwaysShow":true}],"matchOnDescription":true}}));
        q
    }
    #[test]
    fn filter_and_page_navigation_use_original_indices() {
        let mut q = picker();
        assert_eq!(q.rows.len(), 3);
        assert_eq!(q.rows[0].group, Some(0));
        assert_eq!(q.height, 88.);
        assert_eq!(q.active, Some(1));
        q.navigate(Key::ArrowUp, 2);
        assert_eq!(q.active, Some(4));
        q.set_active(Some(1));
        q.value = ".js".into();
        q.filter();
        assert_eq!(q.active, Some(2));
        assert_eq!(q.rows.len(), 2);
        assert_eq!(q.rows[1].group, Some(3));
        q.apply(&json!({"version":1,"data":{"items":[]}}));
        assert_eq!(q.rows.len(), 2);
    }
    #[test]
    fn select_all_only_touches_filtered_choices() {
        let mut q = picker();
        q.apply(
            &json!({"version":2,"data":{"canSelectMany":true,"selectedItems":[0,1],"value":".js"}}),
        );
        q.toggle_all();
        assert_eq!(q.selected, BTreeSet::from([1, 2, 4]));
        q.toggle_all();
        assert_eq!(q.selected, BTreeSet::from([1]));
    }
}
