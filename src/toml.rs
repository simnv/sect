//! Byte-range selection over TOML 1.1 syntax.
//!
//! Matching normalizes source CRLF in multiline strings to LF. Source spans
//! retain the original bytes. Space includes the nesting stacks, results,
//! requested path prefixes and the largest token that needs decoding.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::iter::Peekable;
use std::ops::Range;

use toml_parser::decoder::{Encoding, ScalarKind, StringBuilder};
use toml_parser::lexer::{Lexer, Token, TokenKind};
use toml_parser::parser::{Event, parse_simple_key, parse_value};
use toml_parser::{ParseError, Source, Span};

use crate::format::{FormatError, Query, Scope, Selection};

/// Selects key/value pairs, array items and table sections.
pub fn select(input: &[u8], query: &Query<'_>) -> Selection {
    let (text, invalid_utf8) = match std::str::from_utf8(input) {
        Ok(text) => (text, false),
        Err(error) => {
            let prefix = &input[..error.valid_up_to()];
            (
                std::str::from_utf8(prefix).expect("valid UTF-8 prefix"),
                true,
            )
        }
    };
    let source = Source::new(text);
    let mut parser = Parser {
        source,
        cursor: Cursor::new(source),
        invalid_utf8,
        query,
        groups: TableGroups::default(),
        section: Section::default(),
        root_prefix: None,
        value_end: 0,
        completed_end: 0,
        header_end: 0,
        members: Vec::new(),
        collections: Vec::new(),
        result: Selection::default(),
    };
    if let Err(mut error) = parser.document() {
        if invalid_utf8 && error.offset == text.len() {
            error = error_at(error.offset, "invalid UTF-8 in TOML input");
        }
        parser.result.error = Some(error);
    }
    let mut result = parser.result;

    if !parser.groups.is_empty() {
        parser.groups.expand(
            source,
            parser.completed_end,
            parser.header_end,
            &mut result.members,
        );
        result
            .members
            .sort_unstable_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
        let mut end = 0;
        result.members.retain(|span| {
            if span.start < end {
                return false;
            }
            end = span.end;
            true
        });
    }
    if let Some(error) = &result.error {
        result.members.retain(|span| span.end <= error.offset);
    }

    let mut members = result.members.iter().peekable();
    result.hits.retain(|hit| {
        while members.peek().is_some_and(|member| member.end < hit.end) {
            members.next();
        }
        members
            .peek()
            .is_some_and(|member| member.start <= hit.start)
    });
    result
}

struct Member {
    start: usize,
    previous_members: usize,
    selected: bool,
    table_depth: Option<usize>,
}

struct Collection {
    close: TokenKind,
    needs_entry: bool,
}

#[derive(Default)]
struct Section<'i> {
    path: Vec<Cow<'i, str>>,
    start: usize,
    end: usize,
    requests: Vec<bool>,
}

#[derive(Default)]
struct Trivia {
    attached: Option<usize>,
    before_attached: Option<usize>,
    last_comment: Option<usize>,
}

impl Trivia {
    fn before_header(&self) -> Option<usize> {
        if self.attached.is_some() {
            self.before_attached
        } else {
            self.last_comment
        }
    }
}

// The upstream event parser takes a token slice and recurses into collections.
// Keep punctuation and collection state here so even one huge assignment
// needs only the current value's ancestors and a small scalar token buffer.
struct Parser<'i, 'q> {
    source: Source<'i>,
    cursor: Cursor<'i>,
    invalid_utf8: bool,
    query: &'q Query<'q>,
    groups: TableGroups<'i>,
    section: Section<'i>,
    root_prefix: Option<Cow<'i, str>>,
    value_end: usize,
    completed_end: usize,
    header_end: usize,
    members: Vec<Member>,
    collections: Vec<Collection>,
    result: Selection,
}

