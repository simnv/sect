//! Replay YAML events one document at a time. Omitted values do not enter
//! the graph unless an anchor needs them for alias resolution.

use std::{borrow::Cow, collections::HashMap, io::BufReader, ops::Range};

use libyaml_safer::{EventData, Parser, ScalarStyle};

use super::{Fields, Keep, MAX_DEPTH, Number, Result, TOO_DEEP, Value};

/// Guard against the exponential growth of nested aliases.
const MAX_NODES: usize = 1_000_000;
const CORE: &str = "tag:yaml.org,2002:";

type Id = usize;

enum Node {
    Map(Vec<(Id, Id)>),
    Seq(Vec<Id>),
    Scalar(Scalar),
    Alias(Id),
}

struct Scalar {
    value: String,
    plain: bool,
    tag: Option<String>,
}

struct Entry {
    node: Node,
    span: Range<usize>,
    anchored: bool,
}

/// Flat ownership permits skipping and dropping deeply nested input
/// without recursing. Keys are held only while their values are read.
#[derive(Default)]
struct Arena {
    entries: Vec<Option<Entry>>,
    free: Vec<Id>,
}

impl Arena {
    fn insert(&mut self, entry: Entry) -> Id {
        if let Some(id) = self.free.pop() {
            self.entries[id] = Some(entry);
            id
        } else {
            let id = self.entries.len();
            self.entries.push(Some(entry));
            id
        }
    }

    fn get(&self, id: Id) -> &Entry {
        self.entries[id].as_ref().expect("retained YAML node")
    }

    fn remove_key(&mut self, id: Id) {
        if self.get(id).anchored {
            return;
        }
        let entry = self.entries[id].take().expect("retained YAML key");
        self.free.push(id);
        // Complex keys cannot be emitted, but their anchors are still
        // available to aliases. Release everything else in their subtree.
        let mut pending = Vec::new();
        children(entry.node, &mut pending);
        while let Some(id) = pending.pop() {
            if !self.get(id).anchored {
                let entry = self.entries[id].take().expect("retained YAML child");
                self.free.push(id);
                children(entry.node, &mut pending);
            }
        }
    }
}

fn children(node: Node, out: &mut Vec<Id>) {
    match node {
        Node::Map(entries) => out.extend(entries.into_iter().flat_map(|(k, v)| [k, v])),
        Node::Seq(items) => out.extend(items),
        Node::Scalar(_) | Node::Alias(_) => {}
    }
}

struct Doc {
    root: Option<Id>,
    arena: Arena,
}

pub(super) struct Stream<'a, 's> {
    replay: Replay<'a, 's>,
    pub(super) multiple: bool,
}

impl<'a> Iterator for Stream<'a, '_> {
    type Item = Result<Value<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let doc = match self.replay.next_doc() {
                Ok(Some(doc)) => doc,
                Ok(None) => return None,
                Err(error) => return Some(Err(error)),
            };
            let mut converter = Converter {
                arena: &doc.arena,
                keep: self.replay.keep,
                budget: MAX_NODES,
            };
            match converter.root(doc.root) {
                Ok(Some(value)) => return Some(Ok(value)),
                Ok(None) => {}
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

pub(super) fn prune<'a, 's>(doc: &'a [u8], keep: Keep<'s>, error: bool) -> Stream<'a, 's> {
    let input = doc.strip_prefix(b"\xef\xbb\xbf").unwrap_or(doc);
    let offset = doc.len() - input.len();
    Stream {
        multiple: has_multiple(input),
        replay: Replay {
            events: Events::new(input),
            keep,
            offset,
            end: doc.len(),
            error,
            done: false,
        },
    }
}

// A second YAML document needs an explicit start or a preceding explicit
// end. Check the event count only if the byte scan finds a possible marker.
// This also handles
// markers that appear inside scalars or comments without treating them
// as document boundaries.
fn has_multiple(input: &[u8]) -> bool {
    if memchr::memmem::find(input, b"---").is_none()
        && memchr::memmem::find(input, b"...").is_none()
    {
        return false;
    }
    let mut events = Events::new(input);
    let mut seen = false;
    while let Ok((event, _)) = events.read() {
        match event.data {
            EventData::DocumentStart { .. } if seen => return true,
            EventData::DocumentStart { .. } => seen = true,
            EventData::StreamEnd => break,
            _ => {}
        }
    }
    false
}

struct Events<'a> {
    input: &'a [u8],
    base: usize,
    parser: Parser<BufReader<&'a [u8]>>,
}

