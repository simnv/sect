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
        ["s:node", "x", "'A&#x26;B'", "A&amp;B", " A&B "]
    );
}

#[test]
fn selects_exact_ancestors_and_keeps_nested_hits() {
    let input = b"<r><a><b><c><d/></c></b></a><e/></r>";
    for (scope, expected) in [
        (Scope::Own, "<d/>"),
        (Scope::Parent(1), "<c><d/></c>"),
        (Scope::Parent(2), "<b><c><d/></c></b>"),
        (Scope::Parent(90), "<a><b><c><d/></c></b></a>"),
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
    assert_eq!(result.members, [3..input.len() - 4]);
}

#[test]
fn large_parent_equals_top_for_the_root_and_its_children() {
    let input = b"<r><a><b/><c/></a><z/></r>";
    for (marker, expected) in [
        (b"r", "<r><a><b/><c/></a><z/></r>"),
        (b"a", "<a><b/><c/></a>"),
        (b"c", "<a><b/><c/></a>"),
        (b"z", "<z/>"),
    ] {
        let query = |scope| {
            checked(
                input,
                Query {
                    is_match: &|text| text == marker,
                    keys: true,
                    values: false,
                    scope,
                },
            )
        };
        let top = query(Scope::Top);
        assert_eq!(slices(input, &top.members), [expected]);
        assert_eq!(query(Scope::Parent(u32::MAX)), top);
    }
}

#[test]
fn trims_raw_xml_whitespace_and_keeps_run_boundaries() {
    let input =
        b"<r> \r\none <!--gap--> &#xA0;x&#xA0; <?p ok?> &#32; <![CDATA[ a\r\nb ]]>\xc2\xa0</r>";
    let result = checked(
        input,
        Query {
            is_match: &|text| {
                matches!(
                    text,
                    b"one" | b"\xc2\xa0x\xc2\xa0" | b" " | b" a\r\nb " | b"\xc2\xa0"
                )
            },
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(result.members, [0..input.len()]);
    assert_eq!(
        slices(input, &result.hits),
        ["one", "&#xA0;x&#xA0;", "&#32;", " a\r\nb ", "\u{a0}"]
    );
}

#[test]
fn leaves_named_dtd_references_as_written_in_text_and_attributes() {
    let input = b"<!DOCTYPE a [<!ENTITY same 'hidden'><!ELEMET a ANY>]><a x=' a\r\n&same;&#10; '><b>&amp;&same;&unset;&#33;</b><c/></a>";
    let result = checked(
        input,
        Query {
            is_match: &|text| matches!(text, b" a &same;\n " | b"&&same;&unset;!" | b"c"),
            keys: true,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.hits),
        ["' a\r\n&same;&#10; '", "&amp;&same;&unset;&#33;", "c"]
    );
}

#[test]
fn reports_source_offsets_and_owns_error_text() {
    for (input, marker, expected) in [
        (
            b"<r><ok/>\r\n<x>abc\r\n &bogus;</x></r>".as_slice(),
            b"&bogus;".as_slice(),
            "unknown XML entity",
        ),
        (
            b"<r><ok/><x a=1/></r>",
            b"1",
            "XML attribute value must be quoted",
        ),
        (
            b"<!DOCTYPE r><r><ok/><x>&123;</x></r>",
            b"&123;",
            "invalid XML entity name",
        ),
    ] {
        let result = checked(
            input,
            Query {
                is_match: &|text| text == b"ok",
                keys: true,
                values: false,
                scope: Scope::Own,
            },
        );
        assert_eq!(slices(input, &result.members), ["<ok/>"]);
        let error = result.error.expect("invalid XML");
        assert!(input[error.offset..].starts_with(marker), "{error:?}");
        assert_eq!(error.message, expected);
    }
}

#[test]
fn skips_declaration_fields_and_checks_processing_instruction_targets() {
    let input = r#"<?xml version="1.2" extra="yes" encoding="ISO-8859-1"?><a>café</a>"#.as_bytes();
    let result = checked(
        input,
        Query {
            is_match: &|text| text == "café".as_bytes(),
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(slices(input, &result.members), ["<a>café</a>"]);
    for input in [
        b"<?123 hi?><r/>".as_slice(),
        b"<?XML hello?><r/>",
        b"<r><? pi?></r>",
    ] {
        let result = checked(
            input,
            Query {
                is_match: &|_| true,
                keys: true,
                values: false,
                scope: Scope::Own,
            },
        );
        assert!(result.error.is_some(), "{input:?}");
    }
}

#[test]
fn xml_11_restricted_characters_require_references() {
    for (scalar, valid) in [("\u{80}", false), ("\u{7f}", false), ("&#x80;", true)] {
        let input = format!("<?xml version='1.1'?><r><ok/><a>{scalar}</a></r>");
        let result = checked(
            input.as_bytes(),
            Query {
                is_match: &|text| text == b"ok" || text == "\u{80}".as_bytes(),
                keys: true,
                values: true,
                scope: Scope::Own,
            },
        );
        assert_eq!(result.error.is_none(), valid);
        assert_eq!(slices(input.as_bytes(), &result.members)[0], "<ok/>");
    }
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
    xml_measure(record, 210_000_000, "XML plain");
}

#[test]
#[ignore = "release throughput measurement"]
fn xml_reference_select_throughput() {
    let record = b"<dependency id='org&amp;example' enabled='yes'>\n  <groupId> org&#x2e;example </groupId>\n  <artifactId> one&amp;two </artifactId>\n</dependency>\n";
    xml_measure(record, 90_000_000, "XML references");
}

fn xml_measure(record: &[u8], size: usize, label: &str) {
    let count = size / record.len();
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
            "{label}: {} bytes, {elapsed:.3} s, {:.1} MB/s",
            input.len(),
            input.len() as f64 / elapsed / 1e6
        );
    }
}
