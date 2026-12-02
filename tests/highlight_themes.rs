//! Themes, color depth and the background query (highlighting spec 9).

use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

use sect_cli::highlight::{Class, Depth, Theme};

const CLASSES: [Class; 29] = {
    use Class::*;
    [
        Comment,
        Keyword,
        Section,
        Negation,
        StateDown,
        StateUp,
        Interface,
        Address,
        Mac,
        Number,
        String,
        Secret,
        Prompt,
        Url,
        Key,
        Literal,
        Tag,
        Punctuation,
        Heading,
        Emphasis,
        Strong,
        Code,
        Link,
        ListMarker,
        LogError,
        LogWarn,
        LogInfo,
        LogDebug,
        Time,
    ]
};

const VARIANTS: [&str; 8] = [
    "sect-dark",
    "sect-light",
    "solarized-dark",
    "solarized-light",
    "gruvbox-dark",
    "gruvbox-light",
    "nord",
    "dracula",
];

fn sect(args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sect"));
    command
        .args(args)
        .env_remove("NO_COLOR")
        .env_remove("SECT_THEME")
        .env_remove("COLORFGBG")
        .env_remove("COLORTERM")
        .env_remove("WT_SESSION")
        .env("TERM", "xterm")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"INFO 192.0.2.1 needle\n")
        .unwrap();
    child.wait_with_output().unwrap()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn hit_style_differs_from_every_class_style() {
    for name in VARIANTS {
        for depth in Depth::ALL {
            let theme = Theme::variant(name, depth).unwrap();
            assert_eq!(theme.name(), name);
            let hit = theme.hit();
            for class in CLASSES {
                assert_ne!(theme.style(class), hit, "{name} {depth:?} {}", class.name());
            }
            assert_ne!(theme.file_header(), hit, "{name} {depth:?}");
            assert_ne!(theme.line_number(), hit, "{name} {depth:?}");
            // The hit text and its background must not get the same color.
            let params: Vec<&[u8]> = hit[2..hit.len() - 1].split(|&b| b == b';').collect();
            match depth {
                Depth::True => assert_ne!(params[3..6], params[8..11], "{name}"),
                Depth::Ansi256 => assert_ne!(params[3], params[6], "{name}"),
                Depth::Ansi16 => {
                    let n = |p: &[u8]| std::str::from_utf8(p).unwrap().parse::<u8>().unwrap();
                    assert_ne!(n(params[1]) % 10, n(params[2]) % 10, "{name}");
                }
            }
        }
    }
    assert!(Theme::variant("sect", Depth::True).is_none());
    assert_eq!(Theme::DARK.name(), "sect-dark");
    assert_eq!(Theme::DARK.depth(), Depth::True);
}

#[test]
fn styles_use_the_escape_form_of_the_depth() {
    for name in VARIANTS {
        for (depth, form) in [
            (Depth::True, &b"38;2;"[..]),
            (Depth::Ansi256, b"38;5;"),
            (Depth::Ansi16, b"\x1b["),
        ] {
            let theme = Theme::variant(name, depth).unwrap();
            for class in CLASSES {
                let style = theme.style(class);
                assert!(style.starts_with(b"\x1b[") && style.ends_with(b"m"));
                if !matches!(class, Class::Emphasis | Class::Strong) {
                    assert!(contains(style, form), "{name} {depth:?} {}", class.name());
                }
                if depth == Depth::Ansi16 {
                    assert!(!contains(style, b"38;"), "{name} {}", class.name());
                }
            }
        }
    }
}

