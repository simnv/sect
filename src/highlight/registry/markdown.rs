//! Markdown (spec 7.2): color the source, do not render it.
//!
//! The scanner keeps the block state that crosses lines: an open fence with
//! the scanner of its language, an HTML comment block, the paragraph, the
//! table, the list items and the quote depth. Inline syntax does not cross
//! lines, so `skip` does not parse it.
//!
//! The block rules follow CommonMark and GFM tables in a simple form. The
//! scanner never reads ahead, so it cannot color the text line of a setext
//! heading or the header row of a table without a `|` at its start.

mod inline;

use super::{Family, Highlighter, MAX_NESTING, Marker, Span, Syntax, Variant, candidate_line};
use crate::{highlight::Class, lines::{content, line_end}};
use memchr::{memchr, memchr_iter, memmem};

pub(super) const FAMILY: Family = Family {
    name: "Markdown",
    variants: &[Variant::new("markdown", &["md"])],
    markers: &[
        Marker::new(|line| atx(line, 0).is_some_and(|end| end < line.len()), 4),
        Marker::new(|line| fence_open(line, 0).is_some(), 4),
        Marker::new(inline_evidence, 4),
    ],
    make: |_| Box::new(Markdown::new(0)),
};

fn inline_evidence(line: &[u8]) -> bool {
    let link = line.contains(&b'[') && memmem::find(line, b"](").is_some();
    let has_pair = |byte| memchr(byte, line).is_some_and(|i| line[i + 1..].contains(&byte));
    let emphasis = has_pair(b'*') || has_pair(b'_');
    if !link && !emphasis {
        return false;
    }
    let mut paint = vec![None; line.len()];
    inline::Inline::default().scan(
        line,
        0,
        inline::Options { emphasis, pipes: false },
        &mut paint,
    );
    paint.iter().any(|class| matches!(class, Some(Class::Link | Class::Strong | Class::Emphasis)))
}

/// The maximum depth of Markdown fences inside Markdown fences. A deeper
/// fence gets the `code` class, so that the work for each line has a limit.
const MAX_DEPTH: u8 = 2;

/// The maximum number of list markers at the start of one line. Each
/// marker checks the rest of the line, so the limit keeps the work linear.
const MAX_ITEMS: usize = 8;

/// Fence names of shells and logs. They get the plain text scanner.
const TEXT_NAMES: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "ksh",
    "fish",
    "shell",
    "console",
    "shell-session",
    "shellsession",
    "txt",
    "plain",
    "plaintext",
];

struct Fence {
    marker: u8,
    len: usize,
    /// The columns before the opening fence, relative to its container.
    indent: usize,
    /// The quote depth and the list content column of the container.
    quotes: usize,
    column: usize,
    inner: Option<Box<dyn Highlighter>>,
}

pub(super) struct Markdown {
    depth: u8,
    fence: Option<Fence>,
    comment: bool,
    paragraph: bool,
    /// The last paragraph line has a `|`: a delimiter row can start a table.
    pipes: bool,
    table: bool,
    /// The content columns of the open list items, in increasing order.
    lists: Vec<usize>,
    list_overflow: bool,
    quotes: usize,
    /// True when `line` calls the scanner. False when `skip` calls it.
    emit: bool,
    paint: Vec<Option<Class>>,
    inner_spans: Vec<Span>,
    inline: inline::Inline,
}

impl Highlighter for Markdown {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.emit = true;
        self.paint.clear();
        self.paint.resize(content(line).len(), None);
        self.advance(line);
        let paint = &self.paint;
        let mut at = 0;
        while at < paint.len() {
            let class = paint[at];
            let start = at;
            while at < paint.len() && paint[at] == class {
                at += 1;
            }
            if let Some(class) = class {
                spans.push(Span::new(start, at, class));
            }
        }
    }

    fn skip(&mut self, bytes: &[u8]) {
        self.emit = false;
        let mut start = 0;
        while start < bytes.len() {
            let tail = &bytes[start..];
            let line = if self.comment {
                self.paragraph = false;
                let Some(i) = memmem::find(tail, b"-->") else { break };
                candidate_line(bytes, start, start + i)
            } else if let Some(fence) = self.fence.as_mut()
                && fence.quotes == 0 && fence.column == 0
                && (fence.indent == 0 || fence.inner.is_none())
            {
                let candidate = memchr(fence.marker, tail)
                    .map(|i| candidate_line(bytes, start, start + i));
                let end = candidate.as_ref().map_or(bytes.len(), |line| line.start);
                if end > start && let Some(inner) = &mut fence.inner {
                    inner.skip(&bytes[start..end]);
                }
                let Some(line) = candidate else { break };
                line
            } else {
                if self.fence.is_none() && self.lists.is_empty() && self.quotes == 0 && !self.table
                    && let Some(last) = simple_prefix(tail)
                {
                    let text = content(&tail[last.clone()]);
                    self.paragraph = !text.is_empty() && atx(text, 0).is_none();
                    self.pipes = self.paragraph && memchr(b'|', text).is_some();
                    start += last.end;
                    continue;
                }
                start..line_end(bytes, start)
            };
            start = line.end;
            self.advance(&bytes[line]);
        }
    }
}

