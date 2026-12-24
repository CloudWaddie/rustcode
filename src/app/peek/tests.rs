use super::*;
use serde_json::json;
use std::time::Duration;

fn query(path: &Path, kind: Kind) -> Query {
    Query {
        view: 1,
        path: path.into(),
        line: 0,
        column: 7,
        scalar: 6,
        word: "name".into(),
        kind,
        destination: Destination::Peek,
    }
}
fn results(query: Query, open: Vec<(PathBuf, &str)>, locations: Option<Vec<Location>>) -> Results {
    let sources = engine::Sources {
        roots: vec![query.path.parent().unwrap().to_owned()],
        open: open.into_iter().map(|(p, t)| (p, t.to_owned())).collect(),
    };
    let worker = sources.start(query, locations);
    worker.receive.recv_timeout(Duration::from_secs(5)).unwrap()
}
#[test]
fn references_keep_both_matches_in_one_line_and_prefer_unsaved_buffers() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("lib.ts");
    fs::write(&path, "old text\n").unwrap();
    fs::write(folder.path().join("other.ts"), "const name = 1; names\n").unwrap();
    let mut hits = results(
        query(&path, Kind::References),
        vec![(path.clone(), "😺 a name + name\n")],
        None,
    );
    assert_eq!(hits.hits.len(), 3);
    assert_eq!(hits.groups.len(), 2);
    assert_eq!(hits.current().col, 5);
    assert_eq!(
        hits.rows(),
        vec![Row::File(0), Row::Hit(0), Row::Hit(1), Row::File(1)]
    );
    hits.move_tree(Key::ArrowDown);
    assert_eq!(hits.current().col, 12);
    hits.navigate(1);
    assert!(hits.groups[1].expanded);
    assert_eq!(hits.current().col, 6);
    hits.navigate(1);
    assert_eq!(hits.current().col, 5);
    hits.move_tree(Key::ArrowLeft);
    assert_eq!(hits.focus, Row::File(0));
    hits.move_tree(Key::ArrowLeft);
    assert!(!hits.groups[0].expanded);
    hits.remove(hits.focus);
    assert_eq!(hits.hits.len(), 1);
    assert_eq!(hits.rows(), vec![Row::Hit(0)]);
}
#[test]
fn location_links_use_selection_range_and_deduplicate() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a #文.ts");
    let link = json!({"targetUri":crate::lsp::file_uri(&path),"targetSelectionRange":{"start":{"line":0,"character":3},"end":{"line":0,"character":7}},"targetRange":{"start":{"line":0,"character":0}}});
    let loc = Location::from_json(&link).unwrap();
    assert_eq!(loc.path, path);
    assert_eq!(loc.col, 3);
    let list = results(
        query(&path, Kind::Definition),
        vec![(path.clone(), "😺 name\n")],
        Some(vec![loc.clone(), loc]),
    );
    assert_eq!(list.hits.len(), 1);
    let first = &list.hits[0];
    assert_eq!(&first.text[first.highlight.clone()], "name");
    assert!(
        Location::from_json(
            &json!({"uri":"data:text/plain,Hello","range":{"start":{"line":0,"character":1}}})
        )
        .is_none()
    );
}
#[test]
fn fallback_finds_exported_definitions_and_skips_build_products() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("use.ts");
    fs::create_dir(folder.path().join("node_modules")).unwrap();
    for name in ["module.ts", "node_modules/other.ts"] {
        fs::write(folder.path().join(name), "export function name() {}\n").unwrap();
    }
    let list = results(
        query(&path, Kind::Definition),
        vec![(path.clone(), "name()")],
        None,
    );
    assert_eq!(list.hits.len(), 1);
    assert_eq!(list.current().col, 16);
    assert!(list.current().path.ends_with("module.ts"));
}
