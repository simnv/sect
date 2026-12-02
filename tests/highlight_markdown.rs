//! Markdown highlighting (spec 7.2): context, fences, detection and speed.

use std::{
    fs,
    hint::black_box,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

use sect_cli::highlight::{self, Class, Span, Syntax, Theme};

fn golden(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/highlight/markdown")
        .join(name);
    fs::read(path).unwrap()
}

fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.split_inclusive(|&b| b == b'\n').collect()
}

fn spans(syntax: Syntax, lines: &[&[u8]]) -> Vec<Vec<Span>> {
    let mut scanner = syntax.highlighter();
    lines
        .iter()
        .map(|line| {
            let mut spans = Vec::new();
            scanner.line(line, &mut spans);
            spans
        })
        .collect()
}

/// Join adjacent spans of the same class. The output is the same with or
/// without the join, so a comparison must not depend on it.
fn merged(lines: Vec<Vec<Span>>) -> Vec<Vec<Span>> {
    lines
        .into_iter()
        .map(|line| {
            let mut out: Vec<Span> = Vec::new();
            for span in line {
                match out.last_mut() {
                    Some(last)
                        if last.class == span.class && last.range.end == span.range.start =>
                    {
                        last.range.end = span.range.end;
                    }
                    _ => out.push(span),
                }
            }
            out
        })
        .collect()
}

/// Spec 8: a line gets the same spans after `skip` as after a full scan.
#[test]
fn skipped_lines_give_the_same_context() {
    for name in ["blocks.in", "fences.in", "readme.in"] {
        let bytes = golden(name);
        let lines = lines(&bytes);
        let full = spans(Syntax::MARKDOWN, &lines);
        for split in 0..lines.len() {
            let mut scanner = Syntax::MARKDOWN.highlighter();
            scanner.skip(&lines[..split].concat());
            for (at, line) in lines.iter().enumerate().skip(split).take(40) {
                let mut spans = Vec::new();
                scanner.line(line, &mut spans);
                assert_eq!(spans, full[at], "{name}: skip {split}, line {at}");
            }
        }
    }
}

/// A fence in a known language gives its lines to the scanner of that
/// language, with its own state. Other fences give `code`.
#[test]
fn fences_use_the_scanner_of_their_language() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/highlight");
    let mut names = Vec::new();
    highlight::list_syntaxes(&mut names).unwrap();
    let names = String::from_utf8(names).unwrap();
    let fixed: &[u8] = b"!\nhostname Router\n{\"key\": [1, true]}\nkey: value\n\
        ERROR 2026-12-02 192.0.2.1 failed\n<a b=\"c\">d</a>\n  # comment\n";
    for row in names.lines() {
        let name = row.split('\t').next().unwrap();
        if name == "markdown" {
            continue;
        }
        let syntax = Syntax::parse(name).unwrap();
        let mut body = fixed.to_vec();
        if let Ok(dir) = root.join(name).read_dir() {
            for file in dir {
                let path = file.unwrap().path();
                if path.extension().is_some_and(|x| x == "in") {
                    body.extend(fs::read(path).unwrap());
                    body.push(b'\n');
                }
            }
        }
        let body_lines = lines(&body);
        assert!(body_lines.iter().all(|l| !l.starts_with(b"```")));
        let expected = merged(spans(syntax, &body_lines));
        for fence in [
            format!("```{name}\n"),
            format!("~~~ {} x\n", name.to_uppercase()),
        ] {
            let mut doc = fence.into_bytes();
            doc.extend_from_slice(&body);
            let doc_lines = lines(&doc);
            let got = merged(spans(Syntax::MARKDOWN, &doc_lines));
            assert_eq!(&got[1..], &expected[..], "{name}");
        }
    }

    let doc = b"```sh\nERROR x\n```\n```console\nERROR x\n```\n```rust\nERROR x\n```\n";
    let got = spans(Syntax::MARKDOWN, &lines(doc));
    let text = vec![Span::new(0, 5, Class::LogError)];
    assert_eq!(got[1], text);
    assert_eq!(got[4], text);
    assert_eq!(got[7], vec![Span::new(0, 7, Class::Code)]);
}

#[test]
fn nested_markdown_fences_have_a_depth_limit() {
    let mut doc = Vec::new();
    for _ in 0..50 {
        doc.extend_from_slice(b"```markdown\n");
    }
    doc.extend_from_slice(b"*x*\n");
    let got = spans(Syntax::MARKDOWN, &lines(&doc));
    assert_eq!(got.last().unwrap(), &vec![Span::new(0, 3, Class::Code)]);
}

