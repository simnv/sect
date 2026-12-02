//! Byte-range selection over a UTF-8 XML document.
//!
//! Space includes open elements, results, reusable attribute scratch sized
//! to the widest tag, and temporary storage for an escaped or normalized run.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use quick_xml::encoding::EncodingError;
use quick_xml::errors::{IllFormedError, SyntaxError};
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::attributes::AttrError;
use quick_xml::events::{BytesRef, BytesStart, BytesText, Event};
use quick_xml::{Reader, XmlVersion};

use crate::format::{FormatError, Query, Scope, Selection};

/// Selects whole elements by matching their names, attributes or direct text.
pub fn select(input: &[u8], query: &Query<'_>) -> Selection {
    let mut engine = Engine {
        input,
        query,
        stack: Vec::new(),
        attributes: HashSet::new(),
        root_seen: false,
        doctype_seen: false,
        version: XmlVersion::Implicit1_0,
        check_literals: forbidden_literal(input).is_some(),
        result: Selection::default(),
    };
    if let Err(error) = engine.read() {
        engine
            .result
            .members
            .retain(|span| span.end <= error.offset);
        engine.result.error = Some(error);
    }

    // Hits arrive in source order. Drop those whose selected ancestor never
    // closed, unless a surviving member already covers the hit.
    let mut members = engine.result.members.iter().peekable();
    engine.result.hits.retain(|hit| {
        while members.peek().is_some_and(|member| member.end < hit.end) {
            members.next();
        }
        members
            .peek()
            .is_some_and(|member| member.start <= hit.start)
    });
    engine.result
}

struct Element {
    start: usize,
    previous_members: usize,
    selected: bool,
}

struct Engine<'input, 'query> {
    input: &'input [u8],
    query: &'query Query<'query>,
    stack: Vec<Element>,
    attributes: HashSet<&'input [u8]>,
    root_seen: bool,
    doctype_seen: bool,
    version: XmlVersion,
    check_literals: bool,
    result: Selection,
}

impl Engine<'_, '_> {
    fn read(&mut self) -> Result<(), FormatError> {
        // The slice reader skips the BOM without counting it in its positions.
        let bom = if self.input.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        let mut reader = Reader::from_reader(self.input);
        reader.config_mut().check_comments = true;
        let mut text: Option<Range<usize>> = None;
        loop {
            let start = bom + reader.buffer_position() as usize;
            let event = reader.read_event();
            let end = bom + reader.buffer_position() as usize;
            if matches!(event, Ok(Event::Text(_) | Event::GeneralRef(_))) {
                text.get_or_insert(start..end).end = end;
                continue;
            }
            if let Some(span) = text.take() {
                self.text(span)?;
            }
            let event = event.map_err(|error| {
                let offset = match error {
                    quick_xml::Error::Encoding(EncodingError::Utf8(error)) => {
                        start + error.valid_up_to()
                    }
                    _ => bom + reader.error_position() as usize,
                };
                error_at(offset, reader_error(error))
            })?;
            match event {
                Event::Start(tag) => self.open(start, &tag)?,
                Event::Empty(tag) => {
                    self.open(start, &tag)?;
                    self.close(end);
                }
                Event::End(_) => self.close(end),
                Event::CData(data) => {
                    if self.stack.is_empty() {
                        return Err(error_at(start, "CDATA outside the root element"));
                    }
                    let span = start + 9..end - 3;
                    self.validate_chars(&self.input[span.clone()], span.start)?;
                    if self.query.values {
                        self.test(span, data.as_ref().as_bytes());
                    }
                }
                Event::Decl(decl) => {
                    if start != bom {
                        return Err(error_at(start, "misplaced XML declaration"));
                    }
                    // The integration layer supplies UTF-8. Only the version
                    // affects the character rules applied by this engine.
                    if decl.version().is_ok_and(|version| version == "1.1") {
                        self.version = XmlVersion::Explicit1_1;
                    }
                }
                Event::DocType(_) => {
                    if self.root_seen || self.doctype_seen {
                        return Err(error_at(start, "misplaced DOCTYPE"));
                    }
                    self.doctype_seen = true;
                }
                Event::PI(pi) => {
                    let target = pi.target();
                    if !is_name(target) || target.eq_ignore_ascii_case("xml") {
                        return Err(error_at(
                            start + 2,
                            "invalid XML processing instruction target",
                        ));
                    }
                    self.validate_chars(&self.input[start..end], start)?;
                }
                Event::Comment(_) => {
                    self.validate_chars(&self.input[start..end], start)?;
                }
                Event::Eof => {
                    if !self.stack.is_empty() {
                        return Err(error_at(end, "unclosed XML element"));
                    }
                    if !self.root_seen {
                        return Err(error_at(end, "missing XML root element"));
                    }
                    return Ok(());
                }
                Event::Text(_) | Event::GeneralRef(_) => unreachable!("text events handled above"),
            }
        }
    }

