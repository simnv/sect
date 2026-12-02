//! The VRP-like family: Huawei VRP and H3C Comware (spec 7.1).
//!
//! Source of all keyword lists in this file: written for `sect` from the
//! public command references of Huawei VRP and H3C Comware (command names,
//! interface type names and secret modes only). No grammar file or keyword
//! list from a third party was copied, because no grammar with a usable
//! licence exists (issue 06, research section 2).
//!
//! A line is a comment (`#`, `!`), a prompt and an optional command, or a
//! command. The first word of a command is a keyword. At column 0 it opens a
//! view, so it is a section. Two contexts cross lines: the text of a `header`
//! banner (until its delimiter) and a `public-key-code begin` block (until
//! `public-key-code end`).

use super::{Candidates, Family, Highlighter, Marker, Span, Syntax, Variant, candidate_line};
use crate::{
    highlight::{Class, tokens},
    lines::content,
};

pub(super) const FAMILY: Family = Family {
    name: "VRP-like",
    variants: &[Variant::new("vrp", &["huawei"]), Variant::new("comware", &["h3c"])],
    markers: &[
        Marker::new(|line| line == b"#", 1),
        Marker::new(|line| line.starts_with(b"sysname "), 3),
        Marker::new(|line| line.starts_with(b"undo "), 2),
        Marker::new(|line| line == b"return", 2),
        Marker::new(|line| starts_with_any(line, COMMON_MARKERS), 2),
        Marker::new(prompt_marker, 3),
        Marker::variant(|line| line.starts_with(b"[~") || line.starts_with(b"[*"), 2, "vrp"),
        Marker::variant(|line| starts_with_any(after_prompt(line), VRP_MARKERS), 3, "vrp"),
        Marker::variant(|line| view(line, VRP_VIEWS), 3, "vrp"),
        Marker::variant(|line| starts_with_any(after_prompt(line), COMWARE_MARKERS), 4, "comware"),
        Marker::variant(|line| view(line, COMWARE_VIEWS), 3, "comware"),
    ],
    make,
};

/// Global commands that only the VRP-like family uses.
const COMMON_MARKERS: &[&[u8]] = &[
    b"snmp-agent ",
    b"info-center ",
    b"user-interface ",
    b"ip route-static ",
    b"local-user ",
];

const VRP_MARKERS: &[&[u8]] = &[
    b"!Software Version V",
    b"vlan batch ",
    b"port trunk allow-pass ",
    b"port hybrid ",
    b"authentication-scheme ",
];

const COMWARE_MARKERS: &[&[u8]] = &[
    b"Comware Software",
    b"version 7.1.",
    b"version 5.20",
    b"port link-mode ",
    b"port trunk permit ",
    b"irf-port ",
    b"authorization-attribute user-role ",
];

/// Interface types in an `interface` line that only one variant uses.
const VRP_VIEWS: &[&[u8]] = &[b"Vlanif", b"Eth-Trunk", b"XGigabitEthernet", b"100GE", b"MEth"];

const COMWARE_VIEWS: &[&[u8]] = &[
    b"Vlan-interface",
    b"Bridge-Aggregation",
    b"Route-Aggregation",
    b"Ten-GigabitEthernet",
    b"M-GigabitEthernet",
];

fn starts_with_any(line: &[u8], prefixes: &[&[u8]]) -> bool {
    prefixes.iter().any(|p| line.starts_with(p))
}

/// A prompt and a common command: `<HUAWEI>display ...`, `[H3C]quit`.
/// Other formats have `<tag>` and `[section]` lines without these words.
fn prompt_marker(line: &[u8]) -> bool {
    let Some(len) = prompt_len(line) else {
        return false;
    };
    let command = &line[len..];
    let user_view = line[0] == b'<';
    if user_view {
        // An HTML or XML line closes its tag: `<p>display</p>`.
        !command.contains(&b'<') && starts_with_any(command, &[b"display ", b"system-view"])
    } else {
        starts_with_any(command, PROMPT_COMMANDS)
    }
}

const PROMPT_COMMANDS: &[&[u8]] = &[
    b"display ",
    b"interface ",
    b"undo ",
    b"quit",
    b"return",
    b"commit",
    b"sysname ",
];

