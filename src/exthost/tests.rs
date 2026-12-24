use super::*;

#[test]
fn unpacked_extension_and_vsix_install_both_point_to_manifest_directory() {
    let root = tempfile::tempdir().unwrap();
    for (folder, name) in [("direct-1.0.0", "direct"), ("old/extension", "old")] {
        let path = root.path().join(folder);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("package.json"),
            serde_json::json!({"publisher":"sample","name":name,"main":"run.js"}).to_string(),
        )
        .unwrap();
    }
    let entries = scan_extensions(root.path());
    assert_eq!(entries.len(), 2);
    for info in entries {
        assert!(info.root.join("package.json").is_file());
    }
}
#[test]
#[ignore = "runs a local Node.js extension host"]
fn extension_can_discover_tests_and_respond_to_one_selected_case() {
    use serde_json::json;
    use std::time::Duration;
    let temp = tempfile::tempdir().unwrap();
    let ext = temp.path().join("sample");
    fs::create_dir_all(&ext).unwrap();
    fs::write(
        ext.join("package.json"),
        r#"{"publisher":"test","name":"suite","main":"extension.js"}"#,
    )
    .unwrap();
    fs::write(ext.join("extension.js"),r#"
const vscode=require('vscode');
exports.activate=context=>{
  const ctrl=vscode.tests.createTestController('id','example');
  const root=ctrl.createTestItem('file','example.js',vscode.Uri.file('example.js'));
  const first=ctrl.createTestItem('f','first',root.uri);
  const second=ctrl.createTestItem('s','second',root.uri);
  second.range=new vscode.Range(5,1,6,0);
  root.children.replace([first,second]);
  ctrl.items.add(root);
  if (ctrl.items.size!==1 || second.parent!==root || first.children.size!==0) throw new Error('Invalid tree');
  ctrl.createRunProfile('Run',vscode.TestRunProfileKind.Run,(request,token)=>{
    const run=ctrl.createTestRun(request);
    for (const item of request.include) {
      if (item!==second) throw new Error('Invalid test identity');
      run.started(item);
      const msg=vscode.TestMessage.diff('Different','20','22');
      msg.location=new vscode.Location(item.uri,new vscode.Position(6,3));
      run.failed(item,msg,9);
    }
    run.end();
  });
};
"#).unwrap();
    let mut manager = ExtensionHostManager::new(temp.path().to_owned());
    manager.profile = Some(temp.path().join("profile"));
    let info = manager.infos[0].clone();
    assert!(!manager.start(&info));
    manager.set_workspace(temp.path().into());
    assert!(manager.start(&info));
    let receive = |manager: &ExtensionHostManager, kind: &str| {
        loop {
            let ev = manager
                .rx
                .recv_timeout(Duration::from_secs(5))
                .expect("Host did not respond");
            assert_ne!(ev.value["type"], "error", "{}", ev.value);
            if ev.value["type"] == kind {
                return ev.value;
            }
        }
    };
    let tree = receive(&manager, "testTree");
    assert_eq!(tree["items"][2]["ids"], json!(["file", "s"]));
    manager.send_to(&info.id,&json!({"type":"testRequest","controller":"id","action":"run","request":5,"profile":0,"include":[["file","s"]]}));
    assert_eq!(receive(&manager, "testEvent")["status"], "running");
    let failure = receive(&manager, "testEvent");
    assert_eq!(failure["request"], 5);
    assert_eq!(failure["duration"], 9);
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["messages"][0]["actual"], "22");
    assert_eq!(failure["messages"][0]["line"], 6);
    assert_eq!(receive(&manager, "testEvent")["status"], "end");
    manager.shutdown();
}
#[test]
#[ignore = "runs local Node.js extension hosts"]
fn extension_state_survives_restarts_and_settings_use_the_editor_bridge() {
    use serde_json::json;
    use std::time::Duration;
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let root = temp.path().join("extensions");
    let ext = root.join("test.state-1.0.0");
    fs::create_dir_all(&ext).unwrap();
    fs::create_dir_all(&profile).unwrap();
    let original = "// User comment\n{\"sample.color\": \"blue\",}\n";
    fs::write(profile.join("settings.json"), original).unwrap();
    fs::write(
        ext.join("package.json"),
        r#"{"publisher":"test","name":"state","version":"1.0.0","main":"index.js"}"#,
    )
    .unwrap();
    fs::write(ext.join("index.js"),r#"
const v=require('vscode');
exports.activate=async ctx=>{
  const settings=v.workspace.getConfiguration('sample');
  if(settings.get('color')!=='blue' || !settings.has('color') || settings.inspect('color').globalValue!=='blue')throw Error('config');
  const total=ctx.globalState.get('counter',0)+1;
  const folder=ctx.workspaceState.get('counter',0)+1;
  await ctx.globalState.update('counter',total);
  await ctx.workspaceState.update('counter',folder);
  if(ctx.workspaceState.keys().length !== 1)throw Error('workspace memento');
  if(await v.authentication.getSession('github',[]))throw Error('unexpected account');
  await settings.update('result',[total,folder],true);
};
"#).unwrap();
    for (name, expected) in [("a", [1, 1]), ("b", [2, 1]), ("a", [3, 2])] {
        let mut manager = ExtensionHostManager::new(root.clone());
        manager.profile = Some(profile.clone());
        let workspace = temp.path().join(name);
        fs::create_dir_all(&workspace).unwrap();
        manager.set_workspace(workspace);
        manager.settings(json!({"user":{"sample.color":"blue"}}), json!([]));
        let info = manager.infos[0].clone();
        assert!(manager.start(&info));
        let msg = manager
            .rx
            .recv_timeout(Duration::from_secs(6))
            .unwrap()
            .value;
        assert_eq!(msg["type"], "configurationUpdate", "{msg}");
        assert_eq!(msg["key"], "sample.result");
        assert_eq!(msg["workspace"], false);
        assert_eq!(msg["value"], json!(expected));
        manager.send_to(
            "test.state",
            &json!({"type":"configurationResult","id":msg["id"]}),
        );
        let msg = manager
            .rx
            .recv_timeout(Duration::from_secs(6))
            .unwrap()
            .value;
        assert_eq!(msg["type"], "activated", "{msg}");
        manager.shutdown();
    }
    assert_eq!(
        fs::read_to_string(profile.join("settings.json")).unwrap(),
        original
    );
    assert!(!ext.join("state.json").exists());
}

#[test]
fn disabled_and_declarative_extensions_do_not_launch_processes() {
    let temp = tempfile::tempdir().unwrap();
    for (id, main) in [("passive", None), ("active", Some("entry.js"))] {
        let dir = temp.path().join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("entry.js"), "").unwrap();
        fs::write(
            dir.join("package.json"),
            serde_json::json!({
                "name":id,"publisher":"sample","main":main,
                "contributes":{"commands":[{"command":id,"title":"Some command"}]}
            })
            .to_string(),
        )
        .unwrap();
    }
    let mut manager = ExtensionHostManager::new(temp.path().to_owned());
    manager.set_workspace(temp.path().into());
    let active = manager.infos[0].clone();
    assert!(active.executable);
    manager.configure(HashSet::from(["sample.active".to_owned()]));
    assert!(!manager.start(&active));
    assert!(!manager.execute_command("active"));
    assert!(!manager.execute_command("passive"));
    assert!(!manager.running());
}
#[test]
#[ignore = "runs two local Node.js extension hosts with ES module support"]
fn command_activation_preserves_uris_ranges_and_errors_and_disposes_on_shutdown() {
    use serde_json::json;
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let caller = root.path().join("caller");
    let worker = root.path().join("worker");
    fs::create_dir(&caller).unwrap();
    fs::create_dir(&worker).unwrap();
    fs::write(
        caller.join("package.json"),
        r#"{"name":"caller","publisher":"test","main":"start.cjs"}"#,
    )
    .unwrap();
    fs::write(worker.join("package.json"),r#"{"name":"worker","publisher":"test","main":"start.mjs","activationEvents":["onCommand:example.query"]}"#).unwrap();
    fs::write(caller.join("start.cjs"),r#"
const v=require('vscode');
exports.activate=async ctx=>{
 const target=v.extensions.getExtension('Test.Worker');
 if (target.isActive) throw Error('Unexpected eager activation');
 const doc=v.Uri.joinPath(ctx.extensionUri,'a #.txt');
 const result=await v.commands.executeCommand('example.query',doc,new v.Position(0,1));
 if (!(result instanceof v.Range) || result.end.character!==4) throw Error('Expected range');
 const api=await target.activate();
 if (await api.plus(12)!==14) throw Error('Missing API export');
 let error;
 try {await v.commands.executeCommand('example.fail')}catch(e){error=e.message}
 if(error!=='reported')throw Error('Unexpected error: '+error);
 ctx.subscriptions.push({dispose(){require('fs').writeFileSync(ctx.asAbsolutePath('disposed'),'ok')}});
 v.window.showInformationMessage('verified');
};
"#).unwrap();
    fs::write(
        worker.join("start.mjs"),
        r#"
import v,{commands,Range} from 'vscode';
export async function activate(){
 await new Promise(resolve=>setTimeout(resolve,275));
 commands.registerCommand('example.query',(uri,pos)=>{
   if (!(uri instanceof v.Uri)|| !uri.fsPath.endsWith('a #.txt')) throw Error('Expected URI');
   return new Range(pos,pos.translate(0,3));
 });
 commands.registerCommand('example.fail',()=>{throw new Error('reported')});
 return {n:2,plus(x){return x+this.n}};
}
"#,
    )
    .unwrap();
    let mut manager = ExtensionHostManager::new(root.path().to_owned());
    manager.profile = Some(root.path().join("profile"));
    manager.set_workspace(root.path().to_owned());
    let info = manager
        .infos
        .iter()
        .find(|info| info.id == "test.caller")
        .unwrap()
        .clone();
    assert!(manager.start(&info));
    let limit = Instant::now() + Duration::from_secs(8);
    let mut passed = false;
    while !passed && Instant::now() < limit {
        for event in manager.poll() {
            match event.value["type"].as_str().unwrap_or_default() {
                "executeCommand" => manager.forward(&event.extension, &event.value).unwrap(),
                "error" | "hostExited" => panic!("{}: {}", event.extension, event.value),
                "message" => passed = event.value["message"] == "verified",
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(passed);
    assert!(manager.extension_commands().contains("example.fail"));
    manager.stop("test.worker");
    assert!(!manager.extension_commands().contains("example.fail"));
    assert!(
        manager
            .forward(
                "test.caller",
                &json!({"id":99,"type":"executeCommand","command":"missing"})
            )
            .is_err()
    );
    drop(manager);
    assert_eq!(fs::read_to_string(caller.join("disposed")).unwrap(), "ok");
}