impl<'a> Events<'a> {
    fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            base: 0,
            parser: Self::parser(input),
        }
    }

    fn parser(input: &'a [u8]) -> Parser<BufReader<&'a [u8]>> {
        let mut parser = Parser::new();
        // The scanner decodes the entire slice returned by fill_buf into
        // chars. A bare &[u8] would make that a second copy of the input.
        parser.set_input(BufReader::new(input));
        parser
    }

    fn read(&mut self) -> libyaml_safer::Result<(libyaml_safer::Event, usize)> {
        let event = self.parser.parse()?;
        let base = self.base;
        if matches!(event.data, EventData::DocumentEnd { implicit: false }) {
            // The input engine permits an implicit next document after
            // an explicit end. Start a fresh event parser at that boundary.
            self.base += event.end_mark.index as usize;
            self.parser = Self::parser(&self.input[self.base..]);
        }
        Ok((event, base))
    }
}

struct Replay<'a, 's> {
    events: Events<'a>,
    keep: Keep<'s>,
    offset: usize,
    end: usize,
    error: bool,
    done: bool,
}

enum Collection {
    Map {
        entries: Vec<(Id, Id)>,
        key: Option<Id>,
    },
    Seq(Vec<Id>),
}

struct Open {
    collection: Collection,
    start: usize,
    reserved: Option<Id>,
    full: bool,
    retained: bool,
}

impl Open {
    fn finish(self) -> Option<Node> {
        let nonempty = match &self.collection {
            Collection::Map { entries, .. } => !entries.is_empty(),
            Collection::Seq(items) => !items.is_empty(),
        };
        (self.retained || self.full || nonempty).then_some(match self.collection {
            Collection::Map { entries, .. } => Node::Map(entries),
            Collection::Seq(items) => Node::Seq(items),
        })
    }
}

