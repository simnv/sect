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
fn both_binaries_include_third_party_notices_for_installer_users() {
    for bin in [env!("CARGO_BIN_EXE_sect"), env!("CARGO_BIN_EXE_section")] {
        let out = sect_in(bin, &["--third-party-notices"], b"");
        assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
        assert!(out.stderr.is_empty());
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("encoding_rs 0.8.44 / LICENSE-WHATWG"));
        assert!(text.contains("Redistribution and use in source and binary forms"));
        assert_eq!(text, fs::read_to_string("THIRD-PARTY-NOTICES").unwrap());
    }
}

#[test]
fn documented_format_detection_and_strict_validation() {
    let d = Dir::new("readme-detection");
    let sample = d.file("sample.cfg", b"---\na: yes\n");
    check(
        &sect(&["-o", "json", "a", &sample], b""),
        b"{\"a\":\"yes\"}\n",
        0,
    );

    let bad = d.file("bad.json", b"{\"x\":@}\n");
    let out = sect(&["zzz", &bad], b"");
    check(&out, b"", 1);
    assert!(out.stderr.is_empty());
    let out = sect(&["--strict", "zzz", &bad], b"");
    check(&out, b"", 2);
    assert!(stderr(&out).contains("bad.json:1:6: invalid JSON"));
}

#[test]
fn documented_encoding_error_keeps_valid_utf16_prefix() {
    let mut input = utf16("hit\n", true);
    input.push(1);
    let out = sect(&["-f", "text", "--encoding", "utf-16le", "hit"], &input);
    check(&out, b"hit\n", 2);
    assert!(stderr(&out).contains("incomplete UTF-16 code unit at end of input"));
}

#[test]
fn json_lines_keeps_crlf_when_pruning_a_record() {
    let input = b"{\"a\":1,\"b\":2}\r\n{\"c\":3}\r\n";
    let out = sect(&["-f", "jsonl", "-v", "a"], input);
    check(&out, b"{\"b\":2}\r\n{\"c\":3}\r\n", 0);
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
    assert!(err.contains(&format!("sect: {missing}: ")), "{err}");
    assert!(!err.contains("(os error"), "{err}");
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

fn utf16(text: &str, little_endian: bool) -> Vec<u8> {
    std::iter::once(0xfeff)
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
fn detects_boms_and_keeps_line_endings() {
    for little_endian in [true, false] {
        for ending in ["\n", "\r\n"] {
            let selected = format!("маршрут{ending} порт 🔌{ending}");
            let src = utf16(&format!("{selected}other{ending}"), little_endian);
            check(&sect(&["^маршрут$"], &src), selected.as_bytes(), 0);
            check(
                &sect(&["--output-encoding=same", "^маршрут$"], &src),
                &utf16(&selected, little_endian),
                0,
            );
        }
    }
    check(
        &sect(&["^start$"], b"\xef\xbb\xbfstart\n child\nend\n"),
        b"start\n child\n",
        0,
    );
    check(&sect(&["^x"], b"\xef\xbb"), b"", 1);
    check(&sect(&["--include", "."], b"\xef\xbb"), b"", 1);
    check(
        &sect(&["--include", "(?-u:.)"], b"\xef\xbb"),
        b"\xef\xbb",
        0,
    );
}

#[test]
fn a_named_encoding_overrides_detection() {
    let src = utf16("other\n", false);
    check(
        &sect(&["--encoding", "utf-8", "(?-u:^\\xFE\\xFF)"], &src),
        &src,
        0,
    );
    let src = utf16("маршрут\n", true);
    check(
        &sect(&["--encoding=utf-16le", "^маршрут$"], &src[2..]),
        "маршрут\n".as_bytes(),
        0,
    );
    check(
        &sect(&["--encoding=shift_jis", "^�$"], b"\x82\n"),
        "�\n".as_bytes(),
        0,
    );
}

#[test]
fn decodes_named_legacy_encodings_before_matching() {
    for (name, pattern, text) in [
        ("windows-1251", "Привет", &b"\xcf\xf0\xe8\xe2\xe5\xf2\n"[..]),
        ("koi8-r", "Привет", &b"\xf0\xd2\xc9\xd7\xc5\xd4\n"[..]),
        ("shift_jis", "日本", &b"\x93\xfa\x96\x7b\n"[..]),
    ] {
        check(
            &sect(&["--encoding", name, pattern], text),
            format!("{pattern}\n").as_bytes(),
            0,
        );
        check(&sect(&[pattern], text), b"", 1);
    }
}

#[test]
fn lists_encoding_names_and_rejects_unknown_labels() {
    let out = sect(&["--encoding", "list"], b"");
    let list = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0));
    for name in [
        "utf-8",
        "utf-16le",
        "cp1251",
        "cp866",
        "koi8-r",
        "shift_jis",
    ] {
        assert!(list.to_ascii_lowercase().contains(name), "{list}");
    }
    assert!(
        list.lines().any(|line| line.starts_with("windows-1251 ")
            && line.split_whitespace().any(|label| label == "cp1251")),
        "{list}"
    );
    assert_eq!(list.lines().count(), 39);
    for line in list.lines() {
        let mut labels = line.split(' ');
        let name = labels.next().unwrap();
        let encoding = encoding_rs::Encoding::for_label_no_replacement(name.as_bytes()).unwrap();
        assert!(encoding.name().eq_ignore_ascii_case(name), "{line}");
        for alias in labels {
            assert_eq!(
                encoding_rs::Encoding::for_label_no_replacement(alias.as_bytes()),
                Some(encoding),
                "{line}"
            );
        }
    }
    for option in ["--encoding", "--output-encoding"] {
        let out = sect(&[option, "imaginary-encoding", "x"], b"x");
        check(&out, b"", 2);
        for name in ["imaginary-encoding", "windows-1251", "shift_jis"] {
            assert!(
                stderr(&out).to_ascii_lowercase().contains(name),
                "{}",
                stderr(&out)
            );
        }
        if option == "--output-encoding" {
            assert!(stderr(&out).contains("same"), "{}", stderr(&out));
        }
        for label in ["replacement", "iso-2022-kr"] {
            check(&sect(&[option, label, "x"], b"x"), b"", 2);
        }
    }
}

