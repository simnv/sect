//! Adapt streaming serializers to line buffering and legacy output
//! encodings. The serializers emit non-ASCII only in strings and keys
//! that support Unicode escapes.

use std::io::{self, Write};

use encoding_rs::{DecoderResult, EncoderResult, Encoding, UTF_8};

use super::{Output, OutputFormat};
use crate::color::{RESET, StyleWrite};
use crate::highlight::{Class, Theme};

pub(super) enum Target<'a> {
    Plain(&'a mut dyn Write),
    Themed(&'a mut dyn StyleWrite, &'static Theme),
}

impl Target<'_> {
    fn writer(&mut self) -> &mut dyn Write {
        match self {
            Self::Plain(out) => *out,
            Self::Themed(out, _) => *out,
        }
    }
}

pub(super) struct Writer<'a> {
    inner: Target<'a>,
    active: Option<&'static [u8]>,
    encoding: Option<&'static Encoding>,
    json: bool,
    line_buffered: bool,
    pending: [u8; 4],
    pending_len: usize,
}

impl<'a> Writer<'a> {
    pub(super) fn new(inner: Target<'a>, options: &Output) -> Self {
        let encoding = options
            .encoding
            .filter(|&encoding| encoding != UTF_8 && !crate::encoding::is_utf16(encoding));
        Self {
            inner,
            active: None,
            encoding,
            json: options.format == OutputFormat::Json,
            line_buffered: options.line_buffered,
            pending: [0; 4],
            pending_len: 0,
        }
    }

    pub(super) fn themed(&self) -> bool {
        matches!(self.inner, Target::Themed(..))
    }

    pub(super) fn select(&mut self, class: Option<Class>, hit: bool) -> io::Result<()> {
        if let Target::Themed(out, theme) = &mut self.inner {
            let style = if hit {
                Some(theme.hit())
            } else {
                class.map(|class| theme.style(class))
            };
            if style != self.active {
                if self.active.is_some() {
                    out.style(RESET)?;
                }
                if let Some(style) = style {
                    out.style(style)?;
                }
                self.active = style;
            }
        }
        Ok(())
    }

    pub(super) fn plain(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !bytes.starts_with(b"\n") && !bytes.is_empty() {
            self.select(None, false)?;
        }
        self.write_all(bytes)
    }

    pub(super) fn punctuation(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.select(Some(Class::Punctuation), false)?;
        self.write_all(bytes)
    }

    /// Write punctuation and whitespace from a JSON formatter.
    pub(super) fn layout(&mut self) -> Layout<'_, 'a> {
        self.layout_hit(false)
    }

    pub(super) fn layout_hit(&mut self, hit: bool) -> Layout<'_, 'a> {
        Layout(self, hit)
    }

    fn emit(&mut self, data: &[u8]) -> io::Result<()> {
        if self.line_buffered || self.themed() {
            for line in data.split_inclusive(|&byte| byte == b'\n') {
                if let Some(content) = line.strip_suffix(b"\n") {
                    self.inner.writer().write_all(content)?;
                    if let Target::Themed(out, _) = &mut self.inner {
                        out.style(RESET)?;
                        self.active = None;
                    }
                    self.inner.writer().write_all(b"\n")?;
                    if self.line_buffered {
                        self.inner.writer().flush()?;
                    }
                } else {
                    self.inner.writer().write_all(line)?;
                }
            }
        } else {
            self.inner.writer().write_all(data)?;
        }
        Ok(())
    }

    fn mapped(&mut self, data: &str, encoding: &'static Encoding) -> io::Result<()> {
        let mut start = 0;
        for (index, ch) in data.char_indices().filter(|(_, ch)| !ch.is_ascii()) {
            let end = index + ch.len_utf8();
            if !round_trips(&data[index..end], encoding) {
                self.emit(&data.as_bytes()[start..index])?;
                let cp = ch as u32;
                if cp <= 0xffff {
                    write!(self.inner.writer(), "\\u{cp:04x}")?;
                } else if !self.json {
                    write!(self.inner.writer(), "\\U{cp:08x}")?;
                } else {
                    let cp = cp - 0x10000;
                    write!(
                        self.inner.writer(),
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (cp >> 10),
                        0xdc00 + (cp & 0x3ff)
                    )?;
                }
                start = end;
            }
        }
        self.emit(&data.as_bytes()[start..])
    }
}

pub(super) struct Layout<'w, 'a>(&'w mut Writer<'a>, bool);

impl Write for Layout<'_, '_> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let size = bytes.len();
        if !self.0.themed() {
            self.0.write_all(bytes)?;
            return Ok(size);
        }
        while let Some(first) = bytes.first() {
            let whitespace = first.is_ascii_whitespace();
            let end = bytes
                .iter()
                .position(|b| b.is_ascii_whitespace() != whitespace)
                .unwrap_or(bytes.len());
            if whitespace {
                self.0.plain(&bytes[..end])?;
            } else if self.1 {
                self.0.select(Some(Class::Punctuation), true)?;
                self.0.write_all(&bytes[..end])?;
            } else {
                self.0.punctuation(&bytes[..end])?;
            }
            bytes = &bytes[end..];
        }
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn round_trips(scalar: &str, encoding: &'static Encoding) -> bool {
    let mut encoded = [0; 16];
    let (result, read, written) =
        encoding
            .new_encoder()
            .encode_from_utf8_without_replacement(scalar, &mut encoded, true);
    if result != EncoderResult::InputEmpty || read != scalar.len() {
        return false;
    }
    // Mappable does not mean reversible: Shift_JIS encodes U+00A5 as an
    // ASCII backslash, U+203E as a tilde, and U+2212 as U+FF0D.
    let mut decoded = [0; 16];
    let (result, read, decoded_len) = encoding
        .new_decoder_without_bom_handling()
        .decode_to_utf8_without_replacement(&encoded[..written], &mut decoded, true);
    result == DecoderResult::InputEmpty
        && read == written
        && &decoded[..decoded_len] == scalar.as_bytes()
}

impl Write for Writer<'_> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let size = bytes.len();
        let Some(encoding) = self.encoding else {
            self.emit(bytes)?;
            return Ok(size);
        };
        while self.pending_len != 0 && !bytes.is_empty() {
            let mut prefix = self.pending;
            prefix[self.pending_len] = bytes[0];
            self.pending_len += 1;
            bytes = &bytes[1..];
            match std::str::from_utf8(&prefix[..self.pending_len]) {
                Ok(text) => {
                    self.pending_len = 0;
                    self.mapped(text, encoding)?;
                }
                Err(error) if error.error_len().is_none() => self.pending = prefix,
                Err(error) => return Err(io::Error::new(io::ErrorKind::InvalidData, error)),
            }
        }
        if !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(text) => self.mapped(text, encoding)?,
                Err(error) if error.error_len().is_none() => {
                    let (valid, incomplete) = bytes.split_at(error.valid_up_to());
                    self.mapped(
                        std::str::from_utf8(valid).expect("valid UTF-8 prefix"),
                        encoding,
                    )?;
                    self.pending[..incomplete.len()].copy_from_slice(incomplete);
                    self.pending_len = incomplete.len();
                }
                Err(error) => return Err(io::Error::new(io::ErrorKind::InvalidData, error)),
            }
        }
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.writer().flush()
    }
}
