//! Byte-range selection over TOML 1.1 syntax.

use std::borrow::Cow;
use std::collections::HashMap;
use std::iter::Peekable;
use std::ops::Range;

use toml_parser::decoder::ScalarKind;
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
    let mut groups = TableGroups::new();
    let mut result = scan(source, invalid_utf8, Some(query), |section, span| {
        groups.remember(section, span.start);
    });

    if !groups.anchors.is_empty() {
        groups.expand(source, invalid_utf8, &mut result.members);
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

fn scan<'i>(
    source: Source<'i>,
    invalid_utf8: bool,
    query: Option<&Query<'_>>,
    report_section: impl FnMut(&Section<'i>, Range<usize>),
) -> Selection {
    let mut parser = Parser {
        source,
        tokens: source.lex().peekable(),
        invalid_utf8,
        query,
        report_section,
        section: Section::default(),
        members: Vec::new(),
        collections: Vec::new(),
        result: Selection::default(),
    };
    if let Err(error) = parser.document() {
        parser
            .result
            .members
            .retain(|span| span.end <= error.offset);
        parser.result.error = Some(error);
    }
    parser.result
}

struct Member {
    start: usize,
    previous_members: usize,
    selected: bool,
}

struct Collection {
    close: TokenKind,
    needs_entry: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Coverage {
    Following,
    Entire,
}

#[derive(Default)]
struct Section<'i> {
    path: Vec<Cow<'i, str>>,
    is_array: bool,
    start: usize,
    end: usize,
    previous_members: usize,
    selected: bool,
    requests: Vec<Option<Coverage>>,
}

impl Section<'_> {
    fn request(&mut self, depth: usize, coverage: Coverage) {
        self.requests.resize(self.path.len(), None);
        let request = &mut self.requests[depth - 1];
        if *request != Some(Coverage::Entire) {
            *request = Some(coverage);
        }
    }
}

#[derive(Default)]
struct Trivia {
    attached: Option<usize>,
    before_attached: Option<usize>,
    last_comment: Option<usize>,
}

// The upstream event parser takes a token slice and recurses into collections.
// Keep punctuation and collection state here so even one huge assignment
// needs only the current value's ancestors and a small scalar token buffer.
struct Parser<'i, 'q, F> {
    source: Source<'i>,
    tokens: Peekable<Lexer<'i>>,
    invalid_utf8: bool,
    query: Option<&'q Query<'q>>,
    report_section: F,
    section: Section<'i>,
    members: Vec<Member>,
    collections: Vec<Collection>,
    result: Selection,
}

impl<'i, F: FnMut(&Section<'i>, Range<usize>)> Parser<'i, '_, F> {
    fn document(&mut self) -> Result<(), FormatError> {
        loop {
            let trivia = self.trivia()?;
            let next = self.peek();
            match next.kind() {
                TokenKind::LeftSquareBracket => {
                    let preceding_comment = if trivia.attached.is_some() {
                        trivia.before_attached
                    } else {
                        trivia.last_comment
                    };
                    self.finish_section(preceding_comment);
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
                    self.pair(trivia.attached)?;
                    self.collection_entries()?;
                    self.section.end = self.line_end(self.section.end)?;
                }
            }
        }
    }

    fn header(&mut self, leading: Option<usize>) -> Result<(), FormatError> {
        let open = self.take();
        let is_array = self.eat(TokenKind::LeftSquareBracket).is_some();
        let matched = self.key(true)?;
        let mut end = self.expect(TokenKind::RightSquareBracket)?.span().end();
        if is_array {
            end = self.expect(TokenKind::RightSquareBracket)?.span().end();
        }
        self.section.start = leading.unwrap_or(open.span().start());
        self.section.end = self.line_end(end)?;
        self.section.is_array = is_array;
        self.section.previous_members = self.result.members.len();
        if matched && let Some(query) = self.query {
            let depth = self.section.path.len();
            match query.scope {
                Scope::Own => self.section.request(depth, Coverage::Following),
                Scope::Parent(n) => {
                    let ancestor = depth.saturating_sub(n as usize).max(1);
                    let coverage = if ancestor < depth {
                        Coverage::Entire
                    } else {
                        Coverage::Following
                    };
                    self.section.request(ancestor, coverage);
                }
                Scope::Top => self.section.request(1, Coverage::Entire),
            }
        }
        Ok(())
    }

