use std::borrow::Cow;
use std::collections::HashSet;
use std::{fmt, io};

use libyaml_safer::{Emitter, Encoding, Event, MappingStyle, ScalarStyle, SequenceStyle};
use serde_core::ser::{Error as _, Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::value::RawValue;
use toml_parser::decoder::IntegerRadix;
use toml_writer::{TomlStringBuilder, TomlWrite};

use super::{Fields, Number, Result, Value};
use crate::cli::OutputFormat;

pub(super) fn write(
    value: &Value<'_>,
    format: OutputFormat,
    stream: bool,
    pretty: bool,
    out: &mut dyn io::Write,
) -> io::Result<()> {
    match format {
        OutputFormat::Json => {
            if pretty && !stream {
                serde_json::to_writer_pretty(&mut *out, value)?;
            } else {
                serde_json::to_writer(&mut *out, value)?;
            }
            out.write_all(b"\n")
        }
        OutputFormat::Yaml => yaml(value, stream, out).map_err(|error| {
            let kind = std::error::Error::source(&error)
                .and_then(|source| source.downcast_ref::<io::Error>())
                .map_or(io::ErrorKind::InvalidData, io::Error::kind);
            io::Error::new(kind, error)
        }),
        OutputFormat::Toml => toml(value, out),
    }
}

// serde_json's generic SerializeMap preserves the order and duplicates
// without relying on the map in serde_json::Value. RawValue prevents a
// floating-point round trip and preserves JSON number spellings like -0.
impl Serialize for Value<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Value::Object(fields) => {
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (key, value) in fields {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
            Value::Array(values) => {
                let mut seq = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    seq.serialize_element(value)?;
                }
                seq.end()
            }
            Value::String(text) => serializer.serialize_str(text),
            Value::Date(text) => serializer.serialize_str(text),
            Value::Number(number) => match number.json().map_err(S::Error::custom)? {
                Some(text) => serde_json::from_str::<&RawValue>(&text)
                    .map_err(S::Error::custom)?
                    .serialize(serializer),
                None => serializer.serialize_str(number.raw()),
            },
            Value::Bool(value) => serializer.serialize_bool(*value),
            Value::Null => serializer.serialize_none(),
        }
    }
}

impl<'a> Number<'a> {
    fn raw(&self) -> &str {
        match self {
            Self::Json(raw) | Self::TomlInt(raw, _) | Self::TomlFloat(raw) => raw,
            Self::Yaml(text) => text,
        }
    }

    fn json(&self) -> Result<Option<Cow<'a, str>>> {
        let converted = match *self {
            Self::Json(raw) => Cow::Borrowed(raw),
            Self::Yaml(ref text) => text.clone(),
            Self::TomlInt(raw, IntegerRadix::Dec) => decimal(raw),
            Self::TomlInt(raw, radix) => {
                let value = u64::from_str_radix(&raw[2..].replace('_', ""), radix.value())
                    .map_err(|_| "TOML integer exceeds 64 bits".to_owned())?;
                Cow::Owned(value.to_string())
            }
            Self::TomlFloat(raw) => match raw {
                "nan" | "+nan" | "-nan" | "inf" | "+inf" | "-inf" => return Ok(None),
                _ => decimal(raw),
            },
        };
        Ok(Some(converted))
    }

    fn yaml(&self) -> Result<Cow<'a, str>> {
        match *self {
            Self::TomlFloat("inf" | "+inf") => return Ok(Cow::Borrowed(".inf")),
            Self::TomlFloat("-inf") => return Ok(Cow::Borrowed("-.inf")),
            Self::TomlFloat("nan" | "+nan" | "-nan") => return Ok(Cow::Borrowed(".nan")),
            _ => {}
        }
        let text = self.json()?.expect("finite number");
        let Some(exp) = text.find(['e', 'E']) else {
            return Ok(text);
        };
        let mantissa = &text[..exp];
        let exponent = &text[exp + 1..];
        let point = if mantissa.contains('.') { "" } else { ".0" };
        let sign = if exponent.starts_with(['+', '-']) {
            ""
        } else {
            "+"
        };
        if point.is_empty() && sign.is_empty() {
            Ok(text)
        } else {
            Ok(Cow::Owned(format!(
                "{mantissa}{point}{}{sign}{exponent}",
                &text[exp..exp + 1]
            )))
        }
    }

    fn validate_toml(&self) -> Result<()> {
        let raw = self.raw();
        let fits = match *self {
            Self::Json(_) | Self::Yaml(_) if !raw.contains(['.', 'e', 'E']) => {
                raw.parse::<i64>().is_ok()
            }
            Self::TomlInt(_, IntegerRadix::Dec) => raw.replace('_', "").parse::<i64>().is_ok(),
            Self::TomlInt(_, radix) => {
                i64::from_str_radix(&raw[2..].replace('_', ""), radix.value()).is_ok()
            }
            _ => true,
        };
        if fits {
            Ok(())
        } else {
            Err("TOML output cannot represent an integer outside the signed 64-bit range".into())
        }
    }
}

