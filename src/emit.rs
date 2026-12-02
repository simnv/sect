//! The structured-mode emitter, shared by all formats: it turns the members
//! of a [`Selection`](crate::format::Selection) into output lines and gives
//! them to the [`Sink`], which does the line filters, line numbers, color,
//! the count, `-l` and the write.
//!
//! - **Line expansion.** If only spaces or tabs are before a member on its
//!   first line, and after its last byte the line holds only spaces, tabs,
//!   a separator `,` (JSON, TOML, YAML flow) and a `#` comment (TOML,
//!   YAML), the member
//!   prints as its complete source lines. If not, it prints as its bytes
//!   and LF; a member with more than one line gets blanks up to the column
//!   of its start before its first line (spec 7).
//! - **`-v`.** The input without the members. A member that fills complete
//!   lines goes with its lines; in JSON, if it was the last member of its
//!   container, the `,` that is then left before it goes too. A member
//!   inside a line goes with one adjacent `,` (JSON, TOML, YAML: the one
//!   after it, else the one before it), so that the document stays valid where
//!   possible. In XML no character data goes with a member.
//! - **`-n`.** The input line number of each output line, `N:` for a line
//!   that holds a hit, `N-` for the others (and for all lines of `-v`).
//!
//! The output borrows the input: padding and an added LF are separate parts
//! of a line ([`Sink::line_parts`], [`Sink::bulk_parts`]). Line starts and
//! columns are cached across the members, which come in input order, so the
//! time is linear also for many members on one long line.

use std::io::{self, Write};
use std::ops::Range;

use memchr::{memchr, memrchr};

use crate::detect::Kind;
use crate::highlight::Span;
use crate::lines::line_end;
use crate::sink::Sink;

#[inline]
fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// The punctuation rules of a format.
#[derive(Clone, Copy, Debug)]
pub struct Syntax {
    /// `,` separates members (JSON, TOML arrays and inline tables, YAML
    /// flow collections).
    pub comma: bool,
    /// A `#` comment can follow a member on its line (TOML, YAML).
    pub comments: bool,
    /// Remove the `,` that the removal of a last member leaves (JSON).
    pub trailing_comma: bool,
    /// Block items: `- ` and `? ` marks can be before a member on its line
    /// (YAML).
    pub item_marks: bool,
}

impl Syntax {
    pub fn of(kind: Kind) -> Syntax {
        match kind {
            Kind::Json | Kind::Jsonl => Syntax {
                comma: true,
                comments: false,
                trailing_comma: true,
                item_marks: false,
            },
            Kind::Toml => Syntax {
                comma: true,
                comments: true,
                trailing_comma: false,
                item_marks: false,
            },
            Kind::Yaml => Syntax {
                comma: true,
                comments: true,
                trailing_comma: false,
                item_marks: true,
            },
            Kind::Xml => Syntax {
                comma: false,
                comments: false,
                trailing_comma: false,
                item_marks: false,
            },
        }
    }
}

/// The complete source lines of `member` if the expansion rule allows it,
/// and whether a `,` follows it on its last line. `start` is the start of
/// the line that holds `member.start`.
pub fn expand(
    doc: &[u8],
    member: &Range<usize>,
    start: usize,
    syntax: Syntax,
) -> Option<(Range<usize>, bool)> {
    if !doc[start..member.start].iter().all(|&b| is_blank(b)) {
        return None;
    }
    let mut i = member.end;
    let skip = |i: &mut usize| {
        while doc.get(*i).is_some_and(|&b| is_blank(b)) {
            *i += 1;
        }
    };
    skip(&mut i);
    let comma = syntax.comma && doc.get(i) == Some(&b',');
    if comma {
        i += 1;
        skip(&mut i);
    }
    let range = match doc.get(i) {
        None => start..doc.len(),
        Some(b'\n') => start..i + 1,
        Some(b'\r') if doc.get(i + 1) == Some(&b'\n') => start..i + 2,
        Some(b'#') if syntax.comments => start..line_end(doc, i),
        Some(_) => return None,
    };
    Some((range, comma))
}