#[test]
fn odd_utf16_reports_an_error_after_the_valid_prefix() {
    for little_endian in [true, false] {
        let mut src = utf16("x\n child", little_endian);
        src.push(0x20);
        let out = sect(&["x"], &src);
        check(&out, b"x\n child", 2);
        assert!(
            stderr(&out).contains("incomplete UTF-16"),
            "{}",
            stderr(&out)
        );
        check(&sect(&["-c", "x"], &src), b"", 2);
    }
}

#[test]
fn encodes_output_and_replaces_unmappable_characters_with_question_marks() {
    let src = "Привет 🔌\r\n";
    check(
        &sect(&["--output-encoding=cp1251", "Привет"], src.as_bytes()),
        b"\xcf\xf0\xe8\xe2\xe5\xf2 ?\r\n",
        0,
    );
    check(
        &sect(
            &["--output-encoding=utf-16le", "-n", "Привет"],
            src.as_bytes(),
        ),
        &utf16("1:Привет 🔌\r\n", true),
        0,
    );
    check(
        &sect(&["--output-encoding=cp1251", "x"], b"x \xe2\x82"),
        b"x ?",
        0,
    );
    check(&sect(&["--output-encoding=utf-16le", "no"], b"x"), b"", 1);
}

#[test]
fn output_encoding_same_round_trips_cp1251_file() {
    let d = Dir::new("cp1251");
    let src = b"\xcf\xf0\xe8\xe2\xe5\xf2\r\n";
    let file = d.file("cp1251.txt", src);
    check(
        &sect(
            &[
                "--encoding=cp1251",
                "--output-encoding=same",
                "Привет",
                &file,
            ],
            b"",
        ),
        src,
        0,
    );
}

#[test]
fn output_encoding_covers_headers_counts_and_separators() {
    let d = Dir::new("encoded-output");
    let a = d.file("á.txt", b"x");
    let b = d.file("в.txt", b"x\n");
    let args = ["--output-encoding=utf-16le", "x", &a, &b];
    let headers = format!("==> {a} <==\nx\n\n==> {b} <==\nx\n");
    check(&sect(&args, b""), &utf16(&headers, true), 0);
    let counts = format!("{a}:1\n{b}:1\n");
    check(
        &sect(&["-c", "--output-encoding=utf-16le", "x", &a, &b], b""),
        &utf16(&counts, true),
        0,
    );
}

#[test]
fn same_uses_the_first_read_inputs_encoding_for_all_output() {
    let d = Dir::new("mixed-output");
    let a = d.file("a", &utf16("x", true));
    let b = d.file("b", &utf16("no selection\n", false));
    let c = d.file("c", &utf16("x again", true));
    let e = d.file("e", &utf16("x end\n", false));
    let expected = utf16("x\nx again\nx end\n", true);
    check(
        &sect(
            &[
                "--output-encoding=same",
                "--no-filename",
                "x",
                &a,
                &b,
                &c,
                &e,
            ],
            b"",
        ),
        &expected,
        0,
    );
    // A successfully read input sets the format even when nothing matched.
    check(
        &sect(
            &["--output-encoding=same", "--no-filename", "x", &b, &a, &c],
            b"",
        ),
        &utf16("x\nx again", false),
        0,
    );
    let raw = d.file("raw", b"unselected \xe6\n");
    check(
        &sect(
            &["--output-encoding=same", "--no-filename", "x", &raw, &e],
            b"",
        ),
        b"x end\n",
        0,
    );
}

