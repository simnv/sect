//! Text (indentation) mode, spec section 4.
//!
//! The input is read in large chunks of complete lines. Each chunk goes
//! through the range stage (`--begin`, `--until`), then to one of three
//! section engines, which give the output lines to the [`Sink`]:
//!
//! - [`AllLines`]: no section pattern, all lines of the range pass.
//! - [`Stream`]: the default selection. It holds no lines, only the
//!   indentation of the open section and pending blank lines, so memory is
//!   constant. When no section is open, it scans the chunk for the next
//!   matching line and skips all lines before it in one step.
//! - [`PrefixStream`]: plain output for a literal prefix at column zero.
//!   It scans the line ends once and joins adjacent output sections.
//! - [`Blocks`]: `-p` and `-t`. It holds the current top-level block (spec
//!   4.7), because a later line can select an earlier parent.

use std::io::{self, Read, Write};

use crate::lines::{content, count_lf, count_lines, indent, is_blank, line_end};
use crate::matcher::Matcher;
use crate::sink::Sink;

/// Which section a matching line selects (spec 4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Select {
    /// Its own section.
    #[default]
    Own,
    /// The section of its ancestor this many levels up (`-p`, `-pp`,
    /// `--parent=N`); the top if there are fewer ancestors.
    Parent(u8),
    /// The section of its top (`-t`).
    Top,
}

/// The text-mode settings for one run.
pub struct TextOptions<'a> {
    pub section: Option<&'a Matcher>,
    pub select: Select,
    pub invert: bool,
    pub begin: Option<&'a Matcher>,
    pub until: Option<&'a Matcher>,
    pub tab_width: usize,
}

/// An error while one input is processed.
#[derive(Debug)]
pub enum Error {
    /// Reading the input failed: report it and continue with the next input.
    Input(io::Error),
    /// Writing the output failed: stop.
    Output(io::Error),
}

const CHUNK: usize = 256 * 1024;

/// The text engine of one run. It keeps one read buffer for all inputs.
pub struct Text<'a> {
    opts: TextOptions<'a>,
    buf: Vec<u8>,
}

impl<'a> Text<'a> {
    pub fn new(opts: TextOptions<'a>) -> Text<'a> {
        Text {
            opts,
            buf: Vec::new(),
        }
    }

    /// Processes one input. On entry, `rest` holds bytes of this input that
    /// an earlier run read but did not use; they come before the bytes of
    /// `input`. On return, `rest` holds the bytes read after the `--until`
    /// line (empty at the end of the input), so that a second `-` operand
    /// continues where the first one stopped.
    pub fn process<R: Read, W: Write>(
        &mut self,
        input: R,
        rest: &mut Vec<u8>,
        sink: &mut Sink<W>,
    ) -> Result<(), Error> {
        self.process_prefetched(input, rest, 0, sink)
    }

    /// Space to probe for a BOM without copying ordinary input.
    pub(crate) fn input_prefix(&mut self) -> &mut [u8] {
        if self.buf.len() < CHUNK {
            self.buf.resize(CHUNK, 0);
        }
        &mut self.buf[..3]
    }

    pub(crate) fn process_prefetched<R: Read, W: Write>(
        &mut self,
        mut input: R,
        rest: &mut Vec<u8>,
        prefetched: usize,
        sink: &mut Sink<W>,
    ) -> Result<(), Error> {
        let Text { opts, buf } = self;
        let mut engine = Engine::new(opts, sink);
        let mut range = Range::new(opts);
        if buf.len() < CHUNK.max(rest.len()) {
            buf.resize(CHUNK.max(rest.len()), 0);
        }
        let mut filled = rest.len();
        buf[..filled].copy_from_slice(rest);
        rest.clear();
        debug_assert!(filled == 0 || prefetched == 0);
        filled += prefetched;
        // The bytes before `scan_from` have no LF.
        let mut scan_from = 0;
        let mut eof = false;
        let mut observed_tail = 0;
        loop {
            let end = if eof {
                filled
            } else {
                memchr::memrchr(b'\n', &buf[scan_from..filled]).map_or(0, |i| scan_from + i + 1)
            };
            if end > 0 || eof {
                if sink.highlight_needs_sample() {
                    sink.highlight_sample(&buf[observed_tail..filled]);
                    observed_tail = filled - end;
                }
                let stop = range
                    .chunk(&buf[..end], &mut engine, sink)
                    .map_err(Error::Output)?;
                sink.chunk_done().map_err(Error::Output)?;
                if let Some(stop) = stop {
                    rest.extend_from_slice(&buf[stop..filled]);
                    break;
                }
                if sink.should_stop() {
                    return Ok(());
                }
                if eof {
                    break;
                }
                buf.copy_within(end..filled, 0);
                filled -= end;
            }
            scan_from = filled;
            if filled == buf.len() {
                // One line is longer than the buffer.
                buf.resize(buf.len() * 2, 0);
            }
            match input.read(&mut buf[filled..]) {
                Ok(0) => eof = true,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    // Output what the complete lines so far select.
                    engine.finish(sink).map_err(Error::Output)?;
                    return Err(Error::Input(e));
                }
            }
        }
        if sink.should_stop() {
            return Ok(());
        }
        engine.finish(sink).map_err(Error::Output)
    }
}

/// The range stage (spec 4.4, stage 1).
struct Range<'a> {
    begin: Option<&'a Matcher>,
    until: Option<&'a Matcher>,
    /// The `--begin` line was found (or there is no `--begin`).
    inside: bool,
}

