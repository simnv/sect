//! Byte checks for the RouterOS, FortiOS and SR OS scanners.

use memchr::{memchr, memchr2, memchr3};

use super::candidate_line;
use crate::highlight::{Class, Span, tokens};

pub(super) fn emit(
    out: &mut Option<&mut Vec<Span>>,
    start: usize,
    end: usize,
    class: Class,
) -> Option<usize> {
    if start < end
        && let Some(spans) = out.as_deref_mut()
    {
        let index = spans.len();
        spans.push(Span::new(start, end, class));
        return Some(index);
    }
    None
}

#[derive(Default)]
pub(super) struct Quote(Option<(u8, Class)>);

impl Quote {
    pub(super) fn delimiter(&self) -> Option<u8> {
        self.0.map(|(quote, _)| quote)
    }

    pub(super) fn resume(&mut self, line: &[u8], out: &mut Option<&mut Vec<Span>>) -> usize {
        let Some((quote, class)) = self.0 else {
            return 0;
        };
        let end = if let Some(len) = tokens::quote_end(line, quote) {
            self.0 = None;
            len
        } else {
            line.len()
        };
        emit(out, 0, end, class);
        end
    }

    pub(super) fn start(
        &mut self,
        line: &[u8],
        start: usize,
        class: Option<Class>,
        interface: impl FnOnce(&[u8]) -> bool,
        out: &mut Option<&mut Vec<Span>>,
    ) -> usize {
        let quote = line[start];
        let len = tokens::quoted(&line[start..], quote);
        let end = len.map_or(line.len(), |len| start + len);
        let class = class.unwrap_or_else(|| {
            if len.is_some() && interface(&line[start + 1..end - 1]) {
                Class::Interface
            } else {
                Class::String
            }
        });
        if len.is_none() {
            self.0 = Some((quote, class));
        }
        emit(out, start, end, class);
        end
    }
}

/// The byte after a quote pair that cannot change the state. The caller
/// checks that the opening quote can start a token.
pub(super) fn plain_quote_end(bytes: &[u8], open: usize) -> Option<usize> {
    let quote = bytes[open];
    let tail = &bytes[open + 1..];
    let end = memchr3(quote, b'\\', b'\n', tail)?;
    (tail[end] == quote).then_some(open + end + 2)
}

/// Check only the lines with a quote that can change the state.
pub(super) fn skip_quotes<T>(
    bytes: &[u8],
    scanner: &mut T,
    delimiter: impl Fn(&T) -> Option<u8>,
    starts_token: impl Fn(u8) -> bool,
    mut scan: impl FnMut(&mut T, &[u8]),
) {
    let mut start = 0;
    let mut from = 0;
    while from < bytes.len() {
        let tail = &bytes[from..];
        let quote = delimiter(scanner);
        let Some(i) = quote.map_or_else(|| memchr2(b'"', b'\'', tail), |q| memchr(q, tail)) else {
            break;
        };
        let at = from + i;
        if quote.is_none()
            && (at == start || starts_token(bytes[at - 1]))
            && let Some(end) = plain_quote_end(bytes, at)
        {
            from = end;
        } else {
            let line = candidate_line(bytes, start, at);
            start = line.end;
            from = start;
            scan(scanner, &bytes[line]);
        }
    }
}

pub(super) fn host_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

pub(super) fn field_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

pub(super) fn word_end(bytes: &[u8], delimiter: impl Fn(u8) -> bool) -> usize {
    bytes
        .iter()
        .position(|&b| delimiter(b))
        .unwrap_or(bytes.len())
}

pub(super) fn numbered(word: &[u8], prefix: &[u8]) -> bool {
    word.strip_prefix(prefix)
        .is_some_and(|tail| !tail.is_empty() && tail.iter().all(u8::is_ascii_digit))
}

/// Use the field names from highlighting spec 6 and issue 08, with common spellings.
pub(super) fn field_style(field: &[u8]) -> Option<Class> {
    match field {
        b"description" | b"remark" | b"alias" | b"comment" => Some(Class::String),
        b"password"
        | b"passwd"
        | b"secret"
        | b"key"
        | b"community"
        | b"psksecret"
        | b"auth-key"
        | b"authentication-key"
        | b"private-key" => Some(Class::Secret),
        _ if field.ends_with(b"-password") || field.ends_with(b"-secret") => Some(Class::Secret),
        _ => None,
    }
}

