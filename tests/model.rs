//! Differential test: the streaming engine against a direct, slow model of
//! the spec definitions (spec 4.1 to 4.6), on random inputs and options.
//!
//! The model is independent of the production code: it matches each line
//! content with the plain `regex` crate (`regex::bytes`, default flags), and
//! it has its own line split and indentation. Reads of random small sizes put
//! chunk ends at all places. A second test runs a fixed matrix of inputs,
//! patterns, modes and read sizes.
//!
//! Change the number of rounds with `SECT_MODEL_ROUNDS` and the seed with
//! `SECT_MODEL_SEED`.

use std::io::{self, Read};

use sect_cli::matcher::{MatchOptions, Matcher};
use sect_cli::sink::{Count, Sink, SinkOptions};
use sect_cli::text::{Select, Text, TextOptions};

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

/// How the engine reads its input.
#[derive(Debug, Clone, Copy)]
enum Reads {
    /// Random sizes from 1 to the value.
    Random(usize),
    /// This size each time.
    Fixed(usize),
}

/// A reader that returns the input in pieces.
struct Pieces<'a> {
    data: &'a [u8],
    rng: Rng,
    reads: Reads,
}

impl Read for Pieces<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let want = match self.reads {
            Reads::Random(max) => 1 + self.rng.below(max),
            Reads::Fixed(n) => n,
        };
        let n = want.min(buf.len()).min(self.data.len());
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

#[derive(Debug, Clone, Default)]
struct Opts {
    section: Vec<String>,
    select: Select,
    invert: bool,
    count: bool,
    numbers: bool,
    begin: Option<String>,
    until: Option<String>,
    include: Vec<String>,
    exclude: Vec<String>,
    tab: usize,
    ignore_case: bool,
    fixed: bool,
}

impl Opts {
    fn matcher(&self, p: &[String]) -> Option<Matcher> {
        let opts = MatchOptions {
            ignore_case: self.ignore_case,
            fixed: self.fixed,
        };
        (!p.is_empty()).then(|| Matcher::new(p, opts).unwrap())
    }

    /// The reference matcher: `regex::bytes` on each line content.
    fn reference(&self, p: &[String]) -> Option<Reference> {
        (!p.is_empty()).then(|| {
            Reference(
                p.iter()
                    .map(|p| {
                        let p = if self.fixed {
                            regex::escape(p)
                        } else {
                            p.clone()
                        };
                        regex::bytes::RegexBuilder::new(&p)
                            .case_insensitive(self.ignore_case)
                            .build()
                            .unwrap()
                    })
                    .collect(),
            )
        })
    }
}

struct Reference(Vec<regex::bytes::Regex>);

impl Reference {
    fn is_match(&self, content: &[u8]) -> bool {
        self.0.iter().any(|r| r.is_match(content))
    }
}

/// The line without its LF or CRLF (spec 4.1).
fn content(line: &[u8]) -> &[u8] {
    match line.strip_suffix(b"\n") {
        Some(l) => l.strip_suffix(b"\r").unwrap_or(l),
        None => line,
    }
}

/// Indentation (spec 4.1), `None` for a blank line.
fn indent(content: &[u8], tab: usize) -> Option<usize> {
    let mut col = 0;
    for &b in content {
        match b {
            b' ' => col += 1,
            b'\t' => col += tab - col % tab,
            _ => return Some(col),
        }
    }
    None
}

fn engine(input: &[u8], o: &Opts, reads: Reads, rng: &mut Rng) -> (Vec<u8>, bool) {
    let section = o.matcher(&o.section);
    let begin = o.matcher(o.begin.as_slice());
    let until = o.matcher(o.until.as_slice());
    let count = o.count.then_some(if section.is_some() && !o.invert {
        Count::Sections
    } else {
        Count::Lines
    });
    let mut out = Vec::new();
    let mut sink = Sink::new(
        &mut out,
        SinkOptions {
            include: o.matcher(&o.include),
            exclude: o.matcher(&o.exclude),
            line_numbers: o.numbers,
            count,
            ..SinkOptions::default()
        },
    );
    let mut text = Text::new(TextOptions {
        section: section.as_ref(),
        select: o.select,
        invert: o.invert,
        begin: begin.as_ref(),
        until: until.as_ref(),
        tab_width: o.tab,
    });
    let reader = Pieces {
        data: input,
        rng: Rng(rng.next() | 1),
        reads,
    };
    sink.start_file(b"-");
    text.process(reader, &mut Vec::new(), &mut sink).unwrap();
    let selected = sink.end_file().unwrap();
    sink.flush().unwrap();
    drop(sink);
    (out, selected)
}

