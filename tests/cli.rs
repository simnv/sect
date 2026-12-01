//! Binary tests that need files, raw bytes or process behavior (spec 5).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("sect-cli-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn file(&self, name: &str, data: &[u8]) -> String {
        let path = self.0.join(name);
        fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sect_in(bin: &str, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(bin)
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

fn sect(args: &[&str], stdin: &[u8]) -> Output {
    sect_in(env!("CARGO_BIN_EXE_sect"), args, stdin)
}

fn check(out: &Output, stdout: &[u8], code: i32) {
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(stdout),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, stdout);
    assert_eq!(out.status.code(), Some(code));
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn one_file_has_no_header() {
    let d = Dir::new("one");
    let a = d.file("a.txt", b"x\n y\nz\n");
    check(&sect(&["x", &a], b""), b"x\n y\n", 0);
}

#[test]
fn headers_only_for_files_with_a_selection() {
    let d = Dir::new("headers");
    let a = d.file("a.txt", b"x\n y\nz\n");
    let b = d.file("b.txt", b"nothing\n");
    let c = d.file("c.txt", b"q\nx 2\n");
    let want = format!("==> {a} <==\nx\n y\n\n==> {c} <==\nx 2\n");
    check(&sect(&["x", &a, &b, &c], b""), want.as_bytes(), 0);
    check(
        &sect(&["--no-filename", "x", &a, &b, &c], b""),
        b"x\n y\nx 2\n",
        0,
    );
    check(&sect(&["x", &b, &b], b""), b"", 1);
}

#[test]
fn stdin_operand_among_files() {
    let d = Dir::new("stdin");
    let a = d.file("a.txt", b"x 1\n");
    let want = format!("==> {a} <==\nx 1\n\n==> (standard input) <==\nx 2\n");
    check(&sect(&["x", &a, "-"], b"x 2\n"), want.as_bytes(), 0);
    check(&sect(&["x", "-"], b"x 2\n"), b"x 2\n", 0);
}

#[test]
fn count_with_files() {
    let d = Dir::new("count");
    let a = d.file("a.txt", b"x\n x\nx\n");
    let b = d.file("b.txt", b"y\n");
    check(&sect(&["-c", "x", &a], b""), b"2\n", 0);
    let want = format!("{a}:2\n{b}:0\n");
    check(&sect(&["-c", "x", &a, &b], b""), want.as_bytes(), 0);
    check(
        &sect(&["-c", "--no-filename", "x", &b, &a], b""),
        b"0\n2\n",
        0,
    );
    check(
        &sect(&["-c", "x", &b, &b], b""),
        format!("{b}:0\n{b}:0\n").as_bytes(),
        1,
    );
}

#[test]
fn missing_file_and_directory_are_errors_for_that_operand() {
    let d = Dir::new("errors");
    let a = d.file("a.txt", b"x\n");
    let missing = d.0.join("missing.txt").to_string_lossy().into_owned();
    let dir = d.0.to_string_lossy().into_owned();
    let out = sect(&["x", &missing, &a, &dir], b"");
    check(&out, format!("==> {a} <==\nx\n").as_bytes(), 2);
    let err = stderr(&out);
    assert!(
        err.contains(&format!("sect: {missing}: No such file or directory\n")),
        "{err}"
    );
    assert!(
        err.contains(&format!("sect: {dir}: Is a directory\n")),
        "{err}"
    );
    let out = sect(&["x", &missing], b"");
    check(&out, b"", 2);
}

#[test]
fn crlf_stays_and_patterns_do_not_see_cr() {
    let input = b"a\r\n b\r\nc\r\n";
    check(&sect(&["a$"], input), b"a\r\n b\r\n", 0);
    check(&sect(&["-n", "^a$"], input), b"1:a\r\n2- b\r\n", 0);
    check(&sect(&["--include", "b$"], input), b" b\r\n", 0);
    check(&sect(&[r"a\r"], input), b"", 1);
}

#[test]
fn last_line_without_lf() {
    check(&sect(&["a"], b"a\n b"), b"a\n b", 0);
    check(&sect(&["b"], b"a\nb"), b"b", 0);
    check(&sect(&["-v", "a"], b"a\nb"), b"b", 0);
    check(&sect(&["-n", "b"], b"a\nb"), b"2:b", 0);
    check(&sect(&["-c", "b"], b"a\nb"), b"1\n", 0);
    check(&sect(&["b$"], b"a\nb\r"), b"", 1);
}

#[test]
fn file_outputs_are_not_joined_when_a_file_has_no_final_lf() {
    let d = Dir::new("nolf");
    let a = d.file("a.txt", b"x 1");
    let b = d.file("b.txt", b"x 2\n");
    let want = format!("==> {a} <==\nx 1\n\n==> {b} <==\nx 2\n");
    check(&sect(&["x", &a, &b], b""), want.as_bytes(), 0);
    check(
        &sect(&["--no-filename", "x", &a, &b], b""),
        b"x 1\nx 2\n",
        0,
    );
}

#[test]
fn invalid_utf8_input_is_copied_unchanged() {
    let input = b"\xff\xfe head \x80\n \xc3\x28 child\nother\n";
    check(
        &sect(&["head"], input),
        b"\xff\xfe head \x80\n \xc3\x28 child\n",
        0,
    );
    check(&sect(&["child"], input), b" \xc3\x28 child\n", 0);
    check(
        &sect(&[r"(?-u)\x80$"], input),
        b"\xff\xfe head \x80\n \xc3\x28 child\n",
        0,
    );
}

#[test]
fn tabs_use_the_tab_width() {
    let input = b"a\n\tb\n        c\n\t d\ne\n";
    // Tab width 8: the tab line and the 8-space line have the same indentation.
    check(&sect(&["b"], input), b"\tb\n", 0);
    check(
        &sect(&["--tab-width", "4", "b"], input),
        b"\tb\n        c\n\t d\n",
        0,
    );
    // Tab width 1: "\t d" has indentation 2, less than the 8 of "c".
    check(&sect(&["--tab-width=1", "c"], input), b"        c\n", 0);
}

#[test]
fn long_lines_and_large_input() {
    let long = "y".repeat(700_000);
    let mut input = format!("head\n {long}\n  z\nnext\n");
    input.push_str(&"filler line\n".repeat(100_000));
    input.push_str("head 2\n tail\n");
    let want = format!("head\n {long}\n  z\nhead 2\n tail\n");
    check(&sect(&["^head"], input.as_bytes()), want.as_bytes(), 0);
    check(
        &sect(&["-t", "z"], input.as_bytes()),
        format!("head\n {long}\n  z\n").as_bytes(),
        0,
    );
    let out = sect(&["-c", "-v", "^head"], input.as_bytes());
    check(&out, b"100001\n", 0);
}

#[test]
fn closed_output_pipe_exits_quietly() {
    let d = Dir::new("pipe");
    let big = d.file("big.txt", &b"x line\n".repeat(2_000_000));
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["x", &big])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut first = [0u8; 7];
    stdout.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"x line\n");
    drop(stdout);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stderr(&out), "");
}

