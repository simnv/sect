//! Structured mode through the binary: files, extensions, encodings, error
//! messages and color (spec 6 and 7, issue 09).

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("sect-st-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn file(&self, name: &str, data: &[u8]) -> String {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }
    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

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

#[track_caller]
fn check(out: &Output, stdout: &[u8], code: i32) {
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(stdout),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, stdout);
    assert_eq!(out.status.code(), Some(code), "{}", stderr(out));
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const PRETTY: &[u8] = b"{\n  \"name\": \"a\",\n  \"port\": 80\n}\n";

#[test]
fn extension_selects_the_format() {
    let d = Dir::new("ext");
    let json = d.file("a.JSON", PRETTY);
    check(&sect(&["port", &json], b""), b"  \"port\": 80\n", 0);
    let jsonl = d.file("a.ndjson", b"{\"port\":1}\n{\"x\":2}\n");
    check(&sect(&["port", &jsonl], b""), b"\"port\":1\n", 0);
    let toml = d.file("Cargo.toml", b"[package]\nname = \"x\"\n");
    check(
        &sect(&["-p", "^name$", &toml], b""),
        b"[package]\nname = \"x\"\n",
        0,
    );
    let xml = d.file("pom.xml", b"<p>\n  <v>1</v>\n</p>\n");
    check(&sect(&["^v$", &xml], b""), b"  <v>1</v>\n", 0);
    let yaml = d.file("a.yaml", b"a:\n  b: 1\nc: 2\n");
    check(&sect(&["-p", "^b$", &yaml], b""), b"a:\n  b: 1\n", 0);
    let yml = d.file("b.YML", b"a: [x, y]\n");
    check(&sect(&["^y$", &yml], b""), b"y\n", 0);
    // An extension wins over the sniff: a broken .json file is an error
    // (here JSON Lines, so the error names line 2).
    let text = d.file("b.json", b"{\"port\": 1}\n{\"port\": 2\n");
    let out = sect(&["port", &text], b"");
    check(&out, b"\"port\": 1\n", 2);
    // No extension: the sniff decides.
    let sniffed = d.file("data", PRETTY);
    check(&sect(&["port", &sniffed], b""), b"  \"port\": 80\n", 0);
}

#[test]
fn kubectl_pipe_matches_yaml_file_with_and_without_colors() {
    // Keep the source bytes the same on systems where Git checks out CRLF.
    let fixture = include_str!("../docs/demo/data/kubectl/deploy.yaml").replace("\r\n", "\n");
    let input = fixture.as_bytes();
    let d = Dir::new("kubectl-pipe");
    let path = d.file("deploy.yaml", input);
    let expected = b"      - name: metrics\n        image: prom/statsd-exporter:v0.28\n        resources:\n          limits:\n            memory: 64Mi\n";
    for mode in ["never", "always"] {
        let args = [
            "-p",
            "-V",
            "statsd",
            "--highlight",
            mode,
            "--theme",
            "sect-dark",
            "--color-depth",
            "24",
        ];
        let pipe = sect(&args, input);
        let mut file_args = args.to_vec();
        file_args.push(&path);
        let file = sect(&file_args, b"");
        assert_eq!(file.status.code(), Some(0), "{}", stderr(&file));
        check(
            &pipe,
            if mode == "always" {
                &file.stdout
            } else {
                expected
            },
            0,
        );
        if mode == "always" {
            assert!(file.stdout.windows(2).any(|p| p == b"\x1b["));
        }
    }
}

#[test]
fn structured_input_after_leading_comments() {
    let yaml = b"# Example\n\n# Source: sample\n---\nname: example\n";
    check(
        &sect(&["--strict", "-V", "^example$"], yaml),
        b"name: example\n",
        0,
    );
    let xml = b"<!-- Example -->\n<?theme sample?>\n<root><name>example</name></root>\n";
    check(
        &sect(&["--strict", "-V", "^example$"], xml),
        b"<name>example</name>\n",
        0,
    );
    let markdown = b"<!-- Example -->\n# Heading\n\nSome text.\n";
    let html = b"<!-- Example -->\n<div><br>Some text.</div>\n";
    for (text, expected) in [
        (markdown.as_slice(), b"Some text.\n".as_slice()),
        (html.as_slice(), b"<div><br>Some text.</div>\n".as_slice()),
    ] {
        check(&sect(&["--strict", "Some text"], text), expected, 0);
    }
}
#[test]
fn parse_error_message() {
    let d = Dir::new("err");
    let f = d.file("e.json", b"{\n  \"a\": 1,\n  \"b\" 2\n}\n");
    let out = sect(&["a", &f], b"");
    check(&out, b"  \"a\": 1,\n", 2);
    assert_eq!(
        stderr(&out),
        format!(
            "sect: {f}:3:7: invalid JSON: expected ':' after object key (use -f text to read it as text)\n"
        )
    );
    // The column counts characters.
    let out = sect(&["-f", "json", "--strict", "x"], "{\"é\": }".as_bytes());
    check(&out, b"", 2);
    assert!(stderr(&out).starts_with("sect: (standard input):1:7: invalid JSON: "));
    // JSON Lines: one message for each broken line, then the next line.
    let out = sect(
        &["-f", "jsonl", "a"],
        b"{\"a\":1}\n{\"a\" 2}\n{\"a\":3}\n{\"a\":\n",
    );
    check(&out, b"\"a\":1\n\"a\":3\n", 2);
    let err = stderr(&out);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 2, "{err}");
    assert!(lines[0].starts_with("sect: (standard input):2:6: invalid JSON: "));
    assert!(lines[1].starts_with("sect: (standard input):4:6: invalid JSON: "));
    // TOML and XML name their format.
    let out = sect(&["-f", "toml", "a"], b"a = 1\nb = \n");
    assert!(
        stderr(&out).contains(":2:5: invalid TOML: "),
        "{}",
        stderr(&out)
    );
    let out = sect(&["-f", "xml", "a"], b"<a>\n</b>\n");
    assert!(stderr(&out).contains(":2:"), "{}", stderr(&out));
    assert!(stderr(&out).contains("invalid XML: "), "{}", stderr(&out));
}

