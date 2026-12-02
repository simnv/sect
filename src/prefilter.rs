//! The literal prefilter of structured mode.
//!
//! If each match of the section patterns must contain one of a small set of
//! literals, a document (or a JSON Lines record) that cannot contain one of
//! them in its decoded keys and values cannot select anything, and the
//! engine can skip it.
//!
//! Soundness for valid input: the engines test decoded text, so the raw
//! bytes are not always enough.
//!
//! - JSON: a string can spell a character as an escape. In valid JSON a
//!   backslash occurs only inside strings and each one starts an escape, so
//!   the left-to-right decoding of all escapes of the whole document holds
//!   the decoded text of each key and string as a substring. Numbers and
//!   literals are tested as written. Without a backslash that can make a
//!   character of a literal, the raw bytes are enough.
//! - TOML: basic strings have escapes (a backslash), and multi-line strings
//!   change CRLF to LF. Numbers, dates and bare keys are tested as written.
//! - XML: entity and character references start with `&`. Attribute values
//!   change tab, CR and LF to a space, and text changes CR, CRLF (and in
//!   XML 1.1 NEL and U+2028) to LF; so only a literal without a space and
//!   without LF is proved absent by the raw bytes.
//!
//! When the check cannot prove that no key or value can match, it says
//! "may match" and the engine runs.

use memchr::memmem;
use regex_automata::{Input, meta};
use regex_syntax::ParserBuilder;
use regex_syntax::hir::Hir;
use regex_syntax::hir::literal::{ExtractKind, Extractor, Seq};

use crate::detect::Kind;
use crate::matcher::MatchOptions;

/// The decoded text is searched each time it grows past this size.
const FLUSH: usize = 64 * 1024;

/// The required literals of the section patterns.
pub struct Prefilter {
    /// Finds any of the literals.
    re: meta::Regex,
    /// Finds a JSON escape that can make a character of a literal: `\u`
    /// alone, or each backslash if a literal has a character of a short
    /// escape (`"`, `\`, `/`, BS, FF, LF, CR, TAB).
    json_escape: memmem::Finder<'static>,
    /// A literal contains LF.
    has_lf: bool,
    /// A literal contains a space or LF.
    has_space_or_lf: bool,
    /// The length of the longest literal.
    max_len: usize,
}

impl Prefilter {
    /// The prefilter of the patterns, or `None` if a match does not need a
    /// literal (or the patterns do not parse).
    pub fn new(patterns: &[String], opts: MatchOptions) -> Option<Prefilter> {
        if patterns.is_empty() {
            return None;
        }
        let mut literals: Vec<Vec<u8>> = Vec::new();
        for pattern in patterns {
            let source = if opts.fixed {
                regex_syntax::escape(pattern)
            } else {
                pattern.clone()
            };
            let hir = ParserBuilder::new()
                .utf8(false)
                .case_insensitive(opts.ignore_case)
                .build()
                .parse(&source)
                .ok()?;
            literals.extend(required(&hir)?);
        }
        literals.sort();
        literals.dedup();
        let any = |f: fn(u8) -> bool| literals.iter().any(|l| l.iter().any(|&b| f(b)));
        let short_escape =
            any(|b| matches!(b, b'"' | b'\\' | b'/' | 8 | 12 | b'\n' | b'\r' | b'\t'));
        let has_lf = any(|b| b == b'\n');
        let has_space_or_lf = any(|b| b == b'\n' || b == b' ');
        let max_len = literals.iter().map(Vec::len).max().unwrap_or(0);
        let alternatives = literals.into_iter().map(Hir::literal).collect();
        let re = meta::Builder::new()
            .configure(meta::Config::new().utf8_empty(false))
            .build_from_hir(&Hir::alternation(alternatives))
            .ok()?;
        let json_escape: &'static [u8] = if short_escape { b"\\" } else { b"\\u" };
        Some(Prefilter {
            re,
            json_escape: memmem::Finder::new(json_escape),
            has_lf,
            has_space_or_lf,
            max_len,
        })
    }

    /// The start of the first literal in `hay[from..]`.
    #[inline]
    pub fn find_literal(&self, hay: &[u8], from: usize) -> Option<usize> {
        self.re
            .find(Input::new(hay).range(from..))
            .map(|m| m.start())
    }

    /// The start of the first JSON escape in `hay[from..]` that can make a
    /// character of a literal.
    #[inline]
    pub fn find_json_escape(&self, hay: &[u8], from: usize) -> Option<usize> {
        self.json_escape.find(&hay[from..]).map(|i| from + i)
    }