fn without_underscores(raw: &str) -> Cow<'_, str> {
    if raw.contains('_') {
        Cow::Owned(raw.replace('_', ""))
    } else {
        Cow::Borrowed(raw)
    }
}

fn decimal(raw: &str) -> Cow<'_, str> {
    without_underscores(raw.strip_prefix('+').unwrap_or(raw))
}

fn yaml(value: &Value<'_>, explicit: bool, out: &mut dyn io::Write) -> libyaml_safer::Result<()> {
    let mut emitter = Emitter::new();
    emitter.set_output(out);
    emitter.set_unicode(true);
    emitter.set_width(-1);
    emitter.emit(Event::stream_start(Encoding::Utf8))?;
    emitter.emit(Event::document_start(None, &[], !explicit))?;
    yaml_value(&mut emitter, value)?;
    emitter.emit(Event::document_end(true))?;
    emitter.emit(Event::stream_end())
}

fn yaml_value(out: &mut Emitter<'_>, value: &Value<'_>) -> libyaml_safer::Result<()> {
    match value {
        Value::Object(fields) => {
            out.emit(Event::mapping_start(None, None, true, MappingStyle::Block))?;
            for (key, value) in fields {
                yaml_string(out, key)?;
                yaml_value(out, value)?;
            }
            out.emit(Event::mapping_end())
        }
        Value::Array(values) => {
            out.emit(Event::sequence_start(
                None,
                None,
                true,
                SequenceStyle::Block,
            ))?;
            for value in values {
                yaml_value(out, value)?;
            }
            out.emit(Event::sequence_end())
        }
        Value::String(text) => yaml_string(out, text),
        Value::Date(text) => yaml_string(out, text),
        Value::Number(number) => yaml_plain(out, &number.yaml().expect("number was validated")),
        Value::Bool(true) => yaml_plain(out, "true"),
        Value::Bool(false) => yaml_plain(out, "false"),
        Value::Null => yaml_plain(out, "null"),
    }
}

fn yaml_plain(out: &mut Emitter<'_>, value: &str) -> libyaml_safer::Result<()> {
    out.emit(Event::scalar(
        None,
        None,
        value,
        true,
        true,
        ScalarStyle::Plain,
    ))
}

fn yaml_string(out: &mut Emitter<'_>, value: &str) -> libyaml_safer::Result<()> {
    // Keep strings from resolving as scalars under YAML 1.2 and 1.1.
    let plain = value.as_bytes().split_first().is_some_and(|(first, rest)| {
        (first.is_ascii_alphabetic() || *first == b'_')
            && rest
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    }) && !["null", "true", "false", "y", "n", "yes", "no", "on", "off"]
        .iter()
        .any(|keyword| value.eq_ignore_ascii_case(keyword));
    if plain {
        yaml_plain(out, value)
    } else {
        out.emit(Event::scalar(
            None,
            None,
            value,
            false,
            true,
            ScalarStyle::DoubleQuoted,
        ))
    }
}

pub(super) fn validate(value: &Value<'_>, format: OutputFormat) -> Result<()> {
    if format == OutputFormat::Toml && !matches!(value, Value::Object(_)) {
        return Err("TOML output requires a table at the root ($)".into());
    }
    validate_value(value, format, &mut Vec::new())
}

enum Step<'a> {
    Key(&'a str),
    Index(usize),
}

