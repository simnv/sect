//! Differential test of the YAML engine against `saphyr-parser`.
//!
//! For each document, both parsers give the list of scalars in source order:
//! the role (key or not), the decoded text and the start offset. The engine
//! gives them through a query that matches all tokens and records the text
//! given to the matcher; the hits are the token spans. The two lists must be
//! equal, and both parsers must agree on whether the document is valid.
//! Empty nodes (`key:`) are in the lists too, without a start offset:
//! saphyr-parser puts them at the next token.
//!
//! The inputs of the YAML test suite are in `tests/data/yaml-test-suite.txt`
//! (data release 2022-01-17, MIT License).

use std::cell::RefCell;

use saphyr_parser::{Event, Parser, ScalarStyle};
use sect_cli::format::{Query, Scope, Selection};
use sect_cli::yaml::select;

#[derive(Debug, PartialEq, Eq, Clone)]
struct Scalar {
    key: bool,
    text: String,
    start: usize,
}

/// The start of an empty node: not compared.
const EMPTY: usize = usize::MAX;

/// The scalars as the engine tests them, or the error offset.
fn engine(input: &str) -> Result<Vec<Scalar>, usize> {
    let mut all = Vec::new();
    for key in [true, false] {
        let texts = RefCell::new(Vec::new());
        let is_match = |b: &[u8]| {
            texts
                .borrow_mut()
                .push(String::from_utf8_lossy(b).into_owned());
            true
        };
        let q = Query {
            is_match: &is_match,
            keys: key,
            values: !key,
            scope: Scope::Own,
        };
        let s: Selection = select(input.as_bytes(), &q);
        s.check(input.len()).unwrap();
        if let Some(e) = s.error {
            return Err(e.offset);
        }
        let texts = texts.into_inner();
        assert_eq!(texts.len(), s.hits.len());
        for (mut text, hit) in texts.into_iter().zip(s.hits) {
            // A block scalar whose last line has no line break has no final
            // LF (spec section 7); saphyr-parser gives one.
            let bytes = input.as_bytes();
            let header = &bytes[hit.start..hit.end.min(hit.start + 4)];
            if hit.end == bytes.len()
                && bytes[hit.clone()].iter().any(|&b| b == b'\n' || b == b'\r')
                && !bytes.ends_with(b"\n")
                && !bytes.ends_with(b"\r")
                && matches!(header.first(), Some(b'|' | b'>'))
                && !header
                    .iter()
                    .take_while(|b| !b.is_ascii_whitespace())
                    .any(|&b| b == b'-')
            {
                text.push('\n');
            }
            let start = if hit.is_empty() { EMPTY } else { hit.start };
            all.push((hit.start, Scalar { key, text, start }));
        }
    }
    // Keys first at one offset: an empty key and an empty value can be at
    // the same offset (`{? }`).
    all.sort_by_key(|(at, s)| (*at, !s.key));
    Ok(all.into_iter().map(|(_, s)| s).collect())
}

/// The scalars as saphyr-parser reports them, or the error offset (in bytes).
fn reference(input: &str) -> Result<Vec<Scalar>, usize> {
    let mut byte_of: Vec<usize> = input.char_indices().map(|(i, _)| i).collect();
    byte_of.push(input.len());
    // For each open collection: is it a mapping, and how many nodes it has.
    let mut stack: Vec<(bool, usize)> = Vec::new();
    let mut out = Vec::new();
    for ev in Parser::new_from_str(input) {
        let (ev, span) = ev.map_err(|e| byte_of[e.marker().index().min(byte_of.len() - 1)])?;
        let start = skip_properties(input.as_bytes(), byte_of[span.start.index()]);
        let key = matches!(stack.last(), Some((true, n)) if n % 2 == 0);
        let node = |out: &mut Vec<Scalar>, text: Option<String>| {
            if let Some(text) = text {
                out.push(Scalar { key, text, start });
            }
        };
        match ev {
            Event::Scalar(v, style, ..) => {
                if style == ScalarStyle::Plain && v.is_empty() {
                    // An empty node. The engine does not test an empty
                    // document.
                    if !stack.is_empty() {
                        out.push(Scalar {
                            key,
                            text: String::new(),
                            start: EMPTY,
                        });
                    }
                } else {
                    node(&mut out, Some(v.into_owned()));
                }
            }
            Event::Alias(_) => {
                let end = byte_of[span.end.index()];
                node(&mut out, Some(input[start..end].to_string()));
            }
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                node(&mut out, None);
                stack.push((matches!(ev, Event::MappingStart(..)), 0));
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                stack.pop();
            }
            _ => continue,
        }
        if let Some(top) = stack.last_mut() {
            top.1 += 1;
        }
    }
    Ok(out)
}

