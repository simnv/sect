//! A token replay over the document validated by the JSON engine.

use super::{Error, Keep, Key, MAX_DEPTH, Number, Result, TOO_DEEP, Value};
use super::{output::Writer, serialize::write_control_escaped};
use crate::highlight::Class;
use crate::json::conversion_string;

pub(super) fn prune<'a>(doc: &'a [u8], keep: Keep<'_>) -> Result<Option<Value<'a>>> {
    let mut reader = Reader {
        doc,
        pos: if doc.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        },
        keep,
    };
    reader.space();
    reader.member(reader.pos, 0)
}

struct Reader<'a, 's> {
    doc: &'a [u8],
    pos: usize,
    keep: Keep<'s>,
}

impl<'a> Reader<'a, '_> {
    fn member(&mut self, start: usize, depth: usize) -> Result<Option<Value<'a>>> {
        let token = self.space();
        let scalar_start = self.pos;
        let keep = self.keep.at(start);
        if !keep {
            let next = self.keep.next(start);
            if self.keep.invert {
                self.pos = next.expect("the removed member has a span").end;
                return Ok(None);
            }
            if matches!(token, Some(b'[' | b'{'))
                && let Some(end) = skip_collection(
                    self.doc,
                    self.pos,
                    next.map_or(self.doc.len(), |span| span.start),
                )
            {
                self.pos = end;
                return Ok(None);
            }
        }
        if depth > MAX_DEPTH && (keep || matches!(token, Some(b'[' | b'{'))) {
            return Err(TOO_DEEP.into());
        }
        let value = match token {
            Some(b'{') => return self.object(depth, keep),
            Some(b'[') => return self.array(depth, keep),
            Some(b'"') => {
                let (end, text) =
                    conversion_string(self.doc, self.pos, keep).ok_or("invalid JSON string")?;
                self.pos = end;
                Value::String(text)
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = self.pos;
                while matches!(
                    self.doc.get(self.pos),
                    Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                ) {
                    self.pos += 1;
                }
                if !keep {
                    return Ok(None);
                }
                let text = std::str::from_utf8(&self.doc[start..self.pos])
                    .expect("JSON numbers are ASCII");
                Value::Number(Number::Json(text))
            }
            Some(b't') if self.eat(b"true") => Value::Bool(true),
            Some(b'f') if self.eat(b"false") => Value::Bool(false),
            Some(b'n') if self.eat(b"null") => Value::Null,
            _ => {
                self.pos = self.doc.len();
                return Ok(None);
            }
        };
        Ok(keep.then(|| value.marked(self.keep.hit(scalar_start))))
    }

    fn object(&mut self, depth: usize, keep: bool) -> Result<Option<Value<'a>>> {
        self.pos += 1;
        let mut fields = Vec::new();
        while self.space() == Some(b'"') {
            let start = self.pos;
            let (end, _) = conversion_string(self.doc, start, false).ok_or("invalid JSON key")?;
            self.pos = end;
            if self.space() != Some(b':') {
                break;
            }
            self.pos += 1;
            if let Some(value) = self.member(start, depth + 1)? {
                let (_, key) =
                    conversion_string(self.doc, start, true).ok_or("invalid JSON key")?;
                fields.push((Key::new(key.into_owned(), self.keep.hit(start)), value));
            }
            if self.space() != Some(b',') {
                break;
            }
            self.pos += 1;
        }
        let closed = self.space() == Some(b'}');
        self.pos += usize::from(closed);
        Ok((!fields.is_empty() || keep && closed).then_some(Value::Object(fields)))
    }

    fn array(&mut self, depth: usize, keep: bool) -> Result<Option<Value<'a>>> {
        self.pos += 1;
        let mut items = Vec::new();
        while !matches!(self.space(), None | Some(b']')) {
            if let Some(item) = self.member(self.pos, depth + 1)? {
                items.push(item);
            }
            if self.space() != Some(b',') {
                break;
            }
            self.pos += 1;
        }
        let closed = self.space() == Some(b']');
        self.pos += usize::from(closed);
        Ok((!items.is_empty() || keep && closed).then_some(Value::Array(items)))
    }

    fn eat(&mut self, word: &[u8]) -> bool {
        let found = self.doc[self.pos..].starts_with(word);
        if found {
            self.pos += word.len();
        }
        found
    }

    fn space(&mut self) -> Option<u8> {
        while let Some(&byte) = self.doc.get(self.pos) {
            if !matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
                return Some(byte);
            }
            self.pos += 1;
        }
        None
    }
}

