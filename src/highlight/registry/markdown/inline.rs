//! Inline Markdown on one line: code spans, emphasis, strong, links,
//! images, autolinks, bare URLs, HTML comments and table pipes.
//!
//! All steps are linear in the line length:
//! - A code span opener finds its closer in a table of the next backtick
//!   run of the same length.
//! - Brackets and parentheses match with stacks.
//! - Emphasis uses the CommonMark delimiter algorithm with its lower bounds
//!   for the opener search.
//! - Emphasis depth uses difference arrays, so that nested ranges do not
//!   paint the same bytes again.
//! - Links that are inside other links are not painted again.

use crate::highlight::Class;

#[derive(Clone, Copy)]
pub(super) struct Options {
    /// Find emphasis and strong. A heading keeps its own class.
    pub emphasis: bool,
    /// Color `|` as table punctuation.
    pub pipes: bool,
}

const NONE: usize = usize::MAX;

struct Delim {
    byte: u8,
    start: usize,
    len: usize,
    /// The bytes that are not matched yet. An opener uses them from its
    /// end, a closer from its start.
    left: usize,
    closed: usize,
    can_open: bool,
    can_close: bool,
    prev: usize,
}

struct Bracket {
    at: usize,
    slot: usize,
    /// The slot of a link text that ends just before this bracket.
    link: usize,
}

struct Link {
    open: usize,
    /// The end of the link text. Its target starts at the next byte.
    text_end: usize,
    /// Zero if the link has no target.
    end: usize,
}

#[derive(Default)]
pub(super) struct Inline {
    /// Backtick runs: start and length, and the index of the next run with
    /// the same length.
    ticks: Vec<(usize, usize, usize)>,
    last: Vec<usize>,
    delims: Vec<Delim>,
    brackets: Vec<Bracket>,
    parens: Vec<Bracket>,
    links: Vec<Link>,
    marks: Vec<(usize, usize, Class)>,
    depth: Vec<(i32, i32)>,
    #[cfg(test)]
    link_visits: usize,
    #[cfg(test)]
    opener_visits: usize,
}

/// Bytes that can start inline syntax.
const SPECIAL: [bool; 256] = {
    let mut table = [false; 256];
    let bytes = b"\\`*_[]()<h|";
    let mut i = 0;
    while i < bytes.len() {
        table[bytes[i] as usize] = true;
        i += 1;
    }
    table
};

/// The slot of the bracket that closes just before `at`.
fn after(closed: (usize, usize), at: usize) -> usize {
    if closed.0 != NONE && closed.0 + 1 == at {
        closed.1
    } else {
        NONE
    }
}

fn space(byte: Option<u8>) -> bool {
    byte.is_none_or(|b| b.is_ascii_whitespace())
}

fn punct(byte: Option<u8>) -> bool {
    byte.is_some_and(|b| b.is_ascii_punctuation())
}