impl<'a> Range<'a> {
    fn new(opts: &TextOptions<'a>) -> Range<'a> {
        Range {
            begin: opts.begin,
            until: opts.until,
            inside: opts.begin.is_none(),
        }
    }

    /// Gives the part of `chunk` inside the range to the engine. When the
    /// range ends in this chunk, returns the offset after the `--until` line.
    fn chunk<W: Write>(
        &mut self,
        chunk: &[u8],
        engine: &mut Engine,
        sink: &mut Sink<W>,
    ) -> io::Result<Option<usize>> {
        let mut start = 0;
        let mut until_from = 0;
        if !self.inside {
            let begin = self.begin.expect("outside the range only with --begin");
            let found = begin.lines(chunk, false).find(0);
            let skip = found.unwrap_or(chunk.len());
            if sink.syntax_highlighting() {
                sink.highlight_skip(&chunk[..skip]);
            }
            if engine.numbers {
                engine.lineno += count_lf(&chunk[..skip]);
            }
            let Some(at) = found else {
                return Ok(None);
            };
            self.inside = true;
            start = at;
            until_from = line_end(chunk, at);
        }
        let stop = self
            .until
            .and_then(|until| until.lines(chunk, false).find(until_from))
            .map(|at| line_end(chunk, at));
        engine.chunk(&chunk[start..stop.unwrap_or(chunk.len())], sink)?;
        Ok(stop)
    }
}

/// The section stage (spec 4.4, stage 2).
struct Engine<'a> {
    kind: Kind<'a>,
    /// Input line number of the next line.
    lineno: u64,
    /// Exact line numbers and marks are needed.
    numbers: bool,
}

enum Kind<'a> {
    All,
    Prefix(PrefixStream<'a>),
    Stream(Stream<'a>),
    Blocks(Blocks<'a>),
}

impl<'a> Engine<'a> {
    fn new<W: Write>(opts: &TextOptions<'a>, sink: &Sink<W>) -> Engine<'a> {
        let numbers = sink.line_numbers();
        let kind = match opts.section {
            None => Kind::All,
            Some(matcher) => {
                let emit_selected = !opts.invert && sink.wants_lines();
                let emit_other = opts.invert && sink.wants_lines();
                match opts.select {
                    Select::Own
                        if emit_selected
                            && sink.plain()
                            && !sink.stop_on_section()
                            && !sink.line_buffered()
                            && let Some(prefix) = matcher.column_zero_prefix() =>
                    {
                        Kind::Prefix(PrefixStream {
                            matcher,
                            prefix,
                            open: false,
                            pending: Vec::new(),
                        })
                    }
                    Select::Own => Kind::Stream(Stream {
                        matcher,
                        tab: opts.tab_width,
                        emit_selected,
                        emit_other,
                        open: None,
                        pending: false,
                        pending_from: 0,
                        pending_lineno: 0,
                        pending_owned: Vec::new(),
                    }),
                    Select::Parent(_) | Select::Top => Kind::Blocks(Blocks {
                        matcher,
                        tab: opts.tab_width,
                        level: match opts.select {
                            Select::Parent(level) => usize::from(level),
                            _ => usize::MAX,
                        },
                        invert: opts.invert,
                        emit: sink.wants_lines() && !sink.counts_lines(),
                        tally: sink.counts_lines(),
                        filtered: sink.counts_lines() && sink.has_filters(),
                        lines: Vec::new(),
                        wide: Vec::new(),
                        stack: Vec::new(),
                        owned: Vec::new(),
                        base: 0,
                        first_lineno: 1,
                        selected_any: false,
                        selected_depth: usize::MAX,
                    }),
                }
            }
        };
        Engine {
            kind,
            lineno: 1,
            numbers,
        }
    }

    fn chunk<W: Write>(&mut self, chunk: &[u8], sink: &mut Sink<W>) -> io::Result<()> {
        match &mut self.kind {
            Kind::All => {
                sink.lines(chunk, self.lineno, true)?;
                if self.numbers {
                    self.lineno += count_lf(chunk);
                }
                Ok(())
            }
            Kind::Prefix(p) => p.chunk(chunk, sink),
            Kind::Stream(s) => s.chunk(chunk, &mut self.lineno, self.numbers, sink),
            Kind::Blocks(b) => b.chunk(chunk, &mut self.lineno, self.numbers, sink),
        }
    }

    fn finish<W: Write>(&mut self, sink: &mut Sink<W>) -> io::Result<()> {
        match &mut self.kind {
            Kind::All | Kind::Prefix(_) => Ok(()),
            Kind::Stream(s) => s.finish(sink),
            Kind::Blocks(b) => b.finish(sink),
        }
    }
}

/// Plain output from column-zero sections. Only an indented, non-blank
/// line can continue a section. A non-blank column-zero line closes it
/// and starts another one if its prefix matches.
struct PrefixStream<'a> {
    matcher: &'a Matcher,
    prefix: &'a [u8],
    open: bool,
    /// Blank lines at the end of earlier chunks. They are output only if
    /// the first non-blank line continues the open section.
    pending: Vec<u8>,
}

impl PrefixStream<'_> {
    fn chunk<W: Write>(&mut self, chunk: &[u8], sink: &mut Sink<W>) -> io::Result<()> {
        // Use the regex scan across long gaps instead of walking every
        // line of a buffer with few or no hits.
        const SCAN_AHEAD: usize = 512;
        let mut search = self.matcher.lines(chunk, true);
        let mut start = 0;
        let last = chunk.last().filter(|&&b| b != b'\n').map(|_| chunk.len());
        while start < chunk.len() {
            if !self.open {
                let Some(next) = search.find(start) else {
                    break;
                };
                start = next;
            }
            // The confirmed output run. Blanks between keep and start are
            // tentative until we see the next non-blank line.
            let mut run = start;
            let mut keep = start;
            let base = start;
            for end in memchr::memchr_iter(b'\n', &chunk[base..])
                .map(|lf| base + lf + 1)
                .chain(last)
            {
                let line = &chunk[start..end];
                match line[0] {
                    b' ' | b'\t' => {
                        if self.open
                            && match line.get(1) {
                                None | Some(b' ' | b'\t' | b'\r' | b'\n') => {
                                    !is_blank(content(line))
                                }
                                _ => true,
                            }
                        {
                            if !self.pending.is_empty() {
                                sink.lines(&self.pending, 0, false)?;
                                self.pending.clear();
                            }
                            keep = end;
                        }
                    }
                    b'\n' => {}
                    b'\r' if line == b"\r\n" => {}
                    _ => {
                        self.open = line.starts_with(self.prefix);
                        self.pending.clear();
                        if self.open {
                            if keep != start {
                                sink.lines(&chunk[run..keep], 0, false)?;
                                run = start;
                            }
                            keep = end;
                        } else {
                            sink.lines(&chunk[run..keep], 0, false)?;
                            run = keep;
                        }
                    }
                }
                start = end;
                if !self.open && end - keep >= SCAN_AHEAD {
                    break;
                }
            }
            sink.lines(&chunk[run..keep], 0, false)?;
            if self.open {
                self.pending.extend_from_slice(&chunk[keep..start]);
            }
        }
        Ok(())
    }
}

/// The default selection: each matching line selects its own section.
struct Stream<'a> {
    matcher: &'a Matcher,
    tab: usize,
    /// Output the selected lines (no `-v`).
    emit_selected: bool,
    /// Output the other lines (`-v`).
    emit_other: bool,
    /// Indentation of the header of the open section.
    open: Option<u64>,
    /// Blank lines inside the open section that wait for the next non-blank
    /// line: they belong to the section only if the section continues.
    pending: bool,
    /// Start of the pending blank lines in the current chunk.
    pending_from: usize,
    pending_lineno: u64,
    /// Pending blank lines from earlier chunks.
    pending_owned: Vec<u8>,
}