/// The end of the last `- ` or `? ` mark if `doc[start..at]` (from a line
/// start to a member) holds only blanks and such marks, at least one.
fn after_item_marks(doc: &[u8], start: usize, at: usize) -> Option<usize> {
    let mut i = start;
    let mut mark = None;
    loop {
        while i < at && is_blank(doc[i]) {
            i += 1;
        }
        if i == at {
            return mark;
        }
        if matches!(doc[i], b'-' | b'?') && i + 1 < at && is_blank(doc[i + 1]) {
            i += 1;
            mark = Some(i);
        } else {
            return None;
        }
    }
}

/// Counts LF bytes. The plain loop compiles to vector code.
#[inline]
pub fn count_lf(bytes: &[u8]) -> u64 {
    bytes.iter().filter(|&&b| b == b'\n').count() as u64
}

/// The line number of a position, moved forward only.
pub struct LineCursor {
    pos: usize,
    line: u64,
}

impl LineCursor {
    /// `line` is the number of the line that starts at offset 0.
    pub fn new(line: u64) -> LineCursor {
        LineCursor { pos: 0, line }
    }

    /// The number of the line that holds `doc[pos]` (`pos` must not be
    /// before an earlier call's position).
    #[inline]
    pub fn line_at(&mut self, doc: &[u8], pos: usize) -> u64 {
        debug_assert!(pos >= self.pos);
        self.line += count_lf(&doc[self.pos..pos]);
        self.pos = pos;
        self.line
    }
}

/// The start of the line of a position, and the blanks for its column,
/// moved forward only: each byte of the input is scanned one time.
struct Columns {
    /// Scanned up to here.
    pos: usize,
    /// The start of the line that holds `pos`.
    start: usize,
    /// The blanks for the column of `pos` (filled only on request).
    pad: Vec<u8>,
    /// `pad` holds the blanks for `start..pad_pos`.
    pad_pos: usize,
    /// The first LF at or after `end_from` is at `end` (or the end of input).
    end_from: usize,
    end: usize,
}

impl Columns {
    fn new() -> Columns {
        Columns {
            pos: 0,
            start: 0,
            pad: Vec::new(),
            pad_pos: 0,
            end_from: 0,
            end: 0,
        }
    }

    /// The offset of the LF that ends the line of `doc[at]`, or the end of
    /// the input.
    fn end(&mut self, doc: &[u8], at: usize) -> usize {
        if !(self.end_from <= at && at <= self.end) {
            self.end = memchr(b'\n', &doc[at..]).map_or(doc.len(), |i| at + i);
            self.end_from = at;
        }
        self.end
    }

    /// The start of the line that holds `doc[at]`.
    fn start(&mut self, doc: &[u8], at: usize) -> usize {
        debug_assert!(at >= self.pos);
        if let Some(i) = memrchr(b'\n', &doc[self.pos..at]) {
            self.start = self.pos + i + 1;
        }
        self.pos = at;
        self.start
    }

    /// Blanks up to the column of `doc[at]`: a space for each character
    /// before it on its line, a tab for a tab. Call [`Columns::start`] for
    /// `at` first.
    fn pad(&mut self, doc: &[u8], at: usize) -> &[u8] {
        if self.pad_pos < self.start || self.pad_pos > at {
            self.pad.clear();
            self.pad_pos = self.start;
        }
        for &b in &doc[self.pad_pos..at] {
            match b {
                b'\t' => self.pad.push(b'\t'),
                0x80..=0xbf => {}
                _ => self.pad.push(b' '),
            }
        }
        self.pad_pos = at;
        &self.pad
    }
}

/// Reusable buffers of the emitter.
#[derive(Default)]
pub struct Emitter {
    /// Hits of one output line, relative to the line.
    spans: Vec<Range<usize>>,
    /// Ranges that `-v` removes.
    removed: Vec<Range<usize>>,
}

