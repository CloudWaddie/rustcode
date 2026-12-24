use super::*;
use catalog::{Task, list, text};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(in crate::app) struct Invocation {
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    pub display: String,
    pub cwd: PathBuf,
    pub root: PathBuf,
    pub env: BTreeMap<String, Option<String>>,
    pub presentation: Value,
    pub matcher: Value,
    pub spec: Option<Spec>,
}
impl Invocation {
    pub fn launch(
        label: &str,
        program: String,
        args: Vec<String>,
        cwd: &Path,
        env: &Value,
    ) -> Self {
        let display = std::iter::once(&program)
            .chain(&args)
            .map(|s| quote(s, "sh", None))
            .collect::<Vec<_>>()
            .join(" ");
        let env = env
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.as_str().map(String::from)))
            .collect();
        Self {
            label: label.into(),
            command: program,
            args,
            display,
            cwd: cwd.into(),
            root: cwd.into(),
            env,
            presentation: json!({"panel":"dedicated"}),
            matcher: json!([]),
            spec: None,
        }
    }
}

fn path(root: &Path, name: &str) -> PathBuf {
    if name.is_empty() {
        root.into()
    } else {
        root.join(name)
    }
}
fn quote(arg: &str, shell: &str, how: Option<&str>) -> String {
    if how.is_none()
        && !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.,/:+=@%".contains(c))
        && !(shell.eq_ignore_ascii_case("cmd") && arg.contains('%'))
    {
        return arg.to_owned();
    }
    match shell.to_ascii_lowercase().as_str() {
        "cmd" => format!("\"{}\"", arg.replace('"', "\"\"")),
        "pwsh" | "powershell" => format!("'{}'", arg.replace('\'', "''")),
        _ if how == Some("weak") => {
            format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
        }
        _ if how == Some("escape") => arg.chars().fold(String::new(), |mut s, c| {
            if !c.is_alphanumeric() && !"-_.,/:+=@%".contains(c) {
                s.push('\\');
            }
            s.push(c);
            s
        }),
        _ => shlex_quote(arg),
    }
}
fn string(v: &Value) -> Option<&str> {
    v.as_str().or_else(|| v["value"].as_str())
}
fn shell_invocation(
    raw: &Value,
    command: &str,
    args: &[String],
    shell_default: &str,
    resolve: &impl Fn(&str) -> String,
) -> (String, Vec<String>, String) {
    let opts = &raw["options"]["shell"];
    let executable = opts["executable"]
        .as_str()
        .map(resolve)
        .unwrap_or_else(|| shell_default.to_string());
    let name = terminal_shell_name(&executable).to_lowercase();
    let mut prefix = if opts["args"].is_array() {
        list(&opts["args"])
            .filter_map(Value::as_str)
            .map(resolve)
            .collect()
    } else {
        match name.as_str() {
            "cmd" => vec!["/d".into(), "/s".into(), "/c".into()],
            "pwsh" | "powershell" => vec!["-NoProfile".into(), "-Command".into()],
            _ => vec!["-c".into()],
        }
    };
    let how = raw["command"]["quoting"].as_str();
    // A shell command may be a complete pipeline. A command object, or a
    // path supplied separately from its arguments, represents one word.
    let original = string(&raw["command"]).unwrap_or_default();
    let program = if how.is_some()
        || (!args.is_empty()
            && command.contains(' ')
            && (Path::new(command).is_file() || !original.contains(' ')))
    {
        quote(command, &name, how)
    } else {
        command.into()
    };
    let mut script = String::new();
    if matches!(name.as_str(), "pwsh" | "powershell") && program.starts_with('\'') {
        script.push_str("& ");
    }
    script.push_str(&program);
    for (i, arg) in args.iter().enumerate() {
        script.push(' ');
        script.push_str(&quote(arg, &name, raw["args"][i]["quoting"].as_str()));
    }
    prefix.push(script.clone());
    (executable, prefix, script)
}
pub(super) fn build(
    task: &Task,
    resolve: &impl Fn(&str) -> String,
    shell: &str,
) -> Result<Option<Invocation>, String> {
    let raw = &task.raw;
    let options = &raw["options"];
    let mut cwd = path(&task.root, &resolve(text(&options["cwd"])));
    let env = options["env"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| {
            (
                k.clone(),
                if v.is_null() {
                    None
                } else {
                    Some(resolve(
                        &v.as_str()
                            .map(String::from)
                            .unwrap_or_else(|| v.to_string()),
                    ))
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut program = resolve(string(&raw["command"]).unwrap_or_default());
    let mut args = Vec::new();
    for value in list(&raw["args"]) {
        if let Some(s) = string(value) {
            args.push(resolve(s));
        } else if value.is_number() || value.is_boolean() {
            args.push(value.to_string());
        } else {
            return Err(format!("Invalid argument for '{}'.", task.label));
        }
    }
    let mut spec = task.api_spec();
    spec.resolve(resolve);
    let kind = if task.spec.is_some() {
        text(&spec.data["execution"]["kind"])
    } else {
        text(&raw["type"])
    };

    let mut shell_task = kind == "shell" || kind.is_empty();
    match kind {
        "npm" => {
            let script = text(&raw["script"]);
            if script.is_empty() || script.starts_with('-') {
                return Err("An npm task needs a script name.".into());
            }
            if let Some(sub) = raw["path"].as_str() {
                cwd = path(&task.root, &resolve(sub));
            }
            program = "npm".into();
            if !args.is_empty() {
                args.insert(0, "--".into());
            }
            args.splice(0..0, ["run".into(), script.into()]);
            shell_task = cfg!(windows);
        }
        "cargo" => {
            args.insert(
                0,
                if program.is_empty() {
                    "build".into()
                } else {
                    program
                },
            );
            program = "cargo".into();
        }
        "typescript" => {
            let bin = task.root.join("node_modules/.bin").join(if cfg!(windows) {
                "tsc.cmd"
            } else {
                "tsc"
            });
            program = if bin.is_file() {
                bin.to_string_lossy().into_owned()
            } else {
                "tsc".into()
            };
            if let Some(file) = raw["tsconfig"].as_str() {
                args.extend(["-p".into(), resolve(file)]);
            }
            if raw["option"] == "watch" {
                args.push("--watch".into());
            }
            shell_task = cfg!(windows);
        }
        "gulp" | "grunt" | "jake" => {
            let bin = task.root.join("node_modules/.bin").join(if cfg!(windows) {
                format!("{kind}.cmd")
            } else {
                kind.into()
            });
            program = if bin.is_file() {
                bin.to_string_lossy().into_owned()
            } else {
                kind.into()
            };
            if let Some(target) = raw["task"].as_str() {
                args.insert(0, target.to_owned());
            }
            shell_task = cfg!(windows);
        }
        "custom" if spec.custom().is_some() => program = task.label.clone(),
        "" | "shell" | "process" => {}
        _ => return Err(format!("No task provider is available for '{kind}'.")),
    }
    if program.trim().is_empty() {
        if raw.get("dependsOn").is_some() {
            return Ok(None);
        }
        return Err(format!("Task '{}' has no command.", task.label));
    }
    if !cwd.is_dir() {
        return Err(format!(
            "Task working directory does not exist. {}",
            cwd.display()
        ));
    }
    if let Some(invalid) = std::iter::once(&program)
        .chain(args.iter())
        .chain(env.values().flatten())
        .find(|s| s.contains("${input:") || s.contains("${command:"))
    {
        let token = invalid
            .split("${")
            .nth(1)
            .and_then(|s| s.split('}').next())
            .unwrap_or_default();
        return Err(format!("Unresolved task variable '{token}'."));
    }
    let (command, args, display) = if shell_task {
        shell_invocation(raw, &program, &args, shell, resolve)
    } else {
        let display = std::iter::once(&program)
            .chain(args.iter())
            .map(|s| quote(s, "sh", None))
            .collect::<Vec<_>>()
            .join(" ");
        (program, args, display)
    };
    let mut matcher = raw["problemMatcher"].clone();
    if let Some(map) = matcher.as_object_mut()
        && let Some(Value::Array(loc)) = map.get_mut("fileLocation")
        && let Some(Value::String(dir)) = loc.get_mut(1)
    {
        *dir = resolve(dir);
    }
    // Keep substituted environment values and prompt responses out of history.
    let private = raw.to_string().contains("${env:") || raw.to_string().contains("${input:");
    Ok(Some(Invocation {
        label: task.label.clone(),
        command,
        args,
        cwd,
        root: task.root.clone(),
        env,
        presentation: raw["presentation"].clone(),
        matcher,
        spec: Some(spec),
        display: if private { task.label.clone() } else { display },
    }))
}

impl VSCodeClone {
    pub(super) fn resolve_task_command(
        &self,
        task: &Task,
        answers: &HashMap<String, String>,
    ) -> Result<Option<Invocation>, String> {
        let root = task.path();
        let resolve = |s: &str| {
            let mut v = workspace_substitute(s, root)
                .replace(
                    "${workspaceFolderBasename}",
                    &root.file_name().unwrap_or_default().to_string_lossy(),
                )
                .replace("${pathSeparator}", std::path::MAIN_SEPARATOR_STR)
                .replace("${/}", std::path::MAIN_SEPARATOR_STR)
                .replace("${cwd}", &root.to_string_lossy());
            for folder in &self.scope.folders {
                v = v.replace(
                    &format!("${{workspaceFolder:{}}}", folder.name),
                    &folder.path.to_string_lossy(),
                );
            }
            if let Some(file) = self
                .tabs
                .get(self.active_tab)
                .and_then(|t| t.path.as_deref())
            {
                let relative = file.strip_prefix(root).unwrap_or(file);
                v = v
                    .replace("${relativeFile}", &relative.to_string_lossy())
                    .replace(
                        "${relativeFileDirname}",
                        &relative.parent().unwrap_or(Path::new("")).to_string_lossy(),
                    );
            }
            if v.contains("${selectedText}") {
                v = v.replace(
                    "${selectedText}",
                    &self.selected_editor_text().unwrap_or_default(),
                );
            }
            v = self.substitute_variables(&v);
            for (name, value) in answers {
                v = v.replace(&format!("${{input:{name}}}"), value);
            }
            v
        };
        build(task, &resolve, &default_terminal_shell())
    }
}
