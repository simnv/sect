//! Select members of one JSON document by their original byte ranges.

use std::mem;
use std::ops::Range;

use jiter::{Jiter, JiterErrorType, JiterResult, JsonErrorType, Peek};

use crate::format::{FormatError, Query, Scope, Selection};

/// Select from one JSON document, preserving completed selections on error.
pub fn select(input: &[u8], query: &Query<'_>) -> Selection {
    let mut walker = Walker {
        input,
        cursor: Jiter::new(input),
        query,
        frames: Vec::new(),
        selection: Selection::default(),
    };
    if let Err(error) = walker.document() {
        let mut offset = error.index;
        if error.error_type == JiterErrorType::JsonError(JsonErrorType::InvalidUnicodeCodePoint) {
            // Jiter's UTF-8 diagnostic indexes the decoded string if it used
            // the escape buffer. Its cursor still points to the opening quote.
            let start = walker.cursor.current_index();
            if let Err(utf8) = std::str::from_utf8(&input[start..]) {
                offset = start + utf8.valid_up_to();
            }
        }
        walker.selection.error = Some(FormatError {
            offset,
            message: error.error_type.to_string(),
        });
        retain_completed(&mut walker.selection, offset);
    }
    walker.selection
}

struct Member {
    start: usize,
    selected: bool,
}

impl Member {
    fn new(start: usize) -> Self {
        Self {
            start,
            selected: false,
        }
    }
}

struct Frame {
    member: Member,
    object: bool,
    first: bool,
}

struct Walker<'input, 'query> {
    input: &'input [u8],
    cursor: Jiter<'input>,
    query: &'query Query<'query>,
    frames: Vec<Frame>,
    selection: Selection,
}

impl Walker<'_, '_> {
    fn document(&mut self) -> JiterResult<()> {
        let peek = self.cursor.peek()?;
        self.value(peek, Member::new(self.cursor.current_index()))?;
        while let Some(frame) = self.frames.last_mut() {
            let first = mem::take(&mut frame.first);
            let child = if frame.object {
                self.object_member(first)?
            } else {
                self.array_item(first)?
            };
            if let Some((peek, member)) = child {
                self.value(peek, member)?;
            } else if let Some(frame) = self.frames.pop() {
                self.close(frame.member);
            }
        }
        self.cursor.finish()
    }

    fn value(&mut self, peek: Peek, mut member: Member) -> JiterResult<()> {
        if matches!(peek, Peek::Object | Peek::Array) {
            self.frames.push(Frame {
                member,
                object: peek == Peek::Object,
                first: true,
            });
            return Ok(());
        }

        let start = self.cursor.current_index();
        let matched = match peek {
            Peek::String => {
                let text = self.cursor.known_str()?;
                self.query.values && (self.query.is_match)(text.as_bytes())
            }
            Peek::True | Peek::False | Peek::Null => {
                if peek == Peek::Null {
                    self.cursor.known_null()?;
                } else {
                    self.cursor.known_bool(peek)?;
                }
                self.query.values && (self.query.is_match)(self.cursor.slice_to_current(start))
            }
            _ => {
                let bytes = self.cursor.known_number_bytes(peek)?;
                self.query.values && (self.query.is_match)(bytes)
            }
        };
        if matched {
            self.hit(&mut member, start..self.cursor.current_index());
        }
        self.close(member);
        Ok(())
    }

    fn array_item(&mut self, first: bool) -> JiterResult<Option<(Peek, Member)>> {
        let peek = if first {
            self.cursor.known_array()?
        } else {
            self.cursor.array_step()?
        };
        Ok(peek.map(|peek| (peek, Member::new(self.cursor.current_index()))))
    }

    fn object_member(&mut self, first: bool) -> JiterResult<Option<(Peek, Member)>> {
        let before = self.cursor.current_index();
        let key = if first {
            self.cursor.known_object()?
        } else {
            self.cursor.next_key()?
        };
        let Some(key) = key else {
            return Ok(None);
        };
        let matched = self.query.keys && (self.query.is_match)(key.as_bytes());

        // The cursor reads the opening brace or comma, the key, and the colon
        // together. Recover the quotes by skipping the intervening whitespace.
        let separator = skip_space(self.input, before);
        let start = skip_space(self.input, separator + 1);
        let mut member = Member::new(start);
        if matched {
            let mut end = self.cursor.current_index() - 1;
            while is_space(self.input[end - 1]) {
                end -= 1;
            }
            self.hit(&mut member, start..end);
        }
        let peek = self.cursor.peek()?;
        Ok(Some((peek, member)))
    }

    fn hit(&mut self, member: &mut Member, span: Range<usize>) {
        // The root container is a document, so its children have no parent member.
        let target = match self.query.scope {
            Scope::Parent if self.frames.len() > 1 => self.frames.last_mut(),
            Scope::Top => self.frames.get_mut(1),
            _ => None,
        };
        target.map_or(member, |frame| &mut frame.member).selected = true;
        self.selection.hits.push(span);
    }

    fn close(&mut self, member: Member) {
        if member.selected {
            let members = &mut self.selection.members;
            // Descendants close first. Drop only the trailing ranges inside
            // this member, and keep their hits for coloring.
            while members.last().is_some_and(|span| span.start > member.start) {
                members.pop();
            }
            members.push(member.start..self.cursor.current_index());
        }
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

fn skip_space(input: &[u8], mut index: usize) -> usize {
    while input.get(index).copied().is_some_and(is_space) {
        index += 1;
    }
    index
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
    fn reports_jiters_integer_part_limit_as_a_clean_error() {
        let digits = vec![b'9'; 4_301];
        let result = checked(&digits[..4_300], false, true, &|_| true);
        assert_eq!(result.error, None);
        assert_eq!(result.members.as_slice(), std::slice::from_ref(&(0..4_300)));

        let result = checked(&digits, false, true, &|_| true);
        assert!(result.members.is_empty());
        assert_eq!(result.error.unwrap().message, "number out of range");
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
            br#""\uD800""#,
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
        assert_eq!(error.message, "expected `,` or `]`");
        assert_eq!(result.members.as_slice(), std::slice::from_ref(&(1..5)));
        assert_eq!(result.hits, result.members);
    }
}
