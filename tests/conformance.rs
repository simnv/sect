//! Conformance cases: `tests/cases/*.case`.
//!
//! File format (no blank lines between cases; every line after a marker is content):
//!
//! ```text
//! === case name
//! --- args        one argument per line
//! --- input       bytes sent to stdin
//! --- expected    exact stdout
//! --- status      exit code (default 0)
//! ```
//!
//! Run one case: `SECT_CASE=substring cargo test --test conformance`.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Default)]
struct Case {
    name: String,
    args: Vec<String>,
    input: String,
    expected: String,
    status: i32,
}

fn parse(path: &Path) -> Vec<Case> {
    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
    let text = fs::read_to_string(path).unwrap();
    let mut cases = Vec::new();
    let mut cur: Option<Case> = None;
    let mut part = "";
    for line in text.split_inclusive('\n') {
        let t = line.trim_end_matches(['\n', '\r']);
        if let Some(name) = t.strip_prefix("=== ") {
            cases.extend(cur.take());
            cur = Some(Case {
                name: format!("{stem}::{name}"),
                ..Case::default()
            });
            part = "";
            continue;
        }
        if let Some(p) = t.strip_prefix("--- ")
            && let Some(known) = ["args", "input", "expected", "status"]
                .into_iter()
                .find(|k| *k == p)
        {
            part = known;
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        match part {
            "args" if !t.is_empty() => c.args.push(t.to_string()),
            "input" => c.input.push_str(line),
            "expected" => c.expected.push_str(line),
            "status" if !t.is_empty() => c.status = t.parse().unwrap(),
            _ => {}
        }
    }
    cases.extend(cur);
    cases
}

fn run(case: &Case) -> Result<(), String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(&case.args)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = case.input.clone();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let status = out.status.code().unwrap_or(-1);
    if stdout == case.expected && status == case.status {
        return Ok(());
    }
    Err(format!(
        "CASE {}\n  args: {:?}\n  status: got {status}, want {}\n  --- want\n{}  --- got\n{}  --- stderr\n{}",
        case.name,
        case.args,
        case.status,
        case.expected,
        stdout,
        String::from_utf8_lossy(&out.stderr)
    ))
}

#[test]
fn conformance_cases() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let filter = std::env::var("SECT_CASE").ok();
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "case"))
        .collect();
    files.sort();
    let mut total = 0;
    let mut failures = Vec::new();
    for file in files {
        for case in parse(&file) {
            if filter.as_ref().is_some_and(|f| !case.name.contains(f)) {
                continue;
            }
            total += 1;
            if let Err(e) = run(&case) {
                failures.push(e);
            }
        }
    }
    assert!(total > 0, "no conformance cases found");
    assert!(
        failures.is_empty(),
        "{} of {total} cases failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
