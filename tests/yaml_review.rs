//! Regression tests for the issue 06 reviews (`06-review-fable.md`,
//! `06-review-astra.md`) and the YAML rules of spec section 7.

#![allow(clippy::single_range_in_vec_init)]

use std::time::Instant;

use regex::bytes::Regex;
use sect_cli::format::{Query, Scope, Selection};
use sect_cli::yaml::select;

fn run_re(input: &[u8], pattern: &str, keys: bool, values: bool, scope: Scope) -> Selection {
    let re = Regex::new(pattern).unwrap();
    let is_match = |b: &[u8]| re.is_match(b);
    let q = Query {
        is_match: &is_match,
        keys,
        values,
        scope,
    };
    let s = select(input, &q);
    if let Err(e) = s.check(input.len()) {
        panic!("{e}: {s:?}");
    }
    s
}

fn exact(input: &str, text: &str, keys: bool, values: bool, scope: Scope) -> Selection {
    let pattern = format!("^{}$", regex::escape(text));
    run_re(input.as_bytes(), &pattern, keys, values, scope)
}

fn texts<'a>(input: &'a str, s: &Selection) -> Vec<&'a str> {
    s.members.iter().map(|r| &input[r.clone()]).collect()
}

// Fable O1, Astra: trailing comment lines deeper than the key belong to the
// block member.
#[test]
fn trailing_deeper_comments_belong_to_the_block_member() {
    let doc = "x:\n  a: 1\n  # tail\ny: 2";
    let s = exact(doc, "x", true, false, Scope::Own);
    assert_eq!(s.members, [0..18]);
    let doc = "top:\n  a: x\n  # last\nnext: z\n";
    let s = exact(doc, "top", true, false, Scope::Own);
    assert_eq!(s.members, [0..20]);
    // Blank lines between such comments stay; trailing blank lines do not;
    // a comment at the column of the next sibling is that sibling's.
    let doc = "x:\n  a:\n    b: 1\n    # deep\n\n  # mid\n\n# lead of y\ny: 2\n";
    assert_eq!(
        texts(doc, &exact(doc, "x", true, false, Scope::Own)),
        ["x:\n  a:\n    b: 1\n    # deep\n\n  # mid"]
    );
    assert_eq!(
        texts(doc, &exact(doc, "a", true, false, Scope::Own)),
        ["a:\n    b: 1\n    # deep"]
    );
    assert_eq!(
        texts(doc, &exact(doc, "b", true, false, Scope::Own)),
        ["b: 1"]
    );
    assert_eq!(
        texts(doc, &exact(doc, "y", true, false, Scope::Own)),
        ["# lead of y\ny: 2"]
    );
    // Sequence items: deeper than the `-`.
    let doc = "- a: 1\n  # in the item\n- b\n";
    assert_eq!(
        texts(doc, &exact(doc, "1", false, true, Scope::Parent(1))),
        ["- a: 1\n  # in the item"]
    );
    // The end of the document.
    let doc = "k:\n  v: 1\n  # end\n";
    assert_eq!(
        texts(doc, &exact(doc, "k", true, false, Scope::Own)),
        ["k:\n  v: 1\n  # end"]
    );
    // Not for flow collections or scalars at the same column.
    let doc = "k: [1]\n# not deeper\nz: 2\n";
    assert_eq!(
        texts(doc, &exact(doc, "k", true, false, Scope::Own)),
        ["k: [1]"]
    );
}

// Fable O2, Astra: an empty value is tested as the empty string, with a
// zero-width hit after the `:`.
#[test]
fn empty_values_are_tested_as_the_empty_string() {
    let s = run_re(b"spec:", "^$", true, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![0..5], vec![5..5]));
    let s = run_re(b"d:\n", "^$", false, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![0..2], vec![2..2]));
    let s = run_re(b"d:\n", "^$", true, false, Scope::Own);
    assert_eq!(s.members, Vec::<std::ops::Range<usize>>::new());
    // An empty item, an empty flow value, a value with only a tag.
    let s = run_re(b"- \n- x\n", "^$", true, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![0..1], vec![1..1]));
    let s = run_re(b"{a, b: }", "^$", true, true, Scope::Own);
    assert_eq!(s.members, [1..2, 4..6]);
    let s = run_re(b"t: !!null\n", "^$", true, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![0..9], vec![9..9]));
    // `~` and `null` are tested as written.
    let s = run_re(b"a: ~\nb: null\n", "^(~|null)$", true, true, Scope::Own);
    assert_eq!(s.hits, [3..4, 8..12]);
}

