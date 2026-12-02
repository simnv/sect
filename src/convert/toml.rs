//! Replay TOML from a streaming lexer. Keep semantic key identities even
//! for omitted values, but retire array-of-tables entries as soon as the
//! next entry replaces them. Only retained values are decoded.

use std::{borrow::Cow, collections::HashMap, iter::Peekable};

use toml_parser::decoder::{Encoding, ScalarKind};
use toml_parser::lexer::{Lexer, Token, TokenKind::*};
use toml_parser::parser::{Event, EventKind};
use toml_parser::{Source, Span};

use super::{Keep, MAX_DEPTH, Number, TOO_DEEP, Value};
use crate::toml::NormalizeLines;

pub(super) struct Error {
    pub offset: usize,
    pub message: String,
}

type Result<T> = std::result::Result<T, Error>;

fn error(offset: usize, message: impl Into<String>) -> Error {
    Error {
        offset,
        message: message.into(),
    }
}

pub(super) fn prune<'a>(doc: &'a [u8], keep: Keep<'_>) -> Result<Option<Value<'a>>> {
    let source = Source::new(
        std::str::from_utf8(doc)
            .map_err(|e| error(e.valid_up_to(), "invalid UTF-8 in TOML input"))?,
    );
    let mut replay = Replay {
        source,
        tokens: source.lex().peekable(),
        keep,
    };
    let mut tree = Tables::default();
    let root = tree.allocate(TableKind::Explicit, keep.invert, 0);
    let mut section = root;
    let mut path = Vec::new();

    loop {
        replay.trivia();
        let token = replay.peek();
        let start = token.span().start();
        match token.kind() {
            Eof => break,
            LeftSquareBracket => {
                replay.take();
                let array = replay.eat(LeftSquareBracket);
                replay.key(&mut path);
                replay.take(); // first closing bracket
                if array {
                    replay.take();
                }
                section = tree.header(root, &mut path, array, keep.at(start), start)?;
            }
            _ => {
                replay.key(&mut path);
                replay.take(); // equals
                replay.trivia();
                let value = replay.value(start)?;
                tree.assign(section, &mut path, value)?;
            }
        }
    }

    Ok(tree.finish(root)?.map(|projection| projection.value))
}

type Key<'a> = (Cow<'a, str>, usize, bool);
type SlotKey<'a> = (Cow<'a, str>, bool);
type Path<'a> = Vec<Key<'a>>;

struct Replay<'a, 's> {
    source: Source<'a>,
    tokens: Peekable<Lexer<'a>>,
    keep: Keep<'s>,
}

enum Container<'a> {
    Array(Vec<Projection<'a>>),
    Inline {
        tree: Tables<'a>,
        root: usize,
        path: Path<'a>,
    },
}

struct Open<'a> {
    container: Container<'a>,
    keep: bool,
    start: usize,
}

