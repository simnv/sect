mod json;
mod toml;
mod xml;
mod yaml;

use super::{Family, MAX_NESTING, Syntax, Variant};
use crate::{
    highlight::{Class, Highlighter, Span},
    lines::{content, line_end},
};

pub(super) const FAMILY: Family = Family {
    name: "Structured",
    variants: &[
        Variant::new("json", &[]),
        Variant::new("jsonl", &[]),
        Variant::new("yaml", &[]),
        Variant::new("toml", &[]),
        Variant::new("xml", &[]),
    ],
    markers: &[],
    make,
};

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

    fn skip(&mut self, bytes: &[u8]) {
        let mut unused = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let end = line_end(bytes, at);
            self.scan::<false>(content(&bytes[at..end]), &mut unused);
            at = end;
        }
    }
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