// Fable O3, Astra: the implicit key limit is 1024 characters, in block
// context and for a pair in a flow sequence only.
#[test]
fn implicit_key_limit_counts_characters() {
    let doc = format!("{}: ok\n", "é".repeat(600));
    let s = exact(&doc, "ok", true, true, Scope::Own);
    assert_eq!((s.members, s.error), (vec![0..doc.len() - 1], None));
    let doc = format!("{}: 1\n", "ж".repeat(1000));
    assert_eq!(exact(&doc, "1", true, true, Scope::Own).error, None);
    // Flow mappings have no limit (valid JSON).
    let doc = format!("{{\"{}\": 1}}", "k".repeat(1100));
    let s = exact(&doc, "1", true, true, Scope::Own);
    assert_eq!((s.members.len(), s.error), (1, None));
    // Over the limit in block context and in a flow sequence pair.
    let doc = format!("{}: 1\n", "k".repeat(1100));
    assert!(exact(&doc, "1", true, true, Scope::Own).error.is_some());
    let doc = format!("[{}: 1]", "k".repeat(1100));
    assert!(exact(&doc, "1", true, true, Scope::Own).error.is_some());
}

// Fable O4, Astra: a block scalar ends at the last byte of its last content
// line, trailing spaces and a tab-only line included.
#[test]
fn block_scalar_ends_at_the_last_content_line() {
    let doc = "a: |\n  x  \n";
    let s = exact(doc, "x  \n", true, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![0..10], vec![3..10]));
    // Suite Y79Y/001.
    let doc = "foo: |\n \t\nbar: 1\n";
    let s = exact(doc, "\t\n", true, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![0..9], vec![5..9]));
    // Trailing blank lines are not in it, also with keep chomping.
    let doc = "a: |+\n  x\n\n\nb: 1\n";
    let s = exact(doc, "x\n\n\n", true, true, Scope::Own);
    assert_eq!(s.members, [0..9]);
}

// Astra: members complete before a scanner error are kept.
#[test]
fn complete_members_before_a_scanner_error_are_kept() {
    let s = exact("[yes, @]", "yes", true, true, Scope::Own);
    assert_eq!(s.members, [1..4]);
    assert_eq!(s.error.map(|e| e.offset), Some(6));
    let s = exact("a: 1\nb: [x, `]\n", "1", true, true, Scope::Own);
    assert_eq!(s.members, [0..4]);
    assert_eq!(s.error.map(|e| e.offset), Some(12));
}

// Astra, Fable O5: characters that YAML prohibits are an error at their byte.
#[test]
fn prohibited_characters_are_an_error_at_their_byte() {
    for (doc, at) in [
        ("a: a\u{81}b\n", 4),
        ("a: 1\n# \u{7f}\n", 7),
        ("a: \"x\u{1}\"\n", 5),
        ("a: 1\nb: x\u{fffe}\n", 9),
        ("k: |\n  \u{8}\n", 7),
    ] {
        let s = exact(doc, "1", true, true, Scope::Own);
        assert_eq!(s.error.as_ref().map(|e| e.offset), Some(at), "{doc:?}");
    }
    let s = exact("a: 1\nb: x\u{9f}\n", "1", true, true, Scope::Own);
    assert_eq!(s.members, [0..4]);
    // NEL, tab, BOM at the start and other printable characters are valid.
    let doc = "\u{feff}a: \"x\u{85}\ty\"\nb: \u{a0}é\n";
    assert_eq!(exact(doc, "x\u{85}\ty", true, true, Scope::Own).error, None);
    // A bad %TAG prefix.
    assert!(
        exact("%TAG ! \"\n---\na\n", "a", true, true, Scope::Own)
            .error
            .is_some()
    );
    assert_eq!(
        exact(
            "%TAG !e! tag:e.com,2000:\n---\n!e!x a\n",
            "a",
            true,
            true,
            Scope::Own
        )
        .error,
        None
    );
}