impl Stream<'_> {
    fn chunk<W: Write>(
        &mut self,
        chunk: &[u8],
        lineno: &mut u64,
        numbers: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let mut search = self.matcher.lines(chunk, true);
        let mut at = 0;
        // Start of the selected lines that are not output yet. Without -n,
        // a section is output in large runs, not line by line.
        let mut run = 0;
        while at < chunk.len() {
            let Some(header) = self.open else {
                // No open section: skip to the next matching line.
                let next = search.find(at);
                let stop = next.unwrap_or(chunk.len());
                if at < stop {
                    if self.emit_other {
                        sink.lines(&chunk[at..stop], *lineno, false)?;
                        if sink.should_stop() {
                            return Ok(());
                        }
                    } else if sink.syntax_highlighting() {
                        sink.highlight_skip(&chunk[at..stop]);
                    }
                    if numbers {
                        *lineno += count_lf(&chunk[at..stop]);
                    }
                }
                let Some(start) = next else { break };
                let end = line_end(chunk, start);
                let width = indent(content(&chunk[start..end]), self.tab);
                self.open = Some(width.expect("a blank line never matches"));
                sink.section();
                if self.emit_selected && sink.stop_on_section() {
                    sink.mark_file_matched()?;
                    return Ok(());
                }
                run = start;
                if self.emit_selected && numbers {
                    sink.line(&chunk[start..end], *lineno, true)?;
                    run = end;
                }
                *lineno += 1;
                at = end;
                continue;
            };
            let end = line_end(chunk, at);
            match indent(content(&chunk[at..end]), self.tab) {
                None => {
                    if !self.pending {
                        self.pending = true;
                        self.pending_from = at;
                        self.pending_lineno = *lineno;
                    }
                }
                Some(width) if width > header => {
                    if self.pending {
                        // The section continues: its blank lines belong to it.
                        self.pending = false;
                        if self.emit_selected {
                            if numbers {
                                self.flush_pending(chunk, at, sink)?;
                                run = at;
                            } else {
                                // The blank lines in this chunk are in the run.
                                sink.lines(&self.pending_owned, 0, false)?;
                            }
                        } else if sink.syntax_highlighting() {
                            sink.highlight_skip(&self.pending_owned);
                        }
                        self.pending_owned.clear();
                    }
                    if self.emit_selected && numbers {
                        let matched = search.is_match_at(at, end);
                        sink.line(&chunk[at..end], *lineno, matched)?;
                        run = end;
                    }
                }
                Some(_) => {
                    // The section ends before this line; test it again.
                    self.close(chunk, run, at, sink)?;
                    if sink.should_stop() {
                        return Ok(());
                    }
                    continue;
                }
            }
            *lineno += 1;
            at = end;
        }
        if self.open.is_some() {
            let stop = if self.pending {
                self.pending_from
            } else {
                chunk.len()
            };
            if self.emit_selected {
                sink.lines(&chunk[run..stop], 0, false)?;
            } else if sink.syntax_highlighting() {
                sink.highlight_skip(&chunk[run..stop]);
            }
            if self.pending {
                self.pending_owned
                    .extend_from_slice(&chunk[self.pending_from..]);
                self.pending_from = 0;
            }
        }
        Ok(())
    }

    /// Ends the open section at `at`. The selected lines from `run` are not
    /// output yet. Pending blank lines are not part of the section.
    fn close<W: Write>(
        &mut self,
        chunk: &[u8],
        run: usize,
        at: usize,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let stop = if self.pending { self.pending_from } else { at };
        if self.emit_selected {
            sink.lines(&chunk[run..stop], 0, false)?;
        } else if sink.syntax_highlighting() {
            sink.highlight_skip(&chunk[run..stop]);
        }
        if self.pending {
            self.pending = false;
            if self.emit_other {
                self.flush_pending(chunk, at, sink)?;
            } else if sink.syntax_highlighting() {
                sink.highlight_skip(&self.pending_owned);
                sink.highlight_skip(&chunk[self.pending_from..at]);
            }
            self.pending_owned.clear();
        }
        self.open = None;
        Ok(())
    }

    /// Outputs the pending blank lines that end before `at`.
    fn flush_pending<W: Write>(
        &mut self,
        chunk: &[u8],
        at: usize,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let mut lineno = self.pending_lineno;
        if !self.pending_owned.is_empty() {
            sink.lines(&self.pending_owned, lineno, false)?;
            lineno += count_lines(&self.pending_owned);
        }
        sink.lines(&chunk[self.pending_from..at], lineno, false)
    }

    fn finish<W: Write>(&mut self, sink: &mut Sink<W>) -> io::Result<()> {
        if self.open.is_some() {
            self.close(&[], 0, 0, sink)?;
        }
        Ok(())
    }
}

