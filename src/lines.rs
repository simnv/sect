//! Byte-level line helpers (spec 4.1).
//!
//! A line is the bytes up to and including its LF. A CR immediately before
//! the LF belongs to the line ending. A last line without LF is a line.

use memchr::{memchr, memchr_iter};

/// End offset (after the LF) of the line that starts at `start`.
#[inline]
pub fn line_end(buf: &[u8], start: usize) -> usize {
    match memchr(b'\n', &buf[start..]) {
        Some(i) => start + i + 1,
        None => buf.len(),
    }
}

/// The line without its line ending (LF or CRLF).
#[inline]
pub fn content(line: &[u8]) -> &[u8] {
    match line {
        [rest @ .., b'\r', b'\n'] | [rest @ .., b'\n'] => rest,
        _ => line,
    }
}

/// Display width of the leading spaces and tabs, or `None` for a blank line.
/// A tab advances to the next multiple of `tab`. The width is exact: it is
/// at most 255 times the line length, far below `u64::MAX` for any input.
#[inline]
pub fn indent(content: &[u8], tab: usize) -> Option<u64> {
    let tab = tab as u64;
    let mut col = 0u64;
    for &b in content {
        match b {
            b' ' => col = col.saturating_add(1),
            b'\t' => col = (col / tab).saturating_add(1).saturating_mul(tab),
            _ => return Some(col),
        }
    }
    None
}

/// True if the line content is empty or only spaces and tabs.
#[inline]
pub fn is_blank(content: &[u8]) -> bool {
    content.iter().all(|&b| b == b' ' || b == b'\t')
}

/// Number of LF bytes in `buf`.
#[inline]
pub fn count_lf(buf: &[u8]) -> u64 {
    memchr_iter(b'\n', buf).count() as u64
}

/// Number of lines in `buf`; a last line without LF counts.
#[inline]
pub fn count_lines(buf: &[u8]) -> u64 {
    count_lf(buf) + u64::from(buf.last().is_some_and(|&b| b != b'\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_strips_lf_and_crlf_only() {
        assert_eq!(content(b"ab\n"), b"ab");
        assert_eq!(content(b"ab\r\n"), b"ab");
        assert_eq!(content(b"ab\r"), b"ab\r");
        assert_eq!(content(b"ab\r\r\n"), b"ab\r");
        assert_eq!(content(b"ab"), b"ab");
    }

    #[test]
    fn indent_expands_tabs() {
        assert_eq!(indent(b"x", 8), Some(0));
        assert_eq!(indent(b"  x", 8), Some(2));
        assert_eq!(indent(b"\tx", 8), Some(8));
        assert_eq!(indent(b"  \tx", 8), Some(8));
        assert_eq!(indent(b"   \t x", 4), Some(5));
        assert_eq!(indent(b" \t ", 8), None);
        assert_eq!(indent(b"", 8), None);
    }

    /// Exact tab stops for all accepted tab widths (1 to 255).
    #[test]
    fn indent_is_exact_for_all_tab_widths() {
        let samples: [&[u8]; 6] = [
            b"\tx",
            b" \tx",
            b"\t\t \tx",
            b"       \t x",
            b"\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\tx",
            b"  \t   \t\t    \t x",
        ];
        for tab in 1..=255 {
            let mut widths = Vec::new();
            for s in samples {
                let mut col = 0;
                for &b in s.iter().take_while(|&&b| b == b' ' || b == b'\t') {
                    col += if b == b' ' { 1 } else { tab - col % tab };
                }
                assert_eq!(indent(s, tab), Some(col as u64), "tab {tab}, {s:?}");
                widths.push(col);
            }
            // The order of two indentations is the order of their columns.
            for (i, a) in samples.iter().enumerate() {
                for (j, b) in samples.iter().enumerate() {
                    assert_eq!(
                        indent(a, tab).cmp(&indent(b, tab)),
                        widths[i].cmp(&widths[j])
                    );
                }
            }
        }
    }

    #[test]
    fn line_counting() {
        assert_eq!(count_lines(b""), 0);
        assert_eq!(count_lines(b"a"), 1);
        assert_eq!(count_lines(b"a\n"), 1);
        assert_eq!(count_lines(b"a\nb"), 2);
        assert_eq!(line_end(b"a\nb", 0), 2);
        assert_eq!(line_end(b"a\nb", 2), 3);
    }
}
