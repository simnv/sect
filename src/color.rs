//! Terminal color policy and ANSI styling (spec section 5).
//!
//! Matched text is bold red and file headers are bold. Color is emitted only
//! when enabled (`--color always`, or `--color auto` on a terminal when
//! `NO_COLOR` is unset/empty and `TERM` is not `dumb`).
//!
//! When color is disabled, the caller writes directly to stdout without
//! touching this module or `anstream`, keeping the plain byte path fast.

use std::ffi::OsStr;
use std::io::{self, Write};

use crate::lines::{content, is_blank};
use crate::matcher::Matcher;

const BOLD: &[u8] = b"\x1b[1m";
const BOLD_RED: &[u8] = b"\x1b[1;31m";
const RESET: &[u8] = b"\x1b[0m";

/// Value of `--color` (`auto`, `always`, `never`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorChoice {
    #[default]
    Auto,
    Always,
    Never,
}

impl ColorChoice {
    pub fn parse(value: &str) -> Result<ColorChoice, String> {
        match value {
            "auto" => Ok(ColorChoice::Auto),
            "always" => Ok(ColorChoice::Always),
            "never" => Ok(ColorChoice::Never),
            _ => Err(format!(
                "invalid color mode '{value}': use auto, always or never"
            )),
        }
    }
}

/// Returns true if color should be emitted for the current environment.
pub fn enabled(choice: ColorChoice, is_terminal: bool) -> bool {
    let no_color = std::env::var_os("NO_COLOR");
    let term = std::env::var_os("TERM");
    enabled_with_env(choice, is_terminal, no_color.as_deref(), term.as_deref())
}

fn enabled_with_env(
    choice: ColorChoice,
    is_terminal: bool,
    no_color: Option<&OsStr>,
    term: Option<&OsStr>,
) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            if !is_terminal {
                return false;
            }
            if no_color.is_some_and(|v| !v.is_empty()) {
                return false;
            }
            if term.is_some_and(|v| v == "dumb") {
                return false;
            }
            true
        }
    }
}