/// One line of the current top-level block: 8 bytes.
#[derive(Clone, Copy)]
struct BlockLine {
    /// Indentation, or `WIDE` (the exact indentation is in `Blocks::wide`),
    /// or `BLANK`.
    indent: u32,
    /// `MATCHED`, `SELECTED` and `KEPT`.
    flags: u8,
}

const BLANK: u32 = u32::MAX;
/// The indentation is `u32::MAX - 1` or more.
const WIDE: u32 = u32::MAX - 1;
/// The line matches a section pattern (the `:` mark of `-n`).
const MATCHED: u8 = 1;
/// A match selects the section of this line.
const SELECTED: u8 = 2;
/// The line filters keep the line (set only when `Blocks::filtered`).
const KEPT: u8 = 4;

/// `-p` and `-t`: a line can select the section of an earlier line, so the
/// lines of the current top-level block are held until the block ends. A
/// block starts at each line that has no parent; no later line can select a
/// line before it.
struct Blocks<'a> {
    matcher: &'a Matcher,
    tab: usize,
    /// Levels up from a match to the selected ancestor (`usize::MAX`: top).
    level: usize,
    invert: bool,
    /// Output lines; false with `-c`. Then the block bytes are not kept.
    emit: bool,
    /// Count the output lines (`-v -c`).
    tally: bool,
    /// `tally` with line filters: each line has its `KEPT` flag.
    filtered: bool,
    lines: Vec<BlockLine>,
    /// Line indices and exact indentations of the `WIDE` lines, in order.
    wide: Vec<(usize, u64)>,
    /// The open sections: indices of the ancestors of the next line.
    stack: Vec<usize>,
    /// Block bytes from earlier chunks.
    owned: Vec<u8>,
    /// Start of the block bytes in the current chunk.
    base: usize,
    first_lineno: u64,
    /// A line of the current block is selected.
    selected_any: bool,
    /// Smallest stack position of a selected open section (`usize::MAX`:
    /// none). Every open section above it is not selected.
    selected_depth: usize,
}

