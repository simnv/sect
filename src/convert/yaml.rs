//! YAML input for conversion, on the events of the YAML engine: the same
//! scanner, parser and decoded text as selection, so each input that the
//! engine accepts converts, and a converted string is the text that the
//! pattern sees.
//!
//! Only the output is built: the nodes of the selected members (or, with
//! `-v`, of the members that are not removed), the containers on the path to
//! them, and the anchored nodes that an alias in the output needs. Omitted
//! nodes are not built and their text is not decoded. A document is given
//! only at its end, so a document with a syntax error gives no output.
//!
//! Anchors are bound at the event of their node; an alias copies the whole
//! anchored node, within a limit (a guard against the exponential growth of
//! nested aliases). Merge keys (`<<`) are kept as written. Scalars get the
//! types of the YAML 1.2 core schema. A key must be a scalar when the entry
//! is in the output.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};

use crate::yaml::{self, EventParser, Events, Props, Role, ScalarRef, Text};

use super::{Fields, Keep, MAX_DEPTH, Number, TOO_DEEP, Value};

/// The largest number of nodes that the aliases of one document copy.
const MAX_COPIED_NODES: usize = 1_000_000;
/// The largest number of bytes of text that the aliases of one document copy.
const MAX_COPIED_BYTES: usize = 64 << 20;

const TOO_LARGE: &str = "cannot convert YAML input: the aliases make a document that is too large";
/// The most digits of a `0x` or `0o` integer (the conversion to decimal
/// is quadratic in the digits).
const MAX_RADIX_DIGITS: usize = 1024;
const TOO_MANY_DIGITS: &str = "cannot convert YAML input: an integer with more than 1024 digits";
const OWN_NODE: &str = "cannot convert YAML input: an alias inside its own anchored node";
const COLLECTION_KEY: &str =
    "cannot convert YAML input: a selected node needs a key that is a collection";

/// The tag prefix of the YAML core schema (`!!`).
const CORE: &str = "tag:yaml.org,2002:";
/// The tags of the core schema (after the prefix).
const CORE_NAMES: [&str; 7] = ["str", "null", "bool", "int", "float", "map", "seq"];

/// The resolved tag of a node.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolved {
    Untagged,
    /// A tag of the core schema: its name after the prefix.
    Core(&'static str),
    /// Another tag, or the non-specific tag `!`.
    Other,
}

/// The converted documents of a stream, in input order (documents without
/// output are left out), each one or its conversion error. The parse runs
/// one document at a time: a document is converted when the caller asks
/// for it, and released when the caller drops it.
pub(super) struct Stream<'a, 's> {
    parser: EventParser<'a, Converter<'a, 's>>,
    /// The input has more than one document.
    pub(super) multiple: bool,
}

impl<'a> Iterator for Stream<'a, '_> {
    type Item = std::result::Result<Value<'a>, Failure>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(doc) = self.parser.events().ready.pop_front() {
                return Some(doc);
            }
            if !self.parser.resume() {
                // A conversion error in a document that a syntax error ends.
                return self.parser.events().failed.take().map(Err);
            }
        }
    }
}

/// A conversion error, at a source offset if it has one.
pub(super) struct Failure {
    offset: Option<usize>,
    message: String,
}

impl From<Failure> for super::Error {
    fn from(f: Failure) -> Self {
        match f.offset {
            Some(offset) => super::Error::Located {
                offset,
                message: f.message,
            },
            None => super::Error::Message(f.message),
        }
    }
}