impl<'i> Parser<'i, '_> {
    fn document(&mut self) -> Result<(), FormatError> {
        loop {
            let trivia = self.cursor.trivia(true)?;
            let next = self.cursor.peek();
            match next.kind() {
                TokenKind::LeftSquareBracket => {
                    self.finish_section(trivia.before_header());
                    self.header(trivia.attached)?;
                }
                TokenKind::Eof => {
                    if self.invalid_utf8 {
                        return Err(error_at(next.span().start(), "invalid UTF-8 in TOML input"));
                    }
                    self.finish_section(trivia.last_comment);
                    return Ok(());
                }
                _ => {
                    self.root_prefix = None;
                    self.pair(trivia.attached)?;
                    self.collection_entries()?;
                    self.section.end = self.line_end(self.value_end)?;
                }
            }
        }
    }

    fn header(&mut self, leading: Option<usize>) -> Result<(), FormatError> {
        let open = self.cursor.take();
        let is_array = self.cursor.eat(TokenKind::LeftSquareBracket).is_some();
        let matched = self.key(true)?;
        let mut end = self.expect(TokenKind::RightSquareBracket)?.span().end();
        if is_array {
            end = self.expect(TokenKind::RightSquareBracket)?.span().end();
        }
        self.section.start = leading.unwrap_or(open.span().start());
        self.section.end = self.line_end(end)?;
        self.header_end = self.section.end;
        if is_array {
            self.groups
                .open_array(&self.section.path, self.section.start);
        }
        if matched {
            let depth = self.section.path.len();
            let target = match self.query.scope {
                Scope::Own => depth,
                Scope::Parent(n) => depth.saturating_sub(n as usize).max(1),
                Scope::Top => 1,
            };
            self.request_table(target);
        }
        Ok(())
    }

    fn finish_section(&mut self, last_comment: Option<usize>) {
        if self.section.path.is_empty() {
            return;
        }
        self.completed_end = last_comment.unwrap_or(self.section.end);
        self.section.path.clear();
        self.section.requests.clear();
    }

    fn pair(&mut self, leading: Option<usize>) -> Result<(), FormatError> {
        let token = self.cursor.peek();
        self.open_member(leading.unwrap_or(token.span().start()));
        if self.key(false)? {
            self.select_member();
        }
        self.expect(TokenKind::Equals)?;
        self.cursor.space();
        self.value()
    }

    fn key(&mut self, header: bool) -> Result<bool, FormatError> {
        let mut matched = false;
        let mut first_root_segment = !header
            && self.section.path.is_empty()
            && self.members.len() == 1
            && self.query.scope != Scope::Own;
        loop {
            self.cursor.space();
            let token = self.cursor.take();
            let (event, raw) = self.leaf(&[token], parse_simple_key)?;
            self.cursor.space();
            let dotted = self.cursor.eat(TokenKind::Dot).is_some();
            let mut decoded = Cow::Borrowed("");
            let mut error = None;
            if header || self.query.keys || (first_root_segment && dotted) {
                raw.decode_key(&mut decoded, &mut error);
            } else {
                raw.decode_key(&mut (), &mut error);
            }
            check_error(error, event.span().start())?;
            if self.query.keys {
                matched |= self.test(event.span(), decoded.as_bytes());
            }
            if header {
                self.section.path.push(decoded);
            } else if first_root_segment && dotted {
                self.root_prefix = Some(decoded);
            }
            first_root_segment = false;
            if !dotted {
                return Ok(matched);
            }
        }
    }

    fn value(&mut self) -> Result<(), FormatError> {
        let token = self.cursor.take();
        let close = match token.kind() {
            TokenKind::LeftSquareBracket => TokenKind::RightSquareBracket,
            TokenKind::LeftCurlyBracket => TokenKind::RightCurlyBracket,
            TokenKind::Atom
            | TokenKind::Dot
            | TokenKind::BasicString
            | TokenKind::LiteralString
            | TokenKind::MlBasicString
            | TokenKind::MlLiteralString => return self.scalar(token),
            _ => return Err(self.expected(token, "value")),
        };
        self.collections.push(Collection {
            close,
            needs_entry: true,
        });
        Ok(())
    }

    fn scalar(&mut self, first: Token) -> Result<(), FormatError> {
        // The longest unquoted scalar token sequence is a local date, a
        // space, a time, a dot and fractional seconds with optional offset.
        let mut tokens = [first; 5];
        let mut len = 1;
        if matches!(first.kind(), TokenKind::Dot | TokenKind::Atom) {
            loop {
                let next = self.cursor.peek();
                let count = match next.kind() {
                    TokenKind::Atom | TokenKind::Dot => 1,
                    TokenKind::Whitespace => {
                        self.cursor.take();
                        if self.cursor.peek().kind() != TokenKind::Atom {
                            break;
                        }
                        2
                    }
                    _ => break,
                };
                if len + count > tokens.len() {
                    return Err(error_at(next.span().start(), "invalid TOML scalar"));
                }
                if count == 2 {
                    tokens[len] = next;
                    len += 1;
                }
                tokens[len] = self.cursor.take();
                len += 1;
            }
            if self.invalid_utf8 && tokens[len - 1].span().end() == self.source.input().len() {
                return Err(error_at(
                    self.source.input().len(),
                    "invalid UTF-8 in TOML input",
                ));
            }
        }
        let (event, raw) = self.leaf(&tokens[..len], parse_value)?;
        let mut decoded = Cow::Borrowed("");
        let mut error = None;
        let kind = if let Some(encoding) = first.kind().encoding()
            && self.query.values
        {
            if matches!(
                encoding,
                Encoding::MlBasicString | Encoding::MlLiteralString
            ) && memchr::memchr(b'\r', raw.as_bytes()).is_some()
            {
                raw.decode_scalar(&mut NormalizeLines(&mut decoded), &mut error)
            } else {
                raw.decode_scalar(&mut decoded, &mut error)
            }
        } else {
            raw.decode_scalar(&mut (), &mut error)
        };
        check_error(error, event.span().start())?;
        if matches!(raw.as_bytes(), b"0x" | b"0b" | b"0o") {
            return Err(error_at(
                event.span().end(),
                "expected a digit after the integer prefix",
            ));
        }
        if kind == ScalarKind::DateTime {
            raw.as_str()
                .parse::<toml_datetime::Datetime>()
                .map_err(|_| error_at(event.span().start(), "invalid TOML date or time"))?;
        }
        let text = if kind == ScalarKind::String {
            decoded.as_bytes()
        } else {
            raw.as_bytes()
        };
        if self.query.values && self.test(event.span(), text) {
            self.select_member();
        }
        self.close_member(event.span().end());
        Ok(())
    }

    fn collection_entries(&mut self) -> Result<(), FormatError> {
        while !self.collections.is_empty() {
            let trivia = self.cursor.trivia(true)?;
            let token = self.cursor.peek();
            let collection = self.collections.last_mut().expect("open collection");
            let close = collection.close;
            if token.kind() == close {
                self.cursor.take();
                self.collections.pop();
                self.close_member(token.span().end());
            } else if collection.needs_entry {
                collection.needs_entry = false;
                if close == TokenKind::RightCurlyBracket {
                    self.pair(trivia.attached)?;
                } else {
                    self.open_member(token.span().start());
                    self.value()?;
                }
            } else if token.kind() == TokenKind::Comma {
                collection.needs_entry = true;
                self.cursor.take();
            } else {
                return Err(self.expected(token, "comma or closing delimiter"));
            }
        }
        Ok(())
    }

    fn leaf(
        &self,
        tokens: &[Token],
        parse: fn(
            &[Token],
            &mut dyn toml_parser::parser::EventReceiver,
            &mut dyn toml_parser::ErrorSink,
        ),
    ) -> Result<(Event, toml_parser::Raw<'i>), FormatError> {
        let start = tokens[0].span().start();
        let mut error = None;
        // The token window contains exactly one key segment or scalar.
        let mut event = None;
        parse(
            tokens,
            &mut |value| {
                event = Some(value);
            },
            &mut error,
        );
        check_error(error, start)?;
        let event = event.expect("parsed leaf has an event");
        let raw = self.source.get(event).expect("parser span came from input");
        Ok((event, raw))
    }

    fn line_end(&mut self, mut end: usize) -> Result<usize, FormatError> {
        self.cursor.space();
        if let Some(comment) = self.cursor.eat(TokenKind::Comment) {
            self.cursor.validate_trivia(comment)?;
            end = comment.span().end();
        }
        let token = self.cursor.peek();
        match token.kind() {
            TokenKind::Eof => Ok(end),
            TokenKind::Newline => {
                self.cursor.take();
                self.cursor.validate_trivia(token)?;
                Ok(end)
            }
            _ => Err(self.expected(token, "end of line")),
        }
    }

    fn expect(&mut self, kind: TokenKind) -> Result<Token, FormatError> {
        let token = self.cursor.take();
        if token.kind() == kind {
            Ok(token)
        } else {
            Err(self.expected(token, kind.description()))
        }
    }

    fn expected(&self, token: Token, description: &str) -> FormatError {
        let start = token.span().start();
        if token.kind() == TokenKind::Eof && self.invalid_utf8 {
            return error_at(start, "invalid UTF-8 in TOML input");
        }
        error_at(
            start,
            format!(
                "expected {description}, found {}",
                token.kind().description()
            ),
        )
    }

    fn open_member(&mut self, start: usize) {
        self.members.push(Member {
            start,
            previous_members: self.result.members.len(),
            selected: false,
            table_depth: None,
        });
    }

    fn close_member(&mut self, end: usize) {
        let member = self.members.pop().expect("open member");
        if member.selected {
            self.result.members.truncate(member.previous_members);
            self.result.members.push(member.start..end);
        }
        if let Some(depth) = member.table_depth {
            if self.section.path.is_empty() {
                let prefix = self
                    .root_prefix
                    .as_ref()
                    .expect("grouped pair has a dotted key");
                self.groups.remember(std::slice::from_ref(prefix), None);
            } else {
                self.request_table(depth);
            }
        }
        if self.members.is_empty() && self.section.path.is_empty() {
            self.completed_end = end;
        }
        self.value_end = end;
    }

    fn test(&mut self, span: Span, decoded: &[u8]) -> bool {
        let matched = (self.query.is_match)(decoded);
        if matched {
            self.result.hits.push(span.start()..span.end());
        }
        matched
    }

    fn select_member(&mut self) {
        let depth = self.members.len();
        let section_depth = self.section.path.len();
        match self.query.scope {
            Scope::Own => self.members[depth - 1].selected = true,
            Scope::Parent(n) => {
                let n = n as usize;
                if n < depth || (section_depth == 0 && self.root_prefix.is_none()) {
                    self.members[(depth - 1).saturating_sub(n)].selected = true;
                } else {
                    let parent = section_depth.saturating_sub(n - depth).max(1);
                    self.members[depth - 1].table_depth = Some(parent);
                }
            }
            Scope::Top if section_depth == 0 && self.root_prefix.is_none() => {
                self.members[0].selected = true;
            }
            Scope::Top => self.members[depth - 1].table_depth = Some(1),
        }
    }

    fn request_table(&mut self, depth: usize) {
        self.section.requests.resize(self.section.path.len(), false);
        let requested = &mut self.section.requests[depth - 1];
        if !*requested {
            *requested = true;
            self.groups
                .remember(&self.section.path[..depth], Some(self.section.start));
        }
    }
}

