use std::io::Write;
use std::ops::Range;
use std::process::{Command, Output, Stdio};

use sect_cli::format::{Query, Scope};
use serde_json::{Value, json};

fn sect(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % n
    }

    fn document(&mut self, depth: usize, start: usize) -> (String, Node) {
        let mut source = String::new();
        let children = match if depth == 0 { 0 } else { self.below(3) } {
            1 => {
                source.push_str("{ ");
                let mut entries = Vec::new();
                for i in 0..self.below(5) {
                    if i != 0 {
                        source.push_str(", ");
                    }
                    let key = format!("{}_{i}", if self.below(3) == 0 { "hit" } else { "é" });
                    let member_start = start + source.len();
                    source.push_str(&json!(key).to_string());
                    source.push_str(" : ");
                    let (value, mut node) = self.document(depth - 1, start + source.len());
                    source.push_str(&value);
                    node.span.start = member_start;
                    entries.push((key, node));
                }
                source.push_str(" }");
                Children::Object(entries)
            }
            2 => {
                source.push_str("[ ");
                let mut entries = Vec::new();
                for i in 0..self.below(5) {
                    if i != 0 {
                        source.push_str(", ");
                    }
                    let (value, node) = self.document(depth - 1, start + source.len());
                    source.push_str(&value);
                    entries.push(node);
                }
                source.push_str(" ]");
                Children::Array(entries)
            }
            _ => {
                source.push_str(match self.below(6) {
                    0 => "null",
                    1 => "true",
                    2 => "-12.25",
                    3 => r#""hi\u0074""#,
                    4 => r#""hit""#,
                    _ => r#""hi""#,
                });
                Children::Scalar
            }
        };
        let node = Node {
            span: start..start + source.len(),
            value: serde_json::from_str(&source).unwrap(),
            children,
        };
        (source, node)
    }
}

struct Node {
    span: Range<usize>,
    value: Value,
    children: Children,
}