/// The byte-exact parser deliberately accepts lone surrogates. For
/// conversion, check the validated source escapes without decoding
/// or materializing omitted strings.
pub(super) fn check_surrogates(doc: &[u8]) -> std::result::Result<(), Error> {
    let unit = |at| {
        let bytes = doc.get(at..at + 6)?;
        let hex = std::str::from_utf8(bytes.strip_prefix(b"\\u")?).ok()?;
        u16::from_str_radix(hex, 16).ok()
    };
    let mut pos = 0;
    while let Some(relative) = memchr::memchr(b'\\', &doc[pos..]) {
        let start = pos + relative;
        if let Some(first) = unit(start) {
            pos = start + 6;
            if (0xd800..=0xdbff).contains(&first)
                && unit(pos).is_some_and(|low| (0xdc00..=0xdfff).contains(&low))
            {
                pos += 6;
            } else if (0xd800..=0xdfff).contains(&first) {
                return Err(Error::Located {
                    offset: start,
                    message: "unpaired surrogate escape in JSON string".into(),
                });
            }
        } else {
            pos = start + 2;
        }
    }
    Ok(())
}

// The engine already validated the grammar. Stop before the next selected
// member if it lies inside the collection, otherwise skip it without a stack.
fn skip_collection(doc: &[u8], start: usize, limit: usize) -> Option<usize> {
    let mut depth = 1;
    let mut cursor = start + 1;
    while cursor < limit {
        match doc[cursor] {
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(cursor + 1);
                }
            }
            b'"' => {
                let (end, _) = conversion_string(doc, cursor, false)?;
                cursor = end;
                continue;
            }
            _ => {}
        }
        cursor += 1;
    }
    None
}

/// A fully retained JSON document needs no tree. Replay validated tokens
/// through the same formatters the serializer uses for projected trees.
pub(super) fn complete(doc: &[u8]) -> std::result::Result<&[u8], Error> {
    let source = doc.strip_prefix(b"\xef\xbb\xbf").unwrap_or(doc);
    let mut depth = 0;
    for token in Tokens(source) {
        match token {
            b"[" | b"{" => {
                if depth > MAX_DEPTH {
                    return Err(Error::Message(TOO_DEEP.into()));
                }
                depth += 1;
            }
            b"]" | b"}" => depth -= 1,
            _ if depth > MAX_DEPTH && !matches!(token, b"," | b":") => {
                return Err(Error::Message(TOO_DEEP.into()));
            }
            _ => {}
        }
    }
    Ok(source)
}

pub(super) fn write_complete(
    source: &[u8],
    pretty: bool,
    out: &mut Writer<'_>,
) -> std::io::Result<()> {
    use serde_json::ser::{CompactFormatter, PrettyFormatter};
    if pretty {
        write_tokens(source, out, PrettyFormatter::default())
    } else {
        write_tokens(source, out, CompactFormatter)
    }
}

struct Tokens<'a>(&'a [u8]);

impl<'a> Iterator for Tokens<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.0.trim_ascii_start();
        let size = match *rest.first()? {
            b'{' | b'}' | b'[' | b']' | b':' | b',' => 1,
            b'"' => {
                conversion_string(rest, 0, false)
                    .expect("validated string")
                    .0
            }
            _ => rest
                .iter()
                .position(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}'))
                .unwrap_or(rest.len()),
        };
        self.0 = &rest[size..];
        Some(&rest[..size])
    }
}

fn write_tokens(
    source: &[u8],
    out: &mut Writer<'_>,
    mut fmt: impl serde_json::ser::Formatter,
) -> std::io::Result<()> {
    struct Frame {
        array: bool,
        first: bool,
        key: bool,
    }

    let mut stack: Vec<Frame> = Vec::new();
    for token in Tokens(source) {
        if matches!(token, b"," | b":") {
            continue;
        }
        if matches!(token, b"]" | b"}") {
            if stack.pop().expect("validated closing delimiter").array {
                fmt.end_array(&mut out.layout())?;
            } else {
                fmt.end_object(&mut out.layout())?;
            }
        } else {
            if let Some(frame) = stack.last() {
                if frame.array {
                    fmt.begin_array_value(&mut out.layout(), frame.first)?;
                } else if frame.key {
                    fmt.begin_object_key(&mut out.layout(), frame.first)?;
                } else {
                    fmt.begin_object_value(&mut out.layout())?;
                }
            }
            if matches!(token, b"[" | b"{") {
                let array = token == b"[";
                if array {
                    fmt.begin_array(&mut out.layout())?;
                } else {
                    fmt.begin_object(&mut out.layout())?;
                }
                stack.push(Frame {
                    array,
                    first: true,
                    key: !array,
                });
                continue;
            }
            let class = match token[0] {
                b'"' if stack.last().is_some_and(|frame| frame.key) => Class::Key,
                b'"' => Class::String,
                b't' | b'f' | b'n' => Class::Literal,
                _ => Class::Number,
            };
            out.select(Some(class), false)?;
            write_control_escaped(out, |out| out.write_all(token))?;
        }
        if let Some(frame) = stack.last_mut() {
            if frame.array {
                fmt.end_array_value(&mut out.layout())?;
                frame.first = false;
            } else if frame.key {
                fmt.end_object_key(&mut out.layout())?;
                frame.key = false;
            } else {
                fmt.end_object_value(&mut out.layout())?;
                frame.key = true;
                frame.first = false;
            }
        }
    }
    out.plain(b"\n")
}
