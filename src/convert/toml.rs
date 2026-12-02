//! TOML headers and dotted pairs contribute paths that are not necessarily
//! contiguous in source. Follow the parser events, including unselected
//! headers, to track each table's order and the active array-of-tables item.

use std::borrow::Cow;
use std::collections::HashMap;

use toml_parser::decoder::{Encoding, ScalarKind};
use toml_parser::parser::{Event, EventKind::*, RecursionGuard, parse_document};
use toml_parser::{ParseError, Source};

use super::{Fields, Keep, MAX_DEPTH, Number, Result, TOO_DEEP, Value};
use crate::toml::NormalizeLines;

pub(super) fn prune<'a>(doc: &'a [u8], keep: Keep<'_>, partial: bool) -> Result<Option<Value<'a>>> {
    let text = std::str::from_utf8(doc).map_err(|e| e.to_string())?;
    let source = Source::new(text);
    let mut events = Vec::new();
    let mut error: Option<ParseError> = None;
    parse_document(
        &source.lex().into_vec(),
        &mut RecursionGuard::new(
            &mut |event: Event| {
                if matches!(
                    event.kind(),
                    StdTableOpen
                        | StdTableClose
                        | ArrayTableOpen
                        | ArrayTableClose
                        | InlineTableOpen
                        | InlineTableClose
                        | ArrayOpen
                        | ArrayClose
                        | SimpleKey
                        | KeyValSep
                        | Scalar
                ) && event.span().start() != event.span().end()
                {
                    events.push(event);
                }
            },
            MAX_DEPTH as u32,
        ),
        &mut error,
    );
    if let Some(error) = error
        && (!partial || error.description().contains("max recursion depth"))
    {
        return Err(format!(
            "cannot convert TOML input: {}",
            error.description()
        ));
    }

    let mut reader = Replay {
        source,
        events: events.into_iter().peekable(),
        keep,
    };
    let mut root = Table::default();
    let mut section = Vec::new();
    let mut depth = 0;
    let mut table = &mut root;
    while let Some(event) = reader.events.peek().copied() {
        match event.kind() {
            SimpleKey => {
                if let Some((path, value)) = reader.pair(depth)? {
                    table.assign(path, value)?;
                } else {
                    break;
                }
            }
            StdTableOpen | ArrayTableOpen => {
                reader.events.next();
                let array = event.kind() == ArrayTableOpen;
                section.clear();
                reader.key(&mut section);
                if section.is_empty()
                    || !reader.take_if(if array {
                        ArrayTableClose
                    } else {
                        StdTableClose
                    })
                {
                    break;
                }
                (table, depth) = root.section(&section, array, 0)?;
                table.explicit |= keep.at(event.span().start());
            }
            _ => break,
        }
    }
    let fields = root.finish();
    Ok((!fields.is_empty() || keep.invert).then_some(Value::Object(fields)))
}

use toml_parser::parser::EventKind;

struct Replay<'a, 's> {
    source: Source<'a>,
    events: std::iter::Peekable<std::vec::IntoIter<Event>>,
    keep: Keep<'s>,
}

impl<'a> Replay<'a, '_> {
    fn at(&mut self, kind: EventKind) -> bool {
        self.events.peek().is_some_and(|event| event.kind() == kind)
    }

    fn take_if(&mut self, kind: EventKind) -> bool {
        self.at(kind) && self.events.next().is_some()
    }

    fn key(&mut self, path: &mut Vec<String>) {
        while self.at(SimpleKey) {
            let event = self.events.next().expect("peeked key");
            let raw = self.source.get(event).expect("key in source");
            let mut key = String::new();
            raw.decode_key(&mut key, &mut ());
            path.push(key);
        }
    }

    fn pair(&mut self, depth: usize) -> Result<Option<(Vec<String>, Option<Value<'a>>)>> {
        let start = self.events.peek().expect("peeked key").span().start();
        let mut path = Vec::new();
        self.key(&mut path);
        if !self.take_if(KeyValSep) {
            return Ok(None);
        }
        let value = self.value(start, depth + path.len())?;
        Ok(Some((path, value)))
    }

    fn value(&mut self, member_start: usize, depth: usize) -> Result<Option<Value<'a>>> {
        if depth > MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }
        let Some(event) = self
            .events
            .next_if(|e| matches!(e.kind(), Scalar | ArrayOpen | InlineTableOpen))
        else {
            return Ok(None);
        };
        let keep = self.keep.at(member_start);
        match event.kind() {
            Scalar if keep => Ok(Some(self.scalar(event))),
            Scalar => Ok(None),
            ArrayOpen => {
                let mut values = Vec::new();
                while let Some(item) = self.events.peek()
                    && matches!(item.kind(), Scalar | ArrayOpen | InlineTableOpen)
                {
                    let start = item.span().start();
                    if let Some(value) = self.value(start, depth + 1)? {
                        values.push(value);
                    }
                }
                let closed = self.take_if(ArrayClose);
                Ok((!values.is_empty() || keep && closed).then_some(Value::Array(values)))
            }
            InlineTableOpen => {
                let mut table = Table::default();
                while self.at(SimpleKey) {
                    let Some((path, value)) = self.pair(depth)? else {
                        break;
                    };
                    table.assign(path, value)?;
                }
                let closed = self.take_if(InlineTableClose);
                let fields = table.finish();
                Ok((!fields.is_empty() || keep && closed).then_some(Value::Object(fields)))
            }
            _ => unreachable!("peeked value"),
        }
    }

    fn scalar(&self, event: Event) -> Value<'a> {
        let raw = self.source.get(event).expect("scalar in source");
        let mut text = Cow::Borrowed("");
        let kind = if matches!(
            event.encoding(),
            Some(Encoding::MlBasicString | Encoding::MlLiteralString)
        ) && raw.as_bytes().contains(&b'\r')
        {
            raw.decode_scalar(&mut NormalizeLines(&mut text), &mut ())
        } else {
            raw.decode_scalar(&mut text, &mut ())
        };
        match kind {
            ScalarKind::String => Value::String(text),
            ScalarKind::Boolean(value) => Value::Bool(value),
            ScalarKind::DateTime => Value::Date(raw.as_str()),
            ScalarKind::Float => Value::Number(Number::TomlFloat(raw.as_str())),
            ScalarKind::Integer(radix) => Value::Number(Number::TomlInt(raw.as_str(), radix)),
        }
    }
}

