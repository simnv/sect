use std::{
    fs,
    hint::black_box,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use sect_cli::{
    format::{Query, Scope, Selection},
    highlight::{self, Class, Span, Syntax, Theme},
    json, toml, xml, yaml,
};

fn tokens(name: &str, bytes: &[u8]) -> Vec<Span> {
    let mut scanner = Syntax::parse(name).unwrap().highlighter();
    let mut all = Vec::new();
    let mut spans = Vec::new();
    let mut at = 0;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        scanner.line(line, &mut spans);
        all.extend(
            spans
                .drain(..)
                .map(|s| Span::new(at + s.range.start, at + s.range.end, s.class)),
        );
        at += line.len();
    }
    all
}

#[test]
fn skipped_prefix_keeps_structured_context() {
    use Class::*;
    for (name, prefix, line, expected) in [
        ("json", "[\n {\n", "\"key\"\n", vec![Span::new(0, 5, Key)]),
        (
            "jsonl",
            "{bad\n",
            "\"value\"\n",
            vec![Span::new(0, 7, String)],
        ),
        (
            "toml",
            "a = [\"\"\"first\n",
            "# body\"\"\"\n",
            vec![Span::new(0, 9, String)],
        ),
        (
            "yaml",
            "key: |2-\n\n  first\n",
            "   # body\r\n",
            vec![Span::new(2, 9, String)],
        ),
        (
            "yaml",
            "key: {x: 'one\n",
            " two', b: ~}\n",
            vec![
                Span::new(0, 5, String),
                Span::new(5, 6, Punctuation),
                Span::new(7, 8, Key),
                Span::new(8, 9, Punctuation),
                Span::new(10, 11, Literal),
                Span::new(11, 12, Punctuation),
            ],
        ),
        ("yaml", "", "\x0c# note\n", vec![Span::new(1, 7, Comment)]),
        (
            "xml",
            "<r><!--start\n",
            "<r>-->\n",
            vec![Span::new(0, 6, Comment)],
        ),
        (
            "xml",
            "<r><![CDATA[\n",
            "<r>]]>\r\n",
            vec![Span::new(0, 3, String), Span::new(3, 6, Punctuation)],
        ),
        (
            "xml",
            "<r attr=\"one\n",
            " two\">\n",
            vec![Span::new(0, 5, String), Span::new(5, 6, Punctuation)],
        ),
    ] {
        let syntax = Syntax::parse(name).unwrap();
        let mut scanner = syntax.highlighter();
        let mut spans = Vec::new();
        scanner.skip(prefix.as_bytes());
        scanner.line(line.as_bytes(), &mut spans);
        assert_eq!(spans, expected, "{name} {prefix:?}");
        let mut scanner = syntax.highlighter();
        for line in prefix.as_bytes().split_inclusive(|&b| b == b'\n') {
            spans.clear();
            scanner.line(line, &mut spans);
        }
        spans.clear();
        scanner.line(line.as_bytes(), &mut spans);
        assert_eq!(spans, expected, "{name} {prefix:?}");
    }
}

type Select = fn(&[u8], &Query<'_>) -> Selection;

#[test]
fn json_skip_keeps_quote_and_container_boundaries() {
    let syntax = Syntax::parse("json").unwrap();
    let prefix = b"[\n{\n\"x\": [\"[{}]\\\"\", \"end\"],\n";
    for padding in 0..16 {
        let mut bytes = vec![b' '; padding];
        bytes.extend_from_slice(prefix);
        for middle in [
            &b""[..],
            &b"\n\"y\": 1,\n"[..],
            &b"\"unterminated [\\\n,\n"[..],
            &b"\"bad\\\" \r\n\n,\r\n"[..],
            &b"\"array\": [1,\n"[..],
            &b"\"objects\": [{\"z\":1},\n"[..],
            &b"\xff,\x00\n"[..],
        ] {
            let mut input = bytes.clone();
            input.extend_from_slice(middle);
            let mut all = syntax.highlighter();
            let mut skipped = syntax.highlighter();
            let mut a = Vec::new();
            let mut b = Vec::new();
            for line in input.split_inclusive(|&byte| byte == b'\n') {
                a.clear();
                all.line(line, &mut a);
            }
            a.clear();
            skipped.skip(&input);
            for line in [&b"\"next\": 2\n"[..], &b"], \"end\"\r\n"[..]] {
                all.line(line, &mut a);
                skipped.line(line, &mut b);
                assert_eq!(a, b, "{input:?} {line:?}");
                a.clear();
                b.clear();
            }
        }
    }
}

#[test]
fn engine_hits_agree_with_token_boundaries() {
    let cases: &[(&str, Select, &[u8])] = &[
        (
            "json",
            json::select,
            include_bytes!("highlight/json/structure.in"),
        ),
        (
            "jsonl",
            json::select,
            include_bytes!("highlight/jsonl/records.in"),
        ),
        (
            "toml",
            toml::select,
            include_bytes!("highlight/toml/structure.in"),
        ),
        (
            "yaml",
            yaml::select,
            include_bytes!("highlight/yaml/structure.in"),
        ),
        (
            "xml",
            xml::select,
            include_bytes!("highlight/xml/structure.in"),
        ),
    ];
    for &(name, select, input) in cases {
        for doc in documents(name, input) {
            assert!(check_hits(name, select, doc, "golden input") > 0, "{name}");
        }
    }
}

fn documents<'a>(name: &str, input: &'a [u8]) -> Vec<&'a [u8]> {
    if name == "jsonl" {
        input
            .split_inclusive(|&b| b == b'\n')
            .filter(|b| !b.trim_ascii().is_empty())
            .collect()
    } else {
        vec![input]
    }
}

