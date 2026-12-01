//! Byte-range selection over a UTF-8 XML document.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use quick_xml::encoding::EncodingError;
use quick_xml::escape::{EscapeError, unescape};
use quick_xml::events::attributes::AttrError;
use quick_xml::events::{BytesStart, BytesText, Event};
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
                error_at(offset, error)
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
                    self.version = decl.xml_version().map_err(|error| error_at(start, error))?;
                }
                Event::DocType(_) => {
                    if self.root_seen || self.doctype_seen {
                        return Err(error_at(start, "misplaced DOCTYPE"));
                    }
                    self.doctype_seen = true;
                }
                Event::Comment(_) | Event::PI(_) => {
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
            let key_start = key.as_ptr().addr() - self.input.as_ptr().addr();
            let value = attribute.value.as_ref();
            let value_start = value.as_ptr().addr() - self.input.as_ptr().addr();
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
            let decoded = attribute
                .normalized_value(self.version)
                .map_err(|error| error_at(value_start, error))?;
            let decoded = self.validate_references(decoded, value_start)?;
            if self.query.keys {
                self.test(key_span, key.as_bytes());
            }
            if self.query.values {
                self.test(value_start - 1..value_end + 1, decoded.as_bytes());
            }
        }
        Ok(())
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
        if self.stack.is_empty() {
            if let Some(offset) = raw
                .iter()
                .position(|&b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            {
                return Err(error_at(
                    span.start + offset,
                    "text outside the root element",
                ));
            }
            return Ok(());
        }
        self.validate_chars(raw, span.start)?;
        if let Some(offset) = memchr::memmem::find(raw, b"]]>") {
            return Err(error_at(span.start + offset, "']]>' outside CDATA"));
        }
        let raw = std::str::from_utf8(raw)
            .map_err(|error| error_at(span.start + error.valid_up_to(), error))?;
        // Entity events split a text run in the reader, but the query sees a
        // single scalar. CDATA and intervening markup delimit separate runs.
        let normalized = BytesText::from_escaped(raw).xml_content(self.version);
        let decoded = unescape(&normalized).map_err(|error| {
            let relative = match &error {
                EscapeError::UnrecognizedEntity(range, _) => range.start - 1,
                EscapeError::UnterminatedEntity(range) => range.start,
                _ => 0,
            };
            let offset = if normalized.len() == raw.len() {
                relative
            } else {
                0
            };
            error_at(span.start + offset, error)
        })?;
        let decoded = self.validate_references(decoded, span.start)?;
        let trimmed = decoded.trim();
        if self.query.values && !trimmed.is_empty() {
            self.test(span, trimmed.as_bytes());
        }
        Ok(())
    }

    fn validate_chars(&self, raw: &[u8], start: usize) -> Result<(), FormatError> {
        // UTF-8 validity has already been checked by the reader. These are
        // the additional characters forbidden literally in both XML versions.
        if let Some(offset) = raw
            .iter()
            .position(|&b| b < b' ' && !matches!(b, b'\t' | b'\r' | b'\n'))
            .or_else(|| {
                memchr::memchr_iter(0xef, raw).find(|&at| {
                    raw[at..].starts_with(b"\xef\xbf\xbe") || raw[at..].starts_with(b"\xef\xbf\xbf")
                })
            })
        {
            return Err(error_at(start + offset, "invalid XML character"));
        }
        Ok(())
    }

    fn validate_references<'text>(
        &self,
        decoded: Cow<'text, str>,
        start: usize,
    ) -> Result<Cow<'text, str>, FormatError> {
        if let Cow::Owned(decoded) = &decoded {
            let xml11 = self.version == XmlVersion::Explicit1_1;
            if decoded.chars().any(|ch| {
                matches!(ch, '\0' | '\u{fffe}' | '\u{ffff}')
                    || (!xml11 && ch < ' ' && !matches!(ch, '\t' | '\n' | '\r'))
            }) {
                return Err(error_at(start, "invalid XML character reference"));
            }
        }
        Ok(decoded)
    }

    fn test(&mut self, span: Range<usize>, text: &[u8]) {
        if (self.query.is_match)(text) {
            let depth = self.stack.len() - 1;
            let target = match self.query.scope {
                Scope::Own => depth,
                Scope::Parent(n) => depth.saturating_sub(n as usize),
                Scope::Top => depth.min(1),
            };
            self.stack[target].selected = true;
            self.result.hits.push(span);
        }
    }
}

fn is_name(name: &str) -> bool {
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

fn attribute_error(start: usize, error: AttrError) -> FormatError {
    let offset = match error {
        AttrError::ExpectedEq(offset)
        | AttrError::ExpectedValue(offset)
        | AttrError::UnquotedValue(offset)
        | AttrError::ExpectedQuote(offset, _)
        | AttrError::Duplicated(offset, _) => offset,
    };
    error_at(start + offset, error)
}

fn error_at(offset: usize, message: impl std::fmt::Display) -> FormatError {
    FormatError {
        offset,
        message: message.to_string(),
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
