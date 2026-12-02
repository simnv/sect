use std::fs;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use sect_cli::highlight::{self, Span, Syntax, Theme, Depth};
use sect_cli::lines::content;
use sect_cli::matcher::{MatchOptions, Matcher};
use sect_cli::sink::{Sink, SinkOptions};
use sect_cli::text::{Select, Text, TextOptions};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn usize(&mut self, max: usize) -> usize {
        if max == 0 {
            0
        } else {
            (self.next_u64() as usize) % max
        }
    }
    fn byte(&mut self) -> u8 {
        self.next_u64() as u8
    }
}

fn strip_sgr(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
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
        out.push(bytes[at]);
        at += 1;
    }
    out
}

fn syntax_list() -> Vec<Syntax> {
    let mut buf = Vec::new();
    highlight::list_syntaxes(&mut buf).unwrap();
    std::str::from_utf8(&buf)
        .unwrap()
        .lines()
        .map(|l| Syntax::parse(l.split('\t').next().unwrap()).unwrap())
        .collect()
}

fn themes_list() -> Vec<&'static Theme> {
    let names = [
        "sect-dark",
        "sect-light",
        "solarized-dark",
        "solarized-light",
        "gruvbox-dark",
        "gruvbox-light",
        "nord",
        "dracula",
    ];
    let mut out = Vec::new();
    for name in names {
        for depth in Depth::ALL {
            out.push(Theme::variant(name, depth).unwrap());
        }
    }
    out
}

fn check_line_invariants(
    syntax: Syntax,
    line: &[u8],
    spans: &[Span],
    hits: &[Range<usize>],
    theme: &Theme,
) -> Result<(), String> {
    let c = content(line);
    let end = c.len();
    let ending = &line[end..];
    let mut prev = 0usize;
    for sp in spans {
        if sp.range.start >= sp.range.end {
            return Err(format!(
                "empty/inverted span {:?} on syntax {} line {:?}",
                sp,
                syntax.name(),
                line
            ));
        }
        if sp.range.start < prev {
            return Err(format!(
                "unsorted/overlapping span {:?} after {} on syntax {} line {:?}",
                sp,
                prev,
                syntax.name(),
                line
            ));
        }
        if sp.range.end > end {
            return Err(format!(
                "span {:?} extends past content len {} on syntax {} line {:?}",
                sp,
                end,
                syntax.name(),
                line
            ));
        }
        prev = sp.range.end;
    }

    let mut tags = Vec::new();
    highlight::write_tags(&mut tags, line, spans).map_err(|e| format!("write_tags err: {e}"))?;

    let mut esc = Vec::new();
    highlight::write_escapes(&mut esc, line, spans, hits, theme)
        .map_err(|e| format!("write_escapes err: {e}"))?;

    // Check line ends with RESET before its original line ending.
    if !esc.ends_with(ending) {
        return Err(format!(
            "line ending mismatch on syntax {} line {:?}: esc {:?}",
            syntax.name(),
            line,
            esc
        ));
    }
    let before_ending = &esc[..esc.len() - ending.len()];
    if !before_ending.ends_with(b"\x1b[0m") {
        return Err(format!(
            "missing RESET before line ending on syntax {} line {:?}: esc {:?}",
            syntax.name(),
            line,
            esc
        ));
    }

    // Strip property when input has no ESC byte.
    if !line.contains(&0x1b) {
        let stripped = strip_sgr(&esc);
        if stripped != line {
            return Err(format!(
                "strip mismatch on syntax {} line {:?}: stripped {:?} esc {:?}",
                syntax.name(),
                line,
                stripped,
                esc
            ));
        }
        if stripped.contains(&0x1b) {
            return Err(format!(
                "stray ESC left after stripping SGR on syntax {} line {:?}: esc {:?}",
                syntax.name(),
                line,
                esc
            ));
        }
    }
    Ok(())
}

