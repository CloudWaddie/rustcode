//! Immutable document snapshots seed new extension processes. Subsequent
//! messages send text only for changed files, including inactive editors.
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub struct Model {
    documents: BTreeMap<String, Value>,
    editors: Value,
    active: Option<u64>,
    sequence: u64,
}

impl Model {
    pub fn get(&self, file: &str) -> Option<&Value> {
        self.documents.get(file)
    }
    #[cfg(test)]
    pub fn version(&self, file: &str) -> Option<u64> {
        self.get(file)?.get("version")?.as_u64()
    }
    pub fn current(&self, file: &str, version: u64, text: &str) -> bool {
        self.get(file)
            .is_some_and(|old| old["version"] == version && old["text"].as_str() == Some(text))
    }
    pub fn update(
        &mut self,
        present: HashSet<String>,
        mut changes: Vec<Value>,
        editors: Value,
        active: Option<u64>,
    ) -> Option<Value> {
        let mut closed = Vec::new();
        self.documents.retain(|file, _| {
            if present.contains(file) {
                return true;
            }
            closed.push(file.clone());
            false
        });
        if closed.is_empty()
            && changes.is_empty()
            && self.editors == editors
            && self.active == active
        {
            return None;
        }
        for change in &mut changes {
            let file = change["file"].as_str().unwrap().to_owned();
            let prior = self.documents.get(&file);
            let version = if let Some(prior) = prior.filter(|p| {
                p["text"] == change["text"]
                    && p["eol"] == change["eol"]
                    && p["language"] == change["language"]
            }) {
                prior["version"].as_u64().unwrap()
            } else {
                self.sequence += 1;
                self.sequence
            };
            change["version"] = json!(version);
            self.documents.insert(file, change.clone());
        }
        self.editors = editors;
        self.active = active;
        Some(
            json!({"type":"editorState","closed":closed,"documents":changes,"editors":self.editors,"active":self.active}),
        )
    }
    pub fn snapshot(&self) -> Value {
        json!({"documents":self.documents.values().collect::<Vec<_>>(),"editors":self.editors,"active":self.active})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selections_do_not_resend_text_or_invalidate_previous_edits() {
        let mut model = Model::default();
        let doc = json!({"file":"x","text":"a","dirty":true,"eol":2,"language":"python"});
        let present = || HashSet::from(["x".into()]);
        let opened = model
            .update(present(), vec![doc.clone()], json!([{"view":1}]), Some(1))
            .unwrap();
        let version = opened["documents"][0]["version"].as_u64().unwrap();
        let changed = model
            .update(present(), vec![], json!([{"view":1,"line":3}]), Some(1))
            .unwrap();
        assert_eq!(changed["documents"], json!([]));
        assert!(model.current("x", version, "a"));
        let mut saved = doc.clone();
        saved["dirty"] = json!(false);
        model.update(present(), vec![saved], json!([]), None);
        assert_eq!(model.version("x"), Some(version));
        assert!(model.update(present(), vec![], json!([]), None).is_none());
        assert_eq!(model.snapshot()["documents"][0]["text"], "a");
        let mut edited = doc;
        edited["text"] = json!("b");
        model.update(present(), vec![edited], json!([]), None);
        assert!(!model.current("x", version, "a"));
        assert_eq!(
            model
                .update(HashSet::new(), vec![], json!([]), None)
                .unwrap()["closed"],
            json!(["x"])
        );
    }
}
