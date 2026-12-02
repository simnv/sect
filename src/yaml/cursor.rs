//! Byte classes and a cursor over the input, shared by the scanner and the
//! scalar decoder.
//!
//! All positions are byte offsets in the input. A column is the number of
//! bytes from the start of the line: YAML indentation is made of spaces only,
//! so in valid block structure every byte before a column-sensitive token is
//! ASCII and the byte column equals the character column.

/// A syntax error: byte offset and a short message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Error {
    pub offset: usize,
    pub msg: &'static str,
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

pub(crate) const QUOTED_EOF: &str = "found the end of the input inside a quoted scalar";

pub(crate) fn err<T>(offset: usize, msg: &'static str) -> Result<T> {
    Err(Error { offset, msg })
}

const BLANK: u8 = 1; // space, tab
const BREAKZ: u8 = 2; // LF, CR, NUL (the cursor gives NUL at the end)
const FLOW: u8 = 4; // , [ ] { }
const COLON: u8 = 8;
const BOM_START: u8 = 16; // the first byte of a byte-order mark

static CLASS: [u8; 256] = {
    let mut t = [0u8; 256];
    t[b' ' as usize] = BLANK;
    t[b'\t' as usize] = BLANK;
    t[b'\n' as usize] = BREAKZ;
    t[b'\r' as usize] = BREAKZ;
    t[0] = BREAKZ;
    t[b',' as usize] = FLOW;
    t[b'[' as usize] = FLOW;
    t[b']' as usize] = FLOW;
    t[b'{' as usize] = FLOW;
    t[b'}' as usize] = FLOW;
    t[b':' as usize] = COLON;
    t[0xEF] = BOM_START;
    t
};

#[inline]
pub(crate) fn is_blank(c: u8) -> bool {
    CLASS[c as usize] & BLANK != 0
}

#[inline]
pub(crate) fn is_break(c: u8) -> bool {
    c == b'\n' || c == b'\r'
}

/// A line break, or NUL (also the value at the end of the input).
#[inline]
pub(crate) fn is_breakz(c: u8) -> bool {
    CLASS[c as usize] & BREAKZ != 0
}

#[inline]
pub(crate) fn is_blankz(c: u8) -> bool {
    CLASS[c as usize] & (BLANK | BREAKZ) != 0
}

#[inline]
pub(crate) fn is_flow(c: u8) -> bool {
    CLASS[c as usize] & FLOW != 0
}

/// Letters, digits and `-`: the characters of a tag handle.
#[inline]
pub(crate) fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-'
}

/// The characters of a tag suffix (URI characters without `!` and the flow
/// indicators). `%` starts an escape that the caller checks.
#[inline]
pub(crate) fn is_tag_char(c: u8) -> bool {
    is_word(c) || b"#;/?:@&=+$_.~*'()%".contains(&c)
}