// Gap 7: a pair in a flow sequence is a member inside the item.
#[test]
fn a_flow_sequence_pair_is_a_member_inside_the_item() {
    let doc = ": [: a]";
    let s = exact(doc, "a", true, true, Scope::Parent(1));
    assert_eq!(s.members, [3..6]);
    let doc = "k: [b: c]";
    assert_eq!(
        texts(doc, &exact(doc, "c", true, true, Scope::Parent(1))),
        ["b: c"]
    );
    assert_eq!(
        texts(doc, &exact(doc, "c", true, true, Scope::Parent(2))),
        ["k: [b: c]"]
    );
}

// Gap 9: a root scalar is the scalar token only.
#[test]
fn a_root_scalar_is_the_token_only() {
    let doc = "# lead\n--- !t &a text\n";
    let s = exact(doc, "text", true, true, Scope::Top);
    assert_eq!(texts(doc, &s), ["text"]);
    let s = exact("# lead\nx\n", "x", true, true, Scope::Own);
    assert_eq!(s.members, [7..8]);
}

// Gap 10: anchors belong to one document.
#[test]
fn an_alias_to_an_earlier_document_is_an_error() {
    let s = exact("&a x\n---\n*a\n", "x", true, true, Scope::Own);
    assert_eq!(s.members, [3..4]);
    assert_eq!(s.error.map(|e| e.offset), Some(9));
}

// Fable idea 6: the fuzz seeds of the review.
#[test]
fn review_fuzz_seeds() {
    for doc in [
        ": ? a\n: b",
        "?\n::",
        "---\n?\n-\n: d",
        "&q[? : r]",
        "?\n",
        "...\n-",
    ] {
        for scope in [Scope::Own, Scope::Parent(1), Scope::Top] {
            let s = run_re(doc.as_bytes(), ".|^$", true, true, scope);
            assert_eq!(s.error, None, "{doc:?}");
        }
    }
    let s = run_re(b" a: 1\nb: 2", ".", true, true, Scope::Own);
    assert_eq!(s.error.map(|e| e.offset), Some(6));
    // Suite 6PBE: a sequence item under a complex key keeps its dash.
    let doc = "---\n?\n- a\n- b\n:\n- c\n- d\n";
    let s = run_re(doc.as_bytes(), "^a$", true, true, Scope::Own);
    assert_eq!(texts(doc, &s), ["- a"]);
}

// Fable N1, rule "Time": a long line is linear.
#[test]
fn one_megabyte_one_line_json_in_time() {
    let mut doc = String::from("[");
    while doc.len() < 1_000_000 {
        doc.push_str("{\"key\": [1, 2, {\"x\": \"value\"}]}, ");
    }
    doc.push_str("0]");
    let t = Instant::now();
    let s = exact(&doc, "absent", true, true, Scope::Own);
    assert_eq!(s.error, None);
    assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
}

// Rule "Time": the matcher is called at most one time for each token, in
// source order.
#[test]
fn one_matcher_call_for_each_token_in_order() {
    let doc = "a: 1\nb:\n- [x, {y: z}]\n- \"q\"\nc: |\n  t\n";
    let seen = std::cell::RefCell::new(Vec::new());
    let is_match = |b: &[u8]| {
        seen.borrow_mut()
            .push(String::from_utf8_lossy(b).into_owned());
        false
    };
    let q = Query {
        is_match: &is_match,
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    select(doc.as_bytes(), &q);
    assert_eq!(
        seen.into_inner(),
        ["a", "1", "b", "x", "y", "z", "q", "c", "t\n"]
    );
}

// Confirmation review N2: the parser error at a `---` line comes before a
// later scanner error, and it is the one reported.
#[test]
fn a_parser_error_before_a_later_scanner_error_is_reported() {
    for doc in [
        "- [a\n---\nz: 26\n",
        "? [a\n---\nz: 26\n",
        "? {a: 1\n---\nz: 26\n",
        "[a\n---\nz: 26\n",
    ] {
        let s = exact(doc, "a", true, true, Scope::Own);
        assert_eq!(
            s.error.map(|e| e.offset),
            Some(doc.find("---").unwrap()),
            "{doc:?}"
        );
    }
    // A scanner error after queued tokens still keeps the members before it.
    let s = exact("[yes, @]", "yes", true, true, Scope::Own);
    assert_eq!(
        (s.members, s.error.map(|e| e.offset)),
        (vec![1..4], Some(6))
    );
}
