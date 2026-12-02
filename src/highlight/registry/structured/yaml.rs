use memchr::{memchr, memchr2_iter, memchr3_iter};

use super::{Class, Lexer, Nesting, Span, quote_end, space, span};
use crate::lines::content;

struct Block {
    minimum: usize,
    width: Option<usize>,
    class: Class,
}

struct Flow {
    map: bool,
    value: bool,
    explicit_key: bool,
}

#[derive(Default)]
pub(super) struct Yaml {
    flow: Nesting<Flow>,
    quote: Option<(u8, Class)>,
    block: Option<Block>,
    // The column of a key or dash with no value on its line.
    pending: Option<usize>,
    plain: Option<Class>,
    // The first continuation line of a block plain scalar must be deeper.
    plain_minimum: usize,
    explicit: Option<usize>,
}

impl Lexer for Yaml {
    fn scan<const EMIT: bool>(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        use Class::{Comment, Key, Punctuation, String, Tag};

        let bom = if line.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        let indent = bom + line[bom..].iter().take_while(|&&b| b == b' ').count();
        let document = indent == bom && document_marker(&line[bom..]).is_some();
        if document && self.quote.is_none() && self.flow.overflow() {
            self.flow.clear();
        }
        if let Some(block) = &mut self.block {
            if indent == line.len() {
                if let Some(width) = block.width {
                    span::<EMIT>(spans, width + bom, line.len(), block.class);
                }
                return;
            }
            let column = indent - bom;
            let width = *block.width.get_or_insert(column.max(block.minimum));
            if !document && column >= width {
                span::<EMIT>(spans, width + bom, line.len(), block.class);
                return;
            }
            self.block = None;
        }

        let flow = !self.flow.is_empty();
        let mut at = if self.quote.is_some() {
            0
        } else {
            space(line, indent)
        };
        if self.quote.is_none() && at == line.len() {
            return;
        }

        let column = indent - bom;
        let mut base = self.pending.filter(|&parent| column > parent);
        let mut last_key = None;
        let mut adjacent = false;
        let mut string_tag = false;
        let mut property_start = None;
        if line.get(at) != Some(&b'#') {
            self.pending = None;
        }
        if self.explicit.is_some_and(|parent| column <= parent)
            && self.quote.is_none()
            && line.get(at) != Some(&b'#')
        {
            self.explicit = None;
        }
        if self.quote.is_none() && document {
            self.plain = None;
        }
        if !flow && column < self.plain_minimum {
            self.plain = None;
        }
        if self.quote.is_none() && line.get(at) == Some(&b'#') {
            self.plain = None;
        }

        while let Some(&b) = line.get(at) {
            let deep = self.flow.overflow();
            if let Some((q, class)) = self.quote {
                let end = yaml_quote_end(line, at, q);
                self.quote = end.is_none().then_some((q, class));
                let stop = end.unwrap_or(line.len());
                if !deep {
                    span::<EMIT>(spans, at, stop, class);
                }
                adjacent = end.is_some();
                at = stop;
                continue;
            }
            let start = at;
            let rest = &line[at..];
            let flow = !self.flow.is_empty();
            if let Some(class) = self.plain.take() {
                // A plain scalar can start on one line and end on another.
                // Quotes and property markers in its body are ordinary text.
                let stop = plain_end(line, at, flow);
                if stop > at {
                    if !deep {
                        span::<EMIT>(spans, at, trimmed_end(line, at, stop), class);
                    }
                    at = space(line, stop);
                    if at == line.len() {
                        self.plain = Some(class);
                    }
                    continue;
                }
            }
            at += 1;
            let was_adjacent = adjacent;
            let class = match b {
                b if b.is_ascii_whitespace() => {
                    at = space(line, at);
                    continue;
                }
                b'#' => {
                    at = line.len();
                    Comment
                }
                b'-' | b'.' if start == bom && document => {
                    at = start + 3;
                    self.explicit = None;
                    Punctuation
                }
                b'%' if start == bom && !flow => {
                    at = start + rest.iter().position(|&b| b == b'#').unwrap_or(rest.len());
                    at = trimmed_end(line, start, at);
                    Tag
                }
                b'{' | b'[' => {
                    self.flow.push(Flow {
                        map: b == b'{',
                        value: false,
                        explicit_key: false,
                    });
                    adjacent = false;
                    Punctuation
                }
                b'}' | b']' if flow => {
                    self.flow.pop();
                    adjacent = true;
                    Punctuation
                }
                b',' if flow => {
                    if let Some(frame) = self.flow.last_mut() {
                        frame.value = false;
                        frame.explicit_key = false;
                    }
                    adjacent = false;
                    string_tag = false;
                    Punctuation
                }
                b':' if separator(line, at, flow) || flow && was_adjacent => {
                    if let Some(frame) = self.flow.last_mut() {
                        frame.value = true;
                        frame.explicit_key = false;
                    } else if !flow {
                        base = last_key.take().or(Some(start - bom));
                        self.explicit = None;
                        self.pending = base;
                    }
                    adjacent = false;
                    string_tag = false;
                    Punctuation
                }
                b'-' | b'?' if separator(line, at, false) && (b == b'?' || !flow) => {
                    if let Some(frame) = self.flow.last_mut() {
                        frame.explicit_key = true;
                    } else if !flow {
                        base = Some(start - bom);
                        self.pending = base;
                        if b == b'?' {
                            self.explicit = base;
                        }
                    }
                    adjacent = false;
                    Punctuation
                }
                b'&' | b'*' | b'!' => {
                    at = property_end(line, at, b, flow);
                    if b == b'*' {
                        self.pending = None;
                        if line.get(space(line, at)) == Some(&b':') {
                            last_key = Some(start - bom);
                        }
                        property_start = None;
                        string_tag = false;
                    } else {
                        property_start.get_or_insert(start - bom);
                        if b == b'!' {
                            string_tag =
                                matches!(&line[start..at], b"!!str" | b"!<tag:yaml.org,2002:str>");
                        }
                    }
                    adjacent = false;
                    Tag
                }
                b'|' | b'>' if !flow && block_header(line, at).is_some() => {
                    let (end, increment) = block_header(line, at).expect("block header");
                    let minimum = base.map_or(0, |col| col + 1);
                    self.block = Some(Block {
                        minimum,
                        width: increment.map(|n| base.unwrap_or(0) + n),
                        class: if self.explicit.is_some() { Key } else { String },
                    });
                    self.pending = None;
                    at = end;
                    Punctuation
                }
                b'\'' | b'"' => {
                    self.pending = None;
                    let end = yaml_quote_end(line, at, b);
                    let key = self.expects_key()
                        || end.is_some_and(|end| line.get(space(line, end)) == Some(&b':'));
                    let class = if key { Key } else { String };
                    self.quote = end.is_none().then_some((b, class));
                    adjacent = end.is_some();
                    at = end.unwrap_or(line.len());
                    if key {
                        last_key = Some(property_start.unwrap_or(start - bom));
                    }
                    class
                }
                _ => {
                    self.pending = None;
                    let stop = plain_end(line, at, flow);
                    at = trimmed_end(line, start, stop);
                    let key = self.expects_key() || line.get(stop) == Some(&b':');
                    let class = if key {
                        last_key = Some(property_start.unwrap_or(start - bom));
                        Key
                    } else if string_tag {
                        String
                    } else if EMIT {
                        scalar_class(&line[start..at])
                    } else {
                        String
                    };
                    if stop == line.len() {
                        self.plain = Some(if key { Key } else { String });
                        self.plain_minimum = base.map_or(0, |col| col + 1);
                    }
                    adjacent = false;
                    class
                }
            };
            if !deep && !self.flow.overflow() {
                span::<EMIT>(spans, start, at, class);
            }
            if class != Tag {
                property_start = None;
                string_tag = false;
            }
        }
    }