/// The engine and the reference agree. Spec 7: a block scalar whose last
/// line has no line break has no final LF in the text; saphyr-parser adds
/// one (as libyaml does), so that LF of the last scalar is not compared.
fn same(input: &str, a: &[Scalar], b: &[Scalar]) -> bool {
    if a == b {
        return true;
    }
    let (Some((la, ra)), Some((lb, rb))) = (a.split_last(), b.split_last()) else {
        return false;
    };
    ra == rb
        && !input.ends_with(['\n', '\r'])
        && la.key == lb.key
        && la.start == lb.start
        && la.start != EMPTY
        && matches!(input.as_bytes().get(la.start), Some(b'|' | b'>'))
        && lb.text.strip_suffix('\n') == Some(la.text.as_str())
}

/// The reference spans of a node start at its anchor or tag; the engine
/// reports the span of the scalar token.
fn skip_properties(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (s[i] == b'!' || s[i] == b'&') {
        while i < s.len() && !b" \t\r\n".contains(&s[i]) {
            i += 1;
        }
        loop {
            match s.get(i) {
                Some(b' ' | b'\t' | b'\r' | b'\n') => i += 1,
                Some(b'#') => {
                    while i < s.len() && s[i] != b'\n' {
                        i += 1;
                    }
                }
                _ => break,
            }
        }
    }
    i
}

/// Compares the two parsers on one document. Returns a description of the
/// difference.
fn compare(input: &str) -> Option<String> {
    match (engine(input), reference(input)) {
        (Ok(a), Ok(b)) if same(input, &a, &b) => None,
        (Ok(a), Ok(b)) => {
            let i = a
                .iter()
                .zip(&b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len()));
            Some(format!(
                "scalars differ at {i}: engine {:?}, reference {:?}",
                a.get(i),
                b.get(i)
            ))
        }
        (Err(_), Err(_)) => None,
        (Ok(_), Err(e)) => Some(format!("only the reference fails (at {e})")),
        (Err(e), Ok(_)) => Some(format!("only the engine fails (at {e})")),
    }
}

/// The cases of `tests/data/yaml-test-suite.txt`: id, invalid, input.
fn suite_cases() -> Vec<(String, bool, String)> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/yaml-test-suite.txt"
    );
    // No input has a CR: undo a CRLF conversion of the checkout.
    let data = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let mut rest = data.as_str();
    let mut cases = Vec::new();
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n').unwrap();
        rest = after;
        let Some(head) = line.strip_prefix("=== ") else {
            assert!(line.starts_with('#'), "{line:?}");
            continue;
        };
        let mut words = head.split(' ');
        let (Some(id), Some(kind), Some(len)) = (words.next(), words.next(), words.next()) else {
            panic!("{line:?}");
        };
        let len: usize = len.parse().unwrap();
        cases.push((id.to_string(), kind == "error", rest[..len].to_string()));
        rest = rest[len..].strip_prefix('\n').unwrap();
    }
    cases
}

/// For each case of the YAML test suite, the engine agrees with the suite
/// on validity and with saphyr-parser on the scalars.
#[test]
fn yaml_test_suite() {
    let cases = suite_cases();
    assert_eq!(cases.len(), 402);
    let mut failed = Vec::new();
    for (id, invalid, input) in &cases {
        if *invalid != engine(input).is_err() {
            failed.push(format!("{id}: the suite says invalid={invalid}"));
        }
        if let Some(d) = compare(input) {
            failed.push(format!("{id}: {d}"));
        }
        // No panic and valid results for each scope.
        for scope in [Scope::Own, Scope::Parent(1), Scope::Top] {
            let is_match = |b: &[u8]| b.len().is_multiple_of(2);
            let q = Query {
                is_match: &is_match,
                keys: true,
                values: true,
                scope,
            };
            if let Err(e) = select(input.as_bytes(), &q).check(input.len()) {
                failed.push(format!("{id}: {e}"));
            }
        }
    }
    for f in &failed {
        eprintln!("{f}");
    }
    assert!(
        failed.is_empty(),
        "{} of {} cases fail",
        failed.len(),
        cases.len()
    );
}

