//! The output sink, shared by all input formats.
//!
//! An engine gives the sink the lines it outputs (with their input line
//! numbers and a "matched" mark) and tells it about each selected section.
//! The sink does the rest of the pipeline: the line filters (`--include`,
//! `--exclude`), line numbers, file headers, the count and the buffered write.

use std::io::{self, Write};
use std::ops::Range;
use std::path::Path;

use crate::color::{self, RESET, StyleWrite, Styled, WriteStyle};
use crate::highlight::{self, Span, State, Syntax, Theme};
use crate::lines::{content, count_lf, count_lines, is_blank, line_end};
use crate::matcher::Matcher;

/// What `-c` counts (spec 4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// Selected sections that are not inside another selected section.
    Sections,
    /// Output lines after the line filters.
    Lines,
}

/// Settings of the sink.
#[derive(Debug, Default)]
pub struct SinkOptions {
    pub include: Option<Matcher>,
    pub exclude: Option<Matcher>,
    pub line_numbers: bool,
    pub count: Option<Count>,
    /// Print `==> FILE <==` before the output of each file (spec 5).
    pub headers: bool,
    /// Print `FILE:` before each count.
    pub count_labels: bool,
    /// Flush after each input chunk (interactive output).
    pub flush_chunks: bool,
    /// Flush after each write of output lines (`--line-buffered`).
    pub line_buffered: bool,
    /// Print only the names of files with a selection (`-l`).
    pub files_with_matches: bool,
    /// Emit ANSI colors for file headers and matched text.
    pub color: bool,
    /// Pattern whose matches are highlighted in bold red when `color` is true.
    pub highlight: Option<Matcher>,
    /// Skip blank lines when highlighting (true for section patterns).
    pub highlight_skip_blank: bool,
    /// None disables syntax colors. Some(None) lets the sink detect the syntax.
    pub syntax_highlight: Option<Option<Syntax>>,
    /// The styles of syntax colors. None uses [Theme::DARK].
    pub theme: Option<&'static Theme>,
}

/// The output sink.
pub struct Sink<W: Write> {
    include: Option<Matcher>,
    exclude: Option<Matcher>,
    numbers: bool,
    count: Option<Count>,
    files_with_matches: bool,
    highlight: Option<Matcher>,
    highlight_skip_blank: bool,
    flush_chunks: bool,
    /// The parts of one line, joined for a line filter.
    joined: Vec<u8>,
    syntax: Option<Box<State>>,
    out: Output<W>,
}

/// The writer and its state, apart from the filters so that both can be
/// borrowed at the same time.
struct Output<W: Write> {
    w: W,
    escape: Option<WriteStyle<W>>,
    /// Flush after each write of output lines.
    line_buffered: bool,
    headers: bool,
    count_labels: bool,
    files_with_matches: bool,
    color: bool,
    themed: bool,
    input_escape: highlight::InputEscape,
    theme: &'static Theme,
    label: Vec<u8>,
    /// No output for the current file yet.
    fresh: bool,
    /// Some output was written (for any file).
    wrote_any: bool,
    /// The last byte written was LF.
    ends_lf: bool,
    /// Lines output or sections counted for the current file.
    n: u64,
    /// True once `-l` has recorded a selection for the current file.
    stop: bool,
}

impl<W: Write> Sink<W> {
    pub fn new(w: W, opts: SinkOptions) -> Sink<W> {
        let count = if opts.files_with_matches {
            None
        } else {
            opts.count
        };
        let color = opts.color && count.is_none() && !opts.files_with_matches;
        let highlight = if color { opts.highlight } else { None };
        let syntax = opts.syntax_highlight.filter(|_| color);
        Sink {
            include: opts.include,
            exclude: opts.exclude,
            numbers: opts.line_numbers,
            count,
            files_with_matches: opts.files_with_matches,
            highlight,
            highlight_skip_blank: opts.highlight_skip_blank,
            flush_chunks: opts.flush_chunks,
            joined: Vec::new(),
            syntax: syntax.map(|explicit| Box::new(State::new(explicit))),
            out: Output {
                w,
                escape: None,
                line_buffered: opts.line_buffered,
                headers: opts.headers && count.is_none() && !opts.files_with_matches,
                count_labels: opts.count_labels,
                files_with_matches: opts.files_with_matches,
                color,
                themed: syntax.is_some(),
                input_escape: highlight::InputEscape::default(),
                theme: opts.theme.unwrap_or(&Theme::DARK),
                label: Vec::new(),
                fresh: true,
                wrote_any: false,
                ends_lf: true,
                n: 0,
                stop: false,
            },
        }
    }

