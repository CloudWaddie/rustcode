//! Read task descriptions without launching project tools. Resolved commands
//! and user input are deliberately separate from the definitions on disk.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Task {
    pub root: PathBuf,
    pub folder: String,
    pub file: PathBuf,
    pub index: Option<usize>,
    pub label: String,
    pub detail: String,
    pub source: String,
    pub raw: Value,
    pub definition: Value,
    pub inputs: Vec<Value>,
    pub spec: Option<Spec>,
}

pub(super) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
pub(super) fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
pub(super) fn one_or_many(v: &Value) -> Vec<&Value> {
    match v {
        Value::Null => vec![],
        Value::Array(rows) => rows.iter().collect(),
        _ => vec![v],
    }
}
fn read(file: &Path) -> Result<Option<Value>, String> {
    let meta = match fs::metadata(file) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Could not read {}. {e}", file.display())),
    };
    if meta.len() > 4 * 1024 * 1024 {
        return Err(format!(
            "Task configuration is too large. {}",
            file.display()
        ));
    }
    let raw = fs::read_to_string(file).map_err(|e| e.to_string())?;
    let doc = preferences::parse_document(&raw)
        .map_err(|e| format!("Cannot parse {}. {e}", file.display()))?;
    Ok(doc.to_serde_value())
}
pub(super) fn merge(base: &mut Value, extra: &Value) {
    if let (Value::Object(current), Value::Object(config)) = (&mut *base, extra) {
        for (name, value) in config {
            merge(current.entry(name).or_insert(Value::Null), value);
        }
    } else {
        *base = extra.clone();
    }
}
fn platform(raw: &Value) -> Value {
    let key = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let mut value = raw.clone();
    if raw[key].is_object() {
        merge(&mut value, &raw[key]);
    }
    if let Some(obj) = value.as_object_mut() {
        for name in ["windows", "linux", "osx"] {
            obj.remove(name);
        }
    }
    value
}
fn definition_label(raw: &Value) -> String {
    if let Some(name) = raw["label"].as_str().or_else(|| raw["taskName"].as_str()) {
        return name.into();
    }
    match text(&raw["type"]) {
        "npm" => format!("npm: {}", text(&raw["script"])),
        "cargo" => format!("cargo: {}", text(&raw["command"])),
        "typescript" => format!(
            "tsc: {} - {}",
            if raw["option"] == "watch" {
                "watch"
            } else {
                "build"
            },
            text(&raw["tsconfig"])
        ),
        kind @ ("gulp" | "grunt" | "jake") => format!("{kind}: {}", text(&raw["task"])),
        kind if !matches!(kind, "" | "process" | "shell") => {
            let label = ["target", "task", "name", "script"]
                .iter()
                .find_map(|k| raw[*k].as_str());
            label.map_or_else(|| kind.to_owned(), |key| format!("{kind}: {key}"))
        }
        _ => String::new(),
    }
}
impl Task {
    pub fn key(&self) -> String {
        format!("{}\n{}", self.root.display(), self.label)
    }
    pub fn provider(&self) -> &str {
        if self.index.is_some() {
            "configured"
        } else {
            &self.source
        }
    }
    pub fn group(&self) -> &str {
        let g = &self.raw["group"];
        g.as_str()
            .or_else(|| g["kind"].as_str())
            .unwrap_or_default()
    }
    pub fn default_for(&self, group: &str) -> bool {
        self.group() == group && self.raw["group"]["isDefault"] == true
    }
    pub fn path(&self) -> &Path {
        &self.root
    }
}

#[derive(Clone, Default)]
pub(super) struct Catalog {
    pub tasks: Vec<Task>,
    pub errors: Vec<String>,
}
impl Catalog {
    pub fn read_app(app: &VSCodeClone) -> Self {
        let mut cat = Self::local(app);
        app.tasks.api.supplement(&app.scope, &mut cat);
        cat
    }
    pub fn local(app: &VSCodeClone) -> Self {
        let mut cat = Self::default();
        for folder in &app.scope.folders {
            cat.add_folder(&folder.path, &folder.name);
        }
        if let Some(doc) = &app.scope.document {
            cat.add_file(doc, &app.workspace, "Workspace", true);
        }
        if let Some(dir) = config_dir() {
            cat.add_file(&dir.join("tasks.json"), &app.workspace, "User", false);
        }
        cat
    }
    fn add_file(&mut self, path: &Path, root: &Path, folder: &str, nested: bool) {
        let value = match read(path) {
            Ok(Some(document)) => document,
            Ok(None) => return,
            Err(message) => {
                self.errors.push(message);
                return;
            }
        };
        let doc = if nested { &value["tasks"] } else { &value };
        if nested && doc.is_null() {
            return;
        }
        if !doc.is_object() || (!doc["tasks"].is_null() && !doc["tasks"].is_array()) {
            self.errors
                .push(format!("Expected a tasks array in {}.", path.display()));
            return;
        }
        let base = platform(doc);
        let mut global = json!({});
        for key in [
            "options",
            "presentation",
            "problemMatcher",
            "runOptions",
            "type",
            "command",
            "args",
        ] {
            if let Some(value) = base.get(key) {
                global[key] = value.clone();
            }
        }
        let inputs = list(&base["inputs"]).cloned().collect::<Vec<_>>();
        for (index, definition) in list(&base["tasks"]).enumerate() {
            if !definition.is_object() {
                continue;
            }
            let mut raw = global.clone();
            merge(&mut raw, &platform(definition));
            let label = definition_label(&raw);
            if label.trim().is_empty() {
                self.errors.push(format!(
                    "Task {} in {} needs a label.",
                    index + 1,
                    path.display()
                ));
                continue;
            }
            let source = text(&raw["type"]).to_owned();
            self.tasks.push(Task {
                spec: None,
                file: path.into(),
                root: root.into(),
                folder: folder.into(),
                index: Some(index),
                label,
                source,
                detail: text(&raw["detail"]).to_owned(),
                raw,
                definition: definition.clone(),
                inputs: inputs.clone(),
            });
        }
    }

