//! A token replay over the prefix validated by the JSON engine.

use super::{Keep, MAX_DEPTH, Number, Result, TOO_DEEP, Value};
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
        if depth > MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }
        let keep = self.keep.at(start);
        let value = match self.space() {
            Some(b'{') => return self.object(depth, keep),
            Some(b'[') => return self.array(depth, keep),
            Some(b'"') => {
                let Some((end, text)) = conversion_string(self.doc, self.pos, keep) else {
                    self.pos = self.doc.len();
                    return Ok(None);
                };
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
        Ok(keep.then_some(value))
    }

    fn object(&mut self, depth: usize, keep: bool) -> Result<Option<Value<'a>>> {
        self.pos += 1;
        let mut fields = Vec::new();
        while self.space() == Some(b'"') {
            let start = self.pos;
            let Some((end, _)) = conversion_string(self.doc, start, false) else {
                self.pos = self.doc.len();
                break;
            };
            self.pos = end;
            if self.space() != Some(b':') {
                break;
            }
            self.pos += 1;
            if let Some(value) = self.member(start, depth + 1)? {
                let (_, key) = conversion_string(self.doc, start, true).expect("validated key");
                fields.push((key.into_owned(), value));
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
