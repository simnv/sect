use std::{
    io::{self, Write},
    ops::Range,
};

use super::{InputEscape, Span, Theme};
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
    write_line(
        &mut w,
        line,
        spans,
        hits.iter().cloned(),
        theme,
        false,
        &mut InputEscape::default(),
    )
}

pub(crate) fn write_line(
    w: &mut (impl StyleWrite + ?Sized),
    line: &[u8],
    spans: &[Span],
    hits: impl Iterator<Item = Range<usize>>,
    theme: &Theme,
    align: bool,
    escapes: &mut InputEscape,
) -> io::Result<()> {
    let end = content(line).len();
    let c = &line[..end];
    let ascii = c.is_ascii();
    let align = align && !ascii;
    let range = |r: Range<usize>| if align { align_hit(c, r) } else { r };
    let mut hits = hits.filter(|hit| !hit.is_empty()).map(range).peekable();
    let mut runs = Runs {
        w,
        line: c,
        start: 0,
        style: None,
        active: None,
        ascii,
        blocked: escapes.next(c, 0, ascii),
        escapes,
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
        return runs.finish(&line[end..]);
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
    runs.finish(&line[end..])
}

struct Runs<'a, W: ?Sized> {
    w: &'a mut W,
    line: &'a [u8],
    start: usize,
    style: Option<&'a [u8]>,
    active: Option<&'a [u8]>,
    ascii: bool,
    blocked: Option<Range<usize>>,
    escapes: &'a mut InputEscape,
}

impl<'a, W: StyleWrite + ?Sized> Runs<'a, W> {
    #[inline]
    fn switch(&mut self, style: Option<&'a [u8]>, at: usize) -> io::Result<()> {
        if style == self.style {
            return Ok(());
        }
        self.write_to(at)?;
        self.style = style;
        Ok(())
    }

    fn write_to(&mut self, end: usize) -> io::Result<()> {
        while self.start < end {
            let Some(blocked) = &self.blocked else {
                return self.write(end, self.style);
            };
            if self.start < blocked.start {
                self.write(end.min(blocked.start), self.style)?;
            } else {
                let stop = blocked.end;
                self.write(end.min(stop), None)?;
                if self.start == stop {
                    self.blocked = self.escapes.next(self.line, stop, self.ascii);
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, end: usize, style: Option<&'a [u8]>) -> io::Result<()> {
        if style != self.active {
            if self.active.is_some() {
                self.w.style(RESET)?;
            }
            if let Some(style) = style {
                self.w.style(style)?;
            }
            self.active = style;
        }
        self.w.write_all(&self.line[self.start..end])?;
        self.start = end;
        Ok(())
    }

    fn finish(mut self, ending: &[u8]) -> io::Result<()> {
        self.write_to(self.line.len())?;
        if !self.escapes.active() {
            self.w.style(RESET)?;
        }
        self.w.write_all(ending)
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
    let c = content(line);
    let ascii = c.is_ascii();
    let mut escapes = InputEscape::default();
    let mut blocked = escapes.next(c, 0, ascii);
    let mut at = 0;
    for span in spans {
        let mut start = span.range.start;
        let stop = span.range.end;
        while let Some(range) = &blocked {
            if range.start >= stop {
                break;
            }
            if start < range.start {
                w.write_all(&line[at..start])?;
                write_tag(w, &line[start..range.start], span)?;
                at = range.start;
            }
            start = start.max(range.end);
            if start >= stop {
                break;
            }
            blocked = escapes.next(c, range.end, ascii);
        }
        if start < stop {
            w.write_all(&line[at..start])?;
            write_tag(w, &line[start..stop], span)?;
            at = stop;
        }
    }
    w.write_all(&line[at..])
}

fn write_tag(w: &mut impl Write, bytes: &[u8], span: &Span) -> io::Result<()> {
    write!(w, "[{}]", span.class.name())?;
    w.write_all(bytes)?;
    w.write_all(b"[/]")
}