impl Emitter {
    /// Outputs the members of `doc` (default mode). `first_line` is the line
    /// number of `doc[0]`.
    #[allow(clippy::too_many_arguments)]
    pub fn selected<W: Write>(
        &mut self,
        doc: &[u8],
        members: &[Range<usize>],
        hits: &[Range<usize>],
        syntax: Syntax,
        first_line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let numbers = sink.line_numbers();
        let color = sink.colors();
        let plain = sink.plain();
        let lines = sink.wants_lines();
        let mut cursor = LineCursor::new(first_line);
        let mut columns = Columns::new();
        let mut next_hit = 0;
        let mut source = sink.syntax_highlighting().then(SourceStyles::default);
        for member in members {
            sink.section();
            if !lines {
                continue;
            }
            if sink.should_stop() {
                break;
            }
            let start = columns.start(doc, member.start);
            let (body, pad, term): (Range<usize>, &[u8], &[u8]) =
                match expand(doc, member, start, syntax) {
                    Some((range, _)) => (range, b"", b""),
                    None => {
                        // The member gets the line ending of its source
                        // line: in place if the line ends right after it.
                        let lf = columns.end(doc, member.end);
                        let cr = lf > member.end && doc[lf - 1] == b'\r';
                        let rest = lf - member.end - usize::from(cr);
                        // Spaces up to the column: a member with more lines,
                        // and in YAML a member after `- ` or `? ` marks.
                        let pad: &[u8] = if memchr(b'\n', &doc[member.clone()]).is_some()
                            || (syntax.item_marks
                                && after_item_marks(doc, start, member.start).is_some())
                        {
                            columns.pad(doc, member.start)
                        } else {
                            b""
                        };
                        if lf < doc.len() && rest == 0 {
                            (member.start..lf + 1, pad, b"")
                        } else if cr && lf < doc.len() {
                            (member.clone(), pad, b"\r\n")
                        } else {
                            (member.clone(), pad, b"\n")
                        }
                    }
                };
            if plain {
                sink.bulk_parts(&[pad, &doc[body], term])?;
                continue;
            }
            let mut number = if numbers {
                cursor.line_at(doc, body.start)
            } else {
                0
            };
            let mut at = body.start;
            while at < body.end {
                let end = line_end(&doc[..body.end], at);
                let first = at == body.start;
                let last = end == body.end;
                let offset = if first { pad.len() } else { 0 };
                while next_hit < hits.len() && hits[next_hit].end <= at {
                    next_hit += 1;
                }
                self.spans.clear();
                let mut matched = false;
                for hit in hits[next_hit..].iter().take_while(|h| h.start < end) {
                    matched = true;
                    if color {
                        let a = hit.start.max(at) - at + offset;
                        let b = hit.end.min(end) - at + offset;
                        self.spans.push(a..b);
                    }
                }
                let line = &doc[at..end];
                let parts: [&[u8]; 3] = [
                    if first { pad } else { b"" },
                    line,
                    if last { term } else { b"" },
                ];
                if let Some(source) = &mut source {
                    if sink.keeps_parts(&parts) {
                        source.project(doc, at..end, offset, sink);
                        sink.projected_line(
                            &parts,
                            number,
                            matched,
                            &source.projected,
                            Some(&self.spans),
                        )?;
                        source.projected.clear();
                    }
                } else {
                    sink.line_parts(&parts, number, matched, Some(&self.spans))?;
                }
                number += 1;
                at = end;
            }
        }
        if let Some(source) = source {
            source.finish(doc, sink);
        }
        Ok(())
    }

    /// Outputs one complete JSON Lines record (`-w`): `record` is its
    /// line with the line ending, `hits` are offsets in it. A record at the
    /// end of input with no line ending gets LF.
    pub fn record<W: Write>(
        &mut self,
        record: &[u8],
        hits: &[Range<usize>],
        number: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        sink.section();
        if !sink.wants_lines() {
            return Ok(());
        }
        let term: &[u8] = if record.ends_with(b"\n") { b"" } else { b"\n" };
        if sink.plain() {
            return sink.bulk_parts(&[record, term]);
        }
        self.spans.clear();
        if sink.colors() {
            self.spans.extend(hits.iter().cloned());
        }
        if sink.syntax_highlighting() {
            let parts = [record, term];
            if !sink.keeps_parts(&parts) {
                sink.highlight_skip(record);
                return Ok(());
            }
            let mut source = SourceStyles::default();
            source.project(record, 0..record.len(), 0, sink);
            sink.projected_line(&parts, number, true, &source.projected, Some(&self.spans))
        } else {
            sink.line_parts(&[record, term], number, true, Some(&self.spans))
        }
    }

