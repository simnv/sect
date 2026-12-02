use std::io::Write;
use std::process::{Command, Stdio};

use saphyr_parser::{Event, Parser, ScalarStyle};
use serde_json::{Map, Value, json};

const HARD_STRINGS: &[&str] = &[
    "",
    "null",
    "Null",
    "NULL",
    "~",
    "true",
    "FALSE",
    "y",
    "Y",
    "n",
    "N",
    "yes",
    "Yes",
    "YES",
    "no",
    "No",
    "NO",
    "on",
    "On",
    "ON",
    "off",
    "Off",
    "OFF",
    "1",
    "+0",
    "-0",
    "0123",
    "0xFF",
    "0o755",
    "0b010",
    "1_000",
    "42:10",
    "1e3",
    "-.5",
    "+.Inf",
    ".NaN",
    "2026-12-02",
    "2026-12-02T07:09:10Z",
    "<<",
    "=",
    "  left",
    "right  ",
    "x: y",
    "x # y",
    "- dash",
    "? key",
    ": value",
    ",comma",
    "[flow]",
    "{flow}",
    "#comment",
    "&anchor",
    "*alias",
    "!tag",
    "|block",
    ">fold",
    "'quoted'",
    "\"quoted\"",
    "%directive",
    "@reserved",
    "\x60reserved",
    "---",
    "...",
    "one\ntwo\r\nthree\tfour",
    "\\n\\u0000",
    "\0\u{7}\u{8}\u{b}\u{c}\u{1b}\u{1f}",
    "\u{7f}\u{84}\u{85}\u{9f}",
    "\u{2028}\u{2029}\u{feff}\u{fffe}\u{ffff}",
    "é日🌰",
];

fn convert(input_format: &str, data: &[u8]) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["-f", input_format, "-o", "yaml", "-vF", "__never_emitted__"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let out = std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(data));
        let out = child.wait_with_output().unwrap();
        let _ = writer.join().unwrap(); // Preserve diagnostics if the command exits early.
        out
    });
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

// Build the tree from an independent parser's events. Only the plain
// scalars this emitter uses for non-strings need type resolution here.
fn documents(input: &str) -> Vec<Value> {
    fn value<'a>(event: Event<'a>, events: &mut impl Iterator<Item = Event<'a>>) -> Value {
        match event {
            Event::Scalar(text, ScalarStyle::Plain, ..) => {
                serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text.into_owned()))
            }
            Event::Scalar(text, ..) => Value::String(text.into_owned()),
            Event::SequenceStart(..) => {
                let mut items = Vec::new();
                loop {
                    let event = events.next().unwrap();
                    if event == Event::SequenceEnd {
                        return Value::Array(items);
                    }
                    items.push(value(event, events));
                }
            }
            Event::MappingStart(..) => {
                let mut fields = Map::new();
                loop {
                    let event = events.next().unwrap();
                    if event == Event::MappingEnd {
                        return Value::Object(fields);
                    }
                    let Value::String(key) = value(event, events) else {
                        panic!("non-string mapping key in {fields:?}");
                    };
                    let val = value(events.next().unwrap(), events);
                    assert!(fields.insert(key, val).is_none());
                }
            }
            event => panic!("unexpected YAML event {event:?}"),
        }
    }

    let mut events = Parser::new_from_str(input).map(|ev| ev.expect("valid YAML output").0);
    let mut docs = Vec::new();
    assert_eq!(events.next(), Some(Event::StreamStart));
    while let Some(event) = events.next() {
        if event == Event::StreamEnd {
            break;
        }
        assert!(matches!(event, Event::DocumentStart(..)));
        docs.push(value(events.next().unwrap(), &mut events));
        assert_eq!(events.next(), Some(Event::DocumentEnd));
    }
    docs
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % n
    }

    fn tree(&mut self, depth: usize) -> Value {
        match self.below(if depth == 0 { 5 } else { 7 }) {
            0 => Value::Null,
            1 => json!(self.below(2) == 1),
            2 => json!(self.below(100_000) as i32 - 50_000),
            3 => json!(12.5),
            4 => json!(HARD_STRINGS[self.below(HARD_STRINGS.len())]),
            5 => Value::Array((0..self.below(6)).map(|_| self.tree(depth - 1)).collect()),
            _ => Value::Object(
                (0..self.below(6))
                    .map(|_| {
                        let key = HARD_STRINGS[self.below(HARD_STRINGS.len())].into();
                        (key, self.tree(depth - 1))
                    })
                    .collect(),
            ),
        }
    }
}

