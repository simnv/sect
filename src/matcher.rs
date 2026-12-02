//! The matcher. It hides the regex engine from the rest of the program.
//!
//! The patterns use the syntax of the `regex` crate on bytes, so input that
//! is not valid UTF-8 works. Each pattern is parsed with the default flags
//! of the crate (`regex-syntax`) and compiled one time with the engine of the
//! crate (`regex-automata` meta regex, which `regex::bytes::Regex` uses).
//!
//! There are two compile modes ([`Target`]):
//!
//! - Lines (text mode): a pattern sees the content of one line, without its
//!   line ending. The content never contains LF, so the matcher removes LF
//!   from the pattern, and it changes `^`/`$`/`\A`/`\z` (start and end of
//!   the text) into their multi-line forms. On one line content this changes
//!   nothing. But then the same regex can also scan a buffer of many lines in
//!   one search ([`LineSearch`]): a match cannot cross a line ending, and the
//!   anchors match at each line. This is much faster than one search per
//!   line when matches are sparse. The scan never changes a result: a match
//!   that includes the CR of CRLF is tested again on its line, and for `$`
//!   in a buffer with CR a second regex (where `$` also matches before CR)
//!   finds candidate lines, and each is tested again.
//! - Values (structured formats): a pattern sees one value, as the `regex`
//!   crate does. LF is ordinary data; `^`/`$` are the start and end of the
//!   value. No buffer scan.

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

/// What a matcher is applied to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    /// The content of one line (text mode). Buffer scans are possible.
    #[default]
    Lines,
    /// One complete value that can contain LF (structured formats).
    Values,
}

/// A compiled set of patterns. A line matches if one of the patterns matches.
#[derive(Debug, Clone)]
pub struct Matcher {
    re: meta::Regex,
    scan: Scan,
}

/// How a buffer of lines is scanned.
#[derive(Debug, Clone)]
enum Scan {
    /// With `re`; for a buffer with CR, with this regex (`$` also matches
    /// before CR) and a test of each candidate line. `None` if the pattern
    /// has no `$`: then `re` is exact on all buffers.
    Lines(Option<Box<meta::Regex>>),
    /// Also admits a byte prefix test for column-zero text sections.
    Prefix(Box<[u8]>),
    /// No scan (values): test each line.
    Never,
}

impl Matcher {
    /// Compiles `patterns` for line contents. The error is a message for the user.
    pub fn new(patterns: &[String], opts: MatchOptions) -> Result<Matcher, String> {
        Matcher::with_target(patterns, opts, Target::Lines)
    }

    /// Compiles `patterns` for the given target.
    pub fn with_target(
        patterns: &[String],
        opts: MatchOptions,
        target: Target,
    ) -> Result<Matcher, String> {
        Self::compile_patterns(patterns, opts, target, false)
    }

    pub(crate) fn with_cisco(patterns: &[String], opts: MatchOptions) -> Result<Matcher, String> {
        Self::compile_patterns(patterns, opts, Target::Lines, true)
    }

    fn compile_patterns(
        patterns: &[String],
        opts: MatchOptions,
        target: Target,
        cisco: bool,
    ) -> Result<Matcher, String> {
        let mut parsed = Vec::with_capacity(patterns.len());
        for pattern in patterns {
            let source: Cow<str> = if cisco {
                Cow::Owned(crate::cisco::translate(pattern)?)
            } else if opts.fixed {
                Cow::Owned(regex_syntax::escape(pattern))
            } else {
                Cow::Borrowed(pattern)
            };
            let hir = ParserBuilder::new()
                .utf8(false)
                .case_insensitive(opts.ignore_case)
                .build()
                .parse(&source)
                .map_err(|e| {
                    let error: &dyn std::fmt::Display = match &e {
                        regex_syntax::Error::Parse(e) => e.kind(),
                        regex_syntax::Error::Translate(e) => e.kind(),
                        _ => &"unsupported regular expression",
                    };
                    diagnostic(std::slice::from_ref(pattern), error)
                })?;
            parsed.push(hir);
        }
        let build = |hir: &Hir| {
            meta::Builder::new()
                .configure(meta::Config::new().utf8_empty(false))
                .build_from_hir(hir)
                .map_err(|e| {
                    if cisco {
                        // This error can apply to the whole alternative, so
                        // report the original patterns together.
                        let error = std::error::Error::source(&e).unwrap_or(&e);
                        diagnostic(patterns, error)
                    } else {
                        format!("invalid pattern: {e}")
                    }
                })
        };
        if target == Target::Values {
            return Ok(Matcher {
                re: build(&Hir::alternation(parsed))?,
                scan: Scan::Never,
            });
        }
        let lines = |cr_end| {
            let alternatives = parsed.iter().cloned().map(|h| for_lines(h, cr_end));
            Hir::alternation(alternatives.collect())
        };
        let hir = lines(false);
        let scan = if let Some(prefix) = column_zero_prefix(&hir) {
            Scan::Prefix(prefix.into())
        } else if hir.properties().look_set().contains(Look::EndLF) {
            Scan::Lines(Some(Box::new(build(&lines(true))?)))
        } else {
            Scan::Lines(None)
        };
        Ok(Matcher {
            re: build(&hir)?,
            scan,
        })
    }