impl Blocks<'_> {
    fn chunk<W: Write>(
        &mut self,
        chunk: &[u8],
        lineno: &mut u64,
        numbers: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let mut search = self.matcher.lines(chunk, true);
        self.base = 0;
        let mut at = 0;
        // No block skip is possible before this offset.
        let mut skip_until = 0;
        while at < chunk.len() {
            if !self.invert && !self.selected_any && at >= skip_until {
                // Blocks without a match give no output: skip to the start of
                // the block that contains the next match. A column-0 line is
                // always a block start, and the blocks before it end there.
                let stop = search.find(at).unwrap_or(chunk.len());
                skip_until = stop;
                // This span has no matches. When the open line is at
                // column one and has a parent, more column-one lines are
                // its siblings. They cannot end the block. Only the last
                // one remains on the stack.
                if stop - at >= 4096
                    && !self.filtered
                    && self.stack.len() >= 2
                    && let Some(open) = self.stack.last_mut()
                    && self.lines[*open].indent == 1
                    && let Some(n) = one_space_siblings(&chunk[at..stop])
                {
                    self.lines.resize(
                        self.lines.len() + n,
                        BlockLine {
                            indent: 1,
                            flags: 0,
                        },
                    );
                    *open = self.lines.len() - 1;
                    *lineno += n as u64;
                    at = stop;
                    continue;
                }
                if let Some(top) = last_column0_line(chunk, at, stop)
                    && top > at
                {
                    if numbers {
                        *lineno += count_lf(&chunk[at..top]);
                    }
                    if sink.syntax_highlighting() {
                        self.end_block(&chunk[..at], sink)?;
                        sink.highlight_skip(&chunk[at..top]);
                        self.base = top;
                    } else {
                        self.drop_block();
                    }
                    at = top;
                    continue;
                }
            }
            let end = line_end(chunk, at);
            let width = indent(content(&chunk[at..end]), self.tab);
            let Some(width) = width else {
                if self.lines.is_empty() {
                    // A blank line before the first block belongs to no
                    // block (spec 4.3): print it at once (-v) or drop it.
                    if self.invert && (self.emit || self.tally) {
                        sink.lines(&chunk[at..end], *lineno, false)?;
                        if sink.should_stop() {
                            return Ok(());
                        }
                    } else if sink.syntax_highlighting() {
                        sink.highlight_skip(&chunk[at..end]);
                    }
                } else {
                    let flags = if self.filtered {
                        kept(&chunk[at..end], sink)
                    } else {
                        0
                    };
                    self.lines.push(BlockLine {
                        indent: BLANK,
                        flags,
                    });
                }
                *lineno += 1;
                at = end;
                continue;
            };
            // A `WIDE` record is `WIDE` or more, so the comparison of the
            // records is exact unless both are `WIDE`; then the exact widths
            // decide.
            let indent = if width < u64::from(WIDE) {
                width as u32
            } else {
                WIDE
            };
            while let Some(&open) = self.stack.last() {
                let o = self.lines[open].indent;
                if o < indent || (o == WIDE && indent == WIDE && self.wide_width(open) < width) {
                    break;
                }
                self.stack.pop();
                if self.stack.len() == self.selected_depth {
                    self.selected_depth = usize::MAX;
                }
            }
            if self.stack.is_empty() {
                // A line with no parent starts a new block.
                self.end_block(&chunk[..at], sink)?;
                if sink.should_stop() {
                    return Ok(());
                }
                self.base = at;
                self.first_lineno = *lineno;
            }
            let index = self.lines.len();
            let depth = self.stack.len();
            // A match selects the ancestor `level` levels up (stack position
            // `depth - level`), the top if there are fewer ancestors, the
            // line itself if none. It changes nothing if that section is
            // inside a selected section (only -n needs the mark).
            let needed =
                numbers || depth == 0 || self.selected_depth > depth.saturating_sub(self.level);
            let matched = needed && search.is_match_at(at, end);
            if indent == WIDE {
                self.wide.push((index, width));
            }
            let mut flags = if matched { MATCHED } else { 0 };
            if self.filtered {
                flags |= kept(&chunk[at..end], sink);
            }
            self.lines.push(BlockLine { indent, flags });
            if matched {
                if !self.invert && sink.stop_on_section() {
                    sink.mark_file_matched()?;
                    return Ok(());
                }
                let target_pos = depth.saturating_sub(self.level);
                let target = if depth == 0 {
                    index
                } else {
                    self.stack[target_pos]
                };
                self.lines[target].flags |= SELECTED;
                self.selected_any = true;
                self.selected_depth = self.selected_depth.min(target_pos);
            }
            self.stack.push(index);
            *lineno += 1;
            at = end;
        }
        if self.emit && !self.lines.is_empty() {
            self.owned.extend_from_slice(&chunk[self.base..]);
        }
        Ok(())
    }

    /// The exact indentation of the `WIDE` line `index`.
    #[cold]
    fn wide_width(&self, index: usize) -> u64 {
        let at = self.wide.partition_point(|&(i, _)| i < index);
        self.wide[at].1
    }

    /// Outputs the current block. `tail` ends where the block ends; the
    /// block bytes start at `self.base` in it (after `self.owned`).
    fn end_block<W: Write>(&mut self, tail: &[u8], sink: &mut Sink<W>) -> io::Result<()> {
        if self.lines.is_empty() {
            return Ok(());
        }
        let bytes = if !self.emit {
            &[][..]
        } else if self.owned.is_empty() {
            &tail[self.base..]
        } else {
            self.owned.extend_from_slice(&tail[self.base..]);
            &self.owned[..]
        };
        if !self.selected_any {
            // No selection: no line matched, so with -v the whole block is
            // output as it is, and without -v nothing.
            if self.invert {
                sink.lines(bytes, self.first_lineno, false)?;
                if self.tally {
                    sink.count_kept(count_kept(&self.lines, self.filtered));
                }
            } else if sink.syntax_highlighting() {
                sink.highlight_skip(bytes);
            }
            self.drop_block();
            return Ok(());
        }
        if !self.invert
            && !self.tally
            && !sink.line_numbers()
            && self.lines[0].flags & SELECTED != 0
        {
            // The root covers every non-blank line in the block. The walk
            // would count one section and drop only the trailing blanks.
            sink.section();
            if self.emit {
                let blanks = self
                    .lines
                    .iter()
                    .rev()
                    .take_while(|line| line.indent == BLANK)
                    .count();
                let end = if blanks == 0 {
                    bytes.len()
                } else {
                    let unterminated = usize::from(bytes.last() != Some(&b'\n'));
                    memchr::memrchr_iter(b'\n', bytes)
                        .nth(blanks - unterminated)
                        .expect("a selected root precedes the trailing blank lines")
                        + 1
                };
                sink.lines(&bytes[..end], self.first_lineno, false)?;
                if sink.syntax_highlighting() {
                    sink.highlight_skip(&bytes[end..]);
                }
            }
        } else if self.tally {
            self.walk::<true, W>(bytes, sink)?;
        } else {
            self.walk::<false, W>(bytes, sink)?;
        }
        self.drop_block();
        Ok(())
    }

    /// Outputs a block with a selection. `TALLY`: count the output lines
    /// (`-v -c`) from the records; there are no block bytes.
    fn walk<const TALLY: bool, W: Write>(
        &self,
        bytes: &[u8],
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let mut out = BlockOutput {
            bytes,
            emit: self.emit,
            numbers: sink.line_numbers(),
            themed: sink.syntax_highlighting(),
            pos: 0,
            pending: 0,
            run: 0,
            run_out: false,
            lineno: self.first_lineno,
        };
        // Indentation of the outermost open selected section: a later
        // non-blank line is in the union while it is deeper. `cover_wide`
        // is its exact width if it is `WIDE`.
        let mut cover: Option<u32> = None;
        let mut cover_wide = 0;
        // Blank lines that wait for the next non-blank line.
        let mut blanks = 0;
        let mut wide = self.wide.iter();
        let mut kept = 0;
        for (i, line) in self.lines.iter().enumerate() {
            if line.indent == BLANK {
                blanks += 1;
                continue;
            }
            let exact = if line.indent == WIDE {
                wide.next().expect("a WIDE line has an entry").1
            } else {
                0
            };
            let continues = cover.is_some_and(|c| {
                line.indent > c || (c == WIDE && line.indent == WIDE && exact > cover_wide)
            });
            // Blank lines belong to a section only if it continues.
            out.lines(blanks, continues != self.invert, false, sink)?;
            if TALLY && continues != self.invert {
                kept += count_kept(&self.lines[i - blanks..i], self.filtered);
            }
            blanks = 0;
            if !continues {
                cover = None;
                if line.flags & SELECTED != 0 {
                    sink.section();
                    cover = Some(line.indent);
                    cover_wide = exact;
                }
            }
            let inside = cover.is_some();
            out.lines(1, inside != self.invert, line.flags & MATCHED != 0, sink)?;
            if TALLY && inside != self.invert {
                kept += count_kept(&self.lines[i..=i], self.filtered);
            }
        }
        out.lines(blanks, self.invert, false, sink)?;
        if TALLY {
            if self.invert {
                kept += count_kept(&self.lines[self.lines.len() - blanks..], self.filtered);
            }
            sink.count_kept(kept);
        }
        out.finish(sink)
    }

    /// Forgets the current block.
    fn drop_block(&mut self) {
        self.lines.clear();
        self.wide.clear();
        self.stack.clear();
        self.owned.clear();
        self.selected_any = false;
        self.selected_depth = usize::MAX;
    }

    fn finish<W: Write>(&mut self, sink: &mut Sink<W>) -> io::Result<()> {
        self.base = 0;
        self.end_block(&[], sink)
    }
}

