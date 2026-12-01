#![allow(clippy::single_range_in_vec_init)]

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::xml::select;
use std::time::Instant;

fn checked(input: &[u8], query: Query<'_>) -> Selection {
    let result = select(input, &query);
    result.check(input.len()).unwrap();
    result
}

fn slices<'a>(input: &'a [u8], spans: &[std::ops::Range<usize>]) -> Vec<&'a str> {
    spans
        .iter()
        .map(|span| std::str::from_utf8(&input[span.clone()]).unwrap())
        .collect()
}

#[test]
fn selects_qualified_names_and_decoded_values_with_source_spans() {
    let input = "\u{feff}<?xml version=\"1.0\"?><!DOCTYPE svg><!--svg--><svg xmlns:s='urn:s'>\r\n  <s:node x='A&#x26;B'> A&amp;B </s:node><n><![CDATA[ A&B ]]></n></svg>".as_bytes();
    let result = checked(
        input,
        Query {
            is_match: &|text| matches!(text, b"s:node" | b"x" | b"A&B" | b" A&B "),
            keys: true,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        [
            "<s:node x='A&#x26;B'> A&amp;B </s:node>",
            "<n><![CDATA[ A&B ]]></n>"
        ]
    );
    assert_eq!(
        slices(input, &result.hits),
        ["s:node", "x", "'A&#x26;B'", " A&amp;B ", " A&B "]
    );
}

#[test]
fn selects_exact_ancestors_and_keeps_nested_hits() {
    let input = b"<r><a><b><c><d/></c></b></a><e/></r>";
    for (scope, expected) in [
        (Scope::Own, "<d/>"),
        (Scope::Parent(1), "<c><d/></c>"),
        (Scope::Parent(2), "<b><c><d/></c></b>"),
        (Scope::Parent(90), "<r><a><b><c><d/></c></b></a><e/></r>"),
        (Scope::Top, "<a><b><c><d/></c></b></a>"),
    ] {
        let result = checked(
            input,
            Query {
                is_match: &|text| text == b"d",
                keys: true,
                values: false,
                scope,
            },
        );
        assert_eq!(result.error, None);
        assert_eq!(slices(input, &result.members), [expected]);
        assert_eq!(slices(input, &result.hits), ["d"]);
    }

    let result = checked(
        input,
        Query {
            is_match: &|text| matches!(text, b"a" | b"d" | b"e"),
            keys: true,
            values: false,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        ["<a><b><c><d/></c></b></a>", "<e/>"]
    );
    assert_eq!(slices(input, &result.hits), ["a", "d", "e"]);
}

#[test]
fn preserves_completed_elements_on_error() {
    for broken in [
        b"<broken>".as_slice(),
        b"<broken></different>",
        b"<broken v='unclosed",
        b"<broken a='1' a='2'/>",
        b"<broken a='<'/>",
        b"<broken a='1'b='2'/>",
        b"<broken>bad &unknown;</broken>",
        b"<broken>bad &#x1;</broken>",
        b"<broken a='&#xfffe;'/>",
        b"<broken>\xff</broken>",
        b"<broken>bad\x01</broken>",
        b"<9bad/>",
    ] {
        let mut input = b"<root><first/><second/>".to_vec();
        input.extend_from_slice(broken);
        let result = checked(
            &input,
            Query {
                is_match: &|_| true,
                keys: true,
                values: false,
                scope: Scope::Own,
            },
        );
        assert!(result.error.is_some(), "{broken:?}");
        assert_eq!(
            slices(&input, &result.members),
            ["<first/>", "<second/>"],
            "{broken:?}"
        );
        assert_eq!(slices(&input, &result.hits), ["first", "second"]);
    }
}

#[test]
fn handles_ten_thousand_open_elements() {
    let mut input = b"<a>".repeat(10_000);
    input.extend_from_slice(b"<b/>");
    input.extend_from_slice(&b"</a>".repeat(10_000));
    let result = checked(
        &input,
        Query {
            is_match: &|text| text == b"b",
            keys: true,
            values: false,
            scope: Scope::Parent(10_000),
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(result.members, [0..input.len()]);
}

#[test]
fn damaged_documents_keep_valid_ranges() {
    let mut state = 0xfe87_6142_u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for _ in 0..1500 {
        let mut input = b"<root>".to_vec();
        for _ in 0..random() % 10 {
            let fragment = [
                b"<item/>".as_slice(),
                b"<item x='a&amp;b'>c</item>",
                b"<n><![CDATA[&]]></n>",
                b"<!--ignore-->",
            ];
            input.extend_from_slice(fragment[random() as usize % fragment.len()]);
        }
        input.extend_from_slice(b"</root>");
        let scope =
            [Scope::Own, Scope::Parent(random() % 7 + 1), Scope::Top][random() as usize % 3];
        let query = || Query {
            is_match: &|text| text != b"skip",
            keys: true,
            values: true,
            scope,
        };
        assert_eq!(checked(&input, query()).error, None);
        if random() % 2 == 0 {
            let index = random() as usize % input.len();
            input[index] = random() as u8;
        } else {
            input.truncate(random() as usize % input.len());
        }
        checked(&input, query());
    }
}

#[test]
#[ignore = "release throughput measurement"]
fn xml_select_throughput() {
    let record = b"<dependency><groupId>org.example</groupId><artifactId>example</artifactId><version>1.0</version></dependency>\n";
    let count = 210_000_000 / record.len();
    let mut input = Vec::with_capacity(count * record.len() + 64);
    input.extend_from_slice(b"<project><dependencies>\n");
    for _ in 0..count {
        input.extend_from_slice(record);
    }
    input.extend_from_slice(b"<sentinel/></dependencies></project>");
    let query = Query {
        is_match: &|text| text == b"sentinel",
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    for _ in 0..3 {
        let start = Instant::now();
        let result = select(std::hint::black_box(&input), std::hint::black_box(&query));
        let elapsed = start.elapsed().as_secs_f64();
        result.check(input.len()).unwrap();
        assert_eq!(result.error, None);
        assert_eq!(slices(&input, &result.members), ["<sentinel/>"]);
        eprintln!(
            "XML: {} bytes, {elapsed:.3} s, {:.1} MB/s",
            input.len(),
            input.len() as f64 / elapsed / 1e6
        );
    }
}
