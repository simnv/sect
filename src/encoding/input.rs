use std::io::{self, Read, Write};
use std::ops::Range;

use encoding_rs::{CoderResult, Decoder, Encoding, UTF_8};

use crate::sink::Sink;
use crate::text::{Error, Text};

use super::is_utf16;

/// Keeps the decoder and read-ahead for one source. In particular, a second
/// stdin operand after --until continues the same decoder.
#[derive(Default)]
pub(crate) struct Input {
    initialized: bool,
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
        select_output: impl FnOnce(&mut W, &'static Encoding),
    ) -> Result<(), Error> {
        let mut prefetched = 0;
        if !self.initialized {
            if let Some(encoding) = forced.filter(|e| *e != UTF_8 && !is_utf16(e)) {
                self.decoder = Some(Decode::new(encoding, &[]));
            } else {
                let buf = text.input_prefix();
                let (read, bom) = probe(&mut source, buf).map_err(Error::Input)?;
                let encoding = forced.or(bom).unwrap_or(UTF_8);
                // Only consume the mark when it agrees with the chosen encoding.
                let prefix = if bom == Some(encoding) {
                    &[]
                } else {
                    &buf[..read]
                };
                if encoding == UTF_8 {
                    prefetched = prefix.len();
                } else {
                    self.decoder = Some(Decode::new(encoding, prefix));
                }
            }
            self.initialized = true;
        }
        if let Some(decoder) = &mut self.decoder {
            select_output(sink.writer_mut(), decoder.decoder.encoding());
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
            select_output(sink.writer_mut(), UTF_8);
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
            let usable = filled - d.held;
            d.eof = read == 0;
            let (result, consumed, written, _) =
                d.decoder
                    .decode_to_utf8(&d.encoded[..usable], &mut d.utf8, d.eof);
            debug_assert_eq!(result, CoderResult::InputEmpty);
            debug_assert_eq!(consumed, usable);
            if d.held != 0 {
                d.encoded[0] = d.encoded[usable];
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
