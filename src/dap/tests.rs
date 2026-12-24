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
#[test]
fn inline_transport_preserves_sequence_and_disconnects_once() {
    let mut client = DapClient::inline();
    let seq = client.initialize("demo");
    let emitted = client.take_output();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0]["arguments"]["adapterID"], "demo");
    client.receive(
        json!({"type":"response","command":"initialize","request_seq":seq,"success":true}),
    );
    assert_eq!(client.poll()[0]["request_seq"], seq);
    client.disconnect(false);
    client.disconnect(true);
    let messages = client.take_output();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["command"], "disconnect");
    assert_eq!(messages[0]["arguments"]["terminateDebuggee"], false);
}

fn serve_fixture(stream: impl Read + std::io::Write) {
    let mut stream = BufReader::new(stream);
    let mut header = String::new();
    stream.read_line(&mut header).unwrap();
    let len = header
        .strip_prefix("Content-Length: ")
        .unwrap()
        .trim_end()
        .parse()
        .unwrap();
    header.clear();
    stream.read_line(&mut header).unwrap();
    assert!(header.trim().is_empty());
    let mut body = vec![0; len];
    stream.read_exact(&mut body).unwrap();
    let query: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(query["arguments"]["expression"], "a + 日本語");
    let reply=json!({"request_seq":query["seq"],"type":"response","command":"evaluate","success":true,"body":{"result":"42"}}).to_string();
    write!(
        stream.get_mut(),
        "Content-Length: {}\r\n\r\n{}",
        reply.len(),
        reply
    )
    .unwrap();
    stream.get_mut().flush().unwrap();
}
fn verify_local_transport(mut client: DapClient) {
    client.capture(true);
    let seq = client.evaluate("a + 日本語", Some(2), "watch");
    let outbound = client.take_output();
    assert_eq!(outbound.len(), 1);
    assert_eq!(outbound[0]["seq"], seq);
    let mut driver = Driver {
        client,
        queue: vec![],
    };
    assert_eq!(driver.response(seq)["body"]["result"], "42");
}
#[test]
fn adapter_server_is_local_and_queues_requests_while_opening() {
    assert!(DapClient::server("192.0.2.1", 4000).is_err());
    assert!(DapClient::server("::", 4000).is_err());
    assert!(DapClient::server("localhost", 0).is_err());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || serve_fixture(listener.accept().unwrap().0));
    verify_local_transport(DapClient::server("127.0.0.1", port).unwrap());
    thread.join().unwrap();
}
#[cfg(unix)]
#[test]
fn local_debug_socket_preserves_content_length() {
    assert!(DapClient::pipe("relative").is_err());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("adapter.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let thread = std::thread::spawn(move || serve_fixture(listener.accept().unwrap().0));
    verify_local_transport(DapClient::pipe(path.to_str().unwrap()).unwrap());
    thread.join().unwrap();
}