impl Replay<'_, '_> {
    fn next_doc(&mut self) -> Result<Option<Doc>> {
        if self.done {
            return Ok(None);
        }
        let mut arena = Arena::default();
        let mut open: Vec<Open> = Vec::new();
        let mut names = HashMap::new();
        let mut root = None;

        loop {
            let (event, base) = match self.events.read() {
                Ok(event) => event,
                Err(err) => {
                    self.done = true;
                    if self.error {
                        return Ok(None);
                    }
                    return Err(format!("cannot convert YAML input: {err}"));
                }
            };
            let pos = self.offset + base + event.start_mark.index as usize;
            let end = self.offset + base + event.end_mark.index as usize;
            let sequence = matches!(event.data, EventData::SequenceStart { .. });
            let full = open.last().is_some_and(|frame| frame.full);
            let retained = match open.last().map(|frame| &frame.collection) {
                Some(Collection::Map { key: None, .. }) => true,
                Some(Collection::Map { key: Some(key), .. }) => {
                    keep_entry(self.keep, arena.get(*key))
                }
                _ => self.keep.at(pos),
            };
            let child = match event.data {
                EventData::StreamStart { .. } | EventData::DocumentStart { .. } => continue,
                EventData::StreamEnd => {
                    self.done = true;
                    return Ok(None);
                }
                EventData::DocumentEnd { implicit } => {
                    // EOF on a truncated prefix may synthesize an implicit
                    // document end. It cannot certify the malformed document.
                    if self.error && implicit && pos >= self.end {
                        self.done = true;
                        return Ok(None);
                    }
                    return Ok(Some(Doc { root, arena }));
                }
                EventData::Alias { anchor } => {
                    let Some(&target) = names.get(&anchor) else {
                        self.done = true;
                        return Err(format!(
                            "cannot convert YAML input: unknown alias *{anchor}"
                        ));
                    };
                    (full || retained).then(|| {
                        arena.insert(Entry {
                            node: Node::Alias(target),
                            span: pos..end,
                            anchored: false,
                        })
                    })
                }
                EventData::Scalar {
                    anchor,
                    tag,
                    value,
                    style,
                    ..
                } => {
                    if full || retained || anchor.is_some() {
                        let node = Node::Scalar(Scalar {
                            value,
                            plain: style == ScalarStyle::Plain,
                            tag,
                        });
                        Some(store(&mut arena, &mut names, node, pos..end, anchor))
                    } else {
                        None
                    }
                }
                EventData::SequenceStart { anchor, .. }
                | EventData::MappingStart { anchor, .. } => {
                    let collection = if sequence {
                        Collection::Seq(Vec::new())
                    } else {
                        Collection::Map {
                            entries: Vec::new(),
                            key: None,
                        }
                    };
                    // Bind the name before reading the collection. A
                    // nested anchor may shadow it and must stay the latest
                    // binding after this collection closes.
                    let reserved = anchor.map(|anchor| {
                        store(
                            &mut arena,
                            &mut names,
                            Node::Seq(Vec::new()),
                            pos..end,
                            Some(anchor),
                        )
                    });
                    open.push(Open {
                        collection,
                        start: pos,
                        full: full || reserved.is_some(),
                        reserved,
                        retained: if open.is_empty() {
                            self.keep.invert
                        } else {
                            retained
                        },
                    });
                    continue;
                }
                EventData::SequenceEnd | EventData::MappingEnd => {
                    let frame = open.pop().expect("balanced events");
                    let reserved = frame.reserved;
                    let span = frame.start..end;
                    frame.finish().map(|node| {
                        let entry = Entry {
                            node,
                            span,
                            anchored: reserved.is_some(),
                        };
                        if let Some(id) = reserved {
                            arena.entries[id] = Some(entry);
                            id
                        } else {
                            arena.insert(entry)
                        }
                    })
                }
            };

            match open.last_mut().map(|frame| &mut frame.collection) {
                Some(Collection::Map { entries, key }) => {
                    if let Some(key) = key.take() {
                        if let Some(value) = child {
                            entries.push((key, value));
                        } else {
                            arena.remove_key(key);
                        }
                    } else {
                        *key =
                            Some(child.expect("mapping keys are available until their value ends"));
                    }
                }
                Some(Collection::Seq(items)) => items.extend(child),
                None => root = child,
            }
        }
    }
}

/// Find the next independent document after a parser error. The markers
/// must start a source line and end before anything but YAML separation.
pub(super) fn restart(input: &[u8], error: usize) -> Option<usize> {
    let mut at = memchr::memrchr2(b'\r', b'\n', &input[..error]).map_or(0, |i| i + 1);
    let mut directives = None;
    while at < input.len() {
        let end = memchr::memchr2(b'\r', b'\n', &input[at..]).map_or(input.len(), |i| at + i);
        let next = if input.get(end..end + 2) == Some(b"\r\n") {
            end + 2
        } else {
            (end + 1).min(input.len())
        };
        if at >= error && at != 0 {
            let line = input[at..end]
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(&input[at..end]);
            if let Some(after) = line.strip_prefix(b"---")
                && after.first().is_none_or(|b| matches!(b, b' ' | b'\t'))
            {
                return Some(directives.unwrap_or(at));
            }
            if let Some(after) = line.strip_prefix(b"...") {
                let rest = after.trim_ascii_start();
                if rest.is_empty() || (rest.starts_with(b"#") && rest.len() != after.len()) {
                    return (next < input.len()).then_some(next);
                }
            }
            if line.starts_with(b"%YAML ") || line.starts_with(b"%TAG ") {
                directives.get_or_insert(at);
            } else if !line.trim_ascii_start().is_empty()
                && !line.trim_ascii_start().starts_with(b"#")
            {
                directives = None;
            }
        }
        at = next;
    }
    None
}

