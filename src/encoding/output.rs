use std::io::{self, Write};

use encoding_rs::{Encoder, EncoderResult, Encoding, REPLACEMENT, UTF_8, UTF_16LE};

use super::{OutputEncoding, is_utf16};

/// Transcodes the bytes emitted by the sink, including its metadata.
pub(crate) struct Writer<W> {
    inner: W,
    mode: OutputEncoding,
    requested: &'static Encoding,
    active: Option<&'static Encoding>,
    encoder: Option<Encoder>,
    pending: [u8; 4],
    pending_len: usize,
}

impl<W: Write> Writer<W> {
    pub(crate) fn new(inner: W, mode: OutputEncoding) -> Self {
        Self {
            inner,
            mode,
            requested: match mode {
                OutputEncoding::Named(encoding) => encoding,
                OutputEncoding::Same => UTF_8,
            },
            active: None,
            encoder: None,
            pending: [0; 4],
            pending_len: 0,
        }
    }

    pub(crate) fn select(&mut self, input: &'static Encoding) {
        if self.mode == OutputEncoding::Same {
            self.requested = input;
        }
    }

    /// Delay transitions until the sink emits something for the input.
    fn start(&mut self) -> io::Result<()> {
        // WHATWG's replacement encoding has a decoder only.
        let encoding = if self.requested == REPLACEMENT {
            UTF_8
        } else {
            self.requested
        };
        if self.active == Some(encoding) {
            return Ok(());
        }
        self.finish()?;
        if is_utf16(encoding) {
            self.inner.write_all(if encoding == UTF_16LE {
                b"\xff\xfe"
            } else {
                b"\xfe\xff"
            })?;
        } else if encoding != UTF_8 {
            self.encoder = Some(encoding.new_encoder());
        }
        self.active = Some(encoding);
        Ok(())
    }

    pub(crate) fn finish(&mut self) -> io::Result<()> {
        if self.pending_len != 0 {
            self.pending_len = 0;
            self.encode("\u{fffd}")?;
        }
        if let Some(mut encoder) = self.encoder.take() {
            encode_legacy(&mut self.inner, &mut encoder, "", true)?;
        }
        Ok(())
    }

    fn encode(&mut self, text: &str) -> io::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        if let Some(encoder) = &mut self.encoder {
            encode_legacy(&mut self.inner, encoder, text, false)
        } else if let Some(encoding) = self.active.filter(|encoding| is_utf16(encoding)) {
            encode_utf16(&mut self.inner, text, encoding == UTF_16LE)
        } else {
            self.inner.write_all(text.as_bytes())
        }
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let size = bytes.len();
        if size == 0 {
            return Ok(0);
        }
        self.start()?;
        while self.pending_len != 0 && !bytes.is_empty() {
            let mut prefix = self.pending;
            prefix[self.pending_len] = bytes[0];
            match std::str::from_utf8(&prefix[..self.pending_len + 1]) {
                Ok(text) => {
                    self.pending_len = 0;
                    self.encode(text)?;
                }
                Err(e) if e.error_len().is_none() => {
                    self.pending = prefix;
                    self.pending_len += 1;
                }
                Err(_) => {
                    self.pending_len = 0;
                    self.encode("\u{fffd}")?;
                    // This byte can begin the next character.
                    continue;
                }
            }
            bytes = &bytes[1..];
        }
        while !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(text) => {
                    self.encode(text)?;
                    break;
                }
                Err(e) => {
                    let (valid, tail) = bytes.split_at(e.valid_up_to());
                    self.encode(std::str::from_utf8(valid).expect("a valid UTF-8 prefix"))?;
                    let Some(bad) = e.error_len() else {
                        self.pending[..tail.len()].copy_from_slice(tail);
                        self.pending_len = tail.len();
                        break;
                    };
                    self.encode("\u{fffd}")?;
                    bytes = &tail[bad..];
                }
            }
        }
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn encode_legacy(
    out: &mut impl Write,
    encoder: &mut Encoder,
    mut text: &str,
    last: bool,
) -> io::Result<()> {
    let mut buffer = [0; 4096];
    loop {
        let (result, read, written) =
            encoder.encode_from_utf8_without_replacement(text, &mut buffer, last);
        out.write_all(&buffer[..written])?;
        match result {
            EncoderResult::InputEmpty => return Ok(()),
            EncoderResult::OutputFull => {}
            // The ISO-2022-JP encoder returns to ASCII before Unmappable.
            EncoderResult::Unmappable(_) => out.write_all(b"?")?,
        }
        text = &text[read..];
    }
}

fn encode_utf16(out: &mut impl Write, text: &str, little_endian: bool) -> io::Result<()> {
    let mut buffer = [0; 4096];
    let mut used = 0;
    for unit in text.encode_utf16() {
        let bytes = if little_endian {
            unit.to_le_bytes()
        } else {
            unit.to_be_bytes()
        };
        buffer[used..used + 2].copy_from_slice(&bytes);
        used += 2;
        if used == buffer.len() {
            out.write_all(&buffer)?;
            used = 0;
        }
    }
    out.write_all(&buffer[..used])
}
