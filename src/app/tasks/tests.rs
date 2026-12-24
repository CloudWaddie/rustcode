use super::*;
use std::fs;

fn catalog(raw: &str) -> (tempfile::TempDir, Catalog) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(".vscode")).unwrap();
    fs::write(dir.path().join(".vscode/tasks.json"), raw).unwrap();
    let mut data = Catalog::default();
    data.add_folder(dir.path(), "sample");
    assert!(data.errors.is_empty(), "{:?}", data.errors);
    (dir, data)
}
#[test]
fn dependency_order_and_shared_prerequisites() {
    let (_dir, data) = catalog(
        r#"{"tasks":[
        {"label":"prepare","command":"init"},
        {"label":"build","command":"compile","dependsOn":"prepare"},
        {"label":"test","command":"test","dependsOn":"prepare"},
        {"label":"series","dependsOn":["build","test"],"dependsOrder":"sequence"},
        {"label":"parallel","dependsOn":["build","test"]}
    ]}"#,
    );
    let series = Graph::prepare(&data, 3).unwrap();
    assert_eq!(series.nodes.len(), 4);
    assert_eq!(series.nodes[2].after, vec![0, 1]);
    let parallel = Graph::prepare(&data, 4).unwrap();
    assert_eq!(parallel.nodes[2].after, vec![0]);
    let calls = parallel
        .nodes
        .iter()
        .map(|n| command::build(&data.tasks[n.index], &|s| s.into(), "bash").unwrap())
        .collect();
    let mut job = Job::new(1, "test".into(), "test".into(), parallel, calls);
    assert_eq!(job.runnable(), vec![0]);
    job.steps[0].status = Status::Complete(0);
    assert_eq!(job.runnable(), vec![1, 2]);
    job.steps[1].status = Status::Complete(1);
    job.steps[2].status = Status::Complete(0);
    assert!(job.runnable().is_empty());
    assert_eq!(job.steps[3].status, Status::Skipped);
    assert_eq!(job.done(), Some(false));
}
#[test]
fn validation_rejects_unknown_or_recursive_dependencies() {
    let (_dir, data) = catalog(
        r#"{"tasks":[
        {"label":"a","dependsOn":"b"},
        {"label":"b","dependsOn":"a"},
        {"label":"c","dependsOn":"z"}
    ]}"#,
    );
    assert!(Graph::prepare(&data, 0).unwrap_err().contains("Circular"));
    assert!(Graph::prepare(&data, 2).unwrap_err().contains("not found"));
}
#[test]
fn folder_defaults_merge_without_flattening_a_process_argv() {
    let (dir, data) = catalog(
        r#"{
        // Comments and nested values must survive.
        "options":{"cwd":"sub","env":{"A":"global","B":"keep"}},
        "tasks":[{"label":"run","type":"process","command":"tool","args":["two words","a'b",""],
            "options":{"env":{"A":"local","C":null}},},]
    }"#,
    );
    fs::create_dir(dir.path().join("sub")).unwrap();
    let call = command::build(&data.tasks[0], &|s| s.into(), "bash")
        .unwrap()
        .unwrap();
    assert_eq!(call.command, "tool");
    assert_eq!(call.args, vec!["two words", "a'b", ""]);
    assert_eq!(call.env["A"].as_deref(), Some("local"));
    assert_eq!(call.env["B"].as_deref(), Some("keep"));
    assert_eq!(call.env["C"], None);
    assert_eq!(call.cwd, dir.path().join("sub"));
}
#[test]
fn user_defined_shell_parameters_and_argument_quoting() {
    let (_dir, data) = catalog(
        r#"{"tasks":[
        {"label":"hello","type":"shell","command":"echo","args":["$(date)","O'Hara","x y"],
        "options":{"shell":{"executable":"/bin/bash","args":["--noprofile","-c"]}}}
    ]}"#,
    );
    let call = command::build(&data.tasks[0], &|s| s.into(), "sh")
        .unwrap()
        .unwrap();
    assert_eq!(call.command, "/bin/bash");
    assert_eq!(
        call.args,
        vec!["--noprofile", "-c", "echo '$(date)' 'O'\\''Hara' 'x y'"]
    );
}
#[test]
fn no_provider_runs_while_listing_npm_and_cargo_tasks() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"scripts":{"test":"node test.js","build":"compile"}} "#,
    )
    .unwrap();
    fs::write(dir.path().join("Cargo.toml"), "[package]").unwrap();
    let mut catalog = Catalog::default();
    catalog.add_folder(dir.path(), "sample");
    let npm = catalog.find("npm: test", dir.path()).unwrap();
    assert_eq!(catalog.tasks[npm].group(), "test");
    let cargo = catalog.find("cargo: build", dir.path()).unwrap();
    let args = command::build(&catalog.tasks[cargo], &|s| s.into(), "bash")
        .unwrap()
        .unwrap()
        .args;
    assert_eq!(args, vec!["build"]);
    let added = configure::patch("{}", &catalog.tasks[npm], Some("test")).unwrap();
    assert!(added.contains("npm: test"));
}
#[test]
fn default_task_edits_preserve_comments_and_other_groups() {
    let raw = r#"{
        // persistent
        "tasks":[
            {"label":"old","command":"a","group":{"kind":"build","isDefault":true}},
            {"label":"new","command":"b","group":"build"},
            /* don't change */ {"label":"tests","group":{"kind":"test","isDefault":true}},
        ],
    }"#;
    let (_dir, data) = catalog(raw);
    let result = configure::patch(raw, &data.tasks[1], Some("build")).unwrap();
    assert!(result.contains("// persistent") && result.contains("/* don't change */"));
    let updated = preferences::parse_document(&result)
        .unwrap()
        .to_serde_value()
        .unwrap();
    let entries = &updated["tasks"];
    assert_eq!(entries[0]["group"]["isDefault"], false);
    assert_eq!(entries[1]["group"]["isDefault"], true);
    assert_eq!(entries[2]["group"]["isDefault"], true);
    assert!(configure::patch(&raw.replace("new", "other"), &data.tasks[1], Some("build")).is_err());
}
#[test]
fn diagnostics_survive_ansi_split_utf8_duplicate_text_and_a_missing_final_lf() {
    let root = Path::new("root");
    let mut out = HashMap::new();
    let mut parser = Parser::new(&Value::Null, root).unwrap();
    let text = "warning: unused variable\r\n --> src/lib.rs:9:3\r\nξ.rs:9:3: \x1b[31merror:\x1b[m 未定義\r\nξ.rs:9:3: error: 未定義\nsrc/main.ts(33,8): error TS2322: cannot assign";
    for chunk in text.as_bytes().chunks(2) {
        parser.feed(chunk, false, &mut out);
    }
    parser.feed(&[], true, &mut out);
    assert_eq!(out[&root.join("src/lib.rs")][0].5, 2);
    assert_eq!(out[&root.join("ξ.rs")].len(), 1);
    assert_eq!(out[&root.join("ξ.rs")][0].4, "task: 未定義");
    assert_eq!(out[&root.join("src/main.ts")][0].0, 32);
}
#[test]
fn multiline_matcher_reuses_filename_and_waits_for_ready() {
    let spec = json!({"fileLocation":["relative","src"],"pattern":[
        {"regexp":"^file (.+)$","file":1},
        {"regexp":r"^(\d+):(\d+) (error|warning) (.+)$","line":1,"column":2,"severity":3,"message":4,"loop":true}
    ],"background":{"endsPattern":"^finished$"}});
    let mut out = HashMap::new();
    let mut parser = Parser::new(&spec, Path::new("project")).unwrap();
    parser.feed(
        b"file index.rs\n4:1 error failed\n8:2 warning unused\n",
        false,
        &mut out,
    );
    assert!(!parser.background_ready);
    parser.feed(b"finished\n", true, &mut out);
    assert!(parser.background_ready);
    let entries = &out[&PathBuf::from("project/src/index.rs")];
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].5, 2);
}
