use super::{Family, Highlighter, Marker, Span, Variant, appliance as lex, skip_lines};
use crate::{highlight::Class, lines::content};

pub(super) const FAMILY: Family = Family {
    name: "SR OS",
    variants: &[Variant::new("sros", &["nokia"])],
    markers: &[
        Marker::new(|line| matches!(line, b"configure" | b"configure {"), 2),
        Marker::new(
            |line| line.starts_with(b"configure ") && line != b"configure {",
            1,
        ),
        Marker::new(|line| line == b"exit all", 3),
        Marker::new(|line| device_prompt(line).is_some(), 4),
        Marker::new(context_marker, 7),
        Marker::new(admin_state_marker, 7),
    ],
    make: |_| Box::new(SrOs::default()),
};

fn device_prompt(line: &[u8]) -> Option<usize> {
    let tail = line.strip_prefix(b"*").unwrap_or(line);
    if !matches!(tail, [b'A' | b'B', b':', ..]) {
        return None;
    }
    let name = &tail[2..];
    let end = lex::word_end(name, |b| !lex::host_byte(b) && !matches!(b, b'@' | b'>'));
    (end > 0 && name.get(end) == Some(&b'#')).then_some(line.len() - name.len() + end + 1)
}

fn context_line(line: &[u8]) -> Option<(&[u8], bool)> {
    let tail = line.strip_prefix(b"*").unwrap_or(line);
    let (tail, mode) = match tail {
        [b'(', b'e', b'x', b')', tail @ ..]
        | [b'(', b'g', b'l', b')', tail @ ..]
        | [b'(', b'p', b'r', b')', tail @ ..]
        | [b'(', b'r', b'o', b')', tail @ ..] => (tail, true),
        _ => (tail, false),
    };
    let path = tail.strip_prefix(b"[")?.strip_suffix(b"]")?;
    let (path, mode) = match path {
        [b'e', b'x', b':', path @ ..]
        | [b'g', b'l', b':', path @ ..]
        | [b'p', b'r', b':', path @ ..]
        | [b'r', b'o', b':', path @ ..] => (path, true),
        _ => (path, mode),
    };
    (path.starts_with(b"/") || mode).then_some((path, mode))
}

fn context_marker(line: &[u8]) -> bool {
    // A bare "[/]" can also be a link in Markdown.
    context_line(line).is_some_and(|(_, mode)| mode)
}

fn admin_state_marker(line: &[u8]) -> bool {
    line.strip_prefix(b"admin-state")
        .and_then(|tail| {
            tail.first()
                .is_some_and(u8::is_ascii_whitespace)
                .then_some(tail)
        })
        .is_some_and(|tail| matches!(tail.trim_ascii_start(), b"enable" | b"disable"))
}

// Interface and port forms from issue 08.
fn interface(word: &[u8]) -> bool {
    if word == b"system" || lex::numbered(word, b"lag-") {
        return true;
    }
    if !word.first().is_some_and(u8::is_ascii_digit) {
        return false;
    }
    let mut parts = word.split(|&b| b == b'/');
    let digits = |part: &[u8]| !part.is_empty() && part.iter().all(u8::is_ascii_digit);
    if !parts.next().is_some_and(digits) || !parts.next().is_some_and(digits) {
        return false;
    }
    match (parts.next(), parts.next()) {
        (Some(port), None) => digits(port),
        (Some(card), Some(port)) => {
            lex::numbered(card, b"c") && digits(port) && parts.next().is_none()
        }
        _ => false,
    }
}

#[derive(Default)]
struct SrOs {
    quote: lex::Quote,
}

impl Highlighter for SrOs {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.scan(line, Some(spans));
    }

    fn skip(&mut self, bytes: &[u8]) {
        if !self.quote.can_skip(bytes, |_| true) {
            skip_lines(bytes, |line| {
                if !self.quote.can_skip_line(line, |_| true) {
                    self.scan(line, None);
                }
            });
        }
    }
}

impl SrOs {
    fn scan(&mut self, line: &[u8], mut out: Option<&mut Vec<Span>>) {
        let line = content(line);
        let mut at = self.quote.resume(line, &mut out);
        let mut command = at == 0;
        if command {
            let rest = line.trim_ascii_start();
            at = line.len() - rest.len();
            let trimmed = rest.trim_ascii_end();
            if context_line(trimmed).is_some() {
                lex::emit(&mut out, at, at + trimmed.len(), Class::Prompt);
                return;
            }
            if let Some(len) = device_prompt(rest) {
                lex::emit(&mut out, at, at + len, Class::Prompt);
                at += len;
            }
        }
        let mut head: Option<usize> = None;
        let mut admin_state = false;
        let mut field_style = None;
        while let Some(&first) = line.get(at) {
            match first {
                b if b.is_ascii_whitespace() => at += 1,
                b'#' => {
                    lex::emit(&mut out, at, line.len(), Class::Comment);
                    break;
                }
                b'{' | b'}' => {
                    if first == b'{'
                        && let (Some(spans), Some(index)) = (&mut out, head)
                    {
                        spans[index].class = Class::Section;
                    }
                    lex::emit(&mut out, at, at + 1, Class::Punctuation);
                    command = true;
                    admin_state = false;
                    field_style = None;
                    head = None;
                    at += 1;
                }
                b'"' | b'\'' => {
                    at = self.quote.start(line, at, field_style, interface, &mut out);
                    command = false;
                }
                _ => {
                    let end = at + 1 + lex::word_end(&line[at + 1..], delimiter);
                    let word = &line[at..end];
                    let class = if command {
                        command_style(word).or_else(|| lex::value(word, interface))
                    } else {
                        field_style
                            .or_else(|| if admin_state { state(word) } else { None })
                            .or_else(|| lex::value(word, interface))
                    };
                    if let Some(class) = class {
                        let index = lex::emit(&mut out, at, end, class);
                        if command && (class == Class::Keyword || word == b"system") {
                            head = index;
                        }
                    }
                    if command {
                        field_style = lex::field_style(word);
                        admin_state = word == b"admin-state";
                    }
                    command = false;
                    at = end;
                }
            }
        }
    }
}

fn delimiter(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'#' | b'{' | b'}' | b'"' | b'\'')
}

// Command forms from issue 08. Other first words get the keyword class.
fn command_style(word: &[u8]) -> Option<Class> {
    match word {
        b"configure" | b"/configure" => Some(Class::Section),
        b"no" | b"delete" | b"disable" => Some(Class::Negation),
        b"shutdown" => Some(Class::StateDown),
        _ if word.first().is_some_and(u8::is_ascii_alphabetic)
            && word.iter().copied().all(lex::field_byte)
            && !interface(word) =>
        {
            Some(Class::Keyword)
        }
        _ => None,
    }
}

fn state(word: &[u8]) -> Option<Class> {
    match word {
        b"enable" => Some(Class::StateUp),
        b"disable" => Some(Class::StateDown),
        _ => None,
    }
}
