use super::{Class, Lexer, Nesting, Span, quote_end, span};

#[derive(Default)]
pub(super) struct Json<const RECORD: bool> {
    // Each entry says whether the container is an object.
    stack: Nesting<bool>,
    key: bool,
}

impl<const RECORD: bool> Json<RECORD> {
    fn scan_bytes<const EMIT: bool>(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        use Class::{Key, Literal, Number, Punctuation, String};

        let mut at = 0;
        while let Some(&b) = line.get(at) {
            let deep = self.stack.overflow();
            let start = at;
            at += 1;
            let class = match b {
                b'"' => {
                    at = quote_end(line, at, b'"', true).unwrap_or(line.len());
                    let class = if self.key { Key } else { String };
                    self.key = false;
                    class
                }
                b'{' | b'[' => {
                    self.key = b == b'{';
                    self.stack.push(self.key);
                    Punctuation
                }
                b'}' | b']' => {
                    self.stack.pop();
                    self.key = false;
                    Punctuation
                }
                b',' => {
                    self.key = self.stack.last() == Some(&true);
                    Punctuation
                }
                b':' => {
                    self.key = false;
                    Punctuation
                }
                b'-' | b'0'..=b'9' => {
                    while matches!(
                        line.get(at),
                        Some(b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                    ) {
                        at += 1;
                    }
                    self.key = false;
                    Number
                }
                b't' | b'f' | b'n' => {
                    self.key = false;
                    let word: &[u8] = match b {
                        b't' => b"true",
                        b'f' => b"false",
                        _ => b"null",
                    };
                    if !line[start..].starts_with(word) {
                        continue;
                    }
                    at = start + word.len();
                    Literal
                }
                _ => {
                    if !b.is_ascii_whitespace() {
                        self.key = false;
                    }
                    continue;
                }
            };
            if !deep && !self.stack.overflow() {
                span::<EMIT>(spans, start, at, class);
            }
        }
    }
}

impl<const RECORD: bool> Lexer for Json<RECORD> {
    fn scan<const EMIT: bool>(&mut self, line: &[u8], spans: &mut Vec<Span>) {
        if RECORD {
            self.stack.clear();
            self.key = false;
        }
        self.scan_bytes::<EMIT>(line, spans);
    }

    fn skip(&mut self, bytes: &[u8]) {
        // A JSON Lines scanner does not need context between records.
        if RECORD {
            return;
        }
        let bytes = bytes.trim_ascii_end();
        let Some(&last) = bytes.last() else { return };
        let mut quoted = false;
        let mut escape = false;
        let (words, tail) = bytes.as_chunks::<8>();
        for word in words {
            let raw = u64::from_le_bytes(*word);
            let quotes = eq(raw, b'"');
            // Each byte can count up to eight quotes without a carry.
            // Its low bit tells whether it is inside a string.
            let counts = (quotes >> 7).wrapping_mul(u64::from_le_bytes([1; 8]));
            let mut inside = (counts << 7) & HIGH;
            if quoted {
                inside ^= HIGH;
            }
            if escape || inside != 0 && inside & (eq(raw, b'\\') | eq(raw, b'\n')) != 0 {
                self.skip_special(word, &mut quoted, &mut escape);
                continue;
            }
            quoted = inside >> 63 != 0;
            // Brackets and braces differ only in the bits set in 0x26.
            // Check each candidate byte before it changes the stack.
            let mut marks = eq(raw | u64::from_le_bytes([0x26; 8]), 0x7f) & !inside;
            while marks != 0 {
                let at = marks.trailing_zeros() - 7;
                self.container((raw >> at) as u8);
                marks &= marks - 1;
            }
        }
        self.skip_special(tail, &mut quoted, &mut escape);
        // Only the last token can leave an object key pending.
        self.key = !quoted && (last == b'{' || last == b',' && self.stack.last() == Some(&true));
    }
}

impl<const RECORD: bool> Json<RECORD> {
    #[inline]
    fn container(&mut self, b: u8) {
        match b {
            b'{' | b'[' => self.stack.push(b == b'{'),
            b'}' | b']' => {
                self.stack.pop();
            }
            _ => {}
        }
    }

    // Scan bytes with escapes or with a line break in a bad string.
    // A JSON string cannot continue on the next source line.
    fn skip_special(&mut self, bytes: &[u8], quoted: &mut bool, escape: &mut bool) {
        for &b in bytes {
            if b == b'\n' {
                *quoted = false;
                *escape = false;
            } else if *escape {
                *escape = false;
            } else if *quoted {
                *quoted = b != b'"';
                *escape = b == b'\\';
            } else if b == b'"' {
                *quoted = true;
            } else {
                self.container(b);
            }
        }
    }
}

const HIGH: u64 = u64::from_le_bytes([0x80; 8]);
const LOW: u64 = u64::from_le_bytes([0x7f; 8]);

// Set the high bit of each byte equal to the needle.
#[inline]
fn eq(word: u64, needle: u8) -> u64 {
    let diff = word ^ u64::from_le_bytes([needle; 8]);
    !((diff & LOW).wrapping_add(LOW) | diff) & HIGH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_and_jsonl_nesting_have_bounded_capacity() {
        let mut json = Json::<false>::default();
        for _ in 0..4_096 {
            json.skip(b"[\n");
        }
        assert!(json.stack.capacity() <= 1_024);
        let mut spans = Vec::new();
        json.scan::<true>(b"{\"deep\": 0}", &mut spans);
        assert!(spans.is_empty());
        for _ in 0..4_096 {
            json.skip(b"]\n");
        }
        json.scan::<true>(b"{\"key\": 0}", &mut spans);
        assert!(spans.contains(&Span::new(1, 6, Class::Key)));

        let mut jsonl = Json::<true>::default();
        jsonl.scan::<false>(&vec![b'['; 4_096], &mut spans);
        assert!(jsonl.stack.capacity() <= 1_024);
        spans.clear();
        jsonl.scan::<true>(b"{\"key\": 0}", &mut spans);
        assert!(spans.contains(&Span::new(1, 6, Class::Key)));
    }
}