    fn skip(&mut self, bytes: &[u8]) {
        let mut unused = Vec::new();
        let mut start = 0;
        let mut colon = None;
        let mut complex = false;
        let mut advance = |line: &[u8], colon: Option<usize>, complex: bool| {
            let line = content(line);
            if (!line.is_empty() || self.quote.is_some() || self.block.is_some())
                && (complex || !colon.is_some_and(|at| self.skip_plain_field(line, at)))
            {
                self.scan::<false>(line, &mut unused);
            }
        };
        for at in memchr3_iter(b'\n', b':', b'#', bytes) {
            match bytes[at] {
                b'\n' => {
                    advance(&bytes[start..=at], colon, complex);
                    start = at + 1;
                    colon = None;
                    complex = false;
                }
                b':' if colon.is_none() => colon = Some(at - start),
                _ => complex = true,
            }
        }
        if start < bytes.len() {
            advance(&bytes[start..], colon, complex);
        }
    }
}

impl Yaml {
    /// Skip a simple block key with a plain scalar value or no value.
    fn skip_plain_field(&mut self, line: &[u8], colon: usize) -> bool {
        if !self.flow.is_empty() || self.quote.is_some() || self.block.is_some() || self.explicit.is_some() {
            return false;
        }
        let key = line[..colon].trim_ascii_start();
        let column = colon - key.len();
        if key.is_empty() || !line[..column].iter().all(|&b| b == b' ')
            || !key[0].is_ascii_alphanumeric()
            || !key.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || !separator(line, colon + 1, false)
        {
            return false;
        }
        let value = space(line, colon + 1);
        if value < line.len() && !line[value].is_ascii_alphanumeric() {
            return false;
        }
        let base = if self.plain.is_some() && column >= self.plain_minimum { colon } else { column };
        if value == line.len() {
            self.pending = Some(base);
            self.plain = None;
        } else {
            self.pending = None;
            self.plain = Some(Class::String);
            self.plain_minimum = base + 1;
        }
        true
    }

