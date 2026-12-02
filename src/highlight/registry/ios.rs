//! Highlight the config and terminal output of the IOS-like family.

use memchr::{memchr, memchr2, memmem};

use super::{Candidates, Family, Highlighter, Marker, Span, Syntax, Variant, candidate_line};
use crate::{
    highlight::{Class, tokens},
    lines::content,
};

pub(super) const FAMILY: Family = Family {
    name: "IOS-like",
    variants: &[
        Variant::new("ios", &["cisco"]),
        Variant::new("iosxe", &[]),
        Variant::new("nxos", &[]),
        Variant::new("iosxr", &[]),
        Variant::new("eos", &["arista"]),
    ],
    // The feature spec (5.2) and issue 05 give the family and variant markers.
    markers: &[
        Marker::new(|line| line == b"!", 1),
        Marker::new(
            |line| {
                argument(line, b"hostname")
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
            },
            2,
        ),
        // VRP also uses this interface name. Keep its weight below the threshold.
        Marker::new(
            |line| argument(line, b"interface").starts_with(b"GigabitEthernet"),
            2,
        ),
        Marker::new(show_prompt, 4),
        Marker::variant(
            |line| {
                argument(line, b"feature")
                    .first()
                    .is_some_and(u8::is_ascii_alphabetic)
            },
            4,
            "nxos",
        ),
        Marker::variant(|line| line == b"!Command: show running-config", 4, "nxos"),
        Marker::variant(
            |line| {
                line.starts_with(b"!! IOS XR Configuration")
                    || line.starts_with(b"RP/0/") && prompt_end(line, true).is_some()
            },
            4,
            "iosxr",
        ),
        Marker::variant(|line| line.starts_with(b"! device:"), 4, "eos"),
        Marker::variant(|line| line.starts_with(b"management api "), 4, "eos"),
        Marker::variant(iosxe_marker, 4, "iosxe"),
    ],
    make: |syntax| {
        Box::new(Ios {
            syntax,
            context: Context::Command,
        })
    },
};

fn show_prompt(line: &[u8]) -> bool {
    let Some(end) = prompt_end(line, false) else {
        return false;
    };
    (line[end - 1] == b'#' && line.starts_with(b"Router"))
        || matches!(word(trim_start(&line[end..])), b"sh" | b"show")
}

fn iosxe_marker(line: &[u8]) -> bool {
    if line.starts_with(b"Cisco IOS XE Software") || line.starts_with(b"! IOS XE") {
        return true;
    }
    let version = argument(line, b"version");
    (version.starts_with(b"16.") || version.starts_with(b"17."))
        && version.get(3).is_some_and(u8::is_ascii_digit)
}

fn argument<'a>(line: &'a [u8], command: &[u8]) -> &'a [u8] {
    match line.strip_prefix(command) {
        Some([b' ' | b'\t', rest @ ..]) => trim_start(rest),
        _ => b"",
    }
}

#[derive(Clone, Copy)]
enum Context {
    Command,
    Banner(Delimiter),
    Certificate,
    Quote(u8, Class),
}

#[derive(Clone, Copy)]
struct Delimiter {
    bytes: [u8; 2],
    len: usize,
}

impl Delimiter {
    fn new(line: &[u8]) -> Self {
        // Device output can show a control character as ^ and one letter.
        match line {
            [b'^', next @ (b'@'..=b'_' | b'?'), ..] => Self {
                bytes: [b'^', *next],
                len: 2,
            },
            [first, ..] => Self {
                bytes: [*first, 0],
                len: 1,
            },
            [] => unreachable!("a banner has a delimiter"),
        }
    }

    fn end(self, line: &[u8]) -> Option<usize> {
        let start = if self.len == 1 {
            memchr(self.bytes[0], line)
        } else {
            memmem::find(line, &self.bytes)
        };
        start.map(|start| start + self.len)
    }
}

struct Ios {
    syntax: Syntax,
    context: Context,
}

type Spans<'a> = Option<&'a mut Vec<Span>>;

fn push(spans: &mut Spans<'_>, start: usize, end: usize, class: Class) {
    if start < end
        && let Some(spans) = spans
    {
        spans.push(Span::new(start, end, class));
    }
}