    fn finish_section(&mut self, last_comment: Option<usize>) {
        if self.section.path.is_empty() {
            return;
        }
        let span = self.section.start..last_comment.unwrap_or(self.section.end);
        if self.section.selected {
            self.result.members.truncate(self.section.previous_members);
            self.result.members.push(span.clone());
        }
        (self.report_section)(&self.section, span);
        self.section.path.clear();
        self.section.requests.clear();
        self.section.selected = false;
    }

    fn pair(&mut self, leading: Option<usize>) -> Result<(), FormatError> {
        let token = self.peek();
        self.open_member(leading.unwrap_or(token.span().start()));
        if self.key(false)? {
            self.select_member();
        }
        self.expect(TokenKind::Equals)?;
        self.space();
        self.value()
    }

    fn key(&mut self, header: bool) -> Result<bool, FormatError> {
        let mut matched = false;
        loop {
            self.space();
            let token = self.take();
            let test = self.query.is_some_and(|query| query.keys);
            let (event, raw) = self.leaf(&[token], parse_simple_key)?;
            let mut decoded = Cow::Borrowed("");
            let mut error = None;
            if header || test {
                raw.decode_key(&mut decoded, &mut error);
            } else {
                raw.decode_key(&mut (), &mut error);
            }
            check_error(error, event.span().start())?;
            if test {
                matched |= self.test(event.span(), decoded.as_bytes());
            }
            if header {
                self.section.path.push(decoded);
            }
            self.space();
            if self.eat(TokenKind::Dot).is_none() {
                return Ok(matched);
            }
        }
    }