#[test]
fn more_files_get_headers_and_counts() {
    let d = Dir::new("multi");
    let a = d.file("a.json", PRETTY);
    let b = d.file("b.toml", b"port = 1\n");
    let c = d.file("c.txt", b"port\n x\n");
    let out = sect(&["port", &a, &b, &c], b"");
    let want =
        format!("==> {a} <==\n  \"port\": 80\n\n==> {b} <==\nport = 1\n\n==> {c} <==\nport\n x\n");
    check(&out, want.as_bytes(), 0);
    let out = sect(&["-c", "port", &a, &b], b"");
    check(&out, format!("{a}:1\n{b}:1\n").as_bytes(), 0);
    let out = sect(&["-l", "port", &a, &b, &c], b"");
    check(&out, format!("{a}\n{b}\n{c}\n").as_bytes(), 0);
}

#[test]
fn recursion_detects_each_file() {
    let d = Dir::new("rec");
    d.file("x/a.json", b"{\"k\": {\"port\": 1}}\n");
    d.file("x/b.xml", b"<r><port>2</port></r>\n");
    d.file("x/c.cfg", b"port 3\n");
    d.file("x/d.jsonl", b"{\"port\":4}\n");
    let out = sect(&["-r", "--no-filename", "port", &d.path()], b"");
    check(
        &out,
        b"\"port\": 1\n<port>2</port>\nport 3\n\"port\":4\n",
        0,
    );
    let out = sect(
        &[
            "-r",
            "-g",
            "*.json",
            "-c",
            "--no-filename",
            "port",
            &d.path(),
        ],
        b"",
    );
    check(&out, b"1\n", 0);
}

fn utf16le(text: &str) -> Vec<u8> {
    let mut v = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        v.extend_from_slice(&unit.to_le_bytes());
    }
    v
}

