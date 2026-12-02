use super::{Family, Highlighter, Span, Variant};
use crate::{highlight::Class, lines::content};

pub(super) const FAMILY: Family = Family {
    name: "Plain text",
    variants: &[Variant::new("text", &[])],
    markers: &[],
    make: |_| Box::new(Text),
};

struct Text;

impl Highlighter for Text {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        let line = content(line);
        let mut at = 0;
        while at < line.len() {
            if !word(line[at]) {
                at += 1;
                continue;
            }
            let start = at;
            at += 1;
            while at < line.len() && word(line[at]) {
                at += 1;
            }
            let token = &line[start..at];
            let class = match token.len() {
                4 if eq(token, b"WARN") => Class::LogWarn,
                4 if eq(token, b"INFO") => Class::LogInfo,
                4 if eq(token, b"CRIT") => Class::LogError,
                5 if eq(token, b"ERROR") || eq(token, b"FATAL") => Class::LogError,
                5 if eq(token, b"DEBUG") || eq(token, b"TRACE") => Class::LogDebug,
                7 if eq(token, b"WARNING") => Class::LogWarn,
                _ => continue,
            };
            spans.push(Span::new(start, at, class));
        }
    }

    fn skip(&mut self, _: &[u8]) {}
}

fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

fn eq(word: &[u8], name: &[u8]) -> bool {
    word.eq_ignore_ascii_case(name)
}