/// The last line of a run of headings, blank lines or unindented prose.
/// Only this line can set the final paragraph and pipe flags.
fn simple_prefix(bytes: &[u8]) -> Option<std::ops::Range<usize>> {
    let simple = |b: u8| b.is_ascii_alphabetic() || matches!(b, b'#' | b'\n' | b'\r');
    let &first = bytes.first()?;
    if !simple(first) {
        return None;
    }
    let mut start = 0;
    for lf in memchr_iter(b'\n', &bytes[..bytes.len() - 1]) {
        if !simple(bytes[lf + 1]) {
            return Some(start..lf + 1);
        }
        start = lf + 1;
    }
    Some(start..bytes.len())
}

/// Skip spaces and tabs. A tab goes to the next multiple of 4 columns.
fn spaces(text: &[u8], mut at: usize, mut col: usize) -> (usize, usize) {
    while let Some(&b) = text.get(at) {
        match b {
            b' ' => col += 1,
            b'\t' => col += 4 - col % 4,
            _ => break,
        }
        at += 1;
    }
    (at, col)
}

/// Skip spaces and tabs up to the column `stop`.
fn spaces_to(text: &[u8], mut at: usize, mut col: usize, stop: usize) -> (usize, usize) {
    while col < stop {
        match text.get(at) {
            Some(b' ') => col += 1,
            Some(b'\t') => col += 4 - col % 4,
            _ => break,
        }
        at += 1;
    }
    (at, col)
}

fn run(text: &[u8], at: usize, byte: u8) -> usize {
    text[at..].iter().take_while(|&&b| b == byte).count()
}

fn blank(text: &[u8]) -> bool {
    text.iter().all(|&b| b == b' ' || b == b'\t')
}

fn trim_end(text: &[u8]) -> usize {
    text.len()
        - text
            .iter()
            .rev()
            .take_while(|&&b| b == b' ' || b == b'\t')
            .count()
}

/// The end of the `#` run of an ATX heading.
fn atx(text: &[u8], at: usize) -> Option<usize> {
    let n = run(text, at, b'#');
    ((1..=6).contains(&n) && matches!(text.get(at + n), None | Some(b' ' | b'\t'))).then_some(at + n)
}

/// The marker byte and the length of an opening fence.
fn fence_open(text: &[u8], at: usize) -> Option<(u8, usize)> {
    let marker = *text.get(at)?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let n = run(text, at, marker);
    let info_ok = marker == b'~' || memchr::memchr(b'`', &text[at + n..]).is_none();
    (n >= 3 && info_ok).then_some((marker, n))
}

/// The end of a thematic break: three or more `*`, `-` or `_` and spaces.
fn rule(text: &[u8], at: usize) -> Option<usize> {
    let marker = *text.get(at)?;
    if !matches!(marker, b'*' | b'-' | b'_') {
        return None;
    }
    let end = trim_end(text);
    let mut count = 0;
    for &b in &text[at..end] {
        match b {
            b' ' | b'\t' => {}
            _ if b == marker => count += 1,
            _ => return None,
        }
    }
    (count >= 3).then_some(end)
}

/// The end of a setext underline: one or more `=` or `-` and spaces.
fn setext(text: &[u8], at: usize) -> Option<usize> {
    let marker = *text.get(at)?;
    if marker != b'=' && marker != b'-' {
        return None;
    }
    let n = run(text, at, marker);
    blank(&text[at + n..]).then_some(at + n)
}

struct Item {
    end: usize,
    empty: bool,
    ordered_from_one: bool,
    bullet: bool,
}