    /// Outputs `doc[..upto]` without the members (`-v`). `first_line` is the
    /// line number of `doc[0]`. `matched` is the `-n` mark of all lines.
    #[allow(clippy::too_many_arguments)]
    pub fn inverted<W: Write>(
        &mut self,
        doc: &[u8],
        members: &[Range<usize>],
        syntax: Syntax,
        upto: usize,
        first_line: u64,
        matched: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        self.removed.clear();
        let mut columns = Columns::new();
        let mut commas: Vec<usize> = Vec::new();
        for member in members {
            let start = columns.start(doc, member.start);
            let range = match expand(doc, member, start, syntax) {
                Some((range, comma)) => {
                    if syntax.trailing_comma
                        && !comma
                        && closes_container(doc, range.end)
                        && let Some(at) = comma_before(doc, range.start, &self.removed)
                    {
                        commas.push(at);
                    }
                    range
                }
                None => {
                    let (range, comma) = inline(doc, member, start, &self.removed, syntax);
                    commas.extend(comma);
                    range
                }
            };
            push_merged(&mut self.removed, range);
        }
        if !commas.is_empty() {
            for at in commas {
                self.removed.push(at..at + 1);
            }
            self.removed.sort_by_key(|r| r.start);
            let mut merged: Vec<Range<usize>> = Vec::with_capacity(self.removed.len());
            for range in self.removed.drain(..) {
                push_merged(&mut merged, range);
            }
            self.removed = merged;
        }
        let source = sink.syntax_highlighting().then(SourceStyles::default);
        let mut out = Kept {
            doc,
            sink,
            numbers: LineCursor::new(first_line),
            matched,
            pieces: Vec::new(),
            source,
            open: None,
        };
        let mut pos = 0;
        for range in &self.removed {
            if range.start >= upto {
                break;
            }
            out.keep(pos..range.start.min(upto))?;
            pos = range.end;
        }
        out.keep(pos..upto.max(pos))?;
        out.finish()
    }
}

fn push_merged(removed: &mut Vec<Range<usize>>, range: Range<usize>) {
    match removed.last_mut() {
        Some(last) if last.end >= range.start => {
            last.start = last.start.min(range.start);
            last.end = last.end.max(range.end);
        }
        _ => removed.push(range),
    }
}

/// True if the next non-blank byte at or after `at` closes a JSON container.
fn closes_container(doc: &[u8], at: usize) -> bool {
    let next = doc[at..].iter().find(|b| !b.is_ascii_whitespace());
    matches!(next, Some(b'}' | b']'))
}

/// The offset of a `,` that is the last non-blank byte before `at`, outside
/// the removed ranges (sorted, all before `at`).
fn comma_before(doc: &[u8], at: usize, removed: &[Range<usize>]) -> Option<usize> {
    let mut k = at;
    let mut idx = removed.len();
    loop {
        while k > 0 && doc[k - 1].is_ascii_whitespace() {
            k -= 1;
        }
        while idx > 0 && removed[idx - 1].start >= k {
            idx -= 1;
        }
        match idx.checked_sub(1).map(|i| &removed[i]) {
            Some(r) if r.end >= k => {
                k = r.start;
                idx -= 1;
            }
            _ => break,
        }
    }
    (k > 0 && doc[k - 1] == b',').then(|| k - 1)
}

/// The removal range of a member inside a line: with the `,` after it (and
/// the spaces after that), else with the `,` before it on its line, if the
/// format has `,` separators. A `,` before it can be before an adjacent
/// removed range. In JSON a `,` on an earlier line is returned apart, to be
/// removed alone (the line layout stays).
fn inline(
    doc: &[u8],
    member: &Range<usize>,
    start: usize,
    removed: &[Range<usize>],
    syntax: Syntax,
) -> (Range<usize>, Option<usize>) {
    // YAML: a member after a `- ` mark that ends its line goes with the
    // blanks before it; the mark stays (spec 7).
    if syntax.item_marks
        && let Some(mark) = after_item_marks(doc, start, member.start)
    {
        let mut i = member.end;
        while doc.get(i).is_some_and(|&b| is_blank(b)) {
            i += 1;
        }
        if matches!(doc.get(i), None | Some(b'\n' | b'\r')) {
            return (mark..i, None);
        }
    }
    if !syntax.comma {
        return (member.clone(), None);
    }
    let mut i = member.end;
    while doc.get(i).is_some_and(|&b| is_blank(b)) {
        i += 1;
    }
    if doc.get(i) == Some(&b',') {
        i += 1;
        while doc.get(i).is_some_and(|&b| is_blank(b)) {
            i += 1;
        }
        return (member.start..i, None);
    }
    let mut k = member.start;
    loop {
        while k > 0 && is_blank(doc[k - 1]) {
            k -= 1;
        }
        match removed.last() {
            Some(last) if last.start < k && last.end >= k => k = last.start,
            _ => break,
        }
    }
    if k > 0 && doc[k - 1] == b',' {
        return (k - 1..member.end, None);
    }
    let earlier = if syntax.trailing_comma {
        comma_before(doc, k, removed)
    } else {
        None
    };
    (member.clone(), earlier)
}

