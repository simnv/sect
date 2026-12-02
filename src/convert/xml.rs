//! XML ranges always cover whole elements, even for attribute or text hits.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use quick_xml::events::{BytesStart, BytesText, Event};
use quick_xml::{Reader, XmlVersion};

use super::{Keep, Key, MAX_DEPTH, Result, TOO_DEEP, Value};

pub(super) fn prune<'a>(doc: &'a [u8], keep: Keep<'_>) -> Result<Option<Value<'a>>> {
    let bom = if doc.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let mut reader = Reader::from_reader(&doc[bom..]);
    let mut stack: Vec<Element<'a>> = Vec::new();
    let mut root = None;
    let mut text: Option<Range<usize>> = None;
    let mut version = XmlVersion::Implicit1_0;
    let mut buffer = Vec::new();

    loop {
        buffer.clear();
        let start = bom + reader.buffer_position() as usize;
        // Keep a single caller of the slice reader's read_event. Fat LTO
        // otherwise stops inlining it into the byte-exact engine's loop.
        let event = reader
            .read_event_into(&mut buffer)
            .map_err(|e| e.to_string())?;
        let end = bom + reader.buffer_position() as usize;
        let empty = matches!(event, Event::Empty(_));
        if matches!(event, Event::Text(_) | Event::GeneralRef(_)) {
            if stack.last().is_some_and(|el| el.keep) {
                text.get_or_insert(start..end).end = end;
            }
            continue;
        }
        if let Some(span) = text.take() {
            let hit = keep.hit_in(span.clone());
            let raw = utf8(&doc[span])?;
            stack.last_mut().expect("text in element").add_text(
                scalar(raw, false, version)?,
                false,
                hit,
            );
        }
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let name = utf8(&doc[start + 1..start + 1 + tag.name().as_ref().len()])?;
                let child = stack.last_mut().map(|parent| parent.record_child(name));
                let selected = keep.at(start);
                if !selected && (keep.invert || keep.next(start).is_none()) {
                    if !empty {
                        // QName must not borrow the reusable reader buffer.
                        reader
                            .read_to_end_into(quick_xml::name::QName(name), &mut buffer)
                            .map_err(|e| e.to_string())?;
                    }
                    continue;
                }
                let mut element = Element {
                    name,
                    name_hit: keep.hit(start + 1),
                    child,
                    keep: selected,
                    preserve: stack.last().is_some_and(|el| el.preserve),
                    attributes: false,
                    parts: Vec::new(),
                    children: HashMap::new(),
                    text: None,
                };
                element.attributes(&tag, version, start + 1, keep)?;
                stack.push(element);
                if empty {
                    close(&mut stack, &mut root)?;
                }
            }
            Event::End(_) => close(&mut stack, &mut root)?,
            Event::CData(_) => {
                if let Some(element) = stack.last_mut().filter(|el| el.keep) {
                    let raw = utf8(&doc[start + 9..end - 3])?;
                    let hit = keep.hit_in(start..end);
                    element.add_text(BytesText::from_escaped(raw).xml_content(version), true, hit);
                }
            }
            Event::Decl(decl) => {
                if decl.version().is_ok_and(|v| v == "1.1") {
                    version = XmlVersion::Explicit1_1;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(root)
}

fn utf8(data: &[u8]) -> Result<&str> {
    std::str::from_utf8(data).map_err(|e| e.to_string())
}

fn scalar(raw: &str, attribute: bool, version: XmlVersion) -> Result<Cow<'_, str>> {
    if !attribute && !raw.contains('&') {
        return Ok(BytesText::from_escaped(raw).xml_content(version));
    }
    crate::xml::conversion_scalar(raw, attribute, version)
        .map(Cow::Owned)
        .map_err(|e| e.message)
}

fn close<'a>(stack: &mut Vec<Element<'a>>, root: &mut Option<Value<'a>>) -> Result<()> {
    let Some(element) = stack.pop() else {
        return Ok(());
    };
    let (name, name_hit, child) = (element.name, element.name_hit, element.child);
    let Some((value, height)) = element.finish() else {
        return Ok(());
    };
    if height > MAX_DEPTH {
        return Err(TOO_DEEP.into());
    }
    if let Some(parent) = stack.last_mut() {
        let Part::Children {
            kept,
            height: max,
            hit,
            ..
        } = &mut parent.parts[child.expect("non-root")]
        else {
            unreachable!("child has a slot in its parent");
        };
        *max = (*max).max(height);
        *hit |= name_hit;
        kept.push(value);
    } else {
        *root = Some(Value::Object(vec![(Key::new(name, name_hit), value)]));
    }
    Ok(())
}

#[derive(Default)]
struct Text<'a> {
    value: Cow<'a, str>,
    hit: bool,
    start_locked: bool,
    end: usize,
}

const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

