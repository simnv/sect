//! Format detection (spec section 6): the file extension, then a sniff of
//! the first bytes of the input.
//!
//! The sniff selects a structured format only on complete evidence inside
//! the window:
//!
//! - XML: the input starts with a complete XML declaration (`<?xml`, a
//!   space, attributes, `?>`) or a complete start tag (`<name`, attributes
//!   with quoted values, `>` or `/>`).
//! - JSON Lines: the first two non-blank lines are each one complete JSON
//!   value, and the first one is an object or an array. (A file of scalar
//!   lines, such as numbers, stays text.)
//! - JSON: the whole input is one complete JSON value (an object, an array
//!   or a scalar). An input longer than the window that is not JSON Lines
//!   is text: a value that the window cuts is not evidence.
//!
//! A wrong guess loses nothing: a whole document that the sniff selected
//! and that does not parse is read again as text (see `structured`).
//!
//! Everything else is text: YAML and TOML are never sniffed (TOML overlaps
//! INI files; YAML has no engine yet). The sniff needs more input only while
//! the evidence is open, so `tail -f log | sect x` starts at once on text.

use std::ffi::OsStr;
use std::path::Path;

use crate::format::{Query, Scope};

/// The size of the sniff window.
pub const SNIFF_LEN: usize = 16 * 1024;

/// A structured format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Json,
    Jsonl,
    Toml,
    Xml,
    /// No engine yet: text in `auto` mode.
    Yaml,
}

impl Kind {
    /// The name of the format in error messages.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Json => "JSON",
            Kind::Jsonl => "JSON Lines",
            Kind::Toml => "TOML",
            Kind::Xml => "XML",
            Kind::Yaml => "YAML",
        }
    }
}

/// The format that the extension of `path` names, if any (ASCII case is
/// ignored).
pub fn by_extension(path: &Path) -> Option<Kind> {
    let ext = path.extension().and_then(OsStr::to_str)?;
    let lower = ext.to_ascii_lowercase();
    Some(match lower.as_str() {
        "json" => Kind::Json,
        "jsonl" | "ndjson" => Kind::Jsonl,
        "toml" => Kind::Toml,
        "xml" => Kind::Xml,
        "yaml" | "yml" => Kind::Yaml,
        _ => return None,
    })
}

/// The result of a sniff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sniff {
    Text,
    Format(Kind),
    /// The window does not decide yet: read more.
    More,
}

/// Sniffs the start of an input. `window` is UTF-8 (converted if the input
/// has another encoding). `eof`: the window holds the whole input. `full`:
/// the window gets no more bytes (the raw input reached [`SNIFF_LEN`]).
pub fn sniff(window: &[u8], eof: bool, full: bool) -> Sniff {
    let done = eof || full || window.len() >= SNIFF_LEN;
    let window = window.strip_prefix(b"\xef\xbb\xbf").unwrap_or(window);
    let start = window
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(window.len());
    let rest = &window[start..];
    match rest.first() {
        None if done => Sniff::Text,
        None => Sniff::More,
        Some(b'<') => xml(rest, done),
        Some(b'{' | b'[') => json(rest, eof, done),
        Some(&b) if scalar_start(b) => json(rest, eof, done),
        Some(_) => Sniff::Text,
    }
}

fn xml(rest: &[u8], done: bool) -> Sniff {
    const DECL: &[u8] = b"<?xml";
    let more = if done { Sniff::Text } else { Sniff::More };
    if rest.len() <= DECL.len() && DECL.starts_with(rest) {
        return more;
    }
    let tag = if let Some(after) = rest.strip_prefix(DECL) {
        start_tag(after, true)
    } else {
        match rest[1..].first() {
            Some(&b) if name_start(b) => start_tag(&rest[1..], false),
            _ => Tag::No,
        }
    };
    match tag {
        Tag::Yes => Sniff::Format(Kind::Xml),
        Tag::No => Sniff::Text,
        Tag::Open => more,
    }
}

fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn name_char(b: u8) -> bool {
    name_start(b) || b.is_ascii_digit() || b == b'-' || b == b'.'
}

/// Whether `text` starts with a complete, plausible tag.
enum Tag {
    Yes,
    No,
    /// The window ends inside the tag.
    Open,
}