/// Wraps a locked stdout for colored output.
///
/// On Windows, `anstream::AutoStream::always` enables virtual terminal
/// processing when supported (Windows Terminal and modern conhost) and falls
/// back to the Win32 console API on older consoles. On non-terminals (e.g.,
/// piped `--color always`), raw ANSI sequences are passed through unchanged.
pub fn stdout_writer(lock: io::StdoutLock<'_>) -> anstream::AutoStream<io::StdoutLock<'_>> {
    anstream::AutoStream::always(lock)
}

/// Writes a file header (`==> FILE <==\n`), bold when `color` is true.
pub fn write_header(w: &mut impl Write, label: &[u8], color: bool) -> io::Result<()> {
    if color {
        w.write_all(BOLD)?;
        w.write_all(b"==> ")?;
        w.write_all(label)?;
        w.write_all(b" <==")?;
        w.write_all(RESET)?;
        w.write_all(b"\n")
    } else {
        w.write_all(b"==> ")?;
        w.write_all(label)?;
        w.write_all(b" <==\n")
    }
}

/// Writes `line` with every non-empty match of `matcher` in its line content
/// highlighted in bold red. The original line ending (LF, CRLF, or none) is
/// preserved outside any color escape.
pub fn write_highlighted_line(
    w: &mut impl Write,
    line: &[u8],
    matcher: &Matcher,
    skip_blank: bool,
) -> io::Result<()> {
    let c = content(line);
    if skip_blank && is_blank(c) {
        return w.write_all(line);
    }
    let mut pos = 0;
    for (start, end) in matcher.find_iter(c) {
        if start == end {
            continue;
        }
        if start > pos {
            w.write_all(&c[pos..start])?;
        }
        w.write_all(BOLD_RED)?;
        w.write_all(&c[start..end])?;
        w.write_all(RESET)?;
        pos = end;
    }
    if pos == 0 {
        w.write_all(line)
    } else {
        w.write_all(&line[pos..])
    }
}

/// Writes one line that is the concatenation of `parts`, with the byte
/// ranges `spans` (sorted, not overlapping, relative to the concatenation)
/// in bold red. Color stops at the line ending.
pub fn write_spans_parts(
    w: &mut impl Write,
    parts: &[&[u8]],
    spans: &[std::ops::Range<usize>],
) -> io::Result<()> {
    if spans.is_empty() {
        for part in parts {
            w.write_all(part)?;
        }
        return Ok(());
    }
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let byte_at = |mut i: usize| {
        for part in parts {
            if i < part.len() {
                return part[i];
            }
            i -= part.len();
        }
        0
    };
    let ending = match total {
        n if n >= 2 && byte_at(n - 1) == b'\n' && byte_at(n - 2) == b'\r' => 2,
        n if n >= 1 && byte_at(n - 1) == b'\n' => 1,
        _ => 0,
    };
    let content = total - ending;
    // Writes bytes [from, to) of the concatenation.
    let write_range = |w: &mut dyn Write, from: usize, to: usize| -> io::Result<()> {
        let mut offset = 0;
        for part in parts {
            let (a, b) = (from.max(offset), to.min(offset + part.len()));
            if a < b {
                w.write_all(&part[a - offset..b - offset])?;
            }
            offset += part.len();
        }
        Ok(())
    };
    let mut pos = 0;
    for span in spans {
        let start = span.start.max(pos);
        let end = span.end.min(content);
        if start >= end {
            continue;
        }
        write_range(w, pos, start)?;
        w.write_all(BOLD_RED)?;
        write_range(w, start, end)?;
        w.write_all(RESET)?;
        pos = end;
    }
    write_range(w, pos, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::MatchOptions;

    fn matcher(p: &str) -> Matcher {
        Matcher::new(&[p.to_string()], MatchOptions::default()).unwrap()
    }

    #[test]
    fn choice_parsing() {
        assert_eq!(ColorChoice::parse("auto"), Ok(ColorChoice::Auto));
        assert_eq!(ColorChoice::parse("always"), Ok(ColorChoice::Always));
        assert_eq!(ColorChoice::parse("never"), Ok(ColorChoice::Never));
        assert!(ColorChoice::parse("yes").is_err());
    }

    #[test]
    fn env_and_tty_policy() {
        let one = Some(OsStr::new("1"));
        let empty = Some(OsStr::new(""));
        let dumb = Some(OsStr::new("dumb"));
        let xterm = Some(OsStr::new("xterm-256color"));

        // Auto requires a terminal, unset/empty NO_COLOR, and non-dumb TERM.
        assert!(enabled_with_env(ColorChoice::Auto, true, None, xterm));
        assert!(enabled_with_env(ColorChoice::Auto, true, empty, xterm));
        assert!(!enabled_with_env(ColorChoice::Auto, false, None, xterm));
        assert!(!enabled_with_env(ColorChoice::Auto, true, one, xterm));
        assert!(!enabled_with_env(ColorChoice::Auto, true, None, dumb));

        // Explicit always overrides non-TTY, NO_COLOR, and TERM=dumb.
        assert!(enabled_with_env(ColorChoice::Always, false, one, dumb));
        // Explicit never always disables color.
        assert!(!enabled_with_env(ColorChoice::Never, true, None, xterm));
    }

    #[test]
    fn header_styling() {
        let mut plain = Vec::new();
        write_header(&mut plain, b"a.txt", false).unwrap();
        assert_eq!(plain, b"==> a.txt <==\n");

        let mut colored = Vec::new();
        write_header(&mut colored, b"a.txt", true).unwrap();
        assert_eq!(colored, b"\x1b[1m==> a.txt <==\x1b[0m\n");
    }

    #[test]
    fn highlight_single_multiple_and_crlf() {
        let m = matcher("ab");
        let mut out = Vec::new();
        write_highlighted_line(&mut out, b"xab yab\r\n", &m, true).unwrap();
        assert_eq!(out, b"x\x1b[1;31mab\x1b[0m y\x1b[1;31mab\x1b[0m\r\n");

        out.clear();
        write_highlighted_line(&mut out, b"no match", &m, true).unwrap();
        assert_eq!(out, b"no match");
    }

    #[test]
    fn highlight_skips_empty_matches_and_blank_lines() {
        let m = matcher("x*");
        let mut out = Vec::new();
        write_highlighted_line(&mut out, b"abxxc\n", &m, true).unwrap();
        assert_eq!(out, b"ab\x1b[1;31mxx\x1b[0mc\n");

        let blank_re = matcher(r"\s+");
        out.clear();
        write_highlighted_line(&mut out, b"   \n", &blank_re, true).unwrap();
        assert_eq!(out, b"   \n");
        out.clear();
        write_highlighted_line(&mut out, b"   \n", &blank_re, false).unwrap();
        assert_eq!(out, b"\x1b[1;31m   \x1b[0m\n");
    }

    #[test]
    fn spans_stop_at_the_line_ending() {
        let mut out = Vec::new();
        write_spans_parts(&mut out, &[b"ab cd\r\n"], &[0..1, 3..7]).unwrap();
        assert_eq!(out, b"\x1b[1;31ma\x1b[0mb \x1b[1;31mcd\x1b[0m\r\n");
        out.clear();
        write_spans_parts(&mut out, &[b"ab"], &[]).unwrap();
        assert_eq!(out, b"ab");
        // A span across parts, and the line ending in the last part.
        out.clear();
        let span = std::slice::from_ref(&(1..5));
        write_spans_parts(&mut out, &[b"  ", b"ab", b"c", b"\n"], span).unwrap();
        assert_eq!(out, b" \x1b[1;31m abc\x1b[0m\n");
    }

    #[test]
    fn highlight_preserves_non_utf8_bytes() {
        let m = matcher("hit");
        let mut out = Vec::new();
        write_highlighted_line(&mut out, b"\xffhit\xfe\n", &m, true).unwrap();
        assert_eq!(out, b"\xff\x1b[1;31mhit\x1b[0m\xfe\n");
    }
}
