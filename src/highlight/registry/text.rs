use super::{Family, Highlighter, Span, Variant};
use crate::{
    highlight::{Class, tokens},
    lines::content,
};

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
        let mut no_close = [false; 2];
        let mut at = 0;
        while let Some(&first) = line.get(at) {
            let rest = &line[at..];
            let previous = at.checked_sub(1).map(|pos| line[pos]);
            let (len, class) = match first {
                b'"' | b'\'' if previous.is_none_or(|b| !word_byte(b) && b != b'\\') => {
                    let index = usize::from(first == b'"');
                    if no_close[index] {
                        (1, None)
                    } else if let Some(len) = tokens::quoted(rest, first) {
                        (len, Some(Class::String))
                    } else {
                        // Do not search this line again for the same quote.
                        no_close[index] = true;
                        (1, None)
                    }
                }
                b'%' => cisco_event(rest).map_or((1, None), |(len, class)| (len, Some(class))),
                b'*' => syslog(&rest[1..]).map_or((1, None), |len| (len + 1, Some(Class::Time))),
                b':' if rest.starts_with(b"::") => {
                    let (len, class) = classify_network(rest, 0, true);
                    (len, class.filter(|_| previous.is_none_or(|b| !word_byte(b))))
                }
                b'+' | b'-' | b'.' if rest.get(1).is_some_and(u8::is_ascii_digit) => {
                    let len = number_end(rest, 1 + word_end(&rest[1..]));
                    (len, tokens::number(&rest[..len]).then_some(Class::Number))
                }
                b if word_byte(b) => classify_word(rest, previous),
                _ => (1, None),
            };
            if let Some(class) = class {
                spans.push(Span::new(at, at + len, class));
            }
            at += len;
        }
    }

    fn skip(&mut self, _: &[u8]) {}
}

fn classify_word(bytes: &[u8], previous: Option<u8>) -> (usize, Option<Class>) {
    let first = bytes[0];
    if let Some(len) = match first {
        b'0'..=b'9' => numeric_time(bytes),
        b'A'..=b'Z' => syslog(bytes),
        _ => None,
    } {
        return (len, Some(Class::Time));
    }

    let head = word_end(bytes);
    let word = &bytes[..head];
    if first.is_ascii_alphabetic()
        && bytes.get(head..head + 3) == Some(b"://")
        && word.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        && let Some(len) = url(&bytes[head + 3..])
    {
        return (head + 3 + len, Some(Class::Url));
    }
    if bytes.get(head) == Some(&b'=')
        && (first.is_ascii_alphabetic() || first == b'_')
        && word.is_ascii()
    {
        return (head, Some(Class::Key));
    }
    if head <= 4 && bytes.get(head) == Some(&b':') && word.iter().all(u8::is_ascii_hexdigit) {
        let tail = &bytes[head + 1..];
        // A single colon after a word can separate a label from its value.
        let hex = tail.iter().take(5).take_while(|b| b.is_ascii_hexdigit()).count();
        if tail.get(hex) == Some(&b':') {
            return classify_network(bytes, head, true);
        }
    }
    if first.is_ascii_hexdigit() && tokens::mac(word) {
        return (head, Some(Class::Mac));
    }
    if first.is_ascii_digit() {
        if word.contains(&b'.') {
            let (len, class) = classify_network(bytes, head, false);
            if class.is_some() || len != head {
                return (len, class);
            }
        }
        let len = number_end(bytes, head);
        // A number after a slash can be part of an interface name.
        let class = (previous != Some(b'/') && tokens::number(&bytes[..len]))
            .then_some(Class::Number);
        return (len, class);
    }
    let state = || match word.len() {
        4 if word.eq_ignore_ascii_case(b"true") => Some(Class::StateUp),
        5 if word.eq_ignore_ascii_case(b"false") => Some(Class::StateDown),
        _ => tokens::status(word),
    };
    (head, log_level(word).or_else(state))
}

/// Get the length of a word. Dots and dashes within it are not boundaries.
fn word_end(bytes: &[u8]) -> usize {
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        if !word_byte(b)
            && !(matches!(b, b'.' | b'-') && bytes.get(at + 1).is_some_and(|&b| word_byte(b)))
        {
            break;
        }
        at += 1;
    }
    at
}

#[inline]
fn word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

fn classify_network(bytes: &[u8], head: usize, colon: bool) -> (usize, Option<Class>) {
    let mut end = head;
    if colon {
        while let Some(&b) = bytes.get(end) {
            if !(word_byte(b)
                || b == b':'
                || (b == b'.' && bytes.get(end + 1).is_some_and(|&b| word_byte(b))))
            {
                break;
            }
            end += 1;
        }
        if tokens::mac(&bytes[..end]) {
            return (end, Some(Class::Mac));
        }
    }
    if bytes.get(end) == Some(&b'/') {
        end += 1 + word_end(&bytes[end + 1..]);
    }
    let class = tokens::address(&bytes[..end]).then_some(Class::Address);
    (end, class)
}

fn number_end(bytes: &[u8], mut at: usize) -> usize {
    if matches!(bytes[at - 1], b'e' | b'E')
        && bytes.get(at) == Some(&b'+')
        && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
    {
        at += 1 + word_end(&bytes[at + 1..]);
    }
    if bytes.get(at) == Some(&b'%') {
        at += 1;
    }
    at
}

