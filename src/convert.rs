//! Conversion reads source positions from the engine's selection. This is
//! deliberately separate from the byte-exact emitter and never matches text.

mod json;
mod output;
mod serialize;
mod toml;
mod xml;
mod yaml;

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
    /// A YAML integer or float, as JSON number text.
    Yaml(Cow<'a, str>),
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

#[derive(Clone, Copy)]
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
            Body::CompleteJson(source) => serialize::write_control_escaped(&mut out, |out| {
                json::write_complete(source, options.pretty && !options.stream, out)
            }),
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
        Kind::Yaml => unreachable!("YAML uses the document stream route"),
    };
    Ok(value.map(|value| Document(Body::Tree(value))))
}

pub(crate) struct YamlDocuments<'a, 's> {
    stream: yaml::Stream<'a, 's>,
    pub(crate) multiple: bool,
}

impl<'a> Iterator for YamlDocuments<'a, '_> {
    type Item = std::result::Result<Document<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        self.stream.next().map(|value| {
            value
                .map(|value| Document(Body::Tree(value)))
                .map_err(Error::from)
        })
    }
}

pub(crate) fn yaml_documents<'a, 's>(
    doc: &'a [u8],
    selection: &'s Selection,
    invert: bool,
) -> YamlDocuments<'a, 's> {
    let keep = Keep {
        members: &selection.members,
        invert,
    };
    let end = selection
        .error
        .as_ref()
        .map_or(doc.len(), |error| error.offset);
    let stream = yaml::prune(&doc[..end], keep, selection.error.is_some());
    YamlDocuments {
        multiple: stream.multiple,
        stream,
    }
}

pub(crate) fn yaml_restart(doc: &[u8], error: usize) -> Option<usize> {
    yaml::restart(doc, error)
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
