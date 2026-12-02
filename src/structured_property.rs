//! Property tests of structured mode on random, damaged documents.
//!
//! - With `--strict`, the output, the error messages and the exit status
//!   are the same as without a prefilter.
//! - Without `--strict`, they are the same for valid input (the prefilter
//!   is sound).
//! - Each output byte comes from the input, in input order (an LF after a
//!   member inside a line can be added).

use super::*;
use crate::sink::{Count, SinkOptions};

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const JSON_KEYS: &[&str] = &[
    "name",
    "port",
    "a",
    "b",
    "Name",
    r"na\u006de",
    r"x\ny",
    "é",
    r"p\/q",
    "id",
    "",
    r"\ud83d",
];
const JSON_SCALARS: &[&str] = &[
    "1",
    "-2.5e3",
    "true",
    "false",
    "null",
    r#""name""#,
    r#""a b""#,
    r#""\u0041""#,
    r#""é""#,
    r#""line\nbreak""#,
    "123456789012345678901234567890",
    r#""""#,
    r#""port 80""#,
];

fn json_value(rng: &mut Rng, depth: usize, pretty: bool, indent: usize, out: &mut String) {
    let nl = |out: &mut String, indent: usize| {
        if pretty {
            out.push('\n');
            out.push_str(&"  ".repeat(indent));
        }
    };
    match rng.below(if depth > 3 { 1 } else { 4 }) {
        0 => out.push_str(rng.pick(JSON_SCALARS)),
        1 => {
            out.push('[');
            let n = rng.below(4);
            for i in 0..n {
                if i > 0 {
                    out.push(',');
                    if !pretty && rng.chance(50) {
                        out.push(' ');
                    }
                }
                nl(out, indent + 1);
                let inner = pretty && rng.chance(80);
                json_value(rng, depth + 1, inner, indent + 1, out);
            }
            if n > 0 {
                nl(out, indent);
            }
            out.push(']');
        }
        _ => {
            out.push('{');
            let n = rng.below(4);
            for i in 0..n {
                if i > 0 {
                    out.push(',');
                    if !pretty && rng.chance(50) {
                        out.push(' ');
                    }
                }
                nl(out, indent + 1);
                out.push('"');
                out.push_str(rng.pick(JSON_KEYS));
                out.push_str("\": ");
                let inner = pretty && rng.chance(80);
                json_value(rng, depth + 1, inner, indent + 1, out);
            }
            if n > 0 {
                nl(out, indent);
            }
            out.push('}');
        }
    }
}

fn json_doc(rng: &mut Rng) -> String {
    let mut out = String::new();
    let pretty = rng.chance(60);
    json_value(rng, 0, pretty, 0, &mut out);
    out.push('\n');
    out
}

fn jsonl_doc(rng: &mut Rng) -> String {
    let mut out = String::new();
    for _ in 0..rng.below(6) + 1 {
        if rng.chance(10) {
            out.push('\n');
        }
        json_value(rng, 0, false, 0, &mut out);
        out.push_str(if rng.chance(20) { "\r\n" } else { "\n" });
    }
    out
}

fn toml_doc(rng: &mut Rng) -> String {
    const KEYS: &[&str] = &[
        "name",
        "port",
        "a",
        "b",
        "\"na\\u006de\"",
        "x.y",
        "id",
        "'é'",
    ];
    const VALUES: &[&str] = &[
        "1",
        "\"name\"",
        "'a b'",
        "\"\\u0041\"",
        "true",
        "1979-05-27",
        "[1, \"port\"]",
        "{ name = 1, b = \"x\" }",
        "\"\"\"\nname\r\nport\"\"\"",
        "0x1F",
        "\"é\"",
    ];
    let mut out = String::new();
    for _ in 0..rng.below(8) + 1 {
        match rng.below(6) {
            0 => {
                let table = rng.pick(&["a", "b", "a.name", "port"]);
                out.push_str(&format!("[{table}]\n"));
            }
            1 => out.push_str("# a comment\n"),
            2 => out.push('\n'),
            _ => {
                let key = rng.pick(KEYS);
                let value = rng.pick(VALUES);
                out.push_str(&format!("{key} = {value}\n"));
            }
        }
    }
    out
}