fn check_hits(name: &str, select: Select, doc: &[u8], case: &str) -> usize {
    use Class::*;
    let spans = tokens(name, doc);
    let mut count = 0;
    for keys in [true, false] {
        let result = select(
            doc,
            &Query {
                is_match: &|_| true,
                keys,
                values: !keys,
                scope: Scope::Own,
            },
        );
        if result.error.is_some() {
            return 0;
        }
        for hit in result.hits {
            let source = &doc[hit.clone()];
            if source.is_empty() || source.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let allowed: &[Class] = match (keys, name) {
                (true, "xml") => &[Key, Tag],
                (true, _) => &[Key],
                (false, "yaml") => &[String, Number, Literal, Tag, Punctuation],
                (false, _) => &[String, Number, Literal, Time],
            };
            let first = spans.partition_point(|s| s.range.end <= hit.start);
            let relevant = &spans[first..];
            // The engine reports a block scalar as one range. The header
            // comment is inside that range but does not belong to its text.
            let header_end = if name == "yaml" && matches!(source.first(), Some(b'|' | b'>')) {
                hit.start + sect_cli::lines::line_end(source, 0)
            } else {
                hit.start
            };
            let exact = matches!(name, "json" | "jsonl")
                || name == "toml" && !source.contains(&b'\n')
                || name == "xml" && keys;
            let agrees = if exact {
                relevant
                    .first()
                    .is_some_and(|s| s.range == hit && allowed.contains(&s.class))
            } else {
                let mut next = relevant.iter().peekable();
                hit.clone().all(|i| {
                    while next.peek().is_some_and(|s| s.range.end <= i) {
                        next.next();
                    }
                    doc[i].is_ascii_whitespace()
                        || next.peek().is_some_and(|s| {
                            s.range.contains(&i)
                                && (allowed.contains(&s.class)
                                    || s.class == Comment && i < header_end)
                        })
                })
            };
            assert!(
                agrees,
                "{case} ({name}, keys={keys}): {:?} at {hit:?}; {:?}",
                std::string::String::from_utf8_lossy(source),
                relevant
                    .iter()
                    .take_while(|s| s.range.start < hit.end)
                    .collect::<Vec<_>>(),
            );
            count += 1;
        }
    }
    count
}

#[test]
fn token_boundaries_agree_on_valid_conformance_inputs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    for (name, select, prefixes) in [
        (
            "json",
            json::select as Select,
            &["json_detect.", "json_output."][..],
        ),
        (
            "jsonl",
            json::select as Select,
            &["jsonl_whole.", "json_lines."],
        ),
        ("toml", toml::select as Select, &["toml_"]),
        ("xml", xml::select as Select, &["xml_"]),
        ("yaml", yaml::select as Select, &["yaml_"]),
    ] {
        let mut checked = 0;
        for path in fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
        {
            let filename = path.file_name().unwrap().to_string_lossy();
            if !prefixes.iter().any(|prefix| filename.starts_with(prefix)) {
                continue;
            }
            let suite = fs::read_to_string(path).unwrap();
            for case in suite.strip_prefix("=== ").unwrap_or(&suite).split("\n=== ") {
                if let Some((head, rest)) = case.split_once("\n--- input\n") {
                    let case_name = head.lines().next().unwrap();
                    let end = ["\n--- expected", "\n--- status"]
                        .iter()
                        .filter_map(|marker| rest.find(marker).map(|pos| pos + 1))
                        .min()
                        .unwrap_or(rest.len());
                    let input = &rest[..end];
                    for doc in documents(name, input.as_bytes()) {
                        checked += check_hits(name, select, doc, case_name);
                    }
                }
            }
        }
        assert!(checked > 10, "{name}: {checked}");
        eprintln!("{name}: {checked} conformance hits");
    }
}