/// Converts the documents of a stream. `error`: the input ends at a syntax
/// error that the engine found; the document that it ends gives no output.
pub(super) fn prune<'a, 's>(doc: &'a [u8], keep: Keep<'s>, error: bool) -> Stream<'a, 's> {
    // Only an alias in the output needs an anchored node that is not in the
    // output: find them first, if there is an alias at all. The same pass
    // counts the documents, if there can be more than one.
    let scan = memchr::memchr(b'*', doc).is_some()
        || memchr::memmem::find(doc, b"---").is_some()
        || memchr::memmem::find(doc, b"...").is_some();
    let (needed, documents) = if scan {
        needed_anchors(doc, keep)
    } else {
        (Vec::new(), 1)
    };
    let converter = Converter {
        input: doc,
        keep,
        needed,
        error,
        members: Vec::new(),
        frames: Vec::new(),
        names: HashMap::new(),
        next_anchor: 0,
        store: HashMap::new(),
        prefixes: HashMap::new(),
        root: None,
        ready: VecDeque::new(),
        copied: (0, 0),
        budget: (MAX_COPIED_NODES, MAX_COPIED_BYTES),
        at: 0,
        buf: Vec::new(),
        failed: None,
    };
    Stream {
        parser: EventParser::new(doc, converter),
        multiple: documents > 1,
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

/// Is the innermost open member kept? The first member of a document is its
/// root node: a root collection is kept only with `-v`; a root scalar is
/// tested at its own position.
fn kept(keep: Keep<'_>, members: &[bool], role: Role, start: usize, collection: bool) -> bool {
    match role {
        Role::Root if collection => keep.invert,
        Role::Root => keep.at(start),
        _ => members.last().copied().unwrap_or(false),
    }
}

// ---------------------------------------------------------------------------
// Pass 1: the anchored nodes that the output needs.

struct Scan<'a, 'k> {
    keep: Keep<'k>,
    /// For each open member: is it kept, and the anchored node of its key
    /// alias while it is not known to be needed.
    members: Vec<(bool, Option<usize>)>,
    /// The open members with a key alias that is not yet needed.
    pending: usize,
    documents: usize,
    names: HashMap<&'a [u8], usize>,
    /// For each anchored node (by its number in the stream): its source
    /// range (the end is `usize::MAX` while it is open).
    spans: Vec<(usize, usize)>,
    /// For each open collection: the number of its anchor.
    open: Vec<Option<usize>>,
    /// Each alias: its position and the number of its anchored node.
    aliases: Vec<(usize, Option<usize>)>,
    needed: Vec<bool>,
}

impl<'a> Scan<'a, '_> {
    fn bind(&mut self, props: Props<'a>, start: usize, end: usize) -> Option<usize> {
        let name = props.anchor?;
        let id = self.spans.len();
        self.spans.push((start, end));
        self.needed.push(false);
        self.names.insert(name, id);
        Some(id)
    }
}

impl<'a> Events<'a> for Scan<'a, '_> {
    fn document_start(&mut self) {
        self.documents += 1;
        self.names.clear();
        self.members.clear();
        self.pending = 0;
        self.open.clear();
    }
    fn member_open(&mut self, start: usize) {
        let kept = !self.members.is_empty() && self.keep.at(start);
        // A kept member puts the pairs around it in the output: their key
        // aliases are needed.
        if kept && self.pending > 0 {
            for (_, key) in &mut self.members {
                if let Some(id) = key.take() {
                    self.needed[id] = true;
                }
            }
            self.pending = 0;
        }
        self.members.push((kept, None));
    }
    fn member_close(&mut self) {
        if let Some((_, Some(_))) = self.members.pop() {
            self.pending -= 1;
        }
    }
    fn collection_start(&mut self, _: Role, _: bool, props: Props<'a>, start: usize) {
        let id = self.bind(props, start, usize::MAX);
        self.open.push(id);
    }
    fn collection_end(&mut self, end: usize) {
        if let Some(Some(id)) = self.open.pop() {
            self.spans[id].1 = end;
        }
    }
    fn scalar(&mut self, _: Role, props: Props<'a>, scalar: ScalarRef<'a>) {
        let span = scalar.span();
        self.bind(props, span.start, span.end);
    }
    fn empty(&mut self, _: Role, props: Props<'a>, at: usize) {
        self.bind(props, at, at);
    }
    fn alias(&mut self, role: Role, name: &'a [u8], span: std::ops::Range<usize>) {
        let id = self.names.get(name).copied();
        let kept = self.members.last().is_some_and(|m| m.0);
        if let Some(id) = id {
            if kept {
                self.needed[id] = true;
            } else if role == Role::Key
                && let Some(member) = self.members.last_mut()
            {
                // A key alias is needed if its pair gets output: if a member
                // inside the pair is kept.
                if member.1.replace(id).is_none() {
                    self.pending += 1;
                }
            }
        }
        self.aliases.push((span.start, id));
    }
}

/// For each anchored node of the stream: does the output need it? An alias
/// in the output needs its anchored node, and so do the aliases inside a
/// needed anchored node. Also the number of documents.
fn needed_anchors(doc: &[u8], keep: Keep<'_>) -> (Vec<bool>, usize) {
    let scan = Scan {
        keep,
        members: Vec::new(),
        pending: 0,
        documents: 0,
        names: HashMap::new(),
        spans: Vec::new(),
        open: Vec::new(),
        aliases: Vec::new(),
        needed: Vec::new(),
    };
    let (scan, _) = yaml::events(doc, scan);
    let Scan {
        spans,
        aliases,
        mut needed,
        documents,
        ..
    } = scan;
    let mut work: Vec<usize> = (0..needed.len()).filter(|&i| needed[i]).collect();
    // The next alias not yet seen at or after each index (path halving), so
    // each alias is visited once, also in nested anchored nodes.
    let mut next: Vec<usize> = (0..=aliases.len()).collect();
    let find = |next: &mut Vec<usize>, mut i: usize| {
        while next[i] != i {
            next[i] = next[next[i]];
            i = next[i];
        }
        i
    };
    while let Some(id) = work.pop() {
        let (start, end) = spans[id];
        let mut i = find(&mut next, aliases.partition_point(|a| a.0 < start));
        while i < aliases.len() && aliases[i].0 < end {
            next[i] = i + 1;
            if let Some(target) = aliases[i].1
                && !needed[target]
            {
                needed[target] = true;
                work.push(target);
            }
            i = find(&mut next, i + 1);
        }
    }
    (needed, documents)
}

// ---------------------------------------------------------------------------
// Pass 2: the output.

/// The children of a collection under construction.
enum Acc<'a> {
    Map(Fields<'a>),
    Seq(Vec<Value<'a>>),
}

impl<'a> Acc<'a> {
    fn new(map: bool) -> Self {
        if map {
            Acc::Map(Vec::new())
        } else {
            Acc::Seq(Vec::new())
        }
    }
    fn value(self) -> Value<'a> {
        match self {
            Acc::Map(fields) => Value::Object(fields),
            Acc::Seq(items) => Value::Array(items),
        }
    }
}

/// The key of the current entry of a mapping.
#[derive(Clone, Copy)]
enum Key<'a> {
    None,
    /// A scalar key and its tag.
    Scalar(ScalarRef<'a>, Option<&'a [u8]>),
    /// An empty key and its tag.
    Empty(Option<&'a [u8]>, usize),
    /// An alias key: its anchored node, and the alias position.
    Alias(Option<usize>, usize),
    /// A collection key, at its position.
    Collection(usize),
}

struct Frame<'a> {
    map: bool,
    role: Role,
    /// The position of the collection.
    start: usize,
    /// The position of the collection key that the collection is in.
    key_start: usize,
    /// The collection is in the output even if no child is.
    keep: bool,
    /// The collection is a key or inside one.
    in_key: bool,
    /// The number of its anchor, if an alias needs the node.
    anchor: Option<usize>,
    /// The output children (made when the first one comes).
    out: Option<Acc<'a>>,
    /// All children, while the node or a node around it is recorded for an
    /// alias.
    rec: Option<Acc<'a>>,
    key: Key<'a>,
}

/// A recorded anchored node, and the text of a scalar (for a key alias).
struct Stored<'a> {
    value: Value<'a>,
    text: Option<Cow<'a, str>>,
}

struct Converter<'a, 'k> {
    input: &'a [u8],
    keep: Keep<'k>,
    needed: Vec<bool>,
    /// The input ends at a syntax error.
    error: bool,
    members: Vec<bool>,
    frames: Vec<Frame<'a>>,
    names: HashMap<&'a [u8], usize>,
    next_anchor: usize,
    store: HashMap<usize, Stored<'a>>,
    /// The `%TAG` directives of the document: the prefix of each handle.
    prefixes: HashMap<&'a [u8], &'a [u8]>,
    root: Option<Value<'a>>,
    /// The converted documents (or their errors) that the caller has not
    /// taken yet; the parse pauses while there is one.
    ready: VecDeque<std::result::Result<Value<'a>, Failure>>,
    /// The nodes and the bytes that aliases copied in this document.
    copied: (usize, usize),
    /// The most nodes and bytes that aliases copy in one document.
    budget: (usize, usize),
    /// The position of the node or alias that is converted (for errors).
    at: usize,
    buf: Vec<u8>,
    failed: Option<Failure>,
}

