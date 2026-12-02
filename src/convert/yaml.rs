//! YAML input for conversion: the events of `libyaml-safer` over the prefix
//! that the YAML engine validated, a tree of each document, then a pruned
//! copy of it. Aliases are resolved (the anchored node is copied whole);
//! merge keys (`<<`) are not expanded. Scalars get the types of the YAML
//! 1.2 core schema.

use std::borrow::Cow;
use std::collections::HashMap;

use libyaml_safer::{EventData, Parser, ScalarStyle};

use super::{Fields, Keep, MAX_DEPTH, Number, Result, TOO_DEEP, Value};

/// The largest number of nodes that the aliases of one document copy: a
/// guard against the exponential growth of nested aliases.
const MAX_NODES: usize = 1_000_000;

/// The tag prefix of the YAML core schema (`!!`).
const CORE: &str = "tag:yaml.org,2002:";

enum Node {
    Map(Vec<(Node, Node)>, usize),
    Seq(Vec<Node>, usize),
    Scalar(Scalar, usize),
    /// The place of an anchored node: its index in `Doc::anchored`.
    Anchored(usize, usize),
    /// An alias: the index of its anchored node.
    Alias(usize, usize),
}

struct Scalar {
    value: String,
    plain: bool,
    tag: Option<String>,
}

impl Node {
    fn pos(&self) -> usize {
        match *self {
            Node::Map(_, pos)
            | Node::Seq(_, pos)
            | Node::Scalar(_, pos)
            | Node::Anchored(_, pos)
            | Node::Alias(_, pos) => pos,
        }
    }
}

/// One document: its root and its anchored nodes, in the order of their
/// anchors (an alias names the last anchor of its name before it).
struct Doc {
    root: Node,
    anchored: Vec<Node>,
}

/// The pruned documents of the stream, in input order (documents without
/// output are left out). `error`: the input ends at a syntax error that the
/// engine found, so the last document can end inside a node.
pub(super) fn prune<'a>(doc: &'a [u8], keep: Keep<'_>, error: bool) -> Result<Vec<Value<'a>>> {
    let bom = if doc.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let docs = parse(&doc[bom..], bom, error)?;
    let mut out = Vec::new();
    for d in &docs {
        let mut budget = MAX_NODES;
        let mut conv = Converter {
            doc: d,
            keep,
            budget: &mut budget,
        };
        if let Some(value) = conv.root()? {
            out.push(value);
        }
    }
    Ok(out)
}

/// An open collection while the events are read.
enum Open {
    Map {
        entries: Vec<(Node, Node)>,
        key: Option<Node>,
        pos: usize,
        anchor: Option<String>,
    },
    Seq {
        items: Vec<Node>,
        pos: usize,
        anchor: Option<String>,
    },
}

