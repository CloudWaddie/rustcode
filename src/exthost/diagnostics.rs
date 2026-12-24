//! Mirror diagnostics between processes and keep extension collections
//! independent even when their names or local numeric IDs coincide.
use super::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

type Key = (String, u64, PathBuf);
type Problem = (usize, usize, usize, usize, String, u64);
const LSP: &str = "@language-service";

#[derive(Default)]
pub struct Diagnostics(BTreeMap<Key, Value>);

fn message(owner: &str, id: u64, path: &Path, items: Value) -> Value {
    json!({"type":"diagnosticChange","owner":owner,"id":id,"file":path,"diagnostics":items})
}
fn problem(d: &Value) -> Option<Problem> {
    let start = &d["range"]["start"];
    let end = &d["range"]["end"];
    let coord = |v: &Value| v.as_u64().map(|n| n.min(u32::MAX as u64) as usize);
    Some((
        coord(&start["line"])?,
        coord(&start["character"])?,
        coord(&end["line"])?,
        coord(&end["character"])?,
        d["message"].as_str()?.to_owned(),
        d["severity"].as_u64().unwrap_or(0).min(3) + 1,
    ))
}
impl Diagnostics {
    pub fn snapshot(&self, subscriber: &str) -> Vec<&Value> {
        self.0
            .iter()
            .filter(|((owner, _, _), _)| owner != subscriber)
            .map(|(_, event)| event)
            .collect()
    }
    // Keep code, data, source and relatedInformation for servers that use
    // the diagnostic payload to generate their fixes.
    pub fn server_problems(&self, path: &Path) -> impl Iterator<Item = &Value> {
        self.0
            .get(&(LSP.into(), 0, path.to_owned()))
            .and_then(|e| e["diagnostics"].as_array())
            .into_iter()
            .flatten()
    }
    pub fn extension_problems(&self, path: &Path) -> Vec<Problem> {
        self.0
            .iter()
            .filter(|((owner, _, file), _)| owner != LSP && file == path)
            .flat_map(|(_, event)| {
                event["diagnostics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(problem)
            })
            .collect()
    }
    fn update(&mut self, owner: &str, id: u64, path: &Path, items: Value) -> Option<Value> {
        let key = (owner.to_owned(), id, path.into());
        if items.as_array().is_none_or(Vec::is_empty) {
            return self
                .0
                .remove(&key)
                .map(|_| message(owner, id, path, json!([])));
        }
        if self
            .0
            .get(&key)
            .is_some_and(|old| old["diagnostics"] == items)
        {
            return None;
        }
        let event = message(owner, id, path, items);
        self.0.insert(key, event.clone());
        Some(event)
    }
    fn remove(&mut self, owner: &str, id: Option<u64>) -> Vec<(PathBuf, Value)> {
        let mut changes = Vec::new();
        self.0.retain(|(key, collection, path), _| {
            if key != owner || id.is_some_and(|id| id != *collection) {
                return true;
            }
            changes.push((path.clone(), message(key, *collection, path, json!([]))));
            false
        });
        changes
    }
}

impl ExtensionHostManager {
    fn publish_diagnostic_change(&self, owner: &str, event: Value) {
        let line = event.to_string();
        for (id, host) in &self.hosts {
            if id != owner {
                let _ = host.input.try_send(line.clone());
            }
        }
    }
    pub fn set_diagnostics(&mut self, owner: &str, id: u64, path: &Path, items: Value) {
        if let Some(event) = self.diagnostics.update(owner, id, path, items) {
            self.publish_diagnostic_change(owner, event)
        }
    }
    pub fn clear_diagnostics(&mut self, owner: &str, id: Option<u64>) -> Vec<PathBuf> {
        self.diagnostics
            .remove(owner, id)
            .into_iter()
            .map(|(file, event)| {
                self.publish_diagnostic_change(owner, event);
                file
            })
            .collect()
    }
    pub fn lsp_diagnostics(&mut self, path: &Path, items: &Value) {
        let mut values = Vec::new();
        for item in items.as_array().into_iter().flatten().take(10000) {
            if problem(item).is_none() {
                continue;
            }
            let mut item = item.clone();
            item["severity"] = json!(item["severity"].as_u64().unwrap_or(2).clamp(1, 4) - 1);
            values.push(item);
        }
        self.set_diagnostics(LSP, 0, path, Value::Array(values));
    }
    pub fn clear_lsp_diagnostics(&mut self) {
        self.clear_diagnostics(LSP, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostics_are_scoped_by_host_and_collection() {
        let mut all = Diagnostics::default();
        let file = Path::new("example.ts");
        let problem = json!([{"range":{"start":{"line":2,"character":3},"end":{"line":2,"character":5}},"message":"hint","severity":3}]);
        for (key, id) in [("a", 1), ("b", 1), ("b", 2), (LSP, 0)] {
            assert!(all.update(key, id, file, problem.clone()).is_some());
            assert!(all.update(key, id, file, problem.clone()).is_none());
        }
        assert_eq!(all.extension_problems(file).len(), 3);
        assert_eq!(all.snapshot("b").len(), 2);
        assert_eq!(all.remove("b", Some(1)).len(), 1);
        assert_eq!(all.extension_problems(file).len(), 2);
        all.remove("a", None);
        assert_eq!(
            all.extension_problems(file),
            [(2, 3, 2, 5, "hint".into(), 4)]
        );
    }
}