/// Writes the lines of a block in runs (or one by one with `-n`). Line ends
/// are found only where the output decision changes: a block that is output
/// as one run needs no search.
struct BlockOutput<'b> {
    bytes: &'b [u8],
    emit: bool,
    numbers: bool,
    themed: bool,
    /// A line start in `bytes`.
    pos: usize,
    /// Lines after `pos` that belong to the current run.
    pending: usize,
    /// Start of the current run of lines with the same decision.
    run: usize,
    run_out: bool,
    lineno: u64,
}

impl BlockOutput<'_> {
    /// Moves `pos` over the pending lines.
    #[inline]
    fn locate(&mut self) {
        for _ in 0..self.pending {
            self.pos = line_end(self.bytes, self.pos);
        }
        self.pending = 0;
    }

    /// The next `n` lines are output (`out`) or not.
    #[inline]
    fn lines<W: Write>(
        &mut self,
        n: usize,
        out: bool,
        matched: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        if n == 0 || !self.emit {
            return Ok(());
        }
        if self.numbers {
            if out {
                let previous = self.pos;
                self.locate();
                let start = self.pos;
                if self.themed {
                    sink.highlight_skip(&self.bytes[previous..start]);
                }
                self.pending = n;
                self.locate();
                let lines = &self.bytes[start..self.pos];
                if n == 1 {
                    sink.line(lines, self.lineno, matched)?;
                } else {
                    sink.lines(lines, self.lineno, matched)?;
                }
            } else {
                self.pending += n;
            }
            self.lineno += n as u64;
        } else if out == self.run_out {
            self.pending += n;
        } else {
            self.locate();
            if self.run_out {
                sink.lines(&self.bytes[self.run..self.pos], 0, false)?;
            } else if self.themed {
                sink.highlight_skip(&self.bytes[self.run..self.pos]);
            }
            self.run = self.pos;
            self.run_out = out;
            self.pending = n;
        }
        Ok(())
    }

    /// Outputs the last run; it ends at the end of the block.
    fn finish<W: Write>(&mut self, sink: &mut Sink<W>) -> io::Result<()> {
        if self.emit {
            if !self.numbers && self.run_out {
                sink.lines(&self.bytes[self.run..], 0, false)?;
            } else if self.themed {
                let start = if self.numbers { self.pos } else { self.run };
                sink.highlight_skip(&self.bytes[start..]);
            }
        }
        Ok(())
    }
}

/// The `KEPT` flag of a line (`Blocks::filtered`). Out of line: the hot
/// loop of the block engine does not need the filter code.
#[cold]
#[inline(never)]
fn kept<W: Write>(line: &[u8], sink: &Sink<W>) -> u8 {
    if sink.keeps(content(line)) { KEPT } else { 0 }
}

/// Output lines that the line filters keep among `lines` (`-v -c`); with
/// no filters, all of them.
fn count_kept(lines: &[BlockLine], filtered: bool) -> u64 {
    if filtered {
        lines.iter().filter(|l| l.flags & KEPT != 0).count() as u64
    } else {
        lines.len() as u64
    }
}

/// Count the lines if they are all complete, non-blank lines indented
/// exactly one space. Leave other spans to the general parser.
fn one_space_siblings(bytes: &[u8]) -> Option<usize> {
    if bytes.last() != Some(&b'\n') {
        return None;
    }
    let mut at = 0;
    let mut n = 0;
    for lf in memchr::memchr_iter(b'\n', bytes) {
        let line = &bytes[at..lf];
        let [b' ', second, ..] = line else {
            return None;
        };
        if matches!(second, b' ' | b'\t') || (*second == b'\r' && line.len() == 2) {
            return None;
        }
        at = lf + 1;
        n += 1;
    }
    Some(n)
}

