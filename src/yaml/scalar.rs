//! Scalar scanning and decoding.
//!
//! The scanner only finds the extent of a scalar. The text for the matcher
//! is made later, and only when the query tests that token: a scalar that
//! needs no decoding (one line, no escapes) is given as a borrowed slice of
//! the input; the others are decoded into one reused buffer. Quoted and block
//! scalars are decoded by running the same scan function again with an output
//! buffer, so the scan and the decode cannot disagree.

use super::cursor::{Cursor, Result, err, is_blank, is_blankz, is_break, is_breakz};

/// The extent of a quoted scalar.
pub(crate) struct Quoted {
    /// One byte after the closing quote.
    pub end: usize,
    /// True if the decoded text is the bytes between the quotes.
    pub simple: bool,
}

/// Scans a single- or double-quoted scalar that starts at the cursor, and
/// appends its decoded text to `out` if given. `indent` is the indentation
/// of the enclosing block (continuation lines must not be less indented).
pub(crate) fn quoted(
    c: &mut Cursor<'_>,
    indent: isize,
    single: bool,
    mut out: Option<&mut Vec<u8>>,
) -> Result<Quoted> {
    let start = c.pos;
    let quote = if single { b'\'' } else { b'"' };
    c.pos += 1;
    let mut simple = true;
    let mut leading_break = false;
    let mut trailing_breaks = 0usize;
    loop {
        if c.col() == 0 && c.is_document_indicator() {
            return err(start, "found a document indicator inside a quoted scalar");
        }
        if c.peek() == 0 {
            return Err(super::cursor::Error {
                offset: start,
                msg: "found the end of the input inside a quoted scalar",
                quoted_eof: true,
            });
        }
        if (c.col() as isize) < indent {
            return err(start, "invalid indentation in a quoted scalar");
        }
        let mut leading_blanks = false;
        // Non-blank characters.
        loop {
            let ch = c.peek();
            if is_blankz(ch) {
                break;
            }
            if ch == quote {
                if single && c.at(1) == b'\'' {
                    simple = false;
                    push(&mut out, b"'");
                    c.pos += 2;
                    continue;
                }
                break;
            }
            if !single && ch == b'\\' {
                simple = false;
                if is_break(c.at(1)) {
                    c.pos += 1;
                    c.skip_break();
                    leading_blanks = true;
                    break;
                }
                escape(c, &mut out)?;
                continue;
            }
            let from = c.pos;
            let s = c.s;
            let mut i = from + 1;
            while i < s.len() && !is_blankz(s[i]) && s[i] != quote && s[i] != b'\\' {
                i += 1;
            }
            c.pos = i;
            push(&mut out, &s[from..i]);
        }
        if c.peek() == quote {
            break;
        }
        // Blanks and line breaks.
        let mut ws = c.pos..c.pos;
        loop {
            let ch = c.peek();
            if is_blank(ch) {
                if leading_blanks {
                    if ch == b'\t' && (c.col() as isize) < indent {
                        return err(c.pos, "a tab cannot be used as indentation");
                    }
                } else {
                    if ws.is_empty() {
                        ws.start = c.pos;
                    }
                    ws.end = c.pos + 1;
                }
                c.pos += 1;
            } else if is_break(ch) {
                simple = false;
                if leading_blanks {
                    trailing_breaks += 1;
                } else {
                    ws = c.pos..c.pos;
                    leading_break = true;
                    leading_blanks = true;
                }
                c.skip_break();
            } else {
                break;
            }
        }
        // Join the blanks or fold the line breaks.
        if leading_blanks {
            if leading_break && trailing_breaks == 0 {
                push(&mut out, b" ");
            } else {
                newlines(&mut out, trailing_breaks);
            }
            leading_break = false;
            trailing_breaks = 0;
        } else {
            push(&mut out, &c.s[ws]);
        }
    }
    c.pos += 1;
    Ok(Quoted { end: c.pos, simple })
}

/// Decodes one escape sequence (the cursor is at the backslash).
fn escape(c: &mut Cursor<'_>, out: &mut Option<&mut Vec<u8>>) -> Result<()> {
    let code_len = match c.at(1) {
        b'x' => 2,
        b'u' => 4,
        b'U' => 8,
        e => {
            let ch: &[u8] = match e {
                b'0' => b"\0",
                b'a' => b"\x07",
                b'b' => b"\x08",
                b't' | b'\t' => b"\t",
                b'n' => b"\n",
                b'v' => b"\x0b",
                b'f' => b"\x0c",
                b'r' => b"\r",
                b'e' => b"\x1b",
                b' ' => b" ",
                b'"' => b"\"",
                b'/' => b"/",
                b'\\' => b"\\",
                b'N' => "\u{85}".as_bytes(),
                b'_' => "\u{a0}".as_bytes(),
                b'L' => "\u{2028}".as_bytes(),
                b'P' => "\u{2029}".as_bytes(),
                _ => return err(c.pos, "unknown escape character in a quoted scalar"),
            };
            push(out, ch);
            c.pos += 2;
            return Ok(());
        }
    };
    let mut value = 0u32;
    for i in 0..code_len {
        let d = match (c.at(2 + i) as char).to_digit(16) {
            Some(d) => d,
            None => return err(c.pos, "expected a hexadecimal digit in an escape"),
        };
        value = (value << 4) | d;
    }
    let Some(ch) = char::from_u32(value) else {
        return err(c.pos, "invalid Unicode character in an escape");
    };
    push(out, ch.encode_utf8(&mut [0; 4]).as_bytes());
    c.pos += 2 + code_len;
    Ok(())
}