/// The spec, written as directly as possible.
fn model(input: &[u8], o: &Opts) -> (Vec<u8>, bool) {
    let all: Vec<&[u8]> = input.split_inclusive(|&b| b == b'\n').collect();
    let m = |p: &Option<String>| o.reference(p.as_slice());
    // Stage 1: range.
    let (begin, until) = (m(&o.begin), m(&o.until));
    let mut first = 0;
    if let Some(b) = &begin {
        first = all
            .iter()
            .position(|l| b.is_match(content(l)))
            .unwrap_or(all.len());
    }
    let mut last = all.len();
    if let Some(u) = &until {
        let from = if begin.is_some() { first + 1 } else { 0 };
        if let Some(i) = (from..all.len()).find(|&i| u.is_match(content(all[i]))) {
            last = i + 1;
        }
    }
    let last = last.max(first);
    let lines = &all[first..last];
    let n = lines.len();
    let ind: Vec<Option<usize>> = lines.iter().map(|l| indent(content(l), o.tab)).collect();

    // Stage 2: sections.
    let section = o.reference(&o.section);
    let matched: Vec<bool> = (0..n)
        .map(|i| {
            ind[i].is_some()
                && section
                    .as_ref()
                    .is_some_and(|s| s.is_match(content(lines[i])))
        })
        .collect();
    let sec_end = |h: usize| {
        let mut end = h;
        for j in h + 1..n {
            match ind[j] {
                None => {}
                Some(w) if w > ind[h].unwrap() => end = j,
                Some(_) => break,
            }
        }
        end
    };
    let parent = |i: usize| (0..i).rev().find(|&j| ind[j].is_some() && ind[j] < ind[i]);
    let mut heads = Vec::new();
    for i in (0..n).filter(|&i| matched[i]) {
        let h = match o.select {
            Select::Own => i,
            Select::Parent(level) => {
                // The ancestor `level` levels up; the top if there are fewer.
                let mut t = i;
                for _ in 0..level {
                    match parent(t) {
                        Some(p) => t = p,
                        None => break,
                    }
                }
                t
            }
            Select::Top => {
                let mut t = i;
                while let Some(p) = parent(t) {
                    t = p;
                }
                t
            }
        };
        heads.push(h);
    }
    let mut in_union = vec![false; n];
    for &h in &heads {
        for x in &mut in_union[h..=sec_end(h)] {
            *x = true;
        }
    }
    let sections = heads
        .iter()
        .filter(|&&h| !heads.iter().any(|&g| g != h && g < h && h <= sec_end(g)))
        .collect::<std::collections::BTreeSet<_>>()
        .len() as u64;
    let out_lines: Vec<usize> = if section.is_none() {
        (0..n).collect()
    } else {
        (0..n).filter(|&i| in_union[i] != o.invert).collect()
    };

    // Stage 3: line filters.
    let (inc, exc) = (o.reference(&o.include), o.reference(&o.exclude));
    let kept: Vec<usize> = out_lines
        .into_iter()
        .filter(|&i| inc.as_ref().is_none_or(|m| m.is_match(content(lines[i]))))
        .filter(|&i| !exc.as_ref().is_some_and(|m| m.is_match(content(lines[i]))))
        .collect();

    // Stage 4: count, or output.
    if o.count {
        let c = if section.is_some() && !o.invert {
            sections
        } else {
            kept.len() as u64
        };
        return (format!("{c}\n").into_bytes(), c > 0);
    }
    let mut out = Vec::new();
    for &i in &kept {
        if o.numbers {
            let mark = if section.is_none() || matched[i] {
                ':'
            } else {
                '-'
            };
            out.extend_from_slice(format!("{}{mark}", first + i + 1).as_bytes());
        }
        out.extend_from_slice(lines[i]);
    }
    (out, !kept.is_empty())
}

fn random_input(rng: &mut Rng) -> Vec<u8> {
    let mut s = Vec::new();
    let lines = rng.below(30);
    for _ in 0..lines {
        if rng.chance(15) {
            s.extend_from_slice(rng.pick(&["", " ", "\t", "  \t"]).as_bytes());
        } else {
            for _ in 0..rng.below(4) {
                s.extend_from_slice(rng.pick(&[" ", " ", "  ", "\t"]).as_bytes());
            }
            for _ in 0..1 + rng.below(3) {
                s.extend_from_slice(
                    rng.pick(&["a", "b", "ab", "x", "a b", "A", "\u{e9}", "\r", "\r\r", "_"])
                        .as_bytes(),
                );
            }
            if rng.chance(3) {
                s.push(0xff);
            }
        }
        s.extend_from_slice(if rng.chance(20) { b"\r\n" } else { b"\n" });
    }
    if rng.chance(30) && s.last() == Some(&b'\n') {
        s.pop();
        if s.last() == Some(&b'\r') && rng.chance(50) {
            s.pop();
        }
    }
    s
}