    /// False only if no key or value of the valid document `doc` can match.
    /// `scratch` is a buffer for decoded JSON.
    pub fn may_match(&self, kind: Kind, doc: &[u8], scratch: &mut Vec<u8>) -> bool {
        if self.find_literal(doc, 0).is_some() {
            return true;
        }
        match kind {
            Kind::Json | Kind::Jsonl => {
                self.json_escape.find(doc).is_some()
                    && self.decoded_has_literal(doc, b'\\', json_escape, scratch)
            }
            Kind::Toml => {
                memchr::memchr(b'\\', doc).is_some()
                    || (self.has_lf && memchr::memchr(b'\r', doc).is_some())
            }
            Kind::Xml => {
                self.has_space_or_lf
                    || (memchr::memchr(b'&', doc).is_some()
                        && self.decoded_has_literal(doc, b'&', xml_reference, scratch))
            }
            Kind::Yaml => true,
        }
    }

    /// True if the lexical decoding of `doc` holds a literal. `doc` has no
    /// literal in its raw bytes, so a match must hold a character that a
    /// decoded sequence makes: only the text within `max_len - 1` bytes of
    /// a decoded sequence is kept, and the kept text is searched in pieces,
    /// so memory stays small for a document of any size.
    fn decoded_has_literal(
        &self,
        doc: &[u8],
        trigger: u8,
        decode: fn(&[u8], usize, &mut Vec<u8>) -> usize,
        out: &mut Vec<u8>,
    ) -> bool {
        let keep = self.max_len.saturating_sub(1);
        out.clear();
        let mut i = 0;
        loop {
            let next = memchr::memchr(trigger, &doc[i..]).map_or(doc.len(), |k| i + k);
            let run = &doc[i..next];
            if run.len() > 2 * keep {
                // A match cannot span this raw run.
                out.extend_from_slice(&run[..keep]);
                if self.find_literal(out, 0).is_some() {
                    return true;
                }
                out.clear();
                out.extend_from_slice(&run[run.len() - keep..]);
            } else {
                out.extend_from_slice(run);
            }
            if next == doc.len() {
                return self.find_literal(out, 0).is_some();
            }
            i = decode(doc, next, out);
            if out.len() >= FLUSH {
                if self.find_literal(out, 0).is_some() {
                    return true;
                }
                out.drain(..out.len() - keep);
            }
        }
    }
}

/// A set of literals such that each match of `hir` contains one of them, or
/// `None`. Prefix and suffix literals both qualify; the set with the longer
/// shortest literal wins.
fn required(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    let pick = |kind| -> Option<Seq> {
        let seq = Extractor::new().kind(kind).extract(hir);
        let literals = seq.literals()?;
        if literals.is_empty() || literals.iter().any(|l| l.as_bytes().is_empty()) {
            return None;
        }
        Some(seq)
    };
    let best = match (pick(ExtractKind::Prefix), pick(ExtractKind::Suffix)) {
        (Some(p), Some(s)) => {
            if s.min_literal_len() > p.min_literal_len() {
                s
            } else {
                p
            }
        }
        (p, s) => p.or(s)?,
    };
    Some(
        best.literals()?
            .iter()
            .map(|l| l.as_bytes().to_vec())
            .collect(),
    )
}

/// Decodes the JSON escape at `doc[at]` (a backslash) into `out` as the
/// JSON engine decodes it: a surrogate pair is one character, a lone
/// surrogate is U+FFFD. A backslash that does not start a valid escape is
/// copied (only invalid JSON has one). Returns the offset after it.
///
/// In valid JSON a backslash occurs only inside strings, and each one
/// starts an escape, so a decoding from left to right of all escapes of a
/// document holds the decoded text of each string as a substring.
fn json_escape(doc: &[u8], at: usize, out: &mut Vec<u8>) -> usize {
    let short = match doc.get(at + 1) {
        Some(b'"') => Some(b'"'),
        Some(b'\\') => Some(b'\\'),
        Some(b'/') => Some(b'/'),
        Some(b'b') => Some(8),
        Some(b'f') => Some(12),
        Some(b'n') => Some(b'\n'),
        Some(b'r') => Some(b'\r'),
        Some(b't') => Some(b'\t'),
        _ => None,
    };
    if let Some(byte) = short {
        out.push(byte);
        return at + 2;
    }
    let Some(unit) = (doc.get(at + 1) == Some(&b'u'))
        .then(|| hex4(doc, at + 2))
        .flatten()
    else {
        out.push(b'\\');
        return at + 1;
    };
    let mut i = at + 6;
    let mut code = u32::from(unit);
    if (0xd800..=0xdbff).contains(&unit)
        && doc[i..].starts_with(b"\\u")
        && let Some(low) = hex4(doc, i + 2)
        && (0xdc00..=0xdfff).contains(&low)
    {
        code = 0x10000 + (u32::from(unit - 0xd800) << 10) + u32::from(low - 0xdc00);
        i += 6;
    }
    push_char(out, code);
    i
}

