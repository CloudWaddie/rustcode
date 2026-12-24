use super::*;

fn fixture() -> Value {
    json!({
        "nbformat":4,"nbformat_minor":5,
        "metadata":{"kernelspec":{"display_name":"Local","language":"python","name":"not-a-command"},"extra":42},
        "cells":[
            {"cell_type":"markdown","id":"first","source":["# Title\n","introduction"],"metadata":{"tags":["one"]},"attachments":{"plot.jpg":{"image/jpeg":"example"}}},
            {"cell_type":"code","id":"next","source":"x = '☃'\nprint(x)","metadata":{"vendor":{"key":[1,2,3]}},"execution_count":4,"outputs":[{"output_type":"stream","name":"stdout","text":["☃\n"]}]},
            {"cell_type":"code","id":"another","source":["x + 'é'"],"metadata":{},"execution_count":null,"outputs":[]}
        ]
    })
}
fn view() -> View {
    View {
        doc: Document::parse(&fixture().to_string()).unwrap(),
        ..Default::default()
    }
}
fn decoded(doc: &mut Document) -> Value {
    serde_json::from_str(&doc.serialize()).unwrap()
}

#[test]
fn source_edit_preserves_json_types_attachments_and_extra_metadata() {
    let source = format!("{}\n", serde_json::to_string_pretty(&fixture()).unwrap());
    let mut doc = Document::parse(&source).unwrap();
    assert_eq!(doc.serialize(), source);
    doc.cells[1].source.push_str("\n# new");
    let saved = decoded(&mut doc);
    let mut expected = fixture();
    expected["cells"][1]["source"] = json!("x = '☃'\nprint(x)\n# new");
    assert_eq!(saved, expected);
    assert_eq!(doc.cells[0].title(), "Title");
    assert_eq!(doc.breadcrumbs(2), [0, 2]);
    assert_eq!(doc.section_end(0), 3);
}

#[test]
fn legacy_and_duplicate_ids_do_not_alias_editor_or_kernel_state() {
    let mut data = fixture();
    data["cells"][2]["id"] = json!("next");
    let mut doc = Document::parse(&data.to_string()).unwrap();
    assert_ne!(doc.cells[1].key, doc.cells[2].key);
    let saved = decoded(&mut doc);
    assert_ne!(saved["cells"][1]["id"], saved["cells"][2]["id"]);
    assert_eq!(saved["cells"][2]["id"], doc.cells[2].key);
    data["nbformat_minor"] = json!(4);
    data["cells"] = json!([]);
    let mut doc = Document::parse(&data.to_string()).unwrap();
    doc.insert(0, Kind::Code, "test");
    assert!(decoded(&mut doc)["cells"][0].get("id").is_none());
}

#[test]
fn malformed_notebooks_retain_the_original_source() {
    for raw in [
        "{",
        r#"{"nbformat":3,"cells":[]}"#,
        r#"{"nbformat":4,"cells":[{"cell_type":"code","source":13}]}"#,
        r#"{"nbformat":4,"cells":[{"cell_type":"code","source":[],"metadata":8}]}"#,
    ] {
        let mut tab = EditorTab::untitled(1);
        tab.title.push_str(".ipynb");
        tab.content = raw.into();
        let mut v = tab.take_book();
        assert!(v.error.is_some());
        v.modified = true;
        assert!(!tab.store_book(v));
        assert_eq!(tab.content, raw);
    }
}

#[test]
fn cell_edit_is_one_undo_transaction_and_survives_raw_source_switch() {
    let mut tab = EditorTab::untitled(1);
    tab.title.push_str(".ipynb");
    tab.content = fixture().to_string();
    tab.saved = tab.content.clone();
    tab.preview = true;
    let mut v = tab.take_book();
    v.select(1, false);
    v.duplicate(false);
    assert_eq!(v.doc.cells.len(), 4);
    assert_ne!(v.doc.cells[1].key, v.doc.cells[2].key);
    assert!(tab.store_book(v));
    assert!(tab.dirty() && !tab.preview);
    assert!(tab.undo_edit(false));
    assert_eq!(tab.content, tab.saved);
    assert_eq!(tab.take_book().doc.cells.len(), 3);
    assert!(tab.undo_edit(true));
    tab.notebook_source = true;
    assert!(!tab.notebook_editor());
    assert_eq!(tab.take_book().doc.cells.len(), 4);
}

#[test]
fn joins_split_at_unicode_cursor_and_section_moves_keep_outputs() {
    let mut v = view();
    v.edit(1, Some(7));
    v.split();
    assert_eq!(v.doc.cells[1].source, "x = '☃'");
    assert_eq!(v.doc.cells[2].source, "print(x)");
    v.join(true);
    assert_eq!(v.doc.cells[1].source, "x = '☃'\nprint(x)");
    v.select(2, true);
    v.move_cells(true);
    assert_eq!(v.range(), 0..2);
    assert_eq!(v.doc.cells[2].title(), "Title");
    assert_eq!(output::full_text(&v.doc.cells[0]), "☃\n");
    v.doc.cells[0].collapse(false, true);
    assert!(v.doc.cells[0].output_hidden());
    v.doc.cells[0].collapse(false, false);
    assert_eq!(
        v.doc.cells[0].raw["metadata"],
        fixture()["cells"][1]["metadata"]
    );
}

#[test]
fn only_selected_python_sources_become_jobs() {
    let mut v = view();
    let jobs = v.execute("nb-run-all").unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].key, "next");
    v.select(1, false);
    let jobs = v.execute("nb-run-next").unwrap();
    assert_eq!(v.selected, 2);
    assert_eq!(jobs.len(), 1);
    assert_eq!(v.execute("nb-run-next").unwrap().len(), 1);
    assert_eq!(v.selected, 3);
    assert!(v.editing);
    assert!(v.execute("nb-run").unwrap().is_empty());
    v.doc.cells[1].set_language(Some("rust"));
    assert!(v.execute("nb-run-all").is_err());
}

#[test]
fn trust_scope_requires_real_parent_folder() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut scope = workspace::Scope::default();
    scope.add(root.path(), None).unwrap();
    let file = root.path().join("file.ipynb");
    let other = outside.path().join("other.ipynb");
    fs::write(&file, "{}").unwrap();
    fs::write(&other, "{}").unwrap();
    assert!(Owner::File(file).folder(&scope).is_some());
    assert!(Owner::File(other.clone()).folder(&scope).is_none());
    #[cfg(unix)]
    {
        let link = root.path().join("escape.ipynb");
        std::os::unix::fs::symlink(other, &link).unwrap();
        assert!(Owner::File(link).folder(&scope).is_none());
    }
}
