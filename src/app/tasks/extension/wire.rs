//! Convert task descriptions at the extension boundary. Never interpret a
//! user task's JSON fields as a host id or custom execution callback.
use super::*;

#[derive(Clone, Debug)]
pub(in crate::app) struct Spec {
    pub owner: String,
    pub data: Value,
}
impl Spec {
    pub(in crate::app) fn custom(&self) -> Option<u64> {
        let exec = &self.data["execution"];
        if exec["kind"] != "custom" || self.owner.is_empty() {
            return None;
        }
        exec["key"].as_u64()
    }
    pub(in crate::app) fn resolve(&mut self, resolve: &impl Fn(&str) -> String) {
        fn apply(v: &mut Value, resolve: &impl Fn(&str) -> String) {
            match v {
                Value::String(s) => *s = resolve(s),
                Value::Array(a) => a.iter_mut().for_each(|i| apply(i, resolve)),
                Value::Object(o) => o.values_mut().for_each(|i| apply(i, resolve)),
                _ => (),
            }
        }
        if self.custom().is_some() {
            apply(&mut self.data["definition"], resolve);
        }
    }
}

fn flags(options: &Value, field: &str, values: &[&str]) -> u64 {
    values
        .iter()
        .position(|v| options[field] == *v)
        .unwrap_or(0) as u64
        + 1
}
fn present(raw: &Value) -> Value {
    let p = &raw["presentation"];
    json!({"echo":p["echo"]!=false,"reveal":flags(p,"reveal",&["always","silent","never"]),
        "preserveTerminalName":p["preserveTerminalName"]==true,
        "revealProblems":flags(p,"revealProblems",&["never","onProblem","always"]),
        "focus":p["focus"]==true,"panel":flags(p,"panel",&["shared","dedicated","new"]),
        "showReuseMessage":p["showReuseMessage"]!=false, "close":p["close"]==true, "clear":p["clear"]==true})
}
fn presentation(data: &Value) -> Value {
    let mut p = if data.is_object() {
        data.clone()
    } else {
        json!({})
    };
    for (key, choices) in [
        ("panel", ["shared", "dedicated", "new"]),
        ("reveal", ["always", "silent", "never"]),
        ("revealProblems", ["never", "onProblem", "always"]),
    ] {
        if let Some(i) = p[key].as_u64().filter(|i| (1..=3).contains(i)) {
            p[key] = choices[i as usize - 1].into();
        }
    }
    p
}
fn quote_value(value: &Value, encode: bool) -> Value {
    let mut v = value.clone();
    if let Some(q) = v.get_mut("quoting") {
        for (n, s) in [(1, "escape"), (2, "strong"), (3, "weak")] {
            if encode && q == s {
                *q = json!(n);
                break;
            }
            if !encode && q == n {
                *q = json!(s);
                break;
            }
        }
    }
    v
}
impl Task {
    fn api_definition(&self) -> Value {
        let raw = &self.raw;
        let ty = text(&raw["type"]);
        if matches!(ty, "" | "process" | "shell") {
            let ty = if ty == "process" { "process" } else { "shell" };
            let parts = std::iter::once(&raw["command"])
                .chain(list(&raw["args"]))
                .map(|v| {
                    v.as_str()
                        .or_else(|| v["value"].as_str())
                        .unwrap_or_default()
                        .replace(',', ",,")
                })
                .collect::<Vec<_>>()
                .join(",");
            return json!({"type":ty,"id":format!("{ty},{parts},")});
        }
        let mut def = self.definition.clone();
        if let Some(obj) = def.as_object_mut() {
            for k in [
                "label",
                "taskName",
                "detail",
                "group",
                "problemMatcher",
                "presentation",
                "options",
                "runOptions",
                "isBackground",
                "dependsOn",
                "dependsOrder",
                "windows",
                "linux",
                "osx",
                "hide",
                "icon",
                "promptOnClose",
            ] {
                obj.remove(k);
            }
        }
        def["type"] = ty.into();
        def
    }