pub(crate) struct NormalizeLines<'a, 'i>(pub(crate) &'a mut Cow<'i, str>);

impl<'i> StringBuilder<'i> for NormalizeLines<'_, 'i> {
    fn clear(&mut self) {
        self.0.clear();
    }

    fn push_str(&mut self, text: &'i str) -> bool {
        // Raw fragments can contain CRLF. Escaped chars go through push_char.
        let mut lines = text.split("\r\n");
        let _ = self.0.push_str(lines.next().unwrap_or_default());
        for line in lines {
            let _ = self.0.push_char('\n');
            let _ = self.0.push_str(line);
        }
        true
    }

    fn push_char(&mut self, ch: char) -> bool {
        self.0.push_char(ch)
    }
}

struct Cursor<'i> {
    source: Source<'i>,
    tokens: Peekable<Lexer<'i>>,
}

impl<'i> Cursor<'i> {
    fn new(source: Source<'i>) -> Self {
        Self {
            source,
            tokens: source.lex().peekable(),
        }
    }

    fn peek(&mut self) -> Token {
        *self.tokens.peek().expect("lexer provides EOF")
    }

    fn take(&mut self) -> Token {
        let token = self.peek();
        if token.kind() != TokenKind::Eof {
            self.tokens.next();
        }
        token
    }