    /// Starts the output of one input. `label` (the file name as bytes) is
    /// used in headers and counts.
    pub fn start_file(&mut self, label: &[u8]) {
        self.out.label.clear();
        self.out.label.extend_from_slice(label);
        self.out.fresh = true;
        self.out.n = 0;
        self.out.stop = false;
        if let Some(state) = &mut self.syntax {
            state.reset();
            self.out.input_escape = highlight::InputEscape::default();
        }
    }

    /// Ends the output of one input. Prints the count with `-c`. Returns
    /// true if the input had a selection (spec 5, exit codes).
    pub fn end_file(&mut self) -> io::Result<bool> {
        let o = &mut self.out;
        if self.count.is_some() {
            if o.count_labels {
                o.w.write_all(&o.label)?;
                o.w.write_all(b":")?;
            }
            write_number(&mut o.w, o.n)?;
            o.w.write_all(b"\n")?;
            if o.line_buffered {
                o.w.flush()?;
            }
        }
        Ok(o.n > 0)
    }

    /// False if line output is not used (`-c` counts sections).
    #[inline]
    pub fn wants_lines(&self) -> bool {
        self.count != Some(Count::Sections)
    }

    pub(crate) fn interactive(&self) -> bool {
        self.flush_chunks
    }

    pub(crate) fn line_buffered(&self) -> bool {
        self.out.line_buffered
    }

    pub(crate) fn converted_header(&self) -> bool {
        self.out.fresh && self.out.headers
    }

    /// Converted output bypasses line formatting and can count as a
    /// document even when the serializer writes no bytes (empty TOML).
    pub(crate) fn converted_document(&mut self) {
        self.out.fresh = false;
        self.out.n += 1;
    }

    /// True if `-c` counts output lines.
    #[inline]
    pub fn counts_lines(&self) -> bool {
        self.count == Some(Count::Lines)
    }

    /// True if `--include` or `--exclude` is given.
    #[inline]
    pub fn has_filters(&self) -> bool {
        self.include.is_some() || self.exclude.is_some()
    }

    /// True if the line filters keep the line with this content.
    pub fn keeps(&self, content: &[u8]) -> bool {
        self.include.as_ref().is_none_or(|m| m.is_match(content))
            && !self.exclude.as_ref().is_some_and(|m| m.is_match(content))
    }

    /// Counts `n` output lines that the line filters keep (`-c` of output
    /// lines when the engine does not keep the line bytes).
    #[inline]
    pub fn count_kept(&mut self, n: u64) {
        self.out.n += n;
    }

    /// True if line numbers are printed, so engines must give exact numbers
    /// and "matched" marks.
    #[inline]
    pub fn line_numbers(&self) -> bool {
        self.numbers && self.count.is_none() && !self.files_with_matches
    }

    /// True once `-l` has already printed this file's name and reading can stop.
    #[inline]
    pub fn should_stop(&self) -> bool {
        self.out.stop
    }

    /// True if `-l` can stop immediately on the first non-inverted section
    /// match (no `--include` or `--exclude` can remove it).
    #[inline]
    pub fn stop_on_section(&self) -> bool {
        self.files_with_matches && self.include.is_none() && self.exclude.is_none()
    }