// ---------------------------------------------------------------------------
// The model: a generator of YAML documents that records, while it writes,
// the byte range of each member and each scalar token with its decoded text.

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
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

#[derive(Clone, Debug)]
struct Member {
    start: usize,
    end: usize,
    parent: Option<usize>,
    /// The column of the key or `-` of a block member.
    col: Option<usize>,
}

#[derive(Clone, Debug)]
struct Tok {
    span: std::ops::Range<usize>,
    text: String,
    key: bool,
    member: usize,
}

struct Gen {
    rng: Rng,
    out: String,
    nl: &'static str,
    members: Vec<Member>,
    toks: Vec<Tok>,
    stack: Vec<usize>,
    last_end: usize,
    /// The anchors of the current document (an alias needs one).
    anchors: Vec<String>,
    /// An anchor or tag was written for the next node (not an alias then).
    props: bool,
    /// The block members closed since the last token, inner first, that
    /// can still take a trailing comment line.
    closed: Vec<usize>,
    /// The last token is a block scalar (a deeper comment line would be
    /// its content).
    after_block: bool,
}

/// Plain scalars that are valid in block and flow context.
const PLAIN: &[&str] = &[
    "alpha",
    "beta gamma",
    "x-1",
    "Дом",
    "日本語",
    "a:b",
    "http://h/p#frag",
    "3.14",
    "true",
    "null",
    "~",
    "-5",
    "a.b",
    "über alles",
    "k8s",
    "v1",
    "x",
    "y",
    "a,b",
];
/// Words for multi-line plain scalars and block scalars.
const WORDS: &[&str] = &["one", "two", "three", "четыре", "five", "six7", "x", "y"];

