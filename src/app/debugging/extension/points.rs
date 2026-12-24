//! Breakpoint ids survive source edits. The workbench owns positions and
//! conditions; extra DAP attributes stay attached to the original point.
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Key {
    File(PathBuf, usize),
    Function(String),
}
impl Key {
    fn decode(bp: &Value) -> Option<Self> {
        if let Some(name) = bp["name"].as_str().filter(|s| !s.is_empty()) {
            return Some(Self::Function(name.into()));
        }
        let file = PathBuf::from(bp["path"].as_str()?);
        let line = usize::try_from(bp["line"].as_u64()?).ok()?;
        if !file.is_absolute() || line == 0 {
            return None;
        }
        Some(Self::File(file, line))
    }
}
#[derive(Default)]
pub(super) struct Points {
    entries: BTreeMap<Key, Value>,
    verified: HashMap<String, Value>,
    stamp: Option<u64>,
    counter: u64,
}
impl Points {
    pub(super) fn clear_protocol(&mut self) {
        self.verified.clear();
    }
    pub(super) fn protocol(&self, id: &str) -> Value {
        self.verified.get(id).cloned().unwrap_or_default()
    }
    fn id(&mut self) -> String {
        self.counter += 1;
        format!("breakpoint-{}", self.counter)
    }
}
impl VSCodeClone {
    pub(super) fn apply_debug_points(&mut self, msg: &Value) {
        let mut functions = false;
        if msg["action"] == "add" {
            for item in msg["items"].as_array().into_iter().flatten().take(10000) {
                let Some(key) = Key::decode(item) else {
                    continue;
                };
                let Some(id) = item["id"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                if self
                    .debugger
                    .api
                    .points
                    .entries
                    .values()
                    .any(|point| point["id"] == id)
                {
                    continue;
                }
                self.debugger
                    .api
                    .points
                    .entries
                    .insert(key.clone(), item.clone());
                match key {
                    Key::File(file, line) => {
                        self.breakpoints
                            .entry(file.clone())
                            .or_default()
                            .insert(line);
                        if item["enabled"] == false {
                            self.disabled_breakpoints
                                .entry(file.clone())
                                .or_default()
                                .insert(line);
                        } else if let Some(lines) = self.disabled_breakpoints.get_mut(&file) {
                            lines.remove(&line);
                        }
                        if let Some(condition) =
                            item["condition"].as_str().filter(|s| !s.is_empty())
                        {
                            self.breakpoint_conditions
                                .entry(file.clone())
                                .or_default()
                                .insert(line, condition.into());
                        } else if let Some(conds) = self.breakpoint_conditions.get_mut(&file) {
                            conds.remove(&line);
                        }
                        self.refresh_breakpoint(&file, line);
                    }
                    Key::Function(name) => {
                        if !self.function_breakpoints.contains(&name) {
                            self.function_breakpoints.push(name.clone());
                        }
                        if let Some(client) = &mut self.debug_client
                            && item["enabled"] != false
                        {
                            client.insert_function_breakpoint(&name);
                        }
                        functions = true;
                    }
                }
            }
        } else {
            let ids = msg["ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<HashSet<_>>();
            let entries = &self.debugger.api.points.entries;
            let removed = entries
                .iter()
                .filter(|(_, bp)| ids.contains(text(&bp["id"])))
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>();
            for key in removed {
                self.debugger.api.points.entries.remove(&key);
                match key {
                    Key::File(file, line) => {
                        if self
                            .breakpoints
                            .get(&file)
                            .is_some_and(|lines| lines.contains(&line))
                        {
                            self.set_breakpoint_state(file, line);
                        }
                    }
                    Key::Function(name) => {
                        self.function_breakpoints.retain(|s| s != &name);
                        if let Some(client) = &mut self.debug_client {
                            client.clear_function_breakpoint(&name);
                        }
                        functions = true;
                    }
                }
            }
        }
        if functions && self.debugger.protocol.configured {
            self.send_functions();
        }
        self.debugger.api.points.stamp = None;
        self.sync_debug_points();
    }
    pub(super) fn sync_debug_points(&mut self) {
        let mut hash = DefaultHasher::new();
        self.function_breakpoints.hash(&mut hash);
        for (file, lines) in &self.breakpoints {
            file.hash(&mut hash);
            for i in lines {
                i.hash(&mut hash);
                self.disabled_breakpoints
                    .get(file)
                    .is_some_and(|d| d.contains(i))
                    .hash(&mut hash);
                self.breakpoint_conditions
                    .get(file)
                    .and_then(|c| c.get(i))
                    .hash(&mut hash);
            }
        }
        let stamp = hash.finish();
        let p = &mut self.debugger.api.points;
        let snapshot = &mut self.extension_host.debug_snapshot;
        if p.stamp == Some(stamp) && snapshot.iter().any(|v| v["type"] == "debugPoints") {
            return;
        }
        p.stamp = Some(stamp);
        let mut prior = std::mem::take(&mut p.entries);
        for (file, lines) in &self.breakpoints {
            for &i in lines {
                let k = Key::File(file.clone(), i);
                let mut item = prior
                    .remove(&k)
                    .unwrap_or_else(|| json!({"id":p.id(),"path":file,"column":1}));
                item["line"] = i.into();
                item["enabled"] = json!(
                    !self
                        .disabled_breakpoints
                        .get(file)
                        .is_some_and(|d| d.contains(&i))
                );
                item["condition"] =
                    json!(self.breakpoint_conditions.get(file).and_then(|c| c.get(&i)));
                p.entries.insert(k, item);
            }
        }
        for name in &self.function_breakpoints {
            let k = Key::Function(name.clone());
            let item = prior
                .remove(&k)
                .unwrap_or_else(|| json!({"id":p.id(),"name":name,"enabled":true}));
            p.entries.insert(k, item);
        }
        let ids = p
            .entries
            .values()
            .map(|v| text(&v["id"]))
            .collect::<HashSet<_>>();
        p.verified.retain(|id, _| ids.contains(id.as_str()));
        let value = json!({"type":"debugPoints","items":p.entries.values().collect::<Vec<_>>()});
        snapshot.retain(|v| v["type"] != "debugPoints");
        snapshot.push(value.clone());
        self.extension_host.broadcast(&value);
    }
    pub(in crate::app::debugging) fn add_point_options(
        &self,
        file: &Path,
        line: usize,
        bp: &mut Value,
    ) {
        if let Some(attrs) = self
            .debugger
            .api
            .points
            .entries
            .get(&Key::File(file.into(), line))
        {
            for key in ["hitCondition", "logMessage", "mode"] {
                if let Some(value) = attrs[key].as_str() {
                    bp[key] = value.into();
                }
            }
            if let Some(col) = attrs["column"].as_u64().filter(|&i| i > 1) {
                bp["column"] = col.into();
            }
        }
    }
    pub(in crate::app::debugging) fn function_point(&self, name: &str) -> Option<Value> {
        let mut bp = json!({"name":name});
        if let Some(attrs) = self
            .debugger
            .api
            .points
            .entries
            .get(&Key::Function(name.into()))
        {
            if attrs["enabled"] == false {
                return None;
            }
            for key in ["condition", "hitCondition", "mode"] {
                if let Some(value) = attrs[key].as_str() {
                    bp[key] = value.into();
                }
            }
        }
        Some(bp)
    }
    pub(in crate::app::debugging) fn verify_debug_point(
        &mut self,
        file: &Path,
        line: usize,
        data: &Value,
    ) {
        let p = &mut self.debugger.api.points;
        if let Some(bp) = p.entries.get(&Key::File(file.into(), line)) {
            p.verified.insert(text(&bp["id"]).into(), data.clone());
        }
    }
}
impl Bridge {
    pub(in crate::app::debugging) fn move_points(
        &mut self,
        file: &Path,
        translate: &impl Fn(usize) -> usize,
    ) {
        let entries = std::mem::take(&mut self.points.entries);
        self.points.entries = entries
            .into_iter()
            .map(|(k, v)| {
                let key = match k {
                    Key::File(path, line) if path == file => Key::File(path, translate(line)),
                    other => other,
                };
                (key, v)
            })
            .collect();
        self.points.stamp = None;
    }
}