/// A list marker: `-`, `+`, `*`, or 1 to 9 digits and `.` or `)`.
fn list_marker(text: &[u8], at: usize) -> Option<Item> {
    let digits = text[at..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let end = match text.get(at)? {
        b'-' | b'+' | b'*' => at + 1,
        _ if (1..=9).contains(&digits) && matches!(text.get(at + digits), Some(b'.' | b')')) => {
            at + digits + 1
        }
        _ => return None,
    };
    if !matches!(text.get(end), None | Some(b' ' | b'\t')) {
        return None;
    }
    Some(Item {
        end,
        empty: blank(&text[end..]),
        ordered_from_one: digits > 0
            && text[at + digits - 1] == b'1'
            && text[at..at + digits - 1].iter().all(|&b| b == b'0'),
        bullet: digits == 0,
    })
}

/// A delimiter row of a table: cells of `-` with `:` at the ends, and `|`.
fn delimiter_row(text: &[u8], at: usize) -> bool {
    let row = &text[at..trim_end(text)];
    row.contains(&b'|')
        && row.contains(&b'-')
        && row
            .iter()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

/// The scanner for the first word of a fence info string, if `sect` knows it.
fn language(info: &[u8], depth: u8) -> Option<Box<dyn Highlighter>> {
    let mut name = [0u8; 32];
    if info.is_empty() || info.len() > name.len() {
        return None;
    }
    name[..info.len()].copy_from_slice(info);
    name.make_ascii_lowercase();
    let name = std::str::from_utf8(&name[..info.len()]).ok()?;
    if TEXT_NAMES.contains(&name) {
        return Some(Syntax::TEXT.highlighter());
    }
    let syntax = Syntax::parse(name)?;
    if syntax == Syntax::MARKDOWN {
        return (depth < MAX_DEPTH).then(|| Box::new(Markdown::new(depth + 1)) as _);
    }
    Some(syntax.highlighter())
}

impl Markdown {
    fn new(depth: u8) -> Self {
        Self {
            depth,
            fence: None,
            comment: false,
            paragraph: false,
            pipes: false,
            table: false,
            lists: Vec::new(),
            list_overflow: false,
            quotes: 0,
            emit: false,
            paint: Vec::new(),
            inner_spans: Vec::new(),
            inline: inline::Inline::default(),
        }
    }

    fn paint(&mut self, start: usize, end: usize, class: Class) {
        if self.emit && start < end {
            self.paint[start..end].fill(Some(class));
        }
    }

    fn advance(&mut self, line: &[u8]) {
        let text = content(line);
        if self.comment {
            self.paragraph = false;
            match memchr::memmem::find(text, b"-->") {
                Some(i) => {
                    self.comment = false;
                    self.paint(0, i + 3, Class::Comment);
                }
                None => self.paint(0, trim_end(text), Class::Comment),
            }
            return;
        }

        // Quote markers. Inside a fence, only the markers of its container.
        let (mut at, mut col) = (0, 0);
        let mut quotes = 0;
        while self.fence.as_ref().is_none_or(|f| quotes < f.quotes) {
            let (p, c) = spaces(text, at, col);
            if c - col > 3 || text.get(p) != Some(&b'>') {
                break;
            }
            self.paint(p, p + 1, Class::ListMarker);
            (at, col) = (p + 1, c + 1);
            if text.get(at) == Some(&b' ') {
                (at, col) = (at + 1, col + 1);
            }
            quotes += 1;
        }
        let is_blank = blank(&text[at..]);

        if self.fence.is_some() && self.fenced(line, at, col, quotes, is_blank) {
            return;
        }
        if is_blank {
            self.paragraph = false;
            self.pipes = false;
            self.table = false;
            return;
        }

        let lazy_quote = self.paragraph && quotes < self.quotes;
        if quotes != self.quotes && !lazy_quote {
            self.lists.clear();
            self.list_overflow = false;
            self.quotes = quotes;
        }
        let (p, c) = spaces(text, at, col);
        // The content column of the container: a list item or a quote.
        let top = self.lists.last().copied().unwrap_or(col);
        if self.list_overflow {
            if c > top {
                return;
            }
            self.list_overflow = false;
        }

        if self.paragraph && c >= top && c - top <= 3 {
            if let Some(end) = setext(text, p) {
                self.paragraph = false;
                self.pipes = false;
                self.paint(p, end, Class::Keyword);
                return;
            }
            if self.pipes && delimiter_row(text, p) {
                self.paragraph = false;
                self.pipes = false;
                self.table = true;
                self.paint(p, trim_end(text), Class::Punctuation);
                return;
            }
        }

        let starts_block = atx(text, p).is_some()
            || fence_open(text, p).is_some()
            || rule(text, p).is_some()
            || text[p..].starts_with(b"<!--")
            || list_marker(text, p).is_some_and(|m| !m.empty);
        if self.table && !starts_block {
            self.text(text, p, true);
            return;
        }
        self.table = false;
        if self.paragraph && !starts_block {
            // A paragraph continuation line, also a lazy one.
            self.text(text, p, text[p] == b'|');
            return;
        }
        let in_list = !self.lists.is_empty();
        while self.lists.last().is_some_and(|&column| column > c) {
            self.lists.pop();
        }
        let base = self.lists.last().copied().unwrap_or(col);
        if c - base >= 4 {
            self.paragraph = false;
            self.pipes = false;
            self.paint(p, text.len(), Class::Code);
            return;
        }
        self.block(text, p, c, (quotes, col), in_list);
    }

    /// Scan a line inside a fence. Return false if the line is outside the
    /// container of the fence: then the fence is closed.
    fn fenced(&mut self, line: &[u8], at: usize, col: usize, quotes: usize, empty: bool) -> bool {
        let text = content(line);
        let fence = self.fence.as_ref().expect("an open fence");
        let (p, c) = spaces(text, at, col);
        if quotes < fence.quotes || !empty && c < fence.column {
            self.fence = None;
            return false;
        }
        let (start, start_col) = spaces_to(text, at, col, fence.column);
        if !empty && c - start_col <= 3 {
            let n = run(text, p, fence.marker);
            if n >= fence.len && blank(&text[p + n..]) {
                self.fence = None;
                self.paragraph = false;
                self.paint(p, p + n, Class::Punctuation);
                return true;
            }
        }
        let (start, _) = spaces_to(text, start, start_col, start_col + fence.indent);
        let Some(inner) = &mut self.fence.as_mut().expect("an open fence").inner else {
            self.paint(start, text.len(), Class::Code);
            return true;
        };
        if !self.emit {
            inner.skip(&line[start..]);
            return true;
        }
        self.inner_spans.clear();
        crate::highlight::scan_line(&mut **inner, &line[start..], &mut self.inner_spans);
        for span in &self.inner_spans {
            let end = (start + span.range.end).min(text.len());
            let begin = (start + span.range.start).min(end);
            self.paint[begin..end].fill(Some(span.class));
        }
        true
    }

    /// Scan a line that can open a block. The text at `p` has at most 3
    /// columns of indentation relative to its container.
    /// `quote` is the quote depth and the column after the quote markers.
    /// `in_list` is true if the line was in a list item before this line.
    fn block(
        &mut self,
        text: &[u8],
        mut p: usize,
        mut c: usize,
        quote: (usize, usize),
        in_list: bool,
    ) {
        let paragraph = self.paragraph;
        self.paragraph = false;
        self.pipes = false;
        if let Some(end) = atx(text, p) {
            self.paint(p, end, Class::Keyword);
            self.heading(text, end);
            return;
        }
        if let Some((marker, len)) = fence_open(text, p) {
            let column = self.lists.last().copied().unwrap_or(0);
            let (info, _) = spaces(text, p + len, 0);
            let word = text[info..]
                .iter()
                .take_while(|b| !b.is_ascii_whitespace())
                .count();
            self.paint(p, p + len, Class::Punctuation);
            self.paint(info, info + word, Class::Tag);
            let base = self.lists.last().copied().unwrap_or(quote.1);
            self.fence = Some(Fence {
                marker,
                len,
                indent: c - base,
                quotes: quote.0,
                column,
                inner: language(&text[info..info + word], self.depth),
            });
            return;
        }
        if text[p..].starts_with(b"<!--") {
            match memchr::memmem::find(&text[p + 2..], b"-->") {
                Some(i) => self.paint(p, p + 2 + i + 3, Class::Comment),
                None => {
                    self.comment = true;
                    self.paint(p, trim_end(text), Class::Comment);
                }
            }
            return;
        }
        if let Some(end) = rule(text, p) {
            self.paint(p, end, Class::Punctuation);
            return;
        }
        let mut in_item = false;
        let mut items = 0;
        while items < MAX_ITEMS
            && let Some(item) = list_marker(text, p)
        {
            items += 1;
            // Only a list item that starts a new list interrupts a paragraph
            // with these limits.
            let first = !in_item && paragraph && !in_list;
            if first && (item.empty || !item.bullet && !item.ordered_from_one) {
                break;
            }
            if self.lists.len() == MAX_NESTING {
                self.list_overflow = true;
                return;
            }
            in_item = true;
            self.paint(p, item.end, Class::ListMarker);
            let marker_col = c + (item.end - p);
            let (q, qc) = spaces(text, item.end, marker_col);
            let column = if item.empty || qc - marker_col > 4 {
                marker_col + 1
            } else {
                qc
            };
            self.lists.push(column);
            if item.empty {
                return;
            }
            if qc - marker_col > 4 {
                self.paint(q, text.len(), Class::Code);
                return;
            }
            (p, c) = (q, qc);
            if let Some(end) = task_box(text, p) {
                self.paint(p, end, Class::ListMarker);
                self.text(text, end, false);
                return;
            }
            if atx(text, p).is_some() || fence_open(text, p).is_some() || rule(text, p).is_some() {
                return self.block(text, p, c, quote, true);
            }
        }
        if !in_item && !paragraph && text[p] == b'[' && self.definition(text, p) {
            return;
        }
        self.text(text, p, text[p] == b'|');
    }

    /// Paragraph text from `p` to the end of the line.
    fn text(&mut self, text: &[u8], p: usize, pipes: bool) {
        self.paragraph = true;
        self.pipes = memchr::memchr(b'|', &text[p..]).is_some();
        if self.emit {
            let options = inline::Options {
                emphasis: true,
                pipes,
            };
            self.inline.scan(text, p, options, &mut self.paint);
        }
    }

    /// The heading text after the `#` run, without the closing `#` run.
    fn heading(&mut self, text: &[u8], start: usize) {
        if !self.emit {
            return;
        }
        let (start, _) = spaces(text, start, 0);
        let mut end = trim_end(text).max(start);
        let hashes = text[start..end]
            .iter()
            .rev()
            .take_while(|&&b| b == b'#')
            .count();
        let before = end - hashes;
        if hashes > 0 && (before == start || matches!(text[before - 1], b' ' | b'\t')) {
            self.paint(before, end, Class::Keyword);
            end = trim_end(&text[..before]).max(start);
        }
        self.paint(start, end, Class::Heading);
        let options = inline::Options {
            emphasis: false,
            pipes: false,
        };
        self.inline.scan(&text[..end], start, options, &mut self.paint);
    }

    /// A link reference definition: `[label]: destination "title"`.
    fn definition(&mut self, text: &[u8], p: usize) -> bool {
        let mut at = p + 1;
        while at < text.len() && !matches!(text[at], b'[' | b']') {
            at += if text[at] == b'\\' { 2 } else { 1 };
        }
        if at == p + 1 || at + 1 >= text.len() || text[at] != b']' || text[at + 1] != b':' {
            return false;
        }
        let close = at;
        let (dest, _) = spaces(text, close + 2, 0);
        let dest_end = dest
            + text[dest..]
                .iter()
                .take_while(|b| !b.is_ascii_whitespace())
                .count();
        if dest == dest_end {
            return false;
        }
        self.paint(p, p + 1, Class::Punctuation);
        self.paint(p + 1, close, Class::Link);
        self.paint(close, close + 2, Class::Punctuation);
        self.paint(dest, dest_end, Class::Link);
        let (title, _) = spaces(text, dest_end, 0);
        if matches!(text.get(title), Some(b'"' | b'\'' | b'(')) {
            self.paint(title, trim_end(text), Class::String);
        }
        true
    }
}

/// The end of a task list box: `[ ]`, `[x]` or `[X]` and a space.
fn task_box(text: &[u8], at: usize) -> Option<usize> {
    let tail = text.get(at..at + 4)?;
    (tail[0] == b'['
        && matches!(tail[1], b' ' | b'x' | b'X')
        && tail[2] == b']'
        && matches!(tail[3], b' ' | b'\t'))
    .then_some(at + 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_nesting_has_bounded_capacity() {
        let mut md = Markdown::new(0);
        for depth in 0..1_200 {
            let mut line = vec![b'\t'; depth];
            line.extend_from_slice(b"-   item\n");
            md.skip(&line);
        }
        assert!(md.lists.capacity() <= 1_024);
        let mut deep = vec![b'\t'; 1_200];
        deep.extend_from_slice(b"-   **item**\n");
        let mut spans = Vec::new();
        md.line(&deep, &mut spans);
        assert!(spans.is_empty());
        md.line(b"# Heading\n", &mut spans);
        assert!(spans.contains(&Span::new(0, 1, Class::Keyword)));
    }
}
