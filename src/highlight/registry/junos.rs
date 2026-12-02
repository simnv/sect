use std::ops::Range;

use memchr::{memchr, memchr2, memmem};

use super::{Candidates, Family, Highlighter, Marker, Span, Variant, appliance::plain_quote_end, candidate_line};
use crate::{
    highlight::{Class, tokens},
    lines::content,
};

pub(super) const FAMILY: Family = Family {
    name: "Junos",
    variants: &[Variant::new("junos", &["juniper"])],
    markers: &[
        Marker::new(hierarchy_open, 3),
        Marker::new(hierarchy_leaf, 1),
        Marker::new(edit_command, 2),
        Marker::new(|line| prompt(line).is_some(), 2),
        Marker::new(edit_context, 2),
    ],
    make: |_| Box::new(Junos::default()),
};

#[derive(Default)]
enum Mode {
    #[default]
    Normal,
    Comment(usize),
    Quote(Class),
}

#[derive(Default)]
struct Junos {
    mode: Mode,
}

impl Highlighter for Junos {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.scan(content(line), Some(spans));
    }

    fn skip(&mut self, bytes: &[u8]) {
        let mut comments = Candidates::new(bytes, [|tail| memmem::find(tail, b"/*")]);
        let mut start = 0;
        let mut from = 0;
        while from < bytes.len() {
            let candidate = match self.mode {
                Mode::Normal => {
                    let comment = comments.seek(from);
                    if let Some(i) = memchr(b'"', &bytes[from..comment.unwrap_or(bytes.len())]) {
                        let at = from + i;
                        if let Some(end) = plain_quote_end(bytes, at) {
                            from = end;
                            continue;
                        }
                        Some(at)
                    } else {
                        comment
                    }
                }
                Mode::Comment(_) => memchr2(b'/', b'*', &bytes[from..]).map(|i| from + i),
                Mode::Quote(_) => memchr(b'"', &bytes[from..]).map(|i| from + i),
            };
            let Some(at) = candidate else { break };
            let line = candidate_line(bytes, start, at);
            start = line.end;
            from = start;
            self.scan(content(&bytes[line]), None);
         }
    }
}

impl Junos {
    fn scan(&mut self, line: &[u8], mut spans: Option<&mut Vec<Span>>) {
        let mut at = 0;
        if matches!(self.mode, Mode::Normal) {
            let body = line.trim_ascii_start();
            at = line.len() - body.len();
            if edit_context(body.trim_ascii_end()) {
                push(
                    &mut spans,
                    at,
                    at + body.trim_ascii_end().len(),
                    Class::Prompt,
                );
                return;
            }
            if let Some(len) = prompt(body) {
                push(&mut spans, at, at + len, Class::Prompt);
                at += len;
            }
        }

        let mut first = true;
        let mut section = None;
        let mut secret_next = false;
        let mut last_value = None;

        while let Some(&byte) = line.get(at) {
            let tail = &line[at..];
            match self.mode {
                Mode::Comment(depth) => {
                    let end = at + self.comment(tail, depth);
                    push(&mut spans, at, end, Class::Comment);
                    at = end;
                    continue;
                }
                Mode::Quote(class) => {
                    let end = at + self.quote(tail, class, false);
                    push(&mut spans, at, end, class);
                    last_value = Some(at..end);
                    first = false;
                    at = end;
                    continue;
                }
                Mode::Normal => {}
            }

            match byte {
                0..=32 | 127 => at += 1,
                b'#' => {
                    if secret_data(tail)
                        && let (Some(spans), Some(value)) = (spans.as_deref_mut(), last_value)
                    {
                        mark_secret(spans, value);
                    }
                    push(&mut spans, at, line.len(), Class::Comment);
                    break;
                }
                b'/' if tail.get(1) == Some(&b'*') => {
                    let end = at + 2 + self.comment(&tail[2..], 1);
                    push(&mut spans, at, end, Class::Comment);
                    at = end;
                }
                b'"' => {
                    let class = if secret_next || tail[1..].starts_with(b"$9$") {
                        Class::Secret
                    } else {
                        Class::String
                    };
                    let end = at + self.quote(tail, class, true);
                    push(&mut spans, at, end, class);
                    last_value = Some(at..end);
                    secret_next = false;
                    first = false;
                    at = end;
                }
                b'{' | b'}' | b';' | b'[' | b']' => {
                    if byte == b'{'
                        && let (Some(spans), Some(index)) = (spans.as_deref_mut(), section)
                    {
                        let span: &mut Span = &mut spans[index];
                        span.class = Class::Section;
                    }
                    if matches!(byte, b'{' | b'}' | b';') {
                        first = true;
                        section = None;
                        secret_next = false;
                    }
                    if matches!(byte, b'{' | b'}') {
                        last_value = None;
                    }
                    push(&mut spans, at, at + 1, Class::Punctuation);
                    at += 1;
                }
                _ => {
                    let end = at + word_end(tail);
                    let word = &line[at..end];
                    if first && let Some(class) = prefix_class(word) {
                        last_value = None;
                        push(&mut spans, at, end, class);
                    } else {
                        last_value = (!first).then_some(at..end);
                        if spans.is_some() {
                            let class = if secret_next {
                                Some(Class::Secret)
                            } else {
                                word_class(word).or(first.then_some(Class::Keyword))
                            };
                            if let Some(class) = class {
                                let index = push(&mut spans, at, end, class);
                                if first && class == Class::Keyword && word != b"set" {
                                    section = index;
                                }
                            }
                        }
                        secret_next = !secret_next && secret_key(word);
                        first = false;
                    }
                    at = end;
                }
            }
        }
    }

