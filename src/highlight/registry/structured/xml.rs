use memchr::{memchr, memchr3, memmem};

use super::{Class, Lexer, Span, space, span};
use crate::{highlight::registry::candidate_line, lines::content};

#[derive(Clone, Copy, Default)]
enum Mode {
    #[default]
    Text,
    Tag {
        declaration: bool,
    },
    Comment {
        dtd: bool,
    },
    Cdata,
    Pi {
        dtd: bool,
    },
    Doctype,
}

#[derive(Default)]
pub(super) struct Xml {
    mode: Mode,
    quote: Option<u8>,
    subset: bool,
}

impl Lexer for Xml {
    fn scan<const EMIT: bool>(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        use Class::{Key, Punctuation, String, Tag};

        let mut at = 0;
        while at < line.len() {
            if let Some(q) = self.quote {
                let start = at;
                at = memchr(q, &line[at..]).map_or(line.len(), |i| {
                    self.quote = None;
                    at + i + 1
                });
                span::<EMIT>(spans, start, at, String);
                continue;
            }
            let start = at;
            let class = match self.mode {
                Mode::Text => {
                    if line[at] != b'<' {
                        at = memchr(b'<', &line[at..]).map_or(line.len(), |i| at + i);
                        let text = &line[start..at];
                        let skip = if start == 0 && text.starts_with(b"\xef\xbb\xbf") {
                            3
                        } else {
                            0
                        };
                        if !text[skip..].trim_ascii().is_empty() {
                            span::<EMIT>(spans, start + skip, at, String);
                        }
                        continue;
                    }
                    let rest = &line[at..];
                    if rest.starts_with(b"<!--") {
                        self.mode = Mode::Comment { dtd: false };
                        at = comment::<EMIT>(line, at, at + 4, spans, &mut self.mode, false);
                        continue;
                    }
                    if rest.starts_with(b"<![CDATA[") {
                        self.mode = Mode::Cdata;
                        at += 9;
                    } else if rest.starts_with(b"<!DOCTYPE") {
                        span::<EMIT>(spans, at, at + 2, Punctuation);
                        span::<EMIT>(spans, at + 2, at + 9, Tag);
                        self.mode = Mode::Doctype;
                        self.subset = false;
                        at += 9;
                        continue;
                    } else {
                        let pi = rest.starts_with(b"<?");
                        at += if pi || rest.starts_with(b"</") { 2 } else { 1 };
                        let end = name_end(line, at);
                        let declaration = pi && &line[at..end] == b"xml";
                        self.mode = if pi && !declaration {
                            Mode::Pi { dtd: false }
                        } else {
                            Mode::Tag { declaration }
                        };
                        span::<EMIT>(spans, start, at, Punctuation);
                        span::<EMIT>(spans, at, end, Tag);
                        at = end;
                        continue;
                    }
                    Punctuation
                }
                Mode::Comment { dtd } => {
                    at = comment::<EMIT>(line, at, at, spans, &mut self.mode, dtd);
                    continue;
                }
                Mode::Cdata | Mode::Pi { .. } => {
                    let (term, dtd): (&[u8], bool) = match self.mode {
                        Mode::Pi { dtd } => (b"?>", dtd),
                        _ => (b"]]>", false),
                    };
                    if let Some(i) = memmem::find(&line[at..], term) {
                        let end = at + i;
                        at = end + term.len();
                        span::<EMIT>(spans, start, end, String);
                        span::<EMIT>(spans, end, at, Punctuation);
                        self.mode = if dtd { Mode::Doctype } else { Mode::Text };
                        continue;
                    }
                    at = line.len();
                    String
                }
                Mode::Tag { declaration } => {
                    at = space(line, at);
                    let Some(&b) = line.get(at) else { break };
                    let start = at;
                    at += 1;
                    let class = match b {
                        b'>' => {
                            self.mode = Mode::Text;
                            Punctuation
                        }
                        b'/' | b'?'
                            if line.get(at) == Some(&b'>') && (b == b'?') == declaration =>
                        {
                            at += 1;
                            self.mode = Mode::Text;
                            Punctuation
                        }
                        b'=' => Punctuation,
                        b'\'' | b'"' => {
                            at = self.attribute(line, at, b);
                            String
                        }
                        _ => {
                            at = name_end(line, start).max(at);
                            Key
                        }
                    };
                    span::<EMIT>(spans, start, at, class);
                    continue;
                }
                Mode::Doctype => {
                    let rest = &line[at..];
                    if rest.starts_with(b"<!--") {
                        self.mode = Mode::Comment { dtd: true };
                        at = comment::<EMIT>(line, at, at + 4, spans, &mut self.mode, true);
                        continue;
                    }
                    if rest.starts_with(b"<?") {
                        self.mode = Mode::Pi { dtd: true };
                        at += 2;
                        let end = name_end(line, at);
                        span::<EMIT>(spans, start, at, Punctuation);
                        span::<EMIT>(spans, at, end, Tag);
                        at = end;
                        continue;
                    }
                    at += 1;
                    match line[start] {
                        b'[' | b']' => {
                            self.subset = line[start] == b'[';
                            Punctuation
                        }
                        b'>' => {
                            if !self.subset {
                                self.mode = Mode::Text;
                            }
                            Punctuation
                        }
                        q @ (b'\'' | b'"') => {
                            at = self.attribute(line, at, q);
                            String
                        }
                        b'<' => Punctuation,
                        b if b.is_ascii_whitespace() => continue,
                        _ => {
                            while line.get(at).is_some_and(|b| {
                                !matches!(
                                    b,
                                    b'<' | b'>' | b'[' | b']' | b'\'' | b'"' | b' ' | b'\t' | b'\r'
                                )
                            }) {
                                at += 1;
                            }
                            Tag
                        }
                    }
                }
            };
            span::<EMIT>(spans, start, at, class);
        }
    }