fn cli(args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

const THEMED: &[&str] = &[
    "--highlight",
    "always",
    "--theme",
    "sect-dark",
    "--color-depth",
    "24",
];

#[test]
fn conversion_uses_output_syntax_even_with_explicit_input_syntax() {
    for (format, expected) in [
        ("json", &b"{\"target\":\"value\"}\n"[..]),
        ("yaml", &b"target: value\n"[..]),
        ("toml", &b"target = \"value\"\n"[..]),
    ] {
        let json = b"{\"target\":\"value\",\"other\":2}\n";
        let args = ["-f", "json", "-o", format, "--syntax", "xml", "target"];
        assert_eq!(
            cli(&[&["--color", "never"][..], &args].concat(), json),
            expected
        );
        let styled = cli(&[THEMED, &args].concat(), json);
        let tags = tokens(format, expected);
        let mut rendered = Vec::new();
        let hit = tags
            .iter()
            .find(|s| s.class == Class::Key)
            .unwrap()
            .range
            .clone();
        highlight::write_escapes(&mut rendered, expected, &tags, &[hit], &Theme::DARK).unwrap();
        assert!(tags.iter().any(|s| s.class == Class::String));
        assert_eq!(styled, rendered, "{format}");
    }
}

#[test]
fn line_filter_can_start_inside_a_structured_value() {
    let pattern = "keep this line";
    for (name, doc, kept, class) in [
        (
            "json",
            "{\n  \"key\": {\n    \"## keep this line\"\n    : 12\n  }\n}\n",
            "    \"## keep this line\"\n",
            Class::Key,
        ),
        (
            "yaml",
            "key: |\n  ## keep this line\n",
            "  ## keep this line\n",
            Class::String,
        ),
        (
            "yaml",
            "key: [\"start\n  ## keep this line\"]\n",
            "  ## keep this line\"]\n",
            Class::String,
        ),
        (
            "toml",
            "key = '''start\n## keep this line\n'''\n",
            "## keep this line\n",
            Class::String,
        ),
        (
            "xml",
            "<r>\n<!-- start\n## keep this line -->\n</r>\n",
            "## keep this line -->\n",
            Class::Comment,
        ),
        (
            "xml",
            "<r><![CDATA[\n## keep this line\n]]></r>\n",
            "## keep this line\n",
            Class::String,
        ),
        (
            "xml",
            "<r value=\"start\n## keep this line\"></r>\n",
            "## keep this line\"></r>\n",
            Class::String,
        ),
    ] {
        let args = ["-f", name, "--include", pattern];
        let actual = cli(&[THEMED, &args].concat(), doc.as_bytes());
        let offset = doc.find(kept).unwrap();
        let expected_spans: Vec<_> = tokens(name, doc.as_bytes())
            .into_iter()
            .filter(|s| s.range.start >= offset && s.range.end <= offset + kept.len())
            .map(|s| Span::new(s.range.start - offset, s.range.end - offset, s.class))
            .collect();
        assert!(expected_spans.iter().any(|s| s.class == class));
        let mut expected = Vec::new();
        let start = kept.find(pattern).unwrap();
        let hit = start..start + pattern.len();
        highlight::write_escapes(
            &mut expected,
            kept.as_bytes(),
            &expected_spans,
            std::slice::from_ref(&hit),
            &Theme::DARK,
        )
        .unwrap();
        assert_eq!(actual, expected, "{name} {doc:?}");

        let key = if name == "xml" { "^r$" } else { "^key$" };
        let selected = cli(
            &[THEMED, &args, &["-k", "-e", key]].concat(),
            doc.as_bytes(),
        );
        expected.clear();
        highlight::write_escapes(
            &mut expected,
            kept.as_bytes(),
            &expected_spans,
            &[],
            &Theme::DARK,
        )
        .unwrap();
        assert_eq!(selected, expected, "{name} {doc:?}");
    }
}

fn scan_time(name: &str, bytes: &[u8], skip: bool) -> Duration {
    (0..3)
        .map(|_| {
            let mut scanner = Syntax::parse(name).unwrap().highlighter();
            let mut spans = Vec::new();
            let start = Instant::now();
            if skip {
                scanner.skip(black_box(bytes));
            } else {
                let mut at = 0;
                while at < bytes.len() {
                    let end = sect_cli::lines::line_end(bytes, at);
                    scanner.line(black_box(&bytes[at..end]), &mut spans);
                    black_box(&spans);
                    spans.clear();
                    at = end;
                }
            }
            black_box(scanner);
            start.elapsed()
        })
        .min()
        .unwrap()
}

#[test]
fn hostile_inputs_scale_linearly() {
    for (name, prefix, unit, suffix) in [
        ("json", "", "[{\"key\":\\\"", ""),
        ("jsonl", "", "[{\"key\":\\\"", "\n"),
        ("toml", "key=\"\"\"\n", "\\\"\\\"x\"\n", ""),
        ("yaml", "key: [", "{\"x\": [", ""),
        ("xml", "<r><![CDATA[\n", "<r <!-- ]]-\n", ""),
    ] {
        let small = format!("{prefix}{}{suffix}", unit.repeat(16_384));
        let big = format!("{prefix}{}{suffix}", unit.repeat(131_072));
        for skip in [false, true] {
            if name == "jsonl" && skip {
                // Records have no shared state, so skip does no work.
                continue;
            }
            let a = scan_time(name, small.as_bytes(), skip);
            let b = scan_time(name, big.as_bytes(), skip);
            eprintln!(
                "{name} skip={skip}, {} to {} bytes: {a:?} to {b:?} ({:.2}x)",
                small.len(),
                big.len(),
                b.as_secs_f64() / a.as_secs_f64()
            );
            assert!(
                b < a * 24 + Duration::from_millis(250),
                "{name} skip={skip}: {a:?} to {b:?}"
            );
        }
    }
}
