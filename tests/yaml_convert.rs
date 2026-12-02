//! `-o` with YAML input, through the binary: the reproducers of the YAML
//! integration reviews (`09y-review-astra.md`, `09y-review-fable.md`), the
//! YAML test suite and damaged inputs. Conversion reads YAML through the
//! engine: an input that the engine accepts converts or gives a located
//! error, and never aborts.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn sect(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(&data);
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    out
}

/// Runs `sect -f yaml ARGS` and checks stdout and the exit code.
fn check(args: &[&str], input: &str, stdout: &str, code: i32) -> String {
    let mut all = vec!["-f", "yaml"];
    all.extend_from_slice(args);
    let out = sect(&all, input.as_bytes());
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(
        (
            String::from_utf8_lossy(&out.stdout).as_ref(),
            out.status.code()
        ),
        (stdout, Some(code)),
        "{args:?} {input:?}\n{err}"
    );
    err
}

#[test]
fn review_astra_reproducers() {
    // Valid fixtures that aborted the second parser (L24T/01, WZ62).
    check(
        &["--strict", "-o", "json", ".*"],
        "foo: |\n  x\n   \n",
        "{\"foo\":\"x\\n \\n\"}\n",
        0,
    );
    check(
        &["--strict", "-o", "json", ".*"],
        "{\n  foo : !!str,\n  !!str : bar,\n}\n",
        "{\"foo\":\"\",\"\":\"bar\"}\n",
        0,
    );
    // 4MUZ/00, which the second parser rejected.
    check(
        &["-o", "json", ".*"],
        "{\"foo\"\n: \"bar\"}\n",
        "{\"foo\":\"bar\"}\n",
        0,
    );
    // A NEL is preserved as content and escaped in JSON output.
    check(
        &["-o", "json", "^v$"],
        "v: \"a\u{85}b\"\n",
        "{\"v\":\"a\\u0085b\"}\n",
        0,
    );
    // Anchors are bound at their node.
    check(
        &["-o", "json", "^b$"],
        "a: &x [ &x inner ]\nb: *x\n",
        "{\"b\":\"inner\"}\n",
        0,
    );
    // A selection inside a complex key: a clear error, not exit 1.
    let err = check(&["-o", "json", "^a$"], "? [a, b]\n: val\n", "", 2);
    assert!(err.contains("1:3: cannot convert YAML input"), "{err}");
    assert!(err.contains("key that is a collection"), "{err}");
    // A document with a syntax error gives no converted document.
    check(&["-o", "json", "ok"], "ok: yes\nbad: [@", "", 2);
}

#[test]
fn review_fable_reproducers() {
    // B1: a block scalar at the end of input with no final LF.
    for header in ["|", ">", "|-", "|+", ">-", ">+"] {
        let input = format!("k: {header}\n ab");
        check(&["-o", "json", "ab"], &input, "{\"k\":\"ab\"}\n", 0);
    }
    check(&["-o", "json", "ab"], "- |\n  ab", "[\"ab\"]\n", 0);
    // B2: WZ62 with -v.
    check(
        &["-o", "json", "-v", "zzz"],
        "{\n  foo : !!str,\n  !!str : bar,\n}\n",
        "{\"foo\":\"\",\"\":\"bar\"}\n",
        0,
    );
    // M4: root scalars with a tag or an anchor are documents.
    check(
        &["-o", "json", "-e", ""],
        "--- !!str\nd e\n--- &n foo\n---\nplain\n",
        "\"d e\"\n\"foo\"\n\"plain\"\n",
        0,
    );
    // M5: `:` in an anchor name (Y2GN).
    check(
        &["-o", "json", "key"],
        "key: &an:chor value\n",
        "{\"key\":\"value\"}\n",
        0,
    );
    // M6: no converted document for a syntax error.
    check(&["-o", "json", "a"], "a: 1\nb: [\n", "", 2);
    // m3: -0 keeps its sign; a core tag that does not fit is a located
    // error; a tag outside the core schema gives a string.
    check(&["-o", "json", "-v", "zz"], "o: -0\n", "{\"o\":-0}\n", 0);
    let err = check(
        &["-o", "json", "-v", "zz"],
        "o: -0\nD: !!int abc\nC: !!bool yes\n",
        "",
        2,
    );
    assert!(err.contains(":2:4: cannot convert YAML input"), "{err}");
    check(
        &["-o", "json", "-v", "zz"],
        "t: !local 12\nu: !!timestamp 2001-12-14\n",
        "{\"t\":\"12\",\"u\":\"2001-12-14\"}\n",
        0,
    );
    // Merge keys stay keys; aliases are copied.
    check(
        &["-o", "json", "^b$"],
        "a: &a {x: 1}\nb:\n  <<: *a\n  y: 2\n",
        "{\"b\":{\"<<\":{\"x\":1},\"y\":2}}\n",
        0,
    );
}