fn sect(args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .env("COLORTERM", "truecolor")
        .env_remove("COLORFGBG")
        .env_remove("SECT_THEME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{args:?} {:?}", out.stderr);
    out.stdout
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn strip_sgr(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if let Some(after) = bytes[at..].strip_prefix(b"\x1b[") {
            let end = after
                .iter()
                .take_while(|b| b.is_ascii_digit() || **b == b';')
                .count();
            if after.get(end) == Some(&b'm') {
                at += 3 + end;
                continue;
            }
        }
        result.push(bytes[at]);
        at += 1;
    }
    result
}

const DOC: &[u8] =
    b"# Notes\n\n```foo\ninterface Gi0\n description *not emphasis*\n```\n\n*real emphasis*\n";

/// A section that starts inside a fence gets the colors of the fence.
#[test]
fn section_inside_a_fence_is_code() {
    let code = Theme::DARK.style(Class::Code);
    let emphasis = Theme::DARK.style(Class::Emphasis);
    for args in [
        &["--highlight", "always", "--syntax", "md", "interface"][..],
        &[
            "--highlight",
            "always",
            "--syntax",
            "markdown",
            "-n",
            "description",
        ],
    ] {
        let themed = sect(args, DOC);
        let plain = sect(&[&["--color", "never"], &args[2..]].concat(), DOC);
        assert_eq!(strip_sgr(&themed), plain, "{args:?}");
        assert!(contains(&themed, code), "{args:?}");
        assert!(!contains(&themed, emphasis), "{args:?}");
    }
    // The same line outside a fence is emphasis.
    let themed = sect(&["--highlight", "always", "--syntax", "md", "real"], DOC);
    assert!(contains(&themed, emphasis));
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn detection_by_extension_and_score() {
    let file = TempFile(
        std::env::temp_dir().join(format!("sect-highlight-markdown-{}.md", std::process::id())),
    );
    fs::write(&file.0, DOC).unwrap();
    let path = file.0.to_str().unwrap();
    let themed = sect(&["--highlight", "always", "interface", path], b"");
    assert!(contains(&themed, Theme::DARK.style(Class::Code)));

    let readme = golden("readme.in");
    assert_eq!(highlight::detect(None, &readme), Syntax::MARKDOWN);
    assert_eq!(
        highlight::detect(None, b"Intro\n\n```json\n{}\n```\n\n- one\n"),
        Syntax::MARKDOWN
    );
    assert_eq!(
        highlight::detect(Some(Path::new("a.md")), b"x"),
        Syntax::MARKDOWN
    );
    assert_eq!(highlight::detect(None, b"- one\n"), Syntax::TEXT);
}

/// The time for all lines of `input` (the fastest of 3 runs).
fn time(input: &[u8]) -> f64 {
    let lines = lines(input);
    (0..3)
        .map(|_| {
            let mut scanner = Syntax::MARKDOWN.highlighter();
            let mut spans = Vec::new();
            let start = Instant::now();
            for line in &lines {
                spans.clear();
                scanner.line(black_box(line), &mut spans);
                black_box(&spans);
            }
            start.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Product spec 9.1: hostile input takes linear time. Each case measures
/// the time at two input sizes, 4 times apart. Linear work gives a ratio
/// near 4, quadratic work near 16.
#[test]
#[ignore = "manual timing check; CI counts delimiter search work"]
fn hostile_input_is_linear() {
    type Make = fn(usize) -> Vec<u8>;
    let cases: &[(&str, Make)] = &[
        // Backtick runs of all lengths: no run has a closer.
        ("backtick runs", |n| {
            let mut line = Vec::new();
            let mut len = 1;
            while line.len() < n {
                line.extend(std::iter::repeat_n(b'`', len));
                line.push(b' ');
                len += 1;
            }
            line.push(b'\n');
            line
        }),
        ("many backticks", |n| b"`` ` ".repeat(n / 5)),
        ("unclosed fences", |n| b"```\n~~~~\n````x\n".repeat(n / 16)),
        ("long unclosed fence", |n| {
            let mut doc = b"````json\n".to_vec();
            doc.extend(b"```\n``` x\n".repeat(n / 10));
            doc
        }),
        ("openers", |n| b"*a **a _a __a ".repeat(n / 14)),
        ("openers then closers", |n| {
            let mut line = b"*a _a ".repeat(n / 12);
            line.extend(b"a* a_ ".repeat(n / 12));
            line
        }),
        ("mixed delimiters", |n| b"*_**__a".repeat(n / 7)),
        ("open brackets", |n| b"[a](".repeat(n / 4)),
        ("nested links", |n| {
            let mut line = b"[".repeat(n / 5);
            line.extend(b"](b)".repeat(n / 5));
            line
        }),
        ("unclosed comments", |n| b"<!-- ".repeat(n / 5)),
        ("autolink starts", |n| b"<a:b <x@y ".repeat(n / 10)),
        ("bare URLs", |n| b"http:// https://((( ".repeat(n / 20)),
        ("list markers", |n| {
            let mut line = b"- ".repeat(n / 2);
            line.extend(b"x\n");
            line
        }),
        ("quote markers", |n| {
            let mut line = b"> ".repeat(n / 2);
            line.extend(b"x\n");
            line
        }),
        ("indented list lines", |n| {
            let mut doc = Vec::new();
            let mut depth = 0;
            while doc.len() < n {
                doc.extend(std::iter::repeat_n(b' ', depth));
                doc.extend(b"- x\n");
                depth = (depth + 2) % 400;
            }
            doc
        }),
        ("table pipes", |n| {
            let mut doc = b"| a | b |\n|---|---|\n".to_vec();
            doc.extend(b"|".repeat(n));
            doc
        }),
    ];
    for (name, make) in cases {
        let (small, large) = (make(50_000), make(200_000));
        // Warm up the caches and the allocator.
        time(&small);
        let ratio = time(&large) / time(&small).max(1e-6);
        println!("{name}: time ratio {ratio:.1}");
        assert!(
            ratio < 9.0,
            "{name}: time ratio {ratio:.1} for 4 times the input"
        );
    }
}

/// Spec 11: at least 100 MB/s of printed output.
/// Run: `cargo test --release --test highlight_markdown -- --ignored --nocapture`
#[test]
#[ignore = "manual throughput check"]
fn throughput() {
    let mut doc = Vec::new();
    for name in ["readme.in", "blocks.in", "fences.in"] {
        doc.extend(golden(name));
        doc.extend(b"\n\n");
    }
    let doc = doc.repeat(64 * 1024 * 1024 / doc.len());
    let lines = lines(&doc);

    let mut scanner = Syntax::MARKDOWN.highlighter();
    let mut spans = Vec::new();
    let mut out = Vec::with_capacity(doc.len() * 3);
    let start = Instant::now();
    for line in &lines {
        spans.clear();
        scanner.line(line, &mut spans);
        highlight::write_escapes(&mut out, line, &spans, &[], &Theme::DARK).unwrap();
    }
    let seconds = start.elapsed().as_secs_f64();
    let mb = doc.len() as f64 / 1e6;
    println!(
        "scanner and renderer: {mb:.0} MB in {seconds:.3} s = {:.0} MB/s",
        mb / seconds
    );

    let file = TempFile(
        std::env::temp_dir().join(format!("sect-markdown-speed-{}.md", std::process::id())),
    );
    fs::write(&file.0, &doc).unwrap();
    let mut best = f64::INFINITY;
    for _ in 0..3 {
        let start = Instant::now();
        let status = Command::new(env!("CARGO_BIN_EXE_sect"))
            .args(["--highlight", "always", "-v", "^no such line$"])
            .arg(&file.0)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        best = best.min(start.elapsed().as_secs_f64());
    }
    println!("sect -v, all lines printed: {:.0} MB/s", mb / best);
    assert!(mb / best >= 100.0);
}

/// Random lines of Markdown syntax bytes: the spans are sorted, do not
/// overlap and stay in the line content. `skip` gives the same context.
#[test]
fn random_markdown_keeps_the_span_contract() {
    const ALPHABET: &[u8] = b"`~*_[]()<>!-+=#|:\\. \t\n\n\r1ahx@/";
    let mut seed = 0x9e37_79b9u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..3000 {
        let size = (next() % 400) as usize;
        let doc: Vec<u8> = (0..size)
            .map(|_| ALPHABET[next() as usize % ALPHABET.len()])
            .collect();
        let lines = lines(&doc);
        let full = spans(Syntax::MARKDOWN, &lines);
        for (line, spans) in lines.iter().zip(&full) {
            let end = line.len()
                - if line.ends_with(b"\r\n") {
                    2
                } else {
                    usize::from(line.ends_with(b"\n"))
                };
            let mut at = 0;
            for span in spans {
                assert!(at <= span.range.start && span.range.start < span.range.end);
                assert!(span.range.end <= end, "{doc:?}");
                at = span.range.end;
            }
        }
        let split = (next() as usize) % (lines.len() + 1);
        let mut scanner = Syntax::MARKDOWN.highlighter();
        scanner.skip(&lines[..split].concat());
        for (at, line) in lines.iter().enumerate().skip(split) {
            let mut spans = Vec::new();
            scanner.line(line, &mut spans);
            assert_eq!(spans, full[at], "{doc:?} split {split}");
        }
    }
}