fn check_skip_equivalence(syntax: Syntax, input: &[u8], rng: &mut Rng) -> Result<(), String> {
    let lines: Vec<&[u8]> = input.split_inclusive(|&b| b == b'\n').collect();
    if lines.len() < 2 {
        return Ok(());
    }
    let mut full = syntax.highlighter();
    let mut expected: Vec<Vec<Span>> = Vec::with_capacity(lines.len());
    for &l in &lines {
        let mut s = Vec::new();
        full.line(l, &mut s);
        expected.push(s);
    }

    // Randomly skip runs of lines and print others.
    let mut partial = syntax.highlighter();
    let mut i = 0;
    while i < lines.len() {
        let do_skip = (rng.next_u64() & 1) == 0;
        if do_skip {
            let max_run = (lines.len() - i).min(8);
            let run = 1 + rng.usize(max_run);
            let mut chunk = Vec::new();
            for l in &lines[i..i + run] {
                chunk.extend_from_slice(l);
            }
            partial.skip(&chunk);
            i += run;
        } else {
            let mut got = Vec::new();
            partial.line(lines[i], &mut got);
            if got != expected[i] {
                return Err(format!(
                    "skip divergence on syntax {} at line index {} ({:?}):\n  expected: {:?}\n  got:      {:?}\n  full input: {:?}",
                    syntax.name(),
                    i,
                    lines[i],
                    expected[i],
                    got,
                    input
                ));
            }
            i += 1;
        }
    }
    Ok(())
}

fn check_text_pipeline(syntax: Syntax, input: &[u8], theme: &'static Theme, rng: &mut Rng) -> Result<(), String> {
    let patterns = ["a", "e", ".", "^", "x", "0"];
    let pat = patterns[rng.usize(patterns.len())];
    let matcher = Matcher::new(&[pat.to_string()], MatchOptions::default()).unwrap();
    let select = match rng.usize(4) {
        0 => Select::Own,
        1 => Select::Parent(1),
        2 => Select::Parent(2),
        _ => Select::Top,
    };
    let invert = (rng.next_u64() & 1) == 0;
    let line_numbers = (rng.next_u64() & 1) == 0;
    let use_exclude = (rng.next_u64() & 3) == 0;
    let use_begin = (rng.next_u64() & 3) == 0;
    let begin_m = if use_begin {
        Some(Matcher::new(&["[a-z]".to_string()], MatchOptions::default()).unwrap())
    } else {
        None
    };
    let excl_m = if use_exclude {
        Some(Matcher::new(&["[0-9]".to_string()], MatchOptions::default()).unwrap())
    } else {
        None
    };

    let run_one = |hl: Option<Option<Syntax>>| -> Vec<u8> {
        let mut out = Vec::new();
        let mut sink = Sink::new(
            &mut out,
            SinkOptions {
                include: None,
                exclude: excl_m.clone(),
                line_numbers,
                count: None,
                headers: false,
                count_labels: false,
                flush_chunks: false,
                line_buffered: false,
                files_with_matches: false,
                color: hl.is_some(),
                highlight: if hl.is_some() && !invert {
                    Some(matcher.clone())
                } else {
                    None
                },
                highlight_skip_blank: true,
                syntax_highlight: hl,
                theme: Some(theme),
            },
        );
        sink.start_file(b"fuzz");
        let mut text = Text::new(TextOptions {
            section: Some(&matcher),
            select,
            invert,
            begin: begin_m.as_ref(),
            until: None,
            tab_width: 4,
        });
        let mut rest = Vec::new();
        text.process(input, &mut rest, &mut sink).unwrap();
        sink.end_file().unwrap();
        out
    };

    let plain = run_one(None);
    let hl_opt = if (rng.next_u64() & 1) == 0 {
        Some(Some(syntax))
    } else {
        Some(None) // auto-detect path!
    };
    let colored = run_one(hl_opt);
    if !input.contains(&0x1b) {
        let stripped = strip_sgr(&colored);
        if stripped != plain {
            return Err(format!(
                "pipeline strip mismatch syntax={} select={:?} invert={} ln={}:\n  plain={:?}\n  stripped={:?}\n  input={:?}",
                syntax.name(),
                select,
                invert,
                line_numbers,
                plain,
                stripped,
                input
            ));
        }
    }
    Ok(())
}