impl<'a> Converter<'a, '_> {
    fn fail(&mut self, offset: Option<usize>, message: &str) {
        if self.failed.is_none() {
            self.failed = Some(Failure {
                offset,
                message: message.to_string(),
            });
        }
    }

    /// The offset of a part of the input.
    fn offset(&self, part: &[u8]) -> usize {
        part.as_ptr() as usize - self.input.as_ptr() as usize
    }

    /// Fails on a core tag that does not fit its node.
    fn misfit(&mut self, tag: Option<&[u8]>) {
        let tag = tag.unwrap_or_default();
        let message = format!(
            "cannot convert YAML input: the node does not fit its tag {}",
            String::from_utf8_lossy(tag)
        );
        let at = self.offset(tag);
        self.fail(Some(at), &message);
    }

    /// The typed value of a scalar, or a failure if its core tag does not
    /// fit or it is an integer with too many digits. `at`: the start of
    /// the scalar.
    fn typed(
        &mut self,
        text: Cow<'a, str>,
        plain: bool,
        tag: Option<&'a [u8]>,
        at: usize,
    ) -> Option<Value<'a>> {
        let resolved = self.tag(tag);
        let int = match resolved {
            Resolved::Untagged => plain,
            r => r == Resolved::Core("int"),
        };
        if int && long_radix(&text) {
            self.fail(Some(at), TOO_MANY_DIGITS);
            return None;
        }
        let value = typed(text, plain, resolved);
        if value.is_none() {
            self.misfit(tag);
        }
        value
    }

    /// Charges a copy to the alias budget of the document, before the
    /// copy. A copy past the budget is an error at the current node.
    fn charge(&mut self, nodes: usize, bytes: usize) -> bool {
        let (n, b) = self.copied;
        match (n.checked_add(nodes), b.checked_add(bytes)) {
            (Some(n), Some(b)) if n <= self.budget.0 && b <= self.budget.1 => {
                self.copied = (n, b);
                true
            }
            _ => {
                let at = self.at;
                self.fail(Some(at), TOO_LARGE);
                false
            }
        }
    }

    /// Binds an anchor (all of them, so the numbers agree with pass 1).
    /// Returns its number if the output needs the node.
    fn bind(&mut self, props: Props<'a>) -> Option<usize> {
        let name = props.anchor?;
        let id = self.next_anchor;
        self.next_anchor += 1;
        self.names.insert(name, id);
        self.needed.get(id).copied().unwrap_or(false).then_some(id)
    }

    fn recording(&self) -> bool {
        self.frames.last().is_some_and(|f| f.rec.is_some())
    }

    fn kept(&self, role: Role, start: usize, collection: bool) -> bool {
        kept(self.keep, &self.members, role, start, collection)
    }

    fn text(&mut self, scalar: ScalarRef<'a>) -> Cow<'a, str> {
        match scalar.text(&mut self.buf) {
            Text::Input(t) => match std::str::from_utf8(t) {
                Ok(t) => Cow::Borrowed(t),
                Err(_) => String::from_utf8_lossy(t).into_owned().into(),
            },
            Text::Buf(t) => String::from_utf8_lossy(t).into_owned().into(),
        }
    }

    /// The resolved tag of a node. The tag text (the prefix of its handle
    /// and its suffix) is compared with the core tags in place: it is not
    /// built.
    fn tag(&self, tag: Option<&[u8]>) -> Resolved {
        let Some(tag) = tag else {
            return Resolved::Untagged;
        };
        let (prefix, suffix): (&[u8], &[u8]) = if tag == b"!" {
            return Resolved::Other;
        } else if let Some(uri) = tag.strip_prefix(b"!<").and_then(|t| t.strip_suffix(b">")) {
            (b"", uri)
        } else {
            let split = tag[1..]
                .iter()
                .position(|&b| b == b'!')
                .map_or(1, |i| i + 2);
            let (handle, suffix) = tag.split_at(split);
            let prefix = match self.prefixes.get(handle) {
                Some(prefix) => prefix,
                None if handle == b"!!" => CORE.as_bytes(),
                None => b"!",
            };
            (prefix, suffix)
        };
        let len = prefix.len() + suffix.len();
        CORE_NAMES
            .iter()
            .find(|name| {
                len == CORE.len() + name.len()
                    && prefix
                        .iter()
                        .chain(suffix)
                        .eq(CORE.as_bytes().iter().chain(name.as_bytes()))
            })
            .map_or(Resolved::Other, |name| Resolved::Core(name))
    }

    /// Checks the depth of a value that is given to the open collection.
    fn deep(&mut self) -> bool {
        if self.frames.len() >= MAX_DEPTH {
            let at = self.at;
            self.fail(Some(at), TOO_DEEP);
            return true;
        }
        false
    }

    /// The text of the key of the current entry of the innermost mapping.
    fn key_text(&mut self, key: Key<'a>) -> Option<String> {
        let text = match key {
            // A core tag on a key in the output must fit, as for a value.
            Key::Scalar(s, tag) => {
                let text = self.text(s);
                if tag.is_some() {
                    self.at = s.span().start;
                    self.typed(text.clone(), s.plain(), tag, s.span().start)?;
                }
                text.into_owned()
            }
            Key::Empty(tag, _) => {
                if tag.is_some() {
                    let at = self.at;
                    self.typed(Cow::Borrowed(""), true, tag, at)?;
                }
                String::new()
            }
            Key::None => String::new(),
            Key::Alias(id, at) => match id.and_then(|id| self.store.get(&id)) {
                Some(Stored {
                    text: Some(text), ..
                }) => {
                    let text = text.clone();
                    self.at = at;
                    if !self.charge(0, text.len()) {
                        return None;
                    }
                    text.into_owned()
                }
                Some(_) => {
                    self.fail(Some(at), COLLECTION_KEY);
                    return None;
                }
                None => {
                    self.fail(Some(at), OWN_NODE);
                    return None;
                }
            },
            Key::Collection(at) => {
                self.fail(Some(at), COLLECTION_KEY);
                return None;
            }
        };
        Some(text)
    }

    /// Gives a finished node to its parent: `out` for the output, `rec` for
    /// a recorded node around it.
    fn put(&mut self, role: Role, out: Option<Value<'a>>, rec: Option<Value<'a>>) {
        if self.frames.is_empty() {
            if role == Role::Root {
                self.root = out;
            }
            return;
        }
        if (out.is_some() || rec.is_some()) && self.deep() {
            return;
        }
        let frame = self.frames.last_mut().expect("not empty");
        if out.is_some() && frame.in_key {
            let at = frame.key_start;
            self.fail(Some(at), COLLECTION_KEY);
            return;
        }
        if !frame.map {
            if let Some(v) = out
                && let Acc::Seq(items) = frame.out.get_or_insert_with(|| Acc::new(false))
            {
                items.push(v);
            }
            if let (Some(v), Some(Acc::Seq(items))) = (rec, frame.rec.as_mut()) {
                items.push(v);
            }
            return;
        }
        let key = std::mem::replace(&mut frame.key, Key::None);
        if out.is_none() && rec.is_none() {
            return;
        }
        let Some(text) = self.key_text(key) else {
            return;
        };
        let hit = match key {
            Key::Scalar(s, _) => self.keep.hit(s.span().start),
            Key::Empty(_, at) | Key::Alias(_, at) => self.keep.hit(at),
            Key::None | Key::Collection(_) => false,
        };
        let frame = self.frames.last_mut().expect("not empty");
        if let Some(v) = rec
            && let Some(Acc::Map(fields)) = frame.rec.as_mut()
        {
            fields.push((super::Key::new(text.clone(), false), v));
        }
        if let Some(v) = out
            && let Acc::Map(fields) = frame.out.get_or_insert_with(|| Acc::new(true))
        {
            fields.push((super::Key::new(text, hit), v));
        }
    }

    /// Gives a finished leaf (a scalar, or an empty node) to its parent,
    /// and stores it if an alias needs it.
    fn leaf(
        &mut self,
        role: Role,
        kept: bool,
        anchor: Option<usize>,
        value: Value<'a>,
        text: Cow<'a, str>,
    ) {
        let recording = self.recording();
        let uses = usize::from(kept) + usize::from(recording) + usize::from(anchor.is_some());
        if uses == 0 {
            return;
        }
        let mut copies = Vec::with_capacity(uses);
        for _ in 1..uses {
            match self.copy(&value, self.frames.len(), false) {
                Some(c) => copies.push(c),
                None => return,
            }
        }
        copies.push(value);
        if let Some(id) = anchor {
            let value = copies.pop().expect("one for each use");
            self.store.insert(
                id,
                Stored {
                    value,
                    text: Some(text),
                },
            );
        }
        let rec = if recording { copies.pop() } else { None };
        let out = if kept {
            copies
                .pop()
                .map(|value| value.marked(self.keep.hit(self.at)))
        } else {
            None
        };
        self.put(role, out, rec);
    }

    fn set_key(&mut self, key: Key<'a>) {
        if let Some(frame) = self.frames.last_mut() {
            frame.key = key;
        }
    }

    /// A copy of a recorded value, within the limits of alias expansion.
    /// `depth`: the depth of the place of the copy.
    fn copy(&mut self, value: &Value<'a>, depth: usize, hit: bool) -> Option<Value<'a>> {
        if depth > MAX_DEPTH {
            let at = self.at;
            self.fail(Some(at), TOO_DEEP);
            return None;
        }
        let bytes = match value {
            Value::String(s) => s.len(),
            Value::Number(Number::Yaml(t)) => t.len(),
            Value::Number(Number::Json(t) | Number::TomlFloat(t) | Number::TomlInt(t, _)) => {
                t.len()
            }
            _ => 0,
        };
        if !self.charge(1, bytes) {
            return None;
        }
        Some(
            match value {
                Value::Object(fields) => {
                    let mut out = Vec::with_capacity(fields.len());
                    for (k, v) in fields {
                        if !self.charge(0, k.len()) {
                            return None;
                        }
                        let mut key = k.clone();
                        key.hit = hit;
                        out.push((key, self.copy(v, depth + 1, hit)?));
                    }
                    return Some(Value::Object(out).marked(hit && fields.is_empty()));
                }
                Value::Array(items) => {
                    let mut out = Vec::with_capacity(items.len());
                    for v in items {
                        out.push(self.copy(v, depth + 1, hit)?);
                    }
                    return Some(Value::Array(out).marked(hit && items.is_empty()));
                }
                Value::String(s) => Value::String(s.clone()),
                Value::Number(n) => Value::Number(match n {
                    Number::Json(t) => Number::Json(t),
                    Number::Yaml(t) => Number::Yaml(t.clone()),
                    Number::TomlFloat(t) => Number::TomlFloat(t),
                    Number::TomlInt(t, r) => Number::TomlInt(t, *r),
                }),
                Value::Bool(b) => Value::Bool(*b),
                Value::Null => Value::Null,
                Value::Date(d) => Value::Date(d),
                Value::Hit(_) => unreachable!("recorded nodes have no hits"),
            }
            .marked(hit),
        )
    }
}

impl<'a> Events<'a> for Converter<'a, '_> {
    fn document_start(&mut self) {
        // A conversion error of a document that a syntax error ended.
        if let Some(failure) = self.failed.take() {
            self.ready.push_back(Err(failure));
        }
        self.names.clear();
        self.store.clear();
        self.prefixes.clear();
        self.members.clear();
        self.frames.clear();
        self.root = None;
        self.copied = (0, 0);
    }

    fn tag_directive(&mut self, handle: &'a [u8], prefix: &'a [u8]) {
        self.prefixes.insert(handle, prefix);
    }

    fn document_end(&mut self, marked: bool) {
        let root = self.root.take();
        // The error of this document; the next documents are converted.
        if let Some(failure) = self.failed.take() {
            self.ready.push_back(Err(failure));
        } else if (marked || !self.error)
            && let Some(root) = root
        {
            // (The document that a syntax error ends is not complete.)
            self.ready.push_back(Ok(root));
        }
        // Release the anchored nodes of the document.
        self.store.clear();
        self.names.clear();
    }

    fn pause(&self) -> bool {
        !self.ready.is_empty()
    }

    fn member_open(&mut self, start: usize) {
        let kept = !self.members.is_empty() && self.keep.at(start);
        self.members.push(kept);
    }

    fn member_close(&mut self) {
        self.members.pop();
    }

    fn collection_start(&mut self, role: Role, map: bool, props: Props<'a>, start: usize) {
        let anchor = self.bind(props);
        // A core tag must fit the collection; another tag is dropped.
        if let Resolved::Core(core) = self.tag(props.tag)
            && (matches!(core, "str" | "null" | "bool" | "int" | "float")
                || (core == "map" && !map)
                || (core == "seq" && map))
        {
            self.misfit(props.tag);
        }
        let keep = self.kept(role, start, true);
        let parent = self.frames.last();
        let in_key = role == Role::Key || parent.is_some_and(|f| f.in_key);
        let key_start = match parent {
            Some(f) if f.in_key => f.key_start,
            _ => start,
        };
        let rec = (anchor.is_some() || self.recording()).then(|| Acc::new(map));
        self.frames.push(Frame {
            map,
            role,
            start,
            key_start,
            keep,
            in_key,
            anchor,
            out: None,
            rec,
            key: Key::None,
        });
    }

    fn collection_end(&mut self, _end: usize) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        if self.failed.is_some() {
            return;
        }
        self.at = frame.start;
        let out = match frame.out {
            Some(acc) => Some(acc.value()),
            None => frame.keep.then(|| Acc::new(frame.map).value()),
        };
        let mut rec = frame.rec.map(Acc::value);
        if let Some(id) = frame.anchor
            && let Some(value) = rec.take()
        {
            if self.recording() {
                rec = self.copy(&value, self.frames.len(), false);
                if rec.is_none() {
                    return;
                }
            }
            self.store.insert(id, Stored { value, text: None });
        }
        if frame.role == Role::Key {
            if out.is_some() {
                self.fail(Some(frame.start), COLLECTION_KEY);
            }
            self.set_key(Key::Collection(frame.start));
            return;
        }
        self.put(frame.role, out, rec);
    }

    fn scalar(&mut self, role: Role, props: Props<'a>, scalar: ScalarRef<'a>) {
        // Bind first: the anchor numbers must stay those of pass 1, also
        // after a conversion error.
        let anchor = self.bind(props);
        if self.failed.is_some() {
            return;
        }
        if role == Role::Key {
            if let Some(id) = anchor {
                let text = self.text(scalar);
                let at = scalar.span().start;
                let Some(value) = self.typed(text.clone(), scalar.plain(), props.tag, at) else {
                    return;
                };
                self.store.insert(
                    id,
                    Stored {
                        value,
                        text: Some(text),
                    },
                );
            }
            self.set_key(Key::Scalar(scalar, props.tag));
            return;
        }
        let kept = self.kept(role, scalar.span().start, false);
        if !kept && !self.recording() && anchor.is_none() {
            return;
        }
        self.at = scalar.span().start;
        let text = self.text(scalar);
        let at = self.at;
        if let Some(value) = self.typed(text.clone(), scalar.plain(), props.tag, at) {
            self.leaf(role, kept, anchor, value, text);
        }
    }

    fn empty(&mut self, role: Role, props: Props<'a>, at: usize) {
        let anchor = self.bind(props);
        if self.failed.is_some() {
            return;
        }
        match role {
            // An empty document has no value.
            Role::Root => {}
            Role::Key => {
                if let Some(id) = anchor
                    && let Some(value) = self.typed(Cow::Borrowed(""), true, props.tag, at)
                {
                    let text = Some(Cow::Borrowed(""));
                    self.store.insert(id, Stored { value, text });
                }
                self.set_key(Key::Empty(props.tag, at));
            }
            _ => {
                self.at = at;
                let kept = self.kept(role, at, false);
                if (kept || self.recording() || anchor.is_some())
                    && let Some(value) = self.typed(Cow::Borrowed(""), true, props.tag, at)
                {
                    self.leaf(role, kept, anchor, value, Cow::Borrowed(""));
                }
            }
        }
    }

    fn alias(&mut self, role: Role, name: &'a [u8], span: std::ops::Range<usize>) {
        if self.failed.is_some() {
            return;
        }
        let id = self.names.get(name).copied();
        if role == Role::Key {
            self.set_key(Key::Alias(id, span.start));
            return;
        }
        let kept = self.kept(role, span.start, false);
        let recording = self.recording();
        if !kept && !recording {
            return;
        }
        let Some((id, stored)) = id.and_then(|id| self.store.remove(&id).map(|s| (id, s))) else {
            self.fail(Some(span.start), OWN_NODE);
            return;
        };
        self.at = span.start;
        let depth = self.frames.len();
        // The copy gets the alias hit, not the hits of the anchor.
        let out = if kept {
            self.copy(&stored.value, depth, self.keep.hit(span.start))
        } else {
            None
        };
        let rec = if recording {
            self.copy(&stored.value, depth, false)
        } else {
            None
        };
        self.store.insert(id, stored);
        if self.failed.is_none() {
            self.put(role, out, rec);
        }
    }
}

