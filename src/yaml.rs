//! The YAML engine: [`select`] on the seam of [`crate::format`].
//!
//! # Design
//!
//! A hand-written scanner and parser in the design of libyaml (the design of
//! `yaml-rust2` and `saphyr-parser` too), over the input bytes. All
//! positions are byte offsets, so no character-to-byte mapping is needed;
//! CRLF, a lone CR, non-ASCII text and a leading byte-order mark need no
//! special case. The parser is a state machine with an explicit state stack:
//! no recursion, so deep nesting cannot overflow the call stack.
//!
//! There is no event list and no tree. The parser drives a [`Selector`]
//! directly: it opens a member at the first token of each mapping entry or
//! sequence item, and closes it at the next entry or at the end of the
//! collection. The end of a member is the end of the last token of the
//! member that the parser took (`last_end`); comments, line breaks and
//! separators are never tokens, so they cannot be at the end of a member.
//! The open members are a stack; a match marks one of them (the scope picks
//! which), and a marked member gives its range when it closes.
//!
//! Scalars are decoded only when the query tests them, into one reused
//! buffer, or as a borrowed slice of the input when no decoding is needed.
//!
//! The input must be UTF-8 (YAML is Unicode text; UTF-16 input is decoded
//! before the engine). One `str::from_utf8` pass finds the first invalid
//! byte and one more pass the first character that YAML does not allow;
//! the parser takes no token past the first of them and reports an error
//! there. A caller that parses the rest of a stream again after an error
//! gives the result of the first check ([`Validity`]), so the rest is not
//! checked again.
//!
//! Memory in addition to the input: the open collections and members
//! (proportional to the nesting depth), the token queue (it holds the tokens
//! of a possible implicit key: at most 1024 characters, except for a key in
//! a flow mapping, which YAML does not limit), one buffer of the largest
//! tested scalar, the anchor names of the current document (borrowed
//! slices, for the alias check), and the result.
//!
//! # Rules for YAML
//!
//! - A mapping entry starts at its key (with the key's anchor and tag, or at
//!   `?` for an explicit key) and ends at the last byte of its value, or at
//!   the `:` if the value is empty.
//! - A block sequence item starts at its `-`. A flow sequence item starts at
//!   its first token.
//! - Comment lines directly above a block key or `-` that starts its line,
//!   at the same column and with no blank line between, belong to that
//!   member.
//! - Comment lines after the last token of a block member that are deeper
//!   than its key or `-` belong to the member (blank lines between them
//!   too, trailing blank lines not).
//! - An empty node (`key:`, `- `, `{a}`, a node with only an anchor or a
//!   tag) is tested as the empty string, with a zero-width hit after the
//!   last token before it. An empty document is not tested.
//! - A pair in a flow sequence (`[a: 1]`) is a member inside the item.
//! - A block scalar ends at the last byte of its last content line;
//!   trailing blank lines are not a part of it.
//! - An alias is tested as the text `*name` and is not expanded. Anchors and
//!   tags are not tested. An alias to an anchor that is not earlier in the
//!   same document is an error.
//! - The root node of each document of a stream is the "whole document" of
//!   the contract: a scalar root that matches selects itself, the scalar
//!   token only.
//! - Characters that YAML does not allow (C0 and C1 controls other than
//!   tab, line breaks and NEL; DEL; U+FFFE and U+FFFF) are an error at their
//!   byte, as invalid UTF-8 is. On an error, the members that are complete
//!   before it are kept.

mod cursor;
mod scalar;
mod scanner;

use std::collections::HashSet;
use std::ops::Range;

use crate::format::{FormatError, Query, Scope, Selection};
use cursor::{Cursor, Error, Result, err};
use scanner::{Kind, NONE, Scanner, Token};

/// Selects the members of a YAML stream that match the query.
pub fn select(input: &[u8], query: &Query<'_>) -> Selection {
    run(input, query, NoEvents, None).0
}

/// Parses a YAML stream and gives its events to `events`: the same scanner,
/// parser and decoded text as [`select`]. The error is the one that
/// [`select`] reports; the events stop there.
pub(crate) fn events<'a, E: Events<'a>>(input: &'a [u8], events: E) -> (E, Option<FormatError>) {
    let mut parser = EventParser::new(input, events);
    while parser.resume() {}
    let error = parser.error.take();
    (parser.parser.sel.ev, error)
}

fn never(_: &[u8]) -> bool {
    false
}

fn no_match_query() -> Query<'static> {
    Query {
        is_match: &never,
        keys: false,
        values: false,
        scope: Scope::Own,
    }
}

/// Check a sniff window. If the window ends before the input, a missing
/// token at EOF or an open quoted scalar does not disprove the prefix.
pub(crate) fn prefix_events<'a, E: Events<'a>>(input: &'a [u8], events: E, cut: bool) -> (E, bool) {
    let mut parser = parser(input, no_match_query(), events, None);
    let valid = match parser.run() {
        Ok(()) => true,
        Err(e) if cut => {
            let e = parser.cause(e);
            e.offset == input.len() || e.quoted_eof && parser.valid == usize::MAX
        }
        Err(_) => false,
    };
    (parser.sel.ev, valid)
}

/// A parse that gives its events in steps: [`EventParser::resume`] runs
/// until the sink asks for a pause ([`Events::pause`]) or the input ends.
pub(crate) struct EventParser<'a, E> {
    parser: Parser<'a, 'static, E>,
    done: bool,
    error: Option<FormatError>,
}

impl<'a, E: Events<'a>> EventParser<'a, E> {
    pub fn new(input: &'a [u8], events: E) -> Self {
        EventParser {
            parser: parser(input, no_match_query(), events, None),
            done: false,
            error: None,
        }
    }

    /// Runs the parse until the sink asks for a pause (true) or the input
    /// ends (false; [`Self::error`] then tells if it ends at an error).
    pub fn resume(&mut self) -> bool {
        if self.done {
            return false;
        }
        match self.parser.run() {
            Ok(()) if self.parser.state != State::End => return true,
            Ok(()) => {}
            Err(e) => {
                let e = self.parser.cause(e);
                self.error = Some(FormatError {
                    offset: e.offset,
                    message: e.msg.to_string(),
                });
            }
        }
        self.done = true;
        false
    }

    pub fn events(&mut self) -> &mut E {
        &mut self.parser.sel.ev
    }
}