/// Scan each source line once. Reuse its spans if two printed parts share
/// the line. Project each span onto the bytes that the output keeps.
#[derive(Default)]
struct SourceStyles {
    start: usize,
    next: usize,
    index: usize,
    projected: Vec<Span>,
    pieces: Vec<Range<usize>>,
}

impl SourceStyles {
    fn project<W: Write>(
        &mut self,
        doc: &[u8],
        range: Range<usize>,
        offset: usize,
        sink: &mut Sink<W>,
    ) {
        let spans = if range.start >= self.next {
            self.start = memrchr(b'\n', &doc[self.next..range.start])
                .map_or(self.next, |lf| self.next + lf + 1);
            sink.highlight_skip(&doc[self.next..self.start]);
            self.next = line_end(doc, self.start);
            self.index = 0;
            sink.highlight_scan(&doc[self.start..self.next])
        } else {
            sink.highlight_spans()
        };
        let start = range.start - self.start;
        let end = range.end - self.start;
        while self.index < spans.len() {
            let span = &spans[self.index];
            if span.range.start >= end {
                break;
            }
            let a = span.range.start.max(start);
            let b = span.range.end.min(end);
            if a < b {
                self.projected.push(Span::new(
                    offset + a - start,
                    offset + b - start,
                    span.class,
                ));
            }
            if span.range.end > end {
                break;
            }
            self.index += 1;
        }
    }

    fn pass<W: Write>(
        &mut self,
        doc: &[u8],
        range: Range<usize>,
        number: u64,
        matched: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        sink.highlight_skip(&doc[self.next..range.start]);
        self.next = range.end;
        sink.lines(&doc[range], number, matched)
    }

    fn finish<W: Write>(self, doc: &[u8], sink: &mut Sink<W>) {
        sink.highlight_skip(&doc[self.next..]);
    }
}

/// Writes the kept pieces of `-v` as complete output lines. An output line
/// made of more than one piece goes to the sink as borrowed parts.
struct Kept<'a, 'b, W: Write> {
    doc: &'a [u8],
    sink: &'b mut Sink<W>,
    numbers: LineCursor,
    matched: bool,
    /// The pieces of the open output line.
    pieces: Vec<&'a [u8]>,
    source: Option<SourceStyles>,
    /// The line number of the open output line.
    open: Option<u64>,
}

impl<W: Write> Kept<'_, '_, W> {
    fn number(&mut self, pos: usize) -> u64 {
        if self.sink.line_numbers() {
            self.numbers.line_at(self.doc, pos)
        } else {
            0
        }
    }

    fn push_piece(&mut self, range: Range<usize>) {
        if let Some(source) = &mut self.source {
            source.pieces.push(range.clone());
        }
        self.pieces.push(&self.doc[range]);
    }

    fn flush_open(&mut self, number: u64) -> io::Result<()> {
        self.open = None;
        if let Some(source) = &mut self.source {
            if self.sink.keeps_parts(&self.pieces) {
                let mut pieces = std::mem::take(&mut source.pieces);
                let mut offset = 0;
                for range in pieces.drain(..) {
                    let len = range.len();
                    source.project(self.doc, range, offset, self.sink);
                    offset += len;
                }
                source.pieces = pieces;
                self.sink.projected_line(
                    &self.pieces,
                    number,
                    self.matched,
                    &source.projected,
                    None,
                )?;
                source.projected.clear();
            } else {
                source.pieces.clear();
            }
        } else {
            self.sink
                .line_parts(&self.pieces, number, self.matched, None)?;
        }
        self.pieces.clear();
        Ok(())
    }

