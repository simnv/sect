use memchr::{memchr, memchr3};

use super::{Family, Highlighter, Marker, Span, Variant, appliance as lex, candidate_line};
use crate::{highlight::Class, lines::content};

pub(super) const FAMILY: Family = Family {
    name: "RouterOS",
    variants: &[Variant::new("routeros", &["mikrotik"])],
    markers: &[
        Marker::new(path_marker, 4),
        Marker::new(
            |line| {
                line.starts_with(b"# RouterOS")
                    || line.starts_with(b"# ")
                        && memchr::memmem::find(line, b"by RouterOS").is_some()
            },
            4,
        ),
        Marker::new(|line| prompt(line).is_some(), 4),
    ],
    make: |_| Box::new(RouterOs::default()),
};

fn path_marker(line: &[u8]) -> bool {
    let Some(path) = line.strip_prefix(b"/") else {
        return false;
    };
    let end = lex::word_end(path, |b| b.is_ascii_whitespace() || b == b'/');
    matches!(&path[..end], b"ip" | b"ipv6" | b"interface" | b"system")
}

fn prompt(line: &[u8]) -> Option<usize> {
    let tail = line.strip_prefix(b"[")?;
    let user = lex::word_end(tail, |b| !lex::host_byte(b));
    if user == 0 || tail.get(user) != Some(&b'@') {
        return None;
    }
    let host = &tail[user + 1..];
    let len = lex::word_end(host, |b| !lex::host_byte(b));
    let rest = host.get(len..)?.strip_prefix(b"]")?;
    let after = rest.trim_ascii_start().strip_prefix(b">")?;
    (len > 0).then_some(line.len() - after.len())
}

/// Get the command words that can follow a menu path.
/// Source: highlight.js src/languages/routeros.js (BSD-3-Clause).
fn menu_command(word: &[u8]) -> Option<Class> {
    match word {
        b"remove" | b"disable" => Some(Class::Negation),
        b"add" | b"enable" | b"set" | b"get" | b"print" | b"export" | b"edit" | b"find"
        | b"run" => Some(Class::Keyword),
        _ => None,
    }
}

// Interface names from issue 08.
fn interface(word: &[u8]) -> bool {
    word == b"bridge"
        || [
            b"ether".as_slice(),
            b"sfp-sfpplus",
            b"bridge",
            b"vlan",
            b"wlan",
        ]
        .iter()
        .any(|prefix| lex::numbered(word, prefix))
}

#[derive(Clone, Copy, Default)]
enum Position {
    #[default]
    Command,
    Path,
    Argument,
    Value(Option<Class>, Option<bool>),
}

#[derive(Default)]
struct RouterOs {
    quote: lex::Quote,
    next: Position,
}

impl Highlighter for RouterOs {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.scan(line, Some(spans));
    }

    fn skip(&mut self, bytes: &[u8]) {
        let mut start = 0;
        let mut from = 0;
        while from < bytes.len() {
            let tail = &bytes[from..];
            let quote = self.quote.delimiter();
            let Some(i) = quote.map_or_else(|| memchr3(b'"', b'\'', b'\\', tail), |q| memchr(q, tail))
            else { break };
            let at = from + i;
            if quote.is_none() {
                if bytes[at] == b'\\' {
                    if !at_line_end(&bytes[at + 1..]) {
                        from = at + 1;
                        continue;
                    }
                } else if let Some(end) = lex::plain_quote_end(bytes, at) {
                    from = end;
                    continue;
                }
            }
            let line = candidate_line(bytes, start, at);
            if line.start > start {
                self.next = Position::Command;
            }
            start = line.end;
            from = start;
            self.scan(&bytes[line], None);
        }
        if start < bytes.len() {
            self.next = Position::Command;
        }
    }
}

fn at_line_end(tail: &[u8]) -> bool {
    tail.iter().find(|&&b| b == b'\n' || !b.is_ascii_whitespace()).is_none_or(|&b| b == b'\n')
}

