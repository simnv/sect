//! The YAML token scanner.
//!
//! The design is the one of libyaml (and of its Rust ports `yaml-rust2` and
//! `saphyr-parser`), with byte offsets instead of character markers:
//!
//! - Block structure comes from the indentation stack: a token less indented
//!   than the open block closes it (`BlockEnd`), and the first key or `-` of
//!   a more indented block opens one (`BlockMappingStart`,
//!   `BlockSequenceStart`).
//! - A scalar, a flow collection or a node property can be a "simple key".
//!   The scanner records where it starts. When a `:` follows (in block
//!   context on the same line; within 1024 characters, except in a flow
//!   mapping), it inserts the `Key` token (and the block start) before the
//!   queued tokens of that key. A token that can still become a key is not
//!   given to the parser until this is known.
//! - An error found while tokens are queued is kept until the parser has
//!   taken them, so the members that are complete before the error stay.
//! - Comments are skipped, but the scanner remembers a run of comment lines
//!   at one column. A block key or `-` that starts the next line at the same
//!   column gets the start of that run as its `lead` (leading comment lines
//!   belong to the member).
//!
//! The scanner does not decode scalars: it finds their extent only (see
//! [`super::scalar`]).

use std::collections::{HashMap, VecDeque};

use super::cursor::{
    Cursor, Error, Result, err, is_blank, is_blankz, is_break, is_breakz, is_flow, is_tag_char,
    is_word,
};
use super::scalar;

/// No position.
pub(crate) const NONE: usize = usize::MAX;

/// Implicit keys are limited to 1024 characters (YAML 1.2, section 7.4.2),
/// in block context and for a pair in a flow sequence.
const KEY_LIMIT: usize = 1024;

/// An inserted token moves at most this many queued tokens; past it, the
/// token waits beside the queue (see [`Scanner::insert`]).
const MOVE_LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    StreamEnd,
    /// A byte-order mark at the start of a line between documents.
    Bom,
    Directive,
    DocStart,
    DocEnd,
    BlockSeqStart,
    BlockMapStart,
    BlockEnd,
    FlowSeqStart,
    FlowSeqEnd,
    FlowMapStart,
    FlowMapEnd,
    BlockEntry,
    FlowEntry,
    Key,
    Value,
    Alias,
    Anchor,
    Tag,
    Plain,
    Single,
    Double,
    Block,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    pub kind: Kind,
    /// Scalars: the decoded text is the source bytes (between the quotes).
    /// Directive: it is `%YAML`.
    pub simple: bool,
    pub start: usize,
    pub end: usize,
    /// Block keys and entries: the start of the comment lines directly above
    /// at the same column, or [`NONE`].
    pub lead: usize,
    /// Quoted and block scalars: the line start at `start` and the block
    /// indentation, to decode the scalar again.
    pub line_start: usize,
    pub indent: isize,
    /// Tokens wait beside the queue, to go before this one.
    inserted: bool,
}