    /// Marks the current file as matched for `-l`, printing its name once.
    #[inline]
    pub fn mark_file_matched(&mut self) -> io::Result<()> {
        self.out.mark_file_matched()
    }

    /// Records one selected section that is not inside another one.
    #[inline]
    pub fn section(&mut self) {
        if self.count == Some(Count::Sections) {
            self.out.n += 1;
        }
    }

    /// Outputs `bytes`: one or more complete lines (the last line of the
    /// input can have no LF). `first` is the input line number of the first
    /// line. `matched` gives the `:` mark of `-n` (else `-`) to all lines.
    pub fn lines(&mut self, bytes: &[u8], first: u64, matched: bool) -> io::Result<()> {
        if bytes.is_empty() || self.count == Some(Count::Sections) || self.out.stop {
            return Ok(());
        }
        if self.syntax_highlighting() {
            return self.syntax_lines(bytes, first, matched);
        }
        let numbers = self.line_numbers();
        if self.include.is_none() && !numbers && self.highlight.is_none() {
            return match &self.exclude {
                None => self.out.bulk(bytes, self.count.is_some()),
                Some(exclude) => {
                    // Copy the runs between the excluded lines.
                    let counting = self.count.is_some();
                    let mut search = exclude.lines(bytes, false);
                    let mut at = 0;
                    while at < bytes.len() {
                        let Some(skip) = search.find(at) else {
                            return self.out.bulk(&bytes[at..], counting);
                        };
                        self.out.bulk(&bytes[at..skip], counting)?;
                        if self.out.stop {
                            return Ok(());
                        }
                        at = line_end(bytes, skip);
                    }
                    Ok(())
                }
            };
        }
        let mut search = self.include.as_ref().map(|m| m.lines(bytes, false));
        let mut number = first;
        let mut at = 0;
        while at < bytes.len() {
            let start = match &mut search {
                None => at,
                Some(s) => match s.find(at) {
                    Some(start) => start,
                    None => break,
                },
            };
            if numbers {
                number += count_lf(&bytes[at..start]);
            }
            let end = line_end(bytes, start);
            let line = &bytes[start..end];
            if !self
                .exclude
                .as_ref()
                .is_some_and(|m| m.is_match(content(line)))
            {
                if self.files_with_matches {
                    return self.out.mark_file_matched();
                }
                if self.count.is_some() {
                    self.out.n += 1;
                } else {
                    self.out.line(
                        line,
                        numbers.then_some((number, matched)),
                        self.highlight.as_ref(),
                        self.highlight_skip_blank,
                    )?;
                }
            }
            number += 1;
            at = end;
        }
        Ok(())
    }

