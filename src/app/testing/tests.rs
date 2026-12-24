use super::*;

fn found(name: &str, runner: Runner, text: &str) -> Vec<Item> {
    discover::collect(
        &Path::new("/tests").join(name),
        text,
        Source::Native("/tests".into(), runner),
    )
}
#[test]
fn rust_attributes_and_nested_suites_exclude_examples() {
    let items = found(
        "src/lib.rs",
        Runner::Cargo,
        r##"
        const EXAMPLE: &str = "#[test] fn invalid() {}";
        #[cfg(test)]
        mod tests {
            #[test]
            #[ignore = "slow"]
            fn addition() {}
            #[tokio::test(flavor = "current_thread")]
            async fn works() {}
        }
        fn ordinary(){}
    "##,
    );
    assert_eq!(
        items
            .iter()
            .map(|item| item.label.as_str())
            .collect::<Vec<_>>(),
        ["src/lib.rs", "tests", "addition", "works"]
    );
    assert_eq!(items[2].selector, "tests::addition");
    assert_eq!(items[3].line, Some(8));
    assert_eq!(items[2].id.parent(), Some(items[1].id.clone()));
}
#[test]
fn test_discovery_uses_node_ranges_and_scoped_identities() {
    let items = found(
        "app.spec.ts",
        Runner::Vitest,
        r#"
        // it('skipped', () => {})
        const name = "test('fake', pass)";
        describe("math",()=>{
          test.skip("adds", () => {
            expect(1+1).toEqual(2);
          });
        });
        describe("math2",()=>{it("adds", () => {});});
    "#,
    );
    assert_eq!(items.len(), 5);
    assert_eq!(items[2].selector, "math adds");
    assert_eq!(items[2].line, Some(4));
    assert_eq!(items[2].end, 6);
    assert_ne!(items[2].id, items[4].id);
    let go = found(
        "test_test.go",
        Runner::Go,
        "package a\nfunc TestMain(m *testing.M){}\nfunc Testing(){}\nfunc TestRead(t *testing.T){}",
    );
    assert_eq!(go.len(), 2);
    assert_eq!(go[1].label, "TestRead");
}
#[test]
fn python_classes_and_decorators_keep_real_names() {
    let text = "import unittest\nclass Numbers(unittest.TestCase):\n    @unittest.skip('x')\n    def test_square(self):\n        pass\n";
    let items = found("test_case.py", Runner::Pytest, text);
    assert_eq!(items.len(), 3);
    assert_eq!(items[2].selector, "Numbers.test_square");
    assert_eq!(
        items[2].id.source,
        Source::Native("/tests".into(), Runner::Unittest)
    );
    let pytest = found(
        "test_case.py",
        Runner::Pytest,
        "class TestCase:\n    async def test_math(self):\n        assert 2 == 2\n",
    );
    assert_eq!(pytest[2].selector, "TestCase::test_math");
}
#[test]
fn skipped_cases_are_not_passes_and_groups_sum_durations() {
    let mut state = State::default();
    let items = found(
        "app.spec.js",
        Runner::Node,
        r#"test("a",()=>{});test("b",()=>{});test("c",()=>{});"#,
    );
    state.native = items.clone();
    state.rebuild();
    state.history.push_back(Report::default());
    for (i, status) in [Status::Passed, Status::Skipped, Status::Failed]
        .into_iter()
        .enumerate()
    {
        state.update_result(Update::Status(
            items[i + 1].id.clone(),
            status,
            Some(i as f64),
            Vec::new(),
        ));
    }
    state.aggregate();
    assert_eq!(state.history[0].counts(), (1, 1, 1));
    assert_eq!(state.badge(), 1);
    assert_eq!(state.status(&items[0].id), Status::Failed);
    assert_eq!(state.result(&items[0].id).unwrap().duration, Some(3.));
}
#[test]
fn cancel_does_not_leave_cases_running_or_erase_completed_results() {
    let mut state = State::default();
    let items = found(
        "test_values.py",
        Runner::Pytest,
        "def test_ok(): pass\ndef test_slow(): pass\n",
    );
    state.native = items.clone();
    state.rebuild();
    state.history.push_back(Report::default());
    state.started = Some(Instant::now());
    state.update_result(Update::Status(
        items[1].id.clone(),
        Status::Passed,
        Some(2.),
        Vec::new(),
    ));
    state.update_result(Update::Status(
        items[2].id.clone(),
        Status::Running,
        None,
        Vec::new(),
    ));
    state.finish(true);
    assert_eq!(state.status(&items[1].id), Status::Passed);
    assert_eq!(state.status(&items[2].id), Status::Unset);
    assert!(state.history[0].canceled);
}
#[test]
fn output_limit_respects_unicode_boundaries() {
    let mut output = String::new();
    append(&mut output, "🌍🌍🌍", 9);
    assert_eq!(output, "🌍🌍\n… Output truncated\n");
    append(&mut output, "x", 9);
    assert!(!output.ends_with('x'));
}
fn run_script(file: &str, runner: Runner, text: &str) -> Report {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(file);
    fs::write(&path, text).unwrap();
    let source = Source::Native(dir.path().to_owned(), runner);
    let items = discover::collect(&path, text, source.clone());
    let python = std::env::var("RUST_CODE_PYTHON").unwrap_or_default();
    let worker = runner::Worker::start(
        source,
        items.into_iter().filter(|i| !i.branch).collect(),
        true,
        python,
    );
    let mut state = State::default();
    state.history.push_back(Report::default());
    loop {
        let update = worker.rx.recv_timeout(Duration::from_secs(15)).unwrap();
        if matches!(update, Update::End) {
            break;
        }
        state.update_result(update);
    }
    state.history.pop_front().unwrap()
}
#[test]
#[ignore = "runs Node.js with node:test"]
fn node_test_assertions_keep_location_and_values() {
    let report = run_script(
        "example.test.js",
        Runner::Node,
        r#"const test = require('node:test');
const assert = require('node:assert/strict');
test('pass', () => {});
test('fail', () => { assert.equal(3,4); });
test.skip('skip', () => {});
"#,
    );
    assert_eq!(report.counts(), (1, 1, 1), "{}", report.output);
    let message = report
        .cases
        .values()
        .find_map(|r| r.messages.first())
        .unwrap();
    assert_eq!(message.values(), Some(("4", "3")));
    assert_eq!(message.line, Some(3));
}
#[test]
#[ignore = "runs the Python unittest runner"]
fn python_unittest_tracks_skipped_and_failed_tests() {
    let report = run_script(
        "test_case.py",
        Runner::Unittest,
        r#"import unittest
class Numbers(unittest.TestCase):
    def test_ok(self):
        self.assertEqual(6, 6)
    def test_bad(self):
        self.assertEqual(1, 2)
    @unittest.skip("not available")
    def test_skip(self):
        pass
"#,
    );
    assert_eq!(report.counts(), (1, 1, 1), "{}", report.output);
    let message = report
        .cases
        .values()
        .find_map(|r| r.messages.first())
        .unwrap();
    assert_eq!(message.line, Some(5));
}
