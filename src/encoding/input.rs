use std::io::{self, Read, Write};
use std::ops::Range;

use encoding_rs::{CoderResult, Decoder, Encoding, UTF_8};

use crate::sink::Sink;
use crate::text::{Error, Text};

use super::{InputEncoding, bom, is_utf16};

/// Keeps the decoder and read-ahead for one source. In particular, a second
/// stdin operand after --until continues the same decoder.
#[derive(Default)]
pub(crate) struct Input {
    encoding: Option<InputEncoding>,
    decoder: Option<Decode>,
}

impl Input {
    pub(crate) fn process<R: Read, W: Write>(
        &mut self,
        mut source: R,
        forced: Option<&'static Encoding>,
        rest: &mut Vec<u8>,
        text: &mut Text<'_>,
        sink: &mut Sink<W>,
        select_output: impl FnOnce(&mut W, InputEncoding),
    ) -> Result<(), Error> {
        let mut prefetched = 0;
        let input_encoding = match self.encoding {
            Some(encoding) => encoding,
            None => {
                let buf = text.input_prefix();
                let (read, marked) = probe(&mut source, buf).map_err(Error::Input)?;
                let encoding = match (forced, marked) {
                    (Some(forced), Some(marked)) if is_utf16(forced) && is_utf16(marked) => marked,
                    (forced, marked) => forced.or(marked).unwrap_or(UTF_8),
                };
                let mark = marked
                    .filter(|&m| m == encoding || (m == UTF_8 && !is_utf16(encoding)))
                    .and_then(bom);
                let prefix = if mark.is_some() { &[] } else { &buf[..read] };
                if encoding == UTF_8 {
                    prefetched = prefix.len();
                } else {
                    self.decoder = Some(Decode::new(encoding, prefix));
                }
                let info = InputEncoding { encoding, mark };
                self.encoding = Some(info);
                info
            }
        };
        select_output(sink.writer_mut(), input_encoding);
        if let Some(decoder) = &mut self.decoder {
            let mut reader = Decoded { decoder, source };
            text.process(&mut reader, rest, sink)?;
            // Return EOF to the text engine first so it can process the last
            // line of the valid prefix, even when it has no LF.
            if reader.incomplete() {
                sink.flush().map_err(Error::Output)?;
                return Err(Error::Input(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "incomplete UTF-16 code unit at end of input",
                )));
            }
            Ok(())
        } else {
            text.process_prefetched(source, rest, prefetched, sink)
        }
    }
}

/// Read only the possible BOM, directly into the text engine's read buffer.
/// The byte path will read into the same allocation immediately after it.
fn probe(source: &mut impl Read, buf: &mut [u8]) -> io::Result<(usize, Option<&'static Encoding>)> {
    let mut read = 0;
    while matches!(&buf[..read], [] | [0xff | 0xfe | 0xef] | [0xef, 0xbb]) {
        if read_retry(source, &mut buf[read..read + 1])? == 0 {
            break;
        }
        read += 1;
    }
    Ok((read, Encoding::for_bom(&buf[..read]).map(|(e, _)| e)))
}

fn read_retry(source: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match source.read(buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

const CHUNK: usize = 8 * 1024;
// At most four UTF-8 bytes per input byte, with room for decoder state.
const DECODED_CAPACITY: usize = 4 * CHUNK + 32;

struct Decode {
    decoder: Decoder,
    encoded: Box<[u8]>,
    utf8: Box<[u8]>,
    available: Range<usize>,
    /// Bytes left to decode from the current read, if the decoder has not
    /// returned InputEmpty yet.
    queued: Option<Range<usize>>,
    // The initial prefix or one byte of an unfinished UTF-16 code unit.
    held: usize,
    eof: bool,
    incomplete: bool,
}

impl Decode {
    fn new(encoding: &'static Encoding, prefix: &[u8]) -> Self {
        let mut encoded = vec![0; CHUNK].into_boxed_slice();
        encoded[..prefix.len()].copy_from_slice(prefix);
        Self {
            decoder: encoding.new_decoder_without_bom_handling(),
            encoded,
            utf8: vec![0; DECODED_CAPACITY].into_boxed_slice(),
            available: 0..0,
            queued: None,
            held: prefix.len(),
            eof: false,
            incomplete: false,
        }
    }
}

struct Decoded<'a, R> {
    decoder: &'a mut Decode,
    source: R,
}

impl<R> Decoded<'_, R> {
    fn incomplete(&mut self) -> bool {
        std::mem::take(&mut self.decoder.incomplete)
    }
}