/// The typed value of a scalar (YAML 1.2 core schema), or `None` if its
/// core tag does not fit the content. A tag outside the core schema is
/// dropped: the value is a string.
fn typed<'a>(text: Cow<'a, str>, plain: bool, tag: Resolved) -> Option<Value<'a>> {
    let resolved = match tag {
        Resolved::Core("str") => None,
        Resolved::Core("null") => return core_null(&text),
        Resolved::Core("bool") => return core_bool(&text),
        Resolved::Core("int") => return core_int(&text),
        Resolved::Core("float") => {
            return core_float(&text).or_else(|| {
                // The core float pattern allows digits only: `1` is 1.0.
                let digits = text.strip_prefix(['-', '+']).unwrap_or(&text);
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                match core_int(&text) {
                    Some(Value::Number(Number::Yaml(t))) => {
                        Some(Value::Number(Number::Yaml(Cow::Owned(format!("{t}.0")))))
                    }
                    _ => None,
                }
            });
        }
        Resolved::Core("map" | "seq") => return None,
        Resolved::Untagged if plain => core_null(&text)
            .or_else(|| core_bool(&text))
            .or_else(|| core_int(&text))
            .or_else(|| core_float(&text)),
        _ => None,
    };
    Some(match resolved {
        // A number that is written as JSON writes it: borrow the source.
        Some(Value::Number(Number::Yaml(Cow::Owned(n)))) => match text {
            Cow::Borrowed(t) if t == n => Value::Number(Number::Yaml(Cow::Borrowed(t))),
            _ => Value::Number(Number::Yaml(Cow::Owned(n))),
        },
        Some(v) => v,
        None => Value::String(text),
    })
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
    Some(Value::Number(Number::Yaml(Cow::Owned(format!(
        "{sign}{body}"
    )))))
}

