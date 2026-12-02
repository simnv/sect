//! Themes, color depth and the light or dark variant (highlighting spec 9).
//! `sect` never queries the terminal (spec 9.3).

#[cfg(unix)]
use std::{fs, path::PathBuf};
use std::{
    io::Write,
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
fn semantic_colors_are_distinct_at_reduced_depths() {
    use Class::*;
    const DISTINCT: [Class; 10] = [
        Negation, StateDown, StateUp, Comment, String, Number, LogError, LogWarn, LogInfo, LogDebug,
    ];
    for name in VARIANTS {
        for depth in [Depth::Ansi16, Depth::Ansi256] {
            let foreground = |style: &[u8]| {
                let mut params = style[2..style.len() - 1].split(|&b| b == b';');
                if depth == Depth::Ansi256 {
                    params.find(|p| *p == b"38").unwrap();
                    assert_eq!(params.next(), Some(&b"5"[..]));
                    params.next().unwrap().to_vec()
                } else {
                    params
                        .find(|p| matches!(p, [b'3' | b'9', b'0'..=b'7']))
                        .unwrap()
                        .to_vec()
                }
            };
            let theme = Theme::variant(name, depth).unwrap();
            let mut used = std::collections::BTreeMap::new();
            for (class, style) in DISTINCT
                .iter()
                .map(|&class| (class.name(), theme.style(class)))
                .chain([("hit", theme.hit())])
            {
                let color = foreground(style);
                assert_eq!(
                    used.insert(color.clone(), class),
                    None,
                    "{name} {depth:?}: {class} shares color {color:?}",
                );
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

#[test]
fn legacy_flag_diagnostics_escape_and_cut_values() {
    let tail = "a".repeat(1_000);
    let value = format!("first\nsecond\x1b\u{9b}{tail}");
    let expected = format!(r"'first\x0asecond\x1b\u{{9b}}{}...'", "a".repeat(103));
    for flag in [
        "-f",
        "-o",
        "--encoding",
        "--output-encoding",
        "--color",
        "--tab-width",
        "--parent",
    ] {
        let arg = format!("{flag}={value}");
        let out = if flag.starts_with("--") {
            sect(&[&arg, "needle"], &[])
        } else {
            sect(&[flag, &value, "needle"], &[])
        };
        assert_eq!(out.status.code(), Some(2), "{flag}");
        let err = String::from_utf8(out.stderr).unwrap();
        let first = err.lines().next().unwrap();
        assert!(first.contains(&expected), "{flag}: {first:?}");
    }
}

#[test]
fn pattern_and_glob_diagnostics_escape_and_cut_values() {
    let tail = "a".repeat(1_000);
    for (flag, prefix, extra) in [
        ("-e", '(', &[][..]),
        ("-e", '(', &["--cisco"]),
        ("--begin", '(', &[]),
        ("--until", '(', &[]),
        ("--include", '(', &[]),
        ("--exclude", '(', &[]),
        ("--glob", '[', &[]),
    ] {
        let value = format!("{prefix}first\nsecond\x1b\u{9b}{tail}");
        let expected = format!(r"{prefix}first\x0asecond\x1b\u{{9b}}{}...", "a".repeat(102));
        let mut args = extra.to_vec();
        args.extend([flag, &value, "needle"]);
        let out = sect(&args, &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(&expected), "{flag}: {err:?}");
        assert!(err.len() < 400, "{flag}: {}", err.len());
    }
}

/// Run `sect` with a file argument in a new session. A PTY is the
/// controlling terminal and stdin, stdout and stderr. Echo is off, so that
/// the terminal shows only the bytes that programs write. Before the shell
/// starts `sect`, the helper types one line on the terminal. After `sect`,
/// the shell writes the exit code, compares the terminal mode with the mode
/// before `sect` (`stty -g`) and reads one line from the terminal. With
/// `background`, a job-control shell starts `sect` as a background job; the
/// test hangs or fails if the system stops the job.
/// Return the bytes on the terminal and the exit code of the shell.
#[cfg(unix)]
const PTY_HELPER: &str = r#"
import json, os, pty, select, signal, sys, termios, time

cfg = json.loads(sys.argv[1])
env = dict(os.environ)
for key in ["NO_COLOR", "SECT_THEME", "COLORFGBG", "COLORTERM", "WT_SESSION"]:
    env.pop(key, None)
env.update(cfg["env"])
# The job notice of the shell goes to /dev/null; sect gets the terminal.
run = 'set -m; exec 3>&2 2>/dev/null; "$@" 2>&3 & wait $!' if cfg["background"] else '"$@"'
script = (
    'before=$(stty -g); ' + run + '; rc=$?; after=$(stty -g); '
    'if [ "$before" = "$after" ]; then mode=same; else mode=changed; fi; '
    'printf "[rc=%s mode=%s]\\n" "$rc" "$mode"; '
    'IFS= read -r line; printf "[next=%s]\\n" "$line"'
)
argv = ["/bin/sh", "-c", script, "sh"] + cfg["argv"]
ready_r, ready_w = os.pipe()
pid, master = pty.fork()
if pid == 0:
    os.close(ready_r)
    attrs = termios.tcgetattr(0)
    attrs[3] &= ~termios.ECHO
    termios.tcsetattr(0, termios.TCSANOW, attrs)
    os.write(ready_w, b"1")
    os.close(ready_w)
    os.execve(argv[0], argv, env)
os.close(ready_w)
os.read(ready_r, 1)
os.close(ready_r)
os.write(master, cfg["typed"].encode() + b"\n")
tty = bytearray()
status = None
deadline = time.monotonic() + 10
open_fds = [master]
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
        tty.extend(chunk)
    if status is None:
        done, code = os.waitpid(pid, os.WNOHANG)
        if done:
            status = code
if status is None:
    os.kill(pid, signal.SIGKILL)
    os.waitpid(pid, 0)
print(json.dumps({
    "tty": tty.hex(),
    "status": os.waitstatus_to_exitcode(status) if status is not None else None,
}))
"#;

/// The line that the helper types on the terminal during the run.
#[cfg(unix)]
const TYPED: &str = "typed by the user";

/// A new input file for each call: parallel tests and test processes must
/// not truncate a file that a running `sect` reads.
#[cfg(unix)]
fn input_file() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("highlight_themes");
    fs::create_dir_all(&dir).unwrap();
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("input-{}-{n}.log", std::process::id()));
    fs::write(&path, b"INFO 192.0.2.1 needle\nWARN 198.51.100.7 needle\n").unwrap();
    path
}

/// The bytes on the terminal and the exit code of the shell.
#[cfg(unix)]
fn pty_run(args: &[&str], env: &[(&str, &str)], background: bool) -> (Vec<u8>, Option<i64>) {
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
        "typed": TYPED,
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
    let text = result["tty"].as_str().unwrap();
    let tty = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    (tty, result["status"].as_i64())
}

/// The output of the same run with stdout in a pipe and `--highlight always`.
#[cfg(unix)]
fn piped_run(args: &[&str], env: &[(&str, &str)]) -> Vec<u8> {
    let input = input_file();
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["--highlight", "always"])
        .args(args)
        .args(["needle".as_ref(), input.as_os_str()])
        .env_remove("NO_COLOR")
        .env_remove("SECT_THEME")
        .env_remove("COLORFGBG")
        .env_remove("COLORTERM")
        .env_remove("WT_SESSION")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{args:?}");
    assert!(
        out.stderr.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

/// On the terminal, there are only the output of `sect` and the lines of
/// the shell: `sect` writes no query and keeps the terminal mode, and the
/// typed line stays for the next reader. Return the output.
#[cfg(unix)]
fn assert_silent(args: &[&str], env: &[(&str, &str)], background: bool) -> Vec<u8> {
    let output = piped_run(args, env);
    let (tty, status) = pty_run(args, env, background);
    let mut expected = Vec::new();
    for &b in &output {
        // The terminal driver changes LF to CR LF (onlcr).
        if b == b'\n' {
            expected.push(b'\r');
        }
        expected.push(b);
    }
    expected.extend_from_slice(format!("[rc=0 mode=same]\r\n[next={TYPED}]\r\n").as_bytes());
    assert_eq!(
        String::from_utf8_lossy(&tty),
        String::from_utf8_lossy(&expected),
        "{args:?} {env:?} background={background}"
    );
    assert_eq!(status, Some(0));
    output
}

const TRUECOLOR: (&str, &str) = ("COLORTERM", "truecolor");
#[cfg(unix)]
const XTERM: (&str, &str) = ("TERM", "xterm-256color");
const LIGHT: (&str, &str) = ("COLORFGBG", "0;15");
#[cfg(unix)]
const DARK: (&str, &str) = ("COLORFGBG", "15;0");

fn info(name: &str) -> &'static [u8] {
    Theme::variant(name, Depth::True)
        .unwrap()
        .style(Class::LogInfo)
}

#[cfg(unix)]
#[test]
fn highlighting_on_a_terminal_writes_and_reads_nothing_else() {
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], &'a str);
    let cases: [Case; 7] = [
        (&[], &[XTERM, TRUECOLOR], "sect-dark"),
        (&[], &[XTERM, TRUECOLOR, LIGHT], "sect-light"),
        (&[], &[XTERM, TRUECOLOR, ("COLORFGBG", "x;y")], "sect-dark"),
        (
            &["--theme", "gruvbox"],
            &[XTERM, TRUECOLOR, DARK],
            "gruvbox-dark",
        ),
        (
            &["--theme", "gruvbox"],
            &[XTERM, TRUECOLOR, LIGHT],
            "gruvbox-light",
        ),
        (&["--theme", "nord"], &[XTERM, TRUECOLOR, LIGHT], "nord"),
        (
            &[],
            &[XTERM, TRUECOLOR, LIGHT, ("SECT_THEME", "solarized")],
            "solarized-light",
        ),
    ];
    for (args, env, theme) in cases {
        let output = assert_silent(args, env, false);
        assert!(output.starts_with(info(theme)), "{args:?} {env:?}");
    }
}

#[cfg(unix)]
#[test]
fn background_job_is_not_stopped_and_writes_only_its_output() {
    let output = assert_silent(&[], &[XTERM, TRUECOLOR, LIGHT], true);
    assert!(output.starts_with(info("sect-light")));
}

#[cfg(unix)]
#[test]
fn no_highlighting_on_a_terminal_writes_and_reads_nothing_else() {
    let env = [XTERM, TRUECOLOR, LIGHT];
    // The later --highlight wins over the --highlight always of the pipe run.
    let output = assert_silent(&["--highlight", "never", "--color", "always"], &env, false);
    assert!(!output.starts_with(info("sect-light")));
    let output = assert_silent(&["-c"], &env, false);
    assert_eq!(output, b"2\n");
}

/// Run with `--highlight always` in a pipe. Return stdout and stderr.
fn highlighted(env: &[(&str, &str)]) -> (Vec<u8>, String) {
    let out = sect(&["--highlight", "always", "needle"], env);
    assert!(out.status.success(), "{env:?} {:?}", out.stderr);
    (out.stdout, String::from_utf8(out.stderr).unwrap())
}

#[test]
fn colorfgbg_selects_light_or_dark() {
    for (value, theme) in [
        ("0;15", "sect-light"),
        ("0;7", "sect-light"),
        ("0;default;11", "sect-light"),
        ("15;0", "sect-dark"),
        ("7;8", "sect-dark"),
        ("15;default;4", "sect-dark"),
        // Values that cannot be parsed: dark.
        ("", "sect-dark"),
        ("15;default", "sect-dark"),
        ("15", "sect-dark"),
        ("0;99", "sect-dark"),
        ("0;+15", "sect-dark"),
        ("light", "sect-dark"),
        ("0;15;", "sect-dark"),
    ] {
        let (out, err) = highlighted(&[TRUECOLOR, ("COLORFGBG", value)]);
        assert!(out.starts_with(info(theme)), "{value:?}");
        assert!(err.is_empty(), "{value:?} {err}");
    }
}

#[test]
fn empty_sect_theme_and_wt_session_are_not_set() {
    let (out, err) = highlighted(&[TRUECOLOR, LIGHT, ("SECT_THEME", "")]);
    assert!(out.starts_with(info("sect-light")));
    assert!(err.is_empty(), "{err}");
    // An empty WT_SESSION does not select 24-bit colors.
    let ansi16 = Theme::variant("sect-dark", Depth::Ansi16).unwrap();
    let (out, _) = highlighted(&[("WT_SESSION", "")]);
    assert!(out.starts_with(ansi16.style(Class::LogInfo)), "{out:?}");
    let ansi256 = Theme::variant("sect-dark", Depth::Ansi256).unwrap();
    let env = [("WT_SESSION", ""), ("TERM", "xterm-256color")];
    let (out, _) = highlighted(&env);
    assert!(out.starts_with(ansi256.style(Class::LogInfo)), "{out:?}");
    let (out, _) = highlighted(&[("WT_SESSION", "1")]);
    assert!(out.starts_with(info("sect-dark")));
}

#[cfg(windows)]
#[test]
fn windows_pipe_does_not_use_the_legacy_console_depth() {
    for (flag, depth) in [
        ("16", Depth::Ansi16),
        ("256", Depth::Ansi256),
        ("24", Depth::True),
    ] {
        let out = sect(
            &["--highlight", "always", "--color-depth", flag, "needle"],
            &[TRUECOLOR],
        );
        assert!(out.status.success());
        let theme = Theme::variant("sect-dark", depth).unwrap();
        assert!(out.stdout.starts_with(theme.style(Class::LogInfo)));
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_sect_theme_gives_one_warning_and_the_default() {
    use std::os::unix::ffi::OsStrExt;

    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["--highlight", "always", "needle"])
        .env_remove("NO_COLOR")
        .env_remove("WT_SESSION")
        .env("TERM", "xterm")
        .env("COLORTERM", "truecolor")
        .env("COLORFGBG", "0;15")
        .env(
            "SECT_THEME",
            std::ffi::OsStr::from_bytes(b"gruvbox\xff\n\x1b[2J"),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"INFO needle\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.starts_with(info("sect-light")));
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(
        err,
        "sect: unknown theme 'gruvbox\\xff\\x0a\\x1b[2J' in SECT_THEME: \
         use --list-themes to see the names\n"
    );
}

#[test]
fn diagnostics_cut_long_values() {
    let long = "a".repeat(1_000);
    let cut = format!("'{}...'", "a".repeat(128));
    for flag in ["--syntax", "--highlight", "--color-depth", "--theme"] {
        let out = sect(&[flag, &long, "needle"], &[]);
        assert_eq!(out.status.code(), Some(2), "{flag}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(&cut), "{flag}: {err:?}");
        assert!(err.len() < 400, "{flag}: {}", err.len());
    }
    let (out, err) = highlighted(&[TRUECOLOR, ("SECT_THEME", &long)]);
    assert!(out.starts_with(info("sect-dark")));
    assert!(err.contains(&cut), "{err:?}");
    assert_eq!(err.lines().count(), 1);
    // A value of exactly 128 bytes stays whole.
    let exact = "b".repeat(128);
    let (_, err) = highlighted(&[TRUECOLOR, ("SECT_THEME", &exact)]);
    assert!(err.contains(&format!("'{exact}'")), "{err:?}");
    // The cut does not split an escape or a character.
    let value = format!("{}\x1b{}", "c".repeat(126), "é".repeat(10));
    let (_, err) = highlighted(&[TRUECOLOR, ("SECT_THEME", &value)]);
    assert!(
        err.contains(&format!("'{}...'", "c".repeat(126))),
        "{err:?}"
    );
    let value = format!("{}é", "d".repeat(127));
    let (_, err) = highlighted(&[TRUECOLOR, ("SECT_THEME", &value)]);
    assert!(
        err.contains(&format!("'{}...'", "d".repeat(127))),
        "{err:?}"
    );
}

/// Render a long line with many small spans and hits. Count writes and bytes.
#[test]
fn rendering_with_each_theme_is_linear() {
    use sect_cli::highlight::{Span, write_escapes};

    #[derive(Default)]
    struct Output {
        bytes: usize,
        writes: usize,
    }

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.writes += 1;
            self.bytes += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn render(theme: &Theme, units: usize) -> Output {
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
        let mut out = Output::default();
        write_escapes(&mut out, &line, &spans, &hits, theme).unwrap();
        // Each edge can write a style, a reset and a segment of the line.
        let edges = 2 * (spans.len() + hits.len()) + 1;
        assert!(
            out.bytes <= line.len() + edges * (48 + 4),
            "{}",
            theme.name()
        );
        assert!(out.writes <= 3 * edges, "{}", theme.name());
        out
    }

    for name in VARIANTS {
        for depth in Depth::ALL {
            let theme = Theme::variant(name, depth).unwrap();
            let small = render(theme, 870);
            let large = render(theme, 6_960);
            // The line ends with one reset (4 bytes) at each size.
            assert_eq!(large.bytes - 4, (small.bytes - 4) * 8, "{name} {depth:?}");
            assert_eq!(large.writes - 1, (small.writes - 1) * 8, "{name} {depth:?}");
        }
    }
}