impl Token {
    fn new(kind: Kind, start: usize, end: usize) -> Self {
        Token {
            kind,
            simple: false,
            start,
            end,
            lead: NONE,
            line_start: 0,
            indent: 0,
            inserted: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct SimpleKey {
    possible: bool,
    required: bool,
    token_number: usize,
    pos: usize,
    line_start: usize,
    lead: usize,
}

#[derive(Clone, Copy)]
struct Indent {
    indent: isize,
    needs_block_end: bool,
}

pub(crate) struct Scanner<'a> {
    c: Cursor<'a>,
    tokens: VecDeque<Token>,
    /// The number of the front token. The numbers count the tokens in the
    /// queue, not the ones beside it; they wrap.
    tokens_parsed: usize,
    /// Inserted tokens that wait beside the queue, by the start of the
    /// queued token that they go before, the last one first.
    beside: HashMap<usize, Vec<Token>>,
    /// `MOVE_LIMIT` (the tests change it).
    move_limit: usize,
    token_available: bool,
    adjacent_value_allowed_at: usize,
    simple_key_allowed: bool,
    /// One entry for each flow level, and one for the block context.
    simple_keys: Vec<SimpleKey>,
    /// No simple key below this index is possible.
    scan_from: usize,
    /// The number of possible simple keys.
    possible: usize,
    indent: isize,
    indents: Vec<Indent>,
    flow_level: usize,
    /// For each flow level: is it a sequence.
    flow_seq: Vec<bool>,
    interrupted_plain_by_comment: Option<usize>,
    /// The current run of comment lines: its start, its column, and the
    /// start of the line after its last line.
    run_start: usize,
    run_col: usize,
    run_next: usize,
    run_pending: bool,
    /// The character column at `cc_pos` on the line at `cc_line`.
    cc_line: usize,
    cc_pos: usize,
    cc_chars: usize,
    /// An error found while tokens were in the queue: the parser gets the
    /// queued tokens first, so the members before the error are complete.
    error: Option<Error>,
    /// The character count of the last long key: its start, the end of the
    /// count, and the characters. Only a key longer than `KEY_LIMIT` bytes
    /// is counted.
    key_count: (usize, usize, usize),
}

impl<'a> Scanner<'a> {
    pub fn new(s: &'a [u8]) -> Self {
        let bom = if s.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
        Scanner {
            c: Cursor::new(s, bom, bom),
            tokens: VecDeque::new(),
            tokens_parsed: 0,
            beside: HashMap::new(),
            move_limit: MOVE_LIMIT,
            token_available: false,
            adjacent_value_allowed_at: NONE,
            simple_key_allowed: true,
            simple_keys: vec![SimpleKey::default()],
            scan_from: 0,
            possible: 0,
            indent: -1,
            indents: Vec::new(),
            flow_level: 0,
            flow_seq: Vec::new(),
            interrupted_plain_by_comment: None,
            run_start: NONE,
            run_col: 0,
            run_next: NONE,
            run_pending: false,
            cc_line: NONE,
            cc_pos: 0,
            cc_chars: 0,
            error: None,
            key_count: (NONE, 0, 0),
        }
    }

    /// The next token, without taking it.
    pub fn peek(&mut self) -> Result<Token> {
        if !self.token_available {
            self.fetch_more_tokens()?;
        }
        match self.tokens.front() {
            Some(t) => Ok(*t),
            None => self.no_token(),
        }
    }

    #[cold]
    fn no_token(&self) -> Result<Token> {
        match self.error {
            Some(e) => Err(e),
            None => err(self.c.pos, "did not find the next token"),
        }
    }

    /// The error that stopped the scanner, if the parser has not reached
    /// it yet.
    pub fn pending_error(&self) -> Option<Error> {
        self.error
    }

    /// Takes the token that [`Self::peek`] gave.
    pub fn skip(&mut self) {
        self.tokens.pop_front();
        self.token_available = false;
        self.tokens_parsed = self.tokens_parsed.wrapping_add(1);
        if self.tokens.front().is_some_and(|t| t.inserted) {
            self.take_beside();
        }
    }

    fn push(&mut self, t: Token) {
        self.tokens.push_back(t);
    }

    /// Inserts a token before the queued token number `n`, also before the
    /// tokens inserted there earlier (a block start goes before its `Key`).
    /// Constant time: an insert near an end of the queue moves at most
    /// `MOVE_LIMIT` tokens; one in the middle (the key of a nested flow
    /// mapping, whose content is queued) waits beside the queue until the
    /// token after it is at the front.
    fn insert(&mut self, n: usize, t: Token) {
        let i = n.wrapping_sub(self.tokens_parsed);
        if i == 0 {
            self.tokens.push_front(t);
        } else if i.min(self.tokens.len() - i) <= self.move_limit {
            self.tokens.insert(i, t);
        } else {
            let next = &mut self.tokens[i];
            next.inserted = true;
            self.beside.entry(next.start).or_default().push(t);
        }
    }

    /// Puts the tokens that wait for the front token before it. They do
    /// not change the numbers.
    #[cold]
    #[inline(never)]
    fn take_beside(&mut self) {
        let front = self.tokens.front_mut().expect("a front token");
        front.inserted = false;
        let tokens = self.beside.remove(&front.start).unwrap_or_default();
        self.tokens_parsed = self.tokens_parsed.wrapping_sub(tokens.len());
        for t in tokens {
            self.tokens.push_front(t);
        }
    }

    // Not inlined: the parser peeks at many places, and the scanner is large.
    #[inline(never)]
    fn fetch_more_tokens(&mut self) -> Result<()> {
        if let Some(e) = self.error {
            return self.defer(e);
        }
        loop {
            if !self.tokens.is_empty() {
                if self.possible == 0 {
                    break;
                }
                match self.stale_simple_keys() {
                    Ok(Some(i)) if self.simple_keys[i].token_number == self.tokens_parsed => {}
                    Ok(_) => break,
                    Err(e) => return self.defer(e),
                }
            }
            if let Err(e) = self.fetch_next_token() {
                return self.defer(e);
            }
        }
        self.token_available = true;
        Ok(())
    }

    /// Keeps a scanner error until the parser has taken the queued tokens.
    #[cold]
    fn defer(&mut self, e: Error) -> Result<()> {
        self.error = Some(e);
        if self.tokens.is_empty() {
            return Err(e);
        }
        self.token_available = true;
        Ok(())
    }

    /// The lowest flow level with a possible simple key. Keys on lower
    /// levels start earlier, so it has the lowest token number.
    fn first_possible(&mut self) -> Option<usize> {
        while let Some(k) = self.simple_keys.get(self.scan_from) {
            if k.possible {
                return Some(self.scan_from);
            }
            self.scan_from += 1;
        }
        None
    }

    /// A simple key that is too long, or (in block context) not on this
    /// line, cannot be a key any more. Returns the first possible key.
    #[inline]
    fn stale_simple_keys(&mut self) -> Result<Option<usize>> {
        if self.possible == 0 {
            return Ok(None);
        }
        if self.flow_level == 0 {
            // Block context: only the key of level 0 can be possible.
            let k = &self.simple_keys[0];
            if !k.possible {
                return Ok(None);
            }
            if k.line_start == self.c.line_start && k.pos + KEY_LIMIT >= self.c.pos {
                return Ok(Some(0));
            }
        } else {
            let Some(i) = self.first_possible() else {
                return Ok(None);
            };
            if self.simple_keys[i].pos + KEY_LIMIT >= self.c.pos {
                return Ok(Some(i));
            }
        }
        self.stale_simple_keys_slow()
    }

    /// The rest of [`Self::stale_simple_keys`]: a block key that is stale or
    /// long, and flow context. Not inlined, so that the common case stays
    /// small in the hot loop.
    #[inline(never)]
    fn stale_simple_keys_slow(&mut self) -> Result<Option<usize>> {
        if self.flow_level == 0 {
            let k = &self.simple_keys[0];
            if k.line_start == self.c.line_start && self.count_key_chars(0) {
                return Ok(Some(0));
            }
            let k = &mut self.simple_keys[0];
            if k.required {
                return err(self.c.pos, "expected ':' after a mapping key");
            }
            k.possible = false;
            self.possible -= 1;
            return Ok(None);
        }
        // Flow context: only the length limit (as in libyaml, a key in a
        // flow collection can span lines), and not in a flow mapping. The
        // first possible key ends the walk: `fetch_value` checks the key of
        // a pair in a flow sequence again.
        while let Some(i) = self.first_possible() {
            if self.key_fits(i) {
                return Ok(Some(i));
            }
            if self.simple_keys[i].required {
                return err(self.c.pos, "expected ':' after a mapping key");
            }
            self.simple_keys[i].possible = false;
            self.possible -= 1;
        }
        Ok(None)
    }

    /// Is the possible key of level `i` within the limit? Level 0 is the
    /// block context; a flow level has the limit only in a sequence.
    #[inline]
    fn key_fits(&mut self, i: usize) -> bool {
        let pos = self.c.pos;
        let k = &self.simple_keys[i];
        if k.pos + KEY_LIMIT >= pos || (i > 0 && !self.flow_seq[i - 1]) {
            return true;
        }
        self.count_key_chars(i)
    }

    /// Counts the characters of a long key from where the last count of
    /// the same key stopped. Only the first possible key and the key of the
    /// current level are counted; a limited key is stale after 4 KiB, so a
    /// count that starts again is bounded.
    #[inline(never)]
    fn count_key_chars(&mut self, i: usize) -> bool {
        let (pos, key) = (self.c.pos, self.simple_keys[i].pos);
        if self.key_count.0 != key {
            self.key_count = (key, key, 0);
        }
        let (_, from, chars) = self.key_count;
        let text = &self.c.s[from.min(pos)..pos];
        let chars = chars + text.iter().filter(|&&b| b & 0xC0 != 0x80).count();
        self.key_count = (key, pos.max(from), chars);
        chars <= KEY_LIMIT
    }

    fn save_simple_key(&mut self) {
        if !self.simple_key_allowed {
            return;
        }
        let required = self.flow_level == 0
            && self.indent == self.c.col() as isize
            && self.indents.last().is_some_and(|i| i.needs_block_end);
        let idx = self.simple_keys.len() - 1;
        if !self.simple_keys[idx].possible {
            self.possible += 1;
        }
        self.simple_keys[idx] = SimpleKey {
            possible: true,
            required,
            token_number: self.tokens_parsed.wrapping_add(self.tokens.len()),
            pos: self.c.pos,
            line_start: self.c.line_start,
            lead: self.lead_here(),
        };
        self.scan_from = self.scan_from.min(idx);
    }

    fn remove_simple_key(&mut self) -> Result<()> {
        let pos = self.c.pos;
        let k = self
            .simple_keys
            .last_mut()
            .expect("the block level is never popped");
        if k.possible {
            if k.required {
                return err(pos, "expected ':' after a mapping key");
            }
            k.possible = false;
            self.possible -= 1;
        }
        Ok(())
    }

    /// The column in characters. The count goes on from the last call on
    /// the same line.
    fn char_col(&mut self) -> usize {
        if self.cc_line != self.c.line_start {
            self.cc_line = self.c.line_start;
            self.cc_pos = self.c.line_start;
            self.cc_chars = 0;
        }
        let text = &self.c.s[self.cc_pos..self.c.pos];
        self.cc_chars += text.iter().filter(|&&b| b & 0xC0 != 0x80).count();
        self.cc_pos = self.c.pos;
        self.cc_chars
    }

    /// The start of the comment run directly above, if a block member that
    /// starts here owns it.
    fn lead_here(&self) -> usize {
        if self.flow_level == 0
            && self.run_next == self.c.line_start
            && self.run_col == self.c.col()
            && self.c.only_blanks_before()
        {
            self.run_start
        } else {
            NONE
        }
    }

    fn roll_indent(&mut self, col: usize, number: Option<usize>, kind: Kind, pos: usize) {
        if self.flow_level > 0 {
            return;
        }
        let col = col as isize;
        if self.indent <= col
            && let Some(last) = self.indents.last()
            && !last.needs_block_end
        {
            self.indent = last.indent;
            self.indents.pop();
        }
        if self.indent < col {
            self.indents.push(Indent {
                indent: self.indent,
                needs_block_end: true,
            });
            self.indent = col;
            let t = Token::new(kind, pos, pos);
            match number {
                Some(n) => self.insert(n, t),
                None => self.push(t),
            }
        }
    }

    fn unroll_indent(&mut self, col: isize) {
        if self.flow_level > 0 {
            return;
        }
        while self.indent > col {
            let Some(i) = self.indents.pop() else { break };
            self.indent = i.indent;
            if i.needs_block_end {
                let pos = self.c.pos;
                self.push(Token::new(Kind::BlockEnd, pos, pos));
            }
        }
    }

    /// An indentation level of one column that opens no block (the content
    /// after `-`, `?` or `:` must be more indented than the indicator).
    fn roll_one_col_indent(&mut self) {
        if self.flow_level == 0 && self.indents.last().is_some_and(|i| i.needs_block_end) {
            self.indents.push(Indent {
                indent: self.indent,
                needs_block_end: false,
            });
            self.indent += 1;
        }
    }

    fn unroll_non_block_indents(&mut self) {
        while let Some(i) = self.indents.last() {
            if i.needs_block_end {
                break;
            }
            self.indent = i.indent;
            self.indents.pop();
        }
    }

    fn fetch_next_token(&mut self) -> Result<()> {
        self.skip_to_next_token()?;
        self.stale_simple_keys()?;
        let col = self.c.col();
        self.unroll_indent(col as isize);
        if self.c.at_end() {
            return self.fetch_stream_end();
        }
        let ch = self.c.peek();
        if self.c.is_bom() {
            if col > 0 || self.flow_level > 0 {
                return err(self.c.pos, "a byte order mark inside a document");
            }
            // Not content: the column stays 0.
            self.unroll_indent(-1);
            self.remove_simple_key()?;
            self.simple_key_allowed = true;
            let start = self.c.pos;
            self.c.pos += 3;
            self.c.line_start = self.c.pos;
            self.push(Token::new(Kind::Bom, start, start + 3));
            return Ok(());
        }
        if col == 0 {
            if ch == b'%' {
                return self.fetch_directive();
            }
            if self.c.is_document_indicator() {
                let start = self.c.pos;
                self.unroll_indent(-1);
                self.remove_simple_key()?;
                self.simple_key_allowed = false;
                self.c.pos += 3;
                if ch == b'-' {
                    self.push(Token::new(Kind::DocStart, start, start + 3));
                } else {
                    self.push(Token::new(Kind::DocEnd, start, start + 3));
                    self.c.skip_ws_to_eol(true)?;
                    if !is_breakz(self.c.peek()) {
                        return err(self.c.pos, "unexpected content after a document end marker");
                    }
                }
                return Ok(());
            }
        }
        // Indentation is counted in characters. In block context only
        // spaces are before the first token of a line, so the byte column is
        // the character column; in a flow collection, a token can follow
        // non-ASCII text that starts the line. A character is 1 to 4 bytes:
        // count the characters only if the byte column does not show that
        // the indentation is enough.
        let indent = self.indent;
        if (col as isize) < indent
            || (self.flow_level > 0
                && indent > 0
                && col < 4 * indent as usize
                && (self.char_col() as isize) < indent)
        {
            return err(self.c.pos, "invalid indentation");
        }
        let nc = self.c.at(1);
        match ch {
            0 => err(self.c.pos, "found a NUL character"),
            b'[' => self.fetch_flow_collection_start(Kind::FlowSeqStart),
            b'{' => self.fetch_flow_collection_start(Kind::FlowMapStart),
            b']' => self.fetch_flow_collection_end(Kind::FlowSeqEnd),
            b'}' => self.fetch_flow_collection_end(Kind::FlowMapEnd),
            b',' => self.fetch_flow_entry(),
            b'-' if is_blankz(nc) => self.fetch_block_entry(),
            b'?' if is_blankz(nc) => self.fetch_key(),
            b':' if is_blankz(nc) => self.fetch_value(),
            b':' if self.flow_level > 0
                && (is_flow(nc) || self.c.pos == self.adjacent_value_allowed_at) =>
            {
                if self.c.pos != self.adjacent_value_allowed_at && (nc == b'[' || nc == b'{') {
                    return err(self.c.pos, "':' cannot be followed by '[' or '{' here");
                }
                self.fetch_value()
            }
            b'*' => self.fetch_anchor(Kind::Alias),
            b'&' => self.fetch_anchor(Kind::Anchor),
            b'!' => self.fetch_tag(),
            b'|' | b'>' if self.flow_level == 0 => self.fetch_block_scalar(),
            b'\'' => self.fetch_flow_scalar(true),
            b'"' => self.fetch_flow_scalar(false),
            b'%' | b'@' | b'`' => err(
                self.c.pos,
                "a plain scalar cannot start with this character",
            ),
            _ => self.fetch_plain_scalar(),
        }
    }

    fn skip_to_next_token(&mut self) -> Result<()> {
        loop {
            match self.c.peek() {
                b'\t'
                    if !self.indents.is_empty()
                        && (self.c.col() as isize) < self.indent
                        && self.c.only_blanks_before() =>
                {
                    self.c.skip_ws_to_eol(true)?;
                    if !is_breakz(self.c.peek()) {
                        return err(self.c.pos, "tabs are not allowed in block indentation");
                    }
                }
                b' ' => self.c.skip_spaces(),
                b'\t' => self.c.pos += 1,
                b'\n' | b'\r' => self.line_break(),
                b'#' => self.comment()?,
                _ => break,
            }
        }
        if let Some(at) = self.interrupted_plain_by_comment.take() {
            // The line directly after the comment.
            let mut next = Cursor::new(self.c.s, at, 0);
            let _ = next.skip_line();
            next.skip_break();
            if self.flow_level == 0
                && !self.c.at_end()
                && next.pos == self.c.line_start
                && (self.c.col() as isize) > self.indent
                && !self.c.is_document_indicator()
                && can_be_plain(&self.c, false)
            {
                return err(at, "a comment cannot interrupt a multi-line plain scalar");
            }
        }
        Ok(())
    }

    fn line_break(&mut self) {
        self.c.skip_break();
        if self.run_pending {
            self.run_next = self.c.line_start;
            self.run_pending = false;
        }
        if self.flow_level == 0 {
            self.simple_key_allowed = true;
        }
    }

    /// Skips a comment, and records it if it is alone on its line.
    fn comment(&mut self) -> Result<()> {
        if self.c.only_blanks_before() {
            let col = self.c.col();
            if self.run_next != self.c.line_start || self.run_col != col {
                self.run_start = self.c.pos;
                self.run_col = col;
            }
            self.run_pending = true;
        }
        self.c.skip_line()
    }

    fn fetch_stream_end(&mut self) -> Result<()> {
        for k in &mut self.simple_keys {
            if k.possible && k.required {
                return err(self.c.pos, "expected ':' after a mapping key");
            }
            k.possible = false;
        }
        self.possible = 0;
        self.unroll_indent(-1);
        self.simple_key_allowed = false;
        let pos = self.c.pos;
        self.push(Token::new(Kind::StreamEnd, pos, pos));
        Ok(())
    }

    fn fetch_directive(&mut self) -> Result<()> {
        self.unroll_indent(-1);
        self.remove_simple_key()?;
        self.simple_key_allowed = false;
        let start = self.c.pos;
        self.c.pos += 1;
        while !is_blankz(self.c.peek()) {
            self.c.pos += 1;
        }
        let name = &self.c.s[start + 1..self.c.pos];
        if name.is_empty() {
            return err(start, "expected a directive name");
        }
        let yaml = name == b"YAML";
        let mut params = 0;
        let mut version_ok = false;
        let mut tag_ok = true;
        loop {
            let from = self.c.pos;
            while is_blank(self.c.peek()) {
                self.c.pos += 1;
            }
            let ch = self.c.peek();
            if is_breakz(ch) || ch == b'#' {
                self.c.pos = from;
                break;
            }
            let p = self.c.pos;
            while !is_blankz(self.c.peek()) {
                self.c.pos += 1;
            }
            params += 1;
            let param = &self.c.s[p..self.c.pos];
            if yaml && params == 1 {
                version_ok = is_version(param);
            } else if name == b"TAG" {
                tag_ok &= match params {
                    1 => is_tag_handle(param),
                    2 => is_tag_prefix(param),
                    _ => true,
                };
            }
        }
        let end = self.c.pos;
        self.c.skip_ws_to_eol(true)?;
        if (yaml && (params != 1 || !version_ok)) || (name == b"TAG" && (params != 2 || !tag_ok)) {
            return err(start, "invalid directive parameters");
        }
        let mut t = Token::new(Kind::Directive, start, end);
        t.simple = yaml;
        self.push(t);
        Ok(())
    }

    fn fetch_flow_collection_start(&mut self, kind: Kind) -> Result<()> {
        self.save_simple_key();
        self.roll_one_col_indent();
        self.simple_keys.push(SimpleKey::default());
        self.flow_seq.push(kind == Kind::FlowSeqStart);
        self.flow_level += 1;
        self.simple_key_allowed = true;
        let start = self.c.pos;
        self.c.pos += 1;
        self.c.skip_ws_to_eol(true)?;
        self.push(Token::new(kind, start, start + 1));
        Ok(())
    }

    fn fetch_flow_collection_end(&mut self, kind: Kind) -> Result<()> {
        if self.flow_level == 0 {
            return err(self.c.pos, "a closing bracket without an opening one");
        }
        self.remove_simple_key()?;
        self.flow_level -= 1;
        self.simple_keys.pop();
        self.flow_seq.pop();
        self.simple_key_allowed = false;
        let start = self.c.pos;
        self.c.pos += 1;
        self.c.skip_ws_to_eol(true)?;
        if self.flow_level > 0 {
            self.adjacent_value_allowed_at = self.c.pos;
        }
        self.push(Token::new(kind, start, start + 1));
        Ok(())
    }

    fn fetch_flow_entry(&mut self) -> Result<()> {
        self.remove_simple_key()?;
        self.simple_key_allowed = true;
        let start = self.c.pos;
        self.c.pos += 1;
        self.c.skip_ws_to_eol(true)?;
        self.push(Token::new(Kind::FlowEntry, start, start + 1));
        Ok(())
    }

    fn fetch_block_entry(&mut self) -> Result<()> {
        let start = self.c.pos;
        if self.flow_level > 0 {
            return err(start, "'-' is only valid in block context");
        }
        if !self.simple_key_allowed {
            return err(start, "a sequence entry is not allowed here");
        }
        let lead = self.lead_here();
        let col = self.c.col();
        self.c.pos += 1;
        self.roll_indent(col, None, Kind::BlockSeqStart, start);
        let (tabs, _) = self.c.skip_ws_to_eol(true)?;
        if tabs && self.c.peek() == b'-' && is_blankz(self.c.at(1)) {
            return err(self.c.pos, "'-' must be followed by a space");
        }
        if is_break(self.c.peek()) || is_flow(self.c.peek()) {
            self.roll_one_col_indent();
        }
        self.remove_simple_key()?;
        self.simple_key_allowed = true;
        let mut t = Token::new(Kind::BlockEntry, start, start + 1);
        t.lead = lead;
        t.line_start = self.c.line_start;
        self.push(t);
        Ok(())
    }

    /// The explicit key indicator `?`.
    fn fetch_key(&mut self) -> Result<()> {
        let start = self.c.pos;
        let line_start = self.c.line_start;
        let lead = self.lead_here();
        if self.flow_level == 0 {
            if !self.simple_key_allowed {
                return err(start, "a mapping key is not allowed here");
            }
            self.roll_indent(self.c.col(), None, Kind::BlockMapStart, start);
        }
        self.remove_simple_key()?;
        self.simple_key_allowed = self.flow_level == 0;
        self.c.pos += 1;
        if self.flow_level == 0 {
            self.skip_yaml_whitespace()?;
            if self.c.peek() == b'\t' {
                return err(self.c.pos, "tabs are not allowed here");
            }
        } else {
            self.skip_to_next_token()?;
        }
        let mut t = Token::new(Kind::Key, start, start + 1);
        t.lead = lead;
        t.line_start = line_start;
        self.push(t);
        Ok(())
    }

    fn skip_yaml_whitespace(&mut self) -> Result<()> {
        let mut need = true;
        loop {
            match self.c.peek() {
                b' ' => {
                    self.c.pos += 1;
                    need = false;
                }
                b'\n' | b'\r' => {
                    self.line_break();
                    need = false;
                }
                b'#' => self.comment()?,
                _ => break,
            }
        }
        if need && !self.c.at_end() {
            return err(self.c.pos, "expected whitespace");
        }
        Ok(())
    }

    /// The value indicator `:`.
    fn fetch_value(&mut self) -> Result<()> {
        let start = self.c.pos;
        let col = self.c.col();
        let level = self.simple_keys.len() - 1;
        if level > 0 && self.simple_keys[level].possible && !self.key_fits(level) {
            if self.simple_keys[level].required {
                return err(start, "expected ':' after a mapping key");
            }
            self.simple_keys[level].possible = false;
            self.possible -= 1;
        }
        let sk = self.simple_keys[level];
        let line_start = self.c.line_start;
        self.c.pos += 1;
        let tab_separated = self.c.peek() == b'\t' && !self.c.skip_ws_to_eol(true)?.1;
        if tab_separated && self.c.peek() == b'-' && is_blankz(self.c.at(1)) {
            return err(self.c.pos, "':' must be followed by a space");
        }
        if sk.possible {
            // The key of a single-pair mapping in a flow sequence must be
            // on the line of its ':'.
            if self.flow_seq.last() == Some(&true) && sk.line_start < self.c.line_start {
                return err(
                    start,
                    "the key of a pair in a flow sequence must be on one line",
                );
            }
            let mut key = Token::new(Kind::Key, sk.pos, sk.pos);
            key.lead = sk.lead;
            key.line_start = sk.line_start;
            self.insert(sk.token_number, key);
            self.roll_indent(
                sk.pos - sk.line_start,
                Some(sk.token_number),
                Kind::BlockMapStart,
                sk.pos,
            );
            self.roll_one_col_indent();
            if let Some(k) = self.simple_keys.last_mut() {
                k.possible = false;
                self.possible -= 1;
            }
            self.simple_key_allowed = false;
        } else {
            if self.flow_level == 0 {
                if !self.simple_key_allowed {
                    return err(start, "a mapping value is not allowed here");
                }
                self.roll_indent(col, None, Kind::BlockMapStart, start);
            }
            self.roll_one_col_indent();
            self.simple_key_allowed = self.flow_level == 0 && !tab_separated;
        }
        let mut t = Token::new(Kind::Value, start, start + 1);
        t.line_start = line_start;
        self.push(t);
        Ok(())
    }

    fn fetch_anchor(&mut self, kind: Kind) -> Result<()> {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let start = self.c.pos;
        self.c.pos += 1;
        while !is_blankz(self.c.peek()) && !is_flow(self.c.peek()) && !self.c.is_bom() {
            self.c.pos += 1;
        }
        if self.c.pos == start + 1 {
            return err(start, "expected an anchor or alias name");
        }
        let end = self.c.pos;
        self.push(Token::new(kind, start, end));
        Ok(())
    }

    fn fetch_tag(&mut self) -> Result<()> {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let start = self.c.pos;
        if self.c.at(1) == b'<' {
            self.c.pos += 2;
            loop {
                let ch = self.c.peek();
                if ch == b'%' {
                    self.uri_escape(start)?;
                } else if is_tag_char(ch) || matches!(ch, b'!' | b',' | b'[' | b']') {
                    self.c.pos += 1;
                } else {
                    break;
                }
            }
            if self.c.peek() != b'>' {
                return err(start, "expected '>' at the end of a verbatim tag");
            }
            self.c.pos += 1;
        } else {
            self.c.pos += 1;
            while is_word(self.c.peek()) {
                self.c.pos += 1;
            }
            let named_handle = self.c.peek() == b'!';
            if named_handle {
                self.c.pos += 1;
            }
            let suffix = self.c.pos;
            loop {
                let ch = self.c.peek();
                if ch == b'%' {
                    self.uri_escape(start)?;
                } else if is_tag_char(ch) {
                    self.c.pos += 1;
                } else {
                    break;
                }
            }
            if named_handle && self.c.pos == suffix {
                return err(start, "expected a tag suffix");
            }
        }
        let ch = self.c.peek();
        if !(is_blankz(ch) || (self.flow_level > 0 && is_flow(ch))) {
            return err(start, "expected whitespace or a line break after a tag");
        }
        let end = self.c.pos;
        self.push(Token::new(Kind::Tag, start, end));
        Ok(())
    }

    /// A `%XX` escape in a tag: one to four of them make one UTF-8
    /// character.
    fn uri_escape(&mut self, start: usize) -> Result<()> {
        let mut bytes = [0u8; 4];
        let mut width = 1;
        let mut i = 0;
        while i < width {
            let hex = |b: u8| (b as char).to_digit(16);
            let (Some(hi), Some(lo), b'%') = (hex(self.c.at(1)), hex(self.c.at(2)), self.c.peek())
            else {
                return err(start, "invalid URI escape in a tag");
            };
            bytes[i] = (hi * 16 + lo) as u8;
            if i == 0 {
                width = match bytes[0] {
                    0x00..=0x7F => 1,
                    0xC0..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    0xF0..=0xF7 => 4,
                    _ => return err(start, "invalid URI escape in a tag"),
                };
            }
            self.c.pos += 3;
            i += 1;
        }
        if std::str::from_utf8(&bytes[..width]).is_err() {
            return err(start, "invalid URI escape in a tag");
        }
        Ok(())
    }

    fn fetch_block_scalar(&mut self) -> Result<()> {
        self.save_simple_key();
        self.simple_key_allowed = true;
        self.unroll_non_block_indents();
        let start = self.c.pos;
        let line_start = self.c.line_start;
        let b = scalar::block(&mut self.c, self.indent, None)?;
        let mut t = Token::new(Kind::Block, start, b.end);
        t.line_start = line_start;
        t.indent = self.indent;
        self.push(t);
        Ok(())
    }

    fn fetch_flow_scalar(&mut self, single: bool) -> Result<()> {
        self.save_simple_key();
        self.simple_key_allowed = false;
        let start = self.c.pos;
        let line_start = self.c.line_start;
        let q = scalar::quoted(&mut self.c, self.indent, single, None)?;
        self.c.skip_ws_to_eol(true)?;
        let ok = match self.c.peek() {
            b',' | b'}' | b']' => self.flow_level > 0,
            b':' => self.flow_level > 0 || start >= self.c.line_start,
            ch => is_breakz(ch),
        };
        if !ok {
            return err(self.c.pos, "unexpected content after a quoted scalar");
        }
        self.skip_to_next_token()?;
        self.adjacent_value_allowed_at = self.c.pos;
        let kind = if single { Kind::Single } else { Kind::Double };
        let mut t = Token::new(kind, start, q.end);
        t.simple = q.simple;
        t.line_start = line_start;
        t.indent = self.indent;
        self.push(t);
        Ok(())
    }

    fn fetch_plain_scalar(&mut self) -> Result<()> {
        self.save_simple_key();
        self.simple_key_allowed = false;
        self.unroll_non_block_indents();
        let indent = self.indent + 1;
        let flow = self.flow_level > 0;
        let start = self.c.pos;
        if flow && (self.c.col() as isize) < indent {
            return err(start, "invalid indentation in a flow collection");
        }
        let mut end = start;
        let mut simple = true;
        // After a line break, before more content.
        let mut leading = false;
        // Blanks after content on the same line.
        let mut spaced = false;
        loop {
            let ch = self.c.peek();
            if ch == b'#' || (self.c.col() == 0 && self.c.is_document_indicator()) {
                if ch == b'#' && end > start && spaced && !flow {
                    self.interrupted_plain_by_comment = Some(self.c.pos);
                }
                break;
            }
            if flow && end == start && ch == b'-' && is_flow(self.c.at(1)) {
                return err(
                    self.c.pos,
                    "a plain scalar cannot start with '-' and a flow indicator",
                );
            }
            if !is_blankz(ch) && can_be_plain(&self.c, flow) {
                if leading {
                    simple = false;
                    leading = false;
                }
                spaced = false;
                self.c.pos += 1;
                loop {
                    self.c.skip_plain_run(flow);
                    if matches!(self.c.peek(), b':' | 0xEF) && can_be_plain(&self.c, flow) {
                        self.c.pos += 1;
                        continue;
                    }
                    break;
                }
                end = self.c.pos;
            }
            if !is_blank(self.c.peek()) && !is_break(self.c.peek()) {
                break;
            }
            loop {
                let ch = self.c.peek();
                if ch == b' ' {
                    spaced |= !leading;
                    self.c.skip_spaces();
                } else if ch == b'\t' {
                    if !leading {
                        spaced = true;
                        self.c.pos += 1;
                    } else if (self.c.col() as isize) < indent {
                        self.c.skip_ws_to_eol(true)?;
                        if !is_breakz(self.c.peek()) {
                            return err(start, "found a tab in the indentation of a plain scalar");
                        }
                    } else {
                        self.c.pos += 1;
                    }
                } else if is_break(ch) {
                    self.c.skip_break();
                    spaced = false;
                    leading = true;
                } else {
                    break;
                }
            }
            if !flow && (self.c.col() as isize) < indent {
                break;
            }
        }
        if leading {
            self.simple_key_allowed = true;
        }
        if end == start {
            return err(start, "unexpected end of a plain scalar");
        }
        let mut t = Token::new(Kind::Plain, start, end);
        t.simple = simple;
        self.push(t);
        Ok(())
    }
}

/// Whether the character at the cursor can be in a plain scalar.
fn can_be_plain(c: &Cursor<'_>, flow: bool) -> bool {
    let ch = c.peek();
    if c.is_bom() {
        false
    } else if ch == b':' {
        let nc = c.at(1);
        !(is_blankz(nc) || (flow && is_flow(nc)))
    } else {
        !(flow && is_flow(ch))
    }
}

/// `MAJOR.MINOR`.
/// `!`, `!!` or `!word!`.
fn is_tag_handle(s: &[u8]) -> bool {
    match s {
        [b'!'] | [b'!', b'!'] => true,
        [b'!', word @ .., b'!'] => word.iter().all(|&b| is_word(b)),
        _ => false,
    }
}

/// A local prefix (`!` and URI characters) or a global one (a tag
/// character and URI characters). `%` starts an escape of two hex digits.
fn is_tag_prefix(s: &[u8]) -> bool {
    let uri = |b: u8| is_tag_char(b) || matches!(b, b'!' | b',' | b'[' | b']');
    let first_ok = match s.first() {
        Some(&b) => b == b'!' || is_tag_char(b),
        None => false,
    };
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' {
            if !(s.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
            {
                return false;
            }
            i += 3;
        } else if uri(s[i]) {
            i += 1;
        } else {
            return false;
        }
    }
    first_ok
}

fn is_version(s: &[u8]) -> bool {
    match s.iter().position(|&b| b == b'.') {
        Some(dot) => {
            let (major, minor) = (&s[..dot], &s[dot + 1..]);
            !major.is_empty()
                && !minor.is_empty()
                && major.iter().all(u8::is_ascii_digit)
                && minor.iter().all(u8::is_ascii_digit)
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token: kind, start, end, lead.
    type Seen = (Kind, usize, usize, usize);

    /// The tokens of an input and the error.
    fn tokens(input: &[u8], move_limit: usize) -> (Vec<Seen>, Option<Error>) {
        let mut sc = Scanner::new(input);
        sc.move_limit = move_limit;
        let mut out = Vec::new();
        loop {
            match sc.peek() {
                Ok(t) => {
                    out.push((t.kind, t.start, t.end, t.lead));
                    sc.skip();
                    if t.kind == Kind::StreamEnd {
                        return (out, None);
                    }
                }
                Err(e) => return (out, Some(e)),
            }
        }
    }

    /// Neon H-2: a token that waits beside the queue comes at the place
    /// where an insert into the queue puts it.
    #[test]
    fn tokens_beside_the_queue_keep_their_place() {
        let mut inputs: Vec<Vec<u8>> = [
            "{{{a}:1}:1}",
            "[ {a}: 1, { {b}: 2 } : 3 ]",
            "{ a: 1, {b: 2}: 3, [c]: 4 }",
            "x: { {a: [b, {c: d}]}: e, f: g }\ny: &a { !t k: v }\n",
            "{ ? a : b, &x {c}: *x, \"q\": 'r' }",
            "- {a: {b: {c: 1}}}: x\n",
            "{ {a}: 1, {b",
        ]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
        inputs.extend(
            crate::yaml::tests::suite()
                .into_iter()
                .map(|(_, _, input)| input),
        );
        for input in inputs {
            let (want, want_error) = tokens(&input, usize::MAX);
            let (got, got_error) = tokens(&input, 0);
            assert_eq!(got, want, "{:?}", String::from_utf8_lossy(&input));
            assert_eq!(
                got_error.map(|e| (e.offset, e.msg)),
                want_error.map(|e| (e.offset, e.msg)),
                "{:?}",
                String::from_utf8_lossy(&input)
            );
        }
    }
}