impl Inline {
    /// Paint the inline syntax of `text[from..]`.
    pub(super) fn scan(
        &mut self,
        text: &[u8],
        from: usize,
        options: Options,
        paint: &mut [Option<Class>],
    ) {
        self.ticks(text, from);
        self.delims.clear();
        self.brackets.clear();
        self.parens.clear();
        self.links.clear();
        self.marks.clear();

        let mut tick = 0;
        // The last `]` that closed a bracket, and the slot of its `[`.
        let mut closed_bracket = (NONE, NONE);
        let mut comments = true;
        let mut at = from;
        while at < text.len() {
            let byte = text[at];
            if !SPECIAL[usize::from(byte)] || byte == b'|' && !options.pipes {
                at += 1;
                continue;
            }
            match byte {
                b'\\' => {
                    at += if punct(text.get(at + 1).copied()) { 2 } else { 1 };
                }
                b'`' => {
                    let Some(&(_, len, next)) = self.ticks.get(tick).filter(|t| t.0 == at)
                    else {
                        at += 1;
                        continue;
                    };
                    if next == NONE {
                        tick += 1;
                        at += len;
                    } else {
                        let (close, close_len, _) = self.ticks[next];
                        self.marks.push((at, close + close_len, Class::Code));
                        tick = next + 1;
                        at = close + close_len;
                    }
                }
                b'*' | b'_' => {
                    let len = text[at..].iter().take_while(|&&b| b == byte).count();
                    if options.emphasis {
                        self.delim(text, from, at, len);
                    }
                    at += len;
                }
                b'[' => {
                    let link = after(closed_bracket, at);
                    let slot = self.links.len();
                    self.links.push(Link { open: at, text_end: 0, end: 0 });
                    self.brackets.push(Bracket { at, slot, link });
                    at += 1;
                }
                b']' => {
                    closed_bracket = (NONE, NONE);
                    if let Some(open) = self.brackets.pop() {
                        closed_bracket = (at, open.slot);
                        self.close_link(open, at);
                    }
                    at += 1;
                }
                b'(' => {
                    let link = after(closed_bracket, at);
                    self.parens.push(Bracket { at, slot: NONE, link });
                    at += 1;
                }
                b')' => {
                    if let Some(open) = self.parens.pop() {
                        self.close_link(open, at);
                    }
                    at += 1;
                }
                b'<' => match self.angle(text, at, &mut comments) {
                    Some((end, class)) => {
                        self.marks.push((at, end, class));
                        at = end;
                    }
                    None => at += 1,
                },
                b'h' => match url(text, from, at) {
                    Some(end) => {
                        self.marks.push((at, end, Class::Url));
                        at = end;
                    }
                    None => at += 1,
                },
                _ => {
                    self.marks.push((at, at + 1, Class::Punctuation));
                    at += 1;
                }
            }
            while self.ticks.get(tick).is_some_and(|t| t.0 < at) {
                tick += 1;
            }
        }

        if !self.delims.is_empty() {
            self.emphasis(text.len(), paint);
        }
        // A URL in a link target keeps the link class. Code and comments
        // in a link text keep their own class.
        let urls = |&&(_, _, class): &&(usize, usize, Class)| class == Class::Url;
        for &(start, end, class) in self.marks.iter().filter(urls) {
            paint[start..end].fill(Some(class));
        }
        self.paint_links(text, paint);
        for &(start, end, class) in self.marks.iter().filter(|m| !urls(m)) {
            paint[start..end].fill(Some(class));
        }
    }

    /// Find the backtick runs and, for each run, the next run of the same
    /// length. A backtick after a backslash is not part of a run.
    fn ticks(&mut self, text: &[u8], from: usize) {
        self.ticks.clear();
        let mut at = from;
        let mut longest = 0;
        while let Some(i) = memchr::memchr2(b'`', b'\\', &text[at..]) {
            at += i;
            if text[at] == b'\\' {
                at += if punct(text.get(at + 1).copied()) { 2 } else { 1 };
                continue;
            }
            let len = text[at..].iter().take_while(|&&b| b == b'`').count();
            self.ticks.push((at, len, NONE));
            longest = longest.max(len);
            at += len;
        }
        if self.ticks.is_empty() {
            return;
        }
        self.last.clear();
        self.last.resize(longest + 1, NONE);
        for i in (0..self.ticks.len()).rev() {
            let len = self.ticks[i].1;
            self.ticks[i].2 = self.last[len];
            self.last[len] = i;
        }
    }

    /// Add a delimiter run with the flanking rules of CommonMark.
    fn delim(&mut self, text: &[u8], from: usize, at: usize, len: usize) {
        let before = (at > from).then(|| text[at - 1]);
        let after = text.get(at + len).copied();
        let left = !space(after) && (!punct(after) || space(before) || punct(before));
        let right = !space(before) && (!punct(before) || space(after) || punct(after));
        let byte = text[at];
        let (can_open, can_close) = if byte == b'*' {
            (left, right)
        } else {
            (left && (!right || punct(before)), right && (!left || punct(after)))
        };
        if !can_open && !can_close {
            return;
        }
        let prev = self.delims.len().checked_sub(1).unwrap_or(NONE);
        self.delims.push(Delim {
            byte,
            start: at,
            len,
            left: len,
            closed: at,
            can_open,
            can_close,
            prev,
        });
    }