impl Gen {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed | 1);
        let nl = if rng.chance(20) { "\r\n" } else { "\n" };
        Gen {
            rng,
            out: String::new(),
            nl,
            members: Vec::new(),
            toks: Vec::new(),
            stack: Vec::new(),
            last_end: 0,
            anchors: Vec::new(),
            props: false,
            closed: Vec::new(),
            after_block: false,
        }
    }

    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }
    fn nl(&mut self) {
        self.out.push_str(self.nl);
    }
    fn indent(&mut self, n: usize) {
        for _ in 0..n {
            self.out.push(' ');
        }
    }
    /// Writes a token that can end a member.
    fn mark(&mut self, s: &str) {
        self.out.push_str(s);
        self.last_end = self.out.len();
        self.closed.clear();
        self.after_block = false;
    }
    fn open(&mut self, start: usize) {
        self.open_at(start, None);
    }
    fn open_at(&mut self, start: usize, col: Option<usize>) {
        self.members.push(Member {
            start,
            end: 0,
            parent: self.stack.last().copied(),
            col,
        });
        self.stack.push(self.members.len() - 1);
    }
    fn close(&mut self) {
        let m = self.stack.pop().unwrap();
        self.members[m].end = self.last_end;
        if self.members[m].col.is_some() {
            self.closed.push(m);
        }
    }
    /// An empty node: tested as the empty string, with a zero-width hit
    /// after the last token (or at the start of its member).
    fn empty(&mut self, key: bool) {
        let member = *self.stack.last().unwrap();
        let at = self.last_end.max(self.members[member].start);
        self.toks.push(Tok {
            span: at..at,
            text: String::new(),
            key,
            member,
        });
    }
    /// Sometimes a comment line after the block member at column `n`,
    /// deeper than `n`: it belongs to the member, to the open members
    /// around it, and to the members closed just before it that are less
    /// deep than the comment.
    fn tail(&mut self, n: usize) {
        if self.after_block || !self.rng.chance(10) {
            return;
        }
        let col = n + 1 + self.rng.below(2);
        self.indent(col);
        self.w("# tail");
        let end = self.out.len();
        let mut keep = Vec::new();
        for &m in &self.closed {
            if self.members[m].col.is_some_and(|c| col > c) {
                self.members[m].end = end;
                keep.push(m);
            }
        }
        self.closed = keep;
        self.last_end = end;
        self.nl();
    }
    fn tok(&mut self, raw: &str, text: String, key: bool) {
        let start = self.out.len();
        self.mark(raw);
        self.toks.push(Tok {
            span: start..self.out.len(),
            text,
            key,
            member: *self.stack.last().unwrap(),
        });
    }

    /// Comment lines before a block member at column `n`. Returns the start
    /// of the lines that belong to the member.
    fn leading(&mut self, n: usize) -> Option<usize> {
        if self.rng.chance(10) {
            // Not attached: another column, or a blank line after it.
            // A deeper column could be the content of a block scalar.
            if n > 0 && self.rng.chance(50) {
                self.indent(n - 1);
                self.w("# other column");
                self.nl();
            } else {
                self.indent(n);
                self.w("# loose");
                self.nl();
                self.nl();
            }
        }
        if !self.rng.chance(20) {
            return None;
        }
        let start = self.out.len() + n;
        for _ in 0..1 + self.rng.below(2) {
            self.indent(n);
            self.w("# note: it's [x], {y}");
            self.nl();
        }
        Some(start)
    }

    fn trailing_comment(&mut self) {
        if self.rng.chance(15) {
            self.w("  # trailing - x: y");
        }
    }

    fn anchor(&mut self, prefix: &str) {
        let a = format!("&{prefix}{}", self.rng.below(5));
        self.mark(&a);
        self.anchors.push(format!("*{}", &a[1..]));
    }

    fn properties(&mut self) {
        if self.rng.chance(8) {
            self.anchor("a");
            self.w(" ");
            self.props = true;
        }
        if self.rng.chance(8) {
            let t = self.rng.pick(&["!t", "!!str", "!local", "!<tag:x>"]);
            self.mark(t);
            self.w(" ");
            self.props = true;
        }
    }

    /// A one-line scalar (or alias).
    fn scalar(&mut self, key: bool, flow: bool) {
        let props = std::mem::take(&mut self.props);
        match self.rng.below(if key { 6 } else { 7 }) {
            0..=2 => {
                let mut p = self.rng.pick(PLAIN);
                if flow && p == "a,b" {
                    p = "ab";
                }
                self.tok(p, p.to_string(), key);
            }
            3 => {
                let body = self
                    .rng
                    .pick(&["it''s", "a: b # c", "", "[x]", "  sp  ", "é"]);
                self.tok(&format!("'{body}'"), body.replace("''", "'"), key);
            }
            4 | 5 => {
                let mut raw = String::from("\"");
                let mut text = String::new();
                for _ in 0..self.rng.below(4) {
                    let (r, t) = [
                        ("ab", "ab"),
                        ("\\\"", "\""),
                        ("\\\\", "\\"),
                        ("\\t", "\t"),
                        ("\\n", "\n"),
                        ("\\u00e9", "é"),
                        ("é", "é"),
                        (" # ", " # "),
                        (": ", ": "),
                        ("'", "'"),
                    ][self.rng.below(10)];
                    raw.push_str(r);
                    text.push_str(t);
                }
                raw.push('"');
                self.tok(&raw, text, key);
            }
            _ if props || self.anchors.is_empty() => self.tok("z", "z".into(), key),
            _ => {
                let a = self.anchors[self.rng.below(self.anchors.len())].clone();
                self.tok(&a, a.clone(), key);
            }
        }
    }

    /// A value after `key:` or `- ` in block context at column `n`. Ends
    /// with a line break.
    fn block_value(&mut self, n: usize, depth: usize, in_seq: bool) {
        let nested = depth < 4;
        match self.rng.below(if nested { 10 } else { 6 }) {
            0 | 1 => {
                self.w(" ");
                self.properties();
                self.scalar(false, false);
                self.trailing_comment();
                self.nl();
            }
            2 => {
                // A multi-line plain or double-quoted scalar.
                self.w(" ");
                let lines = 2 + self.rng.below(2);
                let quoted = self.rng.chance(30);
                let mut raw = String::from(if quoted { "\"" } else { "" });
                let mut text = String::new();
                for i in 0..lines {
                    let word = self.rng.pick(WORDS);
                    if i > 0 {
                        let blank = self.rng.chance(20);
                        if blank {
                            raw.push_str(self.nl);
                            text.push('\n');
                        } else {
                            text.push(' ');
                        }
                        raw.push_str(self.nl);
                        raw.push_str(&" ".repeat(n + 1 + self.rng.below(3)));
                    }
                    raw.push_str(word);
                    text.push_str(word);
                }
                if quoted {
                    raw.push('"');
                }
                self.tok(&raw, text, false);
                self.nl();
            }
            3 => {
                // A block scalar.
                self.w(" ");
                let literal = self.rng.chance(50);
                let chomp = self.rng.pick(&["", "-", "+"]);
                let start = self.out.len();
                let mut raw = format!("{}{chomp}", if literal { '|' } else { '>' });
                let mut text = String::new();
                let m = n + 1 + self.rng.below(3);
                for i in 0..1 + self.rng.below(3) {
                    raw.push_str(self.nl);
                    raw.push_str(&" ".repeat(m));
                    let a = self.rng.pick(WORDS);
                    let b = self.rng.pick(WORDS);
                    if i > 0 {
                        text.push(if literal { '\n' } else { ' ' });
                    }
                    raw.push_str(&format!("{a} {b}"));
                    text.push_str(&format!("{a} {b}"));
                }
                if chomp != "-" {
                    text.push('\n');
                }
                self.tok(&raw, text, false);
                self.after_block = true;
                debug_assert!(self.out.len() > start);
                self.nl();
            }
            4 => {
                self.w(" ");
                self.properties();
                self.flow(depth + 1, 0);
                self.trailing_comment();
                self.nl();
            }
            5 => {
                // Empty value.
                self.empty(false);
                self.trailing_comment();
                self.nl();
            }
            6 | 7 => {
                if self.rng.chance(15) {
                    self.w(" ");
                    self.anchor("n");
                }
                self.trailing_comment();
                self.nl();
                let step = 1 + self.rng.below(3);
                self.block_map(n + step, false, depth + 1);
            }
            _ => {
                self.trailing_comment();
                self.nl();
                let indentless = !in_seq && self.rng.chance(40);
                let step = if indentless { 0 } else { 1 + self.rng.below(3) };
                self.block_seq(n + step, false, depth + 1);
            }
        }
    }

    /// A block mapping with keys at column `n`. With `compact`, the first
    /// key follows `- ` on the current line.
    fn block_map(&mut self, n: usize, compact: bool, depth: usize) {
        for i in 0..1 + self.rng.below(3) {
            let first_inline = compact && i == 0;
            let lead = if first_inline { None } else { self.leading(n) };
            if !first_inline {
                self.indent(n);
            }
            let start = self.out.len();
            self.open_at(lead.unwrap_or(start), Some(n));
            if self.rng.chance(5) {
                self.anchor("k");
                self.w(" ");
            }
            self.scalar(true, false);
            self.mark(":");
            self.block_value(n, depth, false);
            self.tail(n);
            self.close();
        }
    }

    /// A block sequence with `-` at column `n`.
    fn block_seq(&mut self, n: usize, compact: bool, depth: usize) {
        for i in 0..1 + self.rng.below(3) {
            let first_inline = compact && i == 0;
            let lead = if first_inline { None } else { self.leading(n) };
            if !first_inline {
                self.indent(n);
            }
            let start = self.out.len();
            self.open_at(lead.unwrap_or(start), Some(n));
            self.mark("-");
            match self.rng.below(if depth < 4 { 4 } else { 1 }) {
                0 => self.block_value(n, depth, true),
                1 => {
                    self.w(" ");
                    self.block_map(n + 2, true, depth + 1);
                }
                2 => {
                    self.w(" ");
                    self.block_seq(n + 2, true, depth + 1);
                }
                _ => {
                    self.nl();
                    let col = n + 1 + self.rng.below(3);
                    self.block_map(col, false, depth + 1);
                }
            }
            self.tail(n);
            self.close();
        }
    }

    /// A flow collection on one line.
    fn flow(&mut self, depth: usize, _n: usize) {
        let seq = self.rng.chance(50);
        self.mark(if seq { "[" } else { "{" });
        if self.rng.chance(30) {
            self.w(" ");
        }
        let count = self.rng.below(4);
        for i in 0..count {
            if i > 0 {
                let sep = if self.rng.chance(70) { ", " } else { "," };
                self.w(sep);
            }
            let start = self.out.len();
            self.open(start);
            if seq {
                match self.rng.below(if depth < 5 { 5 } else { 3 }) {
                    0 | 1 => {
                        self.properties();
                        self.scalar(false, true);
                    }
                    2 => {
                        // A single-pair mapping: a member inside the item.
                        self.open(start);
                        self.scalar(true, true);
                        self.mark(":");
                        self.w(" ");
                        self.scalar(false, true);
                        self.close();
                    }
                    _ => self.flow(depth + 1, 0),
                }
            } else {
                self.scalar(true, true);
                match self.rng.below(if depth < 5 { 4 } else { 3 }) {
                    0 => self.empty(false),
                    1 => {
                        self.mark(":");
                        self.empty(false);
                    }
                    2 => {
                        self.mark(":");
                        self.w(" ");
                        self.properties();
                        self.scalar(false, true);
                    }
                    _ => {
                        self.mark(":");
                        self.w(" ");
                        self.flow(depth + 1, 0);
                    }
                }
            }
            self.close();
        }
        if count > 0 && self.rng.chance(15) {
            self.w(",");
        }
        if self.rng.chance(30) {
            self.w(" ");
        }
        self.mark(if seq { "]" } else { "}" });
    }

    fn stream(&mut self) {
        if self.rng.chance(5) {
            self.w("\u{feff}");
        }
        for d in 0..1 + self.rng.below(3) {
            self.anchors.clear();
            if d > 0 || self.rng.chance(30) {
                if d > 0 && self.rng.chance(30) {
                    self.w("...");
                    self.nl();
                }
                self.w("---");
                self.nl();
            }
            match self.rng.below(10) {
                0..=4 => {
                    self.open(self.out.len());
                    self.block_map(0, false, 1);
                    self.close();
                }
                5..=7 => {
                    self.open(self.out.len());
                    self.block_seq(0, false, 1);
                    self.close();
                }
                8 => {
                    let start = self.out.len();
                    self.open(start);
                    self.flow(1, 0);
                    self.close();
                    self.nl();
                }
                _ => {
                    // A root scalar is the scalar token only.
                    self.properties();
                    let start = self.out.len();
                    self.open(start);
                    self.scalar(false, false);
                    self.close();
                    self.nl();
                }
            }
        }
    }
}