    fn comment(&mut self, mut tail: &[u8], mut depth: usize) -> usize {
        let len = tail.len();
        while let Some(at) = memchr2(b'/', b'*', tail) {
            tail = &tail[at..];
            if let Some(after) = tail.strip_prefix(b"*/") {
                depth -= 1;
                if depth == 0 {
                    self.mode = Mode::Normal;
                    return len - after.len();
                }
                tail = after;
            } else if let Some(after) = tail.strip_prefix(b"/*") {
                depth += 1;
                tail = after;
            } else {
                tail = &tail[1..];
            }
        }
        self.mode = Mode::Comment(depth);
        len
    }

    fn quote(&mut self, tail: &[u8], class: Class, opening: bool) -> usize {
        let end = if opening {
            tokens::quoted(tail, b'"')
        } else {
            tokens::quote_end(tail, b'"')
        };
        if let Some(end) = end {
            self.mode = Mode::Normal;
            end
        } else {
            self.mode = Mode::Quote(class);
            tail.len()
        }
    }
}

fn push(
    spans: &mut Option<&mut Vec<Span>>,
    start: usize,
    end: usize,
    class: Class,
) -> Option<usize> {
    let spans = spans.as_deref_mut()?;
    let index = spans.len();
    spans.push(Span::new(start, end, class));
    Some(index)
}

fn word_end(tail: &[u8]) -> usize {
    let mut end = 0;
    while let Some(&byte) = tail.get(end) {
        if matches!(
            byte,
            0..=32 | 127 | b'{' | b'}' | b';' | b'[' | b']' | b'"' | b'#'
        ) || (byte == b'/' && tail.get(end + 1) == Some(&b'*'))
        {
            break;
        }
        end += 1;
    }
    end
}

// Spec 7.1 and issue 07 add protect to the labels in pygments-junos
// (ISC, junos/lexer.py). These labels do not consume the first word.
fn prefix_class(word: &[u8]) -> Option<Class> {
    Some(match word {
        b"inactive:" => Class::StateDown,
        b"active:" => Class::StateUp,
        b"delete:" => Class::Negation,
        b"protect:" | b"replace:" => Class::Keyword,
        _ => return None,
    })
}

fn word_class(word: &[u8]) -> Option<Class> {
    let byte = word[0];
    match word {
        b"delete" | b"deactivate" | b"disable" => return Some(Class::Negation),
        [b'$', b'9', b'$', ..] => return Some(Class::Secret),
        _ => {}
    }
    if byte.is_ascii_alphabetic() && interface(word) {
        return Some(Class::Interface);
    }
    if byte.is_ascii_hexdigit() || byte == b':' {
        if tokens::mac(word) {
            return Some(Class::Mac);
        }
        if word.len() <= 49 && memchr2(b'.', b':', word).is_some() && tokens::address(word) {
            return Some(Class::Address);
        }
    }
    if (byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')) && tokens::number(word) {
        return Some(Class::Number);
    }
    tokens::status(word)
}

// Use the interface shapes in pygments-junos (ISC, junos/lexer.py).
// Issue 07 also names fxp and irb.
fn interface(word: &[u8]) -> bool {
    let tail = match word {
        [a, b, b'-', tail @ ..] if a.is_ascii_lowercase() && b.is_ascii_lowercase() => tail,
        [a, b, c, b'-', tail @ ..]
            if a.is_ascii_lowercase() && b.is_ascii_lowercase() && c.is_ascii_lowercase() =>
        {
            tail
        }
        [b'a', b'e', tail @ ..]
        | [b'l', b'o', tail @ ..]
        | [b'e', b'm', tail @ ..]
        | [b'm', b'e', tail @ ..]
        | [b'f', b'x', b'p', tail @ ..] => return unit(tail),
        b"irb" => return true,
        [b'i', b'r', b'b', b'.', tail @ ..] => return positive_digits(tail) == Some(&b""[..]),
        _ => return false,
    };
    let Some(tail) = positive_digits(tail).and_then(|tail| tail.strip_prefix(b"/")) else {
        return false;
    };
    positive_digits(tail)
        .and_then(|tail| tail.strip_prefix(b"/"))
        .is_some_and(unit)
}

fn unit(tail: &[u8]) -> bool {
    match positive_digits(tail) {
        Some(b"") => true,
        Some([b'.', unit @ ..]) => positive_digits(unit) == Some(&b""[..]),
        _ => false,
    }
}

