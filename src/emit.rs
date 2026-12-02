//! The structured-mode emitter, shared by all formats: it turns the members
//! of a [`Selection`](crate::format::Selection) into output lines and gives
//! them to the [`Sink`], which does the line filters, line numbers, color,
//! the count, `-l` and the write.
//!
//! - **Line expansion.** If only spaces or tabs are before a member on its
//!   first line, and after its last byte the line holds only spaces, tabs,
//!   an optional `,` and (YAML, TOML) an optional `#` comment, the member
//!   prints as its complete source lines. If not, it prints as its bytes
//!   and LF.
//! - **`-v`.** The input without the members. A member that fills complete
//!   lines goes with its lines. A member inside a line goes with one
//!   adjacent `,` (the one after it, else the one before it), so that
//!   pretty JSON stays valid where possible.
//! - **`-n`.** The input line number of each output line, `N:` for a line
//!   that holds a hit, `N-` for the others (and for all lines of `-v`).

use std::io::{self, Write};
use std::ops::Range;

use memchr::{memchr, memrchr};

use crate::lines::line_end;
use crate::sink::Sink;

#[inline]
fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// The complete source lines of `member` if the expansion rule allows it.
/// `comments`: a `#` comment after the member is allowed (YAML, TOML).
pub fn expand(doc: &[u8], member: &Range<usize>, comments: bool) -> Option<Range<usize>> {
    let start = memrchr(b'\n', &doc[..member.start]).map_or(0, |i| i + 1);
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
    if doc.get(i) == Some(&b',') {
        i += 1;
        skip(&mut i);
    }
    match doc.get(i) {
        None => Some(start..doc.len()),
        Some(b'\n') => Some(start..i + 1),
        Some(b'\r') if doc.get(i + 1) == Some(&b'\n') => Some(start..i + 2),
        Some(b'#') if comments => Some(start..line_end(doc, i)),
        Some(_) => None,
    }
}