    fn eat(&mut self, kind: TokenKind) -> Option<Token> {
        (self.peek().kind() == kind).then(|| self.take())
    }

    fn space(&mut self) {
        self.eat(TokenKind::Whitespace);
    }

    fn trivia(&mut self, validate: bool) -> Result<Trivia, FormatError> {
        let mut trivia = Trivia::default();
        let mut full_line_comment = false;
        loop {
            self.space();
            let token = self.peek();
            match token.kind() {
                TokenKind::Comment => {
                    self.take();
                    if validate {
                        self.validate_trivia(token)?;
                    }
                    let start = token.span().start();
                    let before = &self.source.input().as_bytes()[..start];
                    let before = before.strip_prefix(b"\xef\xbb\xbf").unwrap_or(before);
                    full_line_comment = before
                        .iter()
                        .rev()
                        .find(|&&byte| !matches!(byte, b' ' | b'\t'))
                        .is_none_or(|&byte| byte == b'\n');
                    if full_line_comment && trivia.attached.is_none() {
                        trivia.attached = Some(start);
                        trivia.before_attached = trivia.last_comment;
                    }
                    trivia.last_comment = Some(token.span().end());
                }
                TokenKind::Newline => {
                    self.take();
                    if validate {
                        self.validate_trivia(token)?;
                    }
                    if !full_line_comment {
                        trivia.attached = None;
                    }
                    full_line_comment = false;
                }
                _ => return Ok(trivia),
            }
        }
    }

