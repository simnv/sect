//! Select members of one JSON document by their original byte ranges.
//!
//! The walker keeps one frame per open container and the selected spans,
//! including hits that are provisional until their scope closes. The matcher
//! borrows plain tokens and uses one scratch buffer for enabled escaped
//! strings and keys. Its capacity depends on the largest such token.

use std::ops::Range;

use memchr::memchr2;

use crate::format::{FormatError, Query, Scope, Selection};

const BOM: &[u8] = b"\xef\xbb\xbf";

/// Select from one JSON document, preserving completed selections on error.
pub fn select(input: &[u8], query: &Query<'_>) -> Selection {
    let mut walker = Walker::new(input, query);
    if let Err(error) = walker.document() {
        retain_completed(&mut walker.selection, error.offset);
        walker.selection.error = Some(FormatError {
            offset: error.offset,
            message: error.message.into(),
        });
    }
    walker.selection
}

/// Reads one string for conversion, with the same surrogate policy as selection.
pub(crate) fn conversion_string(
    input: &[u8],
    start: usize,
    decode: bool,
) -> Option<(usize, std::borrow::Cow<'_, str>)> {
    use std::borrow::Cow;

    let query = Query {
        is_match: &|_| false,
        keys: false,
        values: false,
        scope: Scope::Own,
    };
    let mut walker = Walker::new(input, &query);
    walker.pos = start;
    walker.string(decode).ok()?;
    let value = if !decode {
        Cow::Borrowed("")
    } else if walker.decoded.is_empty() {
        Cow::Borrowed(std::str::from_utf8(&input[start + 1..walker.pos - 1]).ok()?)
    } else {
        Cow::Owned(String::from_utf8(walker.decoded).ok()?)
    };
    Some((walker.pos, value))
}

#[derive(Debug)]
struct SyntaxError {
    offset: usize,
    message: &'static str,
}

type ParseResult<T> = Result<T, SyntaxError>;

fn syntax(offset: usize, message: &'static str) -> SyntaxError {
    SyntaxError { offset, message }
}

struct Frame {
    start: usize,
    selected: bool,
    object: bool,
}

struct Walker<'input, 'query> {
    input: &'input [u8],
    query: &'query Query<'query>,
    pos: usize,
    decoded: Vec<u8>,
    frames: Vec<Frame>,
    selection: Selection,
}

impl<'input, 'query> Walker<'input, 'query> {
    fn new(input: &'input [u8], query: &'query Query<'query>) -> Self {
        Self {
            input,
            query,
            pos: if input.starts_with(BOM) { BOM.len() } else { 0 },
            decoded: Vec::new(),
            frames: Vec::new(),
            selection: Selection::default(),
        }
    }

    fn document(&mut self) -> ParseResult<()> {
        let next = self.skip_space();
        let mut first = self.value(next, self.pos, false)?;

        while let Some(frame) = self.frames.last() {
            let object = frame.object;
            let closing = if object { b'}' } else { b']' };
            let mut next = self.skip_space();
            if next == closing {
                self.pos += 1;
                if let Some(frame) = self.frames.pop() {
                    self.close(frame.start, frame.selected);
                }
                first = false;
                continue;
            }

            if !first {
                if next != b',' {
                    return Err(syntax(self.pos, missing_delimiter(object)));
                }
                self.pos += 1;
                next = self.skip_space();
            }

            let start = self.pos;
            let mut selected = false;
            if object {
                if next != b'"' {
                    return Err(syntax(self.pos, "expected a quoted object key"));
                }
                if self.string(self.query.keys)? {
                    selected = self.hit(start..self.pos);
                }
                if self.skip_space() != b':' {
                    return Err(syntax(self.pos, "expected ':' after object key"));
                }
                self.pos += 1;
                next = self.skip_space();
            }
            first = self.value(next, start, selected)?;
        }

        self.skip_space();
        if self.pos < self.input.len() {
            return Err(syntax(self.pos, "unexpected text after JSON value"));
        }
        Ok(())
    }

