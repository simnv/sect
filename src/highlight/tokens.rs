//! Byte checks for individual tokens. The caller finds the token boundaries.

use std::net::{Ipv4Addr, Ipv6Addr};

use super::Class;

/// Check an IPv4 or IPv6 address, with an optional prefix length.
pub(super) fn address(token: &[u8]) -> bool {
    if token.len() > 49 {
        return false;
    }
    let (host, prefix) = memchr::memchr(b'/', token)
        .map_or((token, None), |at| (&token[..at], Some(&token[at + 1..])));
    let Ok(host) = str::from_utf8(host) else {
        return false;
    };
    let (valid, max_prefix) = if host.as_bytes().contains(&b':') {
        (host.parse::<Ipv6Addr>().is_ok(), 128)
    } else {
        (host.parse::<Ipv4Addr>().is_ok(), 32)
    };
    valid
        && prefix.is_none_or(|prefix| {
            !prefix.is_empty()
                && prefix.len() <= 3
                && prefix.iter().all(u8::is_ascii_digit)
                && decimal(prefix) <= max_prefix
        })
}

/// Check a colon or dash MAC address, a Cisco dotted MAC address
/// (`0000.5e00.5301`) or a Huawei and H3C dashed MAC address
/// (`0000-5e00-5301`).
pub(super) fn mac(token: &[u8]) -> bool {
    let (group, sep) = match token {
        [_, _, sep @ (b':' | b'-'), ..] if token.len() == 17 => (2, *sep),
        [_, _, _, _, sep @ (b'.' | b'-'), ..] if token.len() == 14 => (4, *sep),
        _ => return false,
    };
    token.iter().enumerate().all(|(i, b)| {
        if i % (group + 1) == group {
            *b == sep
        } else {
            b.is_ascii_hexdigit()
        }
    })
}

/// Check a signed or unsigned number with an optional unit.
pub(super) fn number(token: &[u8]) -> bool {
    let mut at = usize::from(matches!(token.first(), Some(b'+' | b'-')));
    let integer = at + digits(&token[at..]);
    let fraction = if token.get(integer) == Some(&b'.') {
        integer + 1 + digits(&token[integer + 1..])
    } else {
        integer
    };
    if integer == at && fraction <= integer + 1 {
        return false;
    }
    at = fraction;
    if matches!(token.get(at), Some(b'e' | b'E')) {
        let exponent = at + 1 + usize::from(matches!(token.get(at + 1), Some(b'-' | b'+')));
        let count = digits(&token[exponent..]);
        if count != 0 {
            at = exponent + count;
        }
    }
    let unit = &token[at..];
    if matches!(
        unit,
        b"" | b"%"
            | b"ns"
            | b"us"
            | b"ms"
            | b"s"
            | b"m"
            | b"h"
            | b"d"
            | b"min"
            | b"B"
            | b"b"
            | b"bps"
            | b"Bps"
            | b"Hz"
            | b"pps"
            | b"dB"
            | b"dBm"
            | b"V"
            | b"W"
            | b"A"
    ) {
        return true;
    }
    matches!(
        unit,
        [b'k' | b'K' | b'M' | b'G' | b'T' | b'P', tail @ ..]
            if matches!(tail, b"" | b"b" | b"B" | b"bps" | b"Bps" | b"Hz" | b"pps" | b"iB")
    )
}

/// Get the class of a complete status word.
pub(super) fn status(word: &[u8]) -> Option<Class> {
    match word.len() {
        2 if eq(word, b"UP") || eq(word, b"OK") => Some(Class::StateUp),
        4 if eq(word, b"DOWN") || eq(word, b"FAIL") => Some(Class::StateDown),
        6 if eq(word, b"ACTIVE") => Some(Class::StateUp),
        6 if eq(word, b"FAILED") => Some(Class::StateDown),
        7 if eq(word, b"ENABLED") => Some(Class::StateUp),
        8 if eq(word, b"DISABLED") || eq(word, b"INACTIVE") || eq(word, b"SHUTDOWN") => {
            Some(Class::StateDown)
        }
        _ => None,
    }
}

/// Get the length of a string that starts with a quote and ends on the same line.
pub(super) fn quoted(bytes: &[u8], quote: u8) -> Option<usize> {
    quote_end(bytes.get(1..)?, quote).map(|end| end + 1)
}

/// Get the offset after the closing quote. Start after the opening quote.
pub(super) fn quote_end(bytes: &[u8], quote: u8) -> Option<usize> {
    let mut at = 0;
    while let Some(tail) = bytes.get(at..) {
        let next = memchr::memchr2(quote, b'\\', tail);
        #[cfg(test)]
        QUOTE_BYTES.with(|n| n.set(n.get() + next.map_or(tail.len(), |i| i + 1)));
        at += next?;
        if bytes[at] == quote {
            return Some(at + 1);
        }
        at += 2;
    }
    None
}

#[cfg(test)]
thread_local! {
    pub(super) static QUOTE_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[inline]
pub(super) fn digits(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|b| b.is_ascii_digit()).count()
}

/// Convert at most four ASCII digits.
pub(super) fn decimal(digits: &[u8]) -> u16 {
    digits.iter().fold(0, |n, &b| n * 10 + u16::from(b - b'0'))
}

#[inline]
fn eq(word: &[u8], name: &[u8]) -> bool {
    word.eq_ignore_ascii_case(name)
}