fn parse(input: &[u8], offset: usize, error: bool) -> Result<Vec<Doc>> {
    let mut parser = Parser::new();
    parser.set_input(input);
    let mut docs = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut anchored: Vec<Node> = Vec::new();
    // The anchors of this document: name to the index in `anchored`.
    let mut names: HashMap<String, usize> = HashMap::new();
    loop {
        let event = match parser.parse() {
            Ok(event) => event,
            // The engine reported this error: keep what is complete.
            Err(_) if error => break,
            Err(e) => return Err(format!("cannot convert YAML input: {e}")),
        };
        let pos = offset + usize::try_from(event.start_mark.index).unwrap_or(usize::MAX);
        let node = match event.data {
            EventData::StreamStart { .. } => continue,
            EventData::StreamEnd => break,
            EventData::DocumentStart { .. } | EventData::DocumentEnd { .. } => continue,
            EventData::Alias { anchor } => {
                let Some(&index) = names.get(&anchor) else {
                    return Err(format!(
                        "cannot convert YAML input: unknown alias *{anchor}"
                    ));
                };
                Node::Alias(index, pos)
            }
            EventData::Scalar {
                anchor,
                tag,
                value,
                style,
                ..
            } => {
                let node = Node::Scalar(
                    Scalar {
                        value,
                        plain: style == ScalarStyle::Plain,
                        tag,
                    },
                    pos,
                );
                match anchor {
                    Some(name) => anchor_node(&mut anchored, &mut names, name, node, pos),
                    None => node,
                }
            }
            EventData::SequenceStart { anchor, .. } => {
                if open.len() > MAX_DEPTH {
                    return Err(TOO_DEEP.into());
                }
                open.push(Open::Seq {
                    items: Vec::new(),
                    pos,
                    anchor,
                });
                continue;
            }
            EventData::MappingStart { anchor, .. } => {
                if open.len() > MAX_DEPTH {
                    return Err(TOO_DEEP.into());
                }
                open.push(Open::Map {
                    entries: Vec::new(),
                    key: None,
                    pos,
                    anchor,
                });
                continue;
            }
            EventData::SequenceEnd | EventData::MappingEnd => {
                let closed = open.pop().expect("balanced events");
                let (node, anchor, pos) = close(closed);
                match anchor {
                    Some(name) => anchor_node(&mut anchored, &mut names, name, node, pos),
                    None => node,
                }
            }
        };
        match open.last_mut() {
            Some(Open::Seq { items, .. }) => items.push(node),
            Some(Open::Map { entries, key, .. }) => match key.take() {
                None => *key = Some(node),
                Some(k) => entries.push((k, node)),
            },
            None => {
                docs.push(Doc {
                    root: node,
                    anchored: std::mem::take(&mut anchored),
                });
                names.clear();
            }
        }
    }
    // After an error: close the open collections of the last document.
    let mut done: Option<Node> = None;
    while let Some(mut collection) = open.pop() {
        if let Some(node) = done.take() {
            match &mut collection {
                Open::Seq { items, .. } => items.push(node),
                Open::Map { entries, key, .. } => {
                    if let Some(k) = key.take() {
                        entries.push((k, node));
                    }
                }
            }
        }
        done = Some(close(collection).0);
    }
    if let Some(root) = done {
        docs.push(Doc { root, anchored });
    }
    Ok(docs)
}

fn close(collection: Open) -> (Node, Option<String>, usize) {
    match collection {
        Open::Seq { items, pos, anchor } => (Node::Seq(items, pos), anchor, pos),
        // A key with no value (cut by an error) is left out.
        Open::Map {
            entries,
            pos,
            anchor,
            ..
        } => (Node::Map(entries, pos), anchor, pos),
    }
}

/// Stores an anchored node; its place in the tree refers to it.
fn anchor_node(
    anchored: &mut Vec<Node>,
    names: &mut HashMap<String, usize>,
    name: String,
    node: Node,
    pos: usize,
) -> Node {
    let index = anchored.len();
    anchored.push(node);
    names.insert(name, index);
    Node::Anchored(index, pos)
}

struct Converter<'d, 'k, 'b> {
    doc: &'d Doc,
    keep: Keep<'k>,
    budget: &'b mut usize,
}