    /// Outputs exactly one complete line (the last line of the input can
    /// have no LF), with its input line number and "matched" mark.
    #[inline]
    pub fn line(&mut self, line: &[u8], number: u64, matched: bool) -> io::Result<()> {
        if self.out.stop {
            return Ok(());
        }
        if self.include.is_some() || self.exclude.is_some() || self.syntax_highlighting() {
            return self.lines(line, number, matched);
        }
        if self.files_with_matches {
            return self.out.mark_file_matched();
        }
        match self.count {
            Some(Count::Sections) => Ok(()),
            Some(Count::Lines) => {
                self.out.n += 1;
                Ok(())
            }
            None => {
                let numbers = self.numbers.then_some((number, matched));
                self.out.line(
                    line,
                    numbers,
                    self.highlight.as_ref(),
                    self.highlight_skip_blank,
                )
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_scanner(&mut self, scanner: Box<dyn highlight::Highlighter>) {
        self.syntax.as_mut().unwrap().set_test_scanner(scanner);
    }

    /// True if the sink has a syntax scanner.
    #[inline]
    pub fn syntax_highlighting(&self) -> bool {
        self.syntax.is_some()
    }

    pub(crate) fn highlight_text_input(&mut self, path: Option<&Path>) {
        self.syntax
            .as_mut()
            .expect("highlighting is on")
            .text_input(path);
    }

    pub(crate) fn highlight_structured_input(&mut self, syntax: Syntax) {
        self.syntax
            .as_mut()
            .expect("highlighting is on")
            .structured_input(syntax);
    }

    pub(crate) fn highlight_needs_sample(&self) -> bool {
        self.syntax.as_ref().is_some_and(|s| s.needs_sample())
    }

    pub(crate) fn highlight_sample(&mut self, bytes: &[u8]) {
        self.syntax
            .as_mut()
            .expect("highlighting is on")
            .observe(bytes);
    }

    /// Pass complete source lines that do not print, in input order.
    /// Call this only when syntax highlighting is on.
    pub(crate) fn highlight_skip(&mut self, bytes: &[u8]) {
        self.syntax
            .as_mut()
            .expect("highlighting is on")
            .skip(bytes);
    }

    /// Scan one source line. A structured producer projects the spans onto
    /// the parts of this line that it prints.
    pub(crate) fn highlight_scan(&mut self, line: &[u8]) -> &[Span] {
        let state = self.syntax.as_mut().expect("highlighting is on");
        state.scan(line);
        &state.spans
    }

    pub(crate) fn highlight_spans(&self) -> &[Span] {
        &self.syntax.as_ref().expect("highlighting is on").spans
    }

    #[cold]
    #[inline(never)]
    fn syntax_lines(&mut self, bytes: &[u8], mut number: u64, matched: bool) -> io::Result<()> {
        let numbers = self.numbers;
        let mut start = 0;
        while start < bytes.len() {
            let end = line_end(bytes, start);
            let line = &bytes[start..end];
            if self.keeps(content(line)) {
                let state = self.syntax.as_mut().expect("highlighting is on");
                state.scan(line);
                self.out.themed_line(
                    line,
                    numbers.then_some((number, matched)),
                    &state.spans,
                    match_hits(line, self.highlight.as_ref(), self.highlight_skip_blank),
                )?;
            } else {
                self.highlight_skip(line);
            }
            start = end;
            number += 1;
        }
        Ok(())
    }

    /// Test the line filters before the producer scans source lines.
    pub(crate) fn keeps_parts(&mut self, parts: &[&[u8]]) -> bool {
        if !self.has_filters() {
            return true;
        }
        if let Some(line) = content_of(parts) {
            return self.keeps(line);
        }
        let mut line = std::mem::take(&mut self.joined);
        join_parts(&mut line, parts);
        let keep = self.keeps(content(&line));
        self.joined = line;
        keep
    }

    /// Print one line with spans projected from its source lines.
    /// The caller checks the line filters first.
    pub(crate) fn projected_line(
        &mut self,
        parts: &[&[u8]],
        number: u64,
        matched: bool,
        spans: &[Span],
        hits: Option<&[Range<usize>]>,
    ) -> io::Result<()> {
        let mut line = std::mem::take(&mut self.joined);
        join_parts(&mut line, parts);
        let result = self.out.themed_line(
            &line,
            self.numbers.then_some((number, matched)),
            spans,
            line_hits(
                &line,
                hits,
                self.highlight.as_ref(),
                self.highlight_skip_blank,
            ),
        );
        self.joined = line;
        result
    }

    /// True if the output has color (structured mode colors its hits).
    #[inline]
    pub fn colors(&self) -> bool {
        self.out.color
    }

    /// Outputs exactly one complete line that is the concatenation of
    /// `parts` (borrowed pieces, for example padding, the bytes of a member
    /// and an added LF), as [`Sink::line`] does. With `hits` (relative to
    /// the concatenation), those ranges get color; without, the highlight
    /// pattern does. The parts are joined only when a line filter or the
    /// highlight pattern must see the whole line.
    pub fn line_parts(
        &mut self,
        parts: &[&[u8]],
        number: u64,
        matched: bool,
        hits: Option<&[Range<usize>]>,
    ) -> io::Result<()> {
        if self.out.stop {
            return Ok(());
        }
        if self.syntax_highlighting() {
            let mut line = std::mem::take(&mut self.joined);
            join_parts(&mut line, parts);
            let result = self.syntax_line_parts(&line, number, matched, hits);
            self.joined = line;
            return result;
        }
        let mut joined = std::mem::take(&mut self.joined);
        joined.clear();
        let result = self.line_parts_with(parts, number, matched, hits, &mut joined);
        self.joined = joined;
        result
    }

    fn syntax_line_parts(
        &mut self,
        line: &[u8],
        number: u64,
        matched: bool,
        hits: Option<&[Range<usize>]>,
    ) -> io::Result<()> {
        if !self.keeps(content(line)) {
            self.highlight_skip(line);
            return Ok(());
        }
        let state = self.syntax.as_mut().expect("highlighting is on");
        state.scan(line);
        self.out.themed_line(
            line,
            self.numbers.then_some((number, matched)),
            &state.spans,
            line_hits(
                line,
                hits,
                self.highlight.as_ref(),
                self.highlight_skip_blank,
            ),
        )
    }

    fn line_parts_with(
        &mut self,
        parts: &[&[u8]],
        number: u64,
        matched: bool,
        hits: Option<&[Range<usize>]>,
        joined: &mut Vec<u8>,
    ) -> io::Result<()> {
        let join = |joined: &mut Vec<u8>| {
            if joined.is_empty() {
                for part in parts {
                    joined.extend_from_slice(part);
                }
            }
        };
        if self.include.is_some() || self.exclude.is_some() {
            let keep = match content_of(parts) {
                Some(c) => self.keeps(c),
                None => {
                    join(joined);
                    self.keeps(content(joined))
                }
            };
            if !keep {
                return Ok(());
            }
        }
        if self.files_with_matches {
            return self.out.mark_file_matched();
        }
        match self.count {
            Some(Count::Sections) => Ok(()),
            Some(Count::Lines) => {
                self.out.n += 1;
                Ok(())
            }
            None => {
                let numbers = self.numbers.then_some((number, matched));
                match (hits, &self.highlight) {
                    (None, Some(m)) => {
                        join(joined);
                        self.out
                            .line(joined, numbers, Some(m), self.highlight_skip_blank)
                    }
                    _ => self.out.line_spans(parts, numbers, hits.unwrap_or(&[])),
                }
            }
        }
    }

    /// Outputs complete lines that are the concatenation of `parts`, with
    /// no line filters, line numbers or color (the caller checks
    /// [`Sink::plain`]).
    pub fn bulk_parts(&mut self, parts: &[&[u8]]) -> io::Result<()> {
        if self.out.stop || self.count == Some(Count::Sections) {
            return Ok(());
        }
        let Some(last) = parts.iter().rev().find(|p| !p.is_empty()) else {
            return Ok(());
        };
        if self.files_with_matches {
            return self.out.mark_file_matched();
        }
        if self.count.is_some() {
            let lf: u64 = parts.iter().map(|p| count_lf(p)).sum();
            self.out.n += lf + u64::from(last.last() != Some(&b'\n'));
            return Ok(());
        }
        self.out.begin()?;
        for part in parts {
            self.out.w.write_all(part)?;
        }
        self.out.ends_lf = last.last() == Some(&b'\n');
        self.out.n += 1;
        if self.out.line_buffered {
            self.out.w.flush()?;
        }
        Ok(())
    }

    /// True if lines can go to [`Sink::bulk_parts`]: no line filters, line
    /// numbers or color.
    #[inline]
    pub fn plain(&self) -> bool {
        !self.has_filters() && !self.line_numbers() && !self.out.color
    }

    /// Called after each input chunk.
    #[inline]
    pub fn chunk_done(&mut self) -> io::Result<()> {
        if self.flush_chunks {
            self.out.w.flush()?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.out.w.flush()
    }

    pub(crate) fn writer_mut(&mut self) -> &mut W {
        &mut self.out.w
    }

    pub(crate) fn styled_writer(&mut self) -> Styled<'_, W> {
        self.out.styled_writer()
    }

    pub(crate) fn with_style_writer(mut self, escape: WriteStyle<W>) -> Self {
        self.out.escape = Some(escape);
        self
    }

    pub(crate) fn disable_color(&mut self) {
        self.out.color = false;
        self.out.themed = false;
        self.syntax = None;
        self.highlight = None;
    }

    pub(crate) fn set_theme(&mut self, theme: &'static Theme) {
        self.out.theme = theme;
    }

    /// The styles of syntax colors.
    pub(crate) fn theme(&self) -> &'static Theme {
        self.out.theme
    }
}

impl<W: Write> Output<W> {
    fn styled_writer(&mut self) -> Styled<'_, W> {
        Styled {
            inner: &mut self.w,
            escape: self.escape,
        }
    }

    /// Before the first output of a file: separator and header.
    #[inline]
    fn begin(&mut self) -> io::Result<()> {
        if self.fresh {
            self.fresh = false;
            if self.wrote_any && !self.ends_lf {
                // The previous input ended without LF; do not join its last
                // line with the output of this input.
                self.w.write_all(b"\n")?;
            }
            if self.headers {
                if self.wrote_any {
                    if self.themed && !self.input_escape.active() {
                        self.styled_writer().style(RESET)?;
                    }
                    self.w.write_all(b"\n")?;
                }
                let mut writer = Styled {
                    inner: &mut self.w,
                    escape: self.escape,
                };
                if self.themed && !self.input_escape.active() {
                    highlight::write_style(
                        &mut writer,
                        self.theme.file_header(),
                        &[b"==> ", &self.label, b" <=="],
                    )?;
                    self.w.write_all(b"\n")?;
                } else {
                    color::write_styled_header(
                        &mut writer,
                        &self.label,
                        self.color && !self.input_escape.active(),
                    )?;
                }
            }
            self.wrote_any = true;
        }
        Ok(())
    }

    #[inline]
    fn mark_file_matched(&mut self) -> io::Result<()> {
        if !self.stop {
            self.stop = true;
            self.n = 1;
            self.w.write_all(&self.label)?;
            self.w.write_all(b"\n")?;
            if self.line_buffered {
                self.w.flush()?;
            }
        }
        Ok(())
    }

    #[inline]
    fn bulk(&mut self, bytes: &[u8], counting: bool) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.files_with_matches {
            return self.mark_file_matched();
        }
        if counting {
            self.n += count_lines(bytes);
            return Ok(());
        }
        self.begin()?;
        self.w.write_all(bytes)?;
        self.ends_lf = bytes.last() == Some(&b'\n');
        self.n += 1;
        if self.line_buffered {
            self.w.flush()?;
        }
        Ok(())
    }