pub(super) fn value(word: &[u8], interface: impl FnOnce(&[u8]) -> bool) -> Option<Class> {
    let &first = word.first()?;
    if interface(word) {
        return Some(Class::Interface);
    }
    if first.is_ascii_hexdigit() || first == b':' {
        if tokens::mac(word) {
            return Some(Class::Mac);
        }
        if (first == b':' || memchr::memchr2(b'.', b':', word).is_some()) && tokens::address(word) {
            return Some(Class::Address);
        }
    }
    if matches!(first, b'0'..=b'9' | b'+' | b'-' | b'.')
        && (tokens::number(word) || number_range(word))
    {
        return Some(Class::Number);
    }
    if matches!(word, b"true" | b"false" | b"null") {
        return Some(Class::Literal);
    }
    tokens::status(word)
}

fn number_range(word: &[u8]) -> bool {
    let digits = |part: &[u8]| !part.is_empty() && part.iter().all(u8::is_ascii_digit);
    let Some(at) = memchr::memchr(b'-', word) else {
        return false;
    };
    digits(&word[..at]) && digits(&word[at + 1..])
}

#[cfg(test)]
mod tests {
    use super::super::{fortios, routeros, sros};

    #[test]
    fn other_family_samples_do_not_reach_the_appliance_threshold() {
        let samples: &[(&str, &[u8])] = &[
            ("IOS-like", b"!\nhostname Example\ninterface GigabitEthernet0/0\n shutdown\n"),
            ("IOS-like", b"feature ospf\ninterface Ethernet1/1\n no shutdown\n"),
            ("IOS-like", b"RP/0/RP0/CPU0:Example#show running-config\nhostname Example\n"),
            ("IOS-like", b"! device: Example\ninterface Ethernet1\n description Core\n"),
            ("VRP-like", b"#\nsysname Example\n#\ninterface GigabitEthernet0/0/1\n undo shutdown\n"),
            ("VRP-like", b"version 7.1.070\nsysname Example\n#\ninterface Route-Aggregation 1\n"),
            ("Junos", b"system {\n host-name Example;\n}\ninterfaces {\n ge-0/0/0 {\n }\n}\n"),
            ("Junos", b"edit interfaces\nset ge-0/0/0 description Core\nset ge-0/0/1 mtu 1500\n"),
            ("RouterOS", b"# Example export by RouterOS\n/ip address\nadd address=192.0.2.1/24 interface=ether1\n"),
            ("FortiOS", b"config system interface\n edit port1\n  set description Core\n next\nend\n"),
            ("SR OS", b"configure\n port 1/1/c1/1\n  no shutdown\n exit\nexit all\n"),
            ("SR OS", b"[gl:/configure port]\nA:example@node# info\nport {\n 1/1/c1/1 {\n  admin-state enable\n }\n}\n"),
            ("Markdown", b"# Router notes\n\n- Review port status\n- Check [/](/) at the root\n"),
            ("Plain text", b"INFO wait for example\nERROR retry 192.0.2.1\n"),
            ("Structured", b"{\n \"host\": \"example\",\n \"port\": 443\n}\n"),
            ("Structured", b"{\"event\":\"start\"}\n{\"event\":\"end\"}\n"),
            ("Structured", b"# Router inventory\nsystem:\n  name: example\n"),
            ("Structured", b"[system]\nname = \"example\"\n"),
            ("Structured", b"<system>\n  <name>example</name>\n</system>\n"),
        ];
        for &(name, sample) in samples {
            for family in [&routeros::FAMILY, &fortios::FAMILY, &sros::FAMILY] {
                if family.name == name {
                    continue;
                }
                let score: usize = family
                    .markers
                    .iter()
                    .map(|marker| {
                        let count = sample
                            .split(|&b| b == b'\n')
                            .filter(|line| (marker.test)(line.trim_ascii()))
                            .take(2)
                            .count();
                        count * usize::from(marker.weight)
                    })
                    .sum();
                assert!(
                    score < 4,
                    "{name} sample qualified as {} ({score}): {sample:?}",
                    family.name
                );
            }
        }
    }
}