#[test]
fn random_trees_round_trip_through_saphyr() {
    let mut rng = Random(0x2983_ae06_72a9_bc34);
    let mut input = Vec::new();
    let mut expected = Vec::new();
    for _ in 0..512 {
        let source = rng.tree(5);
        serde_json::to_writer(&mut input, &source).unwrap();
        input.push(b'\n');
        expected.push(source);
    }

    let actual = convert("jsonl", &input);
    assert_eq!(
        actual.lines().filter(|line| *line == "---").count(),
        expected.len()
    );
    assert_eq!(documents(&actual), expected);
}

#[test]
fn quote_ambiguous_strings_in_keys_and_values() {
    let original = Value::Object(HARD_STRINGS.iter().map(|&s| (s.into(), json!(s))).collect());
    let actual = convert("json", serde_json::to_string(&original).unwrap().as_bytes());
    assert_eq!(documents(&actual), [original]);
    // The parser exposes style rather than resolve YAML 1.1 booleans. Check
    // explicitly so "yes", timestamps, sexagesimal numbers, etc. can't
    // pass this test just because a 1.2 reader would interpret them as strings.
    for event in Parser::new_from_str(&actual) {
        if let Event::Scalar(_, style, ..) = event.unwrap().0 {
            assert_eq!(style, ScalarStyle::DoubleQuoted);
        }
    }
}

#[test]
fn block_layout_starts_nested_items_after_the_mark_and_indents_continuations() {
    let input = br#"{"root":{"items":[{"name":"a","count":1},[],{},[[1,2],3],"end"]}}"#;
    let actual = convert("json", input);
    assert_eq!(
        actual,
        "root:\n  items:\n    - name: a\n      count: 1\n    - []\n    - {}\n    - - - 1\n        - 2\n      - 3\n    - end\n"
    );
    assert_eq!(
        documents(&actual),
        [serde_json::from_slice::<Value>(input).unwrap()]
    );
}

#[test]
fn explicit_keys_preserve_long_and_escape_expanded_keys() {
    // Includes a short source key whose escaped spelling exceeds the limit.
    let original = json!({
        "\u{1f}".repeat(180): false,
        "a".repeat(1024): [0],
        "b".repeat(1025): 1,
        "é".repeat(200): {},
    });
    let actual = convert("json", serde_json::to_string(&original).unwrap().as_bytes());
    assert_eq!(
        documents(&actual).as_slice(),
        std::slice::from_ref(&original)
    );

    let nested = json!([original]);
    let actual = convert("json", serde_json::to_string(&nested).unwrap().as_bytes());
    assert!(actual.starts_with("- ? "));
    assert_eq!(documents(&actual), [nested]);
}

#[test]
fn exponents_stay_numbers_and_root_scalars_keep_one_final_lf() {
    let output = convert("jsonl", b"1e3\nnull\ntrue\n\"yes\"\n");
    assert_eq!(output, "---\n1.0e+3\n---\nnull\n---\ntrue\n---\n\"yes\"\n");
    assert_eq!(
        documents(&output),
        [json!(1000.0), Value::Null, json!(true), json!("yes")]
    );
    assert_eq!(convert("json", b"\"text\""), "text\n");
    assert_eq!(convert("json", b"[]"), "[]\n");
    assert_eq!(convert("json", b"{}"), "{}\n");
}