fn load_seeds(repo_root: &Path) -> Vec<Vec<u8>> {
    let mut seeds = Vec::new();
    let root = repo_root.join("tests/highlight");
    if let Ok(dirs) = fs::read_dir(root) {
        for d in dirs.flatten() {
            if let Ok(files) = fs::read_dir(d.path()) {
                for f in files.flatten() {
                    if f.path().extension().is_some_and(|e| e == "in") {
                        if let Ok(data) = fs::read(f.path()) {
                            seeds.push(data);
                        }
                    }
                }
            }
        }
    }
    let hostile: &[&[u8]] = &[
        b"",
        b"\n",
        b"\r\n",
        b"\r",
        b"\xef\xbb\xbf",
        b"\xef\xbb\xbf\"\n\xef\xbb\xbf\"",
        b"\"a\n\xef\xbb\xbf\"b: 1\n",
        b"a\x0c\x0c\x0c:\n",
        b"banner motd ^C\nline\n^C\n",
        b"banner motd !\n",
        b"header login information !\nhello\n!\n",
        b"public-key-code begin\n1234\npublic-key-code end\n",
        b"/* /* /*\n\"hello\n*/\n",
        b"> > - foo\n```\nbar\n```\n",
        b" - ```markdown\n\t```\n",
        b"```markdown\n```markdown\n```markdown\nfoo\n```\n```\n```\n",
        b"<!DOCTYPE a [ <!-- x --> <?pi ?> \"str\" ]><a b='c'><![CDATA[x]]></a>\n",
        b"a = \"\"\"hello\nworld\"\"\"\"\"\n",
        b"{\"a\": \"unclosed\n{\n\"k\": 1}\n",
        b"\"\\\"\n{\n\"a\":1}\n",
        b"\x1b[31mERROR\x1b[0m \x1b]0;title\x07 \xc2\x9b31m \x7f \x00 \xff\xfe\n",
        b"http://(a) https://foo.bar/baz?x=1 [a](b) ![img](u) **__*_a_*__** `` ` ``\n",
        b"TwentyFiveGigabitEthernet0/0/1 TwentyFiveGigabitEthernetA1\n",
        b"no \"hello\nworld\"\n",
        b"foo GigabitEthernet \n",
        b"inactive: set system host-name x ## SECRET-DATA\n",
        b"password \"multi\nline\" ## SECRET-DATA\n",
        b"set description \"a\nb\" # comment\n",
        b"/ip address \\\n add address=192.0.2.1/24\n",
        b"configure {\n port 1/1/c1/1 {\n  admin-state disable\n }\n}\n",
    ];
    for &h in hostile {
        seeds.push(h.to_vec());
    }
    seeds
}