#[test]
fn stateful_output_resets_around_unmappable_characters_and_at_eof() {
    check(
        &sect(
            &["--output-encoding=iso-2022-jp", "日"],
            "日🔌本".as_bytes(),
        ),
        b"\x1b$BF|\x1b(B?\x1b$BK\\\x1b(B",
        0,
    );
}

#[test]
fn same_preserves_raw_bytes_and_the_original_bom() {
    for data in [&b"router \xe6\n"[..], b"\xef\xbb\xbfrouter \xe6\n"] {
        check(&sect(&["--output-encoding=same", "^router"], data), data, 0);
    }
    for (name, little_endian) in [("utf-16le", true), ("utf-16be", false)] {
        let data = utf16("router\r\n", little_endian);
        check(
            &sect(
                &["--encoding", name, "--output-encoding=same", "^router"],
                &data[2..],
            ),
            &data[2..],
            0,
        );
    }
}

#[test]
fn bom_exceptions_apply_to_named_encodings() {
    for (name, little_endian) in [("utf-16", false), ("utf-16be", true)] {
        let data = utf16("router\n", little_endian);
        check(
            &sect(&["--encoding", name, "^router$"], &data),
            b"router\n",
            0,
        );
        check(
            &sect(
                &["--encoding", name, "--output-encoding=same", "^router$"],
                &data,
            ),
            &data,
            0,
        );
    }
    let data = b"\xef\xbb\xbf\xcf\xf0\xe8\xe2\xe5\xf2\n";
    check(
        &sect(&["--encoding=cp1251", "^Привет$"], data),
        "Привет\n".as_bytes(),
        0,
    );
    check(
        &sect(
            &["--encoding=cp1251", "--output-encoding=same", "^Привет$"],
            data,
        ),
        data,
        0,
    );
}

#[test]
fn cisco_compilation_errors_show_the_original_patterns() {
    for (pattern, detail) in [
        (r"_\p{Foo}", "Unicode property not found"),
        ("_x{1000000000}", "exceeded limit"),
    ] {
        let out = sect(&["--cisco", "-e", "okay", "-e", pattern], b"");
        check(&out, b"", 2);
        let err = stderr(&out);
        assert!(err.contains(pattern) && err.contains(detail), "{err}");
        assert!(!err.contains(r"[\x20,{}()]"), "{err}");
    }
}

#[test]
fn decoded_stdin_resumes_after_until_across_reads() {
    let first = format!("🔌{}\nend\n", " ".repeat(128 * 1024));
    let second = "x\r\nend\r\n";
    let src = utf16(&format!("{first}{second}unread"), true);
    check(
        &sect(&["--no-filename", "--until", "^end$", "-", "-"], &src),
        format!("{first}{second}").as_bytes(),
        0,
    );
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
    let input = b"\xff\xfd head \x80\n \xc3\x28 child\nother\n";
    check(
        &sect(&["head"], input),
        b"\xff\xfd head \x80\n \xc3\x28 child\n",
        0,
    );
    check(&sect(&["child"], input), b" \xc3\x28 child\n", 0);
    check(
        &sect(&[r"(?-u)\x80$"], input),
        b"\xff\xfd head \x80\n \xc3\x28 child\n",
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
        &["--cisco=value", "p"],
        &["--cisco", "-F", "p"],
        &["--color", "bogus", "p"],
        &["-g", "[unclosed", "p"],
        &["--encoding", "invalid-charset", "p"],
        &["-o", "json", "p"],
        &["-f", "yaml", "--until", "x", "p"],
        &["-f", "json", "--begin", "x", "p"],
        &["-k", "-V", "p"],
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
    assert!(stderr(&sect(&["-o", "json", "p"], b"")).contains("requires structured input"));
    assert!(stderr(&sect(&["-f", "yaml", "--until", "x", "p"], b"")).contains("structured format"));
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

#[cfg(unix)]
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

    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["-c", "--output-encoding=same", "x"])
        .arg(&path)
        .arg(&other)
        .output()
        .unwrap();
    check(
        &out,
        format!("{}:1\n{other}:1\n", path.to_string_lossy()).as_bytes(),
        0,
    );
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
