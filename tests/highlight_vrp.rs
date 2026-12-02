//! VRP-like highlighting (spec 7.1): Huawei VRP and H3C Comware.

use std::{
    fs,
    hint::black_box,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

use sect_cli::highlight::{self, Class, Span, Syntax, Theme};

const VARIANTS: &[(&str, &[&str])] = &[
    ("vrp", &["running.in", "session.in"]),
    ("comware", &["running.in", "session.in"]),
];

fn golden(syntax: &str, name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/highlight")
        .join(syntax)
        .join(name);
    fs::read(path).unwrap()
}

fn syntax(name: &str) -> Syntax {
    Syntax::parse(name).unwrap()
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

fn tags(syntax: Syntax, doc: &[u8]) -> String {
    let mut scanner = syntax.highlighter();
    let mut spans = Vec::new();
    let mut out = Vec::new();
    for line in lines(doc) {
        spans.clear();
        scanner.line(line, &mut spans);
        highlight::write_tags(&mut out, line, &spans).unwrap();
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn realistic_samples_select_the_variant() {
    for &(name, files) in VARIANTS {
        for file in files {
            assert_eq!(
                highlight::detect(None, &golden(name, file)).name(),
                name,
                "{name}/{file}"
            );
        }
    }
    let samples: &[(&str, &[u8])] = &[
        // A VRP configuration without a prompt and without `return`.
        (
            "vrp",
            b"#\n sysname Example\n#\n vlan batch 10 20\n#\ninterface GigabitEthernet0/0/1\n \
              port link-type trunk\n undo shutdown\n#\n",
        ),
        // Huawei data center switches show `[~HUAWEI]` and `100GE` names.
        (
            "vrp",
            b"<HUAWEI>display current-configuration\n#\ninterface 100GE1/0/1\n undo portswitch\n#\n",
        ),
        (
            "comware",
            b"#\n sysname Example\n#\ninterface Bridge-Aggregation1\n port link-type trunk\n#\nreturn\n",
        ),
        (
            "comware",
            b"<H3C>display current-configuration\n#\n version 5.20.105, Release 1808P25\n#\n \
              sysname Example\n#\n",
        ),
    ];
    for &(expected, sample) in samples {
        assert_eq!(
            highlight::detect(None, sample).name(),
            expected,
            "{}",
            String::from_utf8_lossy(sample)
        );
    }
    // Short or mixed input falls back to plain text.
    for sample in [
        &b"#\nundo shutdown\n"[..],
        b"sysname Example\n",
        b"#\n#\n#\n#\n",
    ] {
        assert_eq!(highlight::detect(None, sample), Syntax::TEXT);
    }
}

#[test]
fn tokens_and_variant_keywords() {
    let vrp = syntax("huawei");
    let comware = syntax("h3c");
    assert_eq!(vrp.name(), "vrp");
    assert_eq!(comware.name(), "comware");

    assert_eq!(
        tags(vrp, b"interface Vlanif10\r\n undo shutdown\r\n"),
        "[section]interface[/] [interface]Vlanif10[/]\r\n \
         [negation]undo[/] [state-up]shutdown[/]\r\n"
    );
    // Each variant knows its own interface types.
    assert_eq!(
        tags(vrp, b" eth-trunk 1\n port Vlan-interface10 Eth-Trunk2\n"),
        " [keyword]eth-trunk[/] [number]1[/]\n [keyword]port[/] Vlan-interface10 \
         [interface]Eth-Trunk2[/]\n"
    );
    assert_eq!(
        tags(comware, b" port Vlan-interface10 Eth-Trunk2\n"),
        " [keyword]port[/] [interface]Vlan-interface10[/] Eth-Trunk2\n"
    );
    // A short type name is also a command word: `vlan 10` is not an interface.
    assert_eq!(
        tags(comware, b"vlan 10\n Vlan10 up\n"),
        "[section]vlan[/] [number]10[/]\n [interface]Vlan10[/] [state-up]up[/]\n"
    );
    // Secrets: a mode word marks the next word; a key word marks a last word.
    assert_eq!(
        tags(
            comware,
            b" snmp-agent community write private-example\n stp disable\n"
        ),
        " [keyword]snmp-agent[/] community write [secret]private-example[/]\n \
         [keyword]stp[/] [negation]disable[/]\n"
    );
    assert_eq!(
        tags(
            vrp,
            b" local-user a password simple \"two words\" level 3\n"
        ),
        " [keyword]local-user[/] a password simple [secret]\"two[/] words\" level [number]3[/]\n"
    );
    // Prompts and the command after them.
    assert_eq!(
        tags(vrp, b"[*HUAWEI-Vlanif10]ip address 192.0.2.1 24\n"),
        "[prompt][*HUAWEI-Vlanif10][/][keyword]ip[/] address [address]192.0.2.1[/] \
         [number]24[/]\n"
    );
    assert_eq!(tags(vrp, b"[not a prompt]\n<>\n"), "[not a prompt]\n<>\n");
    // The string style starts again after the input CSI.
    assert_eq!(
        tags(vrp, b" description \x1b[31m\x00red\n"),
        " [keyword]description[/] \x1b[31m[string]\x00red[/]\n"
    );
}

/// Spec 8: a line gets the same spans after `skip` as after a full scan.
#[test]
fn skipped_lines_give_the_same_context() {
    for &(name, files) in VARIANTS {
        for file in files {
            let bytes = golden(name, file);
            let lines = lines(&bytes);
            let full = spans(syntax(name), &lines);
            for split in 0..=lines.len() {
                let mut scanner = syntax(name).highlighter();
                scanner.skip(&lines[..split].concat());
                for (at, line) in lines.iter().enumerate().skip(split) {
                    let mut spans = Vec::new();
                    scanner.line(line, &mut spans);
                    assert_eq!(spans, full[at], "{name}/{file}: skip {split}, line {at}");
                }
            }
        }
    }
}

#[test]
fn banners_and_key_blocks_cross_lines() {
    let vrp = syntax("vrp");
    assert_eq!(
        tags(
            vrp,
            b"header login information \"\nundo shutdown\n\" tail\n undo shutdown\n"
        ),
        "[section]header[/] login information [string]\"[/]\n[string]undo shutdown[/]\n\
         [string]\"[/] tail\n [negation]undo[/] [state-up]shutdown[/]\n"
    );
    // `header motd` is a Comware banner, not a VRP banner.
    assert_eq!(
        tags(vrp, b" header motd %\n shutdown\n"),
        " [keyword]header[/] motd %\n [state-down]shutdown[/]\n"
    );
    assert_eq!(
        tags(syntax("comware"), b" header motd %\n shutdown\n"),
        " [keyword]header[/] motd [string]%[/]\n[string] shutdown[/]\n"
    );
    // A comment line and an empty banner text do not open a banner.
    assert_eq!(
        tags(
            vrp,
            b"# header login information \"\nshutdown\nheader login information\n"
        ),
        "[comment]# header login information \"[/]\n[state-down]shutdown[/]\n\
         [section]header[/] login information\n"
    );
    assert_eq!(
        tags(
            vrp,
            b" public-key-code begin\n  3082010A 02820101\n public-key-code end\n 0203\n"
        ),
        " [keyword]public-key-code[/] begin\n  [string]3082010A 02820101[/]\n \
         [keyword]public-key-code[/] end\n [number]0203[/]\n"
    );
}

/// Random lines of VRP syntax bytes: the spans are sorted, do not overlap
/// and stay in the line content. `skip` gives the same context.
#[test]
fn random_input_keeps_the_span_contract() {
    const WORDS: &[&[u8]] = &[
        b"#",
        b"!",
        b" ",
        b"  ",
        b"\t",
        b"\n",
        b"\n",
        b"\r\n",
        b"undo ",
        b"shutdown",
        b"header ",
        b"login ",
        b"motd ",
        b"information ",
        b"\"",
        b"%",
        b"public-key-code ",
        b"begin",
        b"end",
        b"cipher ",
        b"password ",
        b"description ",
        b"GE",
        b"Vlanif",
        b"0/0/1",
        b"1",
        b"192.0.2.1",
        b"/24",
        b"-",
        b":",
        b".",
        b"<",
        b">",
        b"[",
        b"]",
        b"~",
        b"*",
        b"x",
        b"\xff",
        b"\x00",
    ];
    let mut seed = 0x2545_f491u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..2000 {
        let count = (next() % 80) as usize;
        let doc: Vec<u8> = (0..count)
            .flat_map(|_| WORDS[next() as usize % WORDS.len()].iter().copied())
            .collect();
        let lines = lines(&doc);
        for name in ["vrp", "comware"] {
            let full = spans(syntax(name), &lines);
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
            let split = next() as usize % (lines.len() + 1);
            let mut scanner = syntax(name).highlighter();
            scanner.skip(&lines[..split].concat());
            for (at, line) in lines.iter().enumerate().skip(split) {
                let mut spans = Vec::new();
                scanner.line(line, &mut spans);
                assert_eq!(spans, full[at], "{doc:?}");
            }
        }
    }
}

/// The time for all lines of `input` (the fastest of 3 runs).
fn time(syntax: Syntax, input: &[u8]) -> f64 {
    let lines = lines(input);
    (0..3)
        .map(|_| {
            let mut scanner = syntax.highlighter();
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
fn hostile_input_is_linear() {
    type Make = fn(usize) -> Vec<u8>;
    let cases: &[(&str, Make)] = &[
        ("missing banner delimiter", |n| {
            let mut doc = b" header motd %\n".to_vec();
            doc.extend(b" undo shutdown \"x\n".repeat(n / 18));
            doc
        }),
        ("missing quoted banner end", |n| {
            let mut doc = b"header login information \"\n".to_vec();
            doc.extend(b"a a\n".repeat(n / 4));
            doc
        }),
        ("unclosed key block", |n| {
            let mut doc = b" public-key-code begin\n".to_vec();
            doc.extend(b"  30819F30 0D06092A\n".repeat(n / 20));
            doc
        }),
        ("many quotes", |n| b"\" ".repeat(n / 2)),
        ("open prompt", |n| {
            let mut doc = b"[".to_vec();
            doc.extend(b"a".repeat(n));
            doc
        }),
        ("prompt brackets", |n| b"<a<[a[~".repeat(n / 7)),
        ("secret chain", |n| {
            let mut doc = b" x".to_vec();
            doc.extend(b" password cipher simple".repeat(n / 23));
            doc
        }),
        ("interface prefixes", |n| {
            b"GigabitEthernet0/0/1/2/3:4.5x GE1 Eth-Trunk ".repeat(n / 44)
        }),
        ("long token", |n| b"1.1.1-1:1/".repeat(n / 10)),
        ("long word", |n| b"x".repeat(n)),
    ];
    for &(name, make) in cases {
        for syntax in [syntax("vrp"), syntax("comware")] {
            let small = make(128 * 1024);
            let large = make(512 * 1024);
            let a = time(syntax, &small);
            let b = time(syntax, &large);
            let ratio = b / a;
            eprintln!(
                "{name} ({}): {} to {} bytes, {a:.6}s to {b:.6}s ({ratio:.1}x)",
                syntax.name(),
                small.len(),
                large.len()
            );
            assert!(
                b < a * 12.0 + 0.250,
                "{name}: time ratio {ratio:.1} for 4 times the input"
            );
        }
    }
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn sect(args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        // Theme::DARK: 24-bit sect-dark (spec 9.2 and 9.3).
        .env("COLORTERM", "truecolor")
        .env_remove("COLORFGBG")
        .env_remove("SECT_THEME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{args:?}");
    out.stdout
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The CLI detects the syntax and keeps the bytes of `--color never`.
#[test]
fn cli_detects_and_keeps_bytes() {
    let input = golden("vrp", "running.in");
    let plain = sect(&["--color", "never", "interface"], &input);
    let themed = sect(&["--highlight", "always", "interface"], &input);
    let interface = [Theme::DARK.style(Class::Interface), b"Eth-Trunk1"].concat();
    assert!(contains(&themed, &interface));
    let secret = Theme::DARK.style(Class::Secret);
    assert!(!contains(&themed, secret), "the selection has no secret");
    let mut stripped = Vec::new();
    let mut at = 0;
    while at < themed.len() {
        if themed[at] == 0x1b {
            at += themed[at..].iter().position(|&b| b == b'm').unwrap() + 1;
        } else {
            stripped.push(themed[at]);
            at += 1;
        }
    }
    assert_eq!(stripped, plain);

    // A section after skipped banner lines gets the context of the banner.
    let doc = b"#\n sysname Example\n#\n header motd %\nExample undo shutdown\n%\ninterface Ten-GigabitEthernet1/0/1\n \
                port link-mode bridge\n#\nreturn\n";
    let file =
        TempFile(std::env::temp_dir().join(format!("sect-vrp-context-{}.cfg", std::process::id())));
    fs::write(&file.0, doc).unwrap();
    let path = file.0.to_str().unwrap();
    let out = sect(&["--highlight", "always", "Example undo", path], b"");
    let string = [Theme::DARK.style(Class::String), b" shutdown"].concat();
    assert!(contains(&out, &string), "{}", String::from_utf8_lossy(&out));
}

/// Spec 11: at least 100 MB/s of printed output.
/// Run: `cargo test --release --test highlight_vrp -- --ignored --nocapture`
#[test]
#[ignore = "manual throughput check"]
fn throughput() {
    for &(name, files) in VARIANTS {
        let mut doc = Vec::new();
        for file in files {
            doc.extend(golden(name, file));
        }
        let doc = doc.repeat(64 * 1024 * 1024 / doc.len());
        let lines = lines(&doc);

        let mut scanner = syntax(name).highlighter();
        let mut spans = Vec::new();
        let mut out = Vec::with_capacity(doc.len() * 4);
        let start = Instant::now();
        for line in &lines {
            spans.clear();
            scanner.line(line, &mut spans);
            highlight::write_escapes(&mut out, line, &spans, &[], &Theme::DARK).unwrap();
        }
        let seconds = start.elapsed().as_secs_f64();
        let mb = doc.len() as f64 / 1e6;
        println!(
            "{name}: scanner and renderer: {mb:.0} MB in {seconds:.3} s = {:.0} MB/s",
            mb / seconds
        );

        let file = TempFile(
            std::env::temp_dir().join(format!("sect-{name}-speed-{}.cfg", std::process::id())),
        );
        fs::write(&file.0, &doc).unwrap();
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let start = Instant::now();
            let status = Command::new(env!("CARGO_BIN_EXE_sect"))
                .args([
                    "--highlight",
                    "always",
                    "--syntax",
                    name,
                    "-v",
                    "^no such line$",
                ])
                .arg(&file.0)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            best = best.min(start.elapsed().as_secs_f64());
        }
        println!("{name}: sect -v, all lines printed: {:.0} MB/s", mb / best);
        assert!(mb / best >= 100.0);
    }
}
