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