    fn expects_key(&self) -> bool {
        self.flow.last().map_or_else(
            || self.explicit.is_some(),
            |frame| frame.explicit_key || frame.map && !frame.value,
        )
    }
}

fn document_marker(line: &[u8]) -> Option<()> {
    (matches!(line.get(..3), Some(b"---" | b"...")) && separator(line, 3, false)).then_some(())
}

fn delimiter(b: u8) -> bool {
    matches!(b, b'[' | b']' | b'{' | b'}' | b',')
}

fn separator(line: &[u8], at: usize, flow: bool) -> bool {
    line.get(at)
        .is_none_or(|&b| b.is_ascii_whitespace() || flow && delimiter(b))
}

fn plain_end(line: &[u8], mut at: usize, flow: bool) -> usize {
    if !flow {
        for i in memchr2_iter(b':', b'#', &line[at..]) {
            let at = at + i;
            if line[at] == b':' && separator(line, at + 1, false)
                || line[at] == b'#' && (at == 0 || line[at - 1].is_ascii_whitespace())
            {
                return at;
            }
        }
        return line.len();
    }
    while let Some(&b) = line.get(at) {
        if (b == b':' && separator(line, at + 1, flow))
            || (b == b'#' && (at == 0 || line[at - 1].is_ascii_whitespace()))
            || (flow && delimiter(b))
        {
            break;
        }
        at += 1;
    }
    at
}

fn trimmed_end(line: &[u8], start: usize, end: usize) -> usize {
    start + line[start..end].trim_ascii_end().len()
}

fn yaml_quote_end(line: &[u8], mut at: usize, q: u8) -> Option<usize> {
    if q == b'"' {
        return quote_end(line, at, q, true);
    }
    while let Some(i) = memchr(q, &line[at..]) {
        at += i + 1;
        if line.get(at) != Some(&q) {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn property_end(line: &[u8], mut at: usize, prefix: u8, flow: bool) -> usize {
    if prefix == b'!' && line.get(at) == Some(&b'<') {
        return memchr(b'>', &line[at + 1..]).map_or(line.len(), |i| at + i + 2);
    }
    while !separator(line, at, flow) {
        at += 1;
    }
    at
}

fn block_header(line: &[u8], mut at: usize) -> Option<(usize, Option<usize>)> {
    let mut increment = None;
    let mut chomp = false;
    for _ in 0..2 {
        match line.get(at).copied() {
            Some(b'+' | b'-') if !chomp => chomp = true,
            Some(b @ b'1'..=b'9') if increment.is_none() => increment = Some(usize::from(b - b'0')),
            _ => break,
        }
        at += 1;
    }
    matches!(line.get(space(line, at)), None | Some(b'#')).then_some((at, increment))
}

fn scalar_class(s: &[u8]) -> Class {
    use Class::{Literal, Number, String};
    match s {
        b"true" | b"True" | b"TRUE" | b"false" | b"False" | b"FALSE" | b"null" | b"Null"
        | b"NULL" | b"~" => Literal,
        [b'0', b'x', tail @ ..] if !tail.is_empty() && tail.iter().all(u8::is_ascii_hexdigit) => {
            Number
        }
        [b'0', b'o', tail @ ..]
            if !tail.is_empty() && tail.iter().all(|b| matches!(b, b'0'..=b'7')) =>
        {
            Number
        }
        b".nan" | b".NaN" | b".NAN" => Number,
        [b'.' | b'+' | b'-' | b'0'..=b'9', ..] if decimal(s) => Number,
        _ => String,
    }
}

fn decimal(mut s: &[u8]) -> bool {
    if matches!(s.first(), Some(b'+' | b'-')) {
        s = &s[1..];
    }
    if matches!(s, b".inf" | b".Inf" | b".INF") {
        return true;
    }
    let integer = digits(s);
    let mut at = integer;
    if s.get(at) == Some(&b'.') {
        at += 1;
        at += digits(&s[at..]);
    }
    if at == 0 || (at == 1 && integer == 0) {
        return false;
    }
    if matches!(s.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(s.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let n = digits(&s[at..]);
        if n == 0 {
            return false;
        }
        at += n;
    }
    at == s.len()
}

fn digits(s: &[u8]) -> usize {
    s.iter().take_while(|b| b.is_ascii_digit()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_nesting_has_bounded_capacity() {
        let mut yaml = Yaml::default();
        for _ in 0..4_096 {
            yaml.skip(b"[\n");
        }
        assert!(yaml.flow.capacity() <= 1_024);
        let mut spans = Vec::new();
        yaml.scan::<true>(b"{deep: 0}", &mut spans);
        assert!(spans.is_empty());
        for _ in 0..4_096 {
            yaml.skip(b"]\n");
        }
        yaml.scan::<true>(b"key: 0", &mut spans);
        assert!(spans.contains(&Span::new(0, 3, Class::Key)));
    }
}
