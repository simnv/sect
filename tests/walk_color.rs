//! Integration tests for issue 02: `-r`, `-g`, `-l`, `--color`, `NO_COLOR`,
//! `.gitignore`, hidden files, binary skip, sorted order and directory errors.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Tree {
        let dir = std::env::temp_dir().join(format!("sect-walk-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tree(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn file(&self, rel: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, data).unwrap();
        path
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_sect(args: &[&str], cwd: Option<&Path>, env_pairs: &[(&str, Option<&str>)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sect"));
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    for (k, v) in env_pairs {
        match v {
            Some(val) => {
                cmd.env(k, val);
            }
            None => {
                cmd.env_remove(k);
            }
        }
    }
    cmd.output().unwrap()
}

fn run_sect_stdin(args: &[&str], stdin: &[u8], env_pairs: &[(&str, Option<&str>)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sect"));
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env_pairs {
        match v {
            Some(val) => {
                cmd.env(k, val);
            }
            None => {
                cmd.env_remove(k);
            }
        }
    }
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(&data);
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    out
}

fn check(out: &Output, expected_stdout: &[u8], code: i32) {
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(expected_stdout),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, expected_stdout);
    assert_eq!(
        out.status.code(),
        Some(code),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn recursive_walk_respects_gitignore_hidden_binary_and_sort_order() {
    let t = Tree::new("walk-core");
    // Standalone .gitignore (no .git dir required).
    t.file(".gitignore", b"ignored.cfg\nignored_dir/\n");
    t.file("z.cfg", b"hit z\n child z\n");
    t.file("a.cfg", b"hit a\n child a\n");
    t.file("sub/b.cfg", b"hit b\n");
    t.file("sub/a.cfg", b"hit sub-a\n");
    t.file("ignored.cfg", b"hit ignored\n");
    t.file("ignored_dir/in.cfg", b"hit ignored dir\n");
    t.file(".hidden.cfg", b"hit hidden file\n");
    t.file(".hidden_dir/in.cfg", b"hit hidden dir\n");
    // Binary: NUL byte inside the first 8 KiB.
    t.file("bin.cfg", b"hit bin\0rest\n");
    // NUL byte AFTER the first 8 KiB: NOT binary (line 2 starts at column 0).
    let mut late_nul = b"hit late\n".to_vec();
    late_nul.resize(8 * 1024, b'x');
    late_nul.push(0);
    late_nul.push(b'\n');
    t.file("late_nul.cfg", &late_nul);
    // UTF-16 LE BOM with NUL bytes: NOT skipped as binary.
    t.file("utf16le.cfg", b"\xFF\xFEh\0i\0t\0\n\0");
    // UTF-16 BE BOM with NUL bytes: NOT skipped as binary.
    t.file("utf16be.cfg", b"\xFE\xFF\0h\0i\0t\0\n");

    let sep = std::path::MAIN_SEPARATOR;
    let out = run_sect(
        &["-r", "-l", "hit"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    // Sorted path order (Path::cmp): UTF-16 BOM files are NOT skipped as binary
    // and are decoded automatically, so "hit" matches them too.
    let want_l = format!(
        "a.cfg\nlate_nul.cfg\nsub{sep}a.cfg\nsub{sep}b.cfg\nutf16be.cfg\nutf16le.cfg\nz.cfg\n"
    );
    check(&out, want_l.as_bytes(), 0);

    // Verify UTF-16 BOM files matched (count 1) while bin.cfg was skipped.
    let out = run_sect(
        &["-r", "-c", "hit"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    let want_c = format!(
        "a.cfg:1\nlate_nul.cfg:1\nsub{sep}a.cfg:1\nsub{sep}b.cfg:1\nutf16be.cfg:1\nutf16le.cfg:1\nz.cfg:1\n"
    );
    check(&out, want_c.as_bytes(), 0);

    // Verify full headered output with -r (sorted order, empty line between files).
    let out = run_sect(&["-r", "hit"], Some(t.path()), &[("NO_COLOR", Some("1"))]);
    let want = format!(
        "==> a.cfg <==\nhit a\n child a\n\n\
         ==> late_nul.cfg <==\nhit late\n\n\
         ==> sub{sep}a.cfg <==\nhit sub-a\n\n\
         ==> sub{sep}b.cfg <==\nhit b\n\n\
         ==> utf16be.cfg <==\nhit\n\n\
         ==> utf16le.cfg <==\nhit\n\n\
         ==> z.cfg <==\nhit z\n child z\n"
    );
    check(&out, want.as_bytes(), 0);
}

#[test]
fn recursive_walk_inside_git_repo_and_nested_gitignore() {
    let t = Tree::new("git-repo");
    fs::create_dir_all(t.path().join(".git")).unwrap();
    t.file(".gitignore", b"*.tmp\n");
    t.file("root.cfg", b"hit root\n");
    t.file("skip.tmp", b"hit tmp\n");
    t.file("sub/.gitignore", b"local.cfg\n");
    t.file("sub/keep.cfg", b"hit keep\n");
    t.file("sub/local.cfg", b"hit local\n");

    let out = run_sect(
        &["-r", "-l", "hit", "."],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    let sep = std::path::MAIN_SEPARATOR;
    let want = format!(".{sep}root.cfg\n.{sep}sub{sep}keep.cfg\n");
    check(&out, want.as_bytes(), 0);
}

#[test]
fn recursive_globs_include_and_exclude() {
    let t = Tree::new("globs");
    t.file("a.cfg", b"hit\n");
    t.file("b.txt", b"hit\n");
    t.file("skip.cfg", b"hit\n");
    t.file("sub/c.cfg", b"hit\n");
    t.file("sub/d.yaml", b"hit\n");
    t.file("vendor/e.cfg", b"hit\n");

    let sep = std::path::MAIN_SEPARATOR;
    // Include only *.cfg and *.yaml, exclude skip.cfg and vendor/.
    let out = run_sect(
        &[
            "-r",
            "-l",
            "-g",
            "*.cfg",
            "--glob=*.yaml",
            "-g",
            "!skip.cfg",
            "-g",
            "!vendor/",
            "hit",
        ],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        format!("a.cfg\nsub{sep}c.cfg\nsub{sep}d.yaml\n").as_bytes(),
        0,
    );

    // Exclude-only glob keeps all non-matching extensions.
    let out = run_sect(
        &["-r", "-l", "-g", "!*.cfg", "-g", "!vendor/", "hit"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, format!("b.txt\nsub{sep}d.yaml\n").as_bytes(), 0);
}

#[test]
fn globs_do_not_bring_back_hidden_or_ignored_files() {
    // Final review M8: a positive glob was a walker override, which wins
    // over the hidden and ignore rules.
    let t = Tree::new("glob-hidden");
    t.file(".gitignore", b"ignored.yml\n");
    t.file("a.yml", b"v: Hit\n");
    t.file(".hidden.yml", b"v: Hit\n");
    t.file("ignored.yml", b"v: Hit\n");
    t.file(".dir/b.yml", b"v: Hit\n");
    for format in [None, Some("text"), Some("yaml")] {
        let mut args = vec!["-r", "-l", "-g", "*.yml"];
        if let Some(f) = format {
            args.extend(["-f", f]);
        }
        args.push("Hit");
        let out = run_sect(&args, Some(t.path()), &[("NO_COLOR", Some("1"))]);
        check(&out, b"a.yml\n", 0);
    }
    // An exclude glob still prunes a directory.
    t.file("sub/c.yml", b"v: Hit\n");
    let out = run_sect(
        &["-r", "-l", "-g", "*.yml", "-g", "!sub/", "Hit"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, b"a.yml\n", 0);
}

#[test]
fn recursive_single_file_dir_still_prints_headers_unless_no_filename() {
    let t = Tree::new("single-dir-file");
    t.file("only.cfg", b"router bgp 1\n neighbor 1.1.1.1\n");

    let out = run_sect(
        &["-r", "router"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        b"==> only.cfg <==\nrouter bgp 1\n neighbor 1.1.1.1\n",
        0,
    );

    let out = run_sect(
        &["-r", "--no-filename", "router"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, b"router bgp 1\n neighbor 1.1.1.1\n", 0);
}

#[test]
fn directory_without_recursive_errors_and_continues_other_operands() {
    let t = Tree::new("dir-no-r");
    let sub = t.path().join("subdir");
    fs::create_dir_all(&sub).unwrap();
    let f1 = t.file("first.cfg", b"hit 1\n");
    let f2 = t.file("second.cfg", b"hit 2\n");

    let sub_s = sub.to_string_lossy();
    let f1_s = f1.to_string_lossy();
    let f2_s = f2.to_string_lossy();

    let out = run_sect(
        &["hit", &f1_s, &sub_s, &f2_s],
        None,
        &[("NO_COLOR", Some("1"))],
    );
    let want = format!("==> {f1_s} <==\nhit 1\n\n==> {f2_s} <==\nhit 2\n");
    check(&out, want.as_bytes(), 2);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err, format!("sect: {sub_s}: is a directory\n"));
}

#[test]
fn files_with_matches_stops_reading_at_first_selection() {
    // Default mode: stdin stays open after the first matching line; sect must
    // print `(standard input)` and exit 0 immediately without waiting for EOF.
    for args in [
        &["-l", "needle"][..],
        &["-l", "-p", "needle"],
        &["-l", "-t", "needle"],
        &["-l", "-v", "absent"],
        &["-l", "--include", "needle"],
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"parent\n needle\n").unwrap();
        stdin.flush().unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "sect {args:?} did not stop reading at first selection"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        assert_eq!(status.code(), Some(0), "args: {args:?}");
        assert_eq!(out.stdout, b"(standard input)\n", "args: {args:?}");
    }
}

#[test]
fn files_with_matches_across_multiple_files_and_errors() {
    let t = Tree::new("l-multi");
    let a = t.file("a.txt", b"match 1\nmatch 2\n");
    let b = t.file("b.txt", b"none\n");
    let c = t.file("c.txt", b"match 3\n");
    let missing = t.path().join("missing.txt");

    let a_s = a.to_string_lossy();
    let b_s = b.to_string_lossy();
    let c_s = c.to_string_lossy();
    let m_s = missing.to_string_lossy();

    let out = run_sect(&["-l", "match", &a_s, &b_s, &c_s], None, &[]);
    check(&out, format!("{a_s}\n{c_s}\n").as_bytes(), 0);

    let out = run_sect(&["-l", "match", &a_s, &m_s, &c_s], None, &[]);
    check(&out, format!("{a_s}\n{c_s}\n").as_bytes(), 2);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!("sect: {m_s}:")),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn color_always_highlights_matches_and_bolds_headers() {
    let t = Tree::new("color-always");
    let a = t.file("a.txt", b"router bgp 65001\r\n neighbor 10.0.0.1\r\n");
    let b = t.file("b.txt", b"other\nrouter bgp 65002 bgp\n");
    let a_s = a.to_string_lossy();
    let b_s = b.to_string_lossy();

    // Even when piped AND NO_COLOR=1, `--color always` emits ANSI codes.
    let out = run_sect(
        &["--color=always", "bgp", &a_s, &b_s],
        None,
        &[("NO_COLOR", Some("1"))],
    );
    let want = format!(
        "\x1b[1m==> {a_s} <==\x1b[0m\n\
         router \x1b[1;31mbgp\x1b[0m 65001\r\n\
         \x20neighbor 10.0.0.1\r\n\n\
         \x1b[1m==> {b_s} <==\x1b[0m\n\
         router \x1b[1;31mbgp\x1b[0m 65002 \x1b[1;31mbgp\x1b[0m\n"
    );
    check(&out, want.as_bytes(), 0);

    // With -p, the parent header is plain and the matching child span is bold red.
    let out = run_sect_stdin(
        &["--color", "always", "-p", "-n", "child"],
        b"parent\n my child here\n",
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, b"1-parent\n2: my \x1b[1;31mchild\x1b[0m here\n", 0);

    // With --include only (no section pattern), --include matches are highlighted.
    let out = run_sect_stdin(
        &["--colour=always", "--include", "bar"],
        b"foo bar\nbaz\n",
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, b"foo \x1b[1;31mbar\x1b[0m\n", 0);

    // Piped with --color auto and NO_COLOR unset emits no color at all.
    let out = run_sect(
        &["--color=auto", "bgp", &a_s, &b_s],
        None,
        &[("NO_COLOR", None)],
    );
    let plain = format!(
        "==> {a_s} <==\nrouter bgp 65001\r\n neighbor 10.0.0.1\r\n\n\
         ==> {b_s} <==\nrouter bgp 65002 bgp\n"
    );
    check(&out, plain.as_bytes(), 0);
}

#[cfg(unix)]
#[test]
fn color_auto_and_no_color_on_a_real_pty() {
    // Use Python's stdlib `pty` to attach stdout to a real terminal.
    let bin = env!("CARGO_BIN_EXE_sect");
    let script = r#"
import os, pty, select, subprocess, sys

bin_path = sys.argv[1]
mode = sys.argv[2]
env = os.environ.copy()
env["TERM"] = "xterm-256color"
env.pop("NO_COLOR", None)
args = [bin_path]
if mode == "auto":
    pass
elif mode == "no_color_1":
    env["NO_COLOR"] = "1"
elif mode == "no_color_empty":
    env["NO_COLOR"] = ""
elif mode == "never":
    args += ["--color=never", "--highlight=always"]
elif mode == "legacy":
    args += ["--highlight=never"]
elif mode == "dumb":
    env["TERM"] = "dumb"
elif mode == "forced":
    env["NO_COLOR"] = "1"
    env["TERM"] = "dumb"
    args += ["--highlight=always"]
args += ["bgp"]

master, slave = pty.openpty()
proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=slave, stderr=subprocess.PIPE, env=env)
os.close(slave)
proc.stdin.write(b"router bgp 65001\n")
proc.stdin.close()
out = bytearray()
while True:
    r, _, _ = select.select([master], [], [], 2.0)
    if not r:
        break
    try:
        chunk = os.read(master, 4096)
    except OSError:
        break
    if not chunk:
        break
    out.extend(chunk)
os.close(master)
proc.wait(timeout=5)
sys.stdout.buffer.write(out)
"#;

    let run_pty = |mode: &str| -> Vec<u8> {
        let out = Command::new("python3")
            .args(["-c", script, bin, mode])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "pty helper failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };

    let auto_out = run_pty("auto");
    assert!(
        auto_out.contains(&0x1b),
        "expected ANSI color on PTY with --color auto: {auto_out:?}"
    );

    let empty_no_color_out = run_pty("no_color_empty");
    assert!(
        empty_no_color_out.contains(&0x1b),
        "expected ANSI color on PTY with empty NO_COLOR: {empty_no_color_out:?}"
    );

    let no_color_out = run_pty("no_color_1");
    assert!(
        !no_color_out.contains(&0x1b),
        "expected NO ANSI color on PTY with NO_COLOR=1: {no_color_out:?}"
    );

    let legacy_out = run_pty("legacy");
    assert_eq!(legacy_out, b"router \x1b[1;31mbgp\x1b[0m 65001\r\n");
    assert_ne!(auto_out, legacy_out);
    assert!(!run_pty("dumb").contains(&0x1b));
    assert!(run_pty("forced").contains(&0x1b));

    let never_out = run_pty("never");
    assert!(
        !never_out.contains(&0x1b),
        "expected NO ANSI color on PTY with --color=never: {never_out:?}"
    );
}

#[test]
fn recursive_mixed_operands_preserve_operand_order_and_handle_stdin() {
    let t = Tree::new("mixed");
    t.file("dir/b.cfg", b"hit b\n");
    t.file("dir/a.cfg", b"hit a\n");
    let explicit = t.file("explicit.cfg", b"hit exp\n");
    let dir = t.path().join("dir");
    let exp_s = explicit.to_string_lossy();
    let dir_s = dir.to_string_lossy();
    let sep = std::path::MAIN_SEPARATOR;

    let out = run_sect_stdin(
        &["-r", "-l", "hit", &exp_s, "-", &dir_s],
        b"hit stdin\n",
        &[("NO_COLOR", Some("1"))],
    );
    let want = format!("{exp_s}\n(standard input)\n{dir_s}{sep}a.cfg\n{dir_s}{sep}b.cfg\n");
    check(&out, want.as_bytes(), 0);
}

#[test]
fn files_with_matches_continues_when_exclude_drops_first_section() {
    let t = Tree::new("l-exclude");
    let f = t.file("a.txt", b"hit drop\n child drop\nhit keep\n");
    let f_s = f.to_string_lossy();

    let out = run_sect(
        &["-l", "-e", "hit", "--exclude", "drop", &f_s],
        None,
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, format!("{f_s}\n").as_bytes(), 0);
}

#[test]
fn recursive_empty_or_all_binary_dir_exits_1() {
    let t = Tree::new("all-bin");
    t.file("only.bin", b"hit\0binary\n");
    let out = run_sect(&["-r", "hit"], Some(t.path()), &[("NO_COLOR", Some("1"))]);
    check(&out, b"", 1);
}

fn utf16_bytes(text: &str, little_endian: bool, with_bom: bool) -> Vec<u8> {
    let bom = with_bom.then_some(0xfeffu16);
    bom.into_iter()
        .chain(text.encode_utf16())
        .flat_map(|unit| {
            if little_endian {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            }
        })
        .collect()
}

#[test]
fn recursive_walk_and_files_with_matches_with_utf16_and_named_encodings() {
    // BOM-less UTF-16LE files contain NUL bytes in the first 8 KiB, yet must
    // NOT be skipped as binary when `--encoding=utf-16le` is specified.
    let t = Tree::new("walk-utf16-nobom");
    t.file("a.cfg", &utf16_bytes("маршрут 1\n порт 1\n", true, false));
    t.file("b.cfg", &utf16_bytes("other\n", true, false));
    t.file("sub/c.cfg", &utf16_bytes("маршрут 2\n", true, false));
    let sep = std::path::MAIN_SEPARATOR;

    let out = run_sect(
        &["-r", "-l", "--encoding=utf-16le", "маршрут"],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, format!("a.cfg\nsub{sep}c.cfg\n").as_bytes(), 0);

    // Same directory with `--output-encoding=utf-16le` encodes `-l` filenames.
    let out = run_sect(
        &[
            "-r",
            "-l",
            "--encoding=utf-16le",
            "--output-encoding=utf-16le",
            "маршрут",
        ],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        &utf16_bytes(&format!("a.cfg\nsub{sep}c.cfg\n"), true, true),
        0,
    );

    // No match with `-r -l --output-encoding=utf-16le` emits no BOM and exits 1.
    let out = run_sect(
        &[
            "-r",
            "-l",
            "--encoding=utf-16le",
            "--output-encoding=utf-16le",
            "absent",
        ],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(&out, b"", 1);

    // Legacy `--encoding=cp1251`: decodes cp1251 files and still skips binary files.
    let t2 = Tree::new("walk-cp1251");
    // "Привет\n" in windows-1251
    t2.file("a.txt", b"\xcf\xf0\xe8\xe2\xe5\xf2\n \xe4\xe0\n");
    t2.file("bin.txt", b"\xcf\xf0\xe8\xe2\xe5\xf2\0bin\n");
    let out = run_sect(
        &[
            "-r",
            "--encoding=cp1251",
            "--output-encoding=same",
            "Привет",
        ],
        Some(t2.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        b"==> a.txt <==\n\xcf\xf0\xe8\xe2\xe5\xf2\n \xe4\xe0\n",
        0,
    );
}

#[test]
fn files_with_matches_stops_early_on_decoded_utf16_stream() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["-l", "маршрут"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(&utf16_bytes("маршрут 1\n", true, true))
        .unwrap();
    stdin.flush().unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "sect -l did not stop early on decoded UTF-16 stdin"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert_eq!(status.code(), Some(0));
    assert_eq!(out.stdout, b"(standard input)\n");
}

#[test]
fn color_and_headers_pass_through_output_encoding() {
    let t = Tree::new("color-output-enc");
    // CP1251 file: "Привет мир\n"
    let cp = t.file("a.txt", b"\xcf\xf0\xe8\xe2\xe5\xf2 \xec\xe8\xf0\n");
    let cp_s = cp.to_string_lossy();

    // 1. `--color=always` + `--encoding=cp1251` + `--output-encoding=same` (single file).
    let out = run_sect(
        &[
            "--color=always",
            "--encoding=cp1251",
            "--output-encoding=same",
            "Привет",
            &cp_s,
        ],
        None,
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        b"\x1b[1;31m\xcf\xf0\xe8\xe2\xe5\xf2\x1b[0m \xec\xe8\xf0\n",
        0,
    );

    // 2. `-r --color=always --encoding=cp1251 --output-encoding=same` (bold header + bold red match in CP1251).
    let out = run_sect(
        &[
            "-r",
            "--color=always",
            "--encoding=cp1251",
            "--output-encoding=same",
            "Привет",
        ],
        Some(t.path()),
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        b"\x1b[1m==> a.txt <==\x1b[0m\n\x1b[1;31m\xcf\xf0\xe8\xe2\xe5\xf2\x1b[0m \xec\xe8\xf0\n",
        0,
    );

    // 3. `--color=always --output-encoding=utf-16le` across two files:
    // single UTF-16LE BOM, bold headers and bold-red matched spans encoded in UTF-16LE.
    let t2 = Tree::new("color-utf16-out");
    let f1 = t2.file("a.txt", "Привет 1\n".as_bytes());
    let f2 = t2.file("b.txt", "Привет 2\n".as_bytes());
    let f1_s = f1.to_string_lossy();
    let f2_s = f2.to_string_lossy();
    let out = run_sect(
        &[
            "--color=always",
            "--output-encoding=utf-16le",
            "Привет",
            &f1_s,
            &f2_s,
        ],
        None,
        &[("NO_COLOR", Some("1"))],
    );
    let expected_text = format!(
        "\x1b[1m==> {f1_s} <==\x1b[0m\n\x1b[1;31mПривет\x1b[0m 1\n\n\
         \x1b[1m==> {f2_s} <==\x1b[0m\n\x1b[1;31mПривет\x1b[0m 2\n"
    );
    check(&out, &utf16_bytes(&expected_text, true, true), 0);

    // 4. Auto-detected UTF-16LE BOM file with `--color=always --output-encoding=same`.
    let u = t2.file("u.txt", &utf16_bytes("router bgp\n", true, true));
    let u_s = u.to_string_lossy();
    let out = run_sect(
        &["--color=always", "--output-encoding=same", "bgp", &u_s],
        None,
        &[("NO_COLOR", Some("1"))],
    );
    check(
        &out,
        &utf16_bytes("router \x1b[1;31mbgp\x1b[0m\n", true, true),
        0,
    );
}

#[test]
fn recursive_same_preserves_the_first_read_encoding_with_color_and_file_list() {
    let t = Tree::new("walk-color-same");
    t.file("a.bin", b"skipped\0binary\n");
    t.file("b.cfg", &utf16_bytes("other\n", false, true));
    t.file("c.cfg", b"\xef\xbb\xbfrouter");
    t.file("d.cfg", &utf16_bytes("router\n", true, true));
    let env = &[("NO_COLOR", Some("1"))];
    check(
        &run_sect(
            &["-r", "--color=always", "--output-encoding=same", "router"],
            Some(t.path()),
            env,
        ),
        &utf16_bytes(
            "\x1b[1m==> c.cfg <==\x1b[0m\n\x1b[1;31mrouter\x1b[0m\n\n\x1b[1m==> d.cfg <==\x1b[0m\n\x1b[1;31mrouter\x1b[0m\n",
            false,
            true,
        ),
        0,
    );
    check(
        &run_sect(
            &[
                "-r",
                "-l",
                "--color=always",
                "--output-encoding=same",
                "router",
            ],
            Some(t.path()),
            env,
        ),
        &utf16_bytes("c.cfg\nd.cfg\n", false, true),
        0,
    );
}
