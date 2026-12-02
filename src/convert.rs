//! Conversion reads source positions from the engine's selection. This is
//! deliberately separate from the byte-exact emitter and never matches text.

mod json;
mod output;
mod serialize;
mod toml;
mod xml;

use std::borrow::Cow;
use std::io::{self, Write};
use std::ops::Range;

use encoding_rs::Encoding;

use crate::cli::OutputFormat;
use crate::detect::Kind;
use crate::format::Selection;

// Bound recursive construction, serialization and destruction of the output.
const MAX_DEPTH: usize = 128;
const TOO_DEEP: &str = "document is nested too deeply for output conversion";

type Fields<'a> = Vec<(String, Value<'a>)>;
type Result<T> = std::result::Result<T, String>;

enum Value<'a> {
    Object(Fields<'a>),
    Array(Vec<Value<'a>>),
    String(Cow<'a, str>),
    Number(Number<'a>),
    Bool(bool),
    Null,
    Date(&'a str),
}

enum Number<'a> {
    Json(&'a str),
    TomlFloat(&'a str),
    TomlInt(&'a str, toml_parser::decoder::IntegerRadix),
}

#[derive(Clone, Copy)]
struct Keep<'a> {
    members: &'a [Range<usize>],
    invert: bool,
}

impl<'a> Keep<'a> {
    fn at(self, pos: usize) -> bool {
        let selected = self.next(pos).is_some_and(|span| span.start <= pos);
        selected != self.invert
    }

    fn next(self, pos: usize) -> Option<&'a Range<usize>> {
        let index = self.members.partition_point(|span| span.end <= pos);
        self.members.get(index)
    }
}

pub(crate) enum Error {
    Message(String),
    Located { offset: usize, message: String },
}

pub(crate) struct Document<'a>(Body<'a>);

enum Body<'a> {
    Tree(Value<'a>),
    CompleteJson(&'a [u8]),
}

pub(crate) struct Output {
    pub(crate) format: OutputFormat,
    pub(crate) stream: bool,
    pub(crate) pretty: bool,
    pub(crate) encoding: Option<&'static Encoding>,
    pub(crate) line_buffered: bool,
}

impl Document<'_> {
    pub(crate) fn validate(&self, format: OutputFormat) -> std::result::Result<(), Error> {
        match &self.0 {
            Body::Tree(value) => serialize::validate(value, format).map_err(Error::Message),
            Body::CompleteJson(_) => Ok(()),
        }
    }

    pub(crate) fn write(self, out: &mut dyn Write, options: Output) -> io::Result<()> {
        let mut out = output::Writer::new(out, &options);
        match self.0 {
            Body::Tree(value) => serialize::write(
                &value,
                options.format,
                options.stream,
                options.pretty,
                &mut out,
            ),
            Body::CompleteJson(source) => {
                json::write_complete(source, options.pretty && !options.stream, &mut out)
            }
        }
    }
}

pub(crate) fn document<'a>(
    kind: Kind,
    doc: &'a [u8],
    selection: &Selection,
    invert: bool,
    format: OutputFormat,
) -> std::result::Result<Option<Document<'a>>, Error> {
    if matches!(kind, Kind::Json | Kind::Jsonl) && selection.error.is_none() {
        json::check_surrogates(doc)?;
    }
    if (!invert && selection.members.is_empty() && kind != Kind::Toml)
        || selection.error.is_some()
        || doc.iter().all(u8::is_ascii_whitespace)
    {
        return Ok(None);
    }
    if matches!(kind, Kind::Json | Kind::Jsonl)
        && format == OutputFormat::Json
        && invert
        && selection.members.is_empty()
    {
        return json::complete(doc).map(|doc| Some(Document(Body::CompleteJson(doc))));
    }
    let keep = Keep {
        members: &selection.members,
        invert,
    };
    let value = match kind {
        Kind::Json | Kind::Jsonl => json::prune(doc, keep).map_err(Error::Message)?,
        Kind::Toml => toml::prune(doc, keep).map_err(|error| Error::Located {
            offset: error.offset,
            message: error.message,
        })?,
        Kind::Xml => xml::prune(doc, keep).map_err(Error::Message)?,
        Kind::Yaml => return Err(Error::Message("YAML input is not supported yet".into())),
    };
    Ok(value.map(|value| Document(Body::Tree(value))))
}

/// The ordinary sniff can fall back to text from a malformed candidate.
/// Conversion reports its parser diagnostic for a recognizable opener.
pub(crate) fn malformed_candidate(window: &[u8]) -> Option<Kind> {
    let start = window.iter().position(|b| !b.is_ascii_whitespace())?;
    let rest = &window[start..];
    match rest {
        [b'{' | b'"', ..] => Some(Kind::Json),
        [b'[', tail @ ..] if json_array_candidate(tail.trim_ascii_start()) => Some(Kind::Json),
        [b'<', b'!', ..] if rest.starts_with(b"<!DOCTYPE") => Some(Kind::Xml),
        [b'<', b, ..]
            if b.is_ascii_alphabetic() || *b >= 0x80 || matches!(b, b'_' | b':' | b'?') =>
        {
            Some(Kind::Xml)
        }
        _ => None,
    }
}

fn json_array_candidate(tail: &[u8]) -> bool {
    matches!(
        tail,
        [] | [b'{' | b'[' | b'"' | b'-' | b'0'..=b'9' | b']', ..]
    ) || [b"true".as_slice(), b"false", b"null"]
        .iter()
        .any(|literal| tail.starts_with(literal) || literal.starts_with(tail))
}