    pub fn add_folder(&mut self, root: &Path, folder: &str) {
        let path = root.join(".vscode/tasks.json");
        self.add_file(&path, root, folder, false);
        let mut detect = |raw: Value, detail: &str| {
            let label = definition_label(&raw);
            if self.tasks.iter().any(|t|t.root==root && (t.label==label ||
                (matches!(text(&raw["type"]),"npm"|"cargo"|"typescript") && definition_label(&json!({
                    "type":t.raw["type"],"script":t.raw["script"],"command":t.raw["command"],"tsconfig":t.raw["tsconfig"],"option":t.raw["option"]
                }))==label))){return;}
            self.tasks.push(Task {
                spec: None,
                root: root.into(),
                folder: folder.into(),
                file: path.clone(),
                index: None,
                label,
                detail: detail.into(),
                source: text(&raw["type"]).to_string(),
                definition: raw.clone(),
                raw,
                inputs: Vec::new(),
            });
        };
        if root.join("Cargo.toml").is_file() {
            for (name, kind) in [
                ("build", "build"),
                ("test", "test"),
                ("check", ""),
                ("run", ""),
                ("clippy", ""),
                ("clean", ""),
            ] {
                let mut value = json!({"type":"cargo","command":name,"problemMatcher":"$rustc"});
                if !kind.is_empty() {
                    value["group"] = kind.into();
                }
                detect(value, &format!("cargo {name}"));
            }
        }
        if let Ok(Some(package)) = read(&root.join("package.json"))
            && let Some(scripts) = package["scripts"].as_object()
        {
            for (name, script) in scripts {
                if name.is_empty() || name.starts_with('-') || !script.is_string() {
                    continue;
                }
                let mut value = json!({"type":"npm","script":name});
                if matches!(name.as_str(), "build" | "test") {
                    value["group"] = name.as_str().into();
                }
                detect(value, text(script));
            }
        }
        for name in ["tsconfig.json", "jsconfig.json"] {
            if root.join(name).is_file() {
                detect(
                    json!({"type":"typescript","tsconfig":name,"group":"build","problemMatcher":"$tsc"}),
                    "",
                );
                detect(
                    json!({"type":"typescript","tsconfig":name,"option":"watch","isBackground":true,"problemMatcher":"$tsc-watch"}),
                    "",
                );
            }
        }
    }

    pub fn find(&self, name: &str, root: &Path) -> Result<usize, String> {
        let mut matches = self.tasks.iter().enumerate().filter(|(_, t)| {
            t.label == name
                || t.raw["identifier"] == name
                || t.spec
                    .as_ref()
                    .is_some_and(|spec| spec.data["name"] == name)
        });
        if let Some((i, _)) = matches.clone().find(|(_, t)| t.root == root) {
            return Ok(i);
        }
        let first = matches
            .next()
            .ok_or_else(|| format!("Task '{name}' was not found."))?;
        if matches.next().is_some() {
            return Err(format!("Task '{name}' exists in more than one folder."));
        }
        Ok(first.0)
    }
    pub fn lookup(&self, reference: &Value, root: &Path) -> Result<usize, String> {
        if let Some(name) = reference.as_str().or_else(|| reference["label"].as_str()) {
            return self.find(name, root);
        }
        if let Some(object) = reference.as_object()
            && !object.is_empty()
            && let Some(index) = self
                .tasks
                .iter()
                .position(|t| t.root == root && object.iter().all(|(k, v)| t.raw[k] == *v))
        {
            return Ok(index);
        }
        Err(format!("Could not resolve task dependency {reference}."))
    }
}