impl<R: Read> Read for Decoded<'_, R> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let d = &mut self.decoder;
        if dst.is_empty() {
            return Ok(0);
        }
        while d.available.is_empty() {
            let queued = if let Some(queued) = d.queued.take() {
                queued
            } else {
                if d.eof {
                    d.incomplete = d.held != 0;
                    d.held = 0;
                    return Ok(0);
                }
                let read = read_retry(&mut self.source, &mut d.encoded[d.held..])?;
                let filled = d.held + read;
                d.held = if is_utf16(d.decoder.encoding()) {
                    filled % 2
                } else {
                    0
                };
                d.eof = read == 0;
                0..filled - d.held
            };
            let (result, consumed, written, _) =
                d.decoder
                    .decode_to_utf8(&d.encoded[queued.clone()], &mut d.utf8, d.eof);
            match result {
                CoderResult::InputEmpty if d.held != 0 => d.encoded[0] = d.encoded[queued.end],
                CoderResult::InputEmpty => {}
                CoderResult::OutputFull => d.queued = Some(queued.start + consumed..queued.end),
            }
            d.available = 0..written;
        }
        let len = d.available.len().min(dst.len());
        let end = d.available.start + len;
        dst[..len].copy_from_slice(&d.utf8[d.available.start..end]);
        d.available.start = end;
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::{UTF_16LE, WINDOWS_1251};

    #[test]
    fn decoder_keeps_input_when_its_output_buffer_fills() {
        let mut decode = Decode::new(WINDOWS_1251, &[]);
        decode.utf8 = vec![0; 4].into_boxed_slice();
        let mut out = String::new();
        Decoded {
            decoder: &mut decode,
            source: &b"\xcf\xf0\xe8\xe2\xe5\xf2\r\n"[..],
        }
        .read_to_string(&mut out)
        .unwrap();
        assert_eq!(out, "Привет\r\n");
    }

    #[test]
    fn decoder_preserves_surrogates_across_reads_and_replaces_unpaired_ones() {
        let mut data = "💡".encode_utf16().collect::<Vec<_>>();
        data.extend([0xd800, b'\n'.into()]);
        let data = data
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let mut decode = Decode::new(UTF_16LE, &[]);
        let source = data
            .chunks(1)
            .fold(Box::new(io::empty()) as Box<dyn Read>, |reader, byte| {
                Box::new(reader.chain(byte))
            });
        let mut out = String::new();
        Decoded {
            decoder: &mut decode,
            source,
        }
        .read_to_string(&mut out)
        .unwrap();
        assert_eq!(out, "💡�\n");
    }

    #[test]
    fn input_error_keeps_only_complete_decoded_lines() {
        struct ReadError;
        impl Read for ReadError {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::ConnectionReset.into())
            }
        }

        let data = &b"\xff\xfea\0\n\0b\0"[..];
        let mut text = Text::new(crate::text::TextOptions {
            section: None,
            select: crate::text::Select::Own,
            invert: false,
            begin: None,
            until: None,
            tab_width: 4,
        });
        let mut out = Vec::new();
        let mut sink = Sink::new(&mut out, crate::sink::SinkOptions::default());
        let result = Input::default().process(
            data.chain(ReadError),
            None,
            &mut Vec::new(),
            &mut text,
            &mut sink,
            |_, _| {},
        );
        assert!(
            matches!(result, Err(Error::Input(e)) if e.kind() == io::ErrorKind::ConnectionReset)
        );
        assert_eq!(out, b"a\n");
    }
}
