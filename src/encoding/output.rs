use std::io::{self, Write};

use encoding_rs::{Encoder, EncoderResult, Encoding, UTF_8, UTF_16LE};

use super::{InputEncoding, OutputEncoding, bom, is_utf16};

enum Target {
    Raw,
    Utf8,
    Utf16 { little_endian: bool },
    Legacy(Encoder),
}

impl Target {
    fn encoded(encoding: &'static Encoding) -> Self {
        if encoding == UTF_8 {
            Self::Utf8
        } else if is_utf16(encoding) {
            Self::Utf16 {
                little_endian: encoding == UTF_16LE,
            }
        } else {
            Self::Legacy(encoding.new_encoder())
        }
    }
}

/// Transcodes the bytes emitted by the sink, including its metadata.
pub(crate) struct Writer<W> {
    inner: W,
    /// Unset until the first input is read with --output-encoding=same.
    target: Option<Target>,
    mark: Option<&'static [u8]>,
    pending: [u8; 4],
    pending_len: usize,
}

impl<W: Write> Writer<W> {
    pub(crate) fn new(inner: W, mode: OutputEncoding) -> Self {
        let (target, mark) = match mode {
            OutputEncoding::Named(encoding) => (
                Some(Target::encoded(encoding)),
                bom(encoding).filter(|_| is_utf16(encoding)),
            ),
            OutputEncoding::Same => (None, None),
        };
        Self {
            inner,
            target,
            mark,
            pending: [0; 4],
            pending_len: 0,
        }
    }

    pub(crate) fn select(&mut self, input: InputEncoding) -> Option<bool> {
        if self.target.is_none() {
            self.mark = input.mark;
            self.target = Some(if input.encoding == UTF_8 {
                Target::Raw
            } else {
                Target::encoded(input.encoding)
            });
            return Some(input.encoding.is_ascii_compatible());
        }
        None
    }

    pub(crate) fn inner_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Send generated styles to the terminal, outside the transcoder.
    pub(crate) fn style(&mut self, escape: &[u8]) -> io::Result<()> {
        if let Some(mark) = self.mark.take() {
            self.inner.write_all(mark)?;
        }
        if self.pending_len != 0 {
            self.pending_len = 0;
            self.encode("\u{fffd}")?;
        }
        self.inner.write_all(escape)
    }

    pub(crate) fn finish(&mut self) -> io::Result<()> {
        if self.pending_len != 0 {
            self.pending_len = 0;
            self.encode("\u{fffd}")?;
        }
        if let Some(Target::Legacy(encoder)) = &mut self.target {
            encode_legacy(&mut self.inner, encoder, "", true)?;
        }
        Ok(())
    }

    fn encode(&mut self, text: &str) -> io::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        match &mut self.target {
            Some(Target::Legacy(encoder)) => encode_legacy(&mut self.inner, encoder, text, false),
            Some(Target::Utf16 { little_endian }) => {
                encode_utf16(&mut self.inner, text, *little_endian)
            }
            _ => self.inner.write_all(text.as_bytes()),
        }
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let size = bytes.len();
        if size == 0 {
            return Ok(0);
        }
        // Empty selections leave stdout empty, even when a mark is pending.
        if let Some(mark) = self.mark.take() {
            self.inner.write_all(mark)?;
        }
        if matches!(self.target, Some(Target::Raw)) {
            return self.inner.write(bytes);
        }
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