impl<'d> Converter<'d, '_, '_> {
    /// The node that an anchored place or an alias stands for.
    fn target(&self, node: &'d Node) -> &'d Node {
        match node {
            Node::Anchored(index, _) | Node::Alias(index, _) => &self.doc.anchored[*index],
            n => n,
        }
    }

    fn root<'a>(&mut self) -> Result<Option<Value<'a>>> {
        let root = &self.doc.root;
        match self.target(root) {
            // An empty document has no value.
            Node::Scalar(s, _) if s.plain && s.tag.is_none() && s.value.is_empty() => Ok(None),
            // The root container is not a member: only a selection inside
            // it (or -v) gives output.
            Node::Map(..) | Node::Seq(..) => {
                let keep = self.keep.invert;
                self.node(root, keep, 0)
            }
            _ => {
                let keep = self.keep.at(root.pos());
                self.node(root, keep, 0)
            }
        }
    }

    fn spend(&mut self, depth: usize, copy: bool) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }
        if !copy {
            return Ok(());
        }
        if *self.budget == 0 {
            return Err(
                "cannot convert YAML input: the aliases make a document that is too large".into(),
            );
        }
        *self.budget -= 1;
        Ok(())
    }

    /// The pruned value of a node at its place: `keep` if the place is
    /// selected (or, with -v, not removed).
    fn node<'a>(&mut self, node: &'d Node, keep: bool, depth: usize) -> Result<Option<Value<'a>>> {
        self.spend(depth, false)?;
        match node {
            Node::Anchored(..) => self.node(self.target(node), keep, depth + 1),
            // An alias is one token: no selection is inside it.
            Node::Alias(..) => {
                if keep {
                    self.whole(node, depth).map(Some)
                } else {
                    Ok(None)
                }
            }
            Node::Map(entries, _) => {
                let mut fields: Fields<'a> = Vec::new();
                for (k, v) in entries {
                    let keep_entry = self.keep.at(k.pos());
                    if let Some(value) = self.node(v, keep_entry, depth + 1)? {
                        fields.push((self.key(k)?, value));
                    }
                }
                Ok((!fields.is_empty() || keep).then_some(Value::Object(fields)))
            }
            Node::Seq(items, _) => {
                let mut values = Vec::new();
                for item in items {
                    let keep_item = self.keep.at(item.pos());
                    if let Some(value) = self.node(item, keep_item, depth + 1)? {
                        values.push(value);
                    }
                }
                Ok((!values.is_empty() || keep).then_some(Value::Array(values)))
            }
            Node::Scalar(s, _) => Ok(keep.then(|| scalar(s))),
        }
    }

    /// The whole value of a node, aliases resolved.
    fn whole<'a>(&mut self, node: &'d Node, depth: usize) -> Result<Value<'a>> {
        self.spend(depth, true)?;
        Ok(match node {
            Node::Anchored(..) | Node::Alias(..) => {
                return self.whole(self.target(node), depth + 1);
            }
            Node::Map(entries, _) => {
                let mut fields = Vec::with_capacity(entries.len());
                for (k, v) in entries {
                    fields.push((self.key(k)?, self.whole(v, depth + 1)?));
                }
                Value::Object(fields)
            }
            Node::Seq(items, _) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.whole(item, depth + 1)?);
                }
                Value::Array(values)
            }
            Node::Scalar(s, _) => scalar(s),
        })
    }

    /// The text of a key: a scalar (also through an anchor or alias).
    fn key(&self, node: &'d Node) -> Result<String> {
        match self.target(node) {
            Node::Scalar(s, _) => Ok(s.value.clone()),
            _ => Err("cannot convert YAML input: a key that is a collection".into()),
        }
    }
}

/// The typed value of a scalar (YAML 1.2 core schema).
fn scalar<'a>(s: &Scalar) -> Value<'a> {
    let tag = s.tag.as_deref().and_then(|t| t.strip_prefix(CORE));
    let text = s.value.as_str();
    let resolved = match tag {
        Some("str") => None,
        Some("null") => Some(Value::Null),
        Some("bool") => core_bool(text),
        Some("int") => core_int(text),
        Some("float") => core_float(text).or_else(|| core_int(text)),
        _ if s.plain && s.tag.is_none() => core_null(text)
            .or_else(|| core_bool(text))
            .or_else(|| core_int(text))
            .or_else(|| core_float(text)),
        _ => None,
    };
    resolved.unwrap_or_else(|| Value::String(Cow::Owned(s.value.clone())))
}

fn core_null<'a>(text: &str) -> Option<Value<'a>> {
    matches!(text, "" | "~" | "null" | "Null" | "NULL").then_some(Value::Null)
}

fn core_bool<'a>(text: &str) -> Option<Value<'a>> {
    match text {
        "true" | "True" | "TRUE" => Some(Value::Bool(true)),
        "false" | "False" | "FALSE" => Some(Value::Bool(false)),
        _ => None,
    }
}

fn core_int<'a>(text: &str) -> Option<Value<'a>> {
    let digits = |s: &str, f: fn(u8) -> bool| !s.is_empty() && s.bytes().all(f);
    if let Some(hex) = text.strip_prefix("0x") {
        return digits(hex, |b| b.is_ascii_hexdigit())
            .then(|| radix(hex, 16))
            .flatten()
            .map(|t| Value::Number(Number::Yaml(Cow::Owned(t))));
    }
    if let Some(oct) = text.strip_prefix("0o") {
        return digits(oct, |b| (b'0'..=b'7').contains(&b))
            .then(|| radix(oct, 8))
            .flatten()
            .map(|t| Value::Number(Number::Yaml(Cow::Owned(t))));
    }
    let (sign, body) = match text.as_bytes().first() {
        Some(b'-') => ("-", &text[1..]),
        Some(b'+') => ("", &text[1..]),
        _ => ("", text),
    };
    if !digits(body, |b| b.is_ascii_digit()) {
        return None;
    }
    let body = body.trim_start_matches('0');
    let body = if body.is_empty() { "0" } else { body };
    let sign = if body == "0" { "" } else { sign };
    Some(Value::Number(Number::Yaml(Cow::Owned(format!(
        "{sign}{body}"
    )))))
}

