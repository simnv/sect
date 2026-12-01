//! The line matcher. It hides the regex engine from the rest of the program.
//!
//! The patterns use the syntax of the `regex` crate with its byte API
//! (`regex::bytes`), so input that is not valid UTF-8 works. The matcher is
//! compiled one time from the parsed pattern (HIR) with the same engine
//! (`regex-automata` meta regex) that `regex::bytes::Regex` uses.
//!
//! A pattern sees one line without its line ending. Because the content of a
//! line never contains LF, the matcher removes LF from the pattern before it
//! compiles it. Then one regex serves two purposes:
//!
//! - test one line ([`Matcher::is_match`]);
//! - scan a buffer of many lines in one search ([`LineSearch`]), which is
//!   much faster than one search per line when matches are sparse. A match
//!   cannot cross a line ending, and `^`/`$` are compiled in multi-line mode,
//!   so a buffer match is a line match. The cases where this is not true
//!   are detected: a match that includes the CR of CRLF is tested again on
//!   its line; for `$` in a buffer with CR, a second regex (with `$` that
//!   also matches before CR) finds candidate lines that are tested again;
//!   `\A`, `\z` and a single-line `^`/`$` use the per-line test only.

use std::borrow::Cow;

use memchr::{memchr, memrchr};
use regex_automata::{Input, meta};
use regex_syntax::ParserBuilder;
use regex_syntax::hir::{
    Class, ClassBytes, ClassBytesRange, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look,
};

use crate::lines::{content, is_blank, line_end};

/// How the patterns are read. `-i` and `-F` apply to all patterns of a run.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchOptions {
    pub ignore_case: bool,
    pub fixed: bool,
}

/// A compiled set of patterns. A line matches if one of the patterns matches.
#[derive(Debug)]
pub struct Matcher {
    re: meta::Regex,
    scan: Scan,
}

/// How a buffer of lines is scanned.
#[derive(Debug)]
enum Scan {
    /// With `re`; for a buffer with CR, with this regex (`$` also matches
    /// before CR) and a test of each candidate line. `None` if the pattern
    /// has no `$`: then `re` is exact on all buffers.
    Lines(Option<Box<meta::Regex>>),
    /// The pattern uses `\A`, `\z` or a single-line `^`/`$`: test each line.
    Never,
}

impl Matcher {
    /// Compiles `patterns` into one matcher. The error is a message for the user.
    pub fn new(patterns: &[String], opts: MatchOptions) -> Result<Matcher, String> {
        let mut parsed = Vec::with_capacity(patterns.len());
        for pattern in patterns {
            let source: Cow<str> = if opts.fixed {
                Cow::Owned(regex_syntax::escape(pattern))
            } else {
                Cow::Borrowed(pattern)
            };
            let hir = ParserBuilder::new()
                .utf8(false)
                .case_insensitive(opts.ignore_case)
                .multi_line(true)
                .build()
                .parse(&source)
                .map_err(|e| format!("invalid pattern: {e}"))?;
            parsed.push(hir);
        }
        let hir = Hir::alternation(
            parsed
                .iter()
                .cloned()
                .map(|h| without_lf(h, false))
                .collect(),
        );
        let looks = hir.properties().look_set();
        let scan = if looks.contains(Look::Start) || looks.contains(Look::End) {
            Scan::Never
        } else if looks.contains(Look::EndLF) {
            let cr = Hir::alternation(parsed.into_iter().map(|h| without_lf(h, true)).collect());
            Scan::Lines(Some(Box::new(compile(&cr)?)))
        } else {
            Scan::Lines(None)
        };
        Ok(Matcher {
            re: compile(&hir)?,
            scan,
        })
    }

    /// True if the pattern matches the line content (no line ending).
    #[inline]
    pub fn is_match(&self, content: &[u8]) -> bool {
        self.re.is_match(content)
    }

    /// A search for matching lines in `hay`, which starts at a line start and
    /// ends at a line end (or at the end of the input). With `skip_blank`,
    /// blank lines never match (spec 4.2: section patterns).
    pub fn lines<'a>(&'a self, hay: &'a [u8], skip_blank: bool) -> LineSearch<'a> {
        let (scan, confirm) = match &self.scan {
            Scan::Never => (None, false),
            Scan::Lines(Some(cr)) if memchr(b'\r', hay).is_some() => (Some(&**cr), true),
            Scan::Lines(_) => (Some(&self.re), false),
        };
        LineSearch {
            matcher: self,
            hay,
            scan,
            confirm,
            skip_blank,
            cache_from: usize::MAX,
            cache_next: None,
        }
    }
}

