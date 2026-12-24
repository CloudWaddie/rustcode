//! Translate extension messages without treating display labels as identities.
//! Two sibling suites may both have a test called "can save".
use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Clone)]
pub(super) struct Profile {
    pub key: u64,
    pub kind: u8,
    pub label: String,
    pub tag: Option<String>,
    pub preferred: bool,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Entry {
    ids: Vec<String>,
    label: String,
    description: Option<String>,
    file: Option<PathBuf>,
    line: Option<usize>,
    column: Option<usize>,
    end: Option<usize>,
    busy: bool,
    resolve: bool,
    tags: Vec<String>,
    error: String,
}
pub(super) struct Controller {
    pub items: Vec<Item>,
    pub profiles: Vec<Profile>,
    pub label: String,
}
impl Controller {
    pub fn profile(&self, kind: u8, cases: &[Item]) -> Option<&Profile> {
        self.profiles
            .iter()
            .filter(|profile| {
                profile.kind == kind
                    && profile
                        .tag
                        .as_ref()
                        .is_none_or(|tag| cases.iter().all(|i| i.tags.contains(tag)))
            })
            .max_by_key(|p| p.preferred)
    }
    fn read(source: &Source, data: &Value) -> Self {
        let mut items: Vec<Item> = Vec::new();
        let mut index: HashMap<Id, usize> = HashMap::new();
        for value in data["items"].as_array().into_iter().flatten() {
            let Ok(entry) = Entry::deserialize(value) else {
                continue;
            };
            if entry.ids.is_empty() {
                continue;
            }
            let id = Id {
                source: source.clone(),
                ids: entry.ids,
            };
            let parent = id.parent().and_then(|p| index.get(&p)).copied();
            let file = entry
                .file
                .or_else(|| parent.and_then(|n| items[n].file.clone()));
            let mut item = Item::new(id, entry.label, file);
            if let Some(n) = parent {
                items[n].branch = true;
                items[n].lazy = false;
            }
            item.tags = entry.tags;
            item.line = entry.line;
            item.column = entry.column.unwrap_or_default();
            item.end = entry.end.or(entry.line).unwrap_or_default();
            item.description = if !entry.error.is_empty() {
                entry.error
            } else if entry.busy {
                "Loading…".into()
            } else {
                entry.description.unwrap_or_default()
            };
            item.lazy = entry.resolve;
            item.branch = entry.resolve;
            index.insert(item.id.clone(), items.len());
            items.push(item);
        }
        let label = data["label"].as_str().unwrap_or(source.label()).into();
        let profiles = Vec::deserialize(&data["profiles"]).unwrap_or_default();
        Self {
            items,
            profiles,
            label,
        }
    }
}

impl VSCodeClone {
    pub(super) fn request_tests(&mut self, source: &Source, action: &str, ids: Option<&[String]>) {
        if !self.workspace_trusted {
            return;
        }
        if let Source::Extension(extension, controller) = source {
            self.extension_host.send_to(
                extension,
                &json!({"type":"testRequest","controller":controller,"action":action,"ids":ids}),
            );
        }
    }
    pub(super) fn start_profile(
        &mut self,
        id: u64,
        source: &Source,
        all: bool,
        cases: &[Item],
        kind: u8,
    ) -> bool {
        let Source::Extension(extension, controller) = source else {
            return false;
        };
        let Some(profile) = self
            .testing
            .providers
            .get(source)
            .and_then(|p| p.profile(kind, cases))
        else {
            self.test_update(
                id,
                Update::Error(format!("No matching test profile for {}.", source.label())),
            );
            return false;
        };
        let include = (!all).then(|| cases.iter().map(|i| &i.id.ids).collect::<Vec<_>>());
        self.extension_host.send_to(extension,&json!({
            "type":"testRequest","controller":controller,"action":"run","request":id,"profile":profile.key,"include":include
        }));
        true
    }
    pub(in crate::app) fn test_event(&mut self, extension: &str, data: &Value) {
        if !self.workspace_trusted {
            return;
        }
        let source = Source::Extension(
            extension.into(),
            data["controller"].as_str().unwrap_or_default().into(),
        );
        match data["type"].as_str() {
            Some("testTree") => {
                if data["disposed"] == true {
                    self.testing.providers.remove(&source);
                    self.end_providers(|p| p == &source);
                } else {
                    let controller = Controller::read(&source, data);
                    self.testing.providers.insert(source, controller);
                }
                self.testing.rebuild();
            }
            Some("testInvalidated") => {
                let items = Vec::<Vec<String>>::deserialize(&data["items"]).ok();
                self.testing.latest.retain(|id, _| {
                    id.source != source
                        || items
                            .as_ref()
                            .is_some_and(|items| !items.iter().any(|p| id.ids.starts_with(p)))
                });
                self.testing.aggregate();
            }
            Some("hostExited") => {
                let exited = |p: &Source| matches!(p,Source::Extension(id,_) if id==extension);
                self.testing.providers.retain(|src, _| !exited(src));
                self.end_providers(exited);
                self.testing.rebuild();
            }
            Some("testEvent") => {
                let output = || {
                    data["output"]
                        .as_str()
                        .unwrap_or_default()
                        .replace("\r\n", "\n")
                };
                let status = data["status"].as_str().unwrap_or_default();
                let Some(request) = data["request"].as_u64() else {
                    if status == "error" {
                        self.notify(output());
                    }
                    return;
                };
                if self.testing.requests.get(&request) != Some(&source) {
                    return;
                }
                let id = Vec::deserialize(&data["ids"])
                    .ok()
                    .map(|ids| Id { source, ids });
                let update = match status {
                    "end" => Update::End,
                    "output" => Update::Output(id, output()),
                    "error" => Update::Error(output()),
                    s => {
                        let Some(id) = id else {
                            return;
                        };
                        let state = match s {
                            "queued" => Status::Queued,
                            "running" => Status::Running,
                            "failed" => Status::Failed,
                            "passed" => Status::Passed,
                            "skipped" => Status::Skipped,
                            "errored" => Status::Errored,
                            _ => return,
                        };
                        let messages = Vec::deserialize(&data["messages"]).unwrap_or_default();
                        Update::Status(id, state, data["duration"].as_f64(), messages)
                    }
                };
                self.test_update(request, update);
            }
            _ => {}
        }
    }
    fn end_providers(&mut self, exited: impl Fn(&Source) -> bool) {
        let requests: Vec<_> = self
            .testing
            .requests
            .iter()
            .filter_map(|(n, source)| exited(source).then_some(*n))
            .collect();
        for n in requests {
            self.test_update(n, Update::Error("The test provider disconnected.".into()));
            self.test_update(n, Update::End);
        }
    }
}