impl Highlighter for Ios {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.scan(content(line), Some(spans));
    }

    fn skip(&mut self, bytes: &[u8]) {
        let mut commands = Candidates::new(bytes, [
            |tail| memchr2(b'"', b'\'', tail),
            |tail| memmem::find(tail, b"banner"),
            |tail| memmem::find(tail, b"certificate"),
        ]);
        let mut start = 0;
        while start < bytes.len() {
            #[cfg(test)]
            PROBES.with(|count| count.set(count.get() + 1));
            let tail = &bytes[start..];
            let candidate = match self.context {
                Context::Command => commands.seek(start),
                Context::Banner(delimiter) => delimiter.end(tail).map(|i| start + i - delimiter.len),
                Context::Certificate => memmem::find(tail, b"quit").map(|i| start + i),
                Context::Quote(quote, _) => memchr(quote, tail).map(|i| start + i),
            };
            let Some(at) = candidate else { break };
            let line = candidate_line(bytes, start, at);
            start = line.end;
            self.scan(content(&bytes[line]), None);
        }
    }
}

impl Ios {
    fn scan(&mut self, line: &[u8], mut spans: Spans<'_>) {
        #[cfg(test)]
        SCANS.with(|count| count.set(count.get() + 1));
        match self.context {
            Context::Command => {}
            Context::Banner(delimiter) => {
                self.banner(line, 0, delimiter, &mut spans);
                return;
            }
            Context::Certificate => {
                let rest = trim_start(line);
                let start = line.len() - rest.len();
                if rest.trim_ascii_end() == b"quit" {
                    self.context = Context::Command;
                    push(&mut spans, start, start + 4, Class::Keyword);
                } else {
                    push(&mut spans, start, line.len(), Class::String);
                }
                return;
            }
            Context::Quote(quote, class) => {
                let Some(end) = tokens::quote_end(line, quote) else {
                    push(&mut spans, 0, line.len(), class);
                    return;
                };
                push(&mut spans, 0, end, class);
                self.context = Context::Command;
                self.values(line, trim_start(&line[end..]), b"", &mut spans);
                return;
            }
        }

        let mut rest = trim_start(line);
        let mut top = line.len() == rest.len();
        let xr = self.syntax.name() == "iosxr";
        let start = line.len() - rest.len();
        if rest.starts_with(b"!") || (xr && rest.starts_with(b"#")) {
            push(&mut spans, start, line.len(), Class::Comment);
            return;
        }
        if let Some(len) = prompt_end(rest, xr) {
            push(&mut spans, start, start + len, Class::Prompt);
            rest = trim_start(&rest[len..]);
            top = false;
        }
        let mut command = word(rest);
        if command.is_empty() {
            return;
        }
        // The command word and 'no' follow pygments-ios (ISC).
        // https://github.com/vincentbernat/pygments-ios/blob/master/ios/lexer.py
        let negated = command == b"no";
        if negated {
            let at = line.len() - rest.len();
            push(&mut spans, at, at + command.len(), Class::Negation);
            rest = trim_start(&rest[command.len()..]);
            command = word(rest);
        }
        let at = line.len() - rest.len();
        let args = trim_start(&rest[command.len()..]);
        let head = if negated && command == b"shutdown" {
            Some(Class::StateUp)
        } else if top && !negated && section(self.syntax, command, args) {
            Some(Class::Section)
        } else if spans.is_some() {
            value_class(command).or_else(|| {
                (command.first().is_some_and(u8::is_ascii_alphabetic)
                    && command
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
                .then_some(Class::Keyword)
            })
        } else {
            None
        };
        if let Some(class) = head {
            push(&mut spans, at, at + command.len(), class);
        }

        match command {
            b"description" | b"remark" | b"alias" => {
                push(
                    &mut spans,
                    line.len() - args.len(),
                    line.len(),
                    Class::String,
                );
            }
            b"banner" if !negated => {
                let delimiter = trim_start(&args[word(args).len()..]);
                if !delimiter.is_empty() {
                    let start = line.len() - delimiter.len();
                    let delimiter = Delimiter::new(delimiter);
                    self.banner(line, start, delimiter, &mut spans);
                }
            }
            b"certificate" if !negated && certificate_header(args) => {
                self.values(line, args, command, &mut spans);
                self.context = Context::Certificate;
            }
            _ => {
                // A quote can start at the start of the line.
                let rest = if matches!(command.first(), Some(b'"' | b'\'')) {
                    rest
                } else {
                    args
                };
                self.values(line, rest, command, &mut spans);
            }
        }
    }

    fn banner(&mut self, line: &[u8], at: usize, delimiter: Delimiter, spans: &mut Spans<'_>) {
        let start = at
            + if matches!(self.context, Context::Banner(_)) {
                0
            } else {
                delimiter.len
            };
        if let Some(end) = delimiter.end(&line[start..]) {
            self.context = Context::Command;
            push(spans, at, start + end, Class::String);
        } else {
            self.context = Context::Banner(delimiter);
            push(spans, at, line.len(), Class::String);
        }
    }

    fn values(&mut self, line: &[u8], mut rest: &[u8], command: &[u8], spans: &mut Spans<'_>) {
        let mut secret = secret_marker(command, b"", rest);
        while let Some(&first) = rest.first() {
            let at = line.len() - rest.len();
            if matches!(first, b'"' | b'\'') {
                let class = if secret != Secret::None {
                    Class::Secret
                } else {
                    Class::String
                };
                let Some(end) = tokens::quoted(rest, first) else {
                    self.context = Context::Quote(first, class);
                    push(spans, at, line.len(), class);
                    return;
                };
                push(spans, at, at + end, class);
                secret = Secret::None;
                rest = trim_start(&rest[end..]);
                continue;
            }

            let token = word(rest);
            let end = at + token.len();
            rest = trim_start(&rest[token.len()..]);
            if (command == b"access-list" || command.first().is_some_and(u8::is_ascii_digit))
                && token == b"remark"
                && secret == Secret::None
            {
                push(spans, line.len() - rest.len(), line.len(), Class::String);
                return;
            }

            let class = match secret {
                Secret::Encoded if matches!(token, [b'0'..=b'9']) && !rest.is_empty() => {
                    secret = Secret::Value;
                    Some(Class::Number)
                }
                Secret::Encoded | Secret::Value => {
                    secret = Secret::None;
                    Some(Class::Secret)
                }
                Secret::None => {
                    secret = secret_marker(token, command, rest);
                    if spans.is_some() {
                        value_class(token)
                    } else {
                        None
                    }
                }
            };
            if let Some(class) = class {
                push(spans, at, end, class);
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[test]
fn skip_does_not_scan_lines_without_context_markers() {
    let mut ios = Syntax::parse("ios").unwrap().highlighter();
    let lines = b"interface GigabitEthernet1/0\n description backbone\n no shutdown\n!\n".repeat(4_096);
    SCANS.with(|count| count.set(0));
    ios.skip(&lines);
    assert_eq!(SCANS.with(std::cell::Cell::get), 0);
}

#[cfg(test)]
#[test]
fn skip_probes_a_sparse_chunk_without_visiting_its_ordinary_lines() {
    let mut ios = Syntax::parse("ios").unwrap().highlighter();
    let ordinary = b"interface GigabitEthernet1/0\n no shutdown\n".repeat(4_096);
    let bytes = [
        b"! false banner and certificate markers\r\n".as_slice(),
        &ordinary,
        b"banner motd ^C",
    ]
    .concat();
    PROBES.with(|count| count.set(0));
    SCANS.with(|count| count.set(0));
    ios.skip(&bytes);
    assert_eq!(SCANS.with(std::cell::Cell::get), 2);
    assert!(PROBES.with(std::cell::Cell::get) <= 16);
    let mut spans = Vec::new();
    ios.line(b"body^C\n", &mut spans);
    assert_eq!(spans, [Span::new(0, 6, Class::String)]);
}

// Use the section words from network_tech's IOS top-level command list.
// https://github.com/heyglen/network_tech/blob/master/cisco-ios.sublime-syntax
// Copyright 2017 Glen Harmon. Adapt the list to section headers.
// Issue 05 gives the additional variant words.
fn section(syntax: Syntax, command: &[u8], args: &[u8]) -> bool {
    match command {
        b"interface" | b"router" | b"class-map" | b"policy-map" | b"route-map"
        | b"control-plane" | b"object-group" | b"line" | b"vrf" | b"vlan" => true,
        b"ip" => matches!(word(args), b"access-list" | b"vrf"),
        b"ipv4" | b"ipv6" => word(args) == b"access-list",
        b"crypto" => argument(args, b"pki").starts_with(b"certificate chain "),
        b"management" => syntax.name() == "eos" && word(args) == b"api",
        _ => false,
    }
}

fn certificate_header(args: &[u8]) -> bool {
    let first = word(args);
    matches!(first, b"ca" | b"self-signed")
        || (!first.is_empty() && first.iter().all(u8::is_ascii_hexdigit))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Secret {
    None,
    Encoded,
    Value,
}

fn secret_marker(token: &[u8], command: &[u8], args: &[u8]) -> Secret {
    match token {
        b"password" | b"secret" => Secret::Encoded,
        b"key" if word(args) != b"chain" => Secret::Encoded,
        b"community" if command == b"snmp-server" => Secret::Value,
        _ => Secret::None,
    }
}

#[inline]
fn is_space(byte: &u8) -> bool {
    matches!(*byte, b' ' | b'\t')
}

#[inline]
fn trim_start(bytes: &[u8]) -> &[u8] {
    &bytes[bytes.iter().take_while(|b| is_space(b)).count()..]
}

#[inline]
fn word(line: &[u8]) -> &[u8] {
    &line[..line.iter().position(is_space).unwrap_or(line.len())]
}

fn prompt_end(line: &[u8], xr: bool) -> Option<usize> {
    let host = if xr && line.starts_with(b"RP/0/") {
        5 + line[5..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'/')
            .count()
    } else {
        0
    };
    let host = if host != 0 && line.get(host) == Some(&b':') {
        host + 1
    } else {
        host
    };
    if !line.get(host)?.is_ascii_alphanumeric() {
        return None;
    }
    let mut at = host
        + line[host..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            .count();
    if line.get(at) == Some(&b'(') {
        at += 1;
        at += line[at..]
            .iter()
            .position(|b| !b.is_ascii_alphanumeric() && !matches!(b, b'-' | b'_'))?;
        if line[at] != b')' {
            return None;
        }
        at += 1;
    }
    matches!(line.get(at), Some(b'#' | b'>')).then_some(at + 1)
}

fn value_class(token: &[u8]) -> Option<Class> {
    let &first = token.first()?;
    if first.is_ascii_hexdigit() && tokens::mac(token) {
        return Some(Class::Mac);
    }
    if token.len() <= 49
        && (first == b':' || first.is_ascii_hexdigit())
        && (token.contains(&b'.') || token.contains(&b':'))
        && tokens::address(token)
    {
        return Some(Class::Address);
    }
    if first.is_ascii_alphabetic()
        && token.last().is_some_and(u8::is_ascii_digit)
        && interface(token)
    {
        return Some(Class::Interface);
    }
    if matches!(first, b'0'..=b'9' | b'-' | b'+' | b'.')
        && (tokens::number(token) || vlan_list(token))
    {
        return Some(Class::Number);
    }
    tokens::status(token)
}

// Issue 05 and Cisco.sublime-syntax's interface_type list give these names.
// https://github.com/mburknoe/CiscoSyntax-Badwifi-Sublime-syntax (MIT)
fn interface(token: &[u8]) -> bool {
    const PREFIX_LIMIT: usize = b"TwentyFiveGigabitEthernet".len();
    let Some(n) = token
        .iter()
        .take(PREFIX_LIMIT + 1)
        .position(u8::is_ascii_digit)
    else {
        return false;
    };
    let mut prefix = [0; PREFIX_LIMIT];
    prefix[..n].copy_from_slice(&token[..n]);
    prefix[..n].make_ascii_lowercase();
    matches!(
        &prefix[..n],
        b"et"
            | b"eth"
            | b"ethernet"
            | b"fa"
            | b"fastethernet"
            | b"gi"
            | b"gigabitethernet"
            | b"te"
            | b"tengigabitethernet"
            | b"tengige"
            | b"twentyfivegige"
            | b"twentyfivegigabitethernet"
            | b"fo"
            | b"fortygige"
            | b"fortygigabitethernet"
            | b"hu"
            | b"hundredgige"
            | b"hundredgigabitethernet"
            | b"po"
            | b"port-channel"
            | b"portchannel"
            | b"vl"
            | b"vlan"
            | b"lo"
            | b"loopback"
            | b"tu"
            | b"tunnel"
            | b"se"
            | b"serial"
            | b"mg"
            | b"mgmt"
            | b"mgmteth"
            | b"ma"
            | b"management"
            | b"be"
            | b"bundle-ether"
    ) && path_number(&token[n..])
}

fn path_number(mut suffix: &[u8]) -> bool {
    loop {
        let n = tokens::digits(suffix);
        match &suffix[n..] {
            _ if n == 0 => return false,
            [] => return true,
            [b'.' | b':', tail @ ..] => suffix = tail,
            [b'/', tail @ ..] => {
                // IOS XR can put the processor slot in a management interface name.
                suffix = [b"RP".as_slice(), b"RSP", b"CPU"]
                    .iter()
                    .find_map(|p| {
                        tail.get(..p.len())?
                            .eq_ignore_ascii_case(p)
                            .then(|| &tail[p.len()..])
                    })
                    .unwrap_or(tail);
            }
            _ => return false,
        }
    }
}

fn vlan_list(token: &[u8]) -> bool {
    let mut rest = token;
    loop {
        let start = tokens::digits(rest);
        if start == 0 {
            return false;
        }
        rest = &rest[start..];
        if let [b'-', tail @ ..] = rest {
            let end = tokens::digits(tail);
            if end == 0 {
                return false;
            }
            rest = &tail[end..];
        }
        match rest {
            [] => return true,
            [b',', tail @ ..] => rest = tail,
            _ => return false,
        }
    }
}