    /// True if the pattern matches the line content (no line ending), or the
    /// value for [`Target::Values`].
    #[inline]
    pub fn is_match(&self, content: &[u8]) -> bool {
        self.re.is_match(content)
    }

    pub(crate) fn column_zero_prefix(&self) -> Option<&[u8]> {
        match &self.scan {
            Scan::Prefix(prefix) => Some(prefix),
            _ => None,
        }
    }

    /// A search for matching lines in `hay`, which starts at a line start and
    /// ends at a line end (or at the end of the input). With `skip_blank`,
    /// blank lines never match (spec 4.2: section patterns).
    pub fn lines<'a>(&'a self, hay: &'a [u8], skip_blank: bool) -> LineSearch<'a> {
        let (scan, confirm) = match &self.scan {
            Scan::Never => (None, false),
            Scan::Lines(Some(cr)) if memchr(b'\r', hay).is_some() => (Some(&**cr), true),
            Scan::Lines(_) | Scan::Prefix(_) => (Some(&self.re), false),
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

    /// Iterates over non-overlapping matches in `content` as `(start, end)`
    /// byte offsets.
    pub fn find_iter<'a>(&'a self, content: &'a [u8]) -> impl Iterator<Item = (usize, usize)> + 'a {
        self.re.find_iter(content).map(|m| (m.start(), m.end()))
    }
}

pub(crate) fn diagnostic(patterns: &[String], error: impl std::fmt::Display) -> String {
    let escaped = patterns
        .iter()
        .map(|p| crate::escape_diagnostic_value(p))
        .collect::<Vec<_>>();
    format!("invalid pattern:\n{}\nerror: {error}", escaped.join("\n"))
}

/// On a line, this HIR is exactly a byte prefix test. A non-whitespace
/// first byte proves column zero. Reject CR and LF so the test can use the
/// raw line without mistaking any bytes of the line ending for content.
fn column_zero_prefix(hir: &Hir) -> Option<&[u8]> {
    let HirKind::Concat(parts) = hir.kind() else {
        return None;
    };
    let [start, tail] = parts.as_slice() else {
        return None;
    };
    match (start.kind(), tail.kind()) {
        (HirKind::Look(Look::StartLF), HirKind::Literal(lit))
            if !matches!(lit.0[0], b' ' | b'\t')
                && memchr::memchr2(b'\r', b'\n', &lit.0).is_none() =>
        {
            Some(&lit.0)
        }
        _ => None,
    }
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
            // Text regexes cannot consume LF. The match end is still on
            // this line (at its LF if the match reaches the line ending).
            let end = line_end(hay, m.end());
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

/// Changes a pattern for line contents: removes LF from all classes and
/// literals, and makes the start and end anchors multi-line. The content of a
/// line never contains LF, so this does not change which lines match, and a
/// buffer match then cannot cross a line ending. With `cr_end`, a `$` also
/// matches before CR (a superset, for candidates that are tested again).
fn for_lines(hir: Hir, cr_end: bool) -> Hir {
    let sub = |h: Hir| for_lines(h, cr_end);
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
        HirKind::Look(Look::Start) => Hir::look(Look::StartLF),
        HirKind::Look(Look::End | Look::EndLF) if cr_end => Hir::look(Look::EndCRLF),
        HirKind::Look(Look::End) => Hir::look(Look::EndLF),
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
    fn column_zero_prefix_agrees_with_bytes_regex() {
        let positives = ["^interface", r"\Afoo", r"(?m)^λ", r"(?-u)^\xff", "^123"];
        let negatives = [
            "interface",
            "^interface$",
            "^interface.*",
            "(?i)^interface",
            "(?mR)^interface",
            "^interface|end",
            "^ interface",
            r"^a\r",
            r"^a\n",
        ];
        let hay: &[&[u8]] = &[
            b"",
            b"interface\r\n",
            b" interface\n",
            b"INTERFACE",
            b"a\rinterface",
            b"foobar",
            "λ!".as_bytes(),
            b"\xffsuffix\n",
            b"123\xff\r",
        ];
        for p in positives {
            let matcher = m(p);
            let prefix = matcher.column_zero_prefix().expect(p);
            let re = regex::bytes::Regex::new(p).unwrap();
            for line in hay {
                assert_eq!(
                    line.starts_with(prefix),
                    re.is_match(content(line)),
                    "{p} {line:?}"
                );
            }
        }
        for p in negatives {
            assert!(m(p).column_zero_prefix().is_none(), "{p}");
        }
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
    fn r_flag_without_m_keeps_line_content_anchors() {
        assert_eq!(starts(&m("(?R)b$"), b"b\r\r\nb\n", true), [4]);
        assert_eq!(starts(&m("(?R)^b"), b"a\rb\nb\n", true), [4]);
        assert_eq!(starts(&m("(?mR)^b"), b"a\rb\nc\n", true), [0]);
        assert_eq!(starts(&m("(?mR)a$"), b"a\rb\nc\n", true), [0]);
    }

    /// The scan and the per-line test agree with `regex::bytes` (default
    /// flags) on each line content, for many patterns and buffers.
    #[test]
    fn agrees_with_the_regex_crate() {
        let patterns = [
            "a",
            "^a",
            "a$",
            "^$",
            "",
            "^",
            "$",
            "x*",
            r"\Aa",
            r"a\z",
            r"\Aa\z",
            r"(?m)^a",
            r"(?m)a$",
            "(?R)a$",
            "(?R)^a",
            "(?mR)a$",
            "(?mR)^a",
            r"\r",
            r"\r$",
            r"[\r]",
            r"\s$",
            r"a\s*$",
            r"\ba\b",
            r"\Ba",
            r"(?s)a.b",
            r"a\nb",
            "[^b]$",
            "(?i)A",
            r"(?-u:\xff)",
            "(?R).$",
            "(?s).$",
            r"a\r?$",
            "(?U)a+$",
        ];
        let hays: [&[u8]; 8] = [
            b"a\nb\n",
            b"a\r\nb\r\n",
            b"a\rb\nab\r\r\n\r\n",
            b"\r\na\r\n a",
            b"xa \n a\r\n\n",
            b"a\xff\nb\xff\r\n",
            b"ab\nba\r",
            b"",
        ];
        for p in patterns {
            let ours = m(p);
            let reference = regex::bytes::Regex::new(p).unwrap();
            for hay in hays {
                let mut want = Vec::new();
                let mut at = 0;
                while at < hay.len() {
                    let end = line_end(hay, at);
                    if reference.is_match(content(&hay[at..end])) {
                        want.push(at);
                    }
                    at = end;
                }
                assert_eq!(starts(&ours, hay, false), want, "{p:?} on {hay:?}");
            }
        }
    }

    #[test]
    fn value_mode_treats_lf_as_data() {
        let v = |p: &str| {
            Matcher::with_target(&[p.to_string()], MatchOptions::default(), Target::Values).unwrap()
        };
        assert!(v(r"a\nb").is_match(b"a\nb"));
        assert!(!v("^b").is_match(b"a\nb"));
        assert!(v("(?m)^b").is_match(b"a\nb"));
        assert!(!v("a$").is_match(b"a\nb"));
        assert!(v(r"a\sb").is_match(b"a\nb"));
        assert!(!v("a.b").is_match(b"a\nb"));
        assert!(v("(?s)a.b").is_match(b"a\nb"));
        assert!(v("^a\r$").is_match(b"a\r"));
        // Lines mode for comparison: LF never matches.
        assert!(!m(r"a\nb").is_match(b"a\nb"));
        // A value matcher used on lines tests each line.
        assert_eq!(v("^b").lines(b"a\nb\n", false).find(0), Some(2));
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