/// A `0x` or `0o` integer with more than `MAX_RADIX_DIGITS` digits.
fn long_radix(text: &str) -> bool {
    let (digits, valid): (&str, fn(&u8) -> bool) = if let Some(hex) = text.strip_prefix("0x") {
        (hex, u8::is_ascii_hexdigit)
    } else if let Some(oct) = text.strip_prefix("0o") {
        (oct, |b| (b'0'..=b'7').contains(b))
    } else {
        return false;
    };
    digits.len() > MAX_RADIX_DIGITS && digits.as_bytes().iter().all(valid)
}

/// A hexadecimal or octal integer as decimal text (at most
/// `MAX_RADIX_DIGITS` digits: the work is quadratic).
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
        let plain = |t: &str| text(typed(Cow::Owned(t.into()), true, Resolved::Untagged).unwrap());
        assert_eq!(plain("012"), "12");
        assert_eq!(plain("-0"), "-0");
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
            let tag = CORE_NAMES
                .iter()
                .find(|n| **n == tag)
                .map_or(Resolved::Other, |n| Resolved::Core(n));
            typed(Cow::Owned(t.into()), false, tag).map_or("error".to_string(), text)
        };
        assert_eq!(tagged("12", "int"), "12");
        assert_eq!(tagged("12", "str"), "\"12\"");
        assert_eq!(tagged("x", "int"), "error");
        assert_eq!(tagged("yes", "bool"), "error");
        assert_eq!(tagged("x", "null"), "error");
        assert_eq!(tagged("1", "float"), "1.0");
        assert_eq!(tagged("-2", "float"), "-2.0");
        assert_eq!(tagged("0x1", "float"), "error");
        assert_eq!(tagged("x", "seq"), "error");
        assert_eq!(tagged("x", "timestamp"), "\"x\"");
        let quoted = typed(Cow::Borrowed("12"), false, Resolved::Untagged).unwrap();
        assert_eq!(text(quoted), "\"12\"");
    }

    use crate::format::{Query, Scope, Selection};
    use crate::yaml::tests::suite;

    type Result<T> = std::result::Result<T, String>;

    /// A compact text of a value, for the tests.
    fn dump(v: &Value<'_>) -> String {
        match v {
            Value::Object(fields) => {
                let f: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{:?}:{}", k.as_str(), dump(v)))
                    .collect();
                format!("{{{}}}", f.join(","))
            }
            Value::Array(items) => {
                format!("[{}]", items.iter().map(dump).collect::<Vec<_>>().join(","))
            }
            Value::String(s) => format!("{s:?}"),
            Value::Number(Number::Yaml(t)) => t.to_string(),
            Value::Number(Number::TomlFloat(t) | Number::Json(t)) => t.to_string(),
            Value::Number(Number::TomlInt(t, _)) => t.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => "null".into(),
            Value::Date(d) => d.to_string(),
            Value::Hit(_) => unreachable!("test values have no hits"),
        }
    }

    fn select(input: &[u8], is_match: &dyn Fn(&[u8]) -> bool, keys: bool) -> Selection {
        let q = Query {
            is_match,
            keys,
            values: true,
            scope: Scope::Own,
        };
        crate::yaml::select(input, &q)
    }

    /// The conversion as `convert` calls it: the prefix before the error.
    fn convert(input: &[u8], selection: &Selection, invert: bool) -> Result<Vec<String>> {
        let keep = Keep {
            members: &selection.members,
            hits: &[],
            invert,
        };
        let end = selection.error.as_ref().map_or(input.len(), |e| e.offset);
        prune(&input[..end], keep, selection.error.is_some())
            .map(|doc| doc.map(|v| dump(&v)).map_err(|f| f.message))
            .collect()
    }

    /// Converts the members whose key or value is `pattern` (exactly).
    fn run(input: &str, pattern: &str) -> Result<Vec<String>> {
        let is_match = |b: &[u8]| b == pattern.as_bytes();
        let selection = select(input.as_bytes(), &is_match, true);
        convert(input.as_bytes(), &selection, false)
    }

    fn ok(input: &str, pattern: &str) -> Vec<String> {
        run(input, pattern).unwrap_or_else(|e| panic!("{input:?}: {e}"))
    }

    #[test]
    fn review_reproductions() {
        // A NEL is content: the converted value is the text the pattern sees.
        assert_eq!(
            ok("v: \"a\u{85}b\"\n", "a\u{85}b"),
            ["{\"v\":\"a\\u{85}b\"}"]
        );
        // An anchor is bound at its node: the inner `&x` is the latest one.
        assert_eq!(
            ok("a: &x [ &x inner ]\nb: *x\n", "b"),
            ["{\"b\":\"inner\"}"]
        );
        assert_eq!(ok("a: &x [1, 2]\nb: *x\n", "b"), ["{\"b\":[1,2]}"]);
        // A selection inside a complex key needs that key: a clear error.
        let e = run("? [a, b]\n: val\n", "a").unwrap_err();
        assert!(e.contains("key that is a collection"), "{e}");
        assert!(run("? [a, b]\n: val\nc: d\n", "d").is_ok());
        // A document with a syntax error gives no document.
        assert_eq!(ok("ok: yes\nbad: [@", "ok"), Vec::<String>::new());
        assert_eq!(ok("ok: 1\n---\nok: 2\nbad: [@", "ok"), ["{\"ok\":1}"]);
        assert_eq!(ok("ok: 1\n...\n\u{1}", "ok"), ["{\"ok\":1}"]);
        assert_eq!(ok("ok: 1\n\u{1}", "ok"), Vec::<String>::new());
    }

    /// Each document separately: the error of one document, or its value.
    fn each(input: &str, pattern: &str) -> Vec<String> {
        budgeted(input, pattern, (MAX_COPIED_NODES, MAX_COPIED_BYTES))
    }

    /// As `each`, with a different alias copy budget (nodes, bytes).
    fn budgeted(input: &str, pattern: &str, budget: (usize, usize)) -> Vec<String> {
        let is_match = |b: &[u8]| b == pattern.as_bytes() || pattern == ".";
        let selection = select(input.as_bytes(), &is_match, true);
        let keep = Keep {
            members: &selection.members,
            hits: &[],
            invert: false,
        };
        let mut stream = prune(input.as_bytes(), keep, false);
        stream.parser.events().budget = budget;
        stream
            .map(|doc| match doc {
                Ok(v) => dump(&v),
                Err(f) => format!("error at {:?}: {}", f.offset, f.message),
            })
            .collect()
    }

    #[test]
    fn final_review_reproducers() {
        // B1: a copied anchor keeps its nested collections.
        assert_eq!(
            ok("a: &a {inside: [1, 2], after: 3}\nb: *a\n", "b"),
            ["{\"b\":{\"inside\":[1,2],\"after\":3}}"]
        );
        assert_eq!(ok("a: &a [[1, 2], 3]\nb: *a\n", "b"), ["{\"b\":[[1,2],3]}"]);
        assert_eq!(
            ok("a: &a {x: {y: [z, &b [w]]}}\nb: *a\nc: *b\n", "b"),
            ["{\"b\":{\"x\":{\"y\":[\"z\",[\"w\"]]}}}"]
        );
        // M2: an error of one document does not stop the later documents.
        let docs = each("a: yes\n---\nb: !!int nope\n---\nc: yes\n", ".");
        assert_eq!(docs.len(), 3, "{docs:?}");
        assert_eq!(docs[0], "{\"a\":\"yes\"}");
        assert!(docs[1].starts_with("error at Some(14)"), "{docs:?}");
        assert_eq!(docs[2], "{\"c\":\"yes\"}");
        // M3: a core tag on a key in the output must fit.
        let docs = each("!!int abc: kept\n", "kept");
        assert_eq!(docs.len(), 1);
        assert!(docs[0].starts_with("error at Some(0)"), "{docs:?}");
        assert_eq!(ok("!!int 012: kept\n", "kept"), ["{\"012\":\"kept\"}"]);
        assert_eq!(ok("!!int abc: no\nk: v\n", "k"), ["{\"k\":\"v\"}"]);
        // M4: a tag outside the core schema on a collection is dropped.
        assert_eq!(ok("v: !local []\n", "v"), ["{\"v\":[]}"]);
        assert_eq!(ok("v: !local {a: 1}\n", "v"), ["{\"v\":{\"a\":1}}"]);
        assert_eq!(ok("v: !local 12\n", "v"), ["{\"v\":\"12\"}"]);
        // M13: an alias key in an omitted pair is not resolved.
        let deep = format!(
            "base: &a {}x{}\n? *a\n: unused\nwanted: yes\n",
            "[".repeat(130),
            "]".repeat(130)
        );
        assert_eq!(ok(&deep, "wanted"), ["{\"wanted\":\"yes\"}"]);
        // ... but it is when the pair is in the output.
        assert_eq!(ok("a: &k x\n*k : v\n", "v"), ["{\"x\":\"v\"}"]);
        assert_eq!(ok("a: &k x\n*k : {w: v}\n", "w"), ["{\"x\":{\"w\":\"v\"}}"]);
        // m2: the depth error has a position.
        let deep = format!("k: {}x{}\n", "[".repeat(130), "]".repeat(130));
        let docs = each(&deep, "x");
        assert!(docs[0].starts_with("error at Some("), "{docs:?}");
    }

    #[test]
    fn confirm_review_reproducers() {
        // N1: anchors after a conversion error keep the numbers of pass 1.
        let docs = each("a: !!int x\nb: &p 1\n---\nc: &q 2\nd: *q\n", ".");
        assert_eq!(docs.len(), 2, "{docs:?}");
        assert!(docs[0].starts_with("error at Some(3)"), "{docs:?}");
        assert_eq!(docs[1], "{\"c\":2,\"d\":2}");
        // An anchored empty value after the error, too.
        let docs = each("a: !!int x\nb: &p\nc: &r [1]\n---\nc: &q 2\nd: *q\n", ".");
        assert_eq!(docs.len(), 2, "{docs:?}");
        assert_eq!(docs[1], "{\"c\":2,\"d\":2}");
    }

    #[test]
    fn aliases_merge_keys_and_tags() {
        assert_eq!(
            ok("a: &a {x: 1}\nb:\n  <<: *a\n  y: 2\n", "b"),
            ["{\"b\":{\"<<\":{\"x\":1},\"y\":2}}"]
        );
        // An alias as a key: the text of the anchored scalar.
        assert_eq!(ok("&k 012: a\n*k : b\n", "b"), ["{\"012\":\"b\"}"]);
        // Nested aliases inside an omitted anchored node.
        assert_eq!(
            ok("x: &p [1, &q {r: 2}]\ny: &s [*p, *q]\nz: *s\n", "z"),
            ["{\"z\":[[1,{\"r\":2}],{\"r\":2}]}"]
        );
        // An alias inside its own anchored node.
        let e = run("a: &a [b, *a]\n", "a").unwrap_err();
        assert!(e.contains("own anchored node"), "{e}");
        // Core schema and tags, %TAG, the non-specific tag.
        assert_eq!(
            ok(
                "t: [!!str 12, !!int \"7\", ! 12, 0x1F, ~, !!str , !!float 1]\n",
                "t"
            ),
            ["{\"t\":[\"12\",7,\"12\",31,null,\"\",1.0]}"]
        );
        assert_eq!(
            ok("%TAG !e! tag:yaml.org,2002:\n---\nt: !e!int \"5\"\n", "t"),
            ["{\"t\":5}"]
        );
        // A root scalar.
        assert_eq!(ok("--- &a !!int 3\n", "3"), ["3"]);
    }

    #[test]
    fn nested_aliases_fail_fast() {
        let mut laughs = String::from("a: &a [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..12u8 {
            let (name, prev) = (char::from(b'a' + i), char::from(b'a' + i - 1));
            let items = vec![format!("*{prev}"); 10].join(", ");
            laughs.push_str(&format!("{name}: &{name} [{items}]\n"));
        }
        laughs.push_str("hit: *l\n");
        let t = std::time::Instant::now();
        let e = run(&laughs, "hit").unwrap_err();
        assert!(e.contains("too large"), "{e}");
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
        // Not selected: no expansion at all.
        assert_eq!(ok(&format!("{laughs}zz: v\n"), "zz"), ["{\"zz\":\"v\"}"]);
    }

    /// Neon H-1, astra M1: each alias copy (a key, a string, a number) is
    /// charged to the budget before the copy. A copy past the budget is an
    /// error at the alias.
    #[test]
    fn alias_copies_are_charged_before_the_copy() {
        // 2 000 copies of a 50 000 digit number, or of a 50 000 byte key,
        // are 100 MB, more than the 64 MiB of the budget.
        let digits = "9".repeat(50_000);
        let items = vec!["*a"; 2000].join(", ");
        let input = format!("a: &a +{digits}\nhit: [{items}]\n");
        let out = each(&input, "hit");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("too large"),
            "{}",
            &out[0][..100.min(out[0].len())]
        );
        let key = "k".repeat(50_000);
        let items = vec!["{*a : 1}"; 2000].join(", ");
        let input = format!("a: &a {key}\nhit: [{items}]\n");
        let out = each(&input, "hit");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("too large"),
            "{}",
            &out[0][..100.min(out[0].len())]
        );

        // The exact budget: a copy that fills it is converted, the next
        // copy is an error at its alias.
        let at = |input: &str, n: usize| {
            let first = input.find("*a").unwrap();
            input[first..].match_indices("*a").nth(n).unwrap().0 + first
        };
        for (anchored, alias) in [("abcde", "*a"), ("+12345", "*a"), ("abcde", "{*a : 1}")] {
            let two = format!("a: &a {anchored}\nhit: [{alias}, {alias}]\n");
            let three = format!("a: &a {anchored}\nhit: [{alias}, {alias}, {alias}]\n");
            let out = budgeted(&two, "hit", (100, 10));
            assert!(!out[0].starts_with("error"), "{two:?}: {out:?}");
            assert_eq!(
                budgeted(&three, "hit", (100, 10)),
                [format!("error at Some({}): {TOO_LARGE}", at(&three, 2))],
                "{three:?}"
            );
        }
        // The node budget.
        let three = "a: &a x\nhit: [*a, *a, *a]\n";
        assert_eq!(budgeted(three, "hit", (2, 100)).len(), 1);
        assert!(budgeted(three, "hit", (2, 100))[0].contains("too large"));
        assert!(!budgeted(three, "hit", (3, 100))[0].contains("too large"));
        // Checked arithmetic: a budget at the end of the range.
        assert!(!budgeted(three, "hit", (usize::MAX, usize::MAX))[0].contains("too large"));
    }

    /// Neon H-3, astra M2: a `0x` or `0o` integer with more than 1 024
    /// digits is an error at the scalar (the conversion is quadratic).
    #[test]
    fn long_radix_integers_are_errors() {
        let ok_hex = format!("a: 0x{}\n", "f".repeat(1024));
        let out = each(&ok_hex, "a");
        // 16^1024 - 1 has 1 234 decimal digits.
        assert!(out[0].starts_with("{\"a\":1044388881"), "{}", &out[0][..40]);
        assert_eq!(out[0].len(), "{\"a\":}".len() + 1234);
        for input in [
            format!("a: 0x{}\n", "f".repeat(1025)),
            format!("a: 0o{}\n", "7".repeat(1025)),
            format!("a: !!int 0x{}\n", "f".repeat(1025)),
            format!("a: 0x{}\n", "f".repeat(1_000_000)),
        ] {
            let start = format!("error at Some({}): ", input.find("0").unwrap());
            let out = each(&input, "a");
            assert_eq!(out.len(), 1);
            assert!(
                out[0].contains("more than 1024 digits"),
                "{}",
                &out[0][..60]
            );
            assert!(out[0].starts_with(&start), "{}", &out[0][..60]);
        }
        // Not an integer: strings, as before.
        assert_eq!(each("a: '0x1'\n", "a"), ["{\"a\":\"0x1\"}"]);
        let quoted = format!("a: \"0x{}\"\n", "f".repeat(1025));
        assert!(each(&quoted, "a")[0].starts_with("{\"a\":\"0xfff"));
    }

    /// The time for `large` divided by the time for `small` (the fastest of
    /// 3 runs each). Linear work gives about 4 for 4 times the input.
    fn ratio(small: &str, large: &str, f: impl Fn(&str)) -> f64 {
        let time = |input: &str| {
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    f(input);
                    start.elapsed()
                })
                .min()
                .expect("3 runs")
        };
        time(large).as_secs_f64() / time(small).as_secs_f64().max(1e-6)
    }

    /// Astra L2: many `%TAG` handles, and a tagged value for each. A tag is
    /// resolved with a map, and the core tags are found without the whole
    /// tag text.
    #[test]
    fn many_tag_handles_convert_in_linear_time() {
        let input = |n: usize| {
            let mut s = String::new();
            for i in 0..n {
                s.push_str(&format!("%TAG !h{i}! tag:yaml.org,2002:\n"));
            }
            s.push_str("---\n");
            for i in 0..n {
                s.push_str(&format!("- !h{i}!int {i}\n"));
            }
            s
        };
        let (small, large) = (input(4000), input(16000));
        let out = each(&large, ".");
        assert_eq!(out.len(), 1);
        assert!(out[0].starts_with("[0,1,2,"), "{}", &out[0][..40]);
        let r = ratio(&small, &large, |i| {
            each(i, ".");
        });
        assert!(r < 8.0, "time ratio {r:.1} for 4 times the input");
        // A prefix that holds a part of the core name.
        assert_eq!(
            each("%TAG !e! tag:yaml.org,2002:in\n---\na: !e!t \"5\"\n", "a"),
            ["{\"a\":5}"]
        );
        assert_eq!(
            each("a: !<tag:yaml.org,2002:int> \"5\"\n", "a"),
            ["{\"a\":5}"]
        );
        assert_eq!(each("a: !e \"5\"\n", "a"), ["{\"a\":\"5\"}"]);
        assert_eq!(each("a: ! 5\n", "a"), ["{\"a\":\"5\"}"]);
    }

    #[test]
    fn invert_and_omitted_nodes() {
        let invert = |input: &str, pattern: &str| {
            let is_match = |b: &[u8]| b == pattern.as_bytes();
            let selection = select(input.as_bytes(), &is_match, true);
            convert(input.as_bytes(), &selection, true).unwrap()
        };
        assert_eq!(invert("a: 1\nb: [2, 3]\n", "2"), ["{\"a\":1,\"b\":[3]}"]);
        assert_eq!(invert("a: 1\n", "a"), ["{}"]);
        // Deep omitted nesting is not built.
        let deep = format!("a: 1\nb: {}x{}\n", "[".repeat(5000), "]".repeat(5000));
        assert_eq!(ok(&deep, "a"), ["{\"a\":1}"]);
        assert!(run(&deep, "x").unwrap_err().contains("deeply"));
    }

    /// The string values (and keys) of a converted value.
    fn strings<'v>(v: &'v Value<'_>, out: &mut Vec<&'v str>) {
        match v {
            Value::Object(fields) => {
                for (k, v) in fields {
                    out.push(k);
                    strings(v, out);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
            Value::String(s) => out.push(s),
            _ => {}
        }
    }

    /// Each valid case of the YAML test suite converts (only a selected
    /// collection key is an error), with and without -v, and each converted
    /// string is a text that the pattern sees. Invalid cases do not panic.
    #[test]
    fn yaml_test_suite_converts() {
        let all = |_: &[u8]| true;
        let mut errors = Vec::new();
        for (id, invalid, input) in suite() {
            let selection = select(&input, &all, true);
            for invert in [false, true] {
                let keep = Keep {
                    members: &selection.members,
                    hits: &[],
                    invert,
                };
                let end = selection.error.as_ref().map_or(input.len(), |e| e.offset);
                let docs: Result<Vec<Value<'_>>> =
                    prune(&input[..end], keep, selection.error.is_some())
                        .map(|doc| doc.map_err(|f| f.message))
                        .collect();
                match docs {
                    Err(e) if invalid || e == COLLECTION_KEY => {}
                    Err(e) => errors.push(format!("{id}: {e}")),
                    Ok(docs) if invalid => assert!(docs.is_empty() || selection.error.is_some()),
                    Ok(docs) => {
                        let mut seen = Vec::new();
                        docs.iter().for_each(|d| strings(d, &mut seen));
                        for text in seen {
                            let exact = |b: &[u8]| b == text.as_bytes();
                            if select(&input, &exact, true).hits.is_empty() {
                                errors
                                    .push(format!("{id}: {text:?} is not a text the pattern sees"));
                            }
                        }
                    }
                }
            }
        }
        assert!(errors.is_empty(), "{errors:#?}");
    }

    /// Damaged suite inputs: no panic, and no document after the error.
    #[test]
    fn damaged_inputs_do_not_panic() {
        let cases = suite();
        if cases.is_empty() {
            return;
        }
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        const BYTES: &[u8] = b":-?[]{},#&*!|>'\"%@ \n\t\xc2\x85\xffx";
        let rounds = std::env::var("SECT_YAML_ROUNDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4000);
        for _ in 0..rounds {
            let (_, _, base) = &cases[next() as usize % cases.len()];
            let mut input = base.clone();
            for _ in 0..1 + next() % 3 {
                let at = next() as usize % (input.len() + 1);
                let byte = BYTES[next() as usize % BYTES.len()];
                match next() % 4 {
                    0 => input.truncate(at),
                    1 if at < input.len() => input[at] = byte,
                    2 => input.insert(at, byte),
                    _ if at < input.len() => {
                        input.remove(at);
                    }
                    _ => {}
                }
            }
            let pattern = |b: &[u8]| b.len().is_multiple_of(2);
            let selection = select(&input, &pattern, true);
            for invert in [false, true] {
                let _ = convert(&input, &selection, invert);
            }
        }
    }
}
