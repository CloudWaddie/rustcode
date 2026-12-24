use super::*;
fn color(job: &LayoutJob, byte: usize) -> Color32 {
    job.sections
        .iter()
        .find(|s| s.byte_range.contains(&ByteIndex(byte)))
        .unwrap()
        .format
        .color
}
fn assert_coverage(job: &LayoutJob, text: &str) {
    assert_eq!(job.text, text);
    let mut offset = 0;
    for s in &job.sections {
        let a = s.byte_range.start.0;
        let b = s.byte_range.end.0;
        assert_eq!(a, offset);
        assert!(a < b && text.get(a..b).is_some());
        offset = b;
    }
    assert_eq!(offset, text.len());
}

#[test]
fn grammars_support_incomplete_and_non_ascii_documents() {
    for ext in [
        "rs", "py", "ts", "tsx", "js", "jsonc", "html", "css", "c", "cpp", "java", "go", "sh",
        "toml", "cs", "php", "yaml", "lua",
    ] {
        let source = "// 日本語 ☕\nlet λ = \u{60}café\u{60}; a(\"🐉\", { [ \n\x00";
        let cache = Cache::default();
        let snapshot = cache.get(source, ext, true);
        assert_coverage(&snapshot.job, source);
        assert!(cache.0.borrow().as_ref().unwrap().tree.is_some(), "{ext}");
    }
    for ext in ["md", "diff", "sql", "txt"] {
        let text = "a[^é] -- select *\n# Title\n**bold** + _italic_ ☕\n";
        assert_coverage(&highlight_job(text, ext), text);
    }
}

#[test]
fn match_only_structural_brackets_in_both_directions() {
    let source = "foo( /* ) */ r#\"(])\"#, \n   [1, \"(\", 3] // }\n)";
    let cache = Cache::default();
    let doc = cache.get(source, "rs", true);
    assert_eq!(doc.brackets.len(), 4);
    assert_eq!(doc.matching_bracket(0, 3), Some((0, 3, 2, 0)));
    assert_eq!(doc.matching_bracket(2, 1), Some((2, 0, 0, 3)));
    assert_eq!(doc.matching_bracket(0, 8), None);
    let l = source.find('[').unwrap();
    assert_ne!(color(&doc.job, 3), color(&doc.job, l));
    assert!(doc.in_literal(source.find("])").unwrap()));
    let uncolored = cache.get(source, "rs", false);
    assert_eq!(uncolored.matching_bracket(0, 3), doc.matching_bracket(0, 3));
    assert_eq!(color(&uncolored.job, 3), color(&uncolored.job, l));
}

#[test]
fn embedded_languages_and_interpolations_share_the_document_offsets() {
    let text =
        "<script>const v = \u{60}hello \u{24}{foo(1)}\u{60}</script><style>a {color: red;}</style>";
    let cache = Cache::default();
    let doc = cache.get(text, "html", true);
    assert_eq!(doc.brackets.len(), 6);
    assert_eq!(doc.brackets[0].byte, text.find('{').unwrap());
    assert_eq!(doc.brackets[0].partner, text.find('}'));
    assert_eq!(doc.brackets[4].byte, text.rfind('{').unwrap());
    assert_coverage(&doc.job, text);
    let markdown = "# Café\n~~~rust\nfn foo() { println!(\"hi\"); }\n~~~\n[site](https://a.b)\n";
    let doc = cache.get(markdown, "md", true);
    assert_eq!(doc.brackets.len(), 6);
    assert_coverage(&doc.job, markdown);
    assert!(
        doc.job
            .sections
            .iter()
            .any(|s| s.format.underline != Stroke::NONE)
    );
    let py = "f'hello, {str(x)}'";
    let doc = cache.get(py, "py", true);
    assert_eq!(doc.brackets.len(), 4);
    assert_eq!(doc.brackets[0].byte, py.find('{').unwrap());
}

#[test]
fn changes_reuse_trees_and_keep_utf8_boundaries() {
    let cache = Cache::default();
    for text in [
        "let x = \"🎈\";",
        "let x = \"🎉\";",
        "fn main() {\nlet λ = \"🎉\";\n}",
        "fn main() {\nlet 日 = \"🎉\";\n}",
        "",
        "è",
        "é",
        "🦀",
    ] {
        let doc = cache.get(text, "rs", true);
        assert!(Rc::ptr_eq(&doc, &cache.get(text, "rs", true)));
        let fresh = highlight_job(text, "rs");
        assert_eq!(doc.job.sections, fresh.sections);
        assert_coverage(&doc.job, text);
    }
}

#[test]
fn semantic_ranges_are_utf16_and_preserve_intervening_formats() {
    let source = "let s = \"☕\";\nlet q = \"🎉\"; x = foo(42); // note\n";
    let doc = Cache::default().get(source, "rs", true);
    let before_x = source
        .split('\n')
        .nth(1)
        .unwrap()
        .split('x')
        .next()
        .unwrap();
    let spans = [
        (0, 4, 1, "type".into()),
        (1, before_x.encode_utf16().count(), 1, "parameter".into()),
        (1, usize::MAX, 2, "type".into()),
        (8, 0, 4, "class".into()),
    ];
    let job = doc.layout(&spans);
    assert_coverage(&job, source);
    assert_eq!(
        color(&job, source.find('x').unwrap()),
        semantic_token_color("parameter")
    );
    for word in ["let", "\"☕\"", "\"🎉\"", "foo", "42", "// note"] {
        let at = source.find(word).unwrap();
        assert_eq!(color(&job, at), color(&doc.job, at), "{word}");
    }
}

#[test]
fn nested_scopes_follow_parse_nodes() {
    let doc = Cache::default().get(
        "class A:\n    def example(self):\n        print('x')\n        return True\n",
        "py",
        true,
    );
    assert!(doc.scopes.contains(&(0, 3)));
    assert!(doc.scopes.contains(&(1, 3)));
}
#[test]
fn diagnostics_and_signature_help_skip_noncode_and_completed_calls() {
    let cache = Cache::default();
    let source = "fn main() {\n    foo(\",\", vec![1,2], 3);\n    // ( } ]\n}\n";
    let doc = cache.get(source, "rs", true);
    assert!(doc.diagnostics.is_empty(), "{:?}", doc.diagnostics);
    assert_eq!(doc.call_at(0, 8), None);
    assert_eq!(doc.call_at(1, 23), Some(("foo", 3)));
    assert_eq!(doc.call_at(1, 28), None);
    let doc = cache.get("foo(", "rs", true);
    assert_eq!(doc.diagnostics.len(), 1);
    assert!(
        cache
            .get("# A [ unfinished", "md", true)
            .diagnostics
            .is_empty()
    );
    let text = "{\n // comment\n \"x\":true,\n}";
    assert!(cache.get(text, "jsonc", true).diagnostics.is_empty());
    assert_eq!(cache.get(text, "json", true).diagnostics.len(), 1);
    assert_eq!(
        cache
            .get("{\"key\": 3 \"bad\": 5}", "jsonc", true)
            .diagnostics
            .len(),
        1
    );
}