/// A hexadecimal or octal integer as decimal text (any size).
fn radix(digits: &str, base: u32) -> Option<String> {
    // Decimal digits, least significant first.
    let mut out: Vec<u8> = vec![0];
    for c in digits.chars() {
        let mut carry = c.to_digit(base)?;
        for d in out.iter_mut() {
            let v = u32::from(*d) * base + carry;
            *d = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            out.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    while out.len() > 1 && out.last() == Some(&0) {
        out.pop();
    }
    Some(out.iter().rev().map(|d| char::from(b'0' + d)).collect())
}

fn core_float<'a>(text: &str) -> Option<Value<'a>> {
    let special = match text {
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => Some("inf"),
        "-.inf" | "-.Inf" | "-.INF" => Some("-inf"),
        ".nan" | ".NaN" | ".NAN" => Some("nan"),
        _ => None,
    };
    if let Some(s) = special {
        return Some(Value::Number(Number::TomlFloat(s)));
    }
    // [-+]? ( \. [0-9]+ | [0-9]+ ( \. [0-9]* )? ) ( [eE] [-+]? [0-9]+ )?
    let b = text.as_bytes();
    let mut i = 0;
    let negative = b.first() == Some(&b'-');
    if matches!(b.first(), Some(b'-' | b'+')) {
        i += 1;
    }
    let int_start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let int = &text[int_start..i];
    let mut frac = "";
    let mut dot = false;
    if b.get(i) == Some(&b'.') {
        dot = true;
        i += 1;
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        frac = &text[start..i];
    }
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut exp = "";
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let start = i + 1;
        let mut j = start;
        if matches!(b.get(j), Some(b'-' | b'+')) {
            j += 1;
        }
        let digits = j;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j == digits {
            return None;
        }
        exp = &text[start..j];
        i = j;
    }
    if i != b.len() || (!dot && exp.is_empty()) {
        return None;
    }
    // As JSON: no leading zeros, digits on both sides of the point.
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(int);
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    } else if exp.is_empty() {
        out.push_str(".0");
    }
    if !exp.is_empty() {
        out.push('e');
        out.push_str(exp);
    }
    Some(Value::Number(Number::Yaml(Cow::Owned(out))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_schema() {
        let text = |v: Value<'_>| match v {
            Value::Number(Number::Yaml(t)) => t.into_owned(),
            Value::Number(Number::TomlFloat(t)) => t.to_owned(),
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::String(s) => format!("{s:?}"),
            _ => "?".into(),
        };
        let plain = |t: &str| {
            text(scalar(&Scalar {
                value: t.into(),
                plain: true,
                tag: None,
            }))
        };
        assert_eq!(plain("012"), "12");
        assert_eq!(plain("-0"), "0");
        assert_eq!(plain("+5"), "5");
        assert_eq!(plain("0x1F"), "31");
        assert_eq!(plain("0o17"), "15");
        assert_eq!(plain("0xffffffffffffffffff"), "4722366482869645213695");
        assert_eq!(plain(".5"), "0.5");
        assert_eq!(plain("1."), "1.0");
        assert_eq!(plain("-1.5e3"), "-1.5e3");
        assert_eq!(plain("1e3"), "1e3");
        assert_eq!(plain("-.inf"), "-inf");
        assert_eq!(plain(".NaN"), "nan");
        assert_eq!(plain("~"), "null");
        assert_eq!(plain(""), "null");
        assert_eq!(plain("True"), "true");
        assert_eq!(plain("yes"), "\"yes\"");
        assert_eq!(plain("1_000"), "\"1_000\"");
        assert_eq!(plain("0x"), "\"0x\"");
        assert_eq!(plain("."), "\".\"");
        assert_eq!(plain("1e"), "\"1e\"");
        let tagged = |t: &str, tag: &str| {
            text(scalar(&Scalar {
                value: t.into(),
                plain: false,
                tag: Some(format!("{CORE}{tag}")),
            }))
        };
        assert_eq!(tagged("12", "int"), "12");
        assert_eq!(tagged("12", "str"), "\"12\"");
        assert_eq!(tagged("x", "int"), "\"x\"");
        let quoted = scalar(&Scalar {
            value: "12".into(),
            plain: false,
            tag: None,
        });
        assert_eq!(text(quoted), "\"12\"");
    }
}
