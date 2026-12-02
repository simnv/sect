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
        err.contains(&format!("sect: {dir}: is a directory\n")),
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
    // Default tab width 4: "\tb" has indentation 4, "c" 8 and "\t d" 5.
    check(&sect(&["b"], input), b"\tb\n        c\n\t d\n", 0);
    // Tab width 8: the tab line and the 8-space line have the same indentation.
    check(&sect(&["--tab-width", "8", "b"], input), b"\tb\n", 0);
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
        &["--help=x"],
        &["--version=1"],
        &["--tab-width", "256", "p"],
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

#[test]
fn inline_flags_keep_the_meaning_of_the_regex_crate() {
    // Without (?m), ^ and $ are the start and end of the line content, also
    // with the R flag; a lone CR is data.
    check(&sect(&["(?R)b$"], b"b\r\r\n"), b"", 1);
    check(&sect(&["(?R)^b"], b"a\rb\n"), b"", 1);
    check(&sect(&["(?R)x$"], b"x\ry\n"), b"", 1);
    check(&sect(&["--include", "(?R)^x"], b"z\rx\ny\n"), b"", 1);
    check(&sect(&["(?mR)^b"], b"a\rb\n"), b"a\rb\n", 0);
    check(&sect(&[r"\Ab\z"], b"b\r\n b\nc b\n"), b"b\r\n b\n", 0);
}

#[test]
fn closed_stderr_does_not_abort() {
    for args in [&["--bad"][..], &["x", "/nonexistent/file"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let status = Command::new(env!("CARGO_BIN_EXE_sect"))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(writer)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn read_error_gives_no_count_line() {
    let d = Dir::new("readerr");
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["-c", "a"])
        .stdin(fs::File::open(&d.0).unwrap())
        .output()
        .unwrap();
    check(&out, b"", 2);
    assert_eq!(stderr(&out), "sect: (standard input): is a directory\n");
}

#[test]
fn second_stdin_operand_continues_after_until() {
    let out = sect(&["--until=x", "-", "-"], b"x\ny\n");
    let want = "==> (standard input) <==\nx\n\n==> (standard input) <==\ny\n";
    check(&out, want.as_bytes(), 0);
}

#[test]
fn tab_width_limits() {
    check(
        &sect(&["--tab-width=255", "^a"], b"a\n\tb\nc\n"),
        b"a\n\tb\n",
        0,
    );
    check(
        &sect(&["--tab-width", "1", "^a"], b"a\n\tb\n"),
        b"a\n\tb\n",
        0,
    );
}

#[test]
fn line_buffered_output_comes_before_the_end_of_input() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["--line-buffered", "x"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    stdin.write_all(b"x 1\ny\n").unwrap();
    stdin.flush().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut first = [0u8; 4];
        let r = stdout.read_exact(&mut first).map(|()| first);
        let _ = tx.send(r.ok());
    });
    let got = rx.recv_timeout(std::time::Duration::from_secs(10));
    drop(stdin);
    let _ = child.wait();
    assert_eq!(got.ok().flatten(), Some(*b"x 1\n"));
}

#[cfg(unix)]
#[test]
fn file_names_are_printed_as_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let d = Dir::new("bytes");
    let name = std::ffi::OsStr::from_bytes(b"f\xff.txt");
    let path = d.0.join(name);
    if fs::write(&path, b"x\n").is_err() {
        // The file system does not permit names that are not UTF-8 (APFS).
        return;
    }
    let other = d.file("g.txt", b"x\n");
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .arg("-c")
        .arg("x")
        .arg(&path)
        .arg(&other)
        .output()
        .unwrap();
    let mut want = path.as_os_str().as_bytes().to_vec();
    want.extend_from_slice(format!(":1\n{other}:1\n").as_bytes());
    check(&out, &want, 0);
}

/// Review 01b, defect 1: indentations above `u32::MAX` columns keep their
/// order (`x` is a child of `parent`, which is a child of `root`).
#[test]
fn very_large_indents_keep_their_order() {
    let tabs = vec![b'\t'; 16_843_009];
    let mut input = b"root\n".to_vec();
    input.extend_from_slice(&tabs);
    input.extend_from_slice(b"parent\n");
    input.extend_from_slice(&tabs);
    input.extend_from_slice(b" x\n");
    check(
        &sect(&["--tab-width=255", "-vp", "x"], &input),
        b"root\n",
        0,
    );
    check(&sect(&["--tab-width=255", "-pc", "x"], &input), b"1\n", 0);
    let out = sect(&["--tab-width=255", "-tc", "x"], &input);
    check(&out, b"1\n", 0);
}

/// Review 01b, defect 4: with --line-buffered, the count of an input is
/// written when the input ends, not when the next input ends.
#[test]
fn line_buffered_count_comes_at_the_end_of_each_input() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args([
            "--line-buffered",
            "--until=x",
            "-c",
            "--no-filename",
            "-",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    stdin.write_all(b"x\n").unwrap();
    stdin.flush().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut first = [0u8; 2];
        let r = stdout.read_exact(&mut first).map(|()| first);
        let _ = tx.send(r.ok());
    });
    let got = rx.recv_timeout(std::time::Duration::from_secs(10));
    drop(stdin);
    let _ = child.wait();
    assert_eq!(got.ok().flatten(), Some(*b"1\n"));
}

/// Review 01b, defect 5: the output of the inputs before an input error
/// comes before the error message.
#[test]
fn output_before_an_input_error_comes_first() {
    let d = Dir::new("order");
    let file = d.file("a", b"r\n x\n");
    let dir = d.0.to_string_lossy().into_owned();
    for (args, want) in [
        (&["-p", "--no-filename", "x"][..], "r\n x\n"),
        (&["-pc", "--no-filename", "x"][..], "1\n"),
    ] {
        let (mut reader, writer) = std::io::pipe().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
            .args(args)
            .args([&file, &dir])
            .stdin(Stdio::null())
            .stdout(writer.try_clone().unwrap())
            .stderr(writer)
            .spawn()
            .unwrap();
        let mut merged = String::new();
        reader.read_to_string(&mut merged).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(2));
        assert_eq!(merged, format!("{want}sect: {dir}: is a directory\n"));
    }
}
