use std::{
    io::{self, Write},
    ops::Range,
};

use super::{Class, Span};
use crate::lines::content;

const RESET: &[u8] = b"\x1b[0m";

/// A built-in theme. Issue 02 adds themes and color-depth mapping.
pub struct Theme;

impl Theme {
    pub const DARK: Self = Self;

    pub fn style(&self, class: Class) -> &'static [u8] {
        use Class::*;
        match class {
            Comment | Secret => b"\x1b[2;38;2;133;147;161m",
            Keyword | Tag | ListMarker => b"\x1b[38;2;122;162;247m",
            Section | Heading => b"\x1b[1;38;2;122;162;247m",
            Negation | StateDown | LogError => b"\x1b[38;2;247;118;142m",
            StateUp | LogInfo => b"\x1b[38;2;158;206;106m",
            Interface | Address | Mac | Key => b"\x1b[38;2;125;207;255m",
            Number | Literal | LogWarn => b"\x1b[38;2;224;175;104m",
            String | Code => b"\x1b[38;2;180;222;127m",
            Prompt | Time | LogDebug => b"\x1b[38;2;187;154;247m",
            Url | Link => b"\x1b[4;38;2;125;207;255m",
            Punctuation => b"\x1b[38;2;170;181;202m",
            Emphasis => b"\x1b[3m",
            Strong => b"\x1b[1m",
        }
    }

    pub fn hit(&self) -> &'static [u8] {
        b"\x1b[1;38;2;255;255;255;48;2;135;37;54m"
    }

    pub fn file_header(&self) -> &'static [u8] {
        b"\x1b[1;38;2;180;220;255m"
    }

    pub fn line_number(&self) -> &'static [u8] {
        b"\x1b[38;2;133;147;161m"
    }
}

pub(crate) fn write_style(
    w: &mut (impl Write + ?Sized),
    style: &[u8],
    parts: &[&[u8]],
) -> io::Result<()> {
    w.write_all(style)?;
    for part in parts {
        w.write_all(part)?;
    }
    w.write_all(RESET)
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
    let end = content(line).len();
    let mut at = 0;
    let mut tokens = spans
        .iter()
        .map(|span| (&span.range, span.class))
        .peekable();
    let mut hits = hits.iter().peekable();
    let mut active = None;
    while at < end {
        while tokens
            .peek()
            .is_some_and(|(r, _)| r.end <= at || r.is_empty())
        {
            tokens.next();
        }
        while hits.peek().is_some_and(|r| r.end <= at || r.is_empty()) {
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
            if active.is_some() {
                w.write_all(RESET)?;
            }
            if let Some(style) = style {
                w.write_all(style)?;
            }
            active = style;
        }
        w.write_all(&line[at..stop])?;
        at = stop;
    }
    w.write_all(RESET)?;
    w.write_all(&line[end..])
}

/// Write the same class spans as readable tags. Do not tag line endings.
pub fn write_tags(w: &mut impl Write, line: &[u8], spans: &[Span]) -> io::Result<()> {
    let end = content(line).len();
    let mut at = 0;
    for span in spans {
        let start = span.range.start;
        let stop = span.range.end;
        debug_assert!(at <= start && start < stop && stop <= end);
        w.write_all(&line[at..start])?;
        write!(w, "[{}]", span.class.name())?;
        w.write_all(&line[start..stop])?;
        w.write_all(b"[/]")?;
        at = stop;
    }
    w.write_all(&line[at..])
}
