//! Conversion reads source positions from the engine's selection. This is
//! deliberately separate from the byte-exact emitter and never matches text.

mod json;
mod serialize;
mod toml;
mod xml;
mod yaml;

use std::borrow::Cow;
use std::ops::Range;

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

impl Keep<'_> {
    fn at(self, pos: usize) -> bool {
        let next = self.members.partition_point(|span| span.end <= pos);
        let selected = self.members.get(next).is_some_and(|span| span.start <= pos);
        selected != self.invert
    }
}

pub(crate) fn document(
    kind: Kind,
    doc: &[u8],
    selection: &Selection,
    invert: bool,
    format: OutputFormat,
    pretty: bool,
) -> Result<Option<Vec<u8>>> {
    if (!invert && selection.members.is_empty())
        || (invert && selection.error.is_some())
        || doc.iter().all(u8::is_ascii_whitespace)
    {
        return Ok(None);
    }
    // On a syntax error, use the valid prefix to recover completed selections,
    // and close their open containers in the converted document.
    let end = selection.error.as_ref().map_or(doc.len(), |e| e.offset);
    let keep = Keep {
        members: &selection.members,
        invert,
    };
    let value = match kind {
        Kind::Json | Kind::Jsonl => json::prune(&doc[..end], keep)?,
        Kind::Toml => toml::prune(&doc[..end], keep, selection.error.is_some())?,
        Kind::Xml => xml::prune(&doc[..end], keep)?,
        Kind::Yaml => {
            let docs = yaml::prune(&doc[..end], keep, selection.error.is_some())?;
            let stream = docs.len() > 1;
            let mut out = Vec::new();
            for (i, value) in docs.iter().enumerate() {
                if i > 0 && format == OutputFormat::Toml {
                    // As for JSON Lines: TOML has no multi-document reader.
                    out.extend_from_slice(b"# ---\n");
                }
                out.extend(serialize::document(value, format, stream, pretty)?);
            }
            return Ok((!docs.is_empty()).then_some(out));
        }
    };
    value
        .map(|value| serialize::document(&value, format, kind == Kind::Jsonl, pretty))
        .transpose()
}