/// Patterns for the random rounds: anchors, inline flags, `\A`, `\z`,
/// word boundaries, classes that can match CR, and empty matches.
const PATTERNS: &[&str] = &[
    "a",
    "^a",
    "b$",
    "^ *a",
    "x",
    r"^\s+b",
    "ab|x",
    r"\bb",
    r"\bb\b",
    r"\Ba",
    "^$",
    "",
    "^",
    "$",
    "x*",
    r"(?-m)^a",
    r"(?m)^b",
    r"(?m)b$",
    r"a\z",
    r"\Ab",
    r"\Aa\z",
    r"b\r",
    r"\r$",
    r"\r\z",
    r"[\r]",
    r"\s$",
    r"b\s*$",
    r"^\S",
    "[^a]$",
    "[^x]*b$",
    "(?i)A",
    "(?i)é",
    r"(?-u:\xff)",
    "é",
    "(?R)b$",
    "(?R)^b",
    "(?R)^b$",
    "(?mR)b$",
    "(?mR)^b",
    "(?R).$",
    r"(?s)a.b",
    "(?x) a b",
    r"a\nb",
    "(?U)a+$",
    "_",
];

fn random_opts(rng: &mut Rng) -> Opts {
    let p = |rng: &mut Rng| rng.pick(PATTERNS).to_string();
    let section = match rng.below(10) {
        0 => vec![],
        1 => vec![p(rng), p(rng)],
        _ => vec![p(rng)],
    };
    Opts {
        section,
        select: match rng.below(6) {
            0 | 1 => Select::Own,
            2 => Select::Parent(1),
            3 => Select::Parent(1 + rng.below(4) as u8),
            4 => Select::Parent([5, 255][rng.below(2)]),
            _ => Select::Top,
        },
        invert: rng.chance(25),
        count: rng.chance(15),
        numbers: rng.chance(30),
        begin: rng.chance(15).then(|| p(rng)),
        until: rng.chance(15).then(|| p(rng)),
        include: if rng.chance(15) { vec![p(rng)] } else { vec![] },
        exclude: if rng.chance(15) { vec![p(rng)] } else { vec![] },
        tab: if rng.chance(10) {
            [100, 254, 255][rng.below(3)]
        } else {
            1 + rng.below(8)
        },
        ignore_case: rng.chance(10),
        fixed: rng.chance(10),
    }
}

fn check(input: &[u8], opts: &Opts, reads: Reads, rng: &mut Rng, what: &str) {
    let want = model(input, opts);
    let got = engine(input, opts, reads, rng);
    assert!(
        got == want,
        "{what}\nopts: {opts:?}\nreads: {reads:?}\ninput: {:?}\nwant: {:?} {}\ngot:  {:?} {}",
        String::from_utf8_lossy(input),
        String::from_utf8_lossy(&want.0),
        want.1,
        String::from_utf8_lossy(&got.0),
        got.1,
    );
}

#[test]
fn engine_matches_the_model() {
    let env = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let rounds = env("SECT_MODEL_ROUNDS", 5_000);
    let mut rng = Rng(env("SECT_MODEL_SEED", 0x9e37_79b9_7f4a_7c15) | 1);
    for round in 0..rounds {
        let input = random_input(&mut rng);
        let opts = random_opts(&mut rng);
        let reads = Reads::Random([1, 3, 7, 40, 4096][rng.below(5)]);
        check(&input, &opts, reads, &mut rng, &format!("round {round}"));
    }
}

/// A fixed matrix (after Neon's test): each input, pattern, mode and read
/// size.
#[test]
fn engine_matches_the_model_for_all_read_sizes() {
    let inputs: &[&[u8]] = &[
        b"",
        b"\n\n",
        b"a\n b\n\n c\n\nd\n e",
        b"a\r\n b\r\n\r\n c\r\n\r\nd\r\n e",
        b"  first\n    child1\n second\n   child2\nroot\n  child3\n",
        b"root\n    deep1\n  mid\n    deep2\n\n  mid2\n    deep3\n\n",
        b"foo\n\xffbar\n baz\rqux\nfoo2\n",
        b"\n\nrouter bgp 1\n af ipv4\n  n1\n\n  n2\n\n af ipv6\n  n3\n\nrouter ospf 1\n id 1\n",
        b"\t a\n\t\tb\n        c\n\t d\ne\r",
    ];
    let patterns = [
        "^a$",
        "child",
        "mid",
        "foo",
        "n1|af ipv6",
        "nomatch",
        "e$",
        "(?R)c$",
        r"\Ae",
    ];
    let mut rng = Rng(7);
    for &input in inputs {
        for pattern in patterns {
            for select in [
                Select::Own,
                Select::Parent(1),
                Select::Parent(2),
                Select::Top,
            ] {
                for invert in [false, true] {
                    for numbers in [false, true] {
                        for count in [false, true] {
                            let opts = Opts {
                                section: vec![pattern.to_string()],
                                select,
                                invert,
                                numbers,
                                count,
                                tab: 8,
                                ..Opts::default()
                            };
                            for size in [1, 2, 3, 5, 8, 64, 4096] {
                                check(input, &opts, Reads::Fixed(size), &mut rng, "matrix");
                            }
                        }
                    }
                }
            }
        }
    }
}