/// Checks a start tag after its `<` (`decl`: after `<?xml`): the name (not
/// for a declaration), then attributes `name="value"` or `name='value'`
/// with blanks before each, then `>` or `/>` (`?>` for a declaration, which
/// needs a blank after `xml` and one attribute at least).
fn start_tag(text: &[u8], decl: bool) -> Tag {
    let mut i = 0;
    if !decl {
        while text.get(i).is_some_and(|&b| name_char(b)) {
            i += 1;
        }
    }
    let mut attributes = 0;
    loop {
        let blank_start = i;
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let Some(&b) = text.get(i) else {
            return Tag::Open;
        };
        let end: &[u8] = if decl { b"?>" } else { b">" };
        if !decl && b == b'/' {
            return match text.get(i + 1) {
                Some(b'>') => Tag::Yes,
                Some(_) => Tag::No,
                None => Tag::Open,
            };
        }
        if b == end[0] {
            if decl && attributes == 0 {
                return Tag::No;
            }
            return match text.get(i..i + end.len()) {
                Some(found) if found == end => Tag::Yes,
                Some(_) => Tag::No,
                None => Tag::Open,
            };
        }
        // An attribute needs a blank before it.
        if i == blank_start || !name_start(b) {
            return Tag::No;
        }
        while text.get(i).is_some_and(|&b| name_char(b)) {
            i += 1;
        }
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match text.get(i) {
            Some(b'=') => i += 1,
            Some(_) => return Tag::No,
            None => return Tag::Open,
        }
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let quote = match text.get(i) {
            Some(&q @ (b'"' | b'\'')) => q,
            Some(_) => return Tag::No,
            None => return Tag::Open,
        };
        match text[i + 1..].iter().position(|&b| b == quote || b == b'<') {
            Some(k) if text[i + 1 + k] == quote => i += k + 2,
            Some(_) => return Tag::No,
            None => return Tag::Open,
        }
        attributes += 1;
    }
}

/// How a piece of the window parses as JSON.
#[derive(PartialEq, Eq)]
enum Parse {
    /// One complete value.
    Complete,
    /// A valid start of a value that the end of the piece cuts.
    Prefix,
    Invalid,
}

fn parse(piece: &[u8]) -> Parse {
    let never = |_: &[u8]| false;
    let query = Query {
        is_match: &never,
        keys: false,
        values: false,
        scope: Scope::Own,
    };
    match crate::json::select(piece, &query).error {
        None => Parse::Complete,
        Some(e) if e.offset >= piece.len() => Parse::Prefix,
        Some(_) => Parse::Invalid,
    }
}

/// Splits off the next non-blank line: `(line content, rest, complete)`.
/// `complete` is false if the line has no LF yet.
fn next_line(text: &[u8]) -> Option<(&[u8], &[u8], bool)> {
    let start = text.iter().position(|b| !b.is_ascii_whitespace())?;
    let text = &text[start..];
    Some(match memchr::memchr(b'\n', text) {
        Some(i) => (&text[..i], &text[i + 1..], true),
        None => (text, &text[text.len()..], false),
    })
}

fn json(rest: &[u8], eof: bool, done: bool) -> Sniff {
    let more = if done { Sniff::Text } else { Sniff::More };
    // JSON Lines (or one JSON value on one line).
    if let Some((first, after, complete)) = next_line(rest)
        && matches!(first.first(), Some(b'{' | b'['))
        && (complete || eof)
        && parse(first) == Parse::Complete
    {
        return match next_line(after) {
            None if eof => Sniff::Format(Kind::Json),
            None => more,
            Some((second, _, complete)) => match parse(second) {
                Parse::Complete if complete || eof => Sniff::Format(Kind::Jsonl),
                Parse::Invalid => Sniff::Text,
                _ if eof => Sniff::Text,
                _ => more,
            },
        };
    }
    // One value, over many lines or a scalar: complete only at the end of
    // the input. Before it, a start that is already invalid is text.
    if eof {
        return match parse(rest) {
            Parse::Complete => Sniff::Format(Kind::Json),
            _ => Sniff::Text,
        };
    }
    // A cut inside a line can split a token: a prefix of a valid value is
    // never invalid, so an invalid start is text at once, also before the
    // first line end (review: no wait on "[" with no line end).
    if parse(rest) == Parse::Invalid {
        return Sniff::Text;
    }
    more
}

/// True if a whole JSON document (white space removed at the start) has a
/// complete value on its first line and more than white space after that
/// line: a `.json` file that holds JSON Lines.
pub fn json_lines_in_json(text: &[u8]) -> bool {
    let start = text
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .unwrap_or(text.len());
    let rest = &text[start..];
    let Some(lf) = memchr::memchr(b'\n', rest) else {
        return false;
    };
    !rest[lf..]
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        && parse(&rest[..lf]) == Parse::Complete
}

