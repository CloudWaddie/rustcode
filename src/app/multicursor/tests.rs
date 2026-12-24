use super::*;

#[test]
fn merge_overlaps_and_identical_carets_but_preserve_order() {
    let mut spans = vec![(8, 5), (3, 3), (0, 2), (7, 10), (3, 3), (22, 22)];
    normalize(&mut spans, 12);
    assert_eq!(spans, [(10, 5), (3, 3), (0, 2), (12, 12)]);
    let mut spans = vec![(0, 1), (1, 2), (2, 3)];
    normalize(&mut spans, 3);
    assert_eq!(spans, [(0, 1), (1, 2), (2, 3)]);
}

#[test]
fn adding_next_wraps_and_preserves_primary_and_seed_rules() {
    let doc = Index::new("foo Foo food foo");
    let query = matching::Query::default();
    let start = [(13, 16)];
    assert_eq!(
        occurrences(&doc, &start, Pick::Next, true, &query, MAX),
        [(13, 16), (0, 3)]
    );
    assert_eq!(
        occurrences(&doc, &start, Pick::Previous, false, &query, MAX),
        [(13, 16), (8, 11)]
    );
    assert_eq!(
        occurrences(&doc, &start, Pick::Skip, true, &query, MAX),
        [(0, 3)]
    );
    assert_eq!(
        occurrences(&doc, &start, Pick::All, false, &query, MAX),
        [(13, 16), (0, 3), (4, 7), (8, 11)]
    );
}

#[test]
fn vertical_goals_and_deletion_use_scalar_positions_and_graphemes() {
    let doc = Index::new("ab\tc\nx\nabcde\n🇫🇷e\u{301}\n");
    assert_eq!(doc.visual_column(3, 4), 4);
    assert_eq!(doc.at_column(1, 4, 4), 6);
    assert_eq!(doc.at_column(2, 4, 4), 11);
    let at = doc.start(3);
    assert_eq!(doc.step(at, true), at + 2);
    assert_eq!(doc.step(at + 4, false), at + 2);
    for i in 0..=doc.len {
        assert_eq!(doc.position(doc.byte(i)), i);
    }
}

#[test]
fn replacing_three_unicode_ranges_keeps_all_subsequent_characters() {
    let mut text = String::from("文 → abc → 😊");
    let mut spans = vec![(4, 7), (10, 11), (0, 1)];
    let mut marks = typing::Pairs::default();
    for c in ["H", "é", "y"] {
        let doc = Index::new(&text);
        let edits = spans
            .iter()
            .map(|p| typing::Edit::plain(doc.bytes(*p), c.to_string()))
            .collect();
        spans = typing::apply_many(&mut text, edits, &mut marks);
    }
    assert_eq!(text, "Héy → Héy → Héy");
    assert_eq!(spans, [(9, 9), (15, 15), (3, 3)]);
}

#[test]
fn ten_thousand_carets_shift_once_and_do_not_drop_text() {
    let mut text = "a\n".repeat(MAX);
    let edits = (0..MAX)
        .rev()
        .map(|i| typing::Edit::plain(2 * i..2 * i + 1, "234".into()))
        .collect();
    let spans = typing::apply_many(&mut text, edits, &mut typing::Pairs::default());
    assert_eq!(text, "234\n".repeat(MAX));
    assert_eq!(spans.len(), MAX);
    assert_eq!(spans[0].1, 4 * MAX - 1);
    assert_eq!(spans[MAX - 1].1, 3);
}