/// The extent of a block scalar.
pub(crate) struct Block {
    /// One byte after the last non-blank character of the content, or after
    /// the header if the content is empty.
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chomp {
    Strip,
    Clip,
    Keep,
}

/// Scans a literal (`|`) or folded (`>`) block scalar that starts at the
/// cursor, and appends its decoded text to `out` if given. `indent` is the
/// indentation of the enclosing block. The cursor ends at the first byte
/// that is not a part of the scalar.
pub(crate) fn block(
    c: &mut Cursor<'_>,
    indent: isize,
    mut out: Option<&mut Vec<u8>>,
) -> Result<Block> {
    let start = c.pos;
    let header_line = c.line_start;
    let literal = c.peek() == b'|';
    c.pos += 1;
    let mut chomp = Chomp::Clip;
    let mut increment = 0usize;
    let chomp_of = |b: u8| if b == b'+' { Chomp::Keep } else { Chomp::Strip };
    match c.peek() {
        b'+' | b'-' => {
            chomp = chomp_of(c.peek());
            c.pos += 1;
            if c.peek().is_ascii_digit() {
                if c.peek() == b'0' {
                    return err(start, "the indentation indicator of a block scalar is 0");
                }
                increment = usize::from(c.peek() - b'0');
                c.pos += 1;
            }
        }
        b'0' => return err(start, "the indentation indicator of a block scalar is 0"),
        d @ b'1'..=b'9' => {
            increment = usize::from(d - b'0');
            c.pos += 1;
            if matches!(c.peek(), b'+' | b'-') {
                chomp = chomp_of(c.peek());
                c.pos += 1;
            }
        }
        _ => {}
    }
    let header_end = c.pos;
    c.skip_ws_to_eol(true)?;
    if !is_breakz(c.peek()) {
        return err(
            start,
            "expected a comment or a line break after a block scalar header",
        );
    }
    if is_break(c.peek()) {
        c.skip_break();
    }
    if c.peek() == b'\t' {
        return err(start, "the content of a block scalar starts with a tab");
    }

    let mut trailing_breaks = 0usize;
    let width = if increment > 0 {
        let width = if indent >= 0 {
            indent as usize + increment
        } else {
            increment
        };
        skip_indent(c, width, &mut trailing_breaks);
        width
    } else {
        // The first non-empty line sets the indentation.
        let mut max = 0;
        loop {
            while c.peek() == b' ' {
                c.pos += 1;
            }
            max = max.max(c.col());
            if is_break(c.peek()) {
                c.skip_break();
                trailing_breaks += 1;
            } else {
                break;
            }
        }
        let width = max.max((indent + 1) as usize);
        if indent > 0 { width.max(1) } else { width }
    };

    if c.at_end() {
        if chomp == Chomp::Keep {
            if trailing_breaks == 0 && c.line_start > header_line && c.col() > 0 {
                newlines(&mut out, 1);
            } else {
                newlines(&mut out, trailing_breaks);
            }
        }
        return Ok(Block { end: header_end });
    }
    if c.col() < width && (c.col() as isize) > indent {
        return err(c.pos, "wrongly indented line in a block scalar");
    }

    let mut end = header_end;
    let mut leading_break = false;
    let mut leading_blank = false;
    // The last content line ends the input with no line break: no final
    // LF in the text (spec 7).
    let mut unbroken = false;
    while c.col() == width && !is_breakz(c.peek()) {
        if width == 0 && c.is_document_indicator() {
            break;
        }
        let trailing_blank = is_blank(c.peek());
        if !literal && leading_break && !leading_blank && !trailing_blank {
            if trailing_breaks == 0 {
                push(&mut out, b" ");
            }
            newlines(&mut out, trailing_breaks);
        } else {
            newlines(&mut out, usize::from(leading_break) + trailing_breaks);
        }
        trailing_breaks = 0;
        leading_blank = trailing_blank;

        let from = c.pos;
        c.skip_line()?;
        let (s, to) = (c.s, c.pos);
        push(&mut out, &s[from..to]);
        // A content line ends the scalar range, with its trailing blanks.
        end = to;
        leading_break = true;
        if !is_break(c.peek()) {
            unbroken = c.at_end();
            break;
        }
        c.skip_break();
        skip_indent(c, width, &mut trailing_breaks);
        if c.at_end() && c.col() >= width.max(1) {
            trailing_breaks += 1;
        }
    }
    if chomp != Chomp::Strip && leading_break && !unbroken {
        newlines(&mut out, 1);
    }
    if chomp == Chomp::Keep {
        newlines(&mut out, trailing_breaks);
    }
    Ok(Block { end })
}

/// Skips the indentation (up to `width` spaces) and the empty lines.
fn skip_indent(c: &mut Cursor<'_>, width: usize, breaks: &mut usize) {
    loop {
        while c.col() < width && c.peek() == b' ' {
            c.pos += 1;
        }
        if is_break(c.peek()) {
            c.skip_break();
            *breaks += 1;
        } else {
            break;
        }
    }
}

/// Decodes a multi-line plain scalar: the lines are trimmed, one line break
/// becomes a space, and each further empty line a line feed.
pub(crate) fn fold_plain(raw: &[u8], out: &mut Vec<u8>) {
    let mut first = true;
    let mut breaks = 0usize;
    let mut rest = raw;
    loop {
        let (line, next) = match memchr::memchr2(b'\n', b'\r', rest) {
            Some(i) => {
                let skip = if rest[i] == b'\r' && rest.get(i + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                (&rest[..i], Some(&rest[i + skip..]))
            }
            None => (rest, None),
        };
        let line = trim(line);
        if first {
            out.extend_from_slice(line);
            first = false;
        } else if line.is_empty() {
            breaks += 1;
        } else {
            if breaks == 0 {
                out.push(b' ');
            }
            out.extend(std::iter::repeat_n(b'\n', breaks));
            out.extend_from_slice(line);
            breaks = 0;
        }
        match next {
            Some(n) => rest = n,
            None => return,
        }
    }
}

fn trim(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s
        && is_blank(*first)
    {
        s = rest;
    }
    while let [rest @ .., last] = s
        && is_blank(*last)
    {
        s = rest;
    }
    s
}

#[inline]
fn push(out: &mut Option<&mut Vec<u8>>, bytes: &[u8]) {
    if let Some(o) = out {
        o.extend_from_slice(bytes);
    }
}

#[inline]
fn newlines(out: &mut Option<&mut Vec<u8>>, n: usize) {
    if let Some(o) = out {
        o.extend(std::iter::repeat_n(b'\n', n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dq(s: &str) -> String {
        let mut out = Vec::new();
        let mut c = Cursor::new(s.as_bytes(), 0, 0);
        quoted(&mut c, -1, s.starts_with('\''), Some(&mut out)).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn blk(s: &str) -> (String, usize) {
        let mut out = Vec::new();
        let mut c = Cursor::new(s.as_bytes(), 0, 0);
        let b = block(&mut c, -1, Some(&mut out)).unwrap();
        (String::from_utf8(out).unwrap(), b.end)
    }

    #[test]
    fn quoted_scalars() {
        assert_eq!(dq(r#""a\tbé\x41\"""#), "a\tbéA\"");
        assert_eq!(dq("'it''s'"), "it's");
        assert_eq!(dq("\"a\n  b\n\n  c\""), "a b\nc");
        assert_eq!(dq("\"a \\\n  b\""), "a b");
        assert_eq!(dq("\"a\\\n  b\""), "ab");
        assert_eq!(dq("' a  b '"), " a  b ");
        assert_eq!(dq("\"a\r\n b\""), "a b");
    }

    #[test]
    fn bad_quoted_scalars() {
        for s in ["\"abc", "'abc", r#""\q""#, r#""\x4""#, r#""\uD800""#] {
            let mut c = Cursor::new(s.as_bytes(), 0, 0);
            assert!(
                quoted(&mut c, -1, s.starts_with('\''), None).is_err(),
                "{s}"
            );
        }
    }

    #[test]
    fn block_scalars() {
        assert_eq!(blk("|\n a\n b\n\n"), ("a\nb\n".into(), 7));
        // No line break after the last line: no final line feed.
        assert_eq!(blk("|\n a\n b"), ("a\nb".into(), 7));
        assert_eq!(blk("|+\n a"), ("a".into(), 5));
        assert_eq!(blk(">\n a\n b"), ("a b".into(), 7));
        assert_eq!(blk("|-\n a\n b\n"), ("a\nb".into(), 8));
        assert_eq!(blk("|+\n a\n\n"), ("a\n\n".into(), 5));
        assert_eq!(blk(">\n a\n b\n\n c\n"), ("a b\nc\n".into(), 11));
        assert_eq!(blk(">\n a\n   b\n c\n"), ("a\n  b\nc\n".into(), 12));
        assert_eq!(blk("| # c\n"), (String::new(), 1));
        assert_eq!(blk("|2\n   a\n"), (" a\n".into(), 7));
        assert_eq!(blk("|\r\n a\r\n b\r\n"), ("a\nb\n".into(), 9));
        // The last line has no line break: no final LF (spec 7).
        assert_eq!(blk("|\n a"), ("a".into(), 4));
        assert_eq!(blk("|+\n a\n b"), ("a\nb".into(), 8));
        assert_eq!(blk(">\n a\n b"), ("a b".into(), 7));
        assert_eq!(blk(">-\n a"), ("a".into(), 5));
        assert_eq!(blk("|\n a\n"), ("a\n".into(), 4));
    }

    #[test]
    fn plain_folding() {
        let mut out = Vec::new();
        fold_plain(b"a b\n  c\n\n\n  d  e", &mut out);
        assert_eq!(out, b"a b c\n\nd  e");
    }
}