impl<'a> Replay<'a, '_> {
    fn peek(&mut self) -> Token {
        *self.tokens.peek().expect("lexer provides EOF")
    }

    fn take(&mut self) -> Token {
        let token = self.peek();
        if token.kind() != Eof {
            self.tokens.next();
        }
        token
    }

    fn eat(&mut self, kind: toml_parser::lexer::TokenKind) -> bool {
        if self.peek().kind() == kind {
            self.take();
            true
        } else {
            false
        }
    }

    fn trivia(&mut self) {
        while matches!(self.peek().kind(), Whitespace | Comment | Newline) {
            self.take();
        }
    }

    fn key(&mut self, path: &mut Path<'a>) {
        path.clear();
        loop {
            self.eat(Whitespace);
            let token = self.take();
            let raw = self.source.get(token).expect("key in source");
            let mut key = Cow::Borrowed("");
            raw.decode_key(&mut key, &mut ());
            let start = token.span().start();
            path.push((key, start, self.keep.hit(start)));
            self.eat(Whitespace);
            if !self.eat(Dot) {
                break;
            }
        }
    }

    /// The engine validated punctuation and collection balance. Walk the
    /// value iteratively. Omitted arrays have no item buffer and omitted
    /// inline tables retain only the keys needed for semantic validation.
    fn value(&mut self, mut start: usize) -> Result<Option<Projection<'a>>> {
        let mut stack: Vec<Open<'a>> = Vec::new();
        loop {
            let token = self.peek();
            let mut completed = match token.kind() {
                LeftSquareBracket | LeftCurlyBracket => {
                    self.take();
                    let keep = self.keep.at(start);
                    let container = if token.kind() == LeftSquareBracket {
                        Container::Array(Vec::new())
                    } else {
                        let mut tree = Tables::default();
                        let root = tree.allocate(TableKind::Explicit, keep, start);
                        Container::Inline {
                            tree,
                            root,
                            path: Vec::new(),
                        }
                    };
                    stack.push(Open {
                        container,
                        keep,
                        start,
                    });
                    None
                }
                _ => Some(self.scalar(self.keep.at(start))),
            };

            loop {
                if let Some(value) = completed.take() {
                    let Some(parent) = stack.last_mut() else {
                        return Ok(value);
                    };
                    match &mut parent.container {
                        Container::Array(items) => items.extend(value),
                        Container::Inline { tree, root, path } => {
                            tree.assign(*root, path, value)?
                        }
                    }
                }
                self.trivia();
                if self.eat(Comma) {
                    self.trivia();
                }
                let parent = stack.last_mut().expect("open collection");
                let peek = self.peek();
                if matches!(peek.kind(), RightSquareBracket | RightCurlyBracket) {
                    self.take();
                    let Open {
                        container,
                        keep,
                        start,
                    } = stack.pop().expect("open collection");
                    completed = Some(match container {
                        Container::Array(items) if keep || !items.is_empty() => {
                            Some(Projection::array(items, start)?)
                        }
                        Container::Array(_) => None,
                        Container::Inline { mut tree, root, .. } => tree.finish(root)?,
                    });
                    continue;
                }

                start = peek.span().start();
                if let Container::Inline { path, .. } = &mut parent.container {
                    self.key(path);
                    self.take(); // equals
                    self.trivia();
                }
                break;
            }
        }
    }

    fn scalar(&mut self, keep: bool) -> Option<Projection<'a>> {
        let first = self.take();
        let mut end = first.span().end();
        if matches!(first.kind(), Atom | Dot) {
            loop {
                match self.peek().kind() {
                    Atom | Dot => end = self.take().span().end(),
                    Whitespace => {
                        self.take();
                        if self.peek().kind() != Atom {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        }
        if !keep {
            return None;
        }
        let event = Event::new_unchecked(
            EventKind::Scalar,
            first.kind().encoding(),
            Span::new_unchecked(first.span().start(), end),
        );
        let raw = self.source.get(event).expect("scalar in source");
        let mut text = Cow::Borrowed("");
        let kind = if matches!(
            event.encoding(),
            Some(Encoding::MlBasicString | Encoding::MlLiteralString)
        ) && raw.as_bytes().contains(&b'\r')
        {
            raw.decode_scalar(&mut NormalizeLines(&mut text), &mut ())
        } else {
            raw.decode_scalar(&mut text, &mut ())
        };
        let value = match kind {
            ScalarKind::String => Value::String(text),
            ScalarKind::Boolean(value) => Value::Bool(value),
            ScalarKind::DateTime => Value::Date(raw.as_str()),
            ScalarKind::Float => Value::Number(Number::TomlFloat(raw.as_str())),
            ScalarKind::Integer(radix) => Value::Number(Number::TomlInt(raw.as_str(), radix)),
        };
        Some(Projection {
            value: value.marked(self.keep.hit(first.span().start())),
            height: 0,
        })
    }
}

/// A flat arena avoids recursive walks or drop on an omitted deep table
/// path. Indices of retired arrays-of-tables entries are free to reuse.
#[derive(Default)]
struct Tables<'a> {
    nodes: Vec<Option<Table<'a>>>,
    free: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableKind {
    Implicit,
    Explicit,
    Dotted,
}

struct Table<'a> {
    kind: TableKind,
    keep: bool,
    start: usize,
    fields: Vec<(SlotKey<'a>, Slot<'a>)>,
    index: HashMap<Cow<'a, str>, usize>,
}

enum Slot<'a> {
    Vacant,
    Value(Option<Projection<'a>>),
    Table(usize),
    Array {
        active: usize,
        kept: Vec<Projection<'a>>,
    },
}

struct Projection<'a> {
    value: Value<'a>,
    height: usize,
}