#[test]
fn list_themes_and_names() {
    let out = sect(&["--list-themes"], &[]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let names: Vec<&str> = text
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    assert_eq!(names, VARIANTS);
    assert!(text.contains("solarized-light\tsolarized\tlight\n"));
    assert!(text.contains("nord\tnord\tdark\n"));

    let bad = sect(&["--theme", "monokai", "x"], &[]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unknown theme 'monokai'"));
    for name in ["sect", "solarized", "gruvbox"].iter().chain(&VARIANTS) {
        let out = sect(&["--theme", name, "--highlight", "always", "x"], &[]);
        assert_eq!(out.status.code(), Some(1), "{name}");
    }
}

#[test]
fn theme_flag_env_and_depth_select_the_styles() {
    let run = |args: &[&str], env: &[(&str, &str)]| {
        let mut all = vec!["--highlight", "always"];
        all.extend_from_slice(args);
        all.push("needle");
        let out = sect(&all, env);
        assert!(out.status.success(), "{args:?} {:?}", out.stderr);
        (out.stdout, String::from_utf8(out.stderr).unwrap())
    };
    let info = |name, depth| Theme::variant(name, depth).unwrap().style(Class::LogInfo);
    let hit = |name, depth| Theme::variant(name, depth).unwrap().hit();

    // The default: sect, dark when nothing tells the background. TERM=xterm: 16.
    let (out, _) = run(&[], &[]);
    assert!(out.starts_with(info("sect-dark", Depth::Ansi16)));
    assert!(contains(&out, hit("sect-dark", Depth::Ansi16)));
    // COLORTERM, TERM and --color-depth.
    let (out, _) = run(&[], &[("COLORTERM", "truecolor")]);
    assert!(out.starts_with(info("sect-dark", Depth::True)));
    let (out, _) = run(&[], &[("WT_SESSION", "1")]);
    assert!(out.starts_with(info("sect-dark", Depth::True)));
    let (out, _) = run(&[], &[("TERM", "xterm-256color")]);
    assert!(out.starts_with(info("sect-dark", Depth::Ansi256)));
    let (out, _) = run(&["--color-depth", "24"], &[("TERM", "xterm-256color")]);
    assert!(out.starts_with(info("sect-dark", Depth::True)));
    let (out, _) = run(&["--color-depth=16"], &[("COLORTERM", "24bit")]);
    assert!(out.starts_with(info("sect-dark", Depth::Ansi16)));
    // SECT_THEME, and the flag wins.
    let truecolor = ("COLORTERM", "truecolor");
    let (out, _) = run(&[], &[truecolor, ("SECT_THEME", "nord")]);
    assert!(out.starts_with(info("nord", Depth::True)));
    let (out, _) = run(
        &["--theme", "dracula"],
        &[truecolor, ("SECT_THEME", "nord")],
    );
    assert!(out.starts_with(info("dracula", Depth::True)));
    // A family name in a pipe: COLORFGBG, else dark.
    let (out, _) = run(&["--theme", "gruvbox"], &[truecolor, ("COLORFGBG", "0;15")]);
    assert!(out.starts_with(info("gruvbox-light", Depth::True)));
    let (out, _) = run(&["--theme", "gruvbox"], &[truecolor, ("COLORFGBG", "15;0")]);
    assert!(out.starts_with(info("gruvbox-dark", Depth::True)));
    let (out, _) = run(&["--theme", "solarized"], &[truecolor]);
    assert!(out.starts_with(info("solarized-dark", Depth::True)));
    // A variant ignores COLORFGBG.
    let (out, _) = run(
        &["--theme", "sect-dark"],
        &[truecolor, ("COLORFGBG", "0;15")],
    );
    assert!(out.starts_with(info("sect-dark", Depth::True)));
    // An unknown SECT_THEME gives a warning and the default theme.
    let (out, err) = run(&[], &[truecolor, ("SECT_THEME", "monokai")]);
    assert!(out.starts_with(info("sect-dark", Depth::True)));
    assert!(
        err.contains("unknown theme 'monokai' in SECT_THEME"),
        "{err}"
    );
    // No warning when highlighting is off.
    let out = sect(
        &["--color", "never", "needle"],
        &[("SECT_THEME", "monokai")],
    );
    assert!(out.stderr.is_empty());
    assert_eq!(out.stdout, b"INFO 192.0.2.1 needle\n");
}

#[test]
fn diagnostics_escape_control_characters_in_theme_and_color_options() {
    for flag in ["--syntax", "--highlight", "--color-depth", "--theme"] {
        let out = sect(&[flag, "first\nsecond\x1b\u{9b}", "needle"], &[]);
        assert_eq!(out.status.code(), Some(2), "{flag}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.contains(r"first\x0asecond\x1b\u{9b}"),
            "{flag}: {err:?}"
        );
        assert_eq!(err.lines().count(), 2, "{flag}: {err:?}");
    }
    let out = sect(
        &["--highlight", "always", "needle"],
        &[("SECT_THEME", "first\nsecond\x1b\u{9b}")],
    );
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains(r"first\x0asecond\x1b\u{9b}"), "{err:?}");
    assert_eq!(err.lines().count(), 1, "{err:?}");
}

/// Run `sect` in a new session with a PTY as its controlling terminal.
/// `stdout` is "pty" or "pipe". `answer` is "light", "dark", "da1" (only the
/// DA1 answer) or "none". With `background`, a job-control shell starts
/// `sect` as a background job. Return the bytes on the terminal, the bytes
/// on the stdout pipe, and the time.
const PTY_HELPER: &str = r#"
import json, os, pty, select, signal, sys, time

cfg = json.loads(sys.argv[1])
env = dict(os.environ)
for key in ["NO_COLOR", "SECT_THEME", "COLORFGBG", "COLORTERM", "WT_SESSION"]:
    env.pop(key, None)
env.update(cfg["env"])
argv = cfg["argv"]
if cfg["background"]:
    argv = ["/bin/sh", "-c", 'set -m; "$@" & wait $!; echo "rc=$?"', "sh"] + argv
read_end, write_end = os.pipe()
start = time.monotonic()
pid, master = pty.fork()
if pid == 0:
    os.close(read_end)
    if cfg["stdout"] == "pipe":
        os.dup2(write_end, 1)
    os.close(write_end)
    os.execve(argv[0], argv, env)
os.close(write_end)
replies = {
    "light": b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[?62;22c",
    "dark": b"\x1b]11;rgb:0000/0000/0000\x1b\\\x1b[?62;22c",
    "da1": b"\x1b[?62;22c",
    "none": b"",
}
reply = replies[cfg["answer"]]
tty, piped = bytearray(), bytearray()
answered = False
status = None
deadline = start + 10
open_fds = [master, read_end]
while (open_fds or status is None) and time.monotonic() < deadline:
    ready = select.select(open_fds, [], [], 0.05)[0] if open_fds else time.sleep(0.005) or []
    for fd in ready:
        try:
            chunk = os.read(fd, 65536)
        except OSError:
            chunk = b""
        if not chunk:
            open_fds.remove(fd)
            continue
        (tty if fd == master else piped).extend(chunk)
        if fd == master and not answered and b"\x1b]11;?" in tty:
            answered = True
            if reply:
                os.write(master, reply)
    if status is None:
        done, code = os.waitpid(pid, os.WNOHANG)
        if done:
            status = code
            elapsed = time.monotonic() - start
if status is None:
    os.kill(pid, signal.SIGKILL)
    os.waitpid(pid, 0)
    elapsed = -1.0
print(json.dumps({
    "tty": tty.hex(),
    "stdout": piped.hex(),
    "status": os.waitstatus_to_exitcode(status) if status is not None else None,
    "elapsed": elapsed,
}))
"#;

struct PtyRun {
    tty: Vec<u8>,
    stdout: Vec<u8>,
    status: Option<i64>,
    elapsed: f64,
}

impl PtyRun {
    fn queried(&self) -> bool {
        contains(&self.tty, b"\x1b]11;?")
    }

    /// The output of `sect`, from the pipe or from the terminal. On the
    /// terminal, the query (OSC 11 and DA1) comes one time, before the output.
    fn output(&self) -> &[u8] {
        if !self.stdout.is_empty() {
            return &self.stdout;
        }
        let Some(rest) = self.tty.strip_prefix(b"\x1b]11;?") else {
            assert!(!self.queried(), "{self:?}");
            return &self.tty;
        };
        let at = rest.windows(3).position(|w| w == b"\x1b[c").unwrap() + 3;
        assert!(!contains(&rest[at..], b"]11;"), "{self:?}");
        &rest[at..]
    }
}

/// A new input file for each call: parallel tests and test processes must
/// not truncate a file that a running `sect` reads.
fn input_file() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("highlight_themes");
    fs::create_dir_all(&dir).unwrap();
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("input-{}-{n}.log", std::process::id()));
    fs::write(&path, b"INFO 192.0.2.1 needle\n").unwrap();
    path
}