fn compile(hir: &Hir) -> Result<meta::Regex, String> {
    meta::Builder::new()
        .configure(meta::Config::new().utf8_empty(false))
        .build_from_hir(hir)
        .map_err(|e| format!("invalid pattern: {e}"))
}

/// Finds matching lines in one buffer, front to back.
pub struct LineSearch<'a> {
    matcher: &'a Matcher,
    hay: &'a [u8],
    /// The regex for buffer scans; `None`: test each line.
    scan: Option<&'a meta::Regex>,
    /// Test each candidate line of the scan again.
    confirm: bool,
    skip_blank: bool,
    /// The last search started at `cache_from` and found `cache_next`.
    cache_from: usize,
    cache_next: Option<usize>,
}

impl LineSearch<'_> {
    /// Start of the first matching line that starts at or after `from`
    /// (`from` must be a line start).
    #[inline]
    pub fn find(&mut self, from: usize) -> Option<usize> {
        if from >= self.cache_from && self.cache_next.is_none_or(|next| from <= next) {
            return self.cache_next;
        }
        let next = match self.scan {
            Some(re) => self.scan_from(re, from),
            None => self.each_line_from(from),
        };
        self.cache_from = from;
        self.cache_next = next;
        next
    }

    /// True if the line `hay[start..end]` matches.
    #[inline]
    pub fn is_match_at(&mut self, start: usize, end: usize) -> bool {
        if self.scan.is_some() {
            self.find(start) == Some(start)
        } else {
            self.line_matches(&self.hay[start..end])
        }
    }

    #[inline]
    fn line_matches(&self, line: &[u8]) -> bool {
        let c = content(line);
        !(self.skip_blank && is_blank(c)) && self.matcher.is_match(c)
    }

    fn each_line_from(&self, mut at: usize) -> Option<usize> {
        while at < self.hay.len() {
            let end = line_end(self.hay, at);
            if self.line_matches(&self.hay[at..end]) {
                return Some(at);
            }
            at = end;
        }
        None
    }

    fn scan_from(&self, re: &meta::Regex, mut at: usize) -> Option<usize> {
        let hay = self.hay;
        while at < hay.len() {
            let m = re.find(Input::new(hay).range(at..))?;
            let start = memrchr(b'\n', &hay[at..m.start()]).map_or(at, |i| at + i + 1);
            if start == hay.len() {
                // An empty match after the last LF: that is not a line.
                return None;
            }
            let end = line_end(hay, m.start());
            let c = content(&hay[start..end]);
            let blank_ok = !(self.skip_blank && is_blank(c));
            // A match inside the content is a line match. A match that
            // includes the CR of a CRLF ending must be tested again.
            let inside = !self.confirm && m.end() <= start + c.len();
            if blank_ok && (inside || self.matcher.is_match(c)) {
                return Some(start);
            }
            at = end;
        }
        None
    }
}