#[test]
fn encodings_of_structured_input() {
    let d = Dir::new("enc");
    let text = "{\n  \"имя\": \"значение\",\n  \"b\": 1\n}\n";
    let f = d.file("u16.json", &utf16le(text));
    check(
        &sect(&["имя", &f], b""),
        "  \"имя\": \"значение\",\n".as_bytes(),
        0,
    );
    // The same file back in its own encoding.
    let out = sect(&["--output-encoding", "same", "имя", &f], b"");
    check(&out, &utf16le("  \"имя\": \"значение\",\n"), 0);
    // UTF-16 on stdin is sniffed after the conversion.
    check(&sect(&["b"], &utf16le(text)), b"  \"b\": 1\n", 0);
    // A named legacy encoding.
    let (cp, _, _) = encoding_rs::WINDOWS_1251.encode(text);
    let f = d.file("cp.json", &cp);
    check(
        &sect(&["--encoding", "cp1251", "значение", &f], b""),
        "  \"имя\": \"значение\",\n".as_bytes(),
        0,
    );
    // The encoding of an XML declaration.
    let xml = "<?xml version=\"1.0\" encoding=\"windows-1251\"?>\n<r>\n  <имя>да</имя>\n</r>\n";
    let (cp, _, _) = encoding_rs::WINDOWS_1251.encode(xml);
    let f = d.file("cp.xml", &cp);
    check(&sect(&["да", &f], b""), "  <имя>да</имя>\n".as_bytes(), 0);
    let f = d.file("bad.xml", b"<?xml version=\"1.0\" encoding=\"nope\"?><r/>");
    let out = sect(&["r", &f], b"");
    check(&out, b"", 2);
    assert!(
        stderr(&out).contains("unknown encoding 'nope'"),
        "{}",
        stderr(&out)
    );
    // JSON Lines in UTF-16 is converted while it streams.
    let lines = "{\"k\":\"а\"}\n{\"k\":\"б\"}\n".repeat(20_000);
    let f = d.file("u16.jsonl", &utf16le(&lines));
    check(&sect(&["-c", "^б$", &f], b""), b"20000\n", 0);
    // An incomplete UTF-16 unit at the end is an error after the output.
    let mut odd = utf16le("{\"a\": 1}");
    odd.push(b'\n');
    let f = d.file("odd.json", &odd);
    let out = sect(&["a", &f], b"");
    check(&out, b"\"a\": 1\n", 2);
    assert!(
        stderr(&out).contains("incomplete UTF-16"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn deep_nesting() {
    let depth = 10_000;
    let mut doc = "[".repeat(depth);
    doc.push_str("\"x\"");
    doc.push_str(&"]".repeat(depth));
    doc.push('\n');
    check(&sect(&["-f", "json", "x"], doc.as_bytes()), b"\"x\"\n", 0);
    let mut xml = "<a>".repeat(depth);
    xml.push('x');
    xml.push_str(&"</a>".repeat(depth));
    let out = sect(&["-f", "xml", "-c", "^x$"], xml.as_bytes());
    check(&out, b"1\n", 0);
}

#[test]
fn stdin_is_replayed_after_the_sniff() {
    // Text longer than the sniff window.
    let mut text = Vec::new();
    for i in 0..5000 {
        text.extend_from_slice(format!("line {i}\n detail {i}\n").as_bytes());
    }
    let out = sect(&["-c", "line"], &text);
    check(&out, b"5000\n", 0);
    let out = sect(&["-v", "zzz"], &text);
    check(&out, &text, 0);
    // A JSON document longer than the sniff window is text (the window
    // holds no complete evidence); -f json reads it as JSON.
    let mut json = b"{\n".to_vec();
    for i in 0..3000 {
        json.extend_from_slice(format!("  \"k{i}\": {i},\n").as_bytes());
    }
    json.extend_from_slice(b"  \"last\": true\n}\n");
    check(&sect(&["last"], &json), b"  \"last\": true\n", 0);
    check(&sect(&["^last$"], &json), b"", 1);
    check(
        &sect(&["-f", "json", "^last$"], &json),
        b"  \"last\": true\n",
        0,
    );
    check(&sect(&["-v", "^zzz$"], &json), &json, 0);
}

#[test]
fn a_wrong_sniff_loses_nothing() {
    // Review: an incomplete value at the window limit is text.
    let mut input = b"[\n".to_vec();
    for _ in 0..6000 {
        input.extend_from_slice(b"1,\n");
    }
    input.extend_from_slice(b"needle\n");
    check(&sect(&["needle"], &input), b"needle\n", 0);
    // Review: a space after a name is not a start tag.
    check(
        &sect(&["needle"], b"<note to self: needle\n"),
        b"<note to self: needle\n",
        0,
    );
    // A complete start tag that is not XML: read again as text.
    let text = b"<b>bold</b> and <i>needle\n  more\n";
    check(
        &sect(&["needle"], text),
        b"<b>bold</b> and <i>needle\n  more\n",
        0,
    );
    check(&sect(&["-c", "needle"], text), b"1\n", 0);
    // The same for JSON that one line breaks: a complete object then text.
    let text = b"{\"a\": 1}\n{\"b\": 2}\n";
    check(&sect(&["b"], text), b"\"b\": 2\n", 0);
    // A complete scalar document (review minor item).
    check(&sect(&["-V", "é"], b"\"\\u00e9\"\n"), b"\"\\u00e9\"\n", 0);
    // With an extension or -f, a broken document is still a parse error.
    check(&sect(&["-f", "xml", "--strict", "needle"], text), b"", 2);
}

#[test]
fn processing_instruction_is_not_the_declaration() {
    // Review: the target must be exactly "xml".
    let out = sect(
        &["-f", "xml", "x"],
        b"<?xml-stylesheet encoding=\"madeup\"?><x/>",
    );
    check(&out, b"<x/>\n", 0);
    // Only the declaration's own encoding attribute counts.
    let out = sect(
        &["-f", "xml", "x"],
        b"<?xml version=\"1.0\"?><x encoding=\"madeup\"/>",
    );
    check(&out, b"<x encoding=\"madeup\"/>\n", 0);
    let out = sect(&["-f", "xml", "x"], b"<?xml version=\"encoding\"?><x/>");
    check(&out, b"<x/>\n", 0);
}

#[test]
fn strict_checks_every_record() {
    // Review: -l must not end the syntax check.
    let out = sect(
        &["-f", "jsonl", "--strict", "-l", "hit"],
        b"{\"hit\":0}\nBAD\n",
    );
    check(&out, b"(standard input)\n", 2);
    assert!(
        stderr(&out).contains(":2:1: invalid JSON"),
        "{}",
        stderr(&out)
    );
    // Also over chunks: a bad record far after the match.
    let mut input = b"{\"hit\":0}\n".to_vec();
    for _ in 0..40_000 {
        input.extend_from_slice(b"{\"ok\":1}\n");
    }
    input.extend_from_slice(b"BAD\n");
    let out = sect(&["-f", "jsonl", "--strict", "-l", "hit"], &input);
    check(&out, b"(standard input)\n", 2);
    // Without --strict, -l stops at the first match.
    let out = sect(&["-f", "jsonl", "-l", "hit"], &input);
    check(&out, b"(standard input)\n", 0);
    // Review: line filters alone with an explicit format and --strict.
    let out = sect(&["-f", "xml", "--strict", "--include", "."], b"<broken\n");
    check(&out, b"", 2);
    let out = sect(
        &["-f", "xml", "--strict", "-n", "--include", "a"],
        b"<r>\n<a/>\n</r>\n",
    );
    check(&out, b"2:<a/>\n", 0);
    let out = sect(
        &["-f", "jsonl", "--strict", "--exclude", "x"],
        b"{\"a\":1}\n{\"x\":2}\nBAD\n{\"b\":3}\n",
    );
    check(&out, b"{\"a\":1}\n{\"b\":3}\n", 2);
    // -l with a whole document: an error after the first selection is not
    // reported without --strict.
    let doc = b"{\"a\": \"hit\",\n\"b\": @}\n";
    check(
        &sect(&["-f", "json", "-l", "hit"], doc),
        b"(standard input)\n",
        0,
    );
    check(
        &sect(&["-f", "json", "--strict", "-l", "hit"], doc),
        b"(standard input)\n",
        2,
    );
    // Without --strict, filters alone pass the lines as text.
    let out = sect(&["-f", "xml", "--include", "."], b"<broken\n");
    check(&out, b"<broken\n", 0);
}

#[test]
fn line_buffered_records_do_not_wait_for_more_input() {
    use std::io::{BufRead, BufReader};
    use std::time::Duration;
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["-f", "jsonl", "--line-buffered", "1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"1\n").unwrap();
    input.flush().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(Duration::from_secs(5));
    drop(input);
    let _ = child.wait();
    assert_eq!(line.as_deref(), Ok("1\n"));
}

#[test]
fn color_marks_the_hits_only() {
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["--color=always", "-k", "-p", "^port$", "-f", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"{\n  \"s\": {\n    \"port\": \"port\"\n  }\n}\n")?;
            child.wait_with_output()
        })
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "  \"s\": {\n    \x1b[1;31m\"port\"\x1b[0m: \"port\"\n  }\n"
    );
}

fn utf16(text: &str, little_endian: bool, mark: bool) -> Vec<u8> {
    let mut v = Vec::new();
    if mark {
        v.extend_from_slice(if little_endian {
            b"\xff\xfe"
        } else {
            b"\xfe\xff"
        });
    }
    for unit in text.encode_utf16() {
        v.extend_from_slice(&if little_endian {
            unit.to_le_bytes()
        } else {
            unit.to_be_bytes()
        });
    }
    v
}

#[test]
fn output_encoding_same_for_structured_input() {
    let d = Dir::new("same");
    let doc = "{\n  \"k\": \"знач\",\n  \"b\": 1\n}\n";
    let member = "  \"k\": \"знач\",\n";
    // UTF-16 with a mark: the output has the mark.
    for le in [true, false] {
        let f = d.file("m.json", &utf16(doc, le, true));
        check(
            &sect(&["--output-encoding", "same", "k", &f], b""),
            &utf16(member, le, true),
            0,
        );
    }
    // UTF-16 without a mark, named: the output has no mark.
    let f = d.file("nomark.json", &utf16(doc, false, false));
    check(
        &sect(
            &[
                "--encoding",
                "utf-16be",
                "--output-encoding",
                "same",
                "k",
                &f,
            ],
            b"",
        ),
        &utf16(member, false, false),
        0,
    );
    // Without --output-encoding the output is UTF-8.
    check(
        &sect(&["--encoding", "utf-16be", "k", &f], b""),
        member.as_bytes(),
        0,
    );
    // A UTF-16 mark of the other byte order wins over the named encoding.
    let f = d.file("other.json", &utf16(doc, true, true));
    check(
        &sect(
            &[
                "--encoding",
                "utf-16be",
                "--output-encoding",
                "same",
                "k",
                &f,
            ],
            b"",
        ),
        &utf16(member, true, true),
        0,
    );
    // cp1251: the output is cp1251 again.
    let (cp, _, _) = encoding_rs::WINDOWS_1251.encode(doc);
    let (cp_member, _, _) = encoding_rs::WINDOWS_1251.encode(member);
    let f = d.file("cp.json", &cp);
    check(
        &sect(
            &[
                "--encoding",
                "cp1251",
                "--output-encoding",
                "same",
                "знач",
                &f,
            ],
            b"",
        ),
        &cp_member,
        0,
    );
    // UTF-8 with a mark: the mark comes back only with same.
    let mut marked = b"\xef\xbb\xbf".to_vec();
    marked.extend_from_slice(doc.as_bytes());
    let f = d.file("bom.json", &marked);
    let mut want = b"\xef\xbb\xbf".to_vec();
    want.extend_from_slice(member.as_bytes());
    check(
        &sect(&["--output-encoding", "same", "k", &f], b""),
        &want,
        0,
    );
    check(&sect(&["k", &f], b""), member.as_bytes(), 0);
    // The XML declaration names the encoding of same.
    let xml = "<?xml version=\"1.0\" encoding=\"windows-1251\"?>\n<r>\n  <к>да</к>\n</r>\n";
    let (cp, _, _) = encoding_rs::WINDOWS_1251.encode(xml);
    let (want, _, _) = encoding_rs::WINDOWS_1251.encode("  <к>да</к>\n");
    let f = d.file("cp.xml", &cp);
    check(
        &sect(&["--output-encoding", "same", "да", &f], b""),
        &want,
        0,
    );
    // JSON Lines streams in UTF-16 without a mark.
    let lines = "{\"a\":\"я\"}\n{\"b\":2}\n";
    let f = d.file("l.jsonl", &utf16(lines, true, false));
    check(
        &sect(
            &[
                "--encoding",
                "utf-16le",
                "--output-encoding",
                "same",
                "я",
                &f,
            ],
            b"",
        ),
        &utf16("\"a\":\"я\"\n", true, false),
        0,
    );
}

#[test]
fn one_output_encoding_for_each_run() {
    let d = Dir::new("one");
    // The first input is UTF-16 with a mark; the second (UTF-8 JSON) and the
    // third (text) are converted to it; one mark at the start.
    let a = d.file("a.json", &utf16("{\"k\": \"я\"}\n", true, true));
    let b = d.file("b.json", "{\"k\": \"ж\"}\n".as_bytes());
    let c = d.file("c.txt", b"k text\n");
    let out = sect(
        &[
            "--output-encoding",
            "same",
            "--no-filename",
            "k",
            &a,
            &b,
            &c,
        ],
        b"",
    );
    check(
        &out,
        &utf16("\"k\": \"я\"\n\"k\": \"ж\"\nk text\n", true, true),
        0,
    );
    // The first input is text in UTF-8: the structured UTF-16 input after it
    // is written as UTF-8.
    let out = sect(
        &["--output-encoding", "same", "--no-filename", "k", &c, &a],
        b"",
    );
    check(&out, "k text\n\"k\": \"я\"\n".as_bytes(), 0);
    // Headers are written in the output encoding too.
    let out = sect(&["--output-encoding", "utf-16le", "-c", "k", &a, &b], b"");
    check(&out, &utf16(&format!("{a}:1\n{b}:1\n"), true, true), 0);
}

#[test]
fn search_counts_many_members_on_one_line() {
    // Review: each member searched back to the same line start.
    let mut doc = b"[1".to_vec();
    for _ in 1..1_000_000 {
        doc.extend_from_slice(b",1");
    }
    doc.extend_from_slice(b"]\n");
    let out = sect(&["-f", "json", "-c", "^1$"], &doc);
    check(&out, b"1000000\n", 0);
    let out = sect(&["-f", "json", "-v", "^1$"], &doc);
    check(&out, b"[]\n", 0);
    let out = sect(&["-f", "json", "^1$"], &doc);
    assert_eq!(out.stdout.len(), 2_000_000);
}

#[test]
fn inline_member_gets_the_line_ending_of_its_line() {
    // Review (Fable 7): CR LF in a CRLF file, LF at the end without one.
    let dir = Dir::new("crlf");
    let crlf = dir.file("crlf.json", b"{\r\n  \"b\": {\"needle\": 2}\r\n}");
    check(&sect(&["needle", &crlf], b""), b"\"needle\": 2\r\n", 0);
    let crlf = dir.file("end.json", b"{\r\n  \"b\": {\"x\": 1, \"needle\": 2}\r\n}");
    check(&sect(&["needle", &crlf], b""), b"\"needle\": 2\r\n", 0);
    let last = dir.file("last.json", b"{\"b\": {\"needle\": 2}}");
    check(&sect(&["needle", &last], b""), b"\"needle\": 2\n", 0);
    let lf = dir.file("lf.json", b"{\"b\": {\"needle\": 2}}\n");
    check(&sect(&["needle", &lf], b""), b"\"needle\": 2\n", 0);
    check(
        &sect(&["-f", "jsonl", "needle"], b"{\"needle\": 2}\r\n"),
        b"\"needle\": 2\r\n",
        0,
    );
}

#[test]
fn json_file_with_json_lines_content() {
    // Ruling: a complete value on the first line and a second value on a
    // later line make a .json file JSON Lines.
    let dir = Dir::new("jsonl-in-json");
    let file = dir.file("r.json", b"{\"a\":1}\n\n{\"needle\":2}\n");
    check(&sect(&["needle", &file], b""), b"\"needle\":2\n", 0);
    let file = dir.file("bad.json", b"{\"a\":1}\nBAD\n");
    let out = sect(&["--strict", "a", &file], b"");
    check(&out, b"\"a\":1\n", 2);
    assert!(
        stderr(&out).contains(":2:1: invalid JSON"),
        "{}",
        stderr(&out)
    );
    // A value over more lines is one document: the error stays.
    let file = dir.file("pretty.json", b"{\n\"a\":1\n}\n{\"needle\":2}\n");
    let out = sect(&["needle", &file], b"");
    check(&out, b"", 2);
    // A single value with trailing white space is still JSON.
    let file = dir.file("one.json", b"{\"needle\":2}\n\n");
    check(&sect(&["needle", &file], b""), b"\"needle\":2\n", 0);
    // -f json does not change: the second value is an error.
    let out = sect(&["-f", "json", "a"], b"{\"a\":1}\n{\"b\":2}\n");
    check(&out, b"\"a\":1\n", 2);
    assert!(stderr(&out).contains(":2:1: invalid JSON: unexpected text"));
}

#[test]
fn white_space_before_the_xml_declaration_is_text() {
    // Review (Fable 5): the engine rejects it, the sniff falls back.
    let input = b"\n\n<?xml version=\"1.0\"?><r><needle/></r>\n";
    check(
        &sect(&["needle"], input),
        b"<?xml version=\"1.0\"?><r><needle/></r>\n",
        0,
    );
}

#[test]
fn yaml_input() {
    let d = Dir::new("yaml");
    // Encodings as for the other formats: UTF-16 with and without a mark,
    // a legacy encoding with --encoding.
    let text = "имя:\n  ключ: значение\nb: 1\n";
    let f = d.file("u16.yaml", &utf16(text, true, true));
    check(
        &sect(&["ключ", &f], b""),
        "  ключ: значение\n".as_bytes(),
        0,
    );
    let f = d.file("u16be.yaml", &utf16(text, false, false));
    let out = sect(&["--encoding", "utf-16be", "-p", "ключ", &f], b"");
    check(&out, "имя:\n  ключ: значение\n".as_bytes(), 0);
    let (cp, _, _) = encoding_rs::WINDOWS_1251.encode(text);
    let f = d.file("cp.yaml", &cp);
    let out = sect(&["--encoding", "cp1251", "значение", &f], b"");
    check(&out, "  ключ: значение\n".as_bytes(), 0);
    let out = sect(
        &[
            "--output-encoding",
            "same",
            "--encoding",
            "cp1251",
            "значение",
            &f,
        ],
        b"",
    );
    check(
        &out,
        &encoding_rs::WINDOWS_1251.encode("  ключ: значение\n").0,
        0,
    );
    // CRLF: a member inside a line gets CR LF.
    let f = d.file("crlf.yaml", b"a: [x, y]\r\nb:\r\n  c: 1\r\n");
    check(&sect(&["^y$", &f], b""), b"y\r\n", 0);
    check(&sect(&["^c$", &f], b""), b"  c: 1\r\n", 0);
    // The sniff on stdin, and the fall-back to text for a wrong guess.
    let stream = b"---\na: 1\n---\nb: needle\n";
    check(&sect(&["needle"], stream), b"b: needle\n", 0);
    check(&sect(&["-c", "^b$"], stream), b"1\n", 0);
    check(
        &sect(
            &["needle"],
            b"---\ntitle: x\n---\n# Heading\n\n- a\nneedle: [\n",
        ),
        b"needle: [\n",
        0,
    );
    // With the extension the error stays.
    let f = d.file("bad.yaml", b"a: 1\nb: [\n");
    let out = sect(&["a", &f], b"");
    check(&out, b"a: 1\n", 2);
    assert!(
        stderr(&out).contains("bad.yaml:3:1: invalid YAML"),
        "{}",
        stderr(&out)
    );
    // --strict checks each document, also after -l.
    let f = d.file("docs.yaml", b"a: hit\n---\nb: [\n");
    check(
        &sect(&["-l", "hit", &f], b""),
        format!("{f}\n").as_bytes(),
        0,
    );
    check(
        &sect(&["--strict", "-l", "hit", &f], b""),
        format!("{f}\n").as_bytes(),
        2,
    );
    // Without a literal of the pattern in it, a broken document is not
    // parsed; with --strict it is.
    check(&sect(&["zz", &f], b""), b"", 1);
    check(&sect(&["--strict", "zz", &f], b""), b"", 2);
    // Color on the hits only.
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["--color", "always", "-f", "yaml", "^b$"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin.take().unwrap().write_all(b"a:\n  b: bb\n")?;
            c.wait_with_output()
        })
        .unwrap();
    assert_eq!(out.stdout, b"  \x1b[1;31mb\x1b[0m: bb\n");
    // -o with YAML input: aliases resolved.
    let out = sect(
        &["-f", "yaml", "-o", "json", "^u$"],
        b"a: &x [1, 2]\nu: *x\n",
    );
    check(&out, b"{\"u\":[1,2]}\n", 0);
    // Nested aliases that grow without limit are an error.
    let mut laughs = String::from("a: &a [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..9u8 {
        let (name, prev) = (char::from(b'a' + i), char::from(b'a' + i - 1));
        let items = vec![format!("*{prev}"); 10].join(", ");
        laughs.push_str(&format!("{name}: &{name} [{items}]\n"));
    }
    laughs.push_str("hit: *i\n");
    let out = sect(
        &["-f", "yaml", "-o", "json", "-k", "hit"],
        laughs.as_bytes(),
    );
    check(&out, b"", 2);
    assert!(stderr(&out).contains("too large"), "{}", stderr(&out));
}