fn mutate(seeds: &[Vec<u8>], rng: &mut Rng) -> Vec<u8> {
    let tokens: &[&[u8]] = &[
        b"\n", b"\r\n", b"\r", b"\t", b" ", b"\x0c", b"\x00", b"\x1b", b"\x1b[31m",
        b"\x1b[0m", b"\x1b]0;x\x07", b"\xc2\x9b", b"\x7f", b"\xff", b"\xef\xbb\xbf",
        b"\"", b"'", b"\\", b"`", b"```", b"~~~", b"*", b"_", b"[", b"]", b"(", b")",
        b"{", b"}", b"<", b">", b"<!--", b"-->", b"/*", b"*/", b"#", b"!", b":", b";",
        b",", b"=", b"|", b"- ", b"+ ", b"1. ", b"---", b"...", b"\"\"\"", b"'''",
        b"banner ", b"header ", b"certificate ", b"public-key-code ", b"quit",
        b"no ", b"undo ", b"set ", b"config ", b"configure", b"/ip ", b"ENC ",
        b"## SECRET-DATA", b"password ", b"description ", b"http://", b"a://",
        b"<!DOCTYPE", b"<![CDATA[", b"]]>", b"<?xml", b"?>", b"^C", b"markdown",
        b"ios", b"vrp", b"junos", b"yaml", b"toml", b"xml", b"json",
    ];

    let mut buf = if (rng.next_u64() % 5) == 0 {
        let len = rng.usize(512);
        (0..len).map(|_| rng.byte()).collect()
    } else {
        let base = &seeds[rng.usize(seeds.len())];
        let mut b = base.clone();
        if b.len() > 2048 {
            let start = rng.usize(b.len() - 512);
            b = b[start..start + 512].to_vec();
        }
        b
    };

    let ops = 1 + rng.usize(12);
    for _ in 0..ops {
        match rng.usize(7) {
            0 if !buf.is_empty() => {
                let i = rng.usize(buf.len());
                buf[i] ^= 1 << rng.usize(8);
            }
            1 => {
                let tok = tokens[rng.usize(tokens.len())];
                let i = rng.usize(buf.len() + 1);
                buf.splice(i..i, tok.iter().copied());
            }
            2 if !buf.is_empty() => {
                let a = rng.usize(buf.len());
                let b = (a + 1 + rng.usize(64)).min(buf.len());
                buf.drain(a..b);
            }
            3 if !buf.is_empty() => {
                let a = rng.usize(buf.len());
                let len = (1 + rng.usize(16)).min(buf.len() - a);
                let chunk = buf[a..a + len].to_vec();
                let reps = 1 + rng.usize(16);
                let dst = rng.usize(buf.len() + 1);
                let mut ins = Vec::with_capacity(len * reps);
                for _ in 0..reps {
                    ins.extend_from_slice(&chunk);
                }
                buf.splice(dst..dst, ins);
            }
            4 => {
                let other = &seeds[rng.usize(seeds.len())];
                if !other.is_empty() {
                    let a = rng.usize(other.len());
                    let b = (a + 1 + rng.usize(128)).min(other.len());
                    let dst = rng.usize(buf.len() + 1);
                    buf.splice(dst..dst, other[a..b].iter().copied());
                }
            }
            5 => {
                // Insert raw random bytes.
                let n = 1 + rng.usize(16);
                let dst = rng.usize(buf.len() + 1);
                let ins: Vec<u8> = (0..n).map(|_| rng.byte()).collect();
                buf.splice(dst..dst, ins);
            }
            _ => {
                // Keep size reasonable.
                if buf.len() > 4096 {
                    buf.truncate(4096);
                }
            }
        }
    }
    if buf.len() > 8192 {
        buf.truncate(8192);
    }
    buf
}

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let repo_root = std::env::args()
        .nth(2)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());
    let syntaxes = Arc::new(syntax_list());
    let themes = Arc::new(themes_list());
    let seeds = Arc::new(load_seeds(&repo_root));
    let stop = Arc::new(AtomicBool::new(false));
    let total_execs = Arc::new(AtomicU64::new(0));
    let failures = Arc::new(AtomicU64::new(0));

    println!(
        "Starting 2-thread fuzzer for {}s across {} syntaxes, {} themes, {} seeds...",
        secs,
        syntaxes.len(),
        themes.len(),
        seeds.len()
    );

    let start = Instant::now();
    let mut handles = Vec::new();
    for tid in 0..2u64 {
        let syntaxes = Arc::clone(&syntaxes);
        let themes = Arc::clone(&themes);
        let seeds = Arc::clone(&seeds);
        let stop = Arc::clone(&stop);
        let total_execs = Arc::clone(&total_execs);
        let failures = Arc::clone(&failures);
        handles.push(thread::spawn(move || {
            let mut rng = Rng::new(0xdead_beef_cafe_0001u64 ^ (tid.wrapping_mul(0x9e37_79b9_7f4a_7c15)));
            let mut spans = Vec::new();
            let mut local = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let input = mutate(&seeds, &mut rng);
                let _ = highlight::detect(None, &input);
                let syntax = syntaxes[rng.usize(syntaxes.len())];
                let theme = themes[rng.usize(themes.len())];

                let mut scanner = syntax.highlighter();
                for line in input.split_inclusive(|&b| b == b'\n') {
                    spans.clear();
                    scanner.line(line, &mut spans);
                    let mut hits = Vec::new();
                    let clen = content(line).len();
                    if clen > 0 && (rng.next_u64() & 1) == 0 {
                        let mut pos = 0;
                        let n = rng.usize(4);
                        for _ in 0..n {
                            if pos >= clen {
                                break;
                            }
                            let a = pos + rng.usize(clen - pos);
                            let b = a + 1 + rng.usize(clen - a);
                            hits.push(a..b);
                            pos = b;
                        }
                    }
                    if let Err(err) = check_line_invariants(syntax, line, &spans, &hits, theme) {
                        let c = failures.fetch_add(1, Ordering::Relaxed);
                        if c < 10 {
                            eprintln!("[FAIL #{c}] {err}");
                        }
                    }
                }

                if let Err(err) = check_skip_equivalence(syntax, &input, &mut rng) {
                    let c = failures.fetch_add(1, Ordering::Relaxed);
                    if c < 10 {
                        eprintln!("[SKIP-FAIL #{c}] {err}");
                    }
                }

                if (local & 7) == 0 {
                    if let Err(err) = check_text_pipeline(syntax, &input, theme, &mut rng) {
                        let c = failures.fetch_add(1, Ordering::Relaxed);
                        if c < 10 {
                            eprintln!("[PIPE-FAIL #{c}] {err}");
                        }
                    }
                }

                local += 1;
                if (local & 1023) == 0 {
                    total_execs.fetch_add(1024, Ordering::Relaxed);
                }
            }
            total_execs.fetch_add(local & 1023, Ordering::Relaxed);
        }));
    }

    thread::sleep(Duration::from_secs(secs));
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        h.join().unwrap();
    }
    let dt = start.elapsed().as_secs_f64();
    let execs = total_execs.load(Ordering::Relaxed);
    let fails = failures.load(Ordering::Relaxed);
    println!(
        "Done API fuzzing: {} executions in {:.2}s ({:.0} exec/s), {} failures",
        execs,
        dt,
        execs as f64 / dt,
        fails
    );

    // Also run CLI end-to-end spot checks with random inputs through ./target/release/sect
    let bin = repo_root.join("target/release/sect");
    let mut rng = Rng::new(0x1337_4242_9999_0001);
    let mut cli_execs = 0u64;
    let mut cli_fails = 0u64;
    for _ in 0..300 {
        let mut input = mutate(&seeds, &mut rng);
        input.retain(|&b| b != 0x1b);
        let syntax = syntaxes[rng.usize(syntaxes.len())];
        let run_cli = |extra: &[&str]| {
            let mut cmd = Command::new(bin);
            cmd.args(extra)
                .args(["--syntax", syntax.name(), "."])
                .env("NO_COLOR", "1")
                .env("TERM", "dumb")
                .env("COLORTERM", "truecolor")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = cmd.spawn().unwrap();
            use std::io::Write;
            let _ = child.stdin.take().unwrap().write_all(&input);
            child.wait_with_output().unwrap()
        };
        let plain = run_cli(&["--color", "never"]);
        let hl = run_cli(&["--highlight", "always"]);
        if plain.status.code() != hl.status.code() {
            cli_fails += 1;
            eprintln!(
                "[CLI-FAIL] status mismatch syntax={} plain={:?} hl={:?}",
                syntax.name(),
                plain.status,
                hl.status
            );
        } else if strip_sgr(&hl.stdout) != plain.stdout {
            cli_fails += 1;
            eprintln!(
                "[CLI-FAIL] strip mismatch syntax={} input={:?}",
                syntax.name(),
                input
            );
        }
        cli_execs += 1;
    }
    println!("Done CLI fuzzing: {} runs, {} failures", cli_execs, cli_fails);
    if fails > 0 || cli_fails > 0 {
        std::process::exit(1);
    }
}