#[test]
fn final_review_reproducers() {
    // B1: a copied anchor keeps its nested collections.
    check(
        &["-o", "json", "^b$"],
        "a: &a {inside: [1, 2], after: 3}\nb: *a\n",
        "{\"b\":{\"inside\":[1,2],\"after\":3}}\n",
        0,
    );
    check(
        &["-o", "json", "^b$"],
        "a: &a [[1, 2], 3]\nb: *a\n",
        "{\"b\":[[1,2],3]}\n",
        0,
    );
    // M2: the error of one document; the later documents are printed.
    let err = check(
        &["-o", "json", "."],
        "a: yes\n---\nb: !!int nope\n---\nc: yes\n",
        "{\"a\":\"yes\"}\n{\"c\":\"yes\"}\n",
        2,
    );
    assert!(err.contains(":3:4: "), "{err}");
    // M3: a core tag on a key in the output must fit.
    let err = check(&["-o", "json", "kept"], "!!int abc: kept\n", "", 2);
    assert!(err.contains(":1:1: "), "{err}");
    // M4: a tag outside the core schema on a collection is dropped.
    check(&["-o", "json", "v"], "v: !local []\n", "{\"v\":[]}\n", 0);
    // M13: an alias key in an omitted pair is not resolved.
    let input = format!(
        "base: &a {}x{}\n? *a\n: unused\nwanted: yes\n",
        "[".repeat(130),
        "]".repeat(130)
    );
    check(
        &["-o", "json", "^wanted$"],
        &input,
        "{\"wanted\":\"yes\"}\n",
        0,
    );
    // m2: the depth error has a position.
    let input = format!("k: {}x{}\n", "[".repeat(130), "]".repeat(130));
    let err = check(&["-o", "json", "x"], &input, "", 2);
    assert!(
        err.contains("(standard input):1:") && err.contains("deeply"),
        "{err}"
    );
}

#[test]
fn confirm_review_reproducers() {
    // N1: an anchored scalar after a conversion error.
    let err = check(
        &["-o", "json", "."],
        "a: !!int x\nb: &p 1\n---\nc: &q 2\nd: *q\n",
        "{\"c\":2,\"d\":2}\n",
        2,
    );
    assert!(err.contains(":1:4: ") && !err.contains(":5:"), "{err}");
    // N2: `---` after an open flow collection: the error at the marker,
    // and the next document converts.
    for input in [
        "- [a\n---\nz: 26\n",
        "? [a\n---\nz: 26\n",
        "? {a: 1\n---\nz: 26\n",
        "[a\n---\nz: 26\n",
    ] {
        let err = check(&["-o", "json", "-v", "zzzz"], input, "{\"z\":26}\n", 2);
        assert!(err.contains(":2:1: "), "{input:?}: {err}");
    }
}

#[test]
fn nested_aliases_fail_fast_with_a_located_error() {
    let mut laughs = String::from("a: &a [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..12u8 {
        let (name, prev) = (char::from(b'a' + i), char::from(b'a' + i - 1));
        let items = vec![format!("*{prev}"); 10].join(", ");
        laughs.push_str(&format!("{name}: &{name} [{items}]\n"));
    }
    laughs.push_str("hit: *l\n");
    let start = std::time::Instant::now();
    let err = check(&["-o", "json", "-k", "hit"], &laughs, "", 2);
    // The location is the alias whose copy goes over the limit.
    let located = err
        .split(": ")
        .nth(1)
        .is_some_and(|at| at.rsplit(':').take(2).all(|n| n.parse::<u32>().is_ok()));
    assert!(located && err.contains("too large"), "{err}");
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

fn suite() -> Vec<(String, bool, Vec<u8>)> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/yaml-test-suite.txt"
    );
    // No input has a CR: undo a CRLF conversion of the checkout.
    let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let mut rest = text.as_str();
    let mut cases = Vec::new();
    while let Some((line, after)) = rest.split_once('\n') {
        rest = after;
        let Some(head) = line.strip_prefix("=== ") else {
            continue;
        };
        let words: Vec<&str> = head.split(' ').collect();
        let len: usize = words[2].parse().unwrap();
        let input = rest.as_bytes()[..len].to_vec();
        cases.push((words[0].to_string(), words[1] == "error", input));
        rest = &rest[len + 1..];
    }
    cases
}