/// The output and status of `args` on `input` equal a run with no prefilter
/// at all: one more pattern that matches nothing and has no literal (spec 7:
/// `--strict` is not the reference of a prefilter test).
#[track_caller]
fn same_as_no_prefilter(args: &[&str], input: &[u8]) {
    let fast = sect(args, input);
    let mut reference: Vec<&str> = args.to_vec();
    reference.extend(["-e", r"[^\s\S]"]);
    let slow = sect(&reference, input);
    assert_eq!(
        (fast.status.code(), &fast.stdout, stderr(&fast)),
        (slow.status.code(), &slow.stdout, stderr(&slow)),
        "{args:?} {:?}",
        String::from_utf8_lossy(input)
    );
}

#[test]
fn yaml_review_fixes() {
    // A block scalar at the end of input with no line break: no final LF
    // in the text, and the prefilter agrees with a run without it.
    for doc in [
        &b"k: |\n  a"[..],
        b"k: >\n  a",
        b"k: |+\n  a",
        b"- >+\n  a",
        b"k: |\r\n  a",
    ] {
        for pattern in ["a\\n", "^a$", "a"] {
            same_as_no_prefilter(&["-f", "yaml", "-c", "-e", pattern], doc);
            same_as_no_prefilter(&["-f", "yaml", "-v", "-e", pattern], doc);
        }
        check(&sect(&["-f", "yaml", "-c", "-e", "a\\n"], doc), b"0\n", 1);
        check(&sect(&["-f", "yaml", "-c", "-V", "^a$"], doc), b"1\n", 0);
    }
    check(
        &sect(&["-f", "yaml", "-c", "-e", "a\\n"], b"k: |\n  a\n"),
        b"1\n",
        0,
    );
    let d = Dir::new("yaml-review");
    // Markdown, text and log files are never sniffed.
    let front = b"---\ntitle: My post\n---\n# Heading\n\nSome paragraph text here.\n";
    for name in [
        "post.md",
        "post.markdown",
        "post.mdx",
        "notes.txt",
        "run.log",
    ] {
        let f = d.file(name, b"---\na: 1\nb: 2\n");
        check(&sect(&["^a", &f], b""), b"a: 1\n", 0);
        let out = sect(&["-o", "json", "a", &f], b"");
        check(&out, b"", 2);
    }
    // Without the extension: the evidence after each marker.
    let f = d.file("post", front);
    check(&sect(&["Heading", &f], b""), b"# Heading\n", 0);
    check(&sect(&["-c", "paragraph", &f], b""), b"1\n", 0);
    let f = d.file("stream", b"---\na: 1\n---\n- b: 2\n");
    check(&sect(&["-c", "^b$", &f], b""), b"1\n", 0);
}