/// The place of a node in its parent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// The root node of a document.
    Root,
    /// A mapping key.
    Key,
    /// A mapping value.
    Value,
    /// A sequence item.
    Item,
}

/// The anchor name (without `&`) and the tag (the source text, with `!`)
/// of a node.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Props<'a> {
    pub anchor: Option<&'a [u8]>,
    pub tag: Option<&'a [u8]>,
}

/// A scalar of an event. Its text is decoded only on request.
#[derive(Clone, Copy)]
pub(crate) struct ScalarRef<'a> {
    input: &'a [u8],
    token: Token,
}

/// The decoded text of a scalar: a part of the input, or a buffer.
pub(crate) enum Text<'a, 'b> {
    Input(&'a [u8]),
    Buf(&'b [u8]),
}

impl<'a> ScalarRef<'a> {
    /// The source range of the scalar token.
    pub fn span(&self) -> Range<usize> {
        self.token.start..self.token.end
    }

    /// A plain scalar (the core schema resolves its type).
    pub fn plain(&self) -> bool {
        self.token.kind == Kind::Plain
    }

    /// The text that the matcher of [`select`] gets for this scalar.
    pub fn text<'b>(&self, buf: &'b mut Vec<u8>) -> Text<'a, 'b>
    where
        'a: 'b,
    {
        let t = self.token;
        match t.kind {
            Kind::Plain if t.simple => Text::Input(&self.input[t.start..t.end]),
            Kind::Single | Kind::Double if t.simple => {
                Text::Input(&self.input[t.start + 1..t.end - 1])
            }
            _ => Text::Buf(decode(self.input, t, buf)),
        }
    }
}

/// The events of a parse, in source order. A document gives
/// `document_start`, then its `%TAG` directives, then its root node, then
/// `document_end` (only if the document is complete). A collection gives
/// `collection_start`, its nodes, `collection_end`. The members of
/// [`select`] (mapping entries and sequence items, and the root node) give
/// `member_open` at their first token and `member_close`; the nodes of a
/// member come between them. An anchor is bound at the event of its node,
/// before the nodes inside it.
pub(crate) trait Events<'a> {
    fn document_start(&mut self) {}
    fn tag_directive(&mut self, _handle: &'a [u8], _prefix: &'a [u8]) {}
    /// `marked`: the document ends at `...` or `---` (not at the end of the
    /// input).
    fn document_end(&mut self, _marked: bool) {}
    fn member_open(&mut self, _start: usize) {}
    fn member_close(&mut self) {}
    fn collection_start(&mut self, _role: Role, _map: bool, _props: Props<'a>, _start: usize) {}
    /// `end`: the end of the last token of the collection.
    fn collection_end(&mut self, _end: usize) {}
    fn scalar(&mut self, _role: Role, _props: Props<'a>, _scalar: ScalarRef<'a>) {}
    /// An empty node (`key:`), at the zero-width position of its hit.
    fn empty(&mut self, _role: Role, _props: Props<'a>, _at: usize) {}
    /// An alias: the anchor name (without `*`) and the token range.
    fn alias(&mut self, _role: Role, _name: &'a [u8], _span: Range<usize>) {}
    /// Stops the parse before its next step ([`EventParser::resume`]).
    fn pause(&self) -> bool {
        false
    }
}

/// No events: [`select`].
struct NoEvents;

impl Events<'_> for NoEvents {}

fn run<'a, E: Events<'a>>(
    input: &'a [u8],
    query: &Query<'_>,
    ev: E,
    validity: Option<Validity>,
) -> (Selection, E) {
    let query = Query {
        is_match: query.is_match,
        keys: query.keys,
        values: query.values,
        scope: query.scope,
    };
    let mut parser = parser(input, query, ev, validity);
    let error = parser.run().err().map(|e| parser.cause(e));
    let Selector {
        mut members,
        mut hits,
        ev,
        ..
    } = parser.sel;
    if let Some(e) = &error {
        members.retain(|m| m.end <= e.offset);
        let mut i = 0;
        hits.retain(|h| {
            while i < members.len() && members[i].end < h.end {
                i += 1;
            }
            i < members.len() && members[i].start <= h.start
        });
    }
    let selection = Selection {
        members,
        hits,
        error: error.map(|e| FormatError {
            offset: e.offset,
            message: e.msg.to_string(),
        }),
    };
    (selection, ev)
}

/// The first byte of an input that YAML does not accept (invalid UTF-8,
/// or a character that YAML does not allow), and its error message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Validity {
    /// The length of the valid prefix (`usize::MAX` if all is valid).
    valid: usize,
    bad: &'static str,
}

impl Validity {
    /// Checks the whole input.
    pub(crate) fn of(input: &[u8]) -> Self {
        let (mut valid, mut bad) = match std::str::from_utf8(input) {
            Ok(_) => (usize::MAX, "invalid UTF-8"),
            Err(e) => (e.valid_up_to(), "invalid UTF-8"),
        };
        if let Some(i) = first_prohibited(&input[..valid.min(input.len())]) {
            (valid, bad) = (i, "a character that YAML does not allow");
        }
        Validity { valid, bad }
    }

    /// The validity of the input after its first `start` bytes.
    pub(crate) fn after(self, start: usize) -> Self {
        Validity {
            valid: match self.valid {
                usize::MAX => usize::MAX,
                valid => valid.saturating_sub(start),
            },
            bad: self.bad,
        }
    }
}

/// [`select`] with the validity of `input` from an earlier check.
pub(crate) fn select_valid(input: &[u8], query: &Query<'_>, validity: Validity) -> Selection {
    run(input, query, NoEvents, Some(validity)).0
}

fn parser<'a, 'q, E: Events<'a>>(
    input: &'a [u8],
    query: Query<'q>,
    ev: E,
    validity: Option<Validity>,
) -> Parser<'a, 'q, E> {
    // YAML is Unicode text. The parser stops at the first byte that is not
    // UTF-8, so the members before it are still found.
    let Validity { valid, bad } = validity.unwrap_or_else(|| Validity::of(input));
    Parser {
        sc: Scanner::new(input),
        input,
        valid,
        bad,
        state: State::ImplicitDocumentStart,
        states: Vec::new(),
        handles: HashSet::new(),
        anchors: HashSet::new(),
        sel: Selector {
            query,
            input,
            open: Vec::new(),
            members: Vec::new(),
            hits: Vec::new(),
            last_end: 0,
            tail: (NONE, NONE, 0),
            buf: Vec::new(),
            ev,
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    ImplicitDocumentStart,
    DocumentStart,
    DocumentContent,
    DocumentEnd,
    BlockNode,
    BlockMappingFirstKey,
    BlockMappingKey,
    BlockMappingValue,
    BlockSequenceFirstEntry,
    BlockSequenceEntry,
    IndentlessSequenceFirstEntry,
    IndentlessSequenceEntry,
    FlowSequenceFirstEntry,
    FlowSequenceEntry,
    FlowSequenceEntryMappingKey,
    FlowSequenceEntryMappingValue,
    FlowSequenceEntryMappingEnd,
    FlowMappingFirstKey,
    FlowMappingKey,
    FlowMappingValue,
    FlowMappingEmptyValue,
    End,
}

/// An open member.
struct Open {
    start: usize,
    /// The column of the key or `-` of a block member, or `NONE`.
    col: usize,
    selected: bool,
}

/// Collects the result while the parser runs.
struct Selector<'a, 'q, E> {
    query: Query<'q>,
    input: &'a [u8],
    /// The open members, outermost first. Index 0 is the root node of the
    /// current document.
    open: Vec<Open>,
    members: Vec<Range<usize>>,
    hits: Vec<Range<usize>>,
    /// The end of the last token taken that can end a member.
    last_end: usize,
    /// The last scan for trailing comment lines: the `last_end` it started
    /// at, the start of the first line it did not take (`NONE` if no more
    /// line can be taken), and the end of the last comment line it took.
    tail: (usize, usize, usize),
    /// The decoded text of the scalar under test.
    buf: Vec<u8>,
    ev: E,
}

impl<'a, E: Events<'a>> Selector<'a, '_, E> {
    fn open(&mut self, start: usize) {
        self.open_at(start, NONE);
    }

    /// Opens a block member whose key or `-` is at the column `col`.
    fn open_at(&mut self, start: usize, col: usize) {
        self.ev.member_open(start);
        self.open.push(Open {
            start,
            col,
            selected: false,
        });
    }

    #[inline]
    fn close(&mut self) {
        let Some(m) = self.open.pop() else { return };
        self.ev.member_close();
        if m.selected && self.last_end > m.start {
            self.close_selected(m);
        }
    }

    /// Gives the range of a selected member that closes.
    #[inline(never)]
    fn close_selected(&mut self, m: Open) {
        let end = if m.col == NONE {
            self.last_end
        } else {
            self.tail_end(m.col)
        };
        // Members close inner first: a selected member replaces the selected
        // members inside it.
        while self.members.last().is_some_and(|l| l.start >= m.start) {
            self.members.pop();
        }
        self.members.push(m.start..end);
    }

    /// The end of a block member at the column `col`: the comment lines
    /// after its last token that are deeper than `col` belong to it.
    ///
    /// Members that close one after the other with the same last token
    /// have the same or a lower column, so each scan goes on from where the
    /// one before stopped: each line is read at most two times.
    fn tail_end(&mut self, col: usize) -> usize {
        let s = self.input;
        let after_break = |p: usize| {
            if s[p] == b'\r' && s.get(p + 1) == Some(&b'\n') {
                p + 2
            } else {
                p + 1
            }
        };
        let line_end = |p: usize| memchr::memchr2(b'\n', b'\r', &s[p..]).map_or(s.len(), |i| p + i);
        if self.tail.0 != self.last_end {
            // The rest of the line of the last token: blanks and a comment.
            let mut p = self.last_end;
            while p < s.len() && matches!(s[p], b' ' | b'\t') {
                p += 1;
            }
            if p < s.len() && s[p] == b'#' {
                p = line_end(p);
            }
            let next = if p < s.len() && matches!(s[p], b'\n' | b'\r') {
                after_break(p)
            } else {
                NONE
            };
            self.tail = (self.last_end, next, self.last_end);
        }
        let (_, mut next, mut end) = self.tail;
        while next < s.len() {
            let mut p = next;
            while p < s.len() && matches!(s[p], b' ' | b'\t') {
                p += 1;
            }
            if p == s.len() {
                break;
            }
            match s[p] {
                b'\n' | b'\r' => next = after_break(p),
                b'#' if p - next > col => {
                    end = line_end(p);
                    next = if end < s.len() {
                        after_break(end)
                    } else {
                        NONE
                    };
                }
                _ => break,
            }
        }
        self.tail = (self.last_end, next, end);
        end
    }

    fn close_all(&mut self) {
        while !self.open.is_empty() {
            self.close();
        }
    }

    /// Records a matching token of the innermost open member, and marks
    /// the member that the scope selects.
    fn hit(&mut self, span: Range<usize>) {
        // Each node is in a member: at least the root node is open.
        let Some(own) = self.open.len().checked_sub(1) else {
            return;
        };
        self.hits.push(span);
        // Index 0 is the root node, not a container: the top-level members
        // are at index 1.
        let target = match self.query.scope {
            _ if own == 0 => 0,
            Scope::Own => own,
            Scope::Parent(n) => own.saturating_sub(n as usize).max(1),
            Scope::Top => 1,
        };
        self.open[target].selected = true;
    }
}

struct Parser<'a, 'q, E> {
    sc: Scanner<'a>,
    input: &'a [u8],
    /// The length of the valid prefix of the input: UTF-8 with only the
    /// characters that YAML allows (`usize::MAX` if all of it is valid).
    valid: usize,
    /// The error message at `valid`.
    bad: &'static str,
    state: State,
    states: Vec<State>,
    sel: Selector<'a, 'q, E>,
    /// The tag handles of the `%TAG` directives of this document.
    handles: HashSet<&'a [u8]>,
    /// The anchor names of this document, for the check of aliases.
    anchors: HashSet<&'a [u8]>,
}

impl<'a, E: Events<'a>> Parser<'a, '_, E> {
    /// The error of the parse: the first of the parser error `e` and the
    /// scanner error that came after the queued tokens (if the parser has
    /// not reached it).
    fn cause(&self, e: Error) -> Error {
        let pending = match self.sc.pending_error() {
            Some(p) if p.offset <= self.valid => p,
            Some(_) => Error {
                offset: self.valid,
                msg: self.bad,
                quoted_eof: false,
            },
            None => return e,
        };
        if e.offset < pending.offset {
            e
        } else {
            pending
        }
    }

    fn run(&mut self) -> Result<()> {
        loop {
            if self.sel.ev.pause() {
                return Ok(());
            }
            match self.state {
                State::End => return Ok(()),
                State::ImplicitDocumentStart => self.document_start(true)?,
                State::DocumentStart => self.document_start(false)?,
                State::DocumentContent => self.document_content()?,
                State::DocumentEnd => self.document_end()?,
                State::BlockNode => self.parse_node(true, false, Role::Root)?,
                State::BlockMappingFirstKey => self.block_mapping_key(true)?,
                State::BlockMappingKey => self.block_mapping_key(false)?,
                State::BlockMappingValue => self.block_mapping_value()?,
                State::BlockSequenceFirstEntry => self.block_sequence_entry(true)?,
                State::BlockSequenceEntry => self.block_sequence_entry(false)?,
                State::IndentlessSequenceFirstEntry => self.indentless_sequence_entry(true)?,
                State::IndentlessSequenceEntry => self.indentless_sequence_entry(false)?,
                State::FlowSequenceFirstEntry => self.flow_sequence_entry(true)?,
                State::FlowSequenceEntry => self.flow_sequence_entry(false)?,
                State::FlowSequenceEntryMappingKey => self.flow_sequence_entry_mapping_key()?,
                State::FlowSequenceEntryMappingValue => self.flow_sequence_entry_mapping_value()?,
                // The pair ends; the next entry closes the item.
                State::FlowSequenceEntryMappingEnd => {
                    self.sel.close();
                    self.sel.ev.collection_end(self.sel.last_end);
                    self.state = State::FlowSequenceEntry;
                }
                State::FlowMappingFirstKey => self.flow_mapping_key(true)?,
                State::FlowMappingKey => self.flow_mapping_key(false)?,
                State::FlowMappingValue => self.flow_mapping_value(false)?,
                State::FlowMappingEmptyValue => self.flow_mapping_value(true)?,
            }
        }
    }

    fn pop_state(&mut self) {
        self.state = self.states.pop().unwrap_or(State::End);
    }

    /// The next token. A token that goes past the first byte that is not
    /// UTF-8 is an error at that byte.
    fn peek(&mut self) -> Result<Token> {
        match self.sc.peek() {
            Ok(t) if t.end <= self.valid => Ok(t),
            Err(e) if e.offset <= self.valid => Err(e),
            _ => err(self.valid, self.bad),
        }
    }

    /// Takes the token `t` that [`Self::peek`] gave.
    fn take(&mut self, t: Token) {
        self.sc.skip();
        let ends_member = match t.kind {
            Kind::Key => t.end > t.start,
            Kind::Plain
            | Kind::Single
            | Kind::Double
            | Kind::Block
            | Kind::Alias
            | Kind::Anchor
            | Kind::Tag
            | Kind::FlowSeqStart
            | Kind::FlowSeqEnd
            | Kind::FlowMapStart
            | Kind::FlowMapEnd
            | Kind::BlockEntry
            | Kind::Value => true,
            _ => false,
        };
        if ends_member {
            self.sel.last_end = t.end;
        }
    }

    fn document_start(&mut self, implicit: bool) -> Result<()> {
        let mut t = self.peek()?;
        while matches!(t.kind, Kind::DocEnd | Kind::Bom) {
            self.take(t);
            t = self.peek()?;
        }
        match t.kind {
            Kind::StreamEnd => {
                self.take(t);
                self.state = State::End;
            }
            Kind::Directive | Kind::DocStart => self.explicit_document_start()?,
            _ if implicit => {
                self.handles.clear();
                self.anchors.clear();
                self.sel.ev.document_start();
                self.states.push(State::DocumentEnd);
                self.state = State::BlockNode;
            }
            _ => self.explicit_document_start()?,
        }
        Ok(())
    }

    fn explicit_document_start(&mut self) -> Result<()> {
        let mut version = false;
        self.handles.clear();
        self.anchors.clear();
        self.sel.ev.document_start();
        let mut t = self.peek()?;
        while t.kind == Kind::Directive {
            let mut words = self.input[t.start..t.end]
                .split(|b| b.is_ascii_whitespace())
                .filter(|w| !w.is_empty());
            if t.simple {
                if version {
                    return err(t.start, "a second %YAML directive");
                }
                version = true;
            } else if words.next() == Some(b"%TAG")
                && let Some(handle) = words.next()
            {
                if !self.handles.insert(handle) {
                    return err(t.start, "a second %TAG directive for one handle");
                }
                self.sel
                    .ev
                    .tag_directive(handle, words.next().unwrap_or_default());
            }
            self.take(t);
            t = self.peek()?;
        }
        if t.kind != Kind::DocStart {
            return err(t.start, "expected a document start '---'");
        }
        self.take(t);
        self.states.push(State::DocumentEnd);
        self.state = State::DocumentContent;
        Ok(())
    }

    fn document_content(&mut self) -> Result<()> {
        let t = self.peek()?;
        if matches!(
            t.kind,
            Kind::Directive | Kind::DocStart | Kind::DocEnd | Kind::Bom | Kind::StreamEnd
        ) {
            self.pop_state();
            Ok(())
        } else {
            self.parse_node(true, false, Role::Root)
        }
    }

    fn document_end(&mut self) -> Result<()> {
        self.sel.close_all();
        let mut t = self.peek()?;
        if t.kind == Kind::Bom {
            let bom = t.start;
            while t.kind == Kind::Bom {
                self.take(t);
                t = self.peek()?;
            }
            if !matches!(t.kind, Kind::DocStart | Kind::DocEnd | Kind::StreamEnd) {
                return err(bom, "a byte order mark inside a document");
            }
        }
        if t.kind == Kind::DocEnd {
            self.sel.ev.document_end(true);
            self.take(t);
            self.state = State::ImplicitDocumentStart;
            return Ok(());
        }
        match t.kind {
            Kind::DocStart | Kind::StreamEnd => self.sel.ev.document_end(t.kind == Kind::DocStart),
            Kind::Directive => return err(t.start, "a directive needs '...' before it"),
            _ => return err(t.start, "expected a document start '---'"),
        }
        self.state = State::DocumentStart;
        Ok(())
    }

    fn parse_node(&mut self, block: bool, indentless: bool, role: Role) -> Result<()> {
        let mut t = self.peek()?;
        if role == Role::Root {
            self.sel.open(t.start);
        }
        if t.kind == Kind::Alias {
            self.root_starts_at(role, t.start);
            if !self.anchors.contains(&self.input[t.start + 1..t.end]) {
                return err(t.start, "an alias to an undefined anchor");
            }
            self.pop_state();
            self.take(t);
            self.scalar(role, t);
            let input = self.input;
            self.sel
                .ev
                .alias(role, &input[t.start + 1..t.end], t.start..t.end);
            return Ok(());
        }
        let mut props = Props::default();
        if let first @ (Kind::Anchor | Kind::Tag) = t.kind {
            self.property(t, &mut props)?;
            t = self.peek()?;
            let second = if first == Kind::Anchor {
                Kind::Tag
            } else {
                Kind::Anchor
            };
            if t.kind == second {
                self.property(t, &mut props)?;
                t = self.peek()?;
            }
        }
        let collection = |p: &mut Self, map: bool, state: State| {
            p.sel.ev.collection_start(role, map, props, t.start);
            p.state = state;
        };
        match t.kind {
            Kind::BlockEntry if indentless => {
                collection(self, false, State::IndentlessSequenceFirstEntry);
            }
            Kind::Plain | Kind::Single | Kind::Double | Kind::Block => {
                self.root_starts_at(role, t.start);
                self.pop_state();
                self.take(t);
                self.scalar(role, t);
                let input = self.input;
                self.sel
                    .ev
                    .scalar(role, props, ScalarRef { input, token: t });
            }
            Kind::FlowSeqStart => collection(self, false, State::FlowSequenceFirstEntry),
            Kind::FlowMapStart => collection(self, true, State::FlowMappingFirstKey),
            Kind::BlockSeqStart if block => {
                collection(self, false, State::BlockSequenceFirstEntry);
            }
            Kind::BlockMapStart if block => collection(self, true, State::BlockMappingFirstKey),
            // An empty node with an anchor or a tag.
            _ if props.anchor.is_some() || props.tag.is_some() => {
                self.pop_state();
                self.empty_with(role, props);
            }
            _ => return err(t.start, "expected a node"),
        }
        Ok(())
    }

    /// Takes an anchor or a tag. A named tag handle (`!name!`) must have a
    /// `%TAG` directive.
    fn property(&mut self, t: Token, props: &mut Props<'a>) -> Result<()> {
        let input = self.input;
        if t.kind == Kind::Anchor {
            self.anchors.insert(&input[t.start + 1..t.end]);
            props.anchor = Some(&input[t.start + 1..t.end]);
        } else {
            let text = &input[t.start..t.end];
            props.tag = Some(text);
            if let Some(i) = text[1..].iter().position(|&b| b == b'!')
                && i > 0
                && !text.starts_with(b"!<")
                && !self.handles.contains(&text[..i + 2])
            {
                return err(t.start, "a tag handle without a %TAG directive");
            }
        }
        self.take(t);
        Ok(())
    }

    /// A root scalar is the scalar token only, without its anchor and tag.
    fn root_starts_at(&mut self, role: Role, start: usize) {
        if role == Role::Root
            && let Some(m) = self.sel.open.last_mut()
        {
            m.start = start;
        }
    }

    /// Tests an empty node as the empty string. Its hit has zero width and
    /// is after the last token taken (or at the start of the member, if the
    /// member starts with the empty node). An empty document is not tested.
    fn empty(&mut self, role: Role) {
        self.empty_with(role, Props::default());
    }

    fn empty_with(&mut self, role: Role, props: Props<'a>) {
        let start = self.sel.open.last().map_or(0, |m| m.start);
        let at = self.sel.last_end.max(start);
        self.sel.ev.empty(role, props, at);
        let q = &self.sel.query;
        if role == Role::Root || !(if role == Role::Key { q.keys } else { q.values }) {
            return;
        }
        if (q.is_match)(b"") {
            self.sel.hit(at..at);
        }
    }

    /// Tests a scalar or an alias token.
    fn scalar(&mut self, role: Role, t: Token) {
        let q = &self.sel.query;
        if !(if role == Role::Key { q.keys } else { q.values }) {
            return;
        }
        let is_match = q.is_match;
        if is_match(decode(self.input, t, &mut self.sel.buf)) {
            self.sel.hit(t.start..t.end);
        }
    }

    fn block_mapping_key(&mut self, first: bool) -> Result<()> {
        if first {
            let t = self.peek()?;
            self.take(t);
        } else {
            self.sel.close();
        }
        let t = self.peek()?;
        match t.kind {
            Kind::Key => {
                self.sel.open_at(lead_or_start(&t), t.start - t.line_start);
                self.take(t);
                let n = self.peek()?;
                if matches!(n.kind, Kind::Key | Kind::Value | Kind::BlockEnd) {
                    self.empty(Role::Key);
                    self.state = State::BlockMappingValue;
                } else {
                    self.states.push(State::BlockMappingValue);
                    self.parse_node(true, true, Role::Key)?;
                }
            }
            Kind::Value => {
                self.sel.open_at(t.start, t.start - t.line_start);
                self.empty(Role::Key);
                self.state = State::BlockMappingValue;
            }
            Kind::BlockEnd => {
                self.take(t);
                self.sel.ev.collection_end(self.sel.last_end);
                self.pop_state();
            }
            _ => return err(t.start, "expected a mapping key"),
        }
        Ok(())
    }

    fn block_mapping_value(&mut self) -> Result<()> {
        let t = self.peek()?;
        self.state = State::BlockMappingKey;
        if t.kind == Kind::Value {
            self.take(t);
            let n = self.peek()?;
            if !matches!(n.kind, Kind::Key | Kind::Value | Kind::BlockEnd) {
                self.states.push(State::BlockMappingKey);
                return self.parse_node(true, true, Role::Value);
            }
        }
        self.empty(Role::Value);
        Ok(())
    }

    fn block_sequence_entry(&mut self, first: bool) -> Result<()> {
        if first {
            let t = self.peek()?;
            self.take(t);
        } else {
            self.sel.close();
        }
        let t = self.peek()?;
        match t.kind {
            Kind::BlockEnd => {
                self.take(t);
                self.sel.ev.collection_end(self.sel.last_end);
                self.pop_state();
            }
            Kind::BlockEntry => {
                self.sel.open_at(lead_or_start(&t), t.start - t.line_start);
                self.take(t);
                let n = self.peek()?;
                self.state = State::BlockSequenceEntry;
                if matches!(n.kind, Kind::BlockEntry | Kind::BlockEnd) {
                    self.empty(Role::Item);
                } else {
                    self.states.push(State::BlockSequenceEntry);
                    self.parse_node(true, false, Role::Item)?;
                }
            }
            _ => return err(t.start, "expected '-' of a sequence entry"),
        }
        Ok(())
    }

    fn indentless_sequence_entry(&mut self, first: bool) -> Result<()> {
        if !first {
            self.sel.close();
        }
        let t = self.peek()?;
        if t.kind != Kind::BlockEntry {
            self.sel.ev.collection_end(self.sel.last_end);
            self.pop_state();
            return Ok(());
        }
        self.sel.open_at(lead_or_start(&t), t.start - t.line_start);
        self.take(t);
        let n = self.peek()?;
        self.state = State::IndentlessSequenceEntry;
        if matches!(
            n.kind,
            Kind::BlockEntry | Kind::Key | Kind::Value | Kind::BlockEnd
        ) {
            self.empty(Role::Item);
        } else {
            self.states.push(State::IndentlessSequenceEntry);
            self.parse_node(true, false, Role::Item)?;
        }
        Ok(())
    }

    fn flow_sequence_entry(&mut self, first: bool) -> Result<()> {
        if first {
            let t = self.peek()?;
            self.take(t);
        } else {
            self.sel.close();
        }
        let mut t = self.peek()?;
        if !first && t.kind != Kind::FlowSeqEnd {
            if t.kind != Kind::FlowEntry {
                return err(t.start, "expected ',' or ']'");
            }
            self.take(t);
            t = self.peek()?;
        }
        match t.kind {
            Kind::FlowSeqEnd => {
                self.take(t);
                self.sel.ev.collection_end(self.sel.last_end);
                self.pop_state();
            }
            // A single-pair mapping as an item: `[a: 1]`. The pair is a
            // member inside the item, with the same range.
            Kind::Key | Kind::Value => {
                self.sel.open(t.start);
                let props = Props::default();
                self.sel
                    .ev
                    .collection_start(Role::Item, true, props, t.start);
                self.sel.open(t.start);
                if t.kind == Kind::Key {
                    self.take(t);
                }
                self.state = State::FlowSequenceEntryMappingKey;
            }
            _ => {
                self.sel.open(t.start);
                self.states.push(State::FlowSequenceEntry);
                self.parse_node(false, false, Role::Item)?;
            }
        }
        Ok(())
    }

    fn flow_sequence_entry_mapping_key(&mut self) -> Result<()> {
        let t = self.peek()?;
        if matches!(t.kind, Kind::Value | Kind::FlowEntry | Kind::FlowSeqEnd) {
            self.empty(Role::Key);
            self.state = State::FlowSequenceEntryMappingValue;
            Ok(())
        } else {
            self.states.push(State::FlowSequenceEntryMappingValue);
            self.parse_node(false, false, Role::Key)
        }
    }

    fn flow_sequence_entry_mapping_value(&mut self) -> Result<()> {
        let t = self.peek()?;
        self.state = State::FlowSequenceEntryMappingEnd;
        if t.kind == Kind::Value {
            self.take(t);
            let n = self.peek()?;
            if !matches!(n.kind, Kind::FlowEntry | Kind::FlowSeqEnd) {
                self.states.push(State::FlowSequenceEntryMappingEnd);
                return self.parse_node(false, false, Role::Value);
            }
        }
        self.empty(Role::Value);
        Ok(())
    }

    fn flow_mapping_key(&mut self, first: bool) -> Result<()> {
        if first {
            let t = self.peek()?;
            self.take(t);
        } else {
            self.sel.close();
        }
        let mut t = self.peek()?;
        if t.kind != Kind::FlowMapEnd {
            if !first {
                if t.kind != Kind::FlowEntry {
                    return err(t.start, "expected ',' or '}'");
                }
                self.take(t);
                t = self.peek()?;
            }
            match t.kind {
                Kind::Key => {
                    self.sel.open(t.start);
                    self.take(t);
                    let n = self.peek()?;
                    if matches!(n.kind, Kind::Value | Kind::FlowEntry | Kind::FlowMapEnd) {
                        self.empty(Role::Key);
                        self.state = State::FlowMappingValue;
                    } else {
                        self.states.push(State::FlowMappingValue);
                        self.parse_node(false, false, Role::Key)?;
                    }
                    return Ok(());
                }
                Kind::Value => {
                    self.sel.open(t.start);
                    self.empty(Role::Key);
                    self.state = State::FlowMappingValue;
                    return Ok(());
                }
                Kind::FlowMapEnd => {}
                _ => {
                    self.sel.open(t.start);
                    self.states.push(State::FlowMappingEmptyValue);
                    return self.parse_node(false, false, Role::Key);
                }
            }
        }
        self.take(t);
        self.sel.ev.collection_end(self.sel.last_end);
        self.pop_state();
        Ok(())
    }

    fn flow_mapping_value(&mut self, empty: bool) -> Result<()> {
        self.state = State::FlowMappingKey;
        if !empty {
            let t = self.peek()?;
            if t.kind == Kind::Value {
                self.take(t);
                let n = self.peek()?;
                if !matches!(n.kind, Kind::FlowEntry | Kind::FlowMapEnd) {
                    self.states.push(State::FlowMappingKey);
                    return self.parse_node(false, false, Role::Value);
                }
            }
        }
        self.empty(Role::Value);
        Ok(())
    }
}

/// The offset of the first character that YAML does not allow (YAML 1.2,
/// production 1 `c-printable`) in UTF-8 text. Most text has none of the
/// bytes that can start one, so the blocks are checked without branches
/// first.
fn first_prohibited(s: &[u8]) -> Option<usize> {
    const BLOCK: usize = 64;
    // A C0 control other than tab and line breaks, DEL, and the first byte
    // of a C1 control (U+0080 to U+009F) or of U+FFFE and U+FFFF.
    let maybe = |b: u8| {
        (b < 0x20 && b != b'\t' && b != b'\n' && b != b'\r')
            | (b == 0x7F)
            | (b == 0xC2)
            | (b == 0xEF)
    };
    let bad = |i: usize| match s[i] {
        0xC2 => matches!(s.get(i + 1), Some(&c) if (0x80..=0x9F).contains(&c) && c != 0x85),
        0xEF => s.get(i + 1) == Some(&0xBF) && matches!(s.get(i + 2), Some(0xBE | 0xBF)),
        b => maybe(b),
    };
    let mut from = 0;
    for block in s.chunks(BLOCK) {
        if block.iter().fold(false, |a, &b| a | maybe(b))
            && let Some(i) = (from..from + block.len()).find(|&i| bad(i))
        {
            return Some(i);
        }
        from += block.len();
    }
    None
}

fn lead_or_start(t: &Token) -> usize {
    if t.lead == NONE { t.start } else { t.lead }
}

/// The text of a scalar or alias token for the matcher.
fn decode<'b>(input: &'b [u8], t: Token, buf: &'b mut Vec<u8>) -> &'b [u8] {
    match t.kind {
        Kind::Plain if !t.simple => {
            buf.clear();
            scalar::fold_plain(&input[t.start..t.end], buf);
            buf
        }
        Kind::Single | Kind::Double if t.simple => &input[t.start + 1..t.end - 1],
        Kind::Single | Kind::Double | Kind::Block => {
            buf.clear();
            let mut c = Cursor::new(input, t.start, t.line_start);
            // The scanner has checked the scalar: this cannot fail.
            let _ = if t.kind == Kind::Block {
                scalar::block(&mut c, t.indent, Some(buf)).map(|_| ())
            } else {
                scalar::quoted(&mut c, t.indent, t.kind == Kind::Single, Some(buf)).map(|_| ())
            };
            buf
        }
        _ => &input[t.start..t.end],
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
pub(crate) mod tests {
    use super::*;

    /// The cases of the YAML test suite: id, "is an error", input. The
    /// corpus is in the repository, not in the published crate: without
    /// it, the cases are none.
    pub(crate) fn suite() -> Vec<(String, bool, Vec<u8>)> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/yaml-test-suite.txt"
        );
        let Ok(data) = std::fs::read(path) else {
            eprintln!("{path} is not here: the suite cases are skipped");
            return Vec::new();
        };
        // No input has a CR: undo a CRLF conversion of the checkout.
        let text = String::from_utf8_lossy(&data).replace("\r\n", "\n");
        let mut rest = text.as_str();
        let mut cases = Vec::new();
        while let Some((line, after)) = rest.split_once('\n') {
            rest = after;
            let Some(head) = line.strip_prefix("=== ") else {
                continue;
            };
            let words: Vec<&str> = head.split(' ').collect();
            let len: usize = words[2].parse().unwrap();
            cases.push((
                words[0].to_string(),
                words[1] == "error",
                rest.as_bytes()[..len].to_vec(),
            ));
            rest = &rest[len + 1..];
        }
        cases
    }

    fn run(input: &str, pattern: &str, keys: bool, values: bool, scope: Scope) -> Selection {
        let is_match = |b: &[u8]| b == pattern.as_bytes();
        let q = Query {
            is_match: &is_match,
            keys,
            values,
            scope,
        };
        let s = select(input.as_bytes(), &q);
        s.check(input.len()).unwrap();
        s
    }

    /// The selected member texts for an exact match on keys and values.
    fn texts<'a>(input: &'a str, pattern: &str, scope: Scope) -> Vec<&'a str> {
        let s = run(input, pattern, true, true, scope);
        assert_eq!(s.error, None, "{input:?}");
        s.members.iter().map(|r| &input[r.clone()]).collect()
    }

    #[test]
    fn block_mapping_members() {
        let doc = "a: 1\nb:\n  c: x\n  d: [1, 2]\ne: end\n";
        assert_eq!(texts(doc, "a", Scope::Own), ["a: 1"]);
        assert_eq!(texts(doc, "x", Scope::Own), ["c: x"]);
        assert_eq!(texts(doc, "b", Scope::Own), ["b:\n  c: x\n  d: [1, 2]"]);
        assert_eq!(texts(doc, "2", Scope::Own), ["2"]);
        assert_eq!(texts(doc, "2", Scope::Parent(1)), ["d: [1, 2]"]);
        assert_eq!(
            texts(doc, "2", Scope::Parent(2)),
            ["b:\n  c: x\n  d: [1, 2]"]
        );
        assert_eq!(
            texts(doc, "2", Scope::Parent(9)),
            ["b:\n  c: x\n  d: [1, 2]"]
        );
        assert_eq!(texts(doc, "2", Scope::Top), ["b:\n  c: x\n  d: [1, 2]"]);
        assert_eq!(texts(doc, "a", Scope::Parent(1)), ["a: 1"]);
        assert_eq!(texts(doc, "end", Scope::Top), ["e: end"]);
    }

    #[test]
    fn sequences() {
        let doc = "- name: one\n  v: 1\n- two\n-\n- [x, y: z]\n";
        assert_eq!(texts(doc, "one", Scope::Own), ["name: one"]);
        assert_eq!(texts(doc, "one", Scope::Parent(1)), ["- name: one\n  v: 1"]);
        assert_eq!(texts(doc, "two", Scope::Own), ["- two"]);
        assert_eq!(texts(doc, "x", Scope::Own), ["x"]);
        assert_eq!(texts(doc, "z", Scope::Own), ["y: z"]);
        assert_eq!(texts(doc, "z", Scope::Parent(1)), ["y: z"]);
        assert_eq!(texts(doc, "z", Scope::Parent(2)), ["- [x, y: z]"]);
        assert_eq!(texts("a: [b: c]", "c", Scope::Parent(1)), ["b: c"]);
        assert_eq!(texts("a: [b: c]", "c", Scope::Parent(2)), ["a: [b: c]"]);
        assert_eq!(texts(doc, "z", Scope::Top), ["- [x, y: z]"]);
    }

    #[test]
    fn indentless_sequence_in_mapping() {
        let doc = "k:\n- a\n- b\nz: 1\n";
        assert_eq!(texts(doc, "b", Scope::Own), ["- b"]);
        assert_eq!(texts(doc, "b", Scope::Parent(1)), ["k:\n- a\n- b"]);
    }

    #[test]
    fn leading_comments() {
        let doc = "# top\na: 1\n\n# not b\n\n  # other column\n# about b\n# more\nb:\n  # about c\n  c: 2  # trailing\n  # after c\nd: 3\n";
        assert_eq!(texts(doc, "a", Scope::Own), ["# top\na: 1"]);
        assert_eq!(
            texts(doc, "b", Scope::Own),
            ["# about b\n# more\nb:\n  # about c\n  c: 2  # trailing\n  # after c"]
        );
        assert_eq!(texts(doc, "c", Scope::Own), ["# about c\n  c: 2"]);
        assert_eq!(texts(doc, "d", Scope::Own), ["d: 3"]);
        let seq = "# first\n- a\n  # inner\n- b\n";
        assert_eq!(texts(seq, "a", Scope::Own), ["# first\n- a\n  # inner"]);
        assert_eq!(texts(seq, "b", Scope::Own), ["- b"]);
        assert_eq!(texts("  # c\n- k: v\n", "k", Scope::Own), ["k: v"]);
    }

    #[test]
    fn scalars_are_decoded() {
        let doc = "\"q\\tx\": 'it''s'\nplain: a\n  b\nlit: |\n  l1\n  l2\n\nfold: >-\n  f1\n  f2\nnext: 1\n";
        assert_eq!(texts(doc, "q\tx", Scope::Own), ["\"q\\tx\": 'it''s'"]);
        assert_eq!(texts(doc, "it's", Scope::Own), ["\"q\\tx\": 'it''s'"]);
        assert_eq!(texts(doc, "a b", Scope::Own), ["plain: a\n  b"]);
        assert_eq!(texts(doc, "l1\nl2\n", Scope::Own), ["lit: |\n  l1\n  l2"]);
        assert_eq!(texts(doc, "f1 f2", Scope::Own), ["fold: >-\n  f1\n  f2"]);
    }

    #[test]
    fn properties_aliases_and_root_scalars() {
        let doc = "base: &b {x: 1}\nuse:\n  <<: *b\n  t: !!str 5\n";
        assert_eq!(texts(doc, "*b", Scope::Own), ["<<: *b"]);
        assert_eq!(texts(doc, "5", Scope::Own), ["t: !!str 5"]);
        assert_eq!(texts(doc, "x", Scope::Parent(1)), ["base: &b {x: 1}"]);
        assert_eq!(texts(doc, "b", Scope::Own), Vec::<&str>::new());
        assert_eq!(
            texts("--- !t &a  just text\n", "just text", Scope::Top),
            ["just text"]
        );
        assert_eq!(
            texts("a: 1\n---\nb: 2\n...\n--- x\n", "x", Scope::Own),
            ["x"]
        );
        assert_eq!(texts("a: 1\n---\nb: 2\n", "b", Scope::Own), ["b: 2"]);
    }

    #[test]
    fn keys_and_values_flags() {
        let doc = "a: a\n";
        assert_eq!(run(doc, "a", true, false, Scope::Own).hits, [0..1]);
        assert_eq!(run(doc, "a", false, true, Scope::Own).hits, [3..4]);
        let both = run(doc, "a", true, true, Scope::Own);
        assert_eq!((both.members, both.hits), (vec![0..4], vec![0..1, 3..4]));
    }

    #[test]
    fn nested_selections_merge() {
        let doc = "a:\n  b: a\n  c: 1\n";
        let s = run(doc, "a", true, true, Scope::Own);
        assert_eq!(s.members, [0..16]);
        assert_eq!(s.hits, [0..1, 8..9]);
    }

    #[test]
    fn crlf_bom_and_non_ascii() {
        let doc = "\u{feff}ключ: значение\r\nb:\r\n  - é\r\n";
        assert_eq!(texts(doc, "значение", Scope::Own), ["ключ: значение"]);
        assert_eq!(texts(doc, "é", Scope::Parent(1)), ["b:\r\n  - é"]);
    }

    #[test]
    fn errors_keep_finished_members() {
        let doc = "a: 1\nb: [2\nc: 3\n";
        let s = run(doc, "1", true, true, Scope::Own);
        assert_eq!(s.members, [0..4]);
        assert!(s.error.is_some());
        let s = run("a: 1\nb: \"x\n", "x", true, true, Scope::Own);
        assert!(s.members.is_empty() && s.hits.is_empty() && s.error.is_some());
        let s = run("a: 1\n  b: 2\n", "a", true, true, Scope::Own);
        assert!(s.error.is_some());
    }

    /// Astra M3: a parse of the rest of a stream after an error takes the
    /// validity of the first check (it does not check the rest again).
    #[test]
    fn the_rest_of_a_stream_is_not_checked_again() {
        let query = Query {
            is_match: &never,
            keys: true,
            values: true,
            scope: Scope::Own,
        };
        let input = b"a: 1\n---\nb: \x01\n";
        let validity = Validity::of(input);
        assert_eq!(select(input, &query).error.unwrap().offset, 12);
        let rest = &input[5..];
        let s = select_valid(rest, &query, validity.after(5));
        assert_eq!(s.error.unwrap().offset, 7);
        // The given validity is used: a byte that it calls invalid is an
        // error, also where the bytes are valid.
        let fake = Validity::of(b"ab\xff").after(0);
        let s = select_valid(b"abc: 1\n", &query, fake);
        assert_eq!(
            s.error.unwrap(),
            FormatError {
                offset: 2,
                message: "invalid UTF-8".into()
            }
        );
        assert_eq!(Validity::of(b"ok").after(1000), Validity::of(b"ok"));
    }
}
