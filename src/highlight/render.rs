use std::{
    io::{self, Write},
    ops::Range,
};

use super::{Span, Theme};
use crate::color::{RESET, StyleWrite, Styled, align_hit};
use crate::lines::content;

pub(crate) fn write_style(
    w: &mut (impl StyleWrite + ?Sized),
    style: &[u8],
    parts: &[&[u8]],
) -> io::Result<()> {
    w.style(style)?;
    for part in parts {
        w.write_all(part)?;
    }
    w.style(RESET)
}

/// Write one line with the theme styles. A hit replaces a syntax style.
/// The ranges must be sorted and must not overlap within each slice.
pub fn write_escapes(
    w: &mut (impl Write + ?Sized),
    line: &[u8],
    spans: &[Span],
    hits: &[Range<usize>],
    theme: &Theme,
) -> io::Result<()> {
    check_spans(line, spans);
    let mut w = Styled {
        inner: w,
        escape: None,
    };
    write_line(&mut w, line, spans, hits.iter().cloned(), theme, false)
}

pub(crate) fn write_line(
    w: &mut (impl StyleWrite + ?Sized),
    line: &[u8],
    spans: &[Span],
    hits: impl Iterator<Item = Range<usize>>,
    theme: &Theme,
    align: bool,
) -> io::Result<()> {
    let end = content(line).len();
    let c = &line[..end];
    let align = align && !c.is_ascii();
    let range = |r: Range<usize>| if align { align_hit(c, r) } else { r };
    let mut hits = hits.filter(|hit| !hit.is_empty()).map(range).peekable();
    let mut runs = Runs {
        w,
        line,
        start: 0,
        style: None,
    };
    if hits.peek().is_none() {
        let mut at = 0;
        for span in spans {
            let r = range(span.range.clone());
            if end <= r.start {
                break;
            }
            if r.end <= at || r.is_empty() {
                continue;
            }
            if at < r.start {
                runs.switch(None, at)?;
            }
            runs.switch(Some(theme.style(span.class)), at.max(r.start))?;
            at = r.end.min(end);
        }
        if at < end {
            runs.switch(None, at)?;
        }
        return runs.finish(end);
    }

    let mut at = 0;
    let mut tokens = spans
        .iter()
        .map(|span| (range(span.range.clone()), span.class))
        .peekable();
    while at < end {
        while tokens
            .peek()
            .is_some_and(|(r, _)| r.end <= at || r.is_empty())
        {
            tokens.next();
        }
        while hits.peek().is_some_and(|r| r.end <= at) {
            hits.next();
        }
        let (style, stop) = match hits.peek() {
            Some(hit) if hit.start <= at => (Some(theme.hit()), hit.end.min(end)),
            next_hit => {
                let limit = next_hit.map_or(end, |hit| hit.start.min(end));
                match tokens.peek() {
                    Some((r, class)) if r.start <= at => {
                        (Some(theme.style(*class)), limit.min(r.end))
                    }
                    Some((r, _)) => (None, limit.min(r.start)),
                    None => (None, limit),
                }
            }
        };
        runs.switch(style, at)?;
        at = stop;
    }
    runs.finish(end)
}

struct Runs<'a, W: ?Sized> {
    w: &'a mut W,
    line: &'a [u8],
    start: usize,
    style: Option<&'a [u8]>,
}

impl<'a, W: StyleWrite + ?Sized> Runs<'a, W> {
    #[inline]
    fn switch(&mut self, style: Option<&'a [u8]>, at: usize) -> io::Result<()> {
        if style == self.style {
            return Ok(());
        }
        if self.start < at {
            self.w.write_all(&self.line[self.start..at])?;
        }
        if self.style.is_some() {
            self.w.style(RESET)?;
        }
        if let Some(style) = style {
            self.w.style(style)?;
        }
        self.style = style;
        self.start = at;
        Ok(())
    }

    fn finish(self, end: usize) -> io::Result<()> {
        if self.start < end {
            self.w.write_all(&self.line[self.start..end])?;
        }
        self.w.style(RESET)?;
        self.w.write_all(&self.line[end..])
    }
}

#[inline]
pub(super) fn check_spans(line: &[u8], spans: &[Span]) {
    if cfg!(debug_assertions) {
        let end = content(line).len();
        let mut at = 0;
        for span in spans {
            let r = &span.range;
            debug_assert!(
                at <= r.start && r.start < r.end && r.end <= end,
                "{span:?} after {at}, line length {end}"
            );
            at = r.end;
        }
    }
}

/// Write the same class spans as readable tags. Do not tag line endings.
pub fn write_tags(w: &mut impl Write, line: &[u8], spans: &[Span]) -> io::Result<()> {
    check_spans(line, spans);
    let mut at = 0;
    for span in spans {
        let start = span.range.start;
        let stop = span.range.end;
        w.write_all(&line[at..start])?;
        write!(w, "[{}]", span.class.name())?;
        w.write_all(&line[start..stop])?;
        w.write_all(b"[/]")?;
        at = stop;
    }
    w.write_all(&line[at..])
}