/// Decodes the XML reference at `doc[at]` (`&`) into `out`: the five
/// predefined entities and character references. Any other `&` is copied
/// (the engine keeps an unknown entity as written). References are decoded
/// everywhere, also in CDATA and comments: this makes more text, never less,
/// where the engine decodes them, and a reference ends at its `;`, so the
/// decoding stays in step.
fn xml_reference(doc: &[u8], at: usize, out: &mut Vec<u8>) -> usize {
    let rest = &doc[at + 1..];
    let end = rest.iter().take(12).position(|&b| b == b';');
    let decoded = end.and_then(|end| {
        let name = &rest[..end];
        let code = match name {
            b"lt" => u32::from(b'<'),
            b"gt" => u32::from(b'>'),
            b"amp" => u32::from(b'&'),
            b"apos" => u32::from(b'\''),
            b"quot" => u32::from(b'"'),
            [b'#', b'x', hex @ ..] => {
                u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?
            }
            [b'#', dec @ ..] => std::str::from_utf8(dec).ok()?.parse().ok()?,
            _ => return None,
        };
        char::from_u32(code)?;
        Some((code, end))
    });
    match decoded {
        Some((code, end)) => {
            push_char(out, code);
            at + end + 2
        }
        None => {
            out.push(b'&');
            at + 1
        }
    }
}

fn push_char(out: &mut Vec<u8>, code: u32) {
    let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
}

/// Decodes all escapes of `doc` (for tests).
#[cfg(test)]
fn unescape_all(
    doc: &[u8],
    trigger: u8,
    decode: fn(&[u8], usize, &mut Vec<u8>) -> usize,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = memchr::memchr(trigger, &doc[i..]) {
        out.extend_from_slice(&doc[i..i + k]);
        i = decode(doc, i + k, &mut out);
    }
    out.extend_from_slice(&doc[i..]);
    out
}

