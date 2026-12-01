//! Differential test of the YAML engine against `saphyr-parser`.
//!
//! For each document, both parsers give the list of scalars in source order:
//! the role (key or not), the decoded text and the start offset. The engine
//! gives them through a query that matches all tokens and records the text
//! given to the matcher; the hits are the token spans. The two lists must be
//! equal, and both parsers must agree on whether the document is valid.
//!
//! The YAML test suite is used when `YAML_TEST_SUITE` names a checkout of
//! its `data` branch (`git clone -b data-2022-01-17
//! https://github.com/yaml/yaml-test-suite`).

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
        for (text, hit) in texts.into_iter().zip(s.hits) {
            all.push(Scalar {
                key,
                text,
                start: hit.start,
            });
        }
    }
    all.sort_by_key(|s| s.start);
    Ok(all)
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
                let empty = style == ScalarStyle::Plain && v.is_empty();
                node(&mut out, (!empty).then(|| v.into_owned()));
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
        (Ok(a), Ok(b)) if a == b => None,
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

#[test]
fn yaml_test_suite() {
    let Ok(dir) = std::env::var("YAML_TEST_SUITE") else {
        eprintln!("YAML_TEST_SUITE is not set: skipped");
        return;
    };
    let mut cases = Vec::new();
    let mut dirs = vec![std::path::PathBuf::from(dir)];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            // `name/` and `tags/` hold links to the same cases.
            if p.is_dir() && !p.ends_with("name") && !p.ends_with("tags") {
                dirs.push(p);
            } else if p.file_name().is_some_and(|n| n == "in.yaml") {
                cases.push(p);
            }
        }
    }
    cases.sort();
    let mut failed = Vec::new();
    for p in &cases {
        let Ok(input) = std::fs::read_to_string(p) else {
            continue;
        };
        let invalid = p.with_file_name("error").exists();
        if invalid != engine(&input).is_err() {
            eprintln!(
                "suite says invalid={invalid}: {}",
                p.parent().unwrap().display()
            );
        }
        if let Some(d) = compare(&input) {
            failed.push(format!("{}: {d}", p.parent().unwrap().display()));
        }
    }
    eprintln!("{} cases, {} differ", cases.len(), failed.len());
    for f in &failed {
        eprintln!("{f}");
    }
    assert!(failed.is_empty());
}