/// True if `b` can start a JSON scalar.
fn scalar_start(b: u8) -> bool {
    matches!(b, b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_eof(text: &str) -> Sniff {
        sniff(text.as_bytes(), true, false)
    }

    #[test]
    fn extensions() {
        let ext = |p: &str| by_extension(Path::new(p));
        assert_eq!(ext("a.json"), Some(Kind::Json));
        assert_eq!(ext("dir/A.JSON"), Some(Kind::Json));
        assert_eq!(ext("a.jsonl"), Some(Kind::Jsonl));
        assert_eq!(ext("a.ndjson"), Some(Kind::Jsonl));
        assert_eq!(ext("Cargo.toml"), Some(Kind::Toml));
        assert_eq!(ext("pom.xml"), Some(Kind::Xml));
        assert_eq!(ext("a.yml"), Some(Kind::Yaml));
        assert_eq!(ext("a.yaml"), Some(Kind::Yaml));
        assert_eq!(ext("a.cfg"), None);
        assert_eq!(ext("json"), None);
        assert_eq!(ext(".json"), None);
    }

    #[test]
    fn json_and_json_lines() {
        assert_eq!(at_eof("{\"a\": 1}\n"), Sniff::Format(Kind::Json));
        assert_eq!(at_eof("\u{feff}  [1, 2]"), Sniff::Format(Kind::Json));
        assert_eq!(
            at_eof("{\n  \"a\": [1,\n 2]\n}\n"),
            Sniff::Format(Kind::Json)
        );
        assert_eq!(at_eof("{\"a\":1}\n{\"b\":2}\n"), Sniff::Format(Kind::Jsonl));
        assert_eq!(at_eof("[1]\r\n\r\n[2]"), Sniff::Format(Kind::Jsonl));
        // A complete scalar document (review minor item).
        assert_eq!(at_eof("42\n"), Sniff::Format(Kind::Json));
        assert_eq!(at_eof("\"\\u00e9\"\n"), Sniff::Format(Kind::Json));
        assert_eq!(at_eof("true"), Sniff::Format(Kind::Json));
        // Not complete evidence.
        assert_eq!(at_eof("1\n2\n"), Sniff::Text);
        assert_eq!(at_eof("\"a\"\n\"b\"\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\": 1\n"), Sniff::Text);
        assert_eq!(at_eof("[section]\nkey = 1\n"), Sniff::Text);
        assert_eq!(at_eof("[INFO] started\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\":1}\nnot json\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\":1}\n{\n\"b\":2}\n"), Sniff::Text);
        assert_eq!(at_eof("{ a }\n"), Sniff::Text);
        assert_eq!(at_eof("2024-01-01 start\n"), Sniff::Text);
        assert_eq!(at_eof("nullable\n"), Sniff::Text);
    }

    #[test]
    fn a_prefix_of_json_waits_and_an_invalid_start_does_not() {
        let line =
            br#"{"a": [1, -2.5e+3, true, false, null], "b\u00e9\n": {"c": "d\"e"}, "f": []}"#;
        for end in 1..line.len() {
            assert_eq!(
                sniff(&line[..end], false, false),
                Sniff::More,
                "{}",
                String::from_utf8_lossy(&line[..end])
            );
        }
        let pretty = b"[\n  {\"a\": 1},\n  {\"b\": \"x y\"}\n";
        for end in 1..pretty.len() {
            assert_eq!(sniff(&pretty[..end], false, false), Sniff::More);
        }
        assert_eq!(sniff(b"[needle no newline", false, false), Sniff::Text);
        assert_eq!(sniff(b"{master:0", false, false), Sniff::Text);
        assert_eq!(sniff(b"[1] x", false, false), Sniff::Text);
    }

    #[test]
    fn json_lines_in_a_json_file() {
        assert!(json_lines_in_json(b"{\"a\":1}\n{\"b\":2}\n"));
        assert!(json_lines_in_json(b"\n 1\r\n\r\n2"));
        assert!(json_lines_in_json(b"{\"a\":1}\nBAD\n"));
        assert!(!json_lines_in_json(b"{\"a\":1}\n\n"));
        assert!(!json_lines_in_json(b"{\"a\":1}"));
        assert!(!json_lines_in_json(b"{\n\"a\":1\n}\n{}\n"));
        assert!(!json_lines_in_json(b"[1,\n2]\n"));
    }

    #[test]
    fn needs_more_only_while_open() {
        assert_eq!(sniff(b"{\"a\":1}\n", false, false), Sniff::More);
        assert_eq!(sniff(b"{\"a\":1}\n{\"b\"", false, false), Sniff::More);
        assert_eq!(
            sniff(b"{\"a\":1}\n{\"b\":2}\n", false, false),
            Sniff::Format(Kind::Jsonl)
        );
        assert_eq!(sniff(b"{\n  \"a\": 1,\n", false, false), Sniff::More);
        assert_eq!(sniff(b"{\n  a\n", false, false), Sniff::Text);
        assert_eq!(sniff(b"interface x\n", false, false), Sniff::Text);
        assert_eq!(sniff(b"2024-01-01 x\n", false, false), Sniff::Text);
        assert_eq!(sniff(b"42\n", false, false), Sniff::More);
        assert_eq!(sniff(b"", false, false), Sniff::More);
        assert_eq!(sniff(b"  ", false, false), Sniff::More);
        assert_eq!(sniff(b"<", false, false), Sniff::More);
        assert_eq!(sniff(b"<?xm", false, false), Sniff::More);
        assert_eq!(sniff(b"<roo", false, false), Sniff::More);
        assert_eq!(sniff(b"<a b=\"c", false, false), Sniff::More);
    }

    #[test]
    fn a_full_window_without_complete_evidence_is_text() {
        // The review case: an incomplete value at the window limit.
        let mut pretty = b"[\n".to_vec();
        while pretty.len() < SNIFF_LEN {
            pretty.extend_from_slice(b"1,\n");
        }
        assert_eq!(sniff(&pretty, false, false), Sniff::Text);
        let mut line = b"[".to_vec();
        while line.len() < SNIFF_LEN {
            line.extend_from_slice("\"vàlue\",".as_bytes());
        }
        assert_eq!(sniff(&line[..SNIFF_LEN], false, false), Sniff::Text);
        let mut records = b"{\"a\":1}\n{\"b\":\"".to_vec();
        records.resize(SNIFF_LEN, b'x');
        assert_eq!(sniff(&records, false, false), Sniff::Text);
        let mut tag = b"<a b=\"".to_vec();
        tag.resize(SNIFF_LEN, b'x');
        assert_eq!(sniff(&tag, false, false), Sniff::Text);
    }

    #[test]
    fn xml() {
        assert_eq!(
            at_eof("<?xml version=\"1.0\"?><a/>"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("<?xml version='1.0' encoding=\"x\" ?>"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("\n<project>\n</project>\n"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("<svg xmlns=\"x\" a = 'b'\n  c=\"d\">"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(at_eof("<a/>"), Sniff::Format(Kind::Xml));
        assert_eq!(at_eof("<ns:a>"), Sniff::Format(Kind::Xml));
        // Not a complete plausible start tag.
        assert_eq!(at_eof("<note to self: needle\n"), Sniff::Text);
        assert_eq!(at_eof("<a b=c>"), Sniff::Text);
        assert_eq!(at_eof("<a b=\"c\"d=\"e\">"), Sniff::Text);
        assert_eq!(at_eof("<a b=\"<\">"), Sniff::Text);
        assert_eq!(at_eof("<a / >"), Sniff::Text);
        assert_eq!(at_eof("<?xml?>"), Sniff::Text);
        assert_eq!(at_eof("<?xml version=\"1.0\""), Sniff::Text);
        assert_eq!(at_eof("<?xml-stylesheet href=\"a\"?>"), Sniff::Text);
        assert_eq!(at_eof("<!DOCTYPE html>"), Sniff::Text);
        assert_eq!(at_eof("<1>"), Sniff::Text);
        assert_eq!(at_eof("< a>"), Sniff::Text);
        assert_eq!(at_eof("<"), Sniff::Text);
        assert_eq!(at_eof("<abc"), Sniff::Text);
        assert_eq!(at_eof("<a=b>"), Sniff::Text);
    }

    #[test]
    fn text_inputs() {
        for text in [
            "",
            "\n\n",
            "!\nversion 15.2\ninterface Gi0/1\n",
            "---\na: 1\n",
            "a = 1\n[b]\n",
            "2024-01-01 12:00:00 INFO start\n",
            "Hello, world.\n",
        ] {
            assert_eq!(at_eof(text), Sniff::Text, "{text:?}");
        }
    }
}