fn hex4(doc: &[u8], at: usize) -> Option<u16> {
    let digits = doc.get(at..at + 4)?;
    let text = std::str::from_utf8(digits).ok()?;
    if !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u16::from_str_radix(text, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pf(patterns: &[&str], opts: MatchOptions) -> Option<Prefilter> {
        let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
        Prefilter::new(&patterns, opts)
    }

    fn plain(patterns: &[&str]) -> Option<Prefilter> {
        pf(patterns, MatchOptions::default())
    }

    #[test]
    fn literal_extraction() {
        assert!(plain(&["name"]).is_some());
        assert!(plain(&["^na(me|il)$"]).is_some());
        assert!(plain(&[".*port"]).is_some());
        assert!(plain(&["a", "b"]).is_some());
        assert!(plain(&["."]).is_none());
        assert!(plain(&[""]).is_none());
        assert!(plain(&["a|"]).is_none());
        assert!(plain(&["x*"]).is_none());
        assert!(plain(&["a", "."]).is_none());
        assert!(plain(&[]).is_none());
        assert!(plain(&["("]).is_none());
    }

    #[test]
    fn case_and_fixed() {
        let ci = MatchOptions {
            ignore_case: true,
            fixed: false,
        };
        let p = pf(&["name"], ci).unwrap();
        assert!(p.may_match(Kind::Json, b"{\"NaMe\":1}", &mut Vec::new()));
        let fixed = MatchOptions {
            ignore_case: false,
            fixed: true,
        };
        let p = pf(&["a.b"], fixed).unwrap();
        assert!(!p.may_match(Kind::Json, b"{\"axb\":1}", &mut Vec::new()));
        assert!(p.may_match(Kind::Json, b"{\"a.b\":1}", &mut Vec::new()));
    }

    #[test]
    fn json_escapes() {
        let mut s = Vec::new();
        let p = plain(&["name"]).unwrap();
        assert!(!p.may_match(Kind::Json, br#"{"nam":"e"}"#, &mut s));
        assert!(p.may_match(Kind::Json, br#"{"na\u006de":1}"#, &mut s));
        assert!(!p.may_match(Kind::Json, br#"{"na\\u006de":1}"#, &mut s));
        assert!(!p.may_match(Kind::Json, br#"{"a\nb":"x\"y"}"#, &mut s));
        // A literal with a character of a short escape.
        let p = plain(&["a/b"]).unwrap();
        assert!(p.may_match(Kind::Json, br#"["a\/b"]"#, &mut s));
        let p = plain(&["a\nb"]).unwrap();
        assert!(p.may_match(Kind::Json, br#"["a\nb"]"#, &mut s));
        // Surrogates as the engine decodes them.
        let p = plain(&["😀"]).unwrap();
        assert!(p.may_match(Kind::Json, br#"["\ud83d\ude00"]"#, &mut s));
        let p = plain(&["\u{fffd}x"]).unwrap();
        assert!(p.may_match(Kind::Json, br#"["\ud83dx"]"#, &mut s));
    }

    #[test]
    fn finders() {
        let p = plain(&["name"]).unwrap();
        let hay = br#"{"a":"\"}
{"b":"\u0041"}
{"name":2}
"#;
        let escape = p.find_json_escape(hay, 0).unwrap();
        assert_eq!(&hay[escape..escape + 2], br"\u");
        assert_eq!(p.find_json_escape(hay, escape + 1), None);
        let literal = p.find_literal(hay, 0).unwrap();
        assert_eq!(&hay[literal..literal + 4], b"name");
        assert_eq!(p.find_literal(hay, literal + 1), None);
    }

    #[test]
    fn toml_and_xml_rules() {
        let mut s = Vec::new();
        let p = plain(&["name"]).unwrap();
        assert!(!p.may_match(Kind::Toml, b"a = 'x'\n", &mut s));
        assert!(p.may_match(Kind::Toml, b"a = \"\\u006e\"\n", &mut s));
        assert!(!p.may_match(Kind::Xml, b"<a b=\"c\"/>", &mut s));
        assert!(p.may_match(Kind::Xml, b"<a>&#110;ame</a>", &mut s));
        let lf = plain(&["a\nb"]).unwrap();
        assert!(!lf.may_match(Kind::Toml, b"x = 1\n", &mut s));
        assert!(lf.may_match(Kind::Toml, b"x = 1\r\n", &mut s));
        let space = plain(&["a b"]).unwrap();
        assert!(space.may_match(Kind::Xml, b"<x y=\"a\tb\"/>", &mut s));
    }

    #[test]
    fn unescape() {
        let out = unescape_all(
            br#"a\"\\\/\b\f\n\r\t\u00e9\ud83d\ude00\udc00\x\u12"#,
            b'\\',
            json_escape,
        );
        assert_eq!(out, "a\"\\/\x08\x0c\n\r\té😀\u{fffd}\\x\\u12".as_bytes());
        let out = unescape_all(
            b"&lt;&gt;&amp;&apos;&quot;&#110;&#x41;&nbsp;&#xZZ;&#1114112;&&;",
            b'&',
            xml_reference,
        );
        assert_eq!(out, b"<>&'\"nA&nbsp;&#xZZ;&#1114112;&&;");
    }

    #[test]
    fn decoded_text_is_searched_in_pieces() {
        let p = plain(&["héllo"]).unwrap();
        let mut s = Vec::new();
        // A long document: the escape is far from the start, and the
        // literal spans a piece boundary of the decoded text.
        let mut doc = b"[".to_vec();
        for _ in 0..20_000 {
            doc.extend_from_slice(br#""abcdefghA","#);
        }
        let mut hit = doc.clone();
        hit.extend_from_slice(br#""h\u00e9llo"]"#);
        doc.extend_from_slice(br#""h\u00e9lo"]"#);
        assert!(p.may_match(Kind::Json, &hit, &mut s));
        assert!(!p.may_match(Kind::Json, &doc, &mut s));
        let mut xml = b"<r>".to_vec();
        xml.extend_from_slice(&b"<a>text</a>".repeat(20_000));
        let mut hit = xml.clone();
        hit.extend_from_slice(b"<a>h&#233;llo</a></r>");
        xml.extend_from_slice(b"<a>h&#233;lo</a></r>");
        assert!(p.may_match(Kind::Xml, &hit, &mut s));
        assert!(!p.may_match(Kind::Xml, &xml, &mut s));
    }
}
