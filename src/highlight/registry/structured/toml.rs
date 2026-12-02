use super::{Class, Lexer, Nesting, Span, quote_end, space, span};
use crate::{highlight::registry::{Candidates, candidate_line}, lines::content};
use memchr::{memchr2, memmem::find};

#[derive(Clone, Copy)]
enum Frame {
    Array,
    TableKey,
    TableValue,
}

#[derive(Default)]
pub(super) struct Toml {
    frames: Nesting<Frame>,
    quote: Option<u8>,
}

impl Lexer for Toml {
    fn scan<const EMIT: bool>(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        use Class::{Comment, Key, Punctuation, String};

        let mut at = 0;
        // A top-level assignment cannot continue after a bare line break.
        let mut value = self.quote.is_some();
        let mut header = false;
        while at < line.len() {
            let deep = self.frames.overflow();
            if let Some(q) = self.quote {
                let end = multiline_end(line, at, q);
                self.quote = end.is_none().then_some(q);
                let stop = end.unwrap_or(line.len());
                if !deep {
                    span::<EMIT>(spans, at, stop, String);
                }
                at = stop;
                continue;
            }
            at = space(line, at);
            let Some(&b) = line.get(at) else { break };
            let start = at;
            at += 1;
            let key = !deep && match self.frames.last() {
                Some(frame) => matches!(frame, Frame::TableKey),
                None => !value,
            };
            let class = match b {
                b'#' => {
                    at = line.len();
                    Comment
                }
                b'\'' | b'"' => {
                    if !key && line[at..].starts_with(&[b, b]) {
                        self.quote = Some(b);
                        at += 2;
                        if let Some(end) = multiline_end(line, at, b) {
                            at = end;
                            self.quote = None;
                        } else {
                            at = line.len();
                        }
                        String
                    } else {
                        at = quote_end(line, at, b, b == b'"').unwrap_or(line.len());
                        if key { Key } else { String }
                    }
                }
                b'[' if key && self.frames.is_empty() => {
                    header = true;
                    Punctuation
                }
                b'[' => {
                    self.frames.push(Frame::Array);
                    Punctuation
                }
                b'{' => {
                    self.frames.push(Frame::TableKey);
                    Punctuation
                }
                b']' | b'}' => {
                    if !header {
                        self.frames.pop();
                    }
                    Punctuation
                }
                b'=' => {
                    if let Some(frame @ Frame::TableKey) = self.frames.last_mut() {
                        *frame = Frame::TableValue;
                    }
                    value = true;
                    Punctuation
                }
                b',' => {
                    if let Some(frame @ Frame::TableValue) = self.frames.last_mut() {
                        *frame = Frame::TableKey;
                    }
                    Punctuation
                }
                b'.' if key => Punctuation,
                0xef if line[start..].starts_with(b"\xef\xbb\xbf") => {
                    at += 2;
                    continue;
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' if key => {
                    while line
                        .get(at)
                        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    {
                        at += 1;
                    }
                    Key
                }
                // In the fallback, check each byte for a container or quote.
                // A compact key and its value can have no spaces between them.
                _ if key || deep => continue,
                _ => {
                    at = atom_end(line, at);
                    let atom = &line[start..at];
                    if date(atom) && line.get(at) == Some(&b' ') && time(&line[at + 1..]) {
                        at = atom_end(line, at + 1);
                    }
                    match atom {
                        b"true" | b"false" => Class::Literal,
                        a if date(a) || time(a) => Class::Time,
                        b"inf" | b"nan" | [b'0'..=b'9' | b'+' | b'-' | b'.', ..] => Class::Number,
                        _ => continue,
                    }
                }
            };
            if !deep && !self.frames.overflow() {
                span::<EMIT>(spans, start, at, class);
            }
        }
    }

    fn skip(&mut self, bytes: &[u8]) {
        let mut openings = Candidates::new(bytes, [
            |tail| memchr2(b'[', b'{', tail),
            |tail| find(tail, b"\"\"\""),
            |tail| find(tail, b"'''"),
        ]);
        let mut unused = Vec::new();
        let mut start = 0;
        while start < bytes.len() {
            let candidate = if let Some(q) = self.quote {
                find(&bytes[start..], &[q; 3]).map(|i| start + i)
            } else if self.frames.is_empty() {
                openings.seek(start)
            } else {
                // A comma or assignment can change the top frame.
                Some(start)
            };
            let Some(at) = candidate else { break };
            let line = candidate_line(bytes, start, at);
            start = line.end;
            self.scan::<false>(content(&bytes[line]), &mut unused);
        }
    }
}

fn atom_end(line: &[u8], mut at: usize) -> usize {
    while let Some(&b) = line.get(at) {
        if matches!(b, b' ' | b'\t' | b'\r' | b',' | b']' | b'}' | b'#') {
            break;
        }
        at += 1;
    }
    at
}

fn date(b: &[u8]) -> bool {
    matches!(
        b,
        [
            b'0'..=b'9',
            b'0'..=b'9',
            b'0'..=b'9',
            b'0'..=b'9',
            b'-',
            _,
            _,
            b'-',
            _,
            _,
            ..
        ]
    )
}

fn time(b: &[u8]) -> bool {
    matches!(
        b,
        [b'0'..=b'9', b'0'..=b'9', b':', b'0'..=b'9', b'0'..=b'9', ..]
    )
}

fn multiline_end(line: &[u8], mut at: usize, quote: u8) -> Option<usize> {
    while let Some(&b) = line.get(at) {
        if b == b'\\' && quote == b'"' {
            at += 2;
        } else if b == quote && line[at + 1..].starts_with(&[quote, quote]) {
            at += 3;
            // In TOML, one or two quotes can precede the final delimiter.
            for _ in 0..2 {
                if line.get(at) == Some(&quote) {
                    at += 1;
                }
            }
            return Some(at);
        } else {
            at += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_nesting_has_bounded_capacity() {
        let mut toml = Toml::default();
        toml.skip(b"values = [\n");
        for _ in 1..4_096 {
            toml.skip(b"[\n");
        }
        assert!(toml.frames.capacity() <= 1_024);
        let mut spans = Vec::new();
        toml.scan::<true>(b"{deep = 0}", &mut spans);
        assert!(spans.is_empty());
        for _ in 0..4_096 {
            toml.skip(b"]\n");
        }
        toml.scan::<true>(b"key = 0", &mut spans);
        assert!(spans.contains(&Span::new(0, 3, Class::Key)));
    }

    #[test]
    fn compact_inline_table_does_not_end_the_depth_fallback() {
        let mut toml = Toml::default();
        toml.skip(b"values = [\n");
        for _ in 0..1_024 {
            toml.skip(b"[\n");
        }
        let mut spans = Vec::new();
        toml.scan::<true>(b"{key=[1], value=42}, 7", &mut spans);
        assert!(spans.is_empty(), "{spans:?}");
    }
}