/// Writes blanks for the column after `prefix` (the bytes before a member
/// on its line): a space for each character, a tab for a tab.
fn column(prefix: &[u8], out: &mut Vec<u8>) {
    for &b in prefix {
        match b {
            b'\t' => out.push(b'\t'),
            0x80..=0xbf => {}
            _ => out.push(b' '),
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

/// Reusable buffers of the emitter.
#[derive(Default)]
pub struct Emitter {
    /// A member and its added LF.
    scratch: Vec<u8>,
    /// An output line of `-v` made of more than one piece.
    pending: Vec<u8>,
    /// Hits of one output line, relative to the line.
    spans: Vec<Range<usize>>,
    /// Ranges that `-v` removes.
    removed: Vec<Range<usize>>,
}

impl Emitter {
    /// Outputs the members of `doc` (default mode). `first_line` is the line
    /// number of `doc[0]`.
    pub fn selected<W: Write>(
        &mut self,
        doc: &[u8],
        members: &[Range<usize>],
        hits: &[Range<usize>],
        comments: bool,
        first_line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let numbers = sink.line_numbers();
        let color = sink.colors();
        let lines = sink.wants_lines();
        let mut cursor = LineCursor::new(first_line);
        let mut next_hit = 0;
        for member in members {
            sink.section();
            if !lines {
                continue;
            }
            if sink.should_stop() {
                break;
            }
            // `pad`: bytes in front of the member's first line (spec 7: a
            // member inside a line with more than one line keeps its column).
            let (base, pad, out): (usize, usize, &[u8]) = match expand(doc, member, comments) {
                Some(range) => (range.start, 0, &doc[range]),
                None if memchr(b'\n', &doc[member.clone()]).is_some() => {
                    let start = memrchr(b'\n', &doc[..member.start]).map_or(0, |i| i + 1);
                    self.scratch.clear();
                    column(&doc[start..member.start], &mut self.scratch);
                    let pad = self.scratch.len();
                    self.scratch.extend_from_slice(&doc[member.clone()]);
                    self.scratch.push(b'\n');
                    (member.start, pad, &self.scratch)
                }
                None if doc.get(member.end) == Some(&b'\n') => {
                    (member.start, 0, &doc[member.start..member.end + 1])
                }
                None => {
                    self.scratch.clear();
                    self.scratch.extend_from_slice(&doc[member.clone()]);
                    self.scratch.push(b'\n');
                    (member.start, 0, &self.scratch)
                }
            };
            if !numbers && !color {
                sink.lines(out, 0, true)?;
                continue;
            }
            let mut number = if numbers {
                cursor.line_at(doc, base)
            } else {
                0
            };
            let mut at = 0;
            while at < out.len() {
                let end = line_end(out, at);
                // The input range of this output line, and the offset of
                // input byte `base` in `out`.
                let (from, to) = (base + at.max(pad) - pad, base + end - pad);
                let shift = pad as isize - at as isize;
                while next_hit < hits.len() && hits[next_hit].end <= from {
                    next_hit += 1;
                }
                self.spans.clear();
                let mut matched = false;
                for hit in hits[next_hit..].iter().take_while(|h| h.start < to) {
                    matched = true;
                    if color {
                        let start = (hit.start.max(from) - base) as isize + shift;
                        let end = (hit.end.min(to) - base) as isize + shift;
                        self.spans.push(start as usize..end as usize);
                    }
                }
                let line = &out[at..end];
                if color {
                    sink.line_hits(line, number, matched, &self.spans)?;
                } else {
                    sink.line(line, number, matched)?;
                }
                number += 1;
                at = end;
            }
        }
        Ok(())
    }

    /// Outputs `doc[..upto]` without the members (`-v`). `first_line` is the
    /// line number of `doc[0]`.
    pub fn inverted<W: Write>(
        &mut self,
        doc: &[u8],
        members: &[Range<usize>],
        comments: bool,
        upto: usize,
        first_line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        self.removed.clear();
        for member in members {
            let range =
                expand(doc, member, comments).unwrap_or_else(|| inline(doc, member, &self.removed));
            match self.removed.last_mut() {
                Some(last) if last.end >= range.start => {
                    last.start = last.start.min(range.start);
                    last.end = last.end.max(range.end);
                }
                _ => self.removed.push(range),
            }
        }
        let mut out = Kept {
            doc,
            sink,
            numbers: LineCursor::new(first_line),
            pending: &mut self.pending,
            open: None,
        };
        out.pending.clear();
        let mut pos = 0;
        for range in &self.removed {
            if range.start >= upto {
                break;
            }
            out.keep(pos..range.start)?;
            pos = range.end;
        }
        out.keep(pos..upto.max(pos))?;
        out.finish()
    }
}

/// The removal range of a member inside a line: with the `,` after it (and
/// the spaces after that), else with the `,` before it. A `,` before it can
/// be before an adjacent removed range.
fn inline(doc: &[u8], member: &Range<usize>, removed: &[Range<usize>]) -> Range<usize> {
    let mut i = member.end;
    while doc.get(i).is_some_and(|&b| is_blank(b)) {
        i += 1;
    }
    if doc.get(i) == Some(&b',') {
        i += 1;
        while doc.get(i).is_some_and(|&b| is_blank(b)) {
            i += 1;
        }
        return member.start..i;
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
        k - 1..member.end
    } else {
        member.clone()
    }
}

/// Writes the kept pieces of `-v` as complete output lines.
struct Kept<'a, 'b, W: Write> {
    doc: &'a [u8],
    sink: &'b mut Sink<W>,
    numbers: LineCursor,
    pending: &'b mut Vec<u8>,
    /// The line number of the open output line in `pending`.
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

    fn keep(&mut self, range: Range<usize>) -> io::Result<()> {
        let doc = self.doc;
        let (mut a, b) = (range.start, range.end);
        if a >= b {
            return Ok(());
        }
        if let Some(number) = self.open {
            match memchr(b'\n', &doc[a..b]) {
                Some(i) => {
                    self.pending.extend_from_slice(&doc[a..a + i + 1]);
                    self.open = None;
                    self.sink.line(self.pending, number, false)?;
                    self.pending.clear();
                    a += i + 1;
                }
                None => {
                    self.pending.extend_from_slice(&doc[a..b]);
                    return Ok(());
                }
            }
        }
        if a < b && a > 0 && doc[a - 1] != b'\n' {
            // The piece starts inside a line, after a removed range.
            let number = self.number(a);
            match memchr(b'\n', &doc[a..b]) {
                Some(i) => {
                    self.sink.line(&doc[a..a + i + 1], number, false)?;
                    a += i + 1;
                }
                None => {
                    self.pending.extend_from_slice(&doc[a..b]);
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
                self.sink.lines(&doc[a..a + i + 1], number, false)?;
                a + i + 1
            }
            None => a,
        };
        if tail < b {
            let number = self.number(tail);
            self.pending.extend_from_slice(&doc[tail..b]);
            self.open = Some(number);
        }
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        if let Some(number) = self.open.take()
            && !self.pending.is_empty()
        {
            self.sink.line(self.pending, number, false)?;
        }
        self.pending.clear();
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::sink::{Count, SinkOptions};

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
            .selected(doc.as_bytes(), members, members, false, 1, &mut s)
            .unwrap();
        out(s)
    }

    fn inv(doc: &str, members: &[Range<usize>]) -> String {
        let mut s = sink(false);
        Emitter::default()
            .inverted(doc.as_bytes(), members, false, doc.len(), 1, &mut s)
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
        assert_eq!(expand(doc, &at(b"\"a\": 1"), false), Some(2..12));
        assert_eq!(expand(doc, &at(b"\"b\": [1,\n    2]"), false), Some(12..33));
        assert_eq!(expand(doc, &at(b"\"c\": 3"), false), None);
        assert_eq!(expand(doc, &at(b"\"c\": 3"), true), Some(33..46));
        assert_eq!(expand(doc, &at(b"1"), false), None);
        assert_eq!(expand(b"x\r\n", &(0..1), false), Some(0..3));
        assert_eq!(expand(b" x", &(1..2), false), Some(0..2));
        assert_eq!(expand(b"x\r", &(0..1), false), None);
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
            .selected(doc.as_bytes(), &[member], &[hit], false, 1, &mut s)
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
            .selected(doc.as_bytes(), &[member], &[hit], false, 1, &mut s)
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
            .selected(doc.as_bytes(), &[member], &[hit], false, 1, &mut s)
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
            .selected(b"[1,2]", &[1..2, 3..4], &[], false, 1, &mut s)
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
            .inverted(doc.as_bytes(), &[b], false, doc.len(), 1, &mut s)
            .unwrap();
        assert_eq!(out(s), "1-{\"a\": [1,\n2-2]}\n3-next\n");
    }

    #[test]
    fn inverted_stops_at_upto() {
        let doc = "[\n1,\n2,\nx\n";
        let mut s = sink(false);
        Emitter::default()
            .inverted(doc.as_bytes(), &[2..4], false, 8, 1, &mut s)
            .unwrap();
        assert_eq!(out(s), "[\n2,\n");
    }
}