    /// Match the delimiters (CommonMark "process emphasis") and paint the
    /// emphasis and strong ranges.
    fn emphasis(&mut self, len: usize, paint: &mut [Option<Class>]) {
        #[cfg(test)]
        {
            self.opener_visits = 0;
        }
        self.depth.clear();
        self.depth.resize(len + 1, (0, 0));
        let mut any = false;
        // The lowest opener index to look at, for each closer kind.
        let mut bottom = [0usize; 12];
        let count = self.delims.len();
        for closer in 0..count {
            while self.delims[closer].can_close && self.delims[closer].left > 0 {
                let c = &self.delims[closer];
                let kind = usize::from(c.byte == b'_') * 6
                    + usize::from(c.can_open) * 3
                    + c.len % 3;
                let mut opener = c.prev;
                let mut found = NONE;
                while opener != NONE && opener >= bottom[kind] {
                    #[cfg(test)]
                    {
                        self.opener_visits += 1;
                    }
                    let o = &self.delims[opener];
                    let odd = (o.can_close || c.can_open)
                        && (o.len + c.len).is_multiple_of(3)
                        && !(o.len.is_multiple_of(3) && c.len.is_multiple_of(3));
                    if o.byte == c.byte && o.can_open && o.left > 0 && !odd {
                        found = opener;
                        break;
                    }
                    opener = o.prev;
                }
                if found == NONE {
                    bottom[kind] = closer;
                    break;
                }
                let used = if self.delims[found].left >= 2 && self.delims[closer].left >= 2 {
                    2
                } else {
                    1
                };
                let o = &mut self.delims[found];
                o.left -= used;
                let start = o.start + o.left;
                let o_prev = o.prev;
                let o_empty = o.left == 0;
                let c = &mut self.delims[closer];
                c.left -= used;
                c.closed += used;
                let end = c.closed;
                // Remove the delimiters between the opener and the closer.
                c.prev = if o_empty { o_prev } else { found };
                let slot = if used == 2 {
                    &mut self.depth[start].1
                } else {
                    &mut self.depth[start].0
                };
                *slot += 1;
                if used == 2 {
                    self.depth[end].1 -= 1;
                } else {
                    self.depth[end].0 -= 1;
                }
                any = true;
            }
            let c = &self.delims[closer];
            if (c.left == 0 || !c.can_open) && closer + 1 < count {
                self.delims[closer + 1].prev = self.delims[closer].prev;
            }
        }
        if !any {
            return;
        }
        let (mut em, mut strong) = (0, 0);
        for (at, cell) in paint.iter_mut().enumerate() {
            em += self.depth[at].0;
            strong += self.depth[at].1;
            if strong > 0 {
                *cell = Some(Class::Strong);
            } else if em > 0 {
                *cell = Some(Class::Emphasis);
            }
        }
    }

    fn close_link(&mut self, target: Bracket, end: usize) {
        if target.link != NONE {
            let link = &mut self.links[target.link];
            link.text_end = target.at - 1;
            link.end = end;
        }
    }

    /// Visit the slots in opening order. Do not paint overlapping links.
    fn paint_links(&mut self, text: &[u8], paint: &mut [Option<Class>]) {
        let mut done = 0;
        for link in &self.links {
            #[cfg(test)]
            {
                self.link_visits += 1;
            }
            if link.end == 0 || link.open < done {
                continue;
            }
            if link.open > 0 && text[link.open - 1] == b'!' {
                paint[link.open - 1] = Some(Class::Punctuation);
            }
            paint[link.open] = Some(Class::Punctuation);
            paint[link.open + 1..link.text_end].fill(Some(Class::Link));
            paint[link.text_end] = Some(Class::Punctuation);
            paint[link.text_end + 1] = Some(Class::Punctuation);
            paint[link.text_end + 2..link.end].fill(Some(Class::Link));
            paint[link.end] = Some(Class::Punctuation);
            done = link.end + 1;
        }
    }

