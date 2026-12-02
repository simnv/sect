//! The output sink, shared by all input formats.
//!
//! An engine gives the sink the lines it outputs (with their input line
//! numbers and a "matched" mark) and tells it about each selected section.
//! The sink does the rest of the pipeline: the line filters (`--include`,
//! `--exclude`), line numbers, file headers, the count and the buffered write.

use std::io::{self, Write};

use crate::lines::{content, count_lf, count_lines, line_end};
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
}

/// The output sink.
pub struct Sink<W: Write> {
    include: Option<Matcher>,
    exclude: Option<Matcher>,
    numbers: bool,
    count: Option<Count>,
    flush_chunks: bool,
    out: Output<W>,
}

/// The writer and its state, apart from the filters so that both can be
/// borrowed at the same time.
struct Output<W: Write> {
    w: W,
    /// Flush after each write of output lines.
    line_buffered: bool,
    headers: bool,
    count_labels: bool,
    label: Vec<u8>,
    /// No output for the current file yet.
    fresh: bool,
    /// Some output was written (for any file).
    wrote_any: bool,
    /// The last byte written was LF.
    ends_lf: bool,
    /// Lines output or sections counted for the current file.
    n: u64,
}

impl<W: Write> Sink<W> {
    pub fn new(w: W, opts: SinkOptions) -> Sink<W> {
        Sink {
            include: opts.include,
            exclude: opts.exclude,
            numbers: opts.line_numbers,
            count: opts.count,
            flush_chunks: opts.flush_chunks,
            out: Output {
                w,
                line_buffered: opts.line_buffered,
                headers: opts.headers && opts.count.is_none(),
                count_labels: opts.count_labels,
                label: Vec::new(),
                fresh: true,
                wrote_any: false,
                ends_lf: true,
                n: 0,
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
        self.numbers && self.count.is_none()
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
        if bytes.is_empty() || self.count == Some(Count::Sections) {
            return Ok(());
        }
        let numbers = self.line_numbers();
        if self.include.is_none() && !numbers {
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
                if self.count.is_some() {
                    self.out.n += 1;
                } else {
                    self.out.line(line, numbers.then_some((number, matched)))?;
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
        if self.include.is_some() || self.exclude.is_some() {
            return self.lines(line, number, matched);
        }
        match self.count {
            Some(Count::Sections) => Ok(()),
            Some(Count::Lines) => {
                self.out.n += 1;
                Ok(())
            }
            None => {
                let numbers = self.numbers.then_some((number, matched));
                self.out.line(line, numbers)
            }
        }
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
}

impl<W: Write> Output<W> {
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
                    self.w.write_all(b"\n")?;
                }
                self.w.write_all(b"==> ")?;
                self.w.write_all(&self.label)?;
                self.w.write_all(b" <==\n")?;
            }
            self.wrote_any = true;
        }
        Ok(())
    }

    #[inline]
    fn bulk(&mut self, bytes: &[u8], counting: bool) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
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

    #[inline]
    fn line(&mut self, line: &[u8], number: Option<(u64, bool)>) -> io::Result<()> {
        self.begin()?;
        if let Some((n, matched)) = number {
            let mut buf = [0u8; 21];
            let digits = number_digits(&mut buf[..20], n);
            buf[20] = if matched { b':' } else { b'-' };
            self.w.write_all(&buf[20 - digits..])?;
        }
        self.w.write_all(line)?;
        self.ends_lf = line.last() == Some(&b'\n');
        self.n += 1;
        if self.line_buffered {
            self.w.flush()?;
        }
        Ok(())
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
