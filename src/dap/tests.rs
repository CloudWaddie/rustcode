//! End to end test with the same stdio transport and adapter as the UI.
use super::*;

struct Driver {
    client: DapClient,
    queue: Vec<Value>,
}
impl Driver {
    fn wait(&mut self, match_message: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.queue.extend(self.client.poll());
            if let Some(i) = self.queue.iter().position(&match_message) {
                return self.queue.remove(i);
            }
            assert!(
                Instant::now() < deadline && !self.client.ended,
                "Adapter stopped responding. {:#?}",
                self.queue
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn response(&mut self, seq: u64) -> Value {
        let reply = self.wait(|v| v["request_seq"] == seq);
        assert_eq!(reply["success"], true, "{reply}");
        reply
    }
    fn query(&mut self, command: &str, args: Value) -> Value {
        let id = self.client.request(command, args);
        self.response(id)["body"].take()
    }
    fn event(&mut self, name: &str) -> Value {
        self.wait(|v| v["event"] == name)["body"].take()
    }
}

#[test]
#[ignore = "requires a local Node.js 22+ runtime"]
fn node_adapter_breakpoints_scopes_evaluation_stepping_and_exit() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("calculate # café.cjs");
    std::fs::write(
        &file,
        r#"function sum(input){
    let result = input.a + input.b;
    console.log(result);
    return result;
}
sum({a:1,b:1});
sum({a:20,b:22});
"#,
    )
    .unwrap();
    let client = DapClient::spawn(
        "node",
        &[
            "--input-type=commonjs".into(),
            "-e".into(),
            include_str!("../app/debugging/node.cjs").into(),
        ],
        dir.path(),
    )
    .unwrap();
    let mut d = Driver {
        client,
        queue: vec![],
    };
    let seq = d.client.initialize("node");
    assert_eq!(
        d.response(seq)["body"]["supportsConfigurationDoneRequest"],
        true
    );
    d.query("launch", json!({"program":file,"cwd":dir.path()}));
    d.event("initialized");
    let applied = d.query(
        "setBreakpoints",
        json!({"source":{"path":file},"breakpoints":[{"line":3,"condition":"result > 10"}]}),
    );
    assert_eq!(applied["breakpoints"][0]["verified"], true);
    d.query("configurationDone", json!({}));
    assert_eq!(d.event("stopped")["reason"], "breakpoint");
    let trace = d.query("stackTrace", json!({"threadId":1}));
    let first = &trace["stackFrames"][0];
    assert_eq!(first["source"]["path"], file.to_str().unwrap());
    assert_eq!(first["line"], 3);
    let frame = first["id"].as_u64().unwrap();
    let scopes = d.query("scopes", json!({"frameId":frame}));
    let local = &scopes["scopes"][0]["variablesReference"];
    let vars = d.query("variables", json!({"variablesReference":local}));
    let binding = |name: &str| {
        vars["variables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == name)
            .unwrap()
    };
    let nested = binding("input")["variablesReference"].as_u64().unwrap();
    assert_eq!(binding("result")["value"], "42");
    let kids = d.query("variables", json!({"variablesReference":nested}));
    assert_eq!(kids["variables"][0]["value"], "20");
    let value = d.query(
        "evaluate",
        json!({"expression":"result + 5","frameId":frame,"context":"watch"}),
    );
    assert_eq!(value["result"], "47");
    d.query(
        "setVariable",
        json!({"variablesReference":local,"name":"result","value":"48"}),
    );
    let value = d.query(
        "evaluate",
        json!({"expression":"result","frameId":frame,"context":"hover"}),
    );
    assert_eq!(value["result"], "48");
    d.query("next", json!({"threadId":1}));
    d.event("continued");
    assert_eq!(d.event("stopped")["reason"], "step");
    let trace = d.query("stackTrace", json!({"threadId":1}));
    assert_eq!(trace["stackFrames"][0]["line"], 4);
    d.query("continue", json!({"threadId":1}));
    d.event("continued");
    assert_eq!(d.event("exited")["exitCode"], 0);
    d.event("terminated");
    let output = d
        .queue
        .iter()
        .filter(|v| v["body"]["category"] == "stdout")
        .map(|v| v["body"]["output"].as_str().unwrap())
        .collect::<String>();
    assert_eq!(output.replace('\r', ""), "2\n48\n");
}