fn store(
    arena: &mut Arena,
    names: &mut HashMap<String, Id>,
    node: Node,
    span: Range<usize>,
    anchor: Option<String>,
) -> Id {
    let id = arena.insert(Entry {
        node,
        span,
        anchored: anchor.is_some(),
    });
    if let Some(anchor) = anchor {
        names.insert(anchor, id);
    }
    id
}

fn keep_entry(keep: Keep<'_>, key: &Entry) -> bool {
    keep.at(key.span.start)
        || (!keep.invert
            && matches!(key.node, Node::Map(_) | Node::Seq(_))
            && keep
                .next(key.span.start)
                .is_some_and(|span| span.start < key.span.end))
}

struct Converter<'d, 's> {
    arena: &'d Arena,
    keep: Keep<'s>,
    budget: usize,
}

impl Converter<'_, '_> {
    fn target(&self, id: Id) -> &Node {
        match self.arena.get(id).node {
            Node::Alias(target) => &self.arena.get(target).node,
            ref node => node,
        }
    }

    fn root<'a>(&mut self, root: Option<Id>) -> Result<Option<Value<'a>>> {
        let Some(root) = root else { return Ok(None) };
        let keep = match self.target(root) {
            Node::Scalar(s) if s.plain && s.tag.is_none() && s.value.is_empty() => return Ok(None),
            Node::Map(_) | Node::Seq(_) => self.keep.invert,
            _ => self.keep.at(self.arena.get(root).span.start),
        };
        self.node(root, keep, 0)
    }

    fn node<'a>(&mut self, id: Id, keep: bool, depth: usize) -> Result<Option<Value<'a>>> {
        let entry = self.arena.get(id);
        if !keep
            && (self.keep.invert
                || self
                    .keep
                    .next(entry.span.start)
                    .is_none_or(|next| next.start >= entry.span.end))
        {
            return Ok(None);
        }
        if depth > MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }

        match &entry.node {
            Node::Alias(target) => {
                if keep {
                    self.whole(*target, depth).map(Some)
                } else {
                    Ok(None)
                }
            }
            Node::Map(entries) => {
                let mut fields: Fields<'a> = Vec::new();
                for &(key, value) in entries {
                    let keep_entry = keep_entry(self.keep, self.arena.get(key));
                    if let Some(value) = self.node(value, keep_entry, depth + 1)? {
                        fields.push((self.key(key)?, value));
                    }
                }
                Ok((!fields.is_empty() || keep).then_some(Value::Object(fields)))
            }
            Node::Seq(items) => {
                let mut values = Vec::new();
                for &item in items {
                    if let Some(value) = self.node(
                        item,
                        self.keep.at(self.arena.get(item).span.start),
                        depth + 1,
                    )? {
                        values.push(value);
                    }
                }
                Ok((!values.is_empty() || keep).then_some(Value::Array(values)))
            }
            Node::Scalar(s) => Ok(keep.then(|| scalar(s))),
        }
    }

    fn whole<'a>(&mut self, id: Id, depth: usize) -> Result<Value<'a>> {
        if depth > MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }
        if self.budget == 0 {
            return Err(
                "cannot convert YAML input: the aliases make a document that is too large".into(),
            );
        }
        self.budget -= 1;
        // Hold the arena separately so recursion can update only the budget.
        let arena = self.arena;
        let node = match arena.get(id).node {
            Node::Alias(target) => &arena.get(target).node,
            ref node => node,
        };
        Ok(match node {
            Node::Map(entries) => {
                let mut fields = Vec::with_capacity(entries.len());
                for &(key, value) in entries {
                    fields.push((self.key(key)?, self.whole(value, depth + 1)?));
                }
                Value::Object(fields)
            }
            Node::Seq(items) => {
                let mut values = Vec::with_capacity(items.len());
                for &item in items {
                    values.push(self.whole(item, depth + 1)?);
                }
                Value::Array(values)
            }
            Node::Scalar(s) => scalar(s),
            Node::Alias(_) => unreachable!("an anchor identifies a value, not an alias"),
        })
    }

    fn key(&self, id: Id) -> Result<String> {
        match self.target(id) {
            Node::Scalar(s) => Ok(s.value.clone()),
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