impl<'a> Text<'a> {
    fn append(&mut self, mut value: Cow<'a, str>, cdata: bool, preserve: bool) {
        if !self.start_locked && !cdata && !preserve {
            let start = value.len() - value.trim_start_matches(SPACE).len();
            match &mut value {
                Cow::Borrowed(s) => *s = &s[start..],
                Cow::Owned(s) => {
                    s.drain(..start);
                }
            }
        }
        self.start_locked |= cdata || !value.is_empty();
        let end = if cdata || preserve {
            value.len()
        } else {
            value.trim_end_matches(SPACE).len()
        };
        if end > 0 || cdata {
            self.end = self.value.len() + end;
        }
        if self.value.is_empty() {
            self.value = value;
        } else {
            self.value.to_mut().push_str(&value);
        }
    }

    fn finish(self) -> Cow<'a, str> {
        match self.value {
            Cow::Borrowed(s) => Cow::Borrowed(&s[..self.end]),
            Cow::Owned(mut s) => {
                s.truncate(self.end);
                Cow::Owned(s)
            }
        }
    }
}

enum Part<'a> {
    Text(Text<'a>),
    Attribute(Key, Value<'a>),
    Children {
        name: &'a str,
        total: usize,
        kept: Vec<Value<'a>>,
        height: usize,
        hit: bool,
    },
}

struct Element<'a> {
    name: &'a str,
    name_hit: bool,
    child: Option<usize>,
    keep: bool,
    preserve: bool,
    attributes: bool,
    parts: Vec<Part<'a>>,
    children: HashMap<&'a str, usize>,
    text: Option<usize>,
}

impl<'a> Element<'a> {
    fn attributes(
        &mut self,
        tag: &BytesStart<'_>,
        version: XmlVersion,
        start: usize,
        keep: Keep<'_>,
    ) -> Result<()> {
        let tag_addr = tag.as_ref().as_ptr().addr();
        for attribute in tag.attributes() {
            let attribute = attribute.map_err(|e| e.to_string())?;
            self.attributes = true;
            let name = attribute.key.as_ref();
            if !self.keep && name != "xml:space" {
                continue;
            }
            let value = scalar(attribute.value.as_ref(), true, version)?.into_owned();
            if name == "xml:space" {
                match value.as_str() {
                    "preserve" => self.preserve = true,
                    "default" => self.preserve = false,
                    _ => {}
                }
            }
            if self.keep {
                let key_at = start + (name.as_ptr().addr() - tag_addr);
                let value_at = start + (attribute.value.as_ref().as_ptr().addr() - tag_addr);
                let key = Key::new(format!("@{name}"), keep.hit(key_at));
                let value = Value::String(value.into()).marked(keep.hit(value_at - 1));
                self.parts.push(Part::Attribute(key, value));
            }
        }
        Ok(())
    }

    fn add_text(&mut self, value: Cow<'a, str>, cdata: bool, hit: bool) {
        let index = *self.text.get_or_insert_with(|| {
            let index = self.parts.len();
            self.parts.push(Part::Text(Text::default()));
            index
        });
        let Part::Text(text) = &mut self.parts[index] else {
            unreachable!("text has a slot in its element");
        };
        text.hit |= hit;
        text.append(value, cdata, self.preserve);
    }

    fn record_child(&mut self, name: &'a str) -> usize {
        let index = *self.children.entry(name).or_insert_with(|| {
            let index = self.parts.len();
            self.parts.push(Part::Children {
                name,
                total: 0,
                kept: Vec::new(),
                height: 0,
                hit: false,
            });
            index
        });
        if let Part::Children { total, .. } = &mut self.parts[index] {
            *total += 1;
        }
        index
    }

    fn finish(self) -> Option<(Value<'a>, usize)> {
        if !self.attributes && self.children.is_empty() {
            if !self.keep {
                return None;
            }
            let text = self.parts.into_iter().find_map(|part| match part {
                Part::Text(text) => {
                    let hit = text.hit;
                    Some(Value::String(text.finish()).marked(hit))
                }
                _ => None,
            });
            return Some((text.unwrap_or(Value::String(Cow::Borrowed(""))), 0));
        }

        let mut height = 0;
        let fields: super::Fields<'a> = self
            .parts
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(text) => {
                    let hit = text.hit;
                    let text = text.finish();
                    (!text.is_empty())
                        .then(|| (Key::new("#text", false), Value::String(text).marked(hit)))
                }
                Part::Attribute(key, value) => Some((key, value)),
                Part::Children { kept, .. } if kept.is_empty() => None,
                Part::Children {
                    name,
                    total: 1,
                    mut kept,
                    height: n,
                    hit,
                } => {
                    height = height.max(n);
                    Some((Key::new(name, hit), kept.pop()?))
                }
                Part::Children {
                    name,
                    kept,
                    height: n,
                    hit,
                    ..
                } => {
                    height = height.max(n + 1);
                    Some((Key::new(name, hit), Value::Array(kept)))
                }
            })
            .collect();
        (self.keep || !fields.is_empty()).then_some((Value::Object(fields), height + 1))
    }
}