    fn value(&mut self) -> Result<(), FormatError> {
        let token = self.take();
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
                let next = self.peek();
                let count = match next.kind() {
                    TokenKind::Atom | TokenKind::Dot => 1,
                    TokenKind::Whitespace => {
                        self.take();
                        if self.peek().kind() != TokenKind::Atom {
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
                tokens[len] = self.take();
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
        let test = self.query.is_some_and(|query| query.values);
        let kind = if first.kind().encoding().is_some() && test {
            raw.decode_scalar(&mut decoded, &mut error)
        } else {
            raw.decode_scalar(&mut (), &mut error)
        };
        check_error(error, event.span().start())?;
        if kind == ScalarKind::DateTime {
            raw.as_str()
                .parse::<toml_datetime::Datetime>()
                .map_err(|error| error_at(event.span().start(), error.to_string()))?;
        }
        let text = if kind == ScalarKind::String {
            decoded.as_bytes()
        } else {
            raw.as_bytes()
        };
        if test && self.test(event.span(), text) {
            self.select_member();
        }
        self.close_member(event.span().end());
        Ok(())
    }

    fn collection_entries(&mut self) -> Result<(), FormatError> {
        while !self.collections.is_empty() {
            let trivia = self.trivia()?;
            let token = self.peek();
            let collection = self.collections.last_mut().expect("open collection");
            let close = collection.close;
            if token.kind() == close {
                self.take();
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
                self.take();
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

    fn trivia(&mut self) -> Result<Trivia, FormatError> {
        let mut trivia = Trivia::default();
        let mut full_line_comment = false;
        loop {
            self.space();
            let token = self.peek();
            match token.kind() {
                TokenKind::Comment => {
                    self.take();
                    self.validate_trivia(token)?;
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
                    self.validate_trivia(token)?;
                    if !full_line_comment {
                        trivia.attached = None;
                    }
                    full_line_comment = false;
                }
                _ => return Ok(trivia),
            }
        }
    }

    fn line_end(&mut self, mut end: usize) -> Result<usize, FormatError> {
        self.space();
        if let Some(comment) = self.eat(TokenKind::Comment) {
            self.validate_trivia(comment)?;
            end = comment.span().end();
        }
        let token = self.peek();
        match token.kind() {
            TokenKind::Eof => Ok(end),
            TokenKind::Newline => {
                self.take();
                self.validate_trivia(token)?;
                Ok(end)
            }
            _ => Err(self.expected(token, "end of line")),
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

    fn expect(&mut self, kind: TokenKind) -> Result<Token, FormatError> {
        let token = self.take();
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
        });
    }

    fn close_member(&mut self, end: usize) {
        let member = self.members.pop().expect("open member");
        if member.selected {
            self.result.members.truncate(member.previous_members);
            self.result.members.push(member.start..end);
        }
        self.section.end = end;
    }

    fn test(&mut self, span: Span, decoded: &[u8]) -> bool {
        let matched = self.query.is_some_and(|query| (query.is_match)(decoded));
        if matched {
            self.result.hits.push(span.start()..span.end());
        }
        matched
    }

    fn select_member(&mut self) {
        let depth = self.members.len();
        let section_depth = self.section.path.len();
        match self.query.expect("selection needs a query").scope {
            Scope::Own => self.members[depth - 1].selected = true,
            Scope::Parent(n) => {
                let n = n as usize;
                if n < depth || section_depth == 0 {
                    self.members[(depth - 1).saturating_sub(n)].selected = true;
                } else if n == depth || section_depth == 1 {
                    self.section.selected = true;
                } else {
                    let parent = section_depth.saturating_sub(n - depth).max(1);
                    self.section.request(parent, Coverage::Entire);
                }
            }
            Scope::Top if section_depth == 0 => self.members[0].selected = true,
            Scope::Top => self.section.request(1, Coverage::Entire),
        }
    }
}

// A trie stores only requested paths and their prefixes. Two replays resolve
// which array entries the requests belong to and then emit section ranges in
// those entries. This permits retroactive selection of split tables without
// storing metadata for every header in the document.
struct TableGroups<'i> {
    paths: Vec<PathNode<'i>>,
    anchors: Vec<Anchor>,
}

#[derive(Default)]
struct PathNode<'i> {
    children: HashMap<Cow<'i, str>, usize>,
    array: Option<ArrayEntry>,
}

struct ArrayEntry {
    parent: Option<usize>,
    start: usize,
}

struct Anchor {
    section_start: usize,
    depth: usize,
    coverage: Coverage,
}

type TableIdentity = (usize, Option<usize>);

impl<'i> TableGroups<'i> {
    fn new() -> Self {
        Self {
            paths: vec![PathNode::default()],
            anchors: Vec::new(),
        }
    }

    fn remember(&mut self, section: &Section<'i>, start: usize) {
        let Some(last) = section.requests.iter().rposition(Option::is_some) else {
            return;
        };
        let mut node = 0;
        for (index, segment) in section.path[..=last].iter().enumerate() {
            node = if let Some(&next) = self.paths[node].children.get(segment.as_ref()) {
                next
            } else {
                let next = self.paths.len();
                self.paths[node].children.insert(segment.clone(), next);
                self.paths.push(PathNode::default());
                next
            };
            if let Some(coverage) = section.requests[index] {
                self.anchors.push(Anchor {
                    section_start: start,
                    depth: index,
                    coverage,
                });
            }
        }
    }

    fn expand(&mut self, source: Source<'i>, invalid_utf8: bool, members: &mut Vec<Range<usize>>) {
        let mut selected: HashMap<TableIdentity, usize> = HashMap::new();
        let mut prefixes = Vec::new();
        let paths = &mut self.paths;
        let mut anchors = self.anchors.iter().peekable();
        scan(source, invalid_utf8, None, |section, span| {
            visit(paths, section, span.start, &mut prefixes);
            while anchors
                .peek()
                .is_some_and(|anchor| anchor.section_start == span.start)
            {
                let anchor = anchors.next().expect("anchor at current section");
                let start = if anchor.coverage == Coverage::Entire {
                    0
                } else {
                    span.start
                };
                selected
                    .entry(prefixes[anchor.depth])
                    .and_modify(|previous| *previous = (*previous).min(start))
                    .or_insert(start);
            }
        });

        for node in &mut self.paths {
            node.array = None;
        }
        scan(source, invalid_utf8, None, |section, span| {
            visit(&mut self.paths, section, span.start, &mut prefixes);
            if prefixes
                .iter()
                .any(|id| selected.get(id).is_some_and(|&start| start <= span.start))
            {
                members.push(span);
            }
        });
    }
}

fn visit(
    paths: &mut [PathNode<'_>],
    section: &Section<'_>,
    start: usize,
    prefixes: &mut Vec<TableIdentity>,
) {
    prefixes.clear();
    let mut node = 0;
    let mut epoch = None;
    for (index, segment) in section.path.iter().enumerate() {
        let Some(&child) = paths[node].children.get(segment.as_ref()) else {
            break;
        };
        node = child;
        if section.is_array && index + 1 == section.path.len() {
            paths[node].array = Some(ArrayEntry {
                parent: epoch,
                start,
            });
        }
        if let Some(array) = &paths[node].array
            && array.parent == epoch
        {
            epoch = Some(array.start);
        }
        prefixes.push((node, epoch));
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