/// The command after a prompt, or the full line if it has no prompt.
fn after_prompt(line: &[u8]) -> &[u8] {
    prompt_len(line).map_or(line, |n| &line[n..])
}

/// An `interface` command for one of the interface types.
fn view(line: &[u8], types: &[&[u8]]) -> bool {
    after_prompt(line)
        .strip_prefix(b"interface ")
        .is_some_and(|name| starts_with_any(name, types))
}

/// The keyword sets of one variant.
struct Keywords {
    /// Interface type names and their short forms.
    interfaces: &'static [&'static [u8]],
    /// Words after which the next word is a secret.
    secret_modes: &'static [&'static [u8]],
    /// The words after `header` that start a banner text.
    banners: &'static [&'static [u8]],
    /// VRP writes `header login information TEXT`.
    banner_information: bool,
}

/// Huawei VRP interface types (`display interface brief` uses the short ones).
const VRP: Keywords = Keywords {
    interfaces: &[
        b"GigabitEthernet",
        b"XGigabitEthernet",
        b"Ethernet",
        b"FastEthernet",
        b"MultiGE",
        b"GE",
        b"XGE",
        b"10GE",
        b"25GE",
        b"40GE",
        b"50GE",
        b"100GE",
        b"200GE",
        b"400GE",
        b"Eth-Trunk",
        b"Ip-Trunk",
        b"Vlanif",
        b"Vbdif",
        b"LoopBack",
        b"NULL",
        b"Tunnel",
        b"MEth",
        b"Serial",
        b"Pos",
        b"Dialer",
        b"Cellular",
        b"Virtual-Template",
        b"Virtual-Ethernet",
        b"Global-VE",
        b"Mp-group",
        b"Nve",
        b"Wlan-Radio",
        b"Bridge-if",
    ],
    secret_modes: &[b"cipher", b"irreversible-cipher", b"simple", b"plain"],
    banners: &[b"login", b"shell"],
    banner_information: true,
};

/// H3C Comware interface types and their short forms.
const COMWARE: Keywords = Keywords {
    interfaces: &[
        b"GigabitEthernet",
        b"Ten-GigabitEthernet",
        b"TwentyFiveGigE",
        b"FortyGigE",
        b"HundredGigE",
        b"M-GigabitEthernet",
        b"Ethernet",
        b"GE",
        b"XGE",
        b"WGE",
        b"FGE",
        b"HGE",
        b"MGE",
        b"M-GE",
        b"Bridge-Aggregation",
        b"BAGG",
        b"Route-Aggregation",
        b"RAGG",
        b"Vlan-interface",
        b"Vlan-int",
        b"Vlan",
        b"Vsi-interface",
        b"LoopBack",
        b"Loop",
        b"InLoopBack",
        b"NULL",
        b"Tunnel",
        b"Tun",
        b"Register-Tunnel",
        b"Serial",
        b"Dialer",
        b"Cellular",
        b"Virtual-Template",
        b"WLAN-Radio",
    ],
    secret_modes: &[b"cipher", b"simple", b"hash", b"plain"],
    banners: &[b"incoming", b"legal", b"login", b"motd", b"shell"],
    banner_information: false,
};

/// Words that can come before a secret. The value is a secret only if it is
/// the last word of the line, or if a secret mode comes before it.
const SECRET_KEYS: &[&[u8]] = &[
    b"password",
    b"community",
    b"key",
    b"shared-key",
    b"pre-shared-key",
    b"authentication-key",
];

/// Words after which `cipher` names an algorithm list, not a secret mode.
const ALGORITHM_KEYS: &[&[u8]] = &[b"algorithm", b"server", b"client"];