    fn open(&mut self, start: usize, tag: &BytesStart<'_>) -> Result<(), FormatError> {
        if self.stack.is_empty() {
            if self.root_seen {
                return Err(error_at(start, "multiple XML root elements"));
            }
            self.root_seen = true;
        }
        self.stack.push(Element {
            start,
            previous_members: self.result.members.len(),
            selected: false,
        });
        let name = tag.name();
        let name = name.as_ref();
        if !is_name(name) {
            return Err(error_at(start + 1, "invalid XML element name"));
        }
        if self.query.keys {
            self.test(start + 1..start + 1 + name.len(), name.as_bytes());
        }
        let mut attributes = tag.attributes();
        attributes.with_checks(false);
        self.attributes.clear();
        let mut previous_end = start + 1 + name.len();
        for attribute in attributes {
            let attribute = attribute.map_err(|error| attribute_error(start + 1, error))?;
            // Both the key and raw value borrow the original tag. Get their
            // offsets even when the value is empty or the two texts coincide.
            let key = attribute.key.as_ref();
            let value = attribute.value.as_ref();
            let key_start = self.attribute_offset(key, start)?;
            let value_start = self.attribute_offset(value, start)?;
            let value_end = value_start + value.len();
            if key_start == previous_end || !is_name(key) {
                return Err(error_at(
                    key_start,
                    "invalid XML attribute name or missing space",
                ));
            }
            previous_end = value_end + 1;
            let key_span = key_start..key_start + key.len();
            if !self.attributes.insert(&self.input[key_span.clone()]) {
                return Err(error_at(key_start, "duplicate XML attribute"));
            }
            if let Some(offset) = memchr::memchr(b'<', value.as_bytes()) {
                return Err(error_at(value_start + offset, "'<' in XML attribute value"));
            }
            self.validate_chars(value.as_bytes(), value_start)?;
            let decoded = if let Some(first) = memchr::memchr(b'&', value.as_bytes()) {
                Cow::Owned(decode_references(
                    value,
                    first,
                    value_start,
                    true,
                    self.version,
                    self.doctype_seen,
                )?)
            } else {
                attribute
                    .normalized_value(self.version)
                    .map_err(|_| error_at(value_start, "invalid XML attribute value"))?
            };
            if self.query.keys {
                self.test(key_span, key.as_bytes());
            }
            if self.query.values {
                self.test(value_start - 1..value_end + 1, decoded.as_bytes());
            }
        }
        Ok(())
    }

    fn attribute_offset(&self, token: &str, tag_start: usize) -> Result<usize, FormatError> {
        let start = token
            .as_ptr()
            .addr()
            .checked_sub(self.input.as_ptr().addr())
            .filter(|&offset| {
                offset > tag_start && offset <= self.input.len().saturating_sub(token.len())
            });
        debug_assert!(
            start.is_some(),
            "slice reader attributes borrow from the tag"
        );
        start.ok_or_else(|| error_at(tag_start, "missing XML attribute position"))
    }

    fn close(&mut self, end: usize) {
        // The reader rejects unmatched closing tags.
        let element = self.stack.pop().expect("closing an open element");
        if element.selected {
            self.result.members.truncate(element.previous_members);
            self.result.members.push(element.start..end);
        }
    }