fn xml_element(rng: &mut Rng, depth: usize, out: &mut String) {
    const NAMES: &[&str] = &["name", "port", "a", "b", "ns:id", "é"];
    const TEXT: &[&str] = &[
        "name",
        "a&amp;b",
        "&#110;ame",
        "port 80",
        "<![CDATA[x<name]]>",
        "é",
        " ",
    ];
    let name = rng.pick(NAMES);
    out.push('<');
    out.push_str(name);
    if rng.chance(40) {
        let key = rng.pick(&["k", "name"]);
        let value = rng.pick(&["a", "name", "a\tb", "&lt;"]);
        out.push_str(&format!(" {key}=\"{value}\""));
    }
    if rng.chance(20) {
        out.push_str("/>");
        return;
    }
    out.push('>');
    let n = if depth > 3 { 0 } else { rng.below(4) };
    for _ in 0..n {
        if rng.chance(50) {
            out.push_str("\n  ");
        }
        if rng.chance(60) {
            xml_element(rng, depth + 1, out);
        } else if rng.chance(20) {
            out.push_str("<!-- c -->");
        } else {
            out.push_str(rng.pick(TEXT));
        }
    }
    if rng.chance(50) {
        out.push('\n');
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

fn xml_doc(rng: &mut Rng) -> String {
    let mut out = String::new();
    if rng.chance(50) {
        out.push_str("<?xml version=\"1.0\"?>\n");
    }
    xml_element(rng, 0, &mut out);
    out.push('\n');
    out
}

fn yaml_scalar(rng: &mut Rng, indent: usize) -> String {
    const SCALARS: &[&str] = &[
        "name",
        "port 80",
        "a b",
        "é",
        "1",
        "true",
        "~",
        "'it''s'",
        "\"na\\u006de\"",
        "\"\\x41 b\"",
        "\"line\\nbreak\"",
        "[a, port]",
        "{name: 1, b: x}",
        "*a",
        "!!str 80",
        "",
    ];
    let pad = " ".repeat(indent + 2);
    match rng.below(10) {
        0 => format!("|\n{pad}name\n{pad}  port\n"),
        1 => format!(">-\n{pad}a\n{pad}b\n"),
        2 => format!("a\n{pad}b\n"),
        3 => format!("\"x\n{pad}name\"\n"),
        _ => format!("{}\n", rng.pick(SCALARS)),
    }
}

fn yaml_block(rng: &mut Rng, indent: usize, depth: usize, out: &mut String) {
    const KEYS: &[&str] = &[
        "name",
        "port",
        "a",
        "b",
        "\"na\\u006de\"",
        "'x y'",
        "é",
        "id",
        "<<",
    ];
    let pad = " ".repeat(indent);
    // The top level is a mapping (it follows the `base` key).
    let sequence = depth > 0 && rng.chance(30);
    for _ in 0..rng.below(4) + 1 {
        if rng.chance(10) {
            out.push_str(&format!("{pad}# a comment\n"));
        }
        if sequence {
            out.push_str(&pad);
            out.push('-');
        } else {
            out.push_str(&pad);
            out.push_str(rng.pick(KEYS));
            out.push(':');
        }
        if depth < 3 && rng.chance(35) {
            if rng.chance(30) {
                out.push_str(" &a");
            }
            out.push('\n');
            yaml_block(rng, indent + 2, depth + 1, out);
        } else {
            out.push(' ');
            out.push_str(&yaml_scalar(rng, indent));
        }
    }
}

fn yaml_doc(rng: &mut Rng) -> String {
    let mut out = String::new();
    for i in 0..rng.below(3) + 1 {
        if i > 0 || rng.chance(30) {
            out.push_str("---\n");
        }
        // The anchor first, so that most aliases are valid.
        out.push_str("base: &a {name: 1}\n");
        yaml_block(rng, 0, 0, &mut out);
    }
    if rng.chance(20) {
        out = out.replace('\n', "\r\n");
    }
    // Input with no line break at the end (review: a block scalar there).
    if rng.chance(25) {
        let trimmed = out.trim_end_matches(['\r', '\n']).len();
        out.truncate(trimmed);
    }
    out
}

fn damage(rng: &mut Rng, doc: &mut Vec<u8>) {
    if doc.is_empty() {
        return;
    }
    match rng.below(3) {
        0 => doc.truncate(rng.below(doc.len())),
        1 => {
            let at = rng.below(doc.len());
            doc[at] = *[
                b'{', b'"', b'\\', b',', b'<', b'&', b']', b'=', 0xff, b'\n', b':', b'-', b'\t',
            ]
            .get(rng.below(13))
            .unwrap();
        }
        _ => {
            let at = rng.below(doc.len());
            doc.insert(at, b"\"\\<&,"[rng.below(5)]);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    out: Vec<u8>,
    messages: Vec<String>,
    failed: bool,
    selected: bool,
}

fn run(cfg: &Config, numbers: bool, input: &[u8], prefilter: bool) -> Run {
    let count = cfg.count.then_some(if cfg.invert {
        Count::Lines
    } else {
        Count::Sections
    });
    let mut sink = Sink::new(
        Vec::new(),
        SinkOptions {
            line_numbers: numbers,
            count,
            files_with_matches: cfg.files_with_matches,
            ..SinkOptions::default()
        },
    );
    let mut st = Structured::new(cfg);
    st.use_prefilter = prefilter;
    sink.start_file(b"t");
    let mut prefix = Vec::new();
    match st.route(
        None,
        b"t",
        input,
        &mut prefix,
        &mut sink,
        &|_: &mut Vec<u8>, _| {},
    ) {
        Route::Done(result) => assert!(result.is_ok(), "{result:?}"),
        Route::Text(_) => panic!("a structured format must not be text"),
    }
    let selected = sink.end_file().unwrap();
    Run {
        out: std::mem::take(sink.writer_mut()),
        messages: std::mem::take(&mut st.messages),
        failed: st.failed,
        selected,
    }
}

/// Each output byte comes from the input in order. A line end (LF, or
/// CR LF as in its source line) can be added where the input has none at
/// that point (after a member inside a line), and blanks at the start of
/// an output line (the column of a member).
fn from_input(out: &[u8], input: &[u8], added_lf: bool) -> bool {
    let mut j = 0;
    let mut line_start = true;
    let mut i = 0;
    while i < out.len() {
        let b = out[i];
        i += 1;
        // Blanks at the start of a line can be added (a member inside a
        // line keeps its column).
        if line_start && added_lf && (b == b' ' || b == b'\t') {
            continue;
        }
        line_start = b == b'\n';
        if added_lf && b == b'\r' && out.get(i) == Some(&b'\n') {
            if input[j.min(input.len())..].starts_with(b"\r\n") {
                j += 2;
            }
            i += 1;
            line_start = true;
            continue;
        }
        if b == b'\n' && added_lf {
            if input.get(j) == Some(&b'\n') {
                j += 1;
            }
            continue;
        }
        match memchr::memchr(b, &input[j.min(input.len())..]) {
            Some(k) => j += k + 1,
            None => return false,
        }
    }
    true
}

#[test]
fn prefilter_and_strict_keep_the_results() {
    const PATTERNS: &[&str] = &[
        "name", "port", "^a$", "b", "na", "é", "x\ny", "NAME", "a|port", "1", "true", "id", "a b",
        "\u{fffd}", "ame$", "^p", "/", "A", "80", "port\n", "b\n",
    ];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut checked = [0usize; 4];
    let mut skipped_errors = 0;
    for round in 0..7500 {
        let kind = [Kind::Json, Kind::Jsonl, Kind::Toml, Kind::Xml, Kind::Yaml][round % 5];
        let mut doc = match kind {
            Kind::Json => json_doc(&mut rng),
            Kind::Jsonl => jsonl_doc(&mut rng),
            Kind::Toml => toml_doc(&mut rng),
            Kind::Yaml => yaml_doc(&mut rng),
            _ => xml_doc(&mut rng),
        }
        .into_bytes();
        let damaged = rng.chance(40);
        if damaged {
            damage(&mut rng, &mut doc);
        }
        let mut patterns = vec![rng.pick(PATTERNS).to_string()];
        if rng.chance(15) {
            patterns.push(rng.pick(PATTERNS).to_string());
        }
        let mut cfg = Config {
            patterns,
            ignore_case: rng.chance(20),
            fixed_strings: rng.chance(10),
            invert: rng.chance(30),
            count: rng.chance(10),
            files_with_matches: rng.chance(10),
            keys_only: rng.chance(15),
            format: match kind {
                Kind::Json => Format::Json,
                Kind::Jsonl => Format::Jsonl,
                Kind::Toml => Format::Toml,
                Kind::Yaml => Format::Yaml,
                _ => Format::Xml,
            },
            select: match rng.below(5) {
                0 => Select::Parent(1),
                1 => Select::Parent(2),
                2 => Select::Top,
                _ => Select::Own,
            },
            ..Config::default()
        };
        cfg.values_only = !cfg.keys_only && rng.chance(15);
        // --cisco with -F is a usage error.
        cfg.cisco = !cfg.fixed_strings && rng.chance(10);
        // -w: complete JSON Lines records.
        cfg.whole_records = kind == Kind::Jsonl && rng.chance(30);
        let numbers = rng.chance(20);
        let reference = run(&cfg, numbers, &doc, false);
        let fast = run(&cfg, numbers, &doc, true);
        cfg.strict = true;
        let strict = run(&cfg, numbers, &doc, true);
        // -l stops at the first selection; with --strict the check goes on.
        let strict_reference = if cfg.files_with_matches {
            run(&cfg, numbers, &doc, false)
        } else {
            reference.clone()
        };
        let context = || {
            format!(
                "round {round}, {kind:?}, {:?}, invert {}, -l {}, cisco {}, keys {}, values {}, scope {:?}, case {}, fixed {}, whole {}\n--- input\n{}",
                cfg.patterns,
                cfg.invert,
                cfg.files_with_matches,
                cfg.cisco,
                cfg.keys_only,
                cfg.values_only,
                cfg.select,
                cfg.ignore_case,
                cfg.fixed_strings,
                cfg.whole_records,
                String::from_utf8_lossy(&doc)
            )
        };
        assert!(
            !(reference.failed && reference.messages.is_empty()),
            "the options were not accepted: {}",
            context()
        );
        assert_eq!(strict, strict_reference, "--strict differs: {}", context());
        if !reference.failed {
            assert_eq!(fast, reference, "the prefilter differs: {}", context());
        } else if fast != reference {
            skipped_errors += 1;
        }
        if !numbers && !cfg.count && !cfg.files_with_matches {
            assert!(
                from_input(&reference.out, &doc, !cfg.invert),
                "output bytes not from the input: {}\n--- output\n{}",
                context(),
                String::from_utf8_lossy(&reference.out)
            );
        }
        checked[usize::from(damaged) * 2 + usize::from(reference.failed)] += 1;
    }
    // The generator covers valid and broken input, with and without errors.
    // Without --strict the prefilter skips some broken documents.
    assert!(checked[0] > 1000 && checked[3] > 500, "{checked:?}");
    assert!(skipped_errors > 50, "{skipped_errors}");
}

/// Characters of the spelled texts: ASCII, two-byte, four-byte, and the
/// characters that need an escape or a reference in some format.
const CHARS: &[char] = &[
    'a', 'b', 'A', 'x', 'é', '😀', '/', '&', '<', '>', '"', '\'', '\\', ' ', '1',
];

fn hex(rng: &mut Rng, value: u32, width: usize) -> String {
    let text = format!("{value:0width$x}");
    if rng.chance(50) {
        text.to_uppercase()
    } else {
        text
    }
}

fn json_spelling(rng: &mut Rng, c: char) -> String {
    let must = matches!(c, '"' | '\\');
    match rng.below(4) {
        0 if !must => c.to_string(),
        1 if matches!(c, '"' | '\\' | '/') => format!("\\{c}"),
        _ => {
            let mut units = [0u16; 2];
            c.encode_utf16(&mut units)
                .iter()
                .map(|&u| format!("\\u{}", hex(rng, u32::from(u), 4)))
                .collect()
        }
    }
}

fn xml_spelling(rng: &mut Rng, c: char, attribute: bool) -> String {
    let must = matches!(c, '&' | '<') || (attribute && c == '"');
    let zeros = "0".repeat(rng.below(3) * rng.below(12));
    match rng.below(4) {
        0 if !must => c.to_string(),
        1 => match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            '\'' => "&apos;".into(),
            _ => format!("&#{zeros}{};", u32::from(c)),
        },
        2 => format!("&#{zeros}{};", u32::from(c)),
        _ => format!("&#x{zeros}{};", hex(rng, u32::from(c), 1)),
    }
}

fn toml_spelling(rng: &mut Rng, c: char) -> String {
    let must = matches!(c, '"' | '\\');
    match rng.below(4) {
        0 if !must => c.to_string(),
        1 if must => format!("\\{c}"),
        2 if u32::from(c) <= 0xffff => format!("\\u{}", hex(rng, u32::from(c), 4)),
        _ => format!("\\U{}", hex(rng, u32::from(c), 8)),
    }
}

/// A space that YAML folding can write as a line break: one space between
/// two characters that are not spaces.
fn foldable(chars: &[char], i: usize) -> bool {
    chars[i] == ' ' && i > 0 && i + 1 < chars.len() && chars[i - 1] != ' ' && chars[i + 1] != ' '
}

/// A double-quoted or single-quoted YAML scalar for `text`, with random
/// escapes and folded spaces (continuation lines indented by two spaces).
fn yaml_quoted(rng: &mut Rng, text: &str, fold: bool, escapes: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    if !escapes || rng.chance(50) {
        out.push('\'');
        for (i, &c) in chars.iter().enumerate() {
            match c {
                '\'' => out.push_str("''"),
                ' ' if fold && foldable(&chars, i) && rng.chance(30) => out.push_str("\n  "),
                c => out.push(c),
            }
        }
        out.push('\'');
        return out;
    }
    out.push('"');
    for (i, &c) in chars.iter().enumerate() {
        let code = u32::from(c);
        let must = matches!(c, '"' | '\\');
        match rng.below(6) {
            0 if !must => out.push(c),
            1 if fold && c == ' ' && foldable(&chars, i) => out.push_str("\n  "),
            1 if matches!(c, '"' | '\\' | '/' | ' ') => {
                out.push('\\');
                out.push(c);
            }
            2 if code <= 0xff => out.push_str(&format!("\\x{}", hex(rng, code, 2))),
            3 if code <= 0xffff => out.push_str(&format!("\\u{}", hex(rng, code, 4))),
            4 => out.push_str(&format!("\\U{}", hex(rng, code, 8))),
            _ if !must => out.push(c),
            _ => out.push_str(&format!("\\u{}", hex(rng, code, 4))),
        }
    }
    out.push('"');
    out
}

/// A YAML scalar for `text`: quoted, plain, or (for a value) a literal or
/// folded block scalar.
fn yaml_spelled(rng: &mut Rng, text: &str, key: bool, escapes: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let plain_ok = chars.first().is_some_and(|c| c.is_alphanumeric())
        && chars.last().is_some_and(|&c| c != ' ')
        && !chars
            .iter()
            .any(|c| matches!(c, '"' | '\'' | '&' | '<' | '>'))
        && !chars.windows(2).any(|w| w == [' ', ' '])
        && !matches!(text, "true" | "1" | "x");
    match rng.below(4) {
        0 if plain_ok => {
            let mut out = String::new();
            for (i, &c) in chars.iter().enumerate() {
                if !key && c == ' ' && foldable(&chars, i) && rng.chance(30) {
                    out.push_str("\n  ");
                } else {
                    out.push(c);
                }
            }
            out
        }
        1 if !key => {
            // A block scalar with an indentation indicator (so leading
            // spaces stay) and no final line break.
            if rng.chance(50) {
                let chomp = if rng.chance(50) { "-" } else { "" };
                format!("|2{chomp}\n  {text}")
            } else {
                let mut out = String::from(">2-\n  ");
                for (i, &c) in chars.iter().enumerate() {
                    if c == ' ' && foldable(&chars, i) && rng.chance(50) {
                        out.push_str("\n  ");
                    } else {
                        out.push(c);
                    }
                }
                out
            }
        }
        _ => yaml_quoted(rng, text, !key, escapes),
    }
}

fn spelled(rng: &mut Rng, text: &str, spell: &mut dyn FnMut(&mut Rng, char) -> String) -> String {
    text.chars().map(|c| spell(rng, c)).collect()
}

/// The prefilter decides exactly as the engine: for valid documents with
/// random spellings of the same text (raw characters, escapes, references
/// with leading zeros, hex and decimal, hex digits in both cases), the
/// default output and status equal a run without prefilter.
#[test]
fn prefilter_matches_the_engine_on_spellings() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for round in 0..7500 {
        let kind = [Kind::Json, Kind::Jsonl, Kind::Toml, Kind::Xml, Kind::Yaml][round % 5];
        // Half of the YAML documents have no backslash, so that only the
        // white-space and quote rule of the prefilter can prove a match.
        let escapes = kind != Kind::Yaml || rng.chance(50);
        let chars: &[char] = if escapes { CHARS } else { &CHARS[..12] };
        let texts: Vec<String> = (0..4)
            .map(|_| {
                (0..rng.below(5) + 1)
                    .map(|_| {
                        // More spaces: folding needs them.
                        if !escapes && rng.chance(25) {
                            ' '
                        } else {
                            chars[rng.below(chars.len())]
                        }
                    })
                    .collect()
            })
            .collect();
        let doc = match kind {
            Kind::Yaml => {
                let mut d = String::new();
                for (i, t) in texts.iter().enumerate() {
                    let key = yaml_spelled(&mut rng, t, true, escapes);
                    let value = yaml_spelled(&mut rng, &texts[(i + 1) % 4], false, escapes);
                    if rng.chance(25) {
                        let item = yaml_quoted(&mut rng, &texts[(i + 2) % 4], true, escapes);
                        d.push_str(&format!("{key}: [{item}]\n"));
                    } else {
                        d.push_str(&format!("{key}: {value}\n"));
                    }
                }
                if rng.chance(20) {
                    d = d.replace('\n', "\r\n");
                }
                if rng.chance(25) {
                    let trimmed = d.trim_end_matches(['\r', '\n']).len();
                    d.truncate(trimmed);
                }
                d
            }
            Kind::Json => {
                let mut d = String::from("{");
                for (i, t) in texts.iter().enumerate() {
                    let key = spelled(&mut rng, t, &mut json_spelling);
                    let value = spelled(&mut rng, &texts[(i + 1) % 4], &mut json_spelling);
                    d.push_str(&format!(
                        "{}\"{key}\": [\"{value}\"]",
                        if i > 0 { ",\n " } else { "\n " }
                    ));
                }
                d + "\n}\n"
            }
            Kind::Jsonl => texts
                .iter()
                .map(|t| {
                    let v = spelled(&mut rng, t, &mut json_spelling);
                    format!("{{\"k\":\"{v}\"}}\n")
                })
                .collect(),
            Kind::Toml => texts
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let v = spelled(&mut rng, t, &mut toml_spelling);
                    format!("k{i} = \"{v}\"\n")
                })
                .collect(),
            _ => {
                let mut d = String::from("<r>\n");
                for t in &texts {
                    let a = spelled(&mut rng, t, &mut |r, c| xml_spelling(r, c, true));
                    let v = spelled(&mut rng, t.trim(), &mut |r, c| xml_spelling(r, c, false));
                    d.push_str(&format!("  <e a=\"{a}\">{v}</e>\n"));
                }
                d + "</r>\n"
            }
        };
        let source = &texts[rng.below(4)];
        let chars: Vec<char> = source.chars().collect();
        let from = rng.below(chars.len());
        let to = from + 1 + rng.below(chars.len() - from);
        let literal: String = chars[from..to].iter().collect();
        let fixed = rng.chance(50);
        let literal = if fixed {
            literal
        } else {
            // The same literal as a regular expression, with an optional
            // part that has no required literal.
            let escaped = regex_syntax::escape(&literal);
            match rng.below(4) {
                0 => format!("{escaped}(x)?"),
                1 => format!("(?:{escaped}|zz)"),
                _ => escaped,
            }
        };
        let numbers = rng.chance(20);
        let mut cfg = Config {
            patterns: vec![if rng.chance(10) { "zz".into() } else { literal }],
            fixed_strings: fixed,
            ignore_case: rng.chance(20),
            invert: rng.chance(30),
            count: rng.chance(15),
            files_with_matches: rng.chance(15),
            cisco: !fixed && rng.chance(15),
            select: match rng.below(5) {
                0 => Select::Parent(1),
                1 => Select::Parent(2),
                2 => Select::Top,
                _ => Select::Own,
            },
            keys_only: rng.chance(15),
            format: match kind {
                Kind::Json => Format::Json,
                Kind::Jsonl => Format::Jsonl,
                Kind::Toml => Format::Toml,
                Kind::Yaml => Format::Yaml,
                _ => Format::Xml,
            },
            ..Config::default()
        };
        cfg.values_only = !cfg.keys_only && rng.chance(15);
        let reference = run(&cfg, numbers, doc.as_bytes(), false);
        assert!(
            !reference.failed,
            "invalid generated document {:?}: {doc}",
            reference.messages
        );
        let context = || {
            format!(
                "round {round}, {kind:?}, {:?}, fixed {}, case {}, invert {}, count {}, -l {}, cisco {}, scope {:?}, keys {}, values {}, numbers {numbers}\n{doc}",
                cfg.patterns,
                cfg.fixed_strings,
                cfg.ignore_case,
                cfg.invert,
                cfg.count,
                cfg.files_with_matches,
                cfg.cisco,
                cfg.select,
                cfg.keys_only,
                cfg.values_only,
            )
        };
        let fast = run(&cfg, numbers, doc.as_bytes(), true);
        assert_eq!(fast, reference, "{}", context());
        cfg.strict = true;
        let strict = run(&cfg, numbers, doc.as_bytes(), true);
        assert_eq!(strict, reference, "--strict, {}", context());
    }
}