/// A position in the input with the start of its line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cursor<'a> {
    pub s: &'a [u8],
    pub pos: usize,
    pub line_start: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(s: &'a [u8], pos: usize, line_start: usize) -> Self {
        Cursor { s, pos, line_start }
    }

    /// The byte at the cursor, or NUL at the end of the input.
    #[inline]
    pub fn peek(&self) -> u8 {
        self.at(0)
    }

    /// The byte `n` places after the cursor, or NUL after the end.
    #[inline]
    pub fn at(&self, n: usize) -> u8 {
        self.s.get(self.pos + n).copied().unwrap_or(0)
    }

    #[inline]
    pub fn at_end(&self) -> bool {
        self.pos >= self.s.len()
    }

    #[inline]
    pub fn col(&self) -> usize {
        self.pos - self.line_start
    }

    /// Skips one line break (CR LF, CR or LF). The caller checks that one is
    /// at the cursor.
    #[inline]
    pub fn skip_break(&mut self) {
        if self.peek() == b'\r' && self.at(1) == b'\n' {
            self.pos += 2;
        } else {
            self.pos += 1;
        }
        self.line_start = self.pos;
    }

    /// Skips spaces.
    #[inline]
    pub fn skip_spaces(&mut self) {
        let s = self.s;
        let mut i = self.pos;
        while i < s.len() && s[i] == b' ' {
            i += 1;
        }
        self.pos = i;
    }

    /// True if only spaces and tabs are between the line start and the
    /// cursor.
    pub fn only_blanks_before(&self) -> bool {
        self.s[self.line_start..self.pos]
            .iter()
            .all(|&c| is_blank(c))
    }

    /// A UTF-8 byte-order mark at the cursor.
    #[inline]
    pub fn is_bom(&self) -> bool {
        self.peek() == 0xEF && self.at(1) == 0xBB && self.at(2) == 0xBF
    }

    /// `---` or `...` followed by a blank, a break or the end.
    pub fn is_document_indicator(&self) -> bool {
        let rest = &self.s[self.pos.min(self.s.len())..];
        (rest.starts_with(b"---") || rest.starts_with(b"...")) && is_blankz(self.at(3))
    }

    /// Moves to the next line break, NUL or end of the input. A byte-order
    /// mark on the way is an error.
    pub fn skip_line(&mut self) -> Result<()> {
        let s = self.s;
        let mut i = self.pos;
        loop {
            while i < s.len() && CLASS[s[i] as usize] & (BREAKZ | BOM_START) == 0 {
                i += 1;
            }
            self.pos = i;
            if i < s.len() && s[i] == 0xEF {
                if self.is_bom() {
                    return err(i, "a byte order mark inside a document");
                }
                i += 1;
                continue;
            }
            return Ok(());
        }
    }

    /// Skips blanks (tabs only if `tabs`) and a comment, up to the line
    /// break. Returns (tabs found, spaces found).
    pub fn skip_ws_to_eol(&mut self, tabs: bool) -> Result<(bool, bool)> {
        let mut found_tabs = false;
        let mut found_spaces = false;
        loop {
            match self.peek() {
                b' ' => {
                    found_spaces = true;
                    self.pos += 1;
                }
                b'\t' if tabs => {
                    found_tabs = true;
                    self.pos += 1;
                }
                b'#' if !found_tabs && !found_spaces => {
                    return err(
                        self.pos,
                        "comments must be separated from other tokens by whitespace",
                    );
                }
                b'#' => self.skip_line()?,
                _ => return Ok((found_tabs, found_spaces)),
            }
        }
    }

    /// Advances over bytes that cannot end a plain scalar: not blank, not a
    /// break, not `:`, not the first byte of a byte-order mark, and (in flow
    /// context) not a flow indicator.
    #[inline]
    pub fn skip_plain_run(&mut self, flow: bool) {
        let stop = BLANK | BREAKZ | COLON | BOM_START | if flow { FLOW } else { 0 };
        let s = self.s;
        let mut i = self.pos;
        while i < s.len() && CLASS[s[i] as usize] & stop == 0 {
            i += 1;
        }
        self.pos = i;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_and_columns() {
        let s = b"a\r\nbc\rd\ne";
        let mut c = Cursor::new(s, 1, 0);
        c.skip_break();
        assert_eq!((c.pos, c.line_start), (3, 3));
        c.pos = 5;
        c.skip_break();
        assert_eq!((c.pos, c.col()), (6, 0));
        c.pos = 7;
        c.skip_break();
        assert_eq!(c.peek(), b'e');
        c.pos = 9;
        assert!(c.at_end());
        assert_eq!(c.peek(), 0);
    }

    #[test]
    fn document_indicators() {
        assert!(Cursor::new(b"---", 0, 0).is_document_indicator());
        assert!(Cursor::new(b"... #", 0, 0).is_document_indicator());
        assert!(!Cursor::new(b"---a", 0, 0).is_document_indicator());
        assert!(!Cursor::new(b"--", 0, 0).is_document_indicator());
    }

    #[test]
    fn comments_need_whitespace() {
        let mut c = Cursor::new(b"#x", 0, 0);
        assert!(c.skip_ws_to_eol(true).is_err());
        let mut c = Cursor::new(b" \t# x\nb", 0, 0);
        assert_eq!(c.skip_ws_to_eol(true), Ok((true, true)));
        assert_eq!(c.peek(), b'\n');
    }
}