fn pty_run(
    args: &[&str],
    env: &[(&str, &str)],
    stdout: &str,
    answer: &str,
    background: bool,
) -> PtyRun {
    let input = input_file();
    let mut argv = vec![env!("CARGO_BIN_EXE_sect").to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    argv.push("needle".into());
    argv.push(input.to_str().unwrap().into());
    let env: serde_json::Map<String, serde_json::Value> = env
        .iter()
        .map(|(k, v)| ((*k).to_string(), serde_json::Value::from(*v)))
        .collect();
    let cfg = serde_json::json!({
        "argv": argv,
        "env": env,
        "stdout": stdout,
        "answer": answer,
        "background": background,
    });
    let out = Command::new("python3")
        .args(["-c", PTY_HELPER, &cfg.to_string()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "pty helper failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let hex = |key: &str| {
        let text = result[key].as_str().unwrap();
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect::<Vec<u8>>()
    };
    PtyRun {
        tty: hex("tty"),
        stdout: hex("stdout"),
        status: result["status"].as_i64(),
        elapsed: result["elapsed"].as_f64().unwrap(),
    }
}

const TRUECOLOR: (&str, &str) = ("COLORTERM", "truecolor");
const XTERM: (&str, &str) = ("TERM", "xterm-256color");

fn info(name: &str) -> &'static [u8] {
    Theme::variant(name, Depth::True)
        .unwrap()
        .style(Class::LogInfo)
}

#[test]
fn query_selects_the_variant_of_a_family() {
    let env = [XTERM, TRUECOLOR];
    let light = pty_run(&[], &env, "pty", "light", false);
    assert_eq!(light.status, Some(0));
    assert!(light.queried());
    assert!(light.output().starts_with(info("sect-light")), "{light:?}");
    let dark = pty_run(&["--theme", "gruvbox"], &env, "pty", "dark", false);
    assert!(dark.queried());
    assert!(dark.output().starts_with(info("gruvbox-dark")));
    let env = [XTERM, TRUECOLOR, ("SECT_THEME", "solarized")];
    let light = pty_run(&[], &env, "pty", "light", false);
    assert!(light.queried());
    assert!(light.output().starts_with(info("solarized-light")));
    // The terminal answers DA1 only: no OSC 11 support. Use COLORFGBG.
    let env = [XTERM, TRUECOLOR, ("COLORFGBG", "0;15")];
    let unsupported = pty_run(&[], &env, "pty", "da1", false);
    assert!(unsupported.queried());
    assert!(unsupported.output().starts_with(info("sect-light")));
}

#[test]
fn query_has_a_time_limit() {
    let silent = pty_run(&[], &[XTERM, TRUECOLOR], "pty", "none", false);
    assert_eq!(silent.status, Some(0));
    assert!(silent.queried());
    assert!(silent.output().starts_with(info("sect-dark")));
    // The query waits at most 100 ms. Allow time for a busy machine.
    assert!(silent.elapsed < 1.0, "{}", silent.elapsed);
}

#[test]
fn no_query_without_a_terminal_a_family_or_a_capable_term() {
    let env = [XTERM, TRUECOLOR];
    // Stdout is a pipe; stdin and stderr are the terminal.
    let piped = pty_run(&["--highlight", "always"], &env, "pipe", "light", false);
    assert_eq!(piped.status, Some(0));
    assert!(!piped.queried(), "{piped:?}");
    assert!(piped.stdout.starts_with(info("sect-dark")));
    // A variant name.
    for args in [&["--theme", "sect-light"][..], &["--theme", "nord"]] {
        let named = pty_run(args, &env, "pty", "dark", false);
        assert_eq!(named.status, Some(0));
        assert!(!named.queried(), "{args:?}");
        assert!(named.output().starts_with(info(args[1])));
    }
    let env = [XTERM, TRUECOLOR, ("SECT_THEME", "gruvbox-light")];
    let named = pty_run(&[], &env, "pty", "dark", false);
    assert!(!named.queried());
    assert!(named.output().starts_with(info("gruvbox-light")));
    // TERM=dumb: highlighting only with --highlight always, and no query.
    let env = [("TERM", "dumb"), TRUECOLOR];
    let dumb = pty_run(&["--highlight", "always"], &env, "pty", "light", false);
    assert_eq!(dumb.status, Some(0));
    assert!(!dumb.queried());
    assert!(dumb.output().starts_with(info("sect-dark")));
    // Highlighting is off: no query.
    for args in [
        &["--highlight", "never"][..],
        &["--color", "never"],
        &["-c"],
    ] {
        let off = pty_run(args, &[XTERM, TRUECOLOR], "pty", "light", false);
        assert_eq!(off.status, Some(0));
        assert!(!off.queried(), "{args:?}");
    }
}

#[test]
fn background_job_is_not_stopped() {
    let job = pty_run(&[], &[XTERM, TRUECOLOR], "pty", "light", true);
    assert_eq!(job.status, Some(0), "{job:?}");
    let text = String::from_utf8_lossy(&job.tty).into_owned();
    assert!(text.contains("rc=0"), "{text:?}");
    assert!(!job.queried(), "{text:?}");
    assert!(text.contains("needle"), "{text:?}");
}

impl std::fmt::Debug for PtyRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PtyRun")
            .field("tty", &String::from_utf8_lossy(&self.tty))
            .field("stdout", &String::from_utf8_lossy(&self.stdout))
            .field("status", &self.status)
            .field("elapsed", &self.elapsed)
            .finish()
    }
}