    fn text(&mut self, span: Range<usize>) -> Result<(), FormatError> {
        let raw = &self.input[span.clone()];
        let Some(first) = raw.iter().position(|&b| !xml_whitespace(b)) else {
            return Ok(());
        };
        let start = span.start + first;
        if self.stack.is_empty() {
            return Err(error_at(start, "text outside the root element"));
        }
        let end = span.end - raw.iter().rev().take_while(|&&b| xml_whitespace(b)).count();
        let span = start..end;
        let raw = &self.input[span.clone()];
        self.validate_chars(raw, start)?;
        if let Some(offset) = memchr::memmem::find(raw, b"]]>") {
            return Err(error_at(start + offset, "']]>' outside CDATA"));
        }
        // Entity events split a text run in the reader, but the query sees a
        // single scalar. CDATA and intervening markup delimit separate runs.
        let trigger = memchr::memchr2(b'&', b'\r', raw);
        if trigger.is_none() && (self.version != XmlVersion::Explicit1_1 || raw.is_ascii()) {
            if self.query.values {
                self.test(span, raw);
            }
            return Ok(());
        }
        let raw = std::str::from_utf8(raw)
            .map_err(|error| error_at(start + error.valid_up_to(), "invalid UTF-8 in XML input"))?;
        let ampersand = trigger
            .filter(|&at| raw.as_bytes()[at] == b'&')
            .or_else(|| memchr::memchr(b'&', raw.as_bytes()));
        let decoded = match ampersand {
            Some(first) => Cow::Owned(decode_references(
                raw,
                first,
                start,
                false,
                self.version,
                self.doctype_seen,
            )?),
            None => BytesText::from_escaped(raw).xml_content(self.version),
        };
        if self.query.values {
            self.test(span, decoded.as_bytes());
        }
        Ok(())
    }

    fn validate_chars(&self, raw: &[u8], start: usize) -> Result<(), FormatError> {
        if self.check_literals
            && let Some(offset) = forbidden_literal(raw)
        {
            return Err(error_at(start + offset, "invalid XML character"));
        }
        if self.version == XmlVersion::Explicit1_1
            && let Some(offset) = memchr::memchr2_iter(0x7f, 0xc2, raw).find(|&at| {
                raw[at] == 0x7f || matches!(raw.get(at + 1), Some(0x80..=0x84 | 0x86..=0x9f))
            })
        {
            return Err(error_at(
                start + offset,
                "XML character must use a reference",
            ));
        }
        Ok(())
    }

    fn test(&mut self, span: Range<usize>, text: &[u8]) {
        if (self.query.is_match)(text) {
            let depth = self.stack.len() - 1;
            let target = match self.query.scope {
                Scope::Own => depth,
                Scope::Parent(n) => depth.saturating_sub(n as usize).max(depth.min(1)),
                Scope::Top => depth.min(1),
            };
            self.stack[target].selected = true;
            self.result.hits.push(span);
        }
    }
}

/// Converts validated XML character data with the same entity policy as select.
pub(crate) fn conversion_scalar(
    raw: &str,
    attribute: bool,
    version: XmlVersion,
) -> Result<String, FormatError> {
    if let Some(first) = memchr::memchr(b'&', raw.as_bytes()) {
        // Selection already rejects undeclared entities without a DOCTYPE.
        decode_references(raw, first, 0, attribute, version, true)
    } else {
        let mut output = String::new();
        append_literal(&mut output, raw, attribute, version);
        Ok(output)
    }
}

fn decode_references(
    raw: &str,
    first: usize,
    start: usize,
    attribute: bool,
    version: XmlVersion,
    doctype_seen: bool,
) -> Result<String, FormatError> {
    let mut output = String::with_capacity(raw.len());
    let mut rest = raw;
    let mut ampersand = Some(first);
    while let Some(at) = ampersand {
        append_literal(&mut output, &rest[..at], attribute, version);
        let offset = start + (raw.len() - rest.len()) + at;
        let reference = &rest[at..];
        let Some(end) = memchr::memchr2(b'&', b';', &reference.as_bytes()[1..])
            .map(|end| end + 1)
            .filter(|&end| reference.as_bytes()[end] == b';')
        else {
            return Err(error_at(offset, "unclosed XML reference"));
        };
        let name = &reference[1..end];
        if name.starts_with('#') {
            let ch = BytesRef::new(name)
                .resolve_char_ref()
                .ok()
                .flatten()
                .filter(|&ch| {
                    !matches!(ch, '\0' | '\u{fffe}' | '\u{ffff}')
                        && (version == XmlVersion::Explicit1_1
                            || ch >= ' '
                            || matches!(ch, '\t' | '\n' | '\r'))
                })
                .ok_or_else(|| error_at(offset, "invalid XML character reference"))?;
            output.push(ch);
        } else if let Some(value) = resolve_xml_entity(name) {
            output.push_str(value);
        } else if !is_name(name) {
            return Err(error_at(offset, "invalid XML entity name"));
        } else if doctype_seen {
            output.push_str(&reference[..=end]);
        } else {
            return Err(error_at(offset, "unknown XML entity"));
        }
        rest = &reference[end + 1..];
        ampersand = memchr::memchr(b'&', rest.as_bytes());
    }
    append_literal(&mut output, rest, attribute, version);
    Ok(output)
}