    fn keep(&mut self, range: Range<usize>) -> io::Result<()> {
        let doc = self.doc;
        let (mut a, b) = (range.start, range.end);
        if a >= b {
            return Ok(());
        }
        if let Some(number) = self.open {
            match memchr(b'\n', &doc[a..b]) {
                Some(i) => {
                    self.push_piece(a..a + i + 1);
                    self.flush_open(number)?;
                    a += i + 1;
                }
                None => {
                    self.push_piece(a..b);
                    return Ok(());
                }
            }
        } else if a > 0 && doc[a - 1] != b'\n' {
            // The piece starts inside a line, after a removed range.
            let number = self.number(a);
            match memchr(b'\n', &doc[a..b]) {
                Some(i) => {
                    if self.source.is_some() {
                        self.push_piece(a..a + i + 1);
                        self.flush_open(number)?;
                    } else {
                        self.sink
                            .line_parts(&[&doc[a..a + i + 1]], number, self.matched, None)?;
                    }
                    a += i + 1;
                }
                None => {
                    self.push_piece(a..b);
                    self.open = Some(number);
                    return Ok(());
                }
            }
        }
        if a >= b {
            return Ok(());
        }
        let tail = match memrchr(b'\n', &doc[a..b]) {
            Some(i) => {
                let number = self.number(a);
                if let Some(source) = &mut self.source {
                    source.pass(doc, a..a + i + 1, number, self.matched, self.sink)?;
                } else {
                    self.sink.lines(&doc[a..a + i + 1], number, self.matched)?;
                }
                a + i + 1
            }
            None => a,
        };
        if tail < b {
            let number = self.number(tail);
            self.push_piece(tail..b);
            self.open = Some(number);
        }
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        if let Some(number) = self.open
            && !self.pieces.is_empty()
        {
            self.flush_open(number)?;
        }
        if let Some(source) = self.source.take() {
            source.finish(self.doc, self.sink);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::sink::{Count, SinkOptions};

    const JSON: Syntax = Syntax {
        comma: true,
        comments: false,
        trailing_comma: true,
        item_marks: false,
    };
    const TOML: Syntax = Syntax {
        comma: true,
        comments: true,
        trailing_comma: false,
        item_marks: false,
    };
    const XML: Syntax = Syntax {
        comma: false,
        comments: false,
        trailing_comma: false,
        item_marks: false,
    };

    #[test]
    fn item_marks() {
        let mark = |s: &str| {
            let at = s.find('|').unwrap();
            let doc = s.replace('|', "");
            after_item_marks(doc.as_bytes(), 0, at)
        };
        assert_eq!(mark("- |a: 1"), Some(1));
        assert_eq!(mark("  - ? |a"), Some(5));
        assert_eq!(mark("- -\t|a"), Some(3));
        assert_eq!(mark("  |a"), None);
        assert_eq!(mark("-|a"), None);
        assert_eq!(mark("- [|a"), None);
        assert_eq!(mark("x: |a"), None);
    }

    fn exp(doc: &[u8], member: Range<usize>, syntax: Syntax) -> Option<Range<usize>> {
        let start = memrchr(b'\n', &doc[..member.start]).map_or(0, |i| i + 1);
        expand(doc, &member, start, syntax).map(|(r, _)| r)
    }

    fn sink(numbers: bool) -> Sink<Vec<u8>> {
        Sink::new(
            Vec::new(),
            SinkOptions {
                line_numbers: numbers,
                ..SinkOptions::default()
            },
        )
    }

    fn out(s: Sink<Vec<u8>>) -> String {
        let mut s = s;
        String::from_utf8(std::mem::take(s.writer_mut())).unwrap()
    }

    fn sel(doc: &str, members: &[Range<usize>], numbers: bool) -> String {
        let mut s = sink(numbers);
        Emitter::default()
            .selected(doc.as_bytes(), members, members, JSON, 1, &mut s)
            .unwrap();
        out(s)
    }

    fn inv(doc: &str, members: &[Range<usize>]) -> String {
        let mut s = sink(false);
        Emitter::default()
            .inverted(doc.as_bytes(), members, JSON, doc.len(), 1, false, &mut s)
            .unwrap();
        out(s)
    }

    fn span(doc: &str, piece: &str) -> Range<usize> {
        let start = doc.find(piece).unwrap();
        start..start + piece.len()
    }

    #[test]
    fn expansion_rule() {
        let doc = b"{\n  \"a\": 1,\n  \"b\": [1,\n    2] , \n  \"c\": 3 # x\n}";
        let at = |p: &[u8]| {
            let s = doc.windows(p.len()).position(|w| w == p).unwrap();
            s..s + p.len()
        };
        assert_eq!(exp(doc, at(b"\"a\": 1"), JSON), Some(2..12));
        assert_eq!(exp(doc, at(b"\"b\": [1,\n    2]"), JSON), Some(12..33));
        assert_eq!(exp(doc, at(b"\"c\": 3"), JSON), None);
        assert_eq!(exp(doc, at(b"\"c\": 3"), TOML), Some(33..46));
        assert_eq!(exp(doc, at(b"1"), JSON), None);
        assert_eq!(exp(b"x\r\n", 0..1, JSON), Some(0..3));
        assert_eq!(exp(b" x", 1..2, JSON), Some(0..2));
        assert_eq!(exp(b"x\r", 0..1, JSON), None);
        // A comma is not a separator in XML (review).
        assert_eq!(exp(b"<r>\n<a/>,\n</r>", 4..8, XML), None);
        assert_eq!(exp(b"<r>\n<a/>,\n</r>", 4..8, JSON), Some(4..10));
    }

    #[test]
    fn highlight_scans_removed_bytes_and_projects_source_lines() {
        use crate::highlight::{Class, Theme, test_scanner::Scanner};

        let doc = "{\n  \"skip\": \"OPEN!\",\n  \"first\": 1, \"second\": 2\n}\n";
        for invert in [false, true] {
            let trace = std::rc::Rc::default();
            let mut s = Sink::new(
                Vec::new(),
                SinkOptions {
                    color: true,
                    syntax_highlight: Some(None),
                    ..SinkOptions::default()
                },
            );
            s.set_test_scanner(Box::new(Scanner {
                trace: std::rc::Rc::clone(&trace),
                word: b"OPEN!",
                active: false,
            }));
            let mut e = Emitter::default();
            if invert {
                e.inverted(
                    doc.as_bytes(),
                    &[span(doc, "\"skip\": \"OPEN!\"")],
                    JSON,
                    doc.len(),
                    1,
                    false,
                    &mut s,
                )
                .unwrap();
            } else {
                e.selected(
                    doc.as_bytes(),
                    &[span(doc, "\"first\": 1"), span(doc, "\"second\": 2")],
                    &[],
                    JSON,
                    1,
                    &mut s,
                )
                .unwrap();
            }
            let trace = trace.borrow();
            assert_eq!(trace.seen, doc.as_bytes());
            assert!(
                !trace
                    .printed
                    .iter()
                    .any(|line| line.windows(5).any(|p| p == b"OPEN!"))
            );
            assert_eq!(
                trace
                    .printed
                    .iter()
                    .filter(|line| line.starts_with(b"  \"first"))
                    .count(),
                1
            );
            let result = out(s);
            let style = Theme::DARK.style(Class::Comment);
            assert!(result.as_bytes().windows(style.len()).any(|w| w == style));
        }
    }

    #[test]
    fn selected_lines_and_member_bytes() {
        let doc = "{\n  \"a\": 1,\n  \"b\": {\"c\": 2}\n}\n";
        assert_eq!(sel(doc, &[span(doc, "\"a\": 1")], false), "  \"a\": 1,\n");
        assert_eq!(sel(doc, &[span(doc, "\"c\": 2")], false), "\"c\": 2\n");
        let one = "{\"a\":1,\"b\":2}";
        assert_eq!(
            sel(one, &[span(one, "\"a\":1"), span(one, "\"b\":2")], false),
            "\"a\":1\n\"b\":2\n"
        );
        // The LF after a member is used in place.
        assert_eq!(sel("[1\n]", &[1..2], false), "1\n");
    }

    #[test]
    fn a_member_inside_a_line_keeps_its_column() {
        let doc = "[ {\"a\": 1,\n    \"b\": 2} ]\n";
        let item = span(doc, "{\"a\": 1,\n    \"b\": 2}");
        assert_eq!(
            sel(doc, std::slice::from_ref(&item), false),
            "  {\"a\": 1,\n    \"b\": 2}\n"
        );
        // One line only: no padding.
        let one = "[ {\"a\": 1} ]\n";
        assert_eq!(sel(one, &[span(one, "{\"a\": 1}")], false), "{\"a\": 1}\n");
        // A tab stays a tab; a multi-byte character is one space.
        let doc = "\té: [1,\n  2]";
        assert_eq!(
            sel(doc, &[span(doc, "[1,\n  2]")], false),
            "\t   [1,\n  2]\n"
        );
        // Line numbers and hit colors follow the padding.
        let doc = "- a: {x: 1,\n    y: 2}\n";
        let member = span(doc, "a: {x: 1,\n    y: 2}");
        let hit = span(doc, "y");
        let mut s = Sink::new(
            Vec::new(),
            SinkOptions {
                line_numbers: true,
                color: true,
                ..SinkOptions::default()
            },
        );
        Emitter::default()
            .selected(doc.as_bytes(), &[member], &[hit], JSON, 1, &mut s)
            .unwrap();
        assert_eq!(out(s), "1-  a: {x: 1,\n2:    \x1b[1;31my\x1b[0m: 2}\n");
        let doc = "- a: {x: 1,\n    y: 2}\n";
        let member = span(doc, "a: {x: 1,\n    y: 2}");
        let hit = span(doc, "a");
        let mut s = Sink::new(
            Vec::new(),
            SinkOptions {
                color: true,
                ..SinkOptions::default()
            },
        );
        Emitter::default()
            .selected(doc.as_bytes(), &[member], &[hit], JSON, 1, &mut s)
            .unwrap();
        assert_eq!(out(s), "  \x1b[1;31ma\x1b[0m: {x: 1,\n    y: 2}\n");
    }

    #[test]
    fn selected_numbers_mark_hit_lines() {
        let doc = "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n";
        let mut s = sink(true);
        let member = span(doc, "\"a\": {\n    \"b\": 1\n  }");
        let hit = span(doc, "1");
        Emitter::default()
            .selected(doc.as_bytes(), &[member], &[hit], JSON, 1, &mut s)
            .unwrap();
        assert_eq!(out(s), "2-  \"a\": {\n3:    \"b\": 1\n4-  }\n");
    }

    #[test]
    fn count_counts_members() {
        let mut s = Sink::new(
            Vec::new(),
            SinkOptions {
                count: Some(Count::Sections),
                ..SinkOptions::default()
            },
        );
        s.start_file(b"x");
        Emitter::default()
            .selected(b"[1,2]", &[1..2, 3..4], &[], JSON, 1, &mut s)
            .unwrap();
        assert!(s.end_file().unwrap());
        assert_eq!(out(s), "2\n");
    }

    #[test]
    fn inverted_removes_lines_and_one_comma() {
        let doc = "{\n  \"a\": 1,\n  \"b\": 2\n}\n";
        assert_eq!(inv(doc, &[span(doc, "\"a\": 1")]), "{\n  \"b\": 2\n}\n");
        let one = "{\"a\":1, \"b\":2, \"c\":3}";
        let (a, b, c) = (
            span(one, "\"a\":1"),
            span(one, "\"b\":2"),
            span(one, "\"c\":3"),
        );
        assert_eq!(inv(one, std::slice::from_ref(&a)), "{\"b\":2, \"c\":3}");
        assert_eq!(inv(one, std::slice::from_ref(&b)), "{\"a\":1, \"c\":3}");
        assert_eq!(inv(one, std::slice::from_ref(&c)), "{\"a\":1, \"b\":2}");
        assert_eq!(inv(one, &[b.clone(), c.clone()]), "{\"a\":1}");
        assert_eq!(inv(one, &[a.clone(), c.clone()]), "{\"b\":2}");
        assert_eq!(inv(one, &[a, b, c]), "{}");
        assert_eq!(inv("[1, 2, 3]\n", &[4..5]), "[1, 3]\n");
    }

    #[test]
    fn inverted_joins_pieces_of_one_line() {
        let doc = "{\"a\": [1,\n2], \"b\": 3}\nnext\n";
        let a = span(doc, "\"a\": [1,\n2]");
        assert_eq!(inv(doc, &[a]), "{\"b\": 3}\nnext\n");
        let mut s = sink(true);
        let b = span(doc, "\"b\": 3");
        Emitter::default()
            .inverted(doc.as_bytes(), &[b], JSON, doc.len(), 1, false, &mut s)
            .unwrap();
        assert_eq!(out(s), "1-{\"a\": [1,\n2-2]}\n3-next\n");
    }

    #[test]
    fn inverted_stops_at_upto() {
        let doc = "[\n1,\n2,\nx\n";
        let mut s = sink(false);
        Emitter::default()
            .inverted(doc.as_bytes(), &[2..4], JSON, 8, 1, false, &mut s)
            .unwrap();
        assert_eq!(out(s), "[\n2,\n");
    }
}