    // Returns true when the cursor has entered a container and expects its first child.
    fn value(&mut self, byte: u8, member_start: usize, mut selected: bool) -> ParseResult<bool> {
        let start = self.pos;
        let matched = match byte {
            b'{' | b'[' => {
                self.pos += 1;
                self.frames.push(Frame {
                    start: member_start,
                    selected,
                    object: byte == b'{',
                });
                return Ok(true);
            }
            b'"' => self.string(self.query.values)?,
            _ => {
                match byte {
                    b'n' => self.literal(b"null")?,
                    b't' => self.literal(b"true")?,
                    b'f' => self.literal(b"false")?,
                    b'-' | b'0'..=b'9' => {
                        self.number()?;
                        // EOF can complete a root number. Inside an open container
                        // it might instead be a cut in the middle of a number.
                        if self.pos == self.input.len()
                            && let Some(frame) = self.frames.last()
                        {
                            return Err(syntax(self.pos, missing_delimiter(frame.object)));
                        }
                    }
                    _ => return Err(syntax(self.pos, "expected a JSON value")),
                }
                self.query.values && (self.query.is_match)(&self.input[start..self.pos])
            }
        };
        if matched {
            selected |= self.hit(start..self.pos);
        }
        if selected {
            self.selection.members.push(member_start..self.pos);
        }
        Ok(false)
    }

    fn string(&mut self, enabled: bool) -> ParseResult<bool> {
        let start = self.pos + 1;
        let end = string_chunk(self.input, start)?;
        self.pos = end + 1;
        if self.input[end] == b'"' {
            return Ok(enabled && (self.query.is_match)(&self.input[start..end]));
        }
        self.escaped_string(enabled, start..end)
    }