/// Review: a block scalar at the end of input with no line break. For each
/// style, chomping, indentation indicator and ending, the default run and
/// the --strict run equal a run with no prefilter at all.
#[test]
fn block_scalars_at_the_end_of_input() {
    let mut checked = 0;
    for style in ["|", ">"] {
        for chomp in ["", "-", "+"] {
            for indicator in ["", "2"] {
                for body in ["  a", "  a\n  b", "  b\n\n  a", "  a\n   c"] {
                    for ending in ["", "\n", "\r\n", "\n\n"] {
                        for prefix in ["k: ", "- ", "--- "] {
                            let doc = format!("{prefix}{style}{indicator}{chomp}\n{body}{ending}");
                            for pattern in ["a\n", "a\n\n", "^a$", "b\na", "b a", "a\n  c"] {
                                let mut cfg = Config {
                                    patterns: vec![pattern.to_string()],
                                    format: Format::Yaml,
                                    ..Config::default()
                                };
                                let reference = run(&cfg, false, doc.as_bytes(), false);
                                assert!(!reference.failed, "{doc:?}: {:?}", reference.messages);
                                let fast = run(&cfg, false, doc.as_bytes(), true);
                                assert_eq!(fast, reference, "{doc:?} {pattern:?}");
                                cfg.strict = true;
                                let strict = run(&cfg, false, doc.as_bytes(), true);
                                assert_eq!(strict, reference, "--strict {doc:?} {pattern:?}");
                                checked += usize::from(reference.selected);
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 100, "{checked}");
}
