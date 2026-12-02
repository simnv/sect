use std::path::Path;

use super::{Highlighter, Span, Syntax, registry, scan_line};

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
        if let Some(syntax) = registry::select(self.explicit, None, path, None) {
            self.select(syntax);
        }
    }

    pub(crate) fn structured_input(&mut self, syntax: Syntax) {
        self.select(
            registry::select(self.explicit, Some(syntax), None, None).expect("known format"),
        );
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
        let syntax = registry::select(self.explicit, None, None, Some(&self.sample))
            .expect("the sample gives at least plain text");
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
        scan_line(
            self.scanner.as_deref_mut().expect("selected syntax"),
            line,
            &mut self.spans,
        );
    }
}