    fn escaped_string(&mut self, enabled: bool, prefix: Range<usize>) -> ParseResult<bool> {
        if enabled {
            self.decoded.clear();
            self.decoded.extend_from_slice(&self.input[prefix]);
        }
        loop {
            let byte = self.byte();
            match byte {
                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {
                    if enabled {
                        self.decoded.push(match byte {
                            b'b' => b'\x08',
                            b'f' => b'\x0c',
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            _ => byte,
                        });
                    }
                }
                b'u' => {
                    let unit = hex_escape(self.input, self.pos + 1)?;
                    self.pos += 4;
                    if enabled {
                        let decoded = self.unicode_escape(unit);
                        self.decoded
                            .extend_from_slice(decoded.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                }
                _ if self.pos == self.input.len() => {
                    return Err(syntax(self.pos, "unfinished string escape"));
                }
                _ => return Err(syntax(self.pos, "invalid string escape")),
            }

            let start = self.pos + 1;
            let end = string_chunk(self.input, start)?;
            self.pos = end + 1;
            if enabled {
                self.decoded.extend_from_slice(&self.input[start..end]);
            }
            if self.input[end] == b'"' {
                return Ok(enabled && (self.query.is_match)(&self.decoded));
            }
        }
    }

    // The cursor is on the last digit of the first unit. Only a low surrogate
    // directly after a high one extends this escape.
    fn unicode_escape(&mut self, unit: u16) -> char {
        let mut code = u32::from(unit);
        if (0xd800..=0xdbff).contains(&unit)
            && self.input[self.pos + 1..].starts_with(b"\\u")
            && let Ok(low) = hex_escape(self.input, self.pos + 3)
            && (0xdc00..=0xdfff).contains(&low)
        {
            code = 0x10000 + (u32::from(unit - 0xd800) << 10) + u32::from(low - 0xdc00);
            self.pos += 6;
        }
        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
    }

    fn literal(&mut self, literal: &[u8]) -> ParseResult<()> {
        let remaining = &self.input[self.pos..];
        if !remaining.starts_with(literal) {
            let offset = remaining
                .iter()
                .zip(literal)
                .position(|(actual, expected)| actual != expected)
                .unwrap_or(remaining.len());
            return Err(syntax(self.pos + offset, "invalid JSON literal"));
        }
        self.pos += literal.len();
        Ok(())
    }

    fn number(&mut self) -> ParseResult<()> {
        let mut end = self.pos;
        if self.input[end] == b'-' {
            end += 1;
        }
        match self.input.get(end) {
            Some(b'0') => {
                end += 1;
                if self.input.get(end).is_some_and(u8::is_ascii_digit) {
                    return Err(syntax(end, "leading zero in number"));
                }
            }
            Some(b'1'..=b'9') => end = digit_end(self.input, end + 1),
            _ => return Err(syntax(end, "expected a digit")),
        }
        if self.input.get(end) == Some(&b'.') {
            end = self.required_digits(end + 1)?;
        }
        if matches!(self.input.get(end), Some(b'e' | b'E')) {
            end += 1;
            if matches!(self.input.get(end), Some(b'+' | b'-')) {
                end += 1;
            }
            end = self.required_digits(end)?;
        }
        self.pos = end;
        Ok(())
    }

    fn required_digits(&self, start: usize) -> ParseResult<usize> {
        let end = digit_end(self.input, start);
        if end == start {
            return Err(syntax(start, "expected a digit"));
        }
        Ok(end)
    }

    fn hit(&mut self, span: Range<usize>) -> bool {
        self.selection.hits.push(span);
        let target = match self.query.scope {
            Scope::Own | Scope::Parent(0) => return true,
            Scope::Parent(levels) => self.frames.len().saturating_sub(levels as usize).max(1),
            Scope::Top => 1,
        };
        // Frame zero is the document root. It has no member span.
        if let Some(frame) = self.frames.get_mut(target) {
            frame.selected = true;
            false
        } else {
            true
        }
    }

    fn close(&mut self, start: usize, selected: bool) {
        if selected {
            let members = &mut self.selection.members;
            // Descendants close first. Drop only the trailing ranges inside
            // this member, and keep their hits for coloring.
            while members.last().is_some_and(|span| span.start > start) {
                members.pop();
            }
            members.push(start..self.pos);
        }
    }

    fn byte(&self) -> u8 {
        self.input.get(self.pos).copied().unwrap_or(0)
    }

    #[inline]
    fn skip_space(&mut self) -> u8 {
        while let Some(&next) = self.input.get(self.pos) {
            match next {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => return next,
            }
        }
        0
    }
}

fn missing_delimiter(object: bool) -> &'static str {
    if object {
        "expected ',' or '}'"
    } else {
        "expected ',' or ']'"
    }
}

fn digit_end(input: &[u8], mut index: usize) -> usize {
    while input.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    index
}

fn hex_escape(input: &[u8], pos: usize) -> ParseResult<u16> {
    let mut value = 0;
    for offset in pos..pos + 4 {
        let digit = match input.get(offset) {
            Some(c @ b'0'..=b'9') => c - b'0',
            Some(c @ b'a'..=b'f') => c - b'a' + 10,
            Some(c @ b'A'..=b'F') => c - b'A' + 10,
            Some(_) => return Err(syntax(offset, "invalid Unicode escape")),
            None => return Err(syntax(offset, "unfinished Unicode escape")),
        };
        value = (value << 4) | u16::from(digit);
    }
    Ok(value)
}

#[inline]
fn string_chunk(input: &[u8], start: usize) -> ParseResult<usize> {
    // Compact objects have many short ASCII keys and values.
    let mut index = start;
    for &byte in input[start..].iter().take(16) {
        match byte {
            b'"' | b'\\' => return Ok(index),
            0..=31 => return Err(syntax(index, "unescaped control byte in string")),
            32..=127 => index += 1,
            _ => break,
        }
    }
    long_string_chunk(input, index)
}

#[inline(never)]
fn long_string_chunk(input: &[u8], index: usize) -> ParseResult<usize> {
    let remaining = &input[index..];
    let end = memchr2(b'"', b'\\', remaining).unwrap_or(remaining.len());
    let chunk = &remaining[..end];
    let control = chunk.iter().position(|&byte| byte < b' ');
    let text = &chunk[..control.unwrap_or(end)];
    if let Err(error) = std::str::from_utf8(text)
        && (error.error_len().is_some() || index + text.len() < input.len())
    {
        return Err(syntax(
            index + error.valid_up_to(),
            "invalid UTF-8 in string",
        ));
    }
    if let Some(control) = control {
        return Err(syntax(index + control, "unescaped control byte in string"));
    }
    if end == remaining.len() {
        return Err(syntax(input.len(), "unterminated string"));
    }
    Ok(index + end)
}

fn retain_completed(selection: &mut Selection, offset: usize) {
    let completed = selection.members.partition_point(|span| span.end <= offset);
    selection.members.truncate(completed);
    let mut members = selection.members.iter().peekable();
    selection.hits.retain(|hit| {
        while members.peek().is_some_and(|span| span.end <= hit.start) {
            members.next();
        }
        members
            .peek()
            .is_some_and(|span| span.start <= hit.start && hit.end <= span.end)
    });
    selection.hits.shrink_to_fit();
}
#[cfg(test)]
mod tests {
    use super::*;

    fn checked(
        input: &[u8],
        keys: bool,
        values: bool,
        matches: &dyn Fn(&[u8]) -> bool,
    ) -> Selection {
        let query = Query {
            is_match: matches,
            keys,
            values,
            scope: Scope::Own,
        };
        let result = select(input, &query);
        assert_eq!(result.check(input.len()), Ok(()));
        result
    }