#[derive(Default)]
struct Table<'a> {
    explicit: bool,
    fields: Vec<(String, Slot<'a>)>,
    index: HashMap<String, usize>,
}

enum Slot<'a> {
    Missing,
    Leaf(Option<Value<'a>>),
    Table(Box<Table<'a>>),
    ArrayTables(Vec<Table<'a>>),
}

impl<'a> Table<'a> {
    fn slot(&mut self, key: &str) -> &mut Slot<'a> {
        let index = if let Some(&index) = self.index.get(key) {
            index
        } else {
            let index = self.fields.len();
            self.fields.push((key.into(), Slot::Missing));
            self.index.insert(key.into(), index);
            index
        };
        &mut self.fields[index].1
    }

    fn section(
        &mut self,
        path: &[String],
        array: bool,
        depth: usize,
    ) -> Result<(&mut Self, usize)> {
        let Some((key, rest)) = path.split_first() else {
            return Ok((self, depth));
        };
        if depth >= MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }
        let slot = self.slot(key);
        if array && rest.is_empty() {
            if matches!(slot, Slot::Missing) {
                *slot = Slot::ArrayTables(Vec::new());
            }
            let Slot::ArrayTables(items) = slot else {
                return Err(conflict(key));
            };
            if depth + 2 > MAX_DEPTH {
                return Err(TOO_DEEP.into());
            }
            items.push(Table::default());
            return Ok((items.last_mut().expect("pushed item"), depth + 2));
        }
        if matches!(slot, Slot::Missing) {
            *slot = Slot::Table(Box::default());
        }
        match slot {
            Slot::Table(table) => table.section(rest, array, depth + 1),
            Slot::ArrayTables(items) if !rest.is_empty() && depth + 2 <= MAX_DEPTH => items
                .last_mut()
                .expect("nonempty array of tables")
                .section(rest, array, depth + 2),
            _ => Err(conflict(key)),
        }
    }

    fn assign(&mut self, mut path: Vec<String>, value: Option<Value<'a>>) -> Result<()> {
        let key = path.pop().expect("pair has a key");
        let (table, _) = self.section(&path, false, 0)?;
        let slot = table.slot(&key);
        if !matches!(slot, Slot::Missing) {
            return Err(conflict(&key));
        }
        *slot = Slot::Leaf(value);
        Ok(())
    }

    fn finish(self) -> Fields<'a> {
        self.fields
            .into_iter()
            .filter_map(|(key, slot)| {
                let value = match slot {
                    Slot::Missing => return None,
                    Slot::Leaf(value) => value?,
                    Slot::Table(table) => table.into_value()?,
                    Slot::ArrayTables(items) => {
                        let array: Vec<_> =
                            items.into_iter().filter_map(Table::into_value).collect();
                        if array.is_empty() {
                            return None;
                        }
                        Value::Array(array)
                    }
                };
                Some((key, value))
            })
            .collect()
    }

    fn into_value(self) -> Option<Value<'a>> {
        let explicit = self.explicit;
        let fields = self.finish();
        (explicit || !fields.is_empty()).then_some(Value::Object(fields))
    }
}

fn conflict(key: &str) -> String {
    format!("cannot convert TOML input: conflicting key {key:?}")
}
