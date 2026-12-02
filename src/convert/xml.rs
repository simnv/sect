//! XML ranges always cover whole elements, even for attribute or text hits.

use std::collections::HashMap;
use std::ops::Range;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use super::{Keep, MAX_DEPTH, Result, TOO_DEEP, Value};

pub(super) fn prune<'a>(doc: &'a [u8], keep: Keep<'_>) -> Result<Option<Value<'a>>> {
    let bom = if doc.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let mut reader = Reader::from_reader(doc);
    let mut stack: Vec<Element<'a>> = Vec::new();
    let mut root = None;
    let mut text: Option<Range<usize>> = None;
    let mut version = XmlVersion::Implicit1_0;

    loop {
        let start = bom + reader.buffer_position() as usize;
        let event = reader.read_event();
        let end = bom + reader.buffer_position() as usize;
        let empty = matches!(event, Ok(Event::Empty(_)));
        if matches!(event, Ok(Event::Text(_) | Event::GeneralRef(_))) {
            if stack.last().is_some_and(|el| el.keep) {
                text.get_or_insert(start..end).end = end;
            }
            continue;
        }
        if let Some(span) = text.take() {
            let raw = utf8(&doc[span])?.trim_matches([' ', '\t', '\r', '\n']);
            if !raw.is_empty() {
                stack
                    .last_mut()
                    .expect("text in element")
                    .add_text(scalar(raw, false, version)?);
            }
        }
        match event {
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                if stack.len() >= MAX_DEPTH / 2 {
                    // Repeated element names can introduce an extra array
                    // at every level of the converted tree.
                    return Err(TOO_DEEP.into());
                }
                let name = utf8(&doc[start + 1..start + 1 + tag.name().as_ref().len()])?;
                let child = stack.last_mut().map(|parent| parent.record_child(name));
                let mut element = Element {
                    name,
                    child,
                    keep: keep.at(start),
                    parts: Vec::new(),
                    children: HashMap::new(),
                    text: None,
                };
                if element.keep {
                    element.attributes(&tag, version)?;
                }
                stack.push(element);
                if empty {
                    close(&mut stack, &mut root, true);
                }
            }
            Ok(Event::End(_)) => close(&mut stack, &mut root, true),
            Ok(Event::CData(data)) => {
                if let Some(element) = stack.last_mut().filter(|el| el.keep) {
                    element.add_text(data.as_ref().into());
                }
            }
            Ok(Event::Decl(decl)) => {
                if decl.version().is_ok_and(|v| v == "1.1") {
                    version = XmlVersion::Explicit1_1;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    // Keep an open ancestor only if it holds a completed selection.
    while !stack.is_empty() {
        close(&mut stack, &mut root, false);
    }
    Ok(root)
}

fn utf8(data: &[u8]) -> Result<&str> {
    std::str::from_utf8(data).map_err(|e| e.to_string())
}

fn scalar(raw: &str, attribute: bool, version: XmlVersion) -> Result<String> {
    crate::xml::conversion_scalar(raw, attribute, version).map_err(|e| e.message)
}

fn close<'a>(stack: &mut Vec<Element<'a>>, root: &mut Option<Value<'a>>, closed: bool) {
    let Some(element) = stack.pop() else { return };
    let (name, child, keep) = (element.name, element.child, element.keep);
    let fields = element.fields();
    if fields.is_empty() && !(keep && closed) {
        return;
    }
    let value = Value::Object(fields);
    if let Some(parent) = stack.last_mut() {
        let Part::Children { kept, .. } = &mut parent.parts[child.expect("non-root")] else {
            unreachable!("child has a slot in its parent");
        };
        kept.push(value);
    } else {
        *root = Some(Value::Object(vec![(name.into(), value)]));
    }
}

enum Part<'a> {
    Text(String),
    Attribute(String, String),
    Children {
        name: &'a str,
        total: usize,
        kept: Vec<Value<'a>>,
    },
}

struct Element<'a> {
    name: &'a str,
    child: Option<usize>,
    keep: bool,
    parts: Vec<Part<'a>>,
    children: HashMap<&'a str, usize>,
    text: Option<usize>,
}

impl<'a> Element<'a> {
    fn attributes(&mut self, tag: &BytesStart<'_>, version: XmlVersion) -> Result<()> {
        for attribute in tag.attributes() {
            let attribute = attribute.map_err(|e| e.to_string())?;
            let name = format!("@{}", attribute.key.as_ref());
            let value = scalar(attribute.value.as_ref(), true, version)?;
            self.parts.push(Part::Attribute(name, value));
        }
        Ok(())
    }

    fn add_text(&mut self, value: String) {
        match self.text {
            None => {
                self.text = Some(self.parts.len());
                self.parts.push(Part::Text(value));
            }
            Some(index) => {
                let Part::Text(text) = &mut self.parts[index] else {
                    unreachable!("text has a slot in its element");
                };
                text.push_str(&value);
            }
        }
    }

    fn record_child(&mut self, name: &'a str) -> usize {
        let index = *self.children.entry(name).or_insert_with(|| {
            let index = self.parts.len();
            self.parts.push(Part::Children {
                name,
                total: 0,
                kept: Vec::new(),
            });
            index
        });
        if let Part::Children { total, .. } = &mut self.parts[index] {
            *total += 1;
        }
        index
    }

    fn fields(self) -> super::Fields<'a> {
        self.parts
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(value) => Some(("#text".into(), Value::String(value.into()))),
                Part::Attribute(key, value) => Some((key, Value::String(value.into()))),
                Part::Children { kept, .. } if kept.is_empty() => None,
                Part::Children {
                    name,
                    total: 1,
                    mut kept,
                } => Some((name.into(), kept.pop()?)),
                Part::Children { name, kept, .. } => Some((name.into(), Value::Array(kept))),
            })
            .collect()
    }
}