#[test]
fn files_with_matches_and_line_filters() {
    // Final review M7: a match that the line filters remove does not list
    // the file, so a later syntax error is reported.
    let yaml = b"hit: 1\nbad: [@\n";
    for filter in [&["--exclude", "hit"][..], &["--include", "xyz"]] {
        let mut args = vec!["-f", "yaml", "-l", "-e", "hit"];
        args.extend(filter);
        let out = sect(&args, yaml);
        check(&out, b"", 2);
        assert!(
            stderr(&out).contains(":2:7: invalid YAML"),
            "{}",
            stderr(&out)
        );
    }
    let json = b"{\"hit\": 1,\n\"bad\": @}\n";
    let out = sect(&["-f", "json", "-l", "-e", "hit", "--exclude", "hit"], json);
    check(&out, b"", 2);
    assert!(
        stderr(&out).contains(":2:8: invalid JSON"),
        "{}",
        stderr(&out)
    );
    // A line that stays lists the file; the error after it is not reported.
    let out = sect(&["-f", "yaml", "-l", "-e", "hit", "--include", "hit"], yaml);
    check(&out, b"(standard input)\n", 0);
    let out = sect(&["-f", "json", "-l", "-e", "hit", "--include", "hit"], json);
    check(&out, b"(standard input)\n", 0);
    // With --strict the error is reported also after the listing.
    let out = sect(&["-f", "yaml", "--strict", "-l", "-e", "hit"], yaml);
    check(&out, b"(standard input)\n", 2);
    // JSON Lines: a filtered-out record does not stop the check.
    let lines = b"{\"hit\":1}\n{\"hit\":@}\n";
    let out = sect(
        &["-f", "jsonl", "-l", "-e", "hit", "--exclude", "hit"],
        lines,
    );
    check(&out, b"", 2);
}