fn url(bytes: &[u8]) -> Option<usize> {
    let (mut parens, mut brackets) = (0usize, 0usize);
    let mut end = 0;
    for &b in bytes {
        match b {
            b'(' => parens += 1,
            b')' if parens != 0 => parens -= 1,
            b'[' => brackets += 1,
            b']' if brackets != 0 => brackets -= 1,
            b')' | b']' | b'<' | b'>' | b'"' | b'\'' | b'`' | 0..=32 | 127 => break,
            _ => {}
        }
        end += 1;
    }
    while end != 0 && matches!(bytes[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?') {
        end -= 1;
    }
    (end > 0).then_some(end)
}

fn log_level(word: &[u8]) -> Option<Class> {
    let eq = |name| word.eq_ignore_ascii_case(name);
    match word.len() {
        3 if eq(b"ERR") => Some(Class::LogError),
        4 if eq(b"WARN") => Some(Class::LogWarn),
        4 if eq(b"INFO") => Some(Class::LogInfo),
        4 if eq(b"CRIT") || eq(b"ALRT") => Some(Class::LogError),
        5 if eq(b"ERROR") || eq(b"FATAL") || eq(b"ALERT") || eq(b"EMERG") => Some(Class::LogError),
        5 if eq(b"DEBUG") || eq(b"TRACE") => Some(Class::LogDebug),
        6 if eq(b"NOTICE") => Some(Class::LogInfo),
        7 if eq(b"WARNING") => Some(Class::LogWarn),
        8 if eq(b"CRITICAL") => Some(Class::LogError),
        9 if eq(b"EMERGENCY") => Some(Class::LogError),
        _ => None,
    }
}

fn cisco_event(bytes: &[u8]) -> Option<(usize, Class)> {
    let count = |bytes: &[u8]| {
        bytes
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count()
    };
    let facility = count(&bytes[1..]);
    let [b'-', severity, b'-', tail @ ..] = &bytes[1 + facility..] else {
        return None;
    };
    let class = match severity {
        b'0'..=b'3' => Class::LogError,
        b'4' => Class::LogWarn,
        b'5'..=b'6' => Class::LogInfo,
        b'7' => Class::LogDebug,
        _ => return None,
    };
    let mnemonic = count(tail);
    if facility == 0 || mnemonic == 0 || tail.get(mnemonic).is_some_and(|b| !b.is_ascii()) {
        return None;
    }
    Some((facility + mnemonic + 4, class))
}

fn numeric_time(bytes: &[u8]) -> Option<usize> {
    if bytes.get(2) == Some(&b':') {
        return clock(bytes).filter(|&len| time_boundary(&bytes[len..]));
    }
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = field(bytes, 0, 4)?;
    let month = field(bytes, 5, 2)?;
    let day = field(bytes, 8, 2)?;
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > last {
        return None;
    }
    if matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        && let Some(len) = clock(&bytes[11..])
    {
        return time_boundary(&bytes[11 + len..]).then_some(11 + len);
    }
    time_boundary(&bytes[10..]).then_some(10)
}

fn syslog(bytes: &[u8]) -> Option<usize> {
    let [month @ .., b' '] = bytes.get(..4)? else {
        return None;
    };
    if !matches!(
        month,
        b"Jan" | b"Feb" | b"Mar" | b"Apr" | b"May" | b"Jun" | b"Jul" | b"Aug" | b"Sep" | b"Oct"
            | b"Nov" | b"Dec"
    ) {
        return None;
    }
    let start = 4 + usize::from(bytes.get(4) == Some(&b' '));
    let day = if bytes.get(start + 1).is_some_and(u8::is_ascii_digit) {
        2
    } else {
        1
    };
    if !matches!(field(bytes, start, day), Some(1..=31)) {
        return None;
    }
    let time = bytes.get(start + day..)?.strip_prefix(b" ")?;
    let len = clock(time)?;
    time_boundary(&time[len..]).then_some(start + day + 1 + len)
}

fn clock(bytes: &[u8]) -> Option<usize> {
    if bytes.get(2) != Some(&b':') || field(bytes, 0, 2)? > 23 || field(bytes, 3, 2)? > 59 {
        return None;
    }
    let mut end = 5;
    if bytes.get(end) == Some(&b':') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        if field(bytes, 6, 2)? > 60 {
            return None;
        }
        end = 8;
        if matches!(bytes.get(end), Some(b'.' | b',')) {
            let count = tokens::digits(&bytes[end + 1..]);
            if count != 0 {
                end += 1 + count;
            }
        }
    }
    match bytes.get(end) {
        Some(b'Z' | b'z') => end += 1,
        Some(b'+' | b'-') => {
            let tz = &bytes[end + 1..];
            let min = if tz.get(2) == Some(&b':') { 3 } else { 2 };
            if matches!(field(tz, 0, 2), Some(0..=23)) && matches!(field(tz, min, 2), Some(0..=59))
            {
                end += 1 + min + 2;
            }
        }
        _ => {}
    }
    Some(end)
}

fn field(bytes: &[u8], start: usize, width: usize) -> Option<u16> {
    let value = bytes.get(start..start + width)?;
    value.iter().all(u8::is_ascii_digit).then(|| tokens::decimal(value))
}

fn time_boundary(tail: &[u8]) -> bool {
    match tail {
        [b':' | b'.' | b'-' | b'+', next, ..] => !word_byte(*next) && *next != b':',
        [first, ..] => !word_byte(*first),
        [] => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_search_visits_a_linear_number_of_bytes() {
        for n in [8_192, 65_536] {
            for body in [br#"\"  "#.repeat(n), br#""x" '\y' "#.repeat(n)] {
                let mut line = b"\" ".to_vec();
                line.extend(body);
                tokens::QUOTE_BYTES.with(|n| n.set(0));
                Text.line(&line, &mut Vec::new());
                let bytes = tokens::QUOTE_BYTES.with(std::cell::Cell::get);
                assert!(bytes >= n && bytes <= 2 * line.len(), "{bytes} quote bytes");
            }
        }
    }
}