#[test]
fn usage_errors_exit_2() {
    for args in [
        &[][..],
        &["-x", "p"],
        &["--tab-width", "0", "p"],
        &["-r", "p"],
        &["--cisco", "p"],
        &["-l", "p"],
        &["--color", "never", "p"],
        &["--encoding", "utf-8", "p"],
        &["-o", "json", "p"],
        &["-f", "json", "p"],
        &["-f", "nope", "p"],
        &["("],
        &["-e", "a", "--include", "("],
    ] {
        let out = sect(args, b"p\n");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(
            stderr(&out).starts_with("sect: "),
            "{args:?}: {}",
            stderr(&out)
        );
    }
    assert!(stderr(&sect(&["-r", "p"], b"")).contains("not supported yet"));
    assert!(stderr(&sect(&["-f", "yaml", "p"], b"")).contains("not supported yet"));
}

#[test]
fn help_and_version() {
    let out = sect(&["--help"], b"");
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Usage: sect"));
    let out = sect(&["-h"], b"");
    assert_eq!(out.status.code(), Some(0));
    let out = sect(&["--version"], b"");
    check(
        &out,
        format!("sect {}\n", env!("CARGO_PKG_VERSION")).as_bytes(),
        0,
    );
}

#[test]
fn section_binary_is_the_same_program() {
    let out = sect_in(env!("CARGO_BIN_EXE_section"), &["^a"], b"a\n b\nc\n");
    check(&out, b"a\n b\n", 0);
}

#[test]
fn relative_paths_are_printed_as_given() {
    let d = Dir::new("relative");
    d.file("a.txt", b"x\n");
    d.file("b.txt", b"x\n");
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["x", "a.txt", "b.txt"])
        .current_dir(Path::new(&d.0))
        .output()
        .unwrap();
    check(&out, b"==> a.txt <==\nx\n\n==> b.txt <==\nx\n", 0);
}
