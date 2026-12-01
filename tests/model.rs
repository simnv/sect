//! Differential test: the streaming engine against a direct, slow model of
//! the spec definitions (spec 4.1 to 4.6), on random inputs and options.
//! Reads of random small sizes put chunk ends at all places.
//!
//! Change the number of rounds with `SECT_MODEL_ROUNDS` and the seed with
//! `SECT_MODEL_SEED`.

use std::io::{self, Read};

use sect_cli::lines::{content, indent};
use sect_cli::matcher::{MatchOptions, Matcher};
use sect_cli::sink::{Count, Sink, SinkOptions};
use sect_cli::text::{self, Select, TextOptions};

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

/// A reader that returns at most `max` bytes per read.
struct Trickle<'a> {
    data: &'a [u8],
    rng: Rng,
    max: usize,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (1 + self.rng.below(self.max))
            .min(buf.len())
            .min(self.data.len());
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

#[derive(Debug, Clone)]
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
}

fn matcher(p: &[String]) -> Option<Matcher> {
    (!p.is_empty()).then(|| Matcher::new(p, MatchOptions::default()).unwrap())
}

fn engine(input: &[u8], o: &Opts, rng: &mut Rng) -> (Vec<u8>, bool) {
    let section = matcher(&o.section);
    let begin = matcher(o.begin.as_slice());
    let until = matcher(o.until.as_slice());
    let count = o.count.then_some(if section.is_some() && !o.invert {
        Count::Sections
    } else {
        Count::Lines
    });
    let mut out = Vec::new();
    let mut sink = Sink::new(
        &mut out,
        SinkOptions {
            include: matcher(&o.include),
            exclude: matcher(&o.exclude),
            line_numbers: o.numbers,
            count,
            ..SinkOptions::default()
        },
    );
    let opts = TextOptions {
        section: section.as_ref(),
        select: o.select,
        invert: o.invert,
        begin: begin.as_ref(),
        until: until.as_ref(),
        tab_width: o.tab,
    };
    let max = [1, 3, 7, 40, 4096][rng.below(5)];
    let reader = Trickle {
        data: input,
        rng: Rng(rng.next() | 1),
        max,
    };
    sink.start_file("-");
    text::process(&opts, reader, &mut sink).unwrap();
    let selected = sink.end_file().unwrap();
    sink.flush().unwrap();
    drop(sink);
    (out, selected)
}

/// The spec, written as directly as possible.
fn model(input: &[u8], o: &Opts) -> (Vec<u8>, bool) {
    let mut all: Vec<&[u8]> = input.split_inclusive(|&b| b == b'\n').collect();
    if input.is_empty() {
        all.clear();
    }
    let m = |p: &Option<String>| {
        p.as_ref()
            .map(|p| matcher(std::slice::from_ref(p)).unwrap())
    };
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
    let section = matcher(&o.section);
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
            Select::Parent => parent(i).unwrap_or(i),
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
    let (inc, exc) = (matcher(&o.include), matcher(&o.exclude));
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
                    rng.pick(&["a", "b", "ab", "x", "a b", "\u{e9}", "\r"])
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

const PATTERNS: &[&str] = &[
    "a", "^a", "b$", "^ *a", "x", r"^\s+b", "ab|x", r"\bb", "^$", "", r"(?-m)^a", r"a\z", r"b\r",
    r"^\S", "[^a]$", "(?i)A", r"\xff", "é",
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
        select: [Select::Own, Select::Own, Select::Parent, Select::Top][rng.below(4)],
        invert: rng.chance(25),
        count: rng.chance(15),
        numbers: rng.chance(30),
        begin: rng.chance(15).then(|| p(rng)),
        until: rng.chance(15).then(|| p(rng)),
        include: if rng.chance(15) { vec![p(rng)] } else { vec![] },
        exclude: if rng.chance(15) { vec![p(rng)] } else { vec![] },
        tab: 1 + rng.below(8),
    }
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
        let want = model(&input, &opts);
        let got = engine(&input, &opts, &mut rng);
        assert!(
            got == want,
            "round {round}\nopts: {opts:?}\ninput: {:?}\nwant: {:?} {}\ngot:  {:?} {}",
            String::from_utf8_lossy(&input),
            String::from_utf8_lossy(&want.0),
            want.1,
            String::from_utf8_lossy(&got.0),
            got.1,
        );
    }
}