impl RouterOs {
    fn scan(&mut self, line: &[u8], mut out: Option<&mut Vec<Span>>) {
        let line = content(line);
        let mut pos = std::mem::take(&mut self.next);
        let mut at = self.quote.resume(line, &mut out);
        if at != 0 {
            pos = Position::Argument;
        } else if matches!(pos, Position::Command) {
            let rest = line.trim_ascii_start();
            if let Some(len) = prompt(rest) {
                at = line.len() - rest.len() + len;
                lex::emit(&mut out, at - len, at, Class::Prompt);
            }
        }
        let mut path = None;
        while let Some(&first) = line.get(at) {
            match first {
                b if b.is_ascii_whitespace() => {
                    at += 1;
                    continue;
                }
                b'#' | b'\\' | b';' | b'[' | b']' | b'"' | b'\'' => {
                    finish_path(&mut out, &mut path);
                    match first {
                        b'#' => {
                            lex::emit(&mut out, at, line.len(), Class::Comment);
                            break;
                        }
                        b'\\' if line[at + 1..].trim_ascii_start().is_empty() => {
                            self.next = pos;
                            break;
                        }
                        b';' | b'[' => pos = Position::Command,
                        b'"' | b'\'' => {
                            let class = match pos {
                                Position::Value(class, _) => class,
                                _ => None,
                            };
                            at = self.quote.start(line, at, class, interface, &mut out);
                            pos = Position::Argument;
                            continue;
                        }
                        _ => pos = Position::Argument,
                    }
                    at += 1;
                    continue;
                }
                b'=' | b',' if !matches!(pos, Position::Value(Some(_), _)) => {
                    finish_path(&mut out, &mut path);
                    at += 1;
                    continue;
                }
                _ => {}
            }
            let len = 1 + match pos {
                Position::Value(class, _) => lex::word_end(&line[at + 1..], |b| {
                    delimiter(b) && b != b'=' && !(b == b',' && class.is_some())
                }),
                _ => lex::word_end(&line[at + 1..], delimiter),
            };
            let end = at + len;
            let word = &line[at..end];
            let key = !matches!(pos, Position::Value(..))
                && line.get(end) == Some(&b'=')
                && (first.is_ascii_alphabetic() || first == b'_')
                && word.iter().copied().all(lex::field_byte);
            if key {
                finish_path(&mut out, &mut path);
                lex::emit(&mut out, at, end, Class::Key);
                let inverted = match word {
                    b"disabled" => Some(true),
                    b"enabled" => Some(false),
                    _ => None,
                };
                pos = Position::Value(lex::field_style(word), inverted);
                at = end + 1;
                continue;
            }
            let menu = menu_command(word);
            if (matches!(pos, Position::Path) && menu.is_none())
                || (matches!(pos, Position::Command) && first == b'/')
            {
                let start = path.map_or(at, |(start, _)| start);
                path = Some((start, end));
                pos = Position::Path;
            } else {
                finish_path(&mut out, &mut path);
                let class = match pos {
                    Position::Command | Position::Path => menu.or_else(|| {
                        (first.is_ascii_alphabetic() && word.iter().copied().all(lex::field_byte))
                            .then_some(Class::Keyword)
                    }),
                    Position::Argument => lex::value(word, interface),
                    Position::Value(class, inverted) => class
                        .or_else(|| state(word, inverted))
                        .or_else(|| lex::value(word, interface)),
                };
                if let Some(class) = class {
                    lex::emit(&mut out, at, end, class);
                }
                // A comma can separate values of the same key.
                if line.get(end) != Some(&b',') {
                    pos = Position::Argument;
                }
            }
            at = end;
        }
        finish_path(&mut out, &mut path);
    }
}

fn finish_path(out: &mut Option<&mut Vec<Span>>, path: &mut Option<(usize, usize)>) {
    if let Some((start, end)) = path.take() {
        lex::emit(out, start, end, Class::Section);
    }
}

fn delimiter(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'=' | b',' | b'#' | b'\\' | b';' | b'[' | b']' | b'"' | b'\''
        )
}

fn state(word: &[u8], inverted: Option<bool>) -> Option<Class> {
    let yes = match word {
        b"yes" | b"true" => true,
        b"no" | b"false" => false,
        _ => return None,
    };
    Some(match inverted {
        Some(reverse) if yes != reverse => Class::StateUp,
        Some(_) => Class::StateDown,
        None => Class::Literal,
    })
}
