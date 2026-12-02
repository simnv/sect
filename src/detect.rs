//! Format detection (spec section 6): the file extension, then a sniff of
//! the first bytes of the input.
//!
//! The sniff selects a structured format only on strong evidence:
//!
//! - XML: the input starts with an XML declaration (`<?xml` and a space) or
//!   with a root tag (`<name` followed by a space, `>` or `/`).
//! - JSON Lines: the first two non-blank lines are each one complete JSON
//!   value, and the first one is an object or an array.
//! - JSON: the input starts with `{` or `[` and is one complete JSON value,
//!   or the first 16 KiB are a valid start of one.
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
        Some(_) => Sniff::Text,
    }
}

fn xml(rest: &[u8], done: bool) -> Sniff {
    const DECL: &[u8] = b"<?xml";
    if rest.len() <= DECL.len() && DECL.starts_with(rest) {
        return if done { Sniff::Text } else { Sniff::More };
    }
    if let Some(after) = rest.strip_prefix(DECL) {
        return match after[0] {
            b' ' | b'\t' | b'\r' | b'\n' => Sniff::Format(Kind::Xml),
            _ => Sniff::Text,
        };
    }
    let name_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80;
    let name_char = |b: u8| name_start(b) || b.is_ascii_digit() || b == b'-' || b == b'.';
    if !rest.get(1).is_some_and(|&b| name_start(b)) {
        return if rest.len() == 1 && !done {
            Sniff::More
        } else {
            Sniff::Text
        };
    }
    match rest[2..].iter().find(|&&b| !name_char(b)) {
        Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') => Sniff::Format(Kind::Xml),
        Some(_) => Sniff::Text,
        None if done => Sniff::Text,
        None => Sniff::More,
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
    // JSON Lines (or one JSON value on one line).
    if let Some((first, after, complete)) = next_line(rest)
        && (complete || eof)
        && parse(first) == Parse::Complete
    {
        return match next_line(after) {
            None if eof => Sniff::Format(Kind::Json),
            None if done => Sniff::Format(Kind::Jsonl),
            None => Sniff::More,
            Some((second, _, complete)) => match parse(second) {
                Parse::Complete if complete || eof => Sniff::Format(Kind::Jsonl),
                Parse::Complete | Parse::Prefix if !eof && !done => Sniff::More,
                // The window ends inside the second record.
                Parse::Complete | Parse::Prefix if !complete && !eof => Sniff::Format(Kind::Jsonl),
                _ => Sniff::Text,
            },
        };
    }
    // One value over many lines. A cut inside a line can split a token, so
    // check only complete lines unless the window has no line end at all.
    let cut = if eof {
        rest.len()
    } else {
        match memchr::memrchr(b'\n', rest) {
            Some(i) => i + 1,
            None if done => rest.len(),
            None => return Sniff::More,
        }
    };
    match parse(&rest[..cut]) {
        Parse::Invalid => Sniff::Text,
        Parse::Complete if eof => Sniff::Format(Kind::Json),
        // A truncated value is not strong evidence.
        Parse::Prefix if eof => Sniff::Text,
        _ if done => Sniff::Format(Kind::Json),
        _ => Sniff::More,
    }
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
        // Not strong evidence.
        assert_eq!(at_eof("42\n"), Sniff::Text);
        assert_eq!(at_eof("\"text\"\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\": 1\n"), Sniff::Text);
        assert_eq!(at_eof("[section]\nkey = 1\n"), Sniff::Text);
        assert_eq!(at_eof("[INFO] started\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\":1}\nnot json\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\":1}\n{\n\"b\":2}\n"), Sniff::Text);
        assert_eq!(at_eof("{ a }\n"), Sniff::Text);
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
        assert_eq!(sniff(b"", false, false), Sniff::More);
        assert_eq!(sniff(b"  ", false, false), Sniff::More);
        assert_eq!(sniff(b"<", false, false), Sniff::More);
        assert_eq!(sniff(b"<?xm", false, false), Sniff::More);
        assert_eq!(sniff(b"<roo", false, false), Sniff::More);
    }

    #[test]
    fn a_full_window_decides() {
        let mut pretty = b"{\n".to_vec();
        while pretty.len() < SNIFF_LEN {
            pretty.extend_from_slice(b"  \"key\": \"value \\u00e9\",\n");
        }
        assert_eq!(sniff(&pretty, false, false), Sniff::Format(Kind::Json));
        // One long line, cut inside a string.
        let mut line = b"[".to_vec();
        while line.len() < SNIFF_LEN {
            line.extend_from_slice("\"vàlue\",".as_bytes());
        }
        assert_eq!(
            sniff(&line[..SNIFF_LEN], false, false),
            Sniff::Format(Kind::Json)
        );
        assert_eq!(
            sniff(&line[..SNIFF_LEN + 1], false, false),
            Sniff::Format(Kind::Json)
        );
        // JSON Lines cut inside the second record.
        let mut records = b"{\"a\":1}\n{\"b\":\"".to_vec();
        records.resize(SNIFF_LEN, b'x');
        assert_eq!(sniff(&records, false, false), Sniff::Format(Kind::Jsonl));
    }

    #[test]
    fn xml() {
        assert_eq!(
            at_eof("<?xml version=\"1.0\"?><a/>"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("\n<project>\n</project>\n"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(at_eof("<svg xmlns=\"x\"/>"), Sniff::Format(Kind::Xml));
        assert_eq!(at_eof("<a/>"), Sniff::Format(Kind::Xml));
        assert_eq!(at_eof("<ns:a>"), Sniff::Format(Kind::Xml));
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
