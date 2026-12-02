//! Block YAML output for the converter's string-keyed value model.
//! Collections are walked with an explicit stack and scalars are streamed.

use std::{io, slice};

use super::Value;

pub(super) fn write(value: &Value<'_>, stream: bool, out: &mut dyn io::Write) -> io::Result<()> {
    if stream {
        out.write_all(b"---\n")?;
    }
    let Some(root) = Children::of(value) else {
        return leaf(out, value);
    };
    let mut stack = vec![root];
    let mut after_dash = false;
    while let Some(depth) = stack.len().checked_sub(1) {
        let Some((key, child)) = stack[depth].next_item() else {
            stack.pop();
            continue;
        };
        // A nested sequence item starts on the same line as its dash.
        // Only its first entry skips the indentation at the new depth.
        if !std::mem::take(&mut after_dash) {
            indent(out, depth)?;
        }
        if let Some(key) = key {
            let plain = is_plain(key);
            if !simple_key(key, plain) {
                out.write_all(b"? ")?;
                string(out, key, plain)?;
                out.write_all(b"\n")?;
                indent(out, depth)?;
            } else {
                string(out, key, plain)?;
            }
            out.write_all(b":")?;
        } else {
            out.write_all(b"-")?;
        }
        if let Some(children) = Children::of(child) {
            after_dash = key.is_none();
            out.write_all(if after_dash { b" " } else { b"\n" })?;
            stack.push(children);
        } else {
            out.write_all(b" ")?;
            leaf(out, child)?;
        }
    }
    Ok(())
}

enum Children<'v, 's> {
    Map(slice::Iter<'v, (String, Value<'s>)>),
    Seq(slice::Iter<'v, Value<'s>>),
}

impl<'v, 's> Children<'v, 's> {
    fn of(value: &'v Value<'s>) -> Option<Self> {
        match value {
            Value::Object(entries) if !entries.is_empty() => Some(Self::Map(entries.iter())),
            Value::Array(items) if !items.is_empty() => Some(Self::Seq(items.iter())),
            _ => None,
        }
    }

    fn next_item(&mut self) -> Option<(Option<&'v str>, &'v Value<'s>)> {
        match self {
            Self::Map(entries) => entries
                .next()
                .map(|(key, value)| (Some(key.as_str()), value)),
            Self::Seq(items) => items.next().map(|value| (None, value)),
        }
    }
}

fn indent(out: &mut dyn io::Write, depth: usize) -> io::Result<()> {
    const SPACES: &[u8; 64] = &[b' '; 64];
    for _ in 0..depth / 32 {
        out.write_all(SPACES)?;
    }
    out.write_all(&SPACES[..2 * (depth % 32)])
}

fn leaf(out: &mut dyn io::Write, value: &Value<'_>) -> io::Result<()> {
    match value {
        Value::Object(_) => out.write_all(b"{}")?,
        Value::Array(_) => out.write_all(b"[]")?,
        Value::String(text) => string(out, text, is_plain(text))?,
        Value::Date(text) => string(out, text, is_plain(text))?,
        Value::Number(number) => {
            let text = number
                .yaml()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            out.write_all(text.as_bytes())?;
        }
        Value::Bool(true) => out.write_all(b"true")?,
        Value::Bool(false) => out.write_all(b"false")?,
        Value::Null => out.write_all(b"null")?,
    }
    out.write_all(b"\n")
}

fn is_plain(text: &str) -> bool {
    // Limit plain strings to simple ASCII names. This rules out numeric and
    // timestamp spellings, indicator characters, and whitespace folding.
    text.as_bytes().split_first().is_some_and(|(first, rest)| {
        (first.is_ascii_alphabetic() || *first == b'_')
            && rest
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    }) && !["null", "true", "false", "y", "n", "yes", "no", "on", "off"]
        .iter()
        .any(|keyword| text.eq_ignore_ascii_case(keyword))
}

fn simple_key(text: &str, plain: bool) -> bool {
    // The colon must fall within 1024 characters of the start of an
    // implicit key. Count the longest possible spelling in the output
    // encoding: a non-ASCII character may become a Unicode escape.
    const LIMIT: usize = 1024;
    if text.len() > LIMIT || plain {
        return text.len() <= LIMIT;
    }
    let width: usize = text
        .chars()
        .map(|ch| match ch {
            '"' | '\\' | '\t' | '\n' | '\r' => 2,
            '\0'..='\u{1f}' | '\u{7f}'..='\u{ffff}' => 6,
            '\u{10000}'.. => 10,
            _ => 1,
        })
        .sum();
    width + 2 <= LIMIT
}

fn string(out: &mut dyn io::Write, text: &str, plain: bool) -> io::Result<()> {
    if plain {
        return out.write_all(text.as_bytes());
    }
    out.write_all(b"\"")?;
    let mut start = 0;
    for (at, ch) in text.char_indices() {
        let escape: &[u8] = match ch {
            '"' => b"\\\"",
            '\\' => b"\\\\",
            '\t' => b"\\t",
            '\n' => b"\\n",
            '\r' => b"\\r",
            // Escape controls and Unicode line breaks that some YAML
            // readers would fold, and characters forbidden as raw text.
            '\0'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{feff}'
            | '\u{fffe}'
            | '\u{ffff}' => b"",
            _ => continue,
        };
        out.write_all(&text.as_bytes()[start..at])?;
        if escape.is_empty() {
            write!(out, "\\u{:04x}", ch as u32)?;
        } else {
            out.write_all(escape)?;
        }
        start = at + ch.len_utf8();
    }
    out.write_all(&text.as_bytes()[start..])?;
    out.write_all(b"\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_does_not_recurse_into_deep_values() {
        let mut value = Value::Null;
        for _ in 0..4096 {
            value = Value::Array(vec![value]);
        }
        write(&value, false, &mut io::sink()).unwrap();
        // Drain the fixture iteratively as well. The writer does not own it.
        while let Value::Array(mut values) = value {
            value = values.pop().unwrap();
        }
    }
}
