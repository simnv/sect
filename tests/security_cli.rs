//! Security reviews 14 (astra and neon) through the binary: terminal safety
//! of labels and diagnostics, XML replacement encodings, and the order of
//! stdout and stderr (spec 9.1).

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("sect-sec-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn file(&self, name: &str, data: &[u8]) -> String {
        let path = self.0.join(name);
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

/// Runs sect with stdout and stderr on the same file: the bytes show the
/// order of the two streams.
fn sect_merged(dir: &Dir, args: &[&str], stdin: &[u8]) -> (String, i32) {
    let path = dir.0.join("merged.out");
    let file = fs::File::create(&path).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let status = child.wait().unwrap();
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_file(&path).unwrap();
    (text, status.code().unwrap())
}

/// True if `bytes` holds a C0 control other than LF, DEL, or a C1 control
/// in UTF-8.
fn has_control(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .chars()
        .any(|c| c.is_control() && c != '\n')
}

#[track_caller]
fn no_control(bytes: &[u8]) {
    assert!(
        !has_control(bytes),
        "control character in {:?}",
        String::from_utf8_lossy(bytes)
    );
}

// Windows does not permit control characters in file names, so the input
// files of this test cannot exist there.
#[cfg(unix)]
#[test]
fn file_names_show_controls_as_escapes() {
    // Reports 14 (astra M4, neon M-2 item 2): a file name reaches headers,
    // FILE:COUNT lines and -l lists with its control characters escaped.
    let d = Dir::new("names");
    let esc = d.file("a\x1b[31mRED\x1b[0m.txt", b"match\n");
    let c1 = d.file("b\u{9b}31m.txt", b"match\n");
    let lf = d.file("c\nd.txt", b"match\n");
    let dir = d.path();
    let out = sect(&["match", &esc, &c1, &lf], b"");
    assert_eq!(out.status.code(), Some(0));
    no_control(&out.stdout);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains(&format!("==> {dir}/a\\x1b[31mRED\\x1b[0m.txt <==\nmatch\n")),
        "{text:?}"
    );
    assert!(
        text.contains(&format!("==> {dir}/b\\u{{9b}}31m.txt <==\n")),
        "{text:?}"
    );
    assert!(
        text.contains(&format!("==> {dir}/c\\x0ad.txt <==\n")),
        "{text:?}"
    );
    let out = sect(&["-c", "match", &esc, &lf], b"");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{dir}/a\\x1b[31mRED\\x1b[0m.txt:1\n{dir}/c\\x0ad.txt:1\n")
    );
    let out = sect(&["-l", "match", &esc, &c1], b"");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{dir}/a\\x1b[31mRED\\x1b[0m.txt\n{dir}/b\\u{{9b}}31m.txt\n")
    );
    // -r: the walked names too.
    let out = sect(&["-r", "-l", "match", &dir], b"");
    no_control(&out.stdout);
    assert_eq!(String::from_utf8_lossy(&out.stdout).lines().count(), 3);
    // -o yaml: the comment header shows the same escape.
    let yaml = d.file("y\x1b[1m.yaml", b"match: 1\n");
    let out = sect(&["-o", "yaml", "match", &yaml, &esc], b"");
    no_control(&out.stdout);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("y\\x1b[1m.yaml <=="),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn diagnostics_show_controls_as_escapes() {
    let d = Dir::new("diag");
    let dir = d.path();
    // A file name in a message: one line, no control character.
    let missing = format!("{dir}/missing\x1b]0;X\x07\nsect: fake.txt");
    let out = sect(&["match", &missing], b"");
    assert_eq!(out.status.code(), Some(2));
    no_control(&out.stderr);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err:?}");
    assert!(
        err.contains("missing\\x1b]0;X\\x07\\x0asect: fake.txt"),
        "{err:?}"
    );
    // Report 14 (neon M-2 item 1): the XML encoding name.
    let xml = b"<?xml version=\"1.0\" encoding=\"\x1b]0;PWNED\x07\x1b[31m\nRED\"?>\n<a/>\n";
    let out = sect(&["-f", "xml", "a"], xml);
    assert_eq!(out.status.code(), Some(2));
    no_control(&out.stderr);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err:?}");
    assert!(
        err.contains("unknown encoding '\\x1b]0;PWNED\\x07\\x1b[31m\\x0aRED'"),
        "{err:?}"
    );
    // A C1 control in a pattern error.
    let out = sect(&["(\u{9b}"], b"");
    assert_eq!(out.status.code(), Some(2));
    no_control(&out.stderr);
}

#[test]
fn selected_content_stays_byte_exact() {
    // Spec 9.1: the content is not changed (as in grep and rg).
    let line = b"match \x1b]0;T\x07\x1b[31mRED\x1b[0m \xc2\x9b\n";
    let out = sect(&["match"], line);
    assert_eq!(out.stdout, line);
    let d = Dir::new("content");
    let a = d.file("a.txt", line);
    let b = d.file("b.txt", line);
    let out = sect(&["match", &a, &b], b"");
    let mut expected = format!("==> {a} <==\n").into_bytes();
    expected.extend_from_slice(line);
    expected.extend_from_slice(format!("\n==> {b} <==\n").as_bytes());
    expected.extend_from_slice(line);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&expected)
    );
}

#[test]
fn xml_replacement_encoding_is_unknown() {
    // Report 14 (neon L-1).
    let d = Dir::new("replacement");
    let bad = d.file(
        "repl1.xml",
        b"<?xml version=\"1.0\" encoding=\"iso-2022-kr\"?><a/>\n",
    );
    let good = d.file(
        "repl2.xml",
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><a>café</a>\n".as_bytes(),
    );
    let out = sect(&["-f", "xml", "a", &bad], b"");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("unknown encoding 'iso-2022-kr' in the XML declaration"),
        "{err:?}"
    );
    let out = sect(
        &[
            "-f",
            "xml",
            "--output-encoding",
            "same",
            "-o",
            "json",
            "a",
            &bad,
            &good,
        ],
        b"",
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "{\"a\":\"café\"}\n");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn output_comes_before_the_message_of_a_later_input() {
    // Report 14 (neon L-3 item 1): stdout is flushed before each report.
    let d = Dir::new("order");
    let sub = d.0.join("tree");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("a.txt"), b"hit\n").unwrap();
    fs::write(
        sub.join("b.xml"),
        b"<?xml version=\"1.0\" encoding=\"bogus\"?><a>hit</a>\n",
    )
    .unwrap();
    let tree = sub.to_string_lossy().into_owned();
    let (text, code) = sect_merged(&d, &["-r", "hit", &tree], b"");
    assert_eq!(code, 2);
    let at_output = text.find("==> ").expect("output");
    let at_message = text.find("sect: ").expect("message");
    assert!(at_output < at_message, "{text:?}");
    // The same for stdin after a file.
    let good = d.file("good.xml", b"<a>hit</a>\n");
    let (text, code) = sect_merged(
        &d,
        &["-f", "xml", "hit", &good, "-"],
        b"<?xml version=\"1.0\" encoding=\"bogus\"?><a>hit</a>\n",
    );
    assert_eq!(code, 2);
    let at_output = text.find("<a>hit</a>").expect("output");
    let at_message = text.find("sect: ").expect("message");
    assert!(at_output < at_message, "{text:?}");
}