    pub(in crate::app) fn api_spec(&self) -> Spec {
        let mut spec=self.spec.clone().unwrap_or_else(||{
            let raw=&self.raw;
            let def=self.api_definition();
            let kind=text(&def["type"]);
            let mut execution=Value::Null;
            if !raw["command"].is_null() && matches!(kind,"shell"|"process"){
                let args:Vec<_>=list(&raw["args"]).map(|v|quote_value(v,true)).collect();
                let mut opts=raw["options"].clone();
                if opts["shell"].is_object(){
                    opts["executable"]=opts["shell"]["executable"].clone();
                    opts["shellArgs"]=opts["shell"]["args"].clone();
                }
                execution=if kind=="shell" && raw["args"].is_null() && raw["command"].is_string(){
                    json!({"kind":kind,"commandLine":raw["command"],"options":opts})
                }else{
                    json!({"kind":kind,"command":quote_value(&raw["command"],true),"args":args,"options":opts})
                };
            }
            let scope=match self.folder.as_str(){
                "Workspace" if self.file.extension().is_some_and(|s|s=="code-workspace")=>json!(2),
                "User" if self.file.parent()!=Some(self.root.join(".vscode").as_path())=>json!(1),
                _=>json!(self.root),
            };
            let source=if self.index.is_some(){"Workspace"}else{&self.source};
            Spec{owner:String::new(),data:json!({"name":self.label,"source":source,"definition":def,"scope":scope,"execution":execution})}
        });
        let data = &mut spec.data;
        let raw = &self.raw;
        let group = self.group();
        if !group.is_empty() {
            data["group"] = json!({"id":group,"isDefault":raw["group"]["isDefault"]});
        }
        if !self.detail.is_empty() {
            data["detail"] = self.detail.clone().into();
        }
        data["isBackground"] = json!(raw["isBackground"] == true);
        data["presentation"] = present(raw);
        data["problemMatchers"] = json!(
            catalog::one_or_many(&raw["problemMatcher"])
                .into_iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
        );
        if raw["runOptions"].is_object() {
            data["runOptions"] = raw["runOptions"].clone();
        }
        if !spec.owner.is_empty() {
            data["owner"] = spec.owner.clone().into();
        }
        data["origin"] = self.key().into();
        spec
    }

    pub(super) fn from_api(
        scope: &workspace::Scope,
        owner: &str,
        mut wire: Value,
        configured: Option<&Task>,
    ) -> Result<Self, String> {
        let exec = &wire["execution"];
        let definition = &wire["definition"];
        let kind = text(&definition["type"]);
        let name = text(&wire["name"]);
        let source = text(&wire["source"]);
        if name.is_empty() || kind.is_empty() {
            return Err("The task has no name or type.".into());
        }
        let root = if let Some(folder) = wire["scope"].as_str() {
            scope
                .folders
                .iter()
                .find(|f| f.path == Path::new(folder))
                .ok_or("The task refers to a folder outside this workspace.")?
                .path
                .clone()
        } else {
            scope.main_path()
        };
        if let Some(configured) = configured
            && (configured.root != root || configured.raw["type"] != kind)
        {
            return Err("The task provider changed the workspace or type.".into());
        }
        let mut raw = definition.clone();
        let mut options = if exec["options"].is_object() {
            exec["options"].clone()
        } else {
            json!({})
        };
        if options["executable"].is_string() || options["shellArgs"].is_array() {
            options["shell"] =
                json!({"executable":options["executable"],"args":options["shellArgs"]});
        }
        raw["options"] = options;
        raw["presentation"] = presentation(&wire["presentation"]);
        raw["runOptions"] = wire["runOptions"].clone();
        raw["isBackground"] = json!(wire["isBackground"] == true);
        raw["problemMatcher"] = wire["problemMatchers"].clone();
        if wire["group"]["id"].is_string() {
            raw["group"] =
                json!({"kind":wire["group"]["id"],"isDefault":wire["group"]["isDefault"]});
        }
        match text(&exec["kind"]) {
            "process" | "shell" => {
                let command = exec
                    .get("commandLine")
                    .filter(|s| s.is_string())
                    .unwrap_or(&exec["command"]);
                raw["command"] = quote_value(command, false);
                raw["args"] =
                    Value::Array(list(&exec["args"]).map(|v| quote_value(v, false)).collect());
            }
            "custom" if !owner.is_empty() && exec["key"].is_u64() => {}
            _ => return Err(format!("No execution was provided for '{name}'.")),
        }
        let label = if source.is_empty()
            || source == "Workspace"
            || name.starts_with(&format!("{source}: "))
        {
            name.to_owned()
        } else {
            format!("{source}: {name}")
        };
        let folder = scope
            .folders
            .iter()
            .find(|f| f.path == root)
            .map_or("Workspace", |f| f.name.as_str());
        let mut task = Task {
            root: root.clone(),
            folder: folder.into(),
            file: root.join(".vscode/tasks.json"),
            index: None,
            label,
            detail: text(&wire["detail"]).to_owned(),
            source: kind.to_owned(),
            raw,
            definition: definition.clone(),
            inputs: vec![],
            spec: None,
        };
        if let Some(config) = configured {
            task.folder = config.folder.clone();
            task.file = config.file.clone();
            task.index = config.index;
            task.inputs = config.inputs.clone();
            task.label = config.label.clone();
            task.definition = config.definition.clone();
            if !config.detail.is_empty() {
                task.detail = config.detail.clone();
            }
            for key in [
                "options",
                "presentation",
                "runOptions",
                "problemMatcher",
                "group",
                "dependsOn",
                "dependsOrder",
                "isBackground",
                "hide",
                "icon",
            ] {
                if let Some(value) = config.raw.get(key) {
                    catalog::merge(&mut task.raw[key], value);
                }
            }
            wire["name"] = task.label.clone().into();
            wire["source"] = "Workspace".into();
        }
        task.spec = Some(Spec {
            owner: owner.into(),
            data: wire,
        });
        Ok(task)
    }
}