/// The whole YAML test suite through `--strict -o json '.*'` and `-v`:
/// invalid inputs give exit 2 (complete documents before the error can be
/// printed); valid inputs convert, give no output (an empty document), or
/// give the collection key error.
#[test]
fn yaml_test_suite_through_conversion() {
    let mut failures = Vec::new();
    for (id, invalid, input) in suite() {
        for args in [
            ["--strict", "-o", "json", ".*"].as_slice(),
            &["--strict", "-o", "json", "-v", "zzzz"],
        ] {
            let mut all = vec!["-f", "yaml"];
            all.extend_from_slice(args);
            let out = sect(&all, &input);
            let code = out.status.code();
            let err = String::from_utf8_lossy(&out.stderr);
            let ok = if invalid {
                code == Some(2)
            } else {
                matches!(code, Some(0 | 1))
                    || (code == Some(2) && err.contains("key that is a collection"))
            };
            if !ok {
                failures.push(format!("{id} {args:?}: {code:?} {err}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Damaged suite inputs through `-o json`: no crash (exit code 0, 1 or 2).
#[test]
fn damaged_inputs_through_conversion() {
    let cases = suite();
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    const BYTES: &[u8] = b":-?[]{},#&*!|>'\"%@ \n\t\xc2\x85\xffx";
    let rounds = std::env::var("SECT_YAML_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    for round in 0..rounds {
        let (_, _, base) = &cases[next() as usize % cases.len()];
        let mut input = base.clone();
        for _ in 0..1 + next() % 3 {
            let at = next() as usize % (input.len() + 1);
            let byte = BYTES[next() as usize % BYTES.len()];
            match next() % 4 {
                0 => input.truncate(at),
                1 if at < input.len() => input[at] = byte,
                2 => input.insert(at, byte),
                _ if at < input.len() => {
                    input.remove(at);
                }
                _ => {}
            }
        }
        let args: &[&str] = if round % 2 == 0 {
            &["-f", "yaml", "-o", "json", "."]
        } else {
            &["-f", "yaml", "-o", "json", "-v", "x"]
        };
        let out = sect(args, &input);
        assert!(
            matches!(out.status.code(), Some(0..=2)),
            "{round}: {:?} {:?}",
            out.status,
            String::from_utf8_lossy(&input)
        );
    }
}

/// Astra M3: many errors in one stream. After a syntax error the rest of
/// the stream is not checked again from its start, and the line of each
/// error is counted on from the error before it. The time for 4 times the
/// documents is about 4 times the time (quadratic work gives 16).
#[test]
fn many_errors_in_one_stream_are_linear() {
    let syntax = |n: usize| "---\nok: 1\nbad: [@\n".repeat(n);
    let conversion = |n: usize| "--- !!int x\n".repeat(n);
    let time = |args: &[&str], input: &str| {
        (0..3)
            .map(|_| {
                let start = std::time::Instant::now();
                sect(args, input.as_bytes());
                start.elapsed()
            })
            .min()
            .unwrap()
            .as_secs_f64()
    };
    for (args, input, last) in [
        (
            &["-f", "yaml", "-o", "json", "nothere"],
            &syntax as &dyn Fn(usize) -> String,
            "3:7: invalid YAML",
        ),
        (
            &["-f", "yaml", "-o", "json", "x"],
            &conversion,
            "1:5: cannot convert",
        ),
    ] {
        let n = 8000;
        let out = sect(args, input(n).as_bytes());
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(err.lines().count(), n);
        let lines = input(1).matches('\n').count() * (n - 1);
        let expected = format!(
            "(standard input):{}:{}",
            lines + last[..1].parse::<usize>().unwrap(),
            &last[2..]
        );
        assert!(
            err.lines().last().unwrap().contains(&expected),
            "{expected}: {}",
            err.lines().last().unwrap()
        );
        let ratio = time(args, &input(4 * n)) / time(args, &input(n));
        assert!(
            ratio < 8.0,
            "{args:?}: time ratio {ratio:.1} for 4 times the input"
        );
    }
}