    fn validate_trivia(&self, token: Token) -> Result<(), FormatError> {
        let raw = self.source.get(token).expect("lexer span came from input");
        let mut error = None;
        match token.kind() {
            TokenKind::Comment => raw.decode_comment(&mut error),
            TokenKind::Newline => raw.decode_newline(&mut error),
            _ => unreachable!("only comments and newlines need validation"),
        }
        check_error(error, token.span().start())
    }

    fn replay_key(&mut self, path: &mut Vec<Cow<'i, str>>, header: bool) {
        loop {
            self.space();
            let token = self.take();
            self.space();
            let dotted = self.eat(TokenKind::Dot).is_some();
            if header || dotted {
                let raw = self.source.get(token).expect("validated key span");
                let mut key = Cow::Borrowed("");
                raw.decode_key(&mut key, &mut ());
                path.push(key);
            }
            if !dotted {
                break;
            }
        }
    }

    fn replay_line(&mut self, mut value_end: usize) -> (usize, usize) {
        let mut depth = 0;
        let mut line_end = value_end;
        loop {
            let token = self.take();
            match token.kind() {
                TokenKind::Eof => break,
                TokenKind::Newline if depth == 0 => break,
                TokenKind::Comment if depth == 0 => {
                    line_end = token.span().end();
                    continue;
                }
                TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment => continue,
                TokenKind::LeftSquareBracket | TokenKind::LeftCurlyBracket => depth += 1,
                TokenKind::RightSquareBracket | TokenKind::RightCurlyBracket => depth -= 1,
                _ => {}
            }
            value_end = token.span().end();
            line_end = value_end;
        }
        (value_end, line_end)
    }
}

