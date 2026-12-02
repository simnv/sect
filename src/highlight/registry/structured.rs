mod json;
mod toml;
mod xml;
mod yaml;

use super::{Family, MAX_NESTING, Marker, Syntax, Variant};
use crate::{
    detect::{aligned_mapping_value, mapping_key_start, mapping_separator},
    highlight::{Class, Highlighter, Span},
    lines::content,
};

pub(super) const FAMILY: Family = Family {
    name: "Structured",
    variants: &[
        Variant::new("json", &[]),
        Variant::new("jsonl", &[]),
        Variant::new("xml", &[]),
    ],
    markers: &[],
    make,
};

pub(super) const YAML: Family = Family {
    name: "Structured",
    variants: &[Variant::new("yaml", &[])],
    markers: &[],
    make,
};

/// Score YAML with the original indentation. Aligned values and plain
/// rows under an empty key are evidence against YAML.
pub(super) fn yaml_score<'a>(lines: impl Iterator<Item = &'a [u8]>) -> u16 {
    let (mut mappings, mut structured, mut sequence) = (0u16, 0u16, 0u16);
    let mut empty_key = None;
    let mut block = None;
    let mut aligned = false;
    for raw in lines {
        let body = raw.trim_ascii_start();
        let line = body.trim_ascii_end();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let column = raw.len() - body.len();
        if block.is_some_and(|key| column > key) {
            continue;
        }
        block = None;
        if raw[..column].contains(&b'\t') {
            return 0;
        }
        let item = matches!(line, [b'-'] | [b'-', b' ' | b'\t', ..]);
        let colon = mapping_separator(line);
        if empty_key.take().is_some_and(|key| column > key)
            && colon.is_none()
            && !item
            && !matches!(line[0], b'[' | b'{' | b'"' | b'\'' | b'?' | b'&' | b'!' | b'*' | b'|' | b'>')
        {
            return 0;
        }
        let Some(colon) = colon else {
            if matches!(line.first(), Some(b'|' | b'>'))
                || item && matches!(line[1..].trim_ascii_start().first(), Some(b'|' | b'>'))
            {
                block = Some(column);
            }
            continue;
        };
        let value = &line[colon + 1..];
        let point = if aligned_mapping_value(value) {
            if aligned {
                return 0;
            }
            aligned = true;
            0
        } else {
            1
        };
        mappings = (mappings + point).min(2);
        sequence = (sequence + point * u16::from(item)).min(2);
        let key = column + mapping_key_start(line);
        match value.trim_ascii_start().first() {
            None | Some(b'#') => {
                empty_key = Some(key);
                structured = (structured + point).min(2);
            }
            Some(b'|' | b'>') => {
                block = Some(key);
                structured = (structured + point).min(2);
            }
            _ => {}
        }
    }
    2 * (mappings + structured + sequence)
}

pub(super) const TOML: Family = Family {
    name: "Structured",
    variants: &[Variant::new("toml", &[])],
    markers: &[
        Marker::new(|line| table_header(line).is_some(), 1),
        Marker::new(|line| table_header(line) == Some(true), 1),
        Marker::new(toml_assignment, 3),
    ],
    make,
};

fn bare_key_path(path: &[u8]) -> bool {
    path.split(|&b| b == b'.').all(|segment| {
        let segment = segment.trim_ascii();
        !segment.is_empty()
            && segment.iter().all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    })
}

/// Return true for a table array and false for a table.
fn table_header(line: &[u8]) -> Option<bool> {
    let body = line.strip_prefix(b"[")?;
    let array = body.starts_with(b"[");
    let body = &body[usize::from(array)..];
    let close = memchr::memchr(b']', body)?;
    let tail = body.get(close + 1 + usize::from(array)..)?.trim_ascii_start();
    (bare_key_path(&body[..close])
        && (!array || body.get(close + 1) == Some(&b']'))
        && (tail.is_empty() || tail.starts_with(b"#"))).then_some(array)
}

fn toml_assignment(line: &[u8]) -> bool {
    let Some(eq) = memchr::memchr(b'=', line) else {
        return false;
    };
    let (key, value) = (&line[..eq], line[eq + 1..].trim_ascii_start());
    bare_key_path(key)
        && !value.is_empty()
        && (key.contains(&b'.') || matches!(value.first(), Some(b'\"' | b'\'' | b'[')))
}

fn make(syntax: Syntax) -> Box<dyn Highlighter> {
    match syntax.name() {
        "json" => Box::new(Scanner(json::Json::<false>::default())),
        "jsonl" => Box::new(Scanner(json::Json::<true>::default())),
        "toml" => Box::new(Scanner(toml::Toml::default())),
        "xml" => Box::new(Scanner(xml::Xml::default())),
        "yaml" => Box::new(Scanner(yaml::Yaml::default())),
        _ => unreachable!("registered structured syntax"),
    }
}

// The selection engines give hit positions, not all token positions.
// The lexer also works when an explicit syntax is used in text mode.
trait Lexer {
    fn scan<const EMIT: bool>(&mut self, line: &[u8], spans: &mut Vec<Span>);
    fn skip(&mut self, bytes: &[u8]);
}

struct Scanner<T>(T);

impl<T: Lexer> Highlighter for Scanner<T> {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.0.scan::<true>(content(line), spans);
    }

    fn skip(&mut self, bytes: &[u8]) {
        self.0.skip(bytes);
    }
}

/// Store frame data only up to the depth limit. Count deeper frames so
/// that a close can return the scanner to the last stored frame.
struct Nesting<T> {
    frames: Vec<T>,
    extra: usize,
}

impl<T> Default for Nesting<T> {
    fn default() -> Self {
        Self { frames: Vec::new(), extra: 0 }
    }
}

impl<T> Nesting<T> {
    fn push(&mut self, frame: T) {
        if self.frames.len() < MAX_NESTING {
            self.frames.push(frame);
        } else {
            self.extra = self.extra.saturating_add(1);
        }
    }

    fn pop(&mut self) {
        if self.extra == 0 {
            self.frames.pop();
        } else {
            self.extra -= 1;
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.extra = 0;
    }

    fn overflow(&self) -> bool {
        self.extra != 0
    }

    fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    fn last(&self) -> Option<&T> {
        (!self.overflow()).then(|| self.frames.last()).flatten()
    }

    fn last_mut(&mut self) -> Option<&mut T> {
        (!self.overflow()).then(|| self.frames.last_mut()).flatten()
    }

    #[cfg(test)]
    fn capacity(&self) -> usize {
        self.frames.capacity()
    }
}

#[inline]
fn span<const EMIT: bool>(out: &mut Vec<Span>, start: usize, end: usize, class: Class) {
    if EMIT && start < end {
        out.push(Span::new(start, end, class));
    }
}

#[inline]
fn space(line: &[u8], mut at: usize) -> usize {
    while matches!(line.get(at), Some(b' ' | b'\t' | b'\r')) {
        at += 1;
    }
    at
}

// The start of the body follows the opening quote. At most one scan
// of the body is necessary, even if it has no closing quote.
fn quote_end(line: &[u8], mut at: usize, quote: u8, slash: bool) -> Option<usize> {
    while let Some(&b) = line.get(at) {
        if b == quote {
            return Some(at + 1);
        }
        at += if slash && b == b'\\' { 2 } else { 1 };
    }
    None
}