/// Start of the last column-0 non-blank line that starts in `from..=to`
/// (`from` and `to` are line starts or the end of `chunk`).
fn last_column0_line(chunk: &[u8], from: usize, to: usize) -> Option<usize> {
    let column0 = |s: usize| match chunk.get(s) {
        None | Some(b' ' | b'\t' | b'\n') => false,
        Some(b'\r') => chunk.get(s + 1) != Some(&b'\n'),
        Some(_) => true,
    };
    if column0(to) {
        return Some(to);
    }
    memchr::memrchr_iter(b'\n', &chunk[from..to])
        .map(|i| from + i + 1)
        .find(|&start| start < to && column0(start))
        .or_else(|| column0(from).then_some(from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::MatchOptions;
    use crate::sink::{Count, SinkOptions};

    fn options(matcher: &Matcher, select: Select, invert: bool) -> TextOptions<'_> {
        TextOptions {
            section: Some(matcher),
            select,
            invert,
            begin: None,
            until: None,
            tab_width: 8,
        }
    }

    #[test]
    fn highlight_context_in_input_order() {
        use crate::highlight::{Class, Theme, test_scanner::Scanner};

        struct Chunked<'a>(&'a [u8], usize);
        impl Read for Chunked<'_> {
            fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
                let n = self.1.min(dst.len()).min(self.0.len());
                dst[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }

        let matcher = |p: &str| Matcher::new(&[p.into()], MatchOptions::default()).unwrap();
        let needle = matcher("HIT");
        let begin = matcher("^root");
        let small = b"OPEN!\n first\n\nroot\n HIT\n\n still child\n\nnext\n A\nleaf HIT\n last\n\n";
        let mut wide = b"OPEN!\n parent\n".to_vec();
        wide.extend_from_slice(&b"skip\n child\n".repeat(900));
        wide.extend_from_slice(small);
        for input in [&small[..], &wide] {
            for select in [Select::Own, Select::Parent(1), Select::Top] {
                for invert in [false, true] {
                    for numbers in [false, true] {
                        for size in [9, CHUNK] {
                            let mut opts = options(&needle, select, invert);
                            if input == small {
                                opts.begin = Some(&begin);
                            }
                            let trace = std::rc::Rc::default();
                            let mut bytes = Vec::new();
                            let mut sink = Sink::new(
                                &mut bytes,
                                SinkOptions {
                                    exclude: Some(matcher("still")),
                                    line_numbers: numbers,
                                    color: true,
                                    syntax_highlight: Some(None),
                                    ..SinkOptions::default()
                                },
                            );
                            sink.set_test_scanner(Box::new(Scanner {
                                trace: std::rc::Rc::clone(&trace),
                                word: b"OPEN!",
                                active: false,
                            }));
                            Text::new(opts)
                                .process(Chunked(input, size), &mut Vec::new(), &mut sink)
                                .unwrap();
                            assert!(sink.end_file().unwrap());
                            let trace = trace.borrow();
                            assert_eq!(trace.seen, input, "{select:?} {invert} {numbers} {size}");
                            assert!(!trace.printed.iter().any(|line| line.starts_with(b" still")));
                            let style = Theme::DARK.style(Class::Comment);
                            assert!(bytes.windows(style.len()).any(|w| w == style));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn adjacent_prefix_sections_share_one_write() {
        #[derive(Default)]
        struct Writes(Vec<Vec<u8>>);
        impl Write for Writes {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.push(bytes.to_vec());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let chunk = b"interface A\n child\ninterface B\r\n\tchild\ninterface C";
        let pattern = "^interface";
        let re = regex::bytes::Regex::new(pattern).unwrap();
        let matcher = Matcher::new(&[pattern.into()], MatchOptions::default()).unwrap();
        assert_eq!(
            chunk
                .split(|&b| b == b'\n')
                .filter(|line| re.is_match(line))
                .count(),
            3
        );
        let mut writes = Writes::default();
        let mut sink = Sink::new(&mut writes, SinkOptions::default());
        let mut engine = Engine::new(&options(&matcher, Select::Own, false), &sink);
        engine.chunk(chunk, &mut sink).unwrap();
        engine.finish(&mut sink).unwrap();
        assert!(sink.end_file().unwrap());
        assert_eq!(writes.0, [chunk]);
    }

    fn run_chunks(
        chunks: &[&[u8]],
        pattern: &str,
        select: Select,
        sink_opts: SinkOptions,
    ) -> (Vec<u8>, bool) {
        let matcher = Matcher::new(&[pattern.into()], MatchOptions::default()).unwrap();
        let mut out = Vec::new();
        let mut sink = Sink::new(&mut out, sink_opts);
        let mut engine = Engine::new(&options(&matcher, select, false), &sink);
        for chunk in chunks {
            engine.chunk(chunk, &mut sink).unwrap();
        }
        engine.finish(&mut sink).unwrap();
        let matched = sink.end_file().unwrap();
        (out, matched)
    }

    #[test]
    fn prefix_stream_matches_regex_across_chunk_boundaries() {
        let input = b"\n indented prelude\r\ninterface A\n\n \r\n\tindent\n\ninterface B\r\n\xFF\ninterface\r\n \r\r\n\r\ninterface C\n \n\t";
        let want =
            b"interface A\n\n \r\n\tindent\ninterface B\r\ninterface\r\n \r\r\ninterface C\n";
        // The extra repetition forces the general regex engine but cannot
        // change which lines match on single-line contents.
        let regex_pattern = "^interface.*";
        let re = regex::bytes::Regex::new(regex_pattern).unwrap();
        assert_eq!(
            input
                .split_inclusive(|&b| b == b'\n')
                .filter(|line| re.is_match(content(line)))
                .count(),
            4
        );
        let lines: Vec<_> = input.split_inclusive(|&b| b == b'\n').collect();
        for i in 0..lines.len() {
            for j in i..lines.len() {
                let a = lines[..i].concat();
                let b = lines[i..j].concat();
                let c = lines[j..].concat();
                let chunks = [&a[..], &b[..], &c[..]];
                let fast = run_chunks(&chunks, "^interface", Select::Own, SinkOptions::default());
                let reference =
                    run_chunks(&chunks, regex_pattern, Select::Own, SinkOptions::default());
                assert_eq!(fast, reference, "cuts at {i} and {j}");
                assert_eq!(fast, (want.to_vec(), true));
            }
        }
    }

    #[test]
    fn prefix_stream_resumes_after_regex_gap_scan() {
        let mut input = b"interface A\n child\n\nother\n".to_vec();
        input.extend(b" no-match\n".repeat(200));
        input.extend(b"interface Z\r\n child");
        let chunks = [&input[..]];
        let fast = run_chunks(&chunks, "^interface", Select::Own, SinkOptions::default());
        let reference = run_chunks(&chunks, "^interface.*", Select::Own, SinkOptions::default());
        assert_eq!(fast, reference);
        assert_eq!(
            fast,
            (b"interface A\n child\ninterface Z\r\n child".to_vec(), true)
        );
    }

    #[test]
    fn selected_root_keeps_internal_blanks_only() {
        let pattern = r"^  needle$";
        let re = regex::bytes::Regex::new(pattern).unwrap();
        let start = b" root\r\n  candidate\n\t \r\n";
        let hit = b"  needle\r\n";
        let trailing: &[&[u8]] = &[b"", b" \r\n", b" \r\n\t", b"\t"];
        assert!(re.is_match(content(hit)));
        let want = [start.as_slice(), hit.as_slice()].concat();
        for select in [Select::Parent(1), Select::Top] {
            for blanks in trailing {
                let chunks = [b"\n".as_slice(), start, hit, blanks];
                assert_eq!(
                    run_chunks(&chunks, pattern, select, SinkOptions::default()),
                    (want.clone(), true),
                );
                let count = SinkOptions {
                    count: Some(Count::Sections),
                    ..SinkOptions::default()
                };
                assert_eq!(
                    run_chunks(&chunks, pattern, select, count),
                    (b"1\n".to_vec(), true)
                );
            }
        }
    }

    #[test]
    fn batched_siblings_preserve_the_last_parent_and_its_line_number() {
        let pattern = r"^  needle$";
        let re = regex::bytes::Regex::new(pattern).unwrap();
        let siblings = b" sibling\n".repeat(1000);
        let chunks: &[&[u8]] = &[b"root\n first\n", &siblings, b"  needle\r\n"];
        assert!(!re.is_match(b" sibling"));
        assert!(re.is_match(content(chunks[2])));
        let numbered = SinkOptions {
            line_numbers: true,
            ..SinkOptions::default()
        };
        assert_eq!(
            run_chunks(chunks, pattern, Select::Parent(1), numbered),
            (b"1002- sibling\n1003:  needle\r\n".to_vec(), true)
        );
        assert_eq!(
            run_chunks(chunks, pattern, Select::Top, SinkOptions::default()),
            (chunks.concat(), true)
        );
    }

    #[test]
    fn one_space_siblings_stop_at_the_first_other_line() {
        let prefix: &[u8] = b" x\n \xFF\r\n \r\r\n";
        let re = regex::bytes::Regex::new(r"(?-u)^ [^ \t]").unwrap();
        for stop in [b"".as_slice(), b" \r\n", b"\ty\n", b"y\n", b"  y\n", b" y"] {
            let bytes = [prefix, stop].concat();
            let lines = bytes.split_inclusive(|&b| b == b'\n');
            let all_siblings = lines
                .clone()
                .all(|l| l.ends_with(b"\n") && re.is_match(content(l)));
            assert_eq!(
                one_space_siblings(&bytes),
                all_siblings.then(|| lines.count())
            );
        }
    }

    #[test]
    fn last_column0_line_finds_block_starts() {
        let c = b"a\n b\n\nc\n \r\n d\n\re\n";
        assert_eq!(last_column0_line(c, 0, c.len()), Some(14));
        assert_eq!(last_column0_line(c, 0, 14), Some(14));
        assert_eq!(last_column0_line(c, 0, 11), Some(6));
        assert_eq!(last_column0_line(c, 0, 6), Some(6));
        assert_eq!(last_column0_line(c, 0, 5), Some(0));
        assert_eq!(last_column0_line(c, 2, 5), None);
        assert_eq!(last_column0_line(b"\r", 0, 0), Some(0));
        assert_eq!(last_column0_line(b"", 0, 0), None);
    }

    #[test]
    fn reverse_block_skip_agrees_with_regex_on_line_starts() {
        let chunk = b"\n indented\r\n\tindented\nroot\n\r\n\xff\nchild\n \n\r";
        let column0 = regex::bytes::Regex::new(r"(?-u)^[^ \t]").unwrap();
        let mut lines = Vec::new();
        let mut offset = 0;
        for line in chunk.split_inclusive(|&b| b == b'\n') {
            lines.push((offset, column0.is_match(content(line))));
            offset += line.len();
        }
        lines.push((offset, false));
        for (i, &(from, _)) in lines.iter().enumerate() {
            for (j, &(to, _)) in lines.iter().enumerate().skip(i) {
                let expected = lines[i..=j].iter().rfind(|&&(_, hit)| hit).map(|p| p.0);
                assert_eq!(
                    last_column0_line(chunk, from, to),
                    expected,
                    "{from}..={to}"
                );
            }
        }
    }

    /// Spec 4.3: under -p/-t, blank lines before the first block are not
    /// held; they are dropped, or printed at once with -v.
    #[test]
    fn blank_lines_before_the_first_block_are_not_held() {
        let m = Matcher::new(&["x".into()], MatchOptions::default()).unwrap();
        for select in [Select::Parent(1), Select::Top] {
            for invert in [false, true] {
                let mut out = Vec::new();
                let mut sink = Sink::new(&mut out, SinkOptions::default());
                sink.start_file(b"-");
                let opts = options(&m, select, invert);
                let mut engine = Engine::new(&opts, &sink);
                engine.chunk(b"\n \n\t\n", &mut sink).unwrap();
                engine.chunk(b"\n", &mut sink).unwrap();
                let Kind::Blocks(blocks) = &engine.kind else {
                    panic!("block engine expected");
                };
                assert!(blocks.lines.is_empty() && blocks.owned.is_empty());
                drop(engine);
                drop(sink);
                let want: &[u8] = if invert { b"\n \n\t\n\n" } else { b"" };
                assert_eq!(out, want, "{select:?} invert={invert}");
            }
        }
    }

    /// Review 01b, defect 6: `-v -c` with -p/-t counts the output lines of
    /// a block without the block bytes, with and without line filters.
    #[test]
    fn inverted_count_does_not_hold_block_bytes() {
        let m = Matcher::new(&["x".into()], MatchOptions::default()).unwrap();
        let filter = |p: &str| Some(Matcher::new(&[p.into()], MatchOptions::default()).unwrap());
        // Blocks "r a b (blank)" (no match) and "q c x". -v outputs the
        // first block and, with -p, q.
        for select in [Select::Parent(1), Select::Top] {
            let parent = select == Select::Parent(1);
            let cases = [
                (None, None, if parent { "5\n" } else { "4\n" }),
                (filter("a|q"), None, if parent { "2\n" } else { "1\n" }),
                (None, filter("b"), if parent { "4\n" } else { "3\n" }),
                (filter("a|b|r"), filter("b"), "2\n"),
            ];
            for (include, exclude, want) in cases {
                let mut out = Vec::new();
                let opts = SinkOptions {
                    include,
                    exclude,
                    count: Some(Count::Lines),
                    ..SinkOptions::default()
                };
                let mut sink = Sink::new(&mut out, opts);
                sink.start_file(b"-");
                let opts = options(&m, select, true);
                let mut engine = Engine::new(&opts, &sink);
                engine.chunk(b"r\n a\n", &mut sink).unwrap();
                engine.chunk(b" b\n\nq\n c\n", &mut sink).unwrap();
                engine.chunk(b"  x\n", &mut sink).unwrap();
                let Kind::Blocks(blocks) = &engine.kind else {
                    panic!("block engine expected");
                };
                assert!(blocks.owned.is_empty(), "{select:?}");
                engine.finish(&mut sink).unwrap();
                drop(engine);
                sink.end_file().unwrap();
                drop(sink);
                assert_eq!(String::from_utf8(out).unwrap(), want, "{select:?}");
            }
        }
    }
}