/// Render a long line with many small spans and hits. The theme adds a
/// fixed number of bytes for each style change, so the work is linear.
#[test]
fn rendering_with_each_theme_is_linear() {
    use sect_cli::highlight::{Span, write_escapes};

    fn render(theme: &Theme, units: usize) -> (usize, std::time::Duration) {
        let line = b"ab \"x\" 1 ".repeat(units);
        let mut spans = Vec::new();
        let mut hits = Vec::new();
        for i in 0..units {
            let at = i * 9;
            spans.push(Span::new(at, at + 2, CLASSES[i % CLASSES.len()]));
            spans.push(Span::new(at + 3, at + 6, Class::String));
            if i % 3 == 0 {
                hits.push(at + 1..at + 4);
            }
        }
        let mut out = Vec::with_capacity(line.len() * 12);
        let start = std::time::Instant::now();
        write_escapes(&mut out, &line, &spans, &hits, theme).unwrap();
        let elapsed = start.elapsed();
        // At most one style and one reset for each span or hit edge.
        let edges = 2 * (spans.len() + hits.len()) + 1;
        assert!(
            out.len() <= line.len() + edges * (48 + 4),
            "{}",
            theme.name()
        );
        (out.len(), elapsed)
    }

    for name in VARIANTS {
        for depth in Depth::ALL {
            let theme = Theme::variant(name, depth).unwrap();
            let (small, _) = render(theme, 8_700);
            let (large, _) = render(theme, 69_600);
            // The line ends with one reset (4 bytes) at each size.
            assert_eq!(large - 4, (small - 4) * 8, "{name} {depth:?}");
        }
    }
    // A time ratio on the slowest form: 8 times the input in less than
    // 32 times the time (the best of three runs).
    let theme = Theme::variant("sect-dark", Depth::True).unwrap();
    let best = |units| (0..3).map(|_| render(theme, units).1).min().unwrap();
    let (small, large) = (best(20_000), best(160_000));
    assert!(large < small * 32, "{small:?} {large:?}");
}