    fn skip(&mut self, bytes: &[u8]) {
        let mut unused = Vec::new();
        let mut start = 0;
        while start < bytes.len() {
            let tail = &bytes[start..];
            let candidate = if let Some(q) = self.quote {
                memchr(q, tail)
            } else {
                match self.mode {
                    Mode::Text => memchr(b'<', tail),
                    Mode::Tag { .. } => memchr3(b'>', b'"', b'\'', tail),
                    Mode::Comment { .. } => memmem::find(tail, b"-->"),
                    Mode::Cdata => memmem::find(tail, b"]]>"),
                    Mode::Pi { .. } => memmem::find(tail, b"?>"),
                    Mode::Doctype => Some(0),
                }
            };
            let Some(i) = candidate else { break };
            let line = candidate_line(bytes, start, start + i);
            start = line.end;
            self.scan::<false>(content(&bytes[line]), &mut unused);
        }
    }
}

impl Xml {
    fn attribute(&mut self, line: &[u8], at: usize, q: u8) -> usize {
        if let Some(i) = memchr(q, &line[at..]) {
            at + i + 1
        } else {
            self.quote = Some(q);
            line.len()
        }
    }
}

fn name_end(line: &[u8], mut at: usize) -> usize {
    while line.get(at).is_some_and(|b| {
        !matches!(
            b,
            b' ' | b'\t' | b'\r' | b'=' | b'/' | b'<' | b'>' | b'?' | b'\'' | b'"'
        )
    }) {
        at += 1;
    }
    at
}

fn comment<const EMIT: bool>(
    line: &[u8],
    start: usize,
    body: usize,
    spans: &mut Vec<Span>,
    mode: &mut Mode,
    dtd: bool,
) -> usize {
    let end = memmem::find(&line[body..], b"-->").map_or(line.len(), |i| {
        *mode = if dtd { Mode::Doctype } else { Mode::Text };
        body + i + 3
    });
    span::<EMIT>(spans, start, end, Class::Comment);
    end
}