    #[test]
    fn tests_only_enabled_token_kinds() {
        let input = br#"{"target":[], "value":"target", "empty":{}}"#;
        for (keys, values, start, end) in [(true, false, 1, 12), (false, true, 14, 30)] {
            let result = checked(input, keys, values, &|text| text == b"target");
            assert_eq!(result.error, None);
            assert_eq!(
                result.members.as_slice(),
                std::slice::from_ref(&(start..end))
            );
            assert_eq!(result.hits.len(), 1);
        }
        let result = checked(input, false, false, &|_| panic!("matching disabled"));
        assert_eq!(result, Selection::default());
    }

    #[test]
    fn borrows_numbers_and_literals_as_written() {
        let input = b"[1234567890123456789012345678901234567890, -0.5E+99999, false, true, null]";
        let result = checked(input, false, true, &|text| {
            matches!(
                text,
                b"1234567890123456789012345678901234567890"
                    | b"-0.5E+99999"
                    | b"false"
                    | b"true"
                    | b"null"
            )
        });
        assert_eq!(result.error, None);
        assert_eq!(result.members, result.hits);
        assert_eq!(result.members.len(), 5);
    }

    #[test]
    fn matches_long_number_parts_without_conversion() {
        let digits = "9".repeat(10_000);
        let number = format!("-{digits}.{digits}e+{digits}");
        let input = format!("[{number},true]");
        let result = checked(input.as_bytes(), false, true, &|text| {
            text == number.as_bytes() || text == b"true"
        });
        assert_eq!(result.error, None);
        assert_eq!(result.members.len(), 2);
        assert_eq!(&input[result.members[0].clone()], number);
        assert_eq!(&input[result.members[1].clone()], "true");
    }

    #[test]
    fn disabled_strings_do_not_use_the_decode_buffer() {
        let escapes = "\\n".repeat(64 * 1024);
        for (input, keys, values) in [
            (format!("[\"{escapes}\"]"), true, false),
            (format!("{{\"{escapes}\":0}}"), false, true),
        ] {
            let query = Query {
                is_match: &|_| false,
                keys,
                values,
                scope: Scope::Own,
            };
            let mut walker = Walker::new(input.as_bytes(), &query);
            walker.document().unwrap();
            assert_eq!(walker.selection.check(input.len()), Ok(()));
            assert_eq!(walker.decoded.capacity(), 0);
        }
    }

    #[test]
    fn matches_decoded_unicode_and_escapes() {
        let input = br#"{"\uD834\uDD1E": "line\n\t\"\\\/\b\f\r"}"#;
        let result = checked(input, true, true, &|text| {
            text == "𝄞".as_bytes() || text == b"line\n\t\"\\/\x08\x0c\r"
        });
        assert_eq!(result.error, None);
        assert_eq!(
            result.members.as_slice(),
            std::slice::from_ref(&(1..input.len() - 1)),
        );
        assert_eq!(result.hits, [1..15, 17..input.len() - 1]);
    }

    #[test]
    fn rejects_invalid_json_even_when_matching_is_disabled() {
        for input in [
            b"".as_slice(),
            b" \t\r\n",
            b"[1,]",
            br#"{"k":1,}"#,
            br#"{"k" 1}"#,
            b"[01]",
            b"[1e+]",
            b"NaN",
            b"-Infinity",
            b"{} []",
            b"\"\xff\"",
            b"{\"\xff\":null}",
            br#""\uD80X""#,
            br#"{"\q":0}"#,
        ] {
            let result = checked(input, false, false, &|_| panic!("matching disabled"));
            assert!(result.error.is_some(), "input: {input:?}");
            assert!(result.members.is_empty());
            assert!(result.hits.is_empty());
        }
    }

    #[test]
    fn reports_invalid_utf8_at_its_source_offset_after_an_escape() {
        for input in [
            b"[\"\\u0061\xff\"]".as_slice(),
            b"{\"a\":0, \"\\u0061\xff\":1}",
        ] {
            let result = checked(input, true, true, &|_| true);
            let bad_byte = input.iter().position(|&b| b == 0xff).unwrap();
            assert_eq!(result.error.unwrap().offset, bad_byte);
        }
    }

    #[test]
    fn retains_members_at_an_adjacent_error_offset() {
        let input = b"[null?";
        let result = checked(input, true, true, &|text| text == b"null");
        let error = result.error.unwrap();
        assert_eq!(error.offset, 5);
        assert_eq!(error.message, "expected ',' or ']'");
        assert_eq!(result.members.as_slice(), std::slice::from_ref(&(1..5)));
        assert_eq!(result.hits, result.members);
    }
}
