use std::{
    io::{self, Write},
    ops::Range,
};

use super::{Span, Theme};
use crate::color::{RESET, StyleWrite, Styled, align_hit, plain_style};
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
        escape: plain_style,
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
    let range = |r: Range<usize>| if align { align_hit(c, r) } else { r };
    let mut at = 0;
    let mut pending = 0;
    let mut tokens = spans
        .iter()
        .map(|span| (range(span.range.clone()), span.class))
        .peekable();
    let mut hits = hits.filter(|hit| !hit.is_empty()).map(range).peekable();
    let mut active = None;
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
        if style != active {
            if pending < at {
                w.write_all(&line[pending..at])?;
            }
            if active.is_some() {
                w.style(RESET)?;
            }
            if let Some(style) = style {
                w.style(style)?;
            }
            active = style;
            pending = at;
        }
        at = stop;
    }
    if pending < end {
        w.write_all(&line[pending..end])?;
    }
    w.style(RESET)?;
    w.write_all(&line[end..])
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
