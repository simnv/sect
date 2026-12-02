use std::borrow::Cow;
use std::collections::HashSet;

use libyaml_safer::{Emitter, Encoding, Event, MappingStyle, ScalarStyle, SequenceStyle};
use serde_core::ser::{Error as _, Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::value::RawValue;
use toml_parser::decoder::IntegerRadix;
use toml_writer::{TomlStringBuilder, TomlWrite};

use super::{Fields, Number, Result, Value};
use crate::cli::OutputFormat;

pub(super) fn document(
    value: &Value<'_>,
    format: OutputFormat,
    stream: bool,
    pretty: bool,
) -> Result<Vec<u8>> {
    match format {
        OutputFormat::Json => {
            let mut out = if pretty && !stream {
                serde_json::to_vec_pretty(value)
            } else {
                serde_json::to_vec(value)
            }
            .map_err(|e| format!("cannot write JSON output: {e}"))?;
            out.push(b'\n');
            Ok(out)
        }
        OutputFormat::Yaml => {
            yaml(value, stream).map_err(|e| format!("cannot write YAML output: {e}"))
        }
        OutputFormat::Toml => toml(value).map(String::into_bytes),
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
            // YAML 1.2 core accepts these prefixes without digit separators.
            Self::TomlInt(raw, IntegerRadix::Hex | IntegerRadix::Oct) => {
                Ok(without_underscores(raw))
            }
            Self::TomlFloat("inf") => Ok(Cow::Borrowed(".inf")),
            Self::TomlFloat("+inf") => Ok(Cow::Borrowed("+.inf")),
            Self::TomlFloat("-inf") => Ok(Cow::Borrowed("-.inf")),
            Self::TomlFloat("nan" | "+nan" | "-nan") => Ok(Cow::Borrowed(".nan")),
            Self::TomlFloat(raw) | Self::TomlInt(raw, IntegerRadix::Dec) => {
                Ok(without_underscores(raw))
            }
            _ => self.json().map(|text| text.expect("finite number")),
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

fn yaml(value: &Value<'_>, explicit: bool) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    {
        let mut out = Emitter::new();
        out.set_output_string(&mut buffer);
        out.set_unicode(true);
        out.set_width(-1);
        emit(&mut out, Event::stream_start(Encoding::Utf8))?;
        emit(&mut out, Event::document_start(None, &[], !explicit))?;
        yaml_value(&mut out, value)?;
        emit(&mut out, Event::document_end(true))?;
        emit(&mut out, Event::stream_end())?;
    }
    Ok(buffer)
}

fn emit(out: &mut Emitter<'_>, event: Event) -> Result<()> {
    out.emit(event).map_err(|e| format!("{e:?}"))
}

fn yaml_value(out: &mut Emitter<'_>, value: &Value<'_>) -> Result<()> {
    match value {
        Value::Object(fields) => {
            emit(
                out,
                Event::mapping_start(None, None, true, MappingStyle::Block),
            )?;
            let mut names = HashSet::new();
            for (key, value) in fields {
                if !names.insert(key) {
                    return Err(format!("duplicate key {key:?}"));
                }
                yaml_string(out, key)?;
                yaml_value(out, value)?;
            }
            emit(out, Event::mapping_end())
        }
        Value::Array(values) => {
            emit(
                out,
                Event::sequence_start(None, None, true, SequenceStyle::Block),
            )?;
            for value in values {
                yaml_value(out, value)?;
            }
            emit(out, Event::sequence_end())
        }
        Value::String(text) => yaml_string(out, text),
        Value::Date(text) => yaml_string(out, text),
        Value::Number(number) => yaml_plain(out, &number.yaml()?),
        Value::Bool(true) => yaml_plain(out, "true"),
        Value::Bool(false) => yaml_plain(out, "false"),
        Value::Null => yaml_plain(out, "null"),
    }
}

fn yaml_plain(out: &mut Emitter<'_>, value: &str) -> Result<()> {
    emit(
        out,
        Event::scalar(None, None, value, true, true, ScalarStyle::Plain),
    )
}

fn yaml_string(out: &mut Emitter<'_>, value: &str) -> Result<()> {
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
        emit(
            out,
            Event::scalar(None, None, value, false, true, ScalarStyle::DoubleQuoted),
        )
    }
}

fn toml(value: &Value<'_>) -> Result<String> {
    let Value::Object(fields) = value else {
        return Err("TOML output requires a table at the root".into());
    };
    validate_toml(value)?;
    let mut out = String::new();
    let mut write = || {
        toml_fields(&mut out, fields, false)?;
        // An empty document still counts as a document that was emitted.
        if fields.is_empty() {
            out.newline()?;
        }
        Ok(())
    };
    write().map_err(|_: std::fmt::Error| "could not serialize TOML output".to_owned())?;
    Ok(out)
}

fn validate_toml(value: &Value<'_>) -> Result<()> {
    match value {
        Value::Object(fields) => {
            let mut names = HashSet::new();
            for (key, value) in fields {
                if !names.insert(key) {
                    return Err(format!(
                        "TOML output cannot represent duplicate key {key:?}"
                    ));
                }
                validate_toml(value)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                validate_toml(item)?;
            }
        }
        Value::Null => return Err("TOML output cannot represent null".into()),
        Value::Number(number) => number.validate_toml()?,
        _ => {}
    }
    Ok(())
}

fn toml_fields(out: &mut String, fields: &Fields<'_>, inline: bool) -> std::fmt::Result {
    for (i, (key, value)) in fields.iter().enumerate() {
        if inline && i > 0 {
            out.val_sep()?;
            out.space()?;
        }
        out.key(key.as_str())?;
        out.space()?;
        out.keyval_sep()?;
        out.space()?;
        toml_value(out, value)?;
        if !inline {
            out.newline()?;
        }
    }
    Ok(())
}

fn toml_value(out: &mut String, value: &Value<'_>) -> std::fmt::Result {
    match value {
        Value::Object(fields) => {
            // Inline tables keep heterogeneous keys in their original order.
            out.open_inline_table()?;
            if !fields.is_empty() {
                out.space()?;
                toml_fields(out, fields, true)?;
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
        // Keep newlines escaped, including a literal record separator.
        Value::String(text) => out.value(TomlStringBuilder::new(text).as_basic()),
        Value::Date(raw) => {
            out.push_str(raw);
            Ok(())
        }
        Value::Number(number) => {
            out.push_str(number.raw());
            Ok(())
        }
        Value::Bool(value) => out.value(*value),
        Value::Null => unreachable!("null was rejected before writing TOML"),
    }
}