    fn themed_line(
        &mut self,
        line: &[u8],
        number: Option<(u64, bool)>,
        spans: &[Span],
        hits: impl Iterator<Item = Range<usize>>,
    ) -> io::Result<()> {
        self.begin()?;
        let theme = self.theme;
        let mut writer = Styled {
            inner: &mut self.w,
            escape: self.escape,
        };
        if let Some((n, matched)) = number {
            let mut buf = [0u8; 21];
            let digits = number_digits(&mut buf[..20], n);
            buf[20] = if matched { b':' } else { b'-' };
            if self.input_escape.active() {
                writer.write_all(&buf[20 - digits..])?;
            } else {
                highlight::write_style(&mut writer, theme.line_number(), &[&buf[20 - digits..]])?;
            }
        }
        highlight::write_line(
            &mut writer,
            line,
            spans,
            hits,
            theme,
            true,
            &mut self.input_escape,
        )?;
        self.ends_lf = line.last() == Some(&b'\n');
        self.n += 1;
        if self.line_buffered {
            self.w.flush()?;
        }
        Ok(())
    }

    fn line_spans(
        &mut self,
        parts: &[&[u8]],
        number: Option<(u64, bool)>,
        hits: &[Range<usize>],
    ) -> io::Result<()> {
        self.begin()?;
        if let Some((n, matched)) = number {
            let mut buf = [0u8; 21];
            let digits = number_digits(&mut buf[..20], n);
            buf[20] = if matched { b':' } else { b'-' };
            self.w.write_all(&buf[20 - digits..])?;
        }
        color::write_styled_parts(&mut self.styled_writer(), parts, hits)?;
        let last = parts.iter().rev().find(|p| !p.is_empty());
        self.ends_lf = last.is_some_and(|p| p.last() == Some(&b'\n'));
        self.n += 1;
        if self.line_buffered {
            self.w.flush()?;
        }
        Ok(())
    }

