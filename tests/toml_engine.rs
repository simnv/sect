#![allow(clippy::single_range_in_vec_init)]

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::toml::select;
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
fn matches_each_decoded_key_segment_and_preserves_a_multiline_pair() {
    let input = "\u{feff}# Cargo manifest\r\n\r\n[package]\r\n  # description\r\n  # continued\r\n  metadata . \"desc\\u0072iption\" = \"\"\"\r\ntext \\   \r\n   continued\"\"\" # trailing\r\n  name = 'example'\r\n".as_bytes();
    let result = checked(
        input,
        Query {
            is_match: &|text| matches!(text, b"metadata" | b"description" | b"text continued"),
            keys: true,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        [
            "# description\r\n  # continued\r\n  metadata . \"desc\\u0072iption\" = \"\"\"\r\ntext \\   \r\n   continued\"\"\""
        ]
    );
    assert_eq!(
        slices(input, &result.hits),
        [
            "metadata",
            "\"desc\\u0072iption\"",
            "\"\"\"\r\ntext \\   \r\n   continued\"\"\""
        ]
    );
}

#[test]
fn nested_items_select_the_exact_parent_level() {
    let input =
        b"[project]\nconfig = [{ deps = [1_000, 'match'] }, 4]\n[project.extra]\na = true\n";
    for (scope, expected) in [
        (Scope::Own, vec!["'match'"]),
        (Scope::Parent(1), vec!["deps = [1_000, 'match']"]),
        (Scope::Parent(2), vec!["{ deps = [1_000, 'match'] }"]),
        (
            Scope::Parent(3),
            vec!["config = [{ deps = [1_000, 'match'] }, 4]"],
        ),
        (
            Scope::Parent(4),
            vec![
                "[project]\nconfig = [{ deps = [1_000, 'match'] }, 4]",
                "[project.extra]\na = true",
            ],
        ),
        (
            Scope::Top,
            vec![
                "[project]\nconfig = [{ deps = [1_000, 'match'] }, 4]",
                "[project.extra]\na = true",
            ],
        ),
    ] {
        let result = checked(
            input,
            Query {
                is_match: &|text| text == b"match",
                keys: false,
                values: true,
                scope,
            },
        );
        assert_eq!(result.error, None);
        assert_eq!(slices(input, &result.members), expected);
        assert_eq!(slices(input, &result.hits), ["'match'"]);
    }
}

#[test]
fn table_selection_includes_split_sections_across_unrelated_sections() {
    let input = b"[project.early]\na = 1\n# project options\n['project']\nname = 'sample'\n\n# another table\n[tool]\na = 2\n[\"proj\\u0065ct\".late]\nb = 3\n[[project.plugins]]\nc = 4\n[\"project.plugins\"]\nd = 5\n";
    let result = checked(
        input,
        Query {
            is_match: &|text| text == b"sample",
            keys: false,
            values: true,
            scope: Scope::Top,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        [
            "[project.early]\na = 1",
            "# project options\n['project']\nname = 'sample'",
            "[\"proj\\u0065ct\".late]\nb = 3",
            "[[project.plugins]]\nc = 4",
        ]
    );

    let input = b"[group.anchor.early]\na = 1\n[group.anchor]\nb = 2\n[unrelated]\nc = 3\n[group.anchor.child]\nd = 4\n";
    let result = checked(
        input,
        Query {
            is_match: &|text| text == b"b",
            keys: true,
            values: false,
            scope: Scope::Parent(1),
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        [
            "[group.anchor.early]\na = 1",
            "[group.anchor]\nb = 2",
            "[group.anchor.child]\nd = 4"
        ]
    );
    assert_eq!(slices(input, &result.hits), ["b"]);
}

#[test]
fn large_parent_equals_top_in_real_manifest_shapes() {
    let manifest = include_bytes!("../Cargo.toml").as_slice();
    let pyproject = b"\xef\xbb\xbf# managed\r\n[project]\r\nname = 'service'\r\n[tool.ruff]\r\nline-length = 88\r\n[project.urls]\r\nHomepage = 'site'\r\n";
    for (input, marker) in [(manifest, b"sect-cli".as_slice()), (pyproject, b"service")] {
        let query = |scope| {
            checked(
                input,
                Query {
                    is_match: &|text| text == marker,
                    keys: false,
                    values: true,
                    scope,
                },
            )
        };
        let top = query(Scope::Top);
        assert_eq!(top.error, None);
        assert!(!top.members.is_empty());
        assert_eq!(query(Scope::Parent(u32::MAX)), top);
        if marker == b"service" {
            assert_eq!(
                slices(input, &top.members),
                [
                    "# managed\r\n[project]\r\nname = 'service'",
                    "[project.urls]\r\nHomepage = 'site'",
                ]
            );
        }
    }
}

#[test]
fn root_dotted_pairs_and_split_headers_share_a_logical_group() {
    let input = b"a.x = 1\nother = 3\n'a'.more.key = 4\n[a.b]\ny = 2\n[z]\nv = 0\n";
    for marker in [b"1", b"2"] {
        for scope in [Scope::Top, Scope::Parent(u32::MAX)] {
            let result = checked(
                input,
                Query {
                    is_match: &|text| text == marker,
                    keys: false,
                    values: true,
                    scope,
                },
            );
            assert_eq!(result.error, None);
            assert_eq!(
                slices(input, &result.members),
                ["a.x = 1", "'a'.more.key = 4", "[a.b]\ny = 2"]
            );
        }
    }
}

#[test]
fn a_completed_match_in_a_broken_section_selects_closed_group_pieces() {
    let input = b"[[a]]\nx = 0\n[[a]]\nx = 1\n[other]\nkey = 6\n[a.b]\ny = 'hit'\nbroken =\n";
    let query = |scope| {
        checked(
            input,
            Query {
                is_match: &|text| text == b"hit",
                keys: false,
                values: true,
                scope,
            },
        )
    };
    let top = query(Scope::Top);
    assert!(top.error.is_some());
    assert_eq!(slices(input, &top.members), ["[[a]]\nx = 1"]);
    assert!(top.hits.is_empty());
    assert_eq!(query(Scope::Parent(u32::MAX)), top);
}

#[test]
fn wide_array_index_still_resolves_an_anchor_in_an_incomplete_section() {
    use std::io::Write;

    let mut input = b"[[target]]\nname = 'old'\n[[target]]\nname = 'current'\n".to_vec();
    for i in 0..2500 {
        writeln!(input, "[[unrelated{i}]]").unwrap();
    }
    input.extend_from_slice(b"[target.details]\nname = 'marker'\nbroken =\n");
    let result = checked(
        &input,
        Query {
            is_match: &|text| text == b"marker",
            keys: false,
            values: true,
            scope: Scope::Top,
        },
    );
    assert!(result.error.is_some());
    assert_eq!(
        slices(&input, &result.members),
        ["[[target]]\nname = 'current'"]
    );
}

#[test]
fn rejects_radix_prefixes_without_digits_and_reports_invalid_utf8() {
    for (input, offset, message) in [
        (
            b"ok = 1\nk = 0x".as_slice(),
            13,
            "expected a digit after the integer prefix",
        ),
        (
            b"ok = 1\nk = 0b",
            13,
            "expected a digit after the integer prefix",
        ),
        (
            b"ok = 1\nk = 0o",
            13,
            "expected a digit after the integer prefix",
        ),
        (b"ok = 1\nk = \"\xff\"\n", 12, "invalid UTF-8 in TOML input"),
    ] {
        let result = checked(
            input,
            Query {
                is_match: &|_| true,
                keys: true,
                values: true,
                scope: Scope::Own,
            },
        );
        let error = result.error.expect("invalid scalar");
        assert_eq!(error.offset, offset);
        assert_eq!(error.message, message);
        assert_eq!(slices(input, &result.members), ["ok = 1"]);
    }
}

#[test]
fn multiline_value_matching_normalizes_source_crlf_only() {
    let input = b"basic = \"\"\"a\r\nb\"\"\"\r\nliteral = '''a\r\nb'''\r\nescaped = \"\"\"a\\r\nb\"\"\"\r\n";
    let result = checked(
        input,
        Query {
            is_match: &|text| text == b"a\nb",
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        ["basic = \"\"\"a\r\nb\"\"\"", "literal = '''a\r\nb'''"]
    );
}

#[test]
fn a_table_entry_cannot_select_sibling_array_entries() {
    let input = b"[[fruit]]\nname = 'first'\n[tool]\ntest = true\n[fruit.physical]\ncolor = 'marker'\n[[fruit.varieties]]\nname = 'one'\n[[fruit.varieties]]\nname = 'two'\n[[fruit]]\nname = 'second'\n[fruit.physical]\ncolor = 'different'\n";
    for (scope, expected) in [
        (Scope::Parent(1), vec!["[fruit.physical]\ncolor = 'marker'"]),
        (
            Scope::Parent(2),
            vec![
                "[[fruit]]\nname = 'first'",
                "[fruit.physical]\ncolor = 'marker'",
                "[[fruit.varieties]]\nname = 'one'",
                "[[fruit.varieties]]\nname = 'two'",
            ],
        ),
        (
            Scope::Top,
            vec![
                "[[fruit]]\nname = 'first'",
                "[fruit.physical]\ncolor = 'marker'",
                "[[fruit.varieties]]\nname = 'one'",
                "[[fruit.varieties]]\nname = 'two'",
            ],
        ),
    ] {
        let result = checked(
            input,
            Query {
                is_match: &|text| text == b"marker",
                keys: false,
                values: true,
                scope,
            },
        );
        assert_eq!(result.error, None);
        assert_eq!(slices(input, &result.members), expected);
    }
}

#[test]
fn nested_array_entry_epochs_reset_when_the_parent_entry_changes() {
    let input = b"[[fruit]]\n[[fruit.varieties]]\nname = 'first'\n[fruit.varieties.data]\nsize = 'old'\n[[fruit]]\n[[fruit.varieties]]\nname = 'second'\n[fruit.varieties.data]\nsize = 'new'\n[[fruit.varieties]]\nname = 'third'\n";
    let result = checked(
        input,
        Query {
            is_match: &|text| text == b"new",
            keys: false,
            values: true,
            scope: Scope::Parent(2),
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(
        slices(input, &result.members),
        [
            "[[fruit.varieties]]\nname = 'second'",
            "[fruit.varieties.data]\nsize = 'new'"
        ]
    );
}

#[test]
fn stops_at_syntax_errors_and_keeps_closed_members() {
    for broken in [
        b"bad = \"unterminated".as_slice(),
        b"bad = nope\n",
        b"bad = 2026-99-99",
        b"bad = 01",
        b"bad = 0xff_",
        b"bad = { k = true ]",
        b"bad = [1,,2]",
        b"bad = \"\\z\"",
        b"bad = '\xff'",
        b"\x00 = 'bad'\n",
        b"bad = ]",
        b"bad = { a = 1 b = 2 }",
    ] {
        let mut input = b"[good]\nokay = 'yes'\n[broken]\n".to_vec();
        input.extend_from_slice(broken);
        let result = checked(
            &input,
            Query {
                is_match: &|text| matches!(text, b"good" | b"broken" | b"yes"),
                keys: true,
                values: true,
                scope: Scope::Own,
            },
        );
        assert!(result.error.is_some(), "{broken:?}");
        assert_eq!(
            slices(&input, &result.members),
            ["[good]\nokay = 'yes'"],
            "{broken:?}"
        );
        assert_eq!(slices(&input, &result.hits), ["good", "'yes'"]);
    }
    let input = b"example = ['keep', ['keep'], broken";
    let result = checked(
        input,
        Query {
            is_match: &|text| text == b"keep",
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert!(result.error.is_some());
    assert_eq!(slices(input, &result.members), ["'keep'", "'keep'"]);
}

#[test]
fn handles_ten_thousand_nested_values() {
    let mut input = b"deep = ".to_vec();
    input.extend_from_slice(&b"[".repeat(10_000));
    input.extend_from_slice(b"'match'");
    input.extend_from_slice(&b"]".repeat(10_000));
    let result = checked(
        &input,
        Query {
            is_match: &|text| text == b"match",
            keys: true,
            values: true,
            scope: Scope::Parent(10_000),
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(result.members, [0..input.len()]);
}

#[test]
fn damaged_documents_keep_valid_ranges() {
    let mut state = 0x4fbe_1573_u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for _ in 0..1500 {
        let mut input = b"[root]\n".to_vec();
        for i in 0..random() % 9 {
            input.extend_from_slice(format!("item{i} = ").as_bytes());
            let values = [
                b"[1, [{ x = 'target' }]]\n".as_slice(),
                b"\"a\\u0123b\"\n",
                b"\"\"\"\nmultiline\n\"\"\"\n",
                b"false\n",
                b"1979-05-27 07:32:00.99Z\n",
            ];
            input.extend_from_slice(values[random() as usize % values.len()]);
        }
        input.extend_from_slice(b"[other]\na = 1\n[root.child]\nb = {'quoted.key' = 'target'}\n");
        let scope =
            [Scope::Own, Scope::Parent(random() % 7 + 1), Scope::Top][random() as usize % 3];
        let query = || Query {
            is_match: &|text| !matches!(text, b"item0" | b"a"),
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
fn toml_select_throughput() {
    let mut input = Vec::with_capacity(35_000_000);
    for index in 0..750_000 {
        use std::io::Write;
        writeln!(
            input,
            "item{index} = {{ version = \"1.2\", paths = [\"src\", \"tests\"] }}"
        )
        .unwrap();
    }
    input.extend_from_slice(b"sentinel = true\n");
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
        assert_eq!(slices(&input, &result.members), ["sentinel = true"]);
        eprintln!(
            "TOML: {} bytes, {elapsed:.3} s, {:.1} MB/s",
            input.len(),
            input.len() as f64 / elapsed / 1e6
        );
    }
}

#[test]
#[ignore = "release throughput measurement"]
fn toml_split_select_throughput() {
    let row = b"item = { version = \"1.2\", paths = [\"src\", \"tests\"], timestamp = 2000-02-29 12:00:00 }\n";
    let block = row.repeat(120_000);
    let mut input = Vec::new();
    for header in [
        b"[[package]]\n".as_slice(),
        b"[[package]]\n",
        b"[unrelated]\n",
        b"[package.extra]\n",
    ] {
        input.extend_from_slice(header);
        input.extend_from_slice(&block);
    }
    input.extend_from_slice(b"sentinel = true\n");
    let query = Query {
        is_match: &|text| text == b"sentinel",
        keys: true,
        values: true,
        scope: Scope::Top,
    };
    for _ in 0..3 {
        let start = Instant::now();
        let result = select(std::hint::black_box(&input), std::hint::black_box(&query));
        let elapsed = start.elapsed().as_secs_f64();
        result.check(input.len()).unwrap();
        assert_eq!(result.error, None);
        assert_eq!(result.members.len(), 2);
        eprintln!(
            "TOML split: {} bytes, {elapsed:.3} s, {:.1} MB/s",
            input.len(),
            input.len() as f64 / elapsed / 1e6
        );
    }
}