fn path_error(path: &[Step<'_>], msg: &str) -> String {
    use fmt::Write as _;
    let mut result = format!("{msg} at $");
    for step in path {
        match step {
            Step::Index(index) => write!(result, "[{index}]").expect("String writer"),
            Step::Key(key)
                if !key.is_empty()
                    && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
            {
                write!(result, ".{key}").expect("String writer");
            }
            Step::Key(key) => write!(
                result,
                "[{}]",
                serde_json::to_string(key).expect("key can serialize")
            )
            .expect("String writer"),
        }
    }
    result
}

fn validate_value<'a>(
    value: &'a Value<'_>,
    format: OutputFormat,
    path: &mut Vec<Step<'a>>,
) -> Result<()> {
    if path.len() > super::MAX_DEPTH {
        return Err(path_error(path, super::TOO_DEEP));
    }
    match value {
        Value::Object(fields) => {
            let mut names = HashSet::new();
            for (key, value) in fields {
                path.push(Step::Key(key));
                if format != OutputFormat::Json && !names.insert(key) {
                    let msg = if format == OutputFormat::Toml {
                        "TOML output"
                    } else {
                        "YAML output"
                    };
                    return Err(path_error(
                        path,
                        &format!("{msg} cannot represent a duplicate key"),
                    ));
                }
                validate_value(value, format, path)?;
                path.pop();
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                path.push(Step::Index(index));
                validate_value(item, format, path)?;
                path.pop();
            }
        }
        Value::Null if format == OutputFormat::Toml => {
            return Err(path_error(path, "TOML output cannot represent null"));
        }
        Value::Number(number) if format == OutputFormat::Toml => {
            number
                .validate_toml()
                .map_err(|error| path_error(path, &error))?;
        }
        Value::Number(number @ Number::TomlInt(_, radix)) if *radix != IntegerRadix::Dec => {
            number.json().map_err(|error| path_error(path, &error))?;
        }
        _ => {}
    }
    Ok(())
}

struct TomlOut<'a> {
    out: &'a mut dyn io::Write,
    error: Option<io::Error>,
}

impl fmt::Write for TomlOut<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.out.write_all(text.as_bytes()).map_err(|error| {
            self.error = Some(error);
            fmt::Error
        })
    }
}

fn toml(value: &Value<'_>, out: &mut dyn io::Write) -> io::Result<()> {
    let Value::Object(fields) = value else {
        unreachable!("validated root table")
    };
    let mut writer = TomlOut { out, error: None };
    table(&mut writer, fields, &mut Vec::new())
        .map_err(|_| writer.error.expect("TOML output write error"))
}

fn is_section(value: &Value<'_>) -> bool {
    match value {
        Value::Object(_) => true,
        Value::Array(items) => {
            !items.is_empty() && items.iter().all(|item| matches!(item, Value::Object(_)))
        }
        _ => false,
    }
}

fn table<'a>(
    out: &mut impl TomlWrite,
    fields: &'a Fields<'_>,
    path: &mut Vec<&'a str>,
) -> fmt::Result {
    for (key, item) in fields.iter().filter(|(_, item)| !is_section(item)) {
        pair(out, key, item)?;
        out.newline()?;
    }
    for (key, item) in fields.iter().filter(|(_, item)| is_section(item)) {
        path.push(key);
        match item {
            Value::Object(fields) => {
                table_header(out, path, false)?;
                table(out, fields, path)?;
            }
            Value::Array(items) => {
                for item in items {
                    let Value::Object(fields) = item else {
                        unreachable!("array of tables")
                    };
                    table_header(out, path, true)?;
                    table(out, fields, path)?;
                }
            }
            _ => unreachable!("section predicate"),
        }
        path.pop();
    }
    Ok(())
}

fn table_header(out: &mut impl TomlWrite, path: &[&str], array: bool) -> fmt::Result {
    if array {
        out.open_array_of_tables_header()?;
    } else {
        out.open_table_header()?;
    }
    for (i, key) in path.iter().enumerate() {
        if i > 0 {
            out.key_sep()?;
        }
        out.key(*key)?;
    }
    if array {
        out.close_array_of_tables_header()?;
    } else {
        out.close_table_header()?;
    }
    out.newline()
}

fn pair(out: &mut impl TomlWrite, key: &str, value: &Value<'_>) -> fmt::Result {
    out.key(key)?;
    out.space()?;
    out.keyval_sep()?;
    out.space()?;
    toml_value(out, value)
}

fn toml_value(out: &mut impl TomlWrite, value: &Value<'_>) -> fmt::Result {
    match value {
        Value::Object(fields) => {
            out.open_inline_table()?;
            for (i, (key, value)) in fields.iter().enumerate() {
                if i > 0 {
                    out.val_sep()?;
                }
                out.space()?;
                pair(out, key, value)?;
            }
            if !fields.is_empty() {
                out.space()?;
            }
            out.close_inline_table()
        }
        Value::Array(items) => {
            out.open_array()?;
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.val_sep()?;
                    out.space()?;
                }
                toml_value(out, item)?;
            }
            out.close_array()
        }
        Value::String(text) => out.value(TomlStringBuilder::new(text).as_basic()),
        Value::Date(raw) => out.write_str(raw),
        Value::Number(number) => out.write_str(number.raw()),
        Value::Bool(value) => out.value(*value),
        Value::Null => unreachable!("null was rejected before writing TOML"),
    }
}