fn append_literal(output: &mut String, text: &str, attribute: bool, version: XmlVersion) {
    let normalized = BytesText::from_escaped(text).xml_content(version);
    if attribute {
        output.extend(
            normalized
                .chars()
                .map(|ch| if matches!(ch, '\t' | '\n') { ' ' } else { ch }),
        );
    } else {
        output.push_str(&normalized);
    }
}

fn is_name(name: &str) -> bool {
    const ASCII: [u8; 256] = {
        let mut chars = [0; 256];
        let mut byte = 0;
        while byte < 128 {
            chars[byte] = match byte as u8 {
                b':' | b'A'..=b'Z' | b'_' | b'a'..=b'z' => 3,
                b'-' | b'.' | b'0'..=b'9' => 1,
                _ => 0,
            };
            byte += 1;
        }
        chars
    };
    if name.is_ascii() {
        return name.as_bytes().split_first().is_some_and(|(&first, rest)| {
            ASCII[first as usize] & 2 != 0 && rest.iter().all(|&b| ASCII[b as usize] != 0)
        });
    }
    fn start(ch: char) -> bool {
        // XML NameStartChar, including ':' for unresolved prefixes.
        matches!(ch,
            ':' | 'A'..='Z' | '_' | 'a'..='z'
            | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
            | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}'
            | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}'
            | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}'
        )
    }

    let mut chars = name.chars();
    chars.next().is_some_and(start)
        && chars.all(|ch| start(ch)
            || matches!(ch, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}'))
}

fn xml_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

fn forbidden_literal(input: &[u8]) -> Option<usize> {
    input
        .iter()
        .position(|&byte| byte < b' ' && !xml_whitespace(byte))
        .or_else(|| {
            memchr::memchr_iter(0xef, input)
                .find(|&at| matches!(input.get(at + 1..at + 3), Some([0xbf, 0xbe | 0xbf])))
        })
}

fn reader_error(error: quick_xml::Error) -> &'static str {
    match error {
        quick_xml::Error::Encoding(_) => "invalid UTF-8 in XML input",
        quick_xml::Error::Syntax(error) => match error {
            SyntaxError::InvalidBangMarkup => "invalid XML markup",
            SyntaxError::UnclosedPI => "unclosed XML processing instruction",
            SyntaxError::UnclosedXmlDecl => "unclosed XML declaration",
            SyntaxError::UnclosedComment => "unclosed XML comment",
            SyntaxError::UnclosedDoctype => "unclosed DOCTYPE",
            SyntaxError::UnclosedCData => "unclosed CDATA",
            SyntaxError::UnclosedTag => "unclosed XML tag",
            SyntaxError::UnclosedSingleQuotedAttributeValue
            | SyntaxError::UnclosedDoubleQuotedAttributeValue => "unclosed XML attribute value",
        },
        quick_xml::Error::IllFormed(error) => match error {
            IllFormedError::MismatchedEndTag { .. } => "mismatched XML end tag",
            IllFormedError::UnmatchedEndTag(_) => "unmatched XML end tag",
            IllFormedError::DoubleHyphenInComment => "double hyphen in XML comment",
            IllFormedError::UnclosedReference => "unclosed XML reference",
            IllFormedError::MissingDoctypeName => "missing XML document type name",
            _ => "invalid XML document",
        },
        _ => "invalid XML document",
    }
}

fn attribute_error(start: usize, error: AttrError) -> FormatError {
    let (offset, message) = match error {
        AttrError::ExpectedEq(offset) => (offset, "expected '=' after XML attribute name"),
        AttrError::ExpectedValue(offset) => (offset, "missing XML attribute value"),
        AttrError::UnquotedValue(offset) => (offset, "XML attribute value must be quoted"),
        AttrError::ExpectedQuote(offset, _) => (offset, "unclosed XML attribute value"),
        AttrError::Duplicated(offset, _) => (offset, "duplicate XML attribute"),
    };
    error_at(start + offset, message)
}

fn error_at(offset: usize, message: &str) -> FormatError {
    FormatError {
        offset,
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_attribute_is_a_matchable_scalar() {
        let input = "<élément x=''/>";
        let result = select(
            input.as_bytes(),
            &Query {
                is_match: &|text| text.is_empty(),
                keys: false,
                values: true,
                scope: Scope::Top,
            },
        );
        result.check(input.len()).unwrap();
        assert_eq!(result.error, None);
        assert_eq!(result.members.len(), 1);
        assert_eq!(&input[result.members[0].clone()], input);
        assert_eq!(&input[result.hits[0].clone()], "''");
    }
}