/// The expected result from the model.
fn expected(g: &Gen, pattern: &str, keys: bool, values: bool, scope: Scope) -> Selection {
    let depth = |mut m: usize| {
        let mut d = 0;
        while let Some(p) = g.members[m].parent {
            m = p;
            d += 1;
        }
        d
    };
    let mut hits = Vec::new();
    let mut selected = Vec::new();
    for t in &g.toks {
        if t.text != pattern || !(if t.key { keys } else { values }) {
            continue;
        }
        hits.push(t.span.clone());
        let own = t.member;
        let d = depth(own);
        let up = match scope {
            _ if d == 0 => 0,
            Scope::Own => 0,
            Scope::Parent(n) => (n as usize).min(d - 1),
            Scope::Top => d - 1,
        };
        let mut m = own;
        for _ in 0..up {
            m = g.members[m].parent.unwrap();
        }
        selected.push(g.members[m].start..g.members[m].end);
    }
    selected.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut members: Vec<std::ops::Range<usize>> = Vec::new();
    for r in selected {
        if members.last().is_some_and(|l| r.end <= l.end) {
            continue;
        }
        members.push(r);
    }
    Selection {
        members,
        hits,
        error: None,
    }
}

/// A seed for one round (splitmix64).
fn mix(base: u64, round: u64) -> u64 {
    let mut z = (base << 32 ^ round).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn rounds(default: u64) -> u64 {
    std::env::var("SECT_YAML_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn seed() -> u64 {
    std::env::var("SECT_YAML_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5eed_1234)
}

#[test]
fn generated_documents_match_the_model() {
    let base = seed();
    for round in 0..rounds(400) {
        let mut g = Gen::new(mix(base, round));
        g.stream();
        let doc = g.out.clone();
        if let Some(d) = compare(&doc) {
            panic!("round {round}: {d}\n{doc}");
        }
        for _ in 0..6 {
            let pattern = if g.toks.is_empty() || g.rng.chance(10) {
                "absent".to_string()
            } else {
                g.toks[g.rng.below(g.toks.len())].text.clone()
            };
            let scope = match g.rng.below(5) {
                0 | 1 => Scope::Own,
                2 => Scope::Parent(1),
                3 => Scope::Parent(1 + g.rng.below(4) as u32),
                _ => Scope::Top,
            };
            let (keys, values) = [(true, true), (true, false), (false, true)][g.rng.below(3)];
            let is_match = |b: &[u8]| b == pattern.as_bytes();
            let q = Query {
                is_match: &is_match,
                keys,
                values,
                scope,
            };
            let got = select(doc.as_bytes(), &q);
            got.check(doc.len()).unwrap();
            let want = expected(&g, &pattern, keys, values, scope);
            if got != want {
                let show = |s: &Selection| {
                    s.members
                        .iter()
                        .map(|r| &doc[r.clone()])
                        .collect::<Vec<_>>()
                };
                panic!(
                    "round {round}, pattern {pattern:?}, keys {keys}, values {values}, {scope:?}\n\
                     document:\n{doc}\ngot  {got:?}\nwant {want:?}\ngot  {:#?}\nwant {:#?}",
                    show(&got),
                    show(&want)
                );
            }
        }
    }
}

/// Damaged documents: no panic, the result invariants hold, and where both
/// parsers accept the input, they give the same scalars.
#[test]
fn damaged_documents() {
    const BYTES: &[u8] = b":-? \n\r\t\"'[]{},#|>&*!%@`\\0\xff\xc3\xa9x";
    let base = seed();
    let mut both_ok = 0;
    let mut disagree = Vec::new();
    for round in 0..rounds(1500) {
        let mut g = Gen::new(mix(base ^ 0xdead_beef, round));
        g.stream();
        let mut doc = g.out.clone().into_bytes();
        for _ in 0..1 + g.rng.below(3) {
            let at = g.rng.below(doc.len() + 1);
            match g.rng.below(4) {
                0 => doc.truncate(at),
                1 if at < doc.len() => doc[at] = BYTES[g.rng.below(BYTES.len())],
                2 => doc.insert(at.min(doc.len()), BYTES[g.rng.below(BYTES.len())]),
                _ if at < doc.len() => {
                    doc.remove(at);
                }
                _ => {}
            }
        }
        for scope in [Scope::Own, Scope::Parent(2), Scope::Top] {
            let is_match = |b: &[u8]| b.len().is_multiple_of(3);
            let q = Query {
                is_match: &is_match,
                keys: true,
                values: true,
                scope,
            };
            let s = select(&doc, &q);
            if let Err(e) = s.check(doc.len()) {
                panic!("round {round}: {e}\n{:?}", String::from_utf8_lossy(&doc));
            }
        }
        if let Ok(text) = std::str::from_utf8(&doc) {
            match (engine(text), reference(text)) {
                (Ok(a), Ok(b)) => {
                    both_ok += 1;
                    if !same(text, &a, &b) {
                        disagree.push(format!("round {round}: {:?}", text));
                    }
                }
                // saphyr-parser rejects a flow pair with an empty explicit
                // key (`[? ]`), which is valid YAML.
                (Ok(_), Err(_)) if text.contains('?') => {}
                // The engine keeps anchors for one document (YAML 1.2,
                // 3.2.2.2); the saphyr-parser iterator keeps them for the
                // stream.
                (Err(e), Ok(_)) if text.as_bytes().get(e) == Some(&b'*') => {}
                (Ok(_), Err(_)) | (Err(_), Ok(_)) => {
                    if let Ok(dir) = std::env::var("SECT_YAML_DUMP") {
                        std::fs::write(format!("{dir}/{round}.yaml"), text).unwrap();
                    }
                    disagree.push(format!("round {round} (validity): {text:?}"));
                }
                _ => {}
            }
        }
    }
    eprintln!("{both_ok} damaged documents valid for both parsers");
    for d in &disagree {
        eprintln!("{d}");
    }
    assert!(disagree.is_empty(), "{} disagreements", disagree.len());
}