/// Removes LF from all classes and literals: the content of a line never
/// contains LF, so this does not change which lines match, and a buffer
/// match then cannot cross a line ending. With `cr_end`, a multi-line `$`
/// also matches before CR.
fn without_lf(hir: Hir, cr_end: bool) -> Hir {
    let sub = |h: Hir| without_lf(h, cr_end);
    match hir.into_kind() {
        HirKind::Empty => Hir::empty(),
        HirKind::Literal(lit) if lit.0.contains(&b'\n') => Hir::fail(),
        HirKind::Literal(lit) => Hir::literal(lit.0),
        HirKind::Class(Class::Unicode(mut class)) => {
            class.difference(&ClassUnicode::new([ClassUnicodeRange::new('\n', '\n')]));
            Hir::class(Class::Unicode(class))
        }
        HirKind::Class(Class::Bytes(mut class)) => {
            class.difference(&ClassBytes::new([ClassBytesRange::new(b'\n', b'\n')]));
            Hir::class(Class::Bytes(class))
        }
        HirKind::Look(Look::EndLF) if cr_end => Hir::look(Look::EndCRLF),
        HirKind::Look(look) => Hir::look(look),
        HirKind::Repetition(mut rep) => {
            rep.sub = Box::new(sub(*rep.sub));
            Hir::repetition(rep)
        }
        HirKind::Capture(mut cap) => {
            cap.sub = Box::new(sub(*cap.sub));
            Hir::capture(cap)
        }
        HirKind::Concat(subs) => Hir::concat(subs.into_iter().map(sub).collect()),
        HirKind::Alternation(subs) => Hir::alternation(subs.into_iter().map(sub).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str) -> Matcher {
        Matcher::new(&[p.to_string()], MatchOptions::default()).unwrap()
    }

    /// All matching line starts, by scan and by line, must agree.
    fn starts(m: &Matcher, hay: &[u8], skip_blank: bool) -> Vec<usize> {
        let mut by_line = Vec::new();
        let mut at = 0;
        while at < hay.len() {
            let end = line_end(hay, at);
            let c = content(&hay[at..end]);
            if !(skip_blank && is_blank(c)) && m.is_match(c) {
                by_line.push(at);
            }
            at = end;
        }
        let mut search = m.lines(hay, skip_blank);
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(s) = search.find(from) {
            found.push(s);
            from = line_end(hay, s);
        }
        assert_eq!(found, by_line, "scan and per-line results differ");
        found
    }

    #[test]
    fn anchors_work_per_line_and_in_scan() {
        let hay = b"ab\nb\r\nb\nxb";
        assert_eq!(starts(&m("^b"), hay, true), [3, 6]);
        assert_eq!(starts(&m("b$"), hay, true), [0, 3, 6, 8]);
        assert_eq!(starts(&m(r"\Ab"), hay, true), [3, 6]);
        assert_eq!(starts(&m(r"b\z"), hay, true), [0, 3, 6, 8]);
        assert_eq!(starts(&m(r"(?-m)^b$"), hay, true), [3, 6]);
    }

    #[test]
    fn patterns_never_match_across_lines() {
        let hay = b"a\nb\n";
        assert_eq!(starts(&m(r"a\nb"), hay, true), Vec::<usize>::new());
        assert_eq!(starts(&m(r"a\sb"), hay, true), Vec::<usize>::new());
        assert_eq!(starts(&m(r"(?s)a.b"), hay, true), Vec::<usize>::new());
        assert_eq!(starts(&m(r"a[^x]*b"), b"a\na b\n", true), [2]);
    }

    #[test]
    fn end_anchor_with_cr_in_the_buffer() {
        let hay = b"ab\r\na\rb\nb\r\r\nb\n";
        assert_eq!(starts(&m("b$"), hay, true), [0, 4, 12]);
        assert_eq!(starts(&m("a$"), hay, true), Vec::<usize>::new());
        assert_eq!(starts(&m(r"\r$"), hay, true), [8]);
        assert_eq!(starts(&m(r"(?i)B$|^a"), hay, true), [0, 4, 12]);
    }

    #[test]
    fn crlf_is_not_content() {
        assert_eq!(starts(&m(r"b\r"), b"b\r\nb\r\r\n", true), [3]);
        assert_eq!(starts(&m(r"b\s"), b"b\r\nb \r\n", true), [3]);
    }

    #[test]
    fn blank_lines_never_match_section_patterns() {
        let hay = b"\n  \nx\n";
        assert_eq!(starts(&m(r"^\s*$"), hay, true), Vec::<usize>::new());
        assert_eq!(starts(&m(r"^\s*$"), hay, false), [0, 1]);
        assert_eq!(starts(&m(""), hay, true), [4]);
        assert_eq!(starts(&m("x*"), b"a\n", true), [0]);
    }

    #[test]
    fn invalid_utf8_is_matched_as_bytes() {
        let hay = b"\xff\xfeab\n\xffcd\n";
        assert_eq!(starts(&m("cd"), hay, true), [5]);
        assert_eq!(starts(&m(r"(?-u)^\xff"), hay, true), [0, 5]);
    }

    #[test]
    fn options_and_errors() {
        let opts = MatchOptions {
            ignore_case: true,
            fixed: true,
        };
        let f = Matcher::new(&["A.B".into(), "zz".into()], opts).unwrap();
        assert!(f.is_match(b"xa.by"));
        assert!(f.is_match(b"ZZ"));
        assert!(!f.is_match(b"axb"));
        let e = Matcher::new(&["a)".into(), "(b".into()], MatchOptions::default());
        assert!(e.is_err(), "each pattern is checked alone");
    }
}