#[test]
fn yaml_error_positions_count_a_lone_cr() {
    // Final review m1: YAML reads a lone CR as a line break, also in the
    // position of a conversion error and of a syntax error.
    let out = sect(
        &["-f", "yaml", "-o", "json", "."],
        b"a: 1\rzzz: !!int nope\r",
    );
    check(&out, b"", 2);
    assert!(stderr(&out).contains(":2:6:"), "{}", stderr(&out));
    let out = sect(&["-f", "yaml", "a"], b"a: 1\rb: [@\r");
    check(&out, b"a: 1\n", 2);
    assert!(
        stderr(&out).contains(":2:5: invalid YAML"),
        "{}",
        stderr(&out)
    );
    // CR LF is one line break.
    let out = sect(&["-f", "yaml", "a"], b"a: 1\r\nb: [@\r\n");
    assert!(
        stderr(&out).contains(":2:5: invalid YAML"),
        "{}",
        stderr(&out)
    );
    // JSON does not read CR as a line break.
    let out = sect(&["-f", "json", "a"], b"{\"a\": 1,\r\"b\": @}");
    assert!(
        stderr(&out).contains(":1:15: invalid JSON"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn whole_json_lines_records() {
    // -w: the complete record, hits colored, -n on the record line.
    let out = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["--color", "always", "-n", "-f", "jsonl", "-w", "hit"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin
                .take()
                .unwrap()
                .write_all(b"{\"a\": 1}\n{\"a\": \"hit\", \"b\": 2}\n")?;
            c.wait_with_output()
        })
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("\x1b[1;31m\"hit\"\x1b[0m, \"b\": 2}\n"),
        "{text:?}"
    );
    assert!(text.contains("2"), "{text:?}");
    // CR LF stays; a .json file that holds JSON Lines is JSON Lines.
    check(
        &sect(
            &["-f", "jsonl", "-w", "hit"],
            b"{\"a\": \"hit\"}\r\n{\"b\": 1}\r\n",
        ),
        b"{\"a\": \"hit\"}\r\n",
        0,
    );
    let d = Dir::new("whole");
    let jsonl = d.file("r.json", b"{\"a\": 1}\n{\"b\": \"hit\"}\n");
    let yaml = d.file("y.yaml", b"k: hit\n");
    // Another format: an error for that input, the next input goes on.
    let out = sect(&["-w", "hit", &yaml, &jsonl], b"");
    check(
        &out,
        format!("==> {jsonl} <==\n{{\"b\": \"hit\"}}\n").as_bytes(),
        2,
    );
    assert!(
        stderr(&out).contains("--whole (-w) is only for JSON Lines input; this input is YAML"),
        "{}",
        stderr(&out)
    );
    // The prefilter skips records with no literal: the result is the same
    // as a run with no prefilter.
    let mut input = Vec::new();
    for i in 0..20_000 {
        input.extend_from_slice(format!("{{\"id\": {i}, \"tag\": \"t{}\"}}\n", i % 7).as_bytes());
    }
    input.extend_from_slice(b"{\"id\": 0, \"tag\": \"needle\"}\n");
    for args in [
        &["-f", "jsonl", "-w", "-e", "needle"][..],
        &["-f", "jsonl", "-w", "-v", "-e", "needle"],
        &["-f", "jsonl", "-w", "-c", "-e", "t3"],
        &["-f", "jsonl", "-w", "-c", "-v", "-e", "t3"],
    ] {
        same_as_no_prefilter(args, &input);
    }
    check(
        &sect(&["-f", "jsonl", "-w", "needle"], &input),
        b"{\"id\": 0, \"tag\": \"needle\"}\n",
        0,
    );
}

#[test]
fn whole_records_one_line_empty_and_blank_lines() {
    // Report 13, N3: in auto mode one JSON value on one line is a stream of
    // one record; an empty input is a stream of no record, with no message.
    let out = sect(&["-w", "a"], b"{\"a\":1}\n");
    check(&out, b"{\"a\":1}\n", 0);
    assert_eq!(stderr(&out), "");
    let out = sect(&["-w", "a"], b"");
    check(&out, b"", 1);
    assert_eq!(stderr(&out), "");
    let out = sect(&["-w", "a"], b"\n \n");
    check(&out, b"", 1);
    assert_eq!(stderr(&out), "");
    check(
        &sect(&["-w", "a"], b"{\"a\":1}\n{\"b\":2}\n"),
        b"{\"a\":1}\n",
        0,
    );
    // The same for a file with no extension (it is sniffed too).
    let d = Dir::new("whole-sniff");
    let one = d.file("one", b"{\"a\": \"hit\"}");
    let empty = d.file("empty", b"");
    check(&sect(&["-w", "hit", &one], b""), b"{\"a\": \"hit\"}\n", 0);
    let out = sect(&["-w", "hit", &empty], b"");
    check(&out, b"", 1);
    assert_eq!(stderr(&out), "");
    // A JSON document on more lines is not JSON Lines.
    let out = sect(&["-w", "a"], b"{\n\"a\": 1}\n");
    check(&out, b"", 2);
    assert!(
        stderr(&out).contains("--whole (-w) is only for JSON Lines input; this input is JSON"),
        "{}",
        stderr(&out)
    );
    // Report 13, N4: a blank line is not a record, also with -v.
    let input = b"{\"a\":1}\n\n{\"hit\":2}\n \n";
    check(
        &sect(&["-f", "jsonl", "-c", "-v", "-w", "hit"], input),
        b"1\n",
        0,
    );
    check(
        &sect(&["-f", "jsonl", "-v", "-w", "hit"], input),
        b"{\"a\":1}\n",
        0,
    );
    check(
        &sect(&["-f", "jsonl", "-v", "-w", "-o", "json", "hit"], input),
        b"{\"a\":1}\n",
        0,
    );
    // Without -w the blank lines stay (and the record with the selection
    // stays as `{}`).
    check(&sect(&["-f", "jsonl", "-c", "-v", "hit"], input), b"4\n", 0);
    // The prefilter path gives the same result with blank lines.
    let mut input = Vec::new();
    for i in 0..20_000 {
        input.extend_from_slice(format!("{{\"id\": {i}, \"tag\": \"t{}\"}}\n", i % 7).as_bytes());
        if i % 5 == 0 {
            input.extend_from_slice(b"\n \t\r\n");
        }
    }
    for args in [
        &["-f", "jsonl", "-w", "-v", "-e", "t3"][..],
        &["-f", "jsonl", "-w", "-c", "-v", "-e", "t3"],
        &["-f", "jsonl", "-w", "-n", "-v", "-e", "t3"],
    ] {
        same_as_no_prefilter(args, &input);
    }
    let out = sect(&["-f", "jsonl", "-w", "-c", "-v", "t3"], &input);
    check(&out, format!("{}\n", 20_000 - 20_000 / 7).as_bytes(), 0);
}

#[test]
fn whole_records_with_line_buffered_do_not_wait() {
    use std::io::{BufRead, BufReader};
    use std::time::Duration;
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(["-f", "jsonl", "--line-buffered", "-w", "hit"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"{\"a\": \"hit\"}\n").unwrap();
    input.flush().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(Duration::from_secs(5));
    drop(input);
    let _ = child.wait();
    assert_eq!(line.as_deref(), Ok("{\"a\": \"hit\"}\n"));
}