    #[inline]
    fn line(
        &mut self,
        line: &[u8],
        number: Option<(u64, bool)>,
        highlight: Option<&Matcher>,
        skip_blank: bool,
    ) -> io::Result<()> {
        self.begin()?;
        if let Some((n, matched)) = number {
            let mut buf = [0u8; 21];
            let digits = number_digits(&mut buf[..20], n);
            buf[20] = if matched { b':' } else { b'-' };
            self.w.write_all(&buf[20 - digits..])?;
        }
        match highlight {
            Some(m) => {
                color::write_styled_line(&mut self.styled_writer(), line, m, skip_blank, true)?;
            }
            None => self.w.write_all(line)?,
        }
        self.ends_lf = line.last() == Some(&b'\n');
        self.n += 1;
        if self.line_buffered {
            self.w.flush()?;
        }
        Ok(())
    }
}

fn join_parts(line: &mut Vec<u8>, parts: &[&[u8]]) {
    line.clear();
    for part in parts {
        line.extend_from_slice(part);
    }
}

fn match_hits<'a>(
    line: &'a [u8],
    pattern: Option<&'a Matcher>,
    skip_blank: bool,
) -> impl Iterator<Item = Range<usize>> + 'a {
    let line = content(line);
    pattern
        .filter(move |_| !(skip_blank && is_blank(line)))
        .into_iter()
        .flat_map(move |pattern| pattern.find_iter(line))
        .map(|(start, end)| start..end)
}