    /// An autolink (`<scheme:...>`, `<user@host>`) or an HTML comment.
    fn angle(&self, text: &[u8], at: usize, comments: &mut bool) -> Option<(usize, Class)> {
        let rest = &text[at + 1..];
        if rest.starts_with(b"!--") {
            if !*comments {
                return None;
            }
            // `<!-->` and `<!--->` are complete comments.
            return match memchr::memmem::find(&text[at + 2..], b"-->") {
                Some(i) => Some((at + 2 + i + 3, Class::Comment)),
                None => {
                    // No later comment on this line can close.
                    *comments = false;
                    None
                }
            };
        }
        let scheme = rest
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
            .count();
        if (2..=32).contains(&scheme)
            && rest[0].is_ascii_alphabetic()
            && rest.get(scheme) == Some(&b':')
        {
            let body = rest[scheme..]
                .iter()
                .take_while(|&&b| b > b' ' && b != b'<' && b != b'>' && b != 0x7f)
                .count();
            if rest.get(scheme + body) == Some(&b'>') {
                return Some((at + 1 + scheme + body + 1, Class::Url));
            }
            return None;
        }
        let local = rest
            .iter()
            .take_while(|&&b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b))
            .count();
        if local == 0 || rest.get(local) != Some(&b'@') {
            return None;
        }
        let host = rest[local + 1..]
            .iter()
            .take_while(|&&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
            .count();
        (host > 0 && rest.get(local + 1 + host) == Some(&b'>'))
            .then_some((at + 1 + local + 1 + host + 1, Class::Url))
    }
}

/// The end of a bare `http://` or `https://` URL (a GFM extension).
fn url(text: &[u8], from: usize, at: usize) -> Option<usize> {
    if at > from && !matches!(text[at - 1], b' ' | b'\t' | b'(' | b'*' | b'_' | b'~') {
        return None;
    }
    let rest = &text[at..];
    let scheme = if rest.starts_with(b"https://") {
        8
    } else if rest.starts_with(b"http://") {
        7
    } else {
        return None;
    };
    let mut end = at
        + scheme
        + rest[scheme..]
            .iter()
            .take_while(|&&b| b > b' ' && b != b'<' && b != 0x7f)
            .count();
    let open = text[at..end].iter().filter(|&&b| b == b'(').count();
    let mut close = text[at..end].iter().filter(|&&b| b == b')').count();
    while end > at + scheme {
        match text[end - 1] {
            b'.' | b',' | b':' | b';' | b'!' | b'?' | b'"' | b'\'' | b'*' | b'_' | b'~' => {}
            b')' if close > open => close -= 1,
            _ => break,
        }
        end -= 1;
    }
    (end > at + scheme).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_pass_visits_each_opening_bracket_once() {
        let unit = b"[[nested](inner)](outer) [next][ref] ";
        let count = 2_048;
        let text = unit.repeat(count);
        let mut inline = Inline::default();
        let mut paint = vec![None; text.len()];
        inline.scan(&text, 0, Options { emphasis: true, pipes: false }, &mut paint);
        assert_eq!(paint[1], Some(Class::Link));
        assert_eq!(paint[9], Some(Class::Link));
        assert_eq!(paint[26], Some(Class::Link));
        assert_eq!(paint[0], Some(Class::Punctuation));
        assert!(inline.link_visits <= 5 * count, "{} link visits", inline.link_visits);
    }

    #[test]
    fn emphasis_checks_a_linear_number_of_openers() {
        for n in [2_048, 16_384] {
            let mut inline = Inline::default();
            let mut text = b"*a _a **a __a ".repeat(n);
            text.extend(b"close* close_ close** close__ ".repeat(n));
            let mut paint = vec![None; text.len()];
            inline.scan(&text, 0, Options { emphasis: true, pipes: false }, &mut paint);
            assert!(paint.contains(&Some(Class::Emphasis)));
            assert!((n..=text.len()).contains(&inline.opener_visits), "{} opener visits", inline.opener_visits);
        }
    }
}