enum Children {
    Scalar,
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl Node {
    // The generator knows each source range and corresponding value. The
    // oracle uses engine ranges directly, never the converter's second parse.
    fn project(&self, spans: &[Range<usize>], invert: bool) -> Option<Value> {
        if spans.contains(&self.span) {
            return (!invert).then(|| self.value.clone());
        }
        match &self.children {
            Children::Scalar => invert.then(|| self.value.clone()),
            Children::Array(children) => {
                let children: Vec<_> = children
                    .iter()
                    .filter_map(|child| child.project(spans, invert))
                    .collect();
                (invert || !children.is_empty()).then_some(Value::Array(children))
            }
            Children::Object(children) => {
                let children: serde_json::Map<_, _> = children
                    .iter()
                    .filter_map(|(key, child)| Some((key.clone(), child.project(spans, invert)?)))
                    .collect();
                (invert || !children.is_empty()).then_some(Value::Object(children))
            }
        }
    }
}

#[test]
fn random_json_paths_and_values_follow_engine_ranges() {
    follow_engine_ranges("json");
}

/// JSON is YAML flow style: the same documents through the YAML engine and
/// the YAML conversion.
#[test]
fn random_yaml_flow_paths_and_values_follow_engine_ranges() {
    follow_engine_ranges("yaml");
}

fn follow_engine_ranges(format: &str) {
    let mut rng = Random(0x56c2_5a9a_7b1f_f28d);
    for i in 0..192 {
        let (source, root) = rng.document(5, 0);
        let (mode, scope) = match i % 4 {
            0 => (None, Scope::Own),
            1 => (Some("-p"), Scope::Parent(1)),
            2 => (Some("-p2"), Scope::Parent(2)),
            _ => (Some("-t"), Scope::Top),
        };
        let invert = i % 8 >= 4;
        let mut args = vec!["-f", format, "-o", "json", "hit"];
        args.extend(mode);
        if invert {
            args.push("-v");
        }
        let query = Query {
            is_match: &|text| text.windows(3).any(|w| w == b"hit"),
            keys: true,
            values: true,
            scope,
        };
        let selection = if format == "yaml" {
            sect_cli::yaml::select(source.as_bytes(), &query)
        } else {
            sect_cli::json::select(source.as_bytes(), &query)
        };
        assert!(selection.error.is_none());
        let out = sect(&args, source.as_bytes());
        let context = || {
            format!(
                "source {source:?}, args {args:?}, ranges {:?}",
                selection.members
            )
        };
        match root.project(&selection.members, invert) {
            Some(expected) => {
                assert_eq!(
                    out.status.code(),
                    Some(0),
                    "{}, stderr {}",
                    context(),
                    String::from_utf8_lossy(&out.stderr)
                );
                let actual = serde_json::from_slice::<Value>(&out.stdout)
                    .unwrap_or_else(|e| panic!("{}: {e}", context()));
                assert_eq!(actual, expected, "{}", context());
            }
            None => {
                assert_eq!(out.status.code(), Some(1), "{}", context());
                assert!(out.stdout.is_empty(), "{}", context());
            }
        }
    }
}

#[test]
fn conversion_uses_the_run_output_encoding() {
    let input = |doc: &str| {
        [0xff, 0xfe]
            .into_iter()
            .chain(doc.encode_utf16().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>()
    };
    let doc = input(r#"{"ключ":1,"skip":2}"#);
    let args = ["-f", "json", "-o", "json", "--output-encoding=same", "ключ"];
    let out = sect(&args, &doc);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, input("{\"ключ\":1}\n"));
}

#[test]
fn toml_output_errors_explain_what_is_not_representable() {
    for (doc, expected) in [(r#"{"a":null}"#, "null"), ("[1]", "table")] {
        let out = sect(&["-f", "json", "-o", "toml", "."], doc.as_bytes());
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(
            error.contains("TOML") && error.contains(expected),
            "{error}"
        );
    }
}

#[test]
fn conversion_errors_explain_paths_positions_and_input_format() {
    let incorrect = [
        (vec!["-o", "json", "a"], "a = 1", "-f FMT"),
        (vec!["-o", "json", "a"], "[table]\na=1", "-f FMT"),
        (vec!["-o", "json", "a"], "\"unclosed", "invalid JSON"),
        (
            vec!["-o", "json", "a"],
            "{\"a\": 1, oops}",
            "1:10: invalid JSON",
        ),
        (vec!["-o", "json", "a"], "<a><b></a>", "invalid XML"),
        (
            vec!["-f", "toml", "-o", "json", "hit"],
            "hit=1\n[a]\n[a]",
            ":3:1:",
        ),
        (
            vec!["-f", "json", "-o", "toml", "keep"],
            r#"{"keep":[0,{"x":null}]}"#,
            "$.keep[1].x",
        ),
    ];
    for (args, input, diagnostic) in incorrect {
        let out = sect(&args, input.as_bytes());
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            error.contains(diagnostic),
            "{diagnostic:?} not in {error:?}"
        );
    }
}

#[test]
fn converted_xml_normalizes_cdata_line_endings_without_trimming_its_ends() {
    let out = sect(
        &["-f", "xml", "-o", "json", "-k", "^x$"],
        b"<x><![CDATA[  \r\n]]></x>",
    );
    assert!(out.status.success());
    assert_eq!(out.stdout, b"{\"x\":\"  \\n\"}\n");
}

#[test]
fn encoded_json_and_yaml_escape_only_unrepresentable_characters() {
    let input = r#"{"é日":"é日🌰"}"#.as_bytes();
    for (format, expected) in [
        ("json", "{\"é\\u65e5\":\"é\\u65e5\\ud83c\\udf30\"}\n"),
        ("yaml", "\"é\\u65e5\": \"é\\u65e5\\U0001f330\"\n"),
    ] {
        let out = sect(
            &["-f", "json", "-o", format, "--output-encoding=latin1", "."],
            input,
        );
        assert_eq!(out.status.code(), Some(0), "{format}");
        let latin1: Vec<_> = expected.chars().map(|ch| ch as u8).collect();
        assert_eq!(out.stdout, latin1, "{format}");
    }
}

#[test]
fn converted_quoted_strings_round_trip_through_legacy_encoding() {
    for (encoding, input, escaped) in [
        ("shift_jis", "¥‾−🌰", "\\u00a5\\u203e\\u2212\\U0001f330"),
        ("latin1", "日🌰", "\\u65e5\\U0001f330"),
    ] {
        let json = escaped.replace("\\U0001f330", "\\ud83c\\udf30");
        for (format, expected) in [
            ("json", format!("{{\"{json}\":\"{json}\"}}\n")),
            ("yaml", format!("\"{escaped}\": \"{escaped}\"\n")),
            ("toml", format!("\"{escaped}\" = \"{escaped}\"\n")),
        ] {
            let doc = format!("\"{input}\": \"{input}\"\n");
            let out = sect(
                &[
                    "-f",
                    "yaml",
                    "-o",
                    format,
                    "--output-encoding",
                    encoding,
                    ".",
                ],
                doc.as_bytes(),
            );
            assert!(
                out.status.success(),
                "{encoding} {format}: {:?}",
                out.stderr
            );
            assert_eq!(out.stdout, expected.as_bytes(), "{encoding} {format}");
        }
    }
    // TOML keys containing a quote or backslash may otherwise be serialized
    // as literal strings, where inserting a Unicode escape changes the key.
    let input = br#"{"yen\"\u00a5":{"slash\\\u203e":"\u00a5"}}"#;
    let out = sect(
        &[
            "-f",
            "json",
            "-o",
            "toml",
            "--output-encoding=shift_jis",
            ".",
        ],
        input,
    );
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        b"[\"yen\\\"\\u00a5\"]\n\"slash\\\\\\u203e\" = \"\\u00a5\"\n"
    );

    // Inversion without matches copies complete JSON tokens directly.
    let out = sect(
        &[
            "-f",
            "json",
            "-o",
            "json",
            "--output-encoding=shift_jis",
            "-vF",
            "absent",
        ],
        r#"{"¥":"‾"}"#.as_bytes(),
    );
    assert!(out.status.success());
    assert_eq!(out.stdout, b"{\"\\u00a5\":\"\\u203e\"}\n");
}

#[test]
fn converted_keys_and_values_escape_del_and_c1() {
    let controls: String = ('\u{7f}'..='\u{9f}').collect();
    let escaped: String = ('\u{7f}'..='\u{9f}')
        .map(|ch| format!("\\u{:04x}", ch as u32))
        .collect();
    let toml_escaped = escaped.replacen("\\u007f", "\\u007F", 1);
    let source = format!("{{\"{escaped}\":\"A{escaped}é\"}}");
    for (format, expected) in [
        ("json", format!("{{\"{escaped}\":\"A{escaped}é\"}}\n")),
        (
            "toml",
            format!("\"{toml_escaped}\" = \"A{toml_escaped}é\"\n"),
        ),
    ] {
        let out = sect(&["-f", "json", "-o", format, "."], source.as_bytes());
        assert!(out.status.success());
        assert_eq!(out.stdout, expected.as_bytes(), "{format}");
        let json = if format == "json" {
            out.stdout
        } else {
            let json = sect(&["-f", "toml", "-o", "json", "."], &out.stdout);
            assert!(json.status.success());
            json.stdout
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&json).unwrap(),
            json!({controls.clone(): format!("A{controls}é")}),
        );
    }
}