fn positive_digits(bytes: &[u8]) -> Option<&[u8]> {
    let count = tokens::digits(bytes);
    (count != 0).then(|| &bytes[count..])
}

// The secret labels come from spec 6 and the Junos forms in issue 07.
fn secret_key(word: &[u8]) -> bool {
    matches!(
        word,
        b"password"
            | b"secret"
            | b"key"
            | b"community"
            | b"encrypted-password"
            | b"authentication-key"
    )
}

fn secret_data(tail: &[u8]) -> bool {
    tail.strip_prefix(b"##").is_some_and(|tail| {
        tail.trim_ascii_start()
            .strip_prefix(b"SECRET-DATA")
            .is_some_and(|rest| rest.first().is_none_or(u8::is_ascii_whitespace))
    })
}

fn mark_secret(spans: &mut Vec<Span>, value: Range<usize>) {
    let index = spans.partition_point(|span| span.range.start < value.start);
    if let Some(span) = spans.get_mut(index)
        && span.range == value
    {
        span.class = Class::Secret;
    } else {
        spans.insert(index, Span::new(value.start, value.end, Class::Secret));
    }
}

fn prompt(line: &[u8]) -> Option<usize> {
    let count = |bytes: &[u8]| {
        bytes
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(**b, b'_' | b'-' | b'.'))
            .count()
    };
    let user = count(line);
    if user == 0 || line.get(user) != Some(&b'@') {
        return None;
    }
    let host = count(&line[user + 1..]);
    let end = user + host + 1;
    (host != 0 && matches!(line.get(end), Some(b'>' | b'#'))).then_some(end + 1)
}

fn edit_context(line: &[u8]) -> bool {
    line == b"[edit]" || (line.starts_with(b"[edit ") && line.ends_with(b"]"))
}

fn hierarchy_open(line: &[u8]) -> bool {
    let Some(head) = line.strip_suffix(b"{").map(<[u8]>::trim_ascii_end) else {
        return false;
    };
    let word = statement_head(head);
    root(word) || interface(word)
}

fn hierarchy_leaf(line: &[u8]) -> bool {
    line.ends_with(b";")
        && statement_head(line)
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
}

fn edit_command(line: &[u8]) -> bool {
    let (command, rest) = statement(line);
    matches!(command, b"set" | b"delete" | b"deactivate")
        && root(statement_head(rest.trim_ascii_start()))
}

fn statement_head(line: &[u8]) -> &[u8] {
    statement(line).0
}

fn statement(mut line: &[u8]) -> (&[u8], &[u8]) {
    let mut word = &line[..word_end(line)];
    while prefix_class(word).is_some() {
        line = line[word.len()..].trim_ascii_start();
        word = &line[..word_end(line)];
    }
    (word, &line[word.len()..])
}

// Use only common Junos paths as evidence for automatic detection.
// The scanner does not use this list to classify commands.
fn root(word: &[u8]) -> bool {
    matches!(
        word,
        b"chassis"
            | b"class-of-service"
            | b"firewall"
            | b"forwarding-options"
            | b"groups"
            | b"interfaces"
            | b"policy-options"
            | b"protocols"
            | b"routing-instances"
            | b"routing-options"
            | b"security"
            | b"snmp"
            | b"system"
            | b"vlans"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixed_edit_commands_count_for_detection() {
        assert!(edit_command(b"inactive: set system host-name Router"));
        assert!(edit_command(b"delete: inactive: delete interfaces ge-0/0/1"));
        assert!(!edit_command(b"inactive: set unknown sample"));
    }

    #[test]
    fn other_families_do_not_add_junos_points() {
        let samples: &[&[u8]] = &[
            b"!\nhostname Example\ninterface GigabitEthernet0/0\n",
            b"#\nsysname Example\nundo shutdown\n",
            b"# RouterOS\n/ip address\nadd address=192.0.2.1/24 interface=ether1\n",
            b"config system interface\n edit port1\n  set ip 192.0.2.1 255.255.255.0\n  set allowaccess ping\n next\nend\n",
            b"configure\n    port 1/1/c1/1\n    description \"Example port\"\nexit all\n",
            b"# Configuration\n\n- One\n- Two\n",
            b"2026-01-01 INFO set example option\n2026-01-01 WARN reload pending\n",
            b"{\n \"system\": {\n  \"interfaces\": [\n   {\"name\": \"ge-0/0/0{\"}\n  ]\n }\n}\n",
            b"{\"config\": \"set system host-name example\"}\n{\"config\": \"interfaces {\"}\n",
            b"system:\n  interfaces: {\n    name: example\n  }\n",
            b"[system]\n  interfaces = { name = \"example\" }\n",
            b"<system>\n  <name>example</name>\n</system>\n",
        ];
        for sample in samples {
            for line in sample.split(|&byte| byte == b'\n') {
                for marker in FAMILY.markers {
                    assert!(!(marker.test)(line.trim_ascii()), "{line:?}");
                }
            }
        }
    }
}