// The first parse supplies an end position at a complete value or section.
// The replay can skip whole assignments with the lexer. It decodes only
// header paths and the prefixes of root dotted pairs.
fn replay<'i>(
    source: Source<'i>,
    end: usize,
    mut visit: impl FnMut(&[Cow<'i, str>], bool, Range<usize>),
) {
    let mut cursor = Cursor::new(Source::new(&source.input()[..end]));
    let mut path = Vec::new();
    let mut section_start = None;
    let mut section_end = 0;
    let mut is_array = false;
    loop {
        let trivia = cursor.trivia(false).expect("validated trivia");
        let token = cursor.peek();
        let eof = token.kind() == TokenKind::Eof;
        if eof || token.kind() == TokenKind::LeftSquareBracket {
            if let Some(start) = section_start {
                let trailing = if eof {
                    trivia.last_comment
                } else {
                    trivia.before_header()
                };
                visit(&path, is_array, start..trailing.unwrap_or(section_end));
            }
            if eof {
                break;
            }
            section_start = Some(trivia.attached.unwrap_or(token.span().start()));
            cursor.take();
            is_array = cursor.eat(TokenKind::LeftSquareBracket).is_some();
            path.clear();
            cursor.replay_key(&mut path, true);
            let mut end = cursor.take().span().end();
            if is_array {
                end = cursor.take().span().end();
            }
            section_end = cursor.replay_line(end).1;
        } else if section_start.is_some() {
            section_end = cursor.replay_line(token.span().start()).1;
        } else {
            let start = trivia.attached.unwrap_or(token.span().start());
            path.clear();
            cursor.replay_key(&mut path, false);
            let (end, _) = cursor.replay_line(token.span().end());
            if !path.is_empty() {
                visit(&path, false, start..end);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ArrayEntry {
    parent: Option<usize>,
    start: usize,
}

#[derive(Default)]
struct ArrayIndex<'i> {
    edges: HashMap<(usize, Cow<'i, str>), usize>,
    entries: HashMap<usize, ArrayEntry>,
    path_bytes: usize,
    #[cfg(test)]
    inspected_segments: std::cell::Cell<usize>,
}

impl<'i> ArrayIndex<'i> {
    fn child(&self, node: usize, segment: &str) -> Option<usize> {
        #[cfg(test)]
        self.inspected_segments
            .set(self.inspected_segments.get() + 1);
        self.edges.get(&(node, Cow::Borrowed(segment))).copied()
    }

    fn walk(&self, path: &[Cow<'i, str>]) -> (usize, usize, Option<usize>) {
        let mut node = 0;
        let mut epoch = None;
        for (depth, segment) in path.iter().enumerate() {
            let Some(child) = self.child(node, segment) else {
                return (node, depth, epoch);
            };
            node = child;
            if let Some(entry) = self.entries.get(&node)
                && entry.parent == epoch
            {
                epoch = Some(entry.start);
            }
        }
        (node, path.len(), epoch)
    }

    fn epoch(&self, path: &[Cow<'i, str>]) -> Option<usize> {
        self.walk(path).2
    }

    fn open(&mut self, path: &[Cow<'i, str>], start: usize) -> bool {
        let (last, prefix) = path.split_last().expect("array table path is nonempty");
        let (mut node, depth, parent) = self.walk(prefix);
        let entry = ArrayEntry { parent, start };
        if depth == prefix.len()
            && let Some(child) = self.child(node, last)
            && let Some(previous) = self.entries.get_mut(&child)
        {
            *previous = entry;
            return true;
        }
        let cost =
            std::mem::size_of_val(path) + path.iter().map(|segment| segment.len()).sum::<usize>();
        if cost > 64 * 1024 - self.path_bytes {
            return false;
        }
        self.path_bytes += cost;
        for segment in &path[depth..] {
            node = match self.child(node, segment) {
                Some(child) => child,
                None => {
                    let child = self.edges.len() + 1;
                    self.edges.insert((node, segment.clone()), child);
                    child
                }
            };
        }
        self.entries.insert(node, entry);
        true
    }
}

type TableIdentity = (usize, Option<usize>);

#[derive(Default)]
struct TableGroups<'i> {
    edges: HashMap<(usize, Cow<'i, str>), usize>,
    selected: HashSet<TableIdentity>,
    // Interleaved table paths can leave many array entries active. Bound the
    // first-pass index and resolve later anchors in a lexer-only pass if full.
    arrays: ArrayIndex<'i>,
    arrays_full: bool,
    unresolved: Vec<(usize, usize)>,
}

impl<'i> TableGroups<'i> {
    fn is_empty(&self) -> bool {
        self.selected.is_empty() && self.unresolved.is_empty()
    }

    fn open_array(&mut self, path: &[Cow<'i, str>], start: usize) {
        if !self.arrays_full && !self.arrays.open(path, start) {
            self.arrays_full = true;
            self.arrays = ArrayIndex::default();
        }
    }

    fn remember(&mut self, path: &[Cow<'i, str>], section_start: Option<usize>) {
        let mut node = 0;
        for segment in path {
            let key = (node, Cow::Borrowed(segment.as_ref()));
            if let Some(&child) = self.edges.get(&key) {
                node = child;
            } else {
                let child = self.edges.len() + 1;
                self.edges.insert((node, segment.clone()), child);
                node = child;
            }
        }
        if self.arrays_full
            && let Some(start) = section_start
        {
            self.unresolved.push((start, node));
        } else {
            self.selected.insert((node, self.arrays.epoch(path)));
        }
    }

    fn expand(
        &mut self,
        source: Source<'i>,
        closed_end: usize,
        header_end: usize,
        members: &mut Vec<Range<usize>>,
    ) {
        let mut arrays = vec![None; self.edges.len() + 1];
        let mut prefixes = Vec::new();
        if !self.unresolved.is_empty() {
            let mut anchors = std::mem::take(&mut self.unresolved).into_iter().peekable();
            replay(
                source,
                header_end.max(closed_end),
                |path, is_array, span| {
                    self.visit(path, is_array, span.start, &mut arrays, &mut prefixes);
                    while anchors
                        .peek()
                        .is_some_and(|(start, _)| *start == span.start)
                    {
                        let (_, node) = anchors.next().expect("anchor at current section");
                        if let Some(identity) = prefixes.iter().find(|identity| identity.0 == node)
                        {
                            self.selected.insert(*identity);
                        }
                    }
                },
            );
            arrays.fill(None);
        }
        replay(source, closed_end, |path, is_array, span| {
            self.visit(path, is_array, span.start, &mut arrays, &mut prefixes);
            if prefixes.iter().any(|id| self.selected.contains(id)) {
                members.push(span);
            }
        });
    }

    fn visit(
        &self,
        path: &[Cow<'_, str>],
        is_array: bool,
        start: usize,
        arrays: &mut [Option<ArrayEntry>],
        prefixes: &mut Vec<TableIdentity>,
    ) {
        prefixes.clear();
        let mut node = 0;
        let mut epoch = None;
        for (index, segment) in path.iter().enumerate() {
            let Some(&child) = self.edges.get(&(node, Cow::Borrowed(segment.as_ref()))) else {
                break;
            };
            node = child;
            if is_array && index + 1 == path.len() {
                arrays[node] = Some(ArrayEntry {
                    parent: epoch,
                    start,
                });
            }
            if let Some(array) = arrays[node]
                && array.parent == epoch
            {
                epoch = Some(array.start);
            }
            prefixes.push((node, epoch));
        }
    }
}

fn check_error(error: Option<ParseError>, fallback: usize) -> Result<(), FormatError> {
    match error {
        Some(error) => Err(error_at(
            error
                .unexpected()
                .or_else(|| error.context())
                .map_or(fallback, |span| span.start()),
            error.description(),
        )),
        None => Ok(()),
    }
}

fn error_at(offset: usize, message: impl Into<String>) -> FormatError {
    FormatError {
        offset,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_epoch_inspects_linear_work_as_path_depth_doubles() {
        fn work(depth: usize) -> usize {
            let path = vec![Cow::Borrowed("a"); depth];
            let mut arrays = ArrayIndex::default();
            assert!(arrays.open(&path, 1));
            arrays.inspected_segments.set(0);
            assert_eq!(arrays.epoch(&path), Some(1));
            assert!(arrays.open(&path, 2));
            assert_eq!(arrays.epoch(&path), Some(2));
            arrays.inspected_segments.get()
        }

        let short = work(1250);
        let long = work(2500);
        assert!(short > 0 && long <= 2 * short + 2, "{short} -> {long}");
    }

    #[test]
    fn inline_key_owns_adjacent_comment_but_not_its_indentation() {
        let input = "group = {\n  # for x\n  x = 'test',\n}\n";
        let result = select(
            input.as_bytes(),
            &Query {
                is_match: &|text| text == b"x",
                keys: true,
                values: false,
                scope: Scope::Own,
            },
        );
        result.check(input.len()).unwrap();
        assert_eq!(result.error, None);
        assert_eq!(result.members.len(), 1);
        assert_eq!(&input[result.members[0].clone()], "# for x\n  x = 'test'");
        assert_eq!(&input[result.hits[0].clone()], "x");
    }
}