impl<'a> Projection<'a> {
    fn array(items: Vec<Self>, start: usize) -> Result<Self> {
        let height = 1 + items.iter().map(|item| item.height).max().unwrap_or(0);
        if height > MAX_DEPTH {
            return Err(error(start, TOO_DEEP));
        }
        Ok(Self {
            value: Value::Array(items.into_iter().map(|item| item.value).collect()),
            height,
        })
    }
}

impl<'a> Tables<'a> {
    fn allocate(&mut self, kind: TableKind, keep: bool, start: usize) -> usize {
        let table = Table {
            kind,
            keep,
            start,
            fields: Vec::new(),
            index: HashMap::new(),
        };
        if let Some(index) = self.free.pop() {
            self.nodes[index] = Some(table);
            index
        } else {
            let index = self.nodes.len();
            self.nodes.push(Some(table));
            index
        }
    }

    fn table(&mut self, id: usize) -> &mut Table<'a> {
        self.nodes[id].as_mut().expect("active table")
    }

    fn index(&mut self, id: usize, key: Cow<'a, str>, hit: bool) -> usize {
        let table = self.table(id);
        if let Some(&index) = table.index.get(key.as_ref()) {
            table.fields[index].0.1 |= hit;
            return index;
        }
        let index = table.fields.len();
        table.index.insert(key.clone(), index);
        table.fields.push(((key, hit), Slot::Vacant));
        index
    }

    fn header(
        &mut self,
        root: usize,
        path: &mut Path<'a>,
        array: bool,
        keep: bool,
        start: usize,
    ) -> Result<usize> {
        let (last, _, hit) = path.pop().expect("header has a path");
        let mut id = root;
        for key in path.drain(..) {
            id = self.parent(id, key, false)?;
        }
        let index = self.index(id, last, hit);
        if array {
            let slot = &mut self.table(id).fields[index].1;
            let kept = match std::mem::replace(slot, Slot::Vacant) {
                Slot::Vacant => Vec::new(),
                Slot::Array { active, mut kept } => {
                    kept.extend(self.finish(active)?);
                    kept
                }
                _ => return Err(self.conflict(id, index, start)),
            };
            let active = self.allocate(TableKind::Explicit, keep, start);
            self.table(id).fields[index].1 = Slot::Array { active, kept };
            return Ok(active);
        }
        match self.table(id).fields[index].1 {
            Slot::Vacant => {
                let child = self.allocate(TableKind::Explicit, keep, start);
                self.table(id).fields[index].1 = Slot::Table(child);
                Ok(child)
            }
            Slot::Table(child) => {
                let table = self.table(child);
                if table.kind != TableKind::Implicit {
                    return Err(self.conflict(id, index, start));
                }
                table.kind = TableKind::Explicit;
                table.keep |= keep;
                Ok(child)
            }
            _ => Err(self.conflict(id, index, start)),
        }
    }

    fn parent(&mut self, id: usize, (key, offset, hit): Key<'a>, dotted: bool) -> Result<usize> {
        let index = self.index(id, key, hit);
        match self.table(id).fields[index].1 {
            Slot::Vacant => {
                let kind = if dotted {
                    TableKind::Dotted
                } else {
                    TableKind::Implicit
                };
                let child = self.allocate(kind, false, offset);
                self.table(id).fields[index].1 = Slot::Table(child);
                Ok(child)
            }
            Slot::Table(child) => {
                let table = self.table(child);
                if dotted {
                    if table.kind == TableKind::Explicit {
                        return Err(self.conflict(id, index, offset));
                    }
                    table.kind = TableKind::Dotted;
                }
                Ok(child)
            }
            Slot::Array { active, .. } if !dotted => Ok(active),
            _ => Err(self.conflict(id, index, offset)),
        }
    }

    fn assign(
        &mut self,
        mut id: usize,
        path: &mut Path<'a>,
        value: Option<Projection<'a>>,
    ) -> Result<()> {
        let (last, offset, hit) = path.pop().expect("pair has a key");
        for key in path.drain(..) {
            id = self.parent(id, key, true)?;
        }
        let index = self.index(id, last, hit);
        let slot = &mut self.table(id).fields[index].1;
        if !matches!(slot, Slot::Vacant) {
            return Err(self.conflict(id, index, offset));
        }
        *slot = Slot::Value(value);
        Ok(())
    }

    fn conflict(&mut self, id: usize, index: usize, offset: usize) -> Error {
        let key = &self.table(id).fields[index].0.0;
        error(
            offset,
            format!("invalid TOML: duplicate or conflicting definition of {key:?}"),
        )
    }

    /// Iterative postorder over semantic tables. Only construct a Value
    /// when a table or one of its descendants survives the projection.
    fn finish(&mut self, root: usize) -> Result<Option<Projection<'a>>> {
        let table = self.table(root);
        if !table.keep
            && table
                .fields
                .iter()
                .all(|(_, slot)| matches!(slot, Slot::Value(None)))
        {
            self.nodes[root] = None;
            self.free.push(root);
            return Ok(None);
        }
        let mut stack = vec![self.take(root, None)];
        loop {
            let frame = stack.last_mut().expect("open table");
            if let Some((key, slot)) = frame.fields.next() {
                match slot {
                    Slot::Vacant => unreachable!("initialized table slot"),
                    Slot::Value(value) => frame.push(key, value),
                    Slot::Table(child) => stack.push(self.take(child, Some((key, None)))),
                    Slot::Array { active, kept } => {
                        stack.push(self.take(active, Some((key, Some(kept)))))
                    }
                }
                continue;
            }

            let frame = stack.pop().expect("open table");
            let mut result = if frame.keep || !frame.result.is_empty() {
                if frame.height >= MAX_DEPTH {
                    return Err(error(frame.start, TOO_DEEP));
                }
                Some(Projection {
                    value: Value::Object(frame.result),
                    height: frame.height + 1,
                })
            } else {
                None
            };
            let Some((key, array)) = frame.attach else {
                return Ok(result);
            };
            if let Some(mut array) = array {
                array.extend(result);
                result = if array.is_empty() {
                    None
                } else {
                    Some(Projection::array(array, frame.start)?)
                };
            }
            stack.last_mut().expect("parent table").push(key, result);
        }
    }

    fn take(&mut self, id: usize, attach: Option<Attach<'a>>) -> Build<'a> {
        let table = self.nodes[id].take().expect("active table");
        self.free.push(id);
        Build {
            attach,
            start: table.start,
            keep: table.keep,
            fields: table.fields.into_iter(),
            result: Vec::new(),
            height: 0,
        }
    }
}

type Attach<'a> = (SlotKey<'a>, Option<Vec<Projection<'a>>>);

struct Build<'a> {
    attach: Option<Attach<'a>>,
    start: usize,
    keep: bool,
    fields: std::vec::IntoIter<(SlotKey<'a>, Slot<'a>)>,
    result: super::Fields<'a>,
    height: usize,
}

impl<'a> Build<'a> {
    fn push(&mut self, (key, hit): SlotKey<'a>, value: Option<Projection<'a>>) {
        if let Some(value) = value {
            self.height = self.height.max(value.height);
            self.result
                .push((super::Key::new(key.into_owned(), hit), value.value));
        }
    }
}