fn make(syntax: Syntax) -> Box<dyn Highlighter> {
    let keywords = if syntax.name() == "comware" {
        &COMWARE
    } else {
        &VRP
    };
    Box::new(Vrp {
        keywords,
        context: Context::Config,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    Config,
    /// Inside a banner text that ends at this byte.
    Banner(u8),
    /// Inside a `public-key-code begin` block.
    KeyBlock,
}

struct Vrp {
    keywords: &'static Keywords,
    context: Context,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    None,
    /// A secret key: the next word is a secret if it is the last word.
    Key,
    /// A secret mode: the next word is a secret.
    Mode,
}

impl Highlighter for Vrp {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        let line = content(line);
        match self.context {
            Context::Banner(delimiter) => {
                let end = banner_end(line, delimiter);
                push(spans, 0, end.unwrap_or(line.len()), Class::String);
                if end.is_some() {
                    self.context = Context::Config;
                }
                return;
            }
            Context::KeyBlock => {
                let start = indent(line);
                if !key_end(&line[start..]) {
                    push(spans, start, line.len(), Class::String);
                    return;
                }
                self.context = Context::Config;
            }
            Context::Config => {}
        }
        let start = indent(line);
        if matches!(line.get(start), Some(b'#' | b'!')) {
            push(spans, start, line.len(), Class::Comment);
            return;
        }
        let mut at = start;
        let mut top = start == 0;
        if start == 0
            && let Some(len) = prompt_len(line)
        {
            spans.push(Span::new(0, len, Class::Prompt));
            at = len;
            top = false;
        }
        self.command(line, at, top, spans);
    }

    fn skip(&mut self, bytes: &[u8]) {
        use memchr::memmem::find;
        let mut commands = Candidates::new(bytes, [
            |tail| find(tail, b"ead"),
            |tail| find(tail, b"y-co"),
        ]);
        let mut start = 0;
        while start < bytes.len() {
            let tail = &bytes[start..];
            let candidate = match self.context {
                Context::Config => commands.seek(start),
                Context::KeyBlock => find(tail, b"public-key-code").map(|i| start + i),
                Context::Banner(delimiter) => memchr::memchr(delimiter, tail).map(|i| start + i),
            };
            let Some(at) = candidate else { break };
            let line = candidate_line(bytes, start, at);
            start = line.end;
            let line = content(&bytes[line]);
            match self.context {
                Context::Banner(delimiter) => {
                    if banner_end(line, delimiter).is_some() {
                        self.context = Context::Config;
                    }
                }
                Context::KeyBlock => {
                    if key_end(&line[indent(line)..]) {
                        self.context = Context::Config;
                    }
                }
                Context::Config => {
                    if let Some(at) = command_start(line) {
                        self.open(line, at);
                    }
                }
            }
        }
    }
}

impl Vrp {
    /// Find a context that the command at `at` opens. Return the start of a
    /// banner text, if there is one. `line` and `skip` use this function.
    fn open(&mut self, line: &[u8], at: usize) -> Option<usize> {
        let (first, at) = word(line, at);
        if first == b"public-key-code" {
            if word(line, at).0 == b"begin" {
                self.context = Context::KeyBlock;
            }
            return None;
        }
        if first != b"header" {
            return None;
        }
        let (kind, mut at) = word(line, at);
        if !self.keywords.banners.contains(&kind) {
            return None;
        }
        if self.keywords.banner_information {
            let information;
            (information, at) = word(line, at);
            if information != b"information" {
                return None;
            }
        }
        let text = at + indent(&line[at..]);
        let &delimiter = line.get(text)?;
        if banner_end(&line[text + 1..], delimiter).is_none() {
            self.context = Context::Banner(delimiter);
        }
        Some(text)
    }

    fn command(&mut self, line: &[u8], start: usize, top: bool, spans: &mut Vec<Span>) {
        let banner = self.open(line, start);
        let mut at = start;
        let mut first = true;
        let mut negated = false;
        let mut pending = Pending::None;
        let mut previous: &[u8] = b"";
        let mut no_close = false;
        loop {
            at += indent(&line[at..]);
            if at >= line.len() {
                break;
            }
            if banner == Some(at) {
                let end = banner_end(&line[at + 1..], line[at]).map_or(line.len(), |n| at + 1 + n);
                // The text after a closed banner has no tokens.
                push(spans, at, end, Class::String);
                break;
            }
            let mut field = None;
            if pending != Pending::None {
                let (word, end) = word(line, at);
                field = Some((word, end));
                let mode = self.secret_mode(word, previous);
                let last = end + indent(&line[end..]) == line.len();
                if !mode && (pending == Pending::Mode || last) {
                    spans.push(Span::new(at, end, Class::Secret));
                    pending = Pending::None;
                    previous = word;
                    at = end;
                    continue;
                }
                if !mode && !eq(word, b"read") && !eq(word, b"write") {
                    pending = Pending::None;
                }
            }
            if line[at] == b'"' && !no_close {
                if let Some(len) = tokens::quoted(&line[at..], b'"') {
                    spans.push(Span::new(at, at + len, Class::String));
                    first = false;
                    previous = b"";
                    at += len;
                    continue;
                }
                // Do not search this line again for a closing quote.
                no_close = true;
            }
            let (word, end) = field.unwrap_or_else(|| word(line, at));
            if first {
                first = false;
                if !self.interface(word)
                    && let Some(class) = command_word(word, top, negated)
                {
                    spans.push(Span::new(at, end, class));
                    if class == Class::Negation {
                        negated = true;
                        first = true;
                    } else if eq(word, b"description") {
                        description(line, end, spans);
                        break;
                    }
                    previous = word;
                    at = end;
                    continue;
                }
            }
            if self.secret_mode(word, previous) {
                pending = Pending::Mode;
            } else if SECRET_KEYS.iter().any(|k| eq(word, k)) {
                pending = Pending::Key;
            } else if eq(word, b"description") {
                description(line, end, spans);
                break;
            }
            previous = word;
            at = self.tokens(line, at, end, spans);
        }
    }

    fn secret_mode(&self, word: &[u8], previous: &[u8]) -> bool {
        self.keywords.secret_modes.iter().any(|m| eq(word, m))
            && !(eq(word, b"cipher") && ALGORITHM_KEYS.iter().any(|k| eq(previous, k)))
    }

    /// Classify the tokens inside one word. Most words have one token.
    /// Return the end of the last token: an interface type and its number
    /// can have a space between them.
    fn tokens(&self, line: &[u8], start: usize, end: usize, spans: &mut Vec<Span>) -> usize {
        if line.get(end) == Some(&b' ') && self.interface_type(&line[start..end]) {
            let (number, number_end) = word(line, end + 1);
            if !number.is_empty()
                && number_end == end + 1 + number.len()
                && interface_number(number) == number.len()
            {
                spans.push(Span::new(start, number_end, Class::Interface));
                return number_end;
            }
        }
        let mut at = start;
        while at < end {
            if !piece_byte(line[at]) {
                at += 1;
                continue;
            }
            let mut stop = at + line[at..end].iter().take_while(|&&b| piece_byte(b)).count();
            // Trailing punctuation is not part of a token.
            while stop > at + 1 && matches!(line[stop - 1], b'.' | b':' | b'-' | b'/') {
                stop -= 1;
            }
            if let Some(class) = self.classify(&line[at..stop]) {
                spans.push(Span::new(at, stop, class));
            }
            at = stop;
            while at < end && piece_byte(line[at]) && !line[at].is_ascii_alphanumeric() {
                at += 1;
            }
        }
        end
    }

    fn classify(&self, piece: &[u8]) -> Option<Class> {
        let first = piece[0];
        if first.is_ascii_alphanumeric() && self.interface(piece) {
            return Some(Class::Interface);
        }
        if first.is_ascii_hexdigit() || first == b':' {
            if (piece.contains(&b'.') || piece.contains(&b':')) && tokens::address(piece) {
                return Some(Class::Address);
            }
            if tokens::mac(piece) {
                return Some(Class::Mac);
            }
        }
        if first.is_ascii_digit() || matches!(first, b'-' | b'+') {
            return number_or_range(piece).then_some(Class::Number);
        }
        if eq(piece, b"disable") {
            return Some(Class::Negation);
        }
        tokens::status(piece)
    }

    /// Check a complete interface name: a type, then a number.
    fn interface(&self, piece: &[u8]) -> bool {
        self.keywords.interfaces.iter().any(|name| {
            piece.len() > name.len()
                && piece[..name.len()].eq_ignore_ascii_case(name)
                && interface_number(&piece[name.len()..]) == piece.len() - name.len()
        })
    }

    /// Check a type name that can have a space before its number. Short
    /// names such as `GE` and `Vlan` are also command words, so they cannot.
    fn interface_type(&self, piece: &[u8]) -> bool {
        piece.len() >= 6 && self.keywords.interfaces.iter().any(|name| eq(piece, name))
    }
}

/// Get the class of the first word of a command, or `None` if it is not a
/// command word.
fn command_word(word: &[u8], top: bool, negated: bool) -> Option<Class> {
    if !word[0].is_ascii_alphabetic()
        || !word
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    if !negated && eq(word, b"undo") {
        return Some(Class::Negation);
    }
    if eq(word, b"shutdown") {
        return Some(if negated {
            Class::StateUp
        } else {
            Class::StateDown
        });
    }
    if top && !negated && !eq(word, b"return") {
        return Some(Class::Section);
    }
    Some(Class::Keyword)
}

/// Mark the text after `description` as a string.
fn description(line: &[u8], end: usize, spans: &mut Vec<Span>) {
    let start = end + indent(&line[end..]);
    push(spans, start, line.len(), Class::String);
}

/// Get the length of an interface number: `0/0/1`, `1/0/1.100`, `1/0/1:2`.
/// Return 0 if the bytes do not start with a number or if a word continues.
fn interface_number(bytes: &[u8]) -> usize {
    let mut at = tokens::digits(bytes);
    if at == 0 {
        return 0;
    }
    while matches!(bytes.get(at), Some(b'/' | b'.' | b':')) {
        let count = tokens::digits(&bytes[at + 1..]);
        if count == 0 {
            break;
        }
        at += 1 + count;
    }
    if bytes.get(at).is_some_and(|&b| word_byte(b)) {
        return 0;
    }
    at
}

/// A number with an optional unit, or a range of two numbers: `2-4094`.
fn number_or_range(piece: &[u8]) -> bool {
    if tokens::number(piece) {
        return true;
    }
    let low = tokens::digits(piece);
    low != 0
        && piece.get(low) == Some(&b'-')
        && tokens::digits(&piece[low + 1..]) == piece.len() - low - 1
        && piece.len() > low + 1
}

/// Get the length of a prompt at the start of a line: `<HUAWEI>`,
/// `[HUAWEI]`, `[~HUAWEI-GigabitEthernet0/0/1]`, `[*H3C-Vlan-interface10]`.
fn prompt_len(line: &[u8]) -> Option<usize> {
    let close = match line.first()? {
        b'<' => b'>',
        b'[' => b']',
        _ => return None,
    };
    let mut at = 1;
    if close == b']' && matches!(line.get(1), Some(b'~' | b'*')) {
        at = 2;
    }
    if !line.get(at)?.is_ascii_alphanumeric() {
        return None;
    }
    // A sysname has at most 64 bytes. A view name can follow it.
    let limit = line.len().min(at + 160);
    let name = line[at..limit]
        .iter()
        .take_while(|&&b| b > b' ' && b != 0x7f && !matches!(b, b'<' | b'>' | b'[' | b']'))
        .count();
    (line.get(at + name) == Some(&close)).then_some(at + name + 1)
}

/// Get the start of the command on a line that can open a context.
fn command_start(line: &[u8]) -> Option<usize> {
    let start = indent(line);
    if matches!(line.get(start), Some(b'#' | b'!') | None) {
        return None;
    }
    Some(if start == 0 { prompt_len(line).unwrap_or(0) } else { start })
}

/// Get the length of a banner text up to and with its delimiter.
fn banner_end(text: &[u8], delimiter: u8) -> Option<usize> {
    memchr::memchr(delimiter, text).map(|n| n + 1)
}

fn key_end(command: &[u8]) -> bool {
    let (first, at) = word(command, 0);
    first == b"public-key-code" && word(command, at).0 == b"end"
}

/// Get the word at `at` after spaces, and the position after it.
fn word(line: &[u8], at: usize) -> (&[u8], usize) {
    let start = at + indent(&line[at..]);
    let len = line[start..]
        .iter()
        .take_while(|&&b| !matches!(b, b' ' | b'\t'))
        .count();
    #[cfg(test)]
    WORD_VISITS.with(|visits| visits.set(visits.get() + len));
    (&line[start..start + len], start + len)
}

#[cfg(test)]
thread_local! {
    static WORD_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn indent(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|&&b| matches!(b, b' ' | b'\t')).count()
}

fn push(spans: &mut Vec<Span>, start: usize, end: usize, class: Class) {
    if start < end {
        spans.push(Span::new(start, end, class));
    }
}

#[inline]
fn word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

#[inline]
fn piece_byte(byte: u8) -> bool {
    word_byte(byte) || matches!(byte, b'.' | b'-' | b'/' | b':' | b'%' | b'+')
}

#[inline]
fn eq(word: &[u8], name: &[u8]) -> bool {
    word.eq_ignore_ascii_case(name)
}

#[cfg(test)]
mod tests {
    use super::{Class, FAMILY, Syntax, WORD_VISITS};

    #[test]
    fn interface_type_does_not_include_a_trailing_space() {
        let line = b"foo GigabitEthernet 1/0/1 ";
        let mut scanner = Syntax::parse("vrp").unwrap().highlighter();
        let mut spans = Vec::new();
        scanner.line(line, &mut spans);
        assert!(spans.iter().any(|span| span.class == Class::Interface
            && &line[span.range.clone()] == b"GigabitEthernet 1/0/1"));

        let line = b"foo GigabitEthernet ";
        spans.clear();
        scanner.line(line, &mut spans);
        assert!(spans.iter().all(|span| span.range.end < line.len()), "{spans:?}");
    }

    #[test]
    fn adjacent_quotes_have_linear_word_visits() {
        for syntax in ["vrp", "comware"] {
            let mut scanner = Syntax::parse(syntax).unwrap().highlighter();
            let mut line = b"foo ".to_vec();
            line.extend(b"\"a\"".repeat(4_096));
            let mut spans = Vec::new();
            WORD_VISITS.with(|visits| visits.set(0));
            scanner.line(&line, &mut spans);
            assert_eq!(spans.iter().filter(|s| s.class == Class::String).count(), 4_096);
            let visits = WORD_VISITS.with(std::cell::Cell::get);
            assert!(visits <= 2 * line.len(), "{syntax}: {visits} word bytes");
        }
    }

    /// The score of this family alone, with the rules of `registry::score`.
    fn total(sample: &str) -> u16 {
        FAMILY
            .markers
            .iter()
            .map(|marker| {
                let count = sample
                    .lines()
                    .map(|line| line.trim_ascii().as_bytes())
                    .filter(|line| !line.is_empty() && (marker.test)(line))
                    .take(2)
                    .count();
                u16::try_from(count).unwrap() * u16::from(marker.weight)
            })
            .sum()
    }

    /// Realistic samples of all other families and of common text files.
    const OTHERS: &[(&str, &str)] = &[
        (
            "ios",
            "Building configuration...\n\nCurrent configuration : 1024 bytes\n!\nversion 15.9\n\
             service password-encryption\n!\nhostname Router\n!\nenable secret 9 $9$Example\n!\n\
             interface GigabitEthernet0/0\n description Uplink\n ip address 192.0.2.1 255.255.255.0\n\
             no shutdown\n!\ninterface Loopback0\n ip address 203.0.113.1 255.255.255.255\n!\n\
             router ospf 1\n network 192.0.2.0 0.0.0.255 area 0\n!\nip route 0.0.0.0 0.0.0.0 192.0.2.254\n\
             snmp-server community example RO\n!\nline vty 0 4\n transport input ssh\n!\nend\n",
        ),
        (
            "iosxe",
            "Router#show running-config\nCisco IOS XE Software, Version 17.12.01\n!\nhostname Router\n\
             !\nvrf definition MGMT\n address-family ipv4\n exit-address-family\n!\n\
             interface TenGigabitEthernet1/0/1\n switchport mode trunk\n no shutdown\n!\nend\n",
        ),
        (
            "nxos",
            "!Command: show running-config\nversion 10.3(4a)\nfeature ospf\nfeature lacp\n\
             hostname Switch\nvlan 10\n  name Management\ninterface Ethernet1/1\n  no shutdown\n\
             interface mgmt0\n  vrf member management\n  ip address 192.0.2.10/24\n",
        ),
        (
            "iosxr",
            "RP/0/RP0/CPU0:Router#show running-config\n!! IOS XR Configuration 7.9.2\n!\n\
             hostname Router\ninterface Bundle-Ether1\n ipv4 address 192.0.2.1 255.255.255.252\n!\n\
             router bgp 64496\n neighbor 192.0.2.2\n  remote-as 64497\n !\n!\ncommit\nend\n",
        ),
        (
            "eos",
            "! device: Switch (DCS-7050SX3-48YC8, EOS-4.30.1F)\n!\nhostname Switch\n!\n\
             management api http-commands\n   no shutdown\n!\ninterface Ethernet1\n   no switchport\n\
             ip address 192.0.2.1/31\n!\nend\n",
        ),
        (
            "junos",
            "## Last commit: 2026-12-02 09:30:00 UTC by admin\nversion 23.4R1;\nsystem {\n\
             host-name Router;\n    services {\n        ssh;\n    }\n}\ninterfaces {\n\
             ge-0/0/0 {\n        unit 0 {\n            family inet {\n                address 192.0.2.1/24;\n\
             }\n        }\n    }\n}\n",
        ),
        (
            "junos set",
            "set version 23.4R1\nset system host-name Router\nset interfaces ge-0/0/0 unit 0 family inet address 192.0.2.1/24\n\
             delete interfaces ge-0/0/1\ndeactivate protocols ospf\nset protocols ospf area 0 interface ge-0/0/0.0\n",
        ),
        (
            "routeros",
            "# 2026-12-02 09:30:00 by RouterOS 7.16\n# software id = EXAM-PLE1\n#\n\
             /interface bridge\nadd name=bridge1\n/ip address\nadd address=192.0.2.1/24 interface=ether1\n\
             /ip route\nadd gateway=192.0.2.254\n/system identity\nset name=Router\n",
        ),
        (
            "fortios",
            "#config-version=FGT60F-7.4.4-FW-build2662:opmode=0:vdom=0\n#conf_file_ver=1\n#buildno=2662\n\
             config system global\n    set hostname \"Firewall\"\nend\nconfig system interface\n\
             edit \"port1\"\n        set ip 192.0.2.1 255.255.255.0\n        set allowaccess ping https ssh\n\
             next\nend\n",
        ),
        (
            "sros",
            "# TiMOS-B-23.10.R1 both/x86_64 Nokia 7750 SR\n# Generated WED DEC 02 09:30:00 2026 UTC\n\n\
             exit all\nconfigure\n#--------------------------------------------------\n\
             echo \"System Configuration\"\n#--------------------------------------------------\n\
             system\n        name \"Router\"\n    exit\n    port 1/1/c1/1\n        shutdown\n    exit\nexit all\n",
        ),
        (
            "markdown",
            "# Example\n\nSome text with `code`.\n\n## Steps\n\n- One\n- Two\n\n```sh\n#\nundo it\n```\n\n\
             1. First\n2. Second\n",
        ),
        (
            "text log",
            "2026-12-02T09:30:00Z INFO start\n2026-12-02T09:30:01Z ERROR retry 192.0.2.1\n\
             Dec  2 09:30:02 host sshd[42]: Accepted publickey\n",
        ),
        (
            "shell",
            "#!/bin/sh\n#\n# Example script.\n#\nset -eu\nundo() {\n  echo undo\n}\nundo\nexit 0\n",
        ),
        (
            "python",
            "#\n# Example module.\n#\nimport os\n\n\ndef undo(path):\n    return os.remove(path)\n",
        ),
        (
            "ini",
            "[general]\nname = example\n\n[server]\naddress = 192.0.2.1\n[client]\nquit = true\n",
        ),
        (
            "html",
            "<html>\n<body>\n<p>display text</p>\n<b>system-view</b>\n</body>\n</html>\n",
        ),
        (
            "yaml",
            "# Example\nservers:\n  - name: example\n    address: 192.0.2.1\n    enabled: true\n",
        ),
    ];

    #[test]
    fn other_families_do_not_score_as_vrp_like() {
        for (name, sample) in OTHERS {
            let score = total(sample);
            assert!(score < 4, "{name} scores {score} as VRP-like");
        }
    }

    #[test]
    fn vrp_like_samples_score_high() {
        let vrp = "#\n sysname Example\n#\ninterface Vlanif10\n undo shutdown\n#\nreturn\n";
        assert!(total(vrp) >= 8);
    }
}
