use std::io::{self, Write};
use std::path::Path;

use super::{Highlighter, Span, Syntax, Theme, registry, render};
use crate::color::StyleWrite;
use crate::lines::line_end;

/// The scanner and scratch space for one input. Only the sink uses it.
pub(crate) struct State {
    explicit: Option<Syntax>,
    scanner: Option<Box<dyn Highlighter>>,
    sample: Vec<u8>,
    pending: Vec<u8>,
    pub(crate) spans: Vec<Span>,
}

impl State {
    pub(crate) fn new(explicit: Option<Syntax>) -> Self {
        Self {
            explicit,
            scanner: None,
            sample: Vec::new(),
            pending: Vec::new(),
            spans: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_scanner(&mut self, scanner: Box<dyn Highlighter>) {
        self.scanner = Some(scanner);
    }

    pub(crate) fn reset(&mut self) {
        self.scanner = None;
        self.sample.clear();
        self.pending.clear();
    }

    pub(crate) fn text_input(&mut self, path: Option<&Path>) {
        if let Some(syntax) = self
            .explicit
            .or_else(|| path.and_then(registry::by_extension))
        {
            self.select(syntax);
        }
    }

    pub(crate) fn structured_input(&mut self, syntax: Syntax) {
        self.select(self.explicit.unwrap_or(syntax));
    }

    pub(crate) fn needs_sample(&self) -> bool {
        self.scanner.is_none()
    }

    pub(crate) fn observe(&mut self, bytes: &[u8]) {
        if self.needs_sample() {
            let n = bytes.len().min(registry::SAMPLE_LEN - self.sample.len());
            self.sample.extend_from_slice(&bytes[..n]);
            if self.sample.len() == registry::SAMPLE_LEN {
                self.detect();
            }
        }
    }

    fn detect(&mut self) {
        let syntax = self
            .explicit
            .unwrap_or_else(|| registry::score(&self.sample));
        self.select(syntax);
    }

    fn select(&mut self, syntax: Syntax) {
        let mut scanner = syntax.highlighter();
        if !self.pending.is_empty() {
            scanner.skip(&self.pending);
        }
        self.pending.clear();
        self.sample.clear();
        self.scanner = Some(scanner);
    }

    pub(crate) fn skip(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(scanner) = &mut self.scanner {
            scanner.skip(bytes);
        } else {
            // The producer gives the sample before it gives skipped bytes.
            debug_assert!(self.pending.len() + bytes.len() <= self.sample.len());
            self.pending.extend_from_slice(bytes);
        }
    }

    pub(crate) fn scan(&mut self, line: &[u8]) {
        if self.needs_sample() {
            self.detect();
        }
        self.spans.clear();
        self.scanner
            .as_mut()
            .expect("selected syntax")
            .line(line, &mut self.spans);
        render::check_spans(line, &self.spans);
    }
}

/// Highlight complete lines from a serializer without keeping the document.
pub(crate) struct Converted<'a> {
    out: &'a mut dyn StyleWrite,
    scanner: Box<dyn Highlighter>,
    line: Vec<u8>,
    spans: Vec<Span>,
    theme: &'static Theme,
    line_buffered: bool,
}

impl<'a> Converted<'a> {
    pub(crate) fn new(
        out: &'a mut dyn StyleWrite,
        syntax: Syntax,
        theme: &'static Theme,
        line_buffered: bool,
    ) -> Self {
        Self {
            out,
            scanner: syntax.highlighter(),
            line: Vec::new(),
            spans: Vec::new(),
            theme,
            line_buffered,
        }
    }

    fn emit(&mut self, tail: &[u8]) -> io::Result<()> {
        self.spans.clear();
        let line = if self.line.is_empty() {
            tail
        } else {
            self.line.extend_from_slice(tail);
            &self.line
        };
        self.scanner.line(line, &mut self.spans);
        render::check_spans(line, &self.spans);
        render::write_line(
            self.out, line, &self.spans, std::iter::empty(), self.theme, true,
        )?;
        self.line.clear();
        if self.line_buffered {
            self.out.flush()?;
        }
        Ok(())
    }

    pub(crate) fn finish(mut self) -> io::Result<()> {
        if !self.line.is_empty() {
            self.emit(b"")?;
        }
        Ok(())
    }
}

impl Write for Converted<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut at = 0;
        while at < bytes.len() {
            let end = line_end(bytes, at);
            if bytes[end - 1] == b'\n' {
                self.emit(&bytes[at..end])?;
            } else {
                self.line.extend_from_slice(&bytes[at..end]);
            }
            at = end;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
