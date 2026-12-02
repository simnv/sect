use super::{Family, Highlighter, Marker, Span, Variant, appliance as lex, skip_lines};
use crate::{highlight::Class, lines::content};

pub(super) const FAMILY: Family = Family {
    name: "FortiOS",
    variants: &[Variant::new("fortios", &["fortinet"])],
    markers: &[
        Marker::new(|line| command_is(line, b"config"), 2),
        Marker::new(config_path_marker, 2),
        Marker::new(|line| command_is(line, b"edit"), 1),
        Marker::new(|line| matches!(line, b"next" | b"end"), 1),
        Marker::new(prompt_marker, 4),
    ],
    make: |_| Box::new(FortiOs::default()),
};

fn command_is(line: &[u8], command: &[u8]) -> bool {
    line.strip_prefix(command)
        .and_then(|tail| tail.first())
        .is_some_and(u8::is_ascii_whitespace)
}

fn config_path_marker(line: &[u8]) -> bool {
    if !command_is(line, b"config") {
        return false;
    }
    let tail = line[6..].trim_ascii_start();
    [b"system".as_slice(), b"firewall", b"router", b"vpn"]
        .iter()
        .any(|path| command_is(tail, path))
}

fn prompt_marker(line: &[u8]) -> bool {
    let Some(end) = prompt(line) else {
        return false;
    };
    line.starts_with(b"FGT")
        || line.starts_with(b"FortiGate")
        || command_is(line[end..].trim_ascii_start(), b"show")
}

// Command forms from issue 08.
fn command_class(word: &[u8]) -> Option<Class> {
    match word {
        b"config" | b"edit" => Some(Class::Section),
        b"unset" => Some(Class::Negation),
        b"set" | b"next" | b"end" => Some(Class::Keyword),
        _ => None,
    }
}

fn prompt(line: &[u8]) -> Option<usize> {
    let end = lex::word_end(line, |b| !lex::host_byte(b));
    if end == 0
        || command_class(&line[..end]).is_some()
        || !line.get(end).is_some_and(u8::is_ascii_whitespace)
    {
        return None;
    }
    let mut tail = line[end..].trim_ascii_start();
    if let Some(context) = tail.strip_prefix(b"(") {
        let close = lex::word_end(context, |b| !lex::host_byte(b));
        tail = context[close..].strip_prefix(b")")?;
        if !tail.first().is_some_and(u8::is_ascii_whitespace) {
            return None;
        }
        tail = tail.trim_ascii_start();
    }
    Some(line.len() - tail.strip_prefix(b"#")?.len())
}

// Interface names from issue 08.
fn interface(word: &[u8]) -> bool {
    word == b"internal"
        || lex::numbered(word, b"internal")
        || lex::numbered(word, b"port")
        || lex::numbered(word, b"wan")
}

#[derive(Default)]
struct FortiOs {
    quote: lex::Quote,
}

impl Highlighter for FortiOs {
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        self.scan(line, Some(spans));
    }

    fn skip(&mut self, bytes: &[u8]) {
        if !self.quote.can_skip(bytes, |b| b.is_ascii_whitespace()) {
            skip_lines(bytes, |line| {
                if !self.quote.can_skip_line(line, |b| b.is_ascii_whitespace()) {
                    self.scan(line, None);
                }
            });
        }
    }
}

impl FortiOs {
    fn scan(&mut self, line: &[u8], mut out: Option<&mut Vec<Span>>) {
        let line = content(line);
        let mut at = self.quote.resume(line, &mut out);
        let mut field = false;
        let mut first_value = false;
        let mut value_style = None;
        if at == 0 {
            at = trim_at(line, at);
            if let Some(len) = prompt(&line[at..]) {
                lex::emit(&mut out, at, at + len, Class::Prompt);
                at = trim_at(line, at + len);
            }
            if line.get(at).is_some_and(u8::is_ascii_alphabetic) {
                let end = at + lex::word_end(&line[at..], |b| b.is_ascii_whitespace());
                let word = &line[at..end];
                if word.iter().copied().all(lex::field_byte) {
                    let class = command_class(word).unwrap_or(Class::Keyword);
                    lex::emit(&mut out, at, end, class);
                    field = word == b"set";
                    at = end;
                }
            }
        }
        loop {
            at = trim_at(line, at);
            match line.get(at) {
                None => break,
                Some(b'#') => {
                    lex::emit(&mut out, at, line.len(), Class::Comment);
                    break;
                }
                Some(b'"' | b'\'') => {
                    if first_value
                        && value_style != Some(Class::String)
                        && line[at + 1..].starts_with(b"ENC ")
                    {
                        value_style = Some(Class::Secret);
                    }
                    at = self.quote.start(line, at, value_style, interface, &mut out);
                    first_value = false;
                }
                Some(_) => {
                    let end = at + 1 + lex::word_end(&line[at + 1..], |b| b.is_ascii_whitespace());
                    let word = &line[at..end];
                    if field {
                        field = false;
                        first_value = true;
                        value_style = lex::field_style(word);
                    } else {
                        if first_value && word == b"ENC" && value_style != Some(Class::String) {
                            value_style = Some(Class::Secret);
                        }
                        if let Some(class) = value_style.or_else(|| lex::value(word, interface)) {
                            lex::emit(&mut out, at, end, class);
                        }
                        first_value = false;
                    }
                    at = end;
                }
            }
        }
    }
}

fn trim_at(line: &[u8], at: usize) -> usize {
    line.len() - line[at..].trim_ascii_start().len()
}