#[test]
fn complete_json_conversion_escapes_literal_del_and_c1() {
    let source = "{\"\u{7f}\u{85}\":\"A\u{85}\u{7f}\u{a0}\"}";
    let out = sect(
        &["-f", "json", "-o", "json", "-vF", "not present"],
        source.as_bytes(),
    );
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        "{\"\\u007f\\u0085\":\"A\\u0085\\u007f\u{a0}\"}\n".as_bytes()
    );
}

#[test]
fn converted_files_have_format_specific_stream_framing() {
    let dir = std::env::temp_dir().join(format!("sect-convert-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    struct Clean(std::path::PathBuf);
    impl Drop for Clean {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _clean = Clean(dir.clone());
    std::fs::write(dir.join("a.json"), b"{\"hit\":1}").unwrap();
    std::fs::write(dir.join("b.json"), b"{\"hit\":2}").unwrap();
    let run = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_sect"))
            .current_dir(&dir)
            .args(options)
            .args(["hit", "a.json", "b.json"])
            .output()
            .unwrap()
    };
    let out = run(&["-o", "json", "--pretty"]);
    assert!(out.status.success());
    assert_eq!(out.stdout, b"{\"hit\":1}\n{\"hit\":2}\n");
    let out = run(&["-o", "yaml", "--color=always"]);
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        b"# ==> a.json <==\n---\nhit: 1\n# ==> b.json <==\n---\nhit: 2\n"
    );
    let out = run(&["-o", "yaml", "--no-filename"]);
    assert!(out.status.success());
    assert_eq!(out.stdout, b"---\nhit: 1\n---\nhit: 2\n");
    let out = run(&["-o", "toml"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, b"hit = 1\n");
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("b.json") && error.contains("-o json") && error.contains("-o yaml"),
        "{error}"
    );
}

#[test]
fn second_toml_document_is_rejected_before_output_value_validation() {
    let out = sect(
        &["-f", "jsonl", "-o", "toml", "^hit$"],
        b"{\"hit\":1}\n{\"hit\":null}\n",
    );
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, b"hit = 1\n");
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("-o json") && error.contains("-o yaml"),
        "{error}"
    );
}

#[test]
fn deeply_nested_conversion_reports_an_error_without_overflowing() {
    let doc = format!("{}1{}", "[".repeat(10_000), "]".repeat(10_000));
    let out = sect(&["-f", "json", "-o", "json", "1"], doc.as_bytes());
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("nested too deeply"));
}

#[cfg(unix)]
#[test]
fn terminal_json_indents_by_default_and_compact_overrides() {
    let script = r#"
import errno, os, pty, subprocess, sys

master, slave = pty.openpty()
proc = subprocess.Popen([sys.argv[1], "--highlight", "never", "-f", "json", "-o", "json", "^keep$", *sys.argv[2:]],
                        stdin=subprocess.PIPE, stdout=slave)
os.close(slave)
proc.stdin.write(b'{"keep":{"x":1}}')
proc.stdin.close()
while True:
    try:
        buf = os.read(master, 8192)
    except OSError as e:
        if e.errno != errno.EIO:
            raise
        break
    if not buf:
        break
    sys.stdout.buffer.write(buf)
os.close(master)
sys.exit(proc.wait())
"#;
    for (mode, expected) in [
        (None, "{\n  \"keep\": {\n    \"x\": 1\n  }\n}\n"),
        (Some("--compact"), "{\"keep\":{\"x\":1}}\n"),
    ] {
        let out = Command::new("python3")
            .args(["-c", script, env!("CARGO_BIN_EXE_sect")])
            .args(mode)
            .output();
        let out = match out {
            Ok(out) => out,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => panic!("could not run the PTY probe: {error}"),
        };
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
            expected
        );
    }
}
