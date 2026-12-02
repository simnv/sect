//! Adapt streaming serializers to line buffering and legacy output
//! encodings. The serializers emit non-ASCII only in strings and keys
//! that support Unicode escapes.

use std::io::{self, Write};

use encoding_rs::{DecoderResult, EncoderResult, Encoding, UTF_8};

use super::{Output, OutputFormat};

pub(super) struct Writer<'a> {
    inner: &'a mut dyn Write,
    encoding: Option<&'static Encoding>,
    json: bool,
    line_buffered: bool,
    pending: [u8; 4],
    pending_len: usize,
}

impl<'a> Writer<'a> {
    pub(super) fn new(inner: &'a mut dyn Write, options: &Output) -> Self {
        let encoding = options
            .encoding
            .filter(|&encoding| encoding != UTF_8 && !crate::encoding::is_utf16(encoding));
        Self {
            inner,
            encoding,
            json: options.format == OutputFormat::Json,
            line_buffered: options.line_buffered,
            pending: [0; 4],
            pending_len: 0,
        }
    }

    fn emit(&mut self, data: &[u8]) -> io::Result<()> {
        if self.line_buffered {
            for line in data.split_inclusive(|&byte| byte == b'\n') {
                self.inner.write_all(line)?;
                if line.ends_with(b"\n") {
                    self.inner.flush()?;
                }
            }
        } else {
            self.inner.write_all(data)?;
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
                    write!(self.inner, "\\u{cp:04x}")?;
                } else if !self.json {
                    write!(self.inner, "\\U{cp:08x}")?;
                } else {
                    let cp = cp - 0x10000;
                    write!(
                        self.inner,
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
        self.inner.flush()
    }
}