fn line_hits<'a>(
    line: &'a [u8],
    hits: Option<&'a [Range<usize>]>,
    pattern: Option<&'a Matcher>,
    skip_blank: bool,
) -> impl Iterator<Item = Range<usize>> + 'a {
    hits.unwrap_or_default().iter().cloned().chain(match_hits(
        line,
        pattern.filter(|_| hits.is_none()),
        skip_blank,
    ))
}

/// The content (without the line ending) of the line that is the
/// concatenation of `parts`, if it is one borrowed slice: one non-empty
/// part, or a part and a separate LF.
fn content_of<'a>(parts: &[&'a [u8]]) -> Option<&'a [u8]> {
    let mut nonempty = parts.iter().copied().filter(|p| !p.is_empty());
    let first = nonempty.next().unwrap_or(b"");
    match (nonempty.next(), nonempty.next()) {
        (None, _) => Some(content(first)),
        (Some(b"\n"), None) if first.last() != Some(&b'\r') => Some(first),
        _ => None,
    }
}

/// Writes the decimal digits of `n` at the end of `buf` (20 bytes) and
/// returns their number.
#[inline]
fn number_digits(buf: &mut [u8], mut n: u64) -> usize {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    buf.len() - i
}

/// Writes a decimal number without allocation.
fn write_number(w: &mut impl Write, n: u64) -> io::Result<()> {
    let mut buf = [0u8; 20];
    let digits = number_digits(&mut buf, n);
    w.write_all(&buf[20 - digits..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        let mut v = Vec::new();
        for n in [0, 7, 10, 123_456, u64::MAX] {
            write_number(&mut v, n).unwrap();
            v.push(b' ');
        }
        assert_eq!(v, b"0 7 10 123456 18446744073709551615 ");
    }
}
