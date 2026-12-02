//! Structured mode: the format of each input, the conversion to UTF-8, the
//! engine run and the output (spec sections 6 and 7).
//!
//! [`Structured::route`] decides the format of one input: `-f`, then the
//! extension, then a sniff ([`detect`]). A text input goes back to the
//! caller with the sniffed bytes in front of the rest, so nothing is lost
//! (stdin included). A structured input is read here:
//!
//! - JSON, YAML, TOML, XML: the whole document (for YAML the whole stream
//!   of documents) is read (a plain read to the end),
//!   converted to UTF-8 if its byte-order mark, `--encoding` or (XML) the
//!   `encoding` of its declaration names another encoding, given to the
//!   engine, and the [`Emitter`] writes the members through the sink.
//! - JSON Lines: read in chunks of complete lines with constant memory;
//!   each line is one document. With a prefilter (and no `--strict`), only
//!   the lines that hold a literal or an escape go to the engine.
//!
//! The [`Prefilter`] skips the engine for a document that cannot match.
//! Without `--strict` a skipped document is not parsed, so its syntax
//! errors are not reported. With `--strict` it is parsed with a query that
//! matches nothing, which gives the same result as a run without prefilter.

use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::Path;

use encoding_rs::{Decoder, Encoding, UTF_8};

use crate::encoding::{InputEncoding, is_utf16};
use crate::highlight::{self, Syntax as ColorSyntax};
use memchr::memrchr;

use crate::cli::{Config, Format, OutputFormat};
use crate::detect::{self, Kind, SNIFF_LEN, Sniff, Sniffer};
use crate::emit::{Emitter, LineCursor, Syntax};
use crate::format::{FormatError, Query, Scope, Selection};
use crate::lines::{content, line_end};
use crate::matcher::{MatchOptions, Matcher, Target};
use crate::prefilter::Prefilter;
use crate::sink::Sink;
use crate::text::{self, Select};

/// The chunk size of JSON Lines input.
const CHUNK: usize = 256 * 1024;

/// A reader that never reads again after it returned end of input (a
/// terminal can give more input after an end of file).
pub(crate) struct Fused<R> {
    inner: R,
    eof: bool,
}

impl<R: Read> Read for Fused<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.eof || buf.is_empty() {
            return Ok(0);
        }
        let n = self.inner.read(buf)?;
        self.eof = n == 0;
        Ok(n)
    }

    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> io::Result<usize> {
        if self.eof {
            return Ok(0);
        }
        // The reader of a file reserves its size at once.
        let n = self.inner.read_to_end(buf)?;
        self.eof = true;
        Ok(n)
    }
}

/// What the caller does with an input.
pub(crate) enum Route<'p, R> {
    /// Text mode: read this source (the sniffed bytes, then the rest).
    Text(io::Chain<&'p [u8], Fused<R>>),
    /// Structured mode is done with the input.
    Done(Result<(), text::Error>),
}

/// Where the format of an input comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// `-f` (or text mode).
    Option,
    /// The file name extension.
    Extension,
    /// The sniff of the first bytes.
    Sniff,
}

#[derive(Clone, Copy)]
enum Mode {
    Text,
    Auto,
    Fixed(Kind),
}

/// Structured mode for all inputs of one run.
pub(crate) struct Structured<'c> {
    cfg: &'c Config,
    mode: Mode,
    /// Compiled on the first structured input.
    matcher: Option<Matcher>,
    prefilter: Option<Prefilter>,
    ready: bool,
    converted_any: bool,
    conversion_encoding: Option<&'static Encoding>,
    /// A parse error (or another structured-mode error) was reported.
    pub(crate) failed: bool,
    /// Build the prefilter (tests turn it off for a reference run).
    use_prefilter: bool,
    /// The reported errors, for tests.
    #[cfg(test)]
    messages: Vec<String>,
    emitter: Emitter,
    decoded: Vec<u8>,
    chunk: Vec<u8>,
    scratch: Vec<u8>,
    window: String,
}

impl<'c> Structured<'c> {
    pub(crate) fn new(cfg: &'c Config) -> Structured<'c> {
        let range = cfg.begin.is_some() || cfg.until.is_some();
        let fixed = fixed_format(cfg.format);
        let mode = match (fixed, cfg.patterns.is_empty()) {
            // No section pattern: all lines pass, as in text mode. With an
            // explicit format and --strict, the input is also parsed.
            (Some(kind), true) if cfg.strict => Mode::Fixed(kind),
            (_, true) => Mode::Text,
            (Some(kind), false) => Mode::Fixed(kind),
            (None, false) if cfg.format == Format::Text || range => Mode::Text,
            (None, false) => Mode::Auto,
        };
        Structured {
            cfg,
            mode,
            matcher: None,
            prefilter: None,
            ready: false,
            converted_any: false,
            conversion_encoding: None,
            failed: false,
            use_prefilter: true,
            #[cfg(test)]
            messages: Vec::new(),
            emitter: Emitter::default(),
            decoded: Vec::new(),
            chunk: Vec::new(),
            scratch: Vec::new(),
            window: String::new(),
        }
    }

    /// Decides the format of one input and processes a structured one.
    /// `path` is `None` for stdin. `prefix` holds the bytes of the input
    /// that the caller read already; it can grow by the sniff.
    pub(crate) fn route<'p, R: Read, W: Write>(
        &mut self,
        path: Option<&Path>,
        label: &[u8],
        source: R,
        prefix: &'p mut Vec<u8>,
        sink: &mut Sink<W>,
        select_output: &impl Fn(&mut Sink<W>, InputEncoding),
    ) -> Route<'p, R> {
        let mut source = Fused {
            inner: source,
            eof: false,
        };
        let (kind, origin) = match self.mode {
            Mode::Text => (None, Origin::Option),
            Mode::Fixed(kind) => (Some(kind), Origin::Option),
            Mode::Auto => match path.and_then(detect::by_extension) {
                Some(kind) => (Some(kind), Origin::Extension),
                // Markdown, text and log files are never sniffed.
                None if path.is_some_and(detect::never_sniffed) => (None, Origin::Extension),
                None => match self.sniff(&mut source, prefix) {
                    Ok(kind) => (kind, Origin::Sniff),
                    Err(e) => return Route::Done(Err(text::Error::Input(e))),
                },
            },
        };
        let Some(kind) = kind else {
            if sink.syntax_highlighting() {
                if let Some(format) = fixed_format(self.cfg.format) {
                    sink.highlight_structured_input(ColorSyntax::for_format(format));
                } else {
                    sink.highlight_text_input(path);
                }
            }
            return self.text(prefix, source);
        };
        if let Err(msg) = self.prepare() {
            if let Err(e) = sink.flush() {
                return Route::Done(Err(text::Error::Output(e)));
            }
            crate::report(&[msg.as_bytes()]);
            self.failed = true;
            return Route::Done(Ok(()));
        }
        // Enough bytes for a byte-order mark, and no more: a short record
        // with --line-buffered must not wait for more input.
        while bom_open(prefix) && !source.eof {
            if let Err(e) = read_some(&mut source, prefix, 4) {
                return Route::Done(Err(text::Error::Input(e)));
            }
        }
        if kind == Kind::Jsonl {
            return Route::Done(self.stream(label, prefix, source, sink, select_output));
        }
        match self.whole(
            kind,
            label,
            prefix,
            &mut source,
            sink,
            select_output,
            origin,
        ) {
            Some(result) => Route::Done(result),
            // The sniff was wrong: the whole input goes to text mode.
            None => {
                if sink.syntax_highlighting() {
                    sink.highlight_text_input(path);
                }
                self.text(prefix, source)
            }
        }
    }

    /// The input as text: `prefix`, then the rest of `source`. Conversion
    /// (`-o`) needs structured input.
    fn text<'p, R: Read>(&self, prefix: &'p [u8], source: Fused<R>) -> Route<'p, R> {
        if self.cfg.whole_records {
            return Route::Done(Err(not_json_lines("text")));
        }
        if self.cfg.output.is_some() {
            return Route::Done(Err(text::Error::Input(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--output (-o) requires structured input (use -f FMT to specify the input format)",
            ))));
        }
        Route::Text(prefix.chain(source))
    }

    /// Reads at most [`SNIFF_LEN`] bytes into `prefix`, only while the
    /// evidence is open.
    fn sniff<R: Read>(
        &mut self,
        source: &mut Fused<R>,
        prefix: &mut Vec<u8>,
    ) -> io::Result<Option<Kind>> {
        let mut sniff = Sniffer::default();
        let mut decoder = None;
        let mut decoded_raw = 0;
        let mut chunk = [0; SNIFF_LEN];
        loop {
            let full = prefix.len() >= SNIFF_LEN;
            if !(bom_open(prefix) && !source.eof && !full) {
                let (encoding, skip) = convert(InputEncoding::of(self.cfg.encoding, prefix));
                let window: &[u8] = match encoding {
                    None => &prefix[skip..],
                    Some(e) => {
                        let decoder = decoder.get_or_insert_with(|| {
                            decoded_raw = skip;
                            self.window.clear();
                            e.new_decoder_without_bom_handling()
                        });
                        decode_append(
                            decoder,
                            &prefix[decoded_raw..],
                            &mut self.window,
                            source.eof,
                        );
                        decoded_raw = prefix.len();
                        self.window.as_bytes()
                    }
                };
                match sniff.sniff(window, source.eof, full) {
                    // -w: one JSON value on one line is a JSON Lines stream
                    // of one record, and an empty input is a stream of no
                    // record (spec section 7).
                    Sniff::Format(Kind::Json) if self.cfg.whole_records && one_line(window) => {
                        return Ok(Some(Kind::Jsonl));
                    }
                    Sniff::Text if self.cfg.whole_records && source.eof && blank(window) => {
                        return Ok(Some(Kind::Jsonl));
                    }
                    Sniff::Text => {
                        return Ok(if self.converting() {
                            crate::convert::malformed_candidate(window)
                        } else {
                            None
                        });
                    }
                    Sniff::Format(kind) => return Ok(Some(kind)),
                    Sniff::More if source.eof || full => return Ok(None),
                    Sniff::More => {}
                }
            }
            let got = loop {
                match source.read(&mut chunk[..SNIFF_LEN - prefix.len()]) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => break other?,
                }
            };
            prefix.extend_from_slice(&chunk[..got]);
        }
    }

    /// Compiles the value matcher and the prefilter.
    fn prepare(&mut self) -> Result<(), String> {
        if self.ready {
            return Ok(());
        }
        let cfg = self.cfg;
        let patterns: Vec<String> = if cfg.cisco {
            cfg.patterns
                .iter()
                .map(|p| crate::cisco::translate(p))
                .collect::<Result<_, _>>()?
        } else {
            cfg.patterns.clone()
        };
        let opts = MatchOptions {
            ignore_case: cfg.ignore_case,
            fixed: cfg.fixed_strings,
        };
        self.matcher = Some(Matcher::with_target(&patterns, opts, Target::Values)?);
        if self.use_prefilter {
            self.prefilter = Prefilter::new(&patterns, opts);
        }
        self.ready = true;
        Ok(())
    }

    /// JSON, TOML, XML: one document, read to the end into `doc` (which
    /// holds the bytes read so far). Returns `None` if `sniffed` and the
    /// document does not parse: then nothing is written, and the caller
    /// reads `doc` as text.
    #[allow(clippy::too_many_arguments)]
    fn whole<R: Read, W: Write>(
        &mut self,
        kind: Kind,
        label: &[u8],
        doc: &mut Vec<u8>,
        source: &mut Fused<R>,
        sink: &mut Sink<W>,
        select_output: &impl Fn(&mut Sink<W>, InputEncoding),
        origin: Origin,
    ) -> Option<Result<(), text::Error>> {
        if let Err(e) = source.read_to_end(doc) {
            return Some(Err(text::Error::Input(e)));
        }
        let doc: &[u8] = doc;
        let mut info = InputEncoding::of(self.cfg.encoding, doc);
        if kind == Kind::Xml
            && info.encoding() == UTF_8
            && info.mark_len() == 0
            && self.cfg.encoding.is_none()
        {
            match xml_declared(doc) {
                Ok(Some(declared)) => info = InputEncoding::unmarked(declared),
                Ok(None) => {}
                Err(msg) => {
                    let e = io::Error::new(io::ErrorKind::InvalidData, msg);
                    return Some(Err(text::Error::Input(e)));
                }
            }
        }
        let (encoding, skip) = convert(info);
        let mut body = &doc[skip..];
        let incomplete = encoding.is_some_and(is_utf16) && body.len() % 2 == 1;
        if incomplete {
            body = &body[..body.len() - 1];
        }
        let mut decoded = std::mem::take(&mut self.decoded);
        let text: &[u8] = match encoding {
            None => body,
            Some(encoding) => {
                decode_whole(encoding, body, &mut decoded);
                &decoded
            }
        };
        if kind == Kind::Json && origin == Origin::Extension && detect::json_lines_in_json(text) {
            self.decoded = decoded;
            let none: &[u8] = &[];
            let source = Fused {
                inner: none,
                eof: true,
            };
            return Some(self.stream(label, doc, source, sink, select_output));
        }
        // YAML from the sniff needs the evidence after each `---` line;
        // else the input is text from its first byte.
        if origin == Origin::Sniff && kind == Kind::Yaml && !detect::yaml_stream_evidence(text) {
            self.decoded = decoded;
            return None;
        }
        if self.cfg.whole_records {
            self.decoded = decoded;
            return Some(Err(not_json_lines(kind.name())));
        }
        let converting = self.converting();
        let strict = self.cfg.strict || converting;
        let selection = self.select(kind, text, strict);
        let result = if origin == Origin::Sniff && selection.error.is_some() && !converting {
            None
        } else {
            select_output(sink, info);
            if converting {
                self.select_conversion_encoding(info);
            }
            let written = if converting {
                if incomplete {
                    Ok(())
                } else {
                    self.output_converted(kind, text, &selection, label, 1, self.cfg.invert, sink)
                }
            } else {
                if sink.syntax_highlighting() {
                    sink.highlight_structured_input(ColorSyntax::for_format(kind));
                }
                self.output(kind, text, &selection, label, 1, sink)
            }
            .and_then(|()| sink.chunk_done());
            Some(match written {
                Err(e) => Err(text::Error::Output(e)),
                Ok(()) if incomplete => match sink.flush() {
                    Err(e) => Err(text::Error::Output(e)),
                    Ok(()) => Err(incomplete_utf16()),
                },
                Ok(()) => Ok(()),
            })
        };
        self.decoded = decoded;
        result
    }

    /// True if the output is the input without the members: `-v`, or no
    /// section pattern (all lines pass).
    fn passes_lines(&self) -> bool {
        self.cfg.invert || self.cfg.patterns.is_empty()
    }

    fn converting(&self) -> bool {
        self.cfg.output.is_some() && !self.cfg.count && !self.cfg.files_with_matches
    }

    fn select_conversion_encoding(&mut self, input: InputEncoding) {
        if self.conversion_encoding.is_none() {
            self.conversion_encoding = match self.cfg.output_encoding {
                Some(crate::cli::OutputEncoding::Named(encoding)) => Some(encoding),
                Some(crate::cli::OutputEncoding::Same) => Some(input.encoding()),
                None => None,
            };
        }
    }

    /// The engine result for one document; the prefilter can skip it
    /// unless `strict`.
    fn select(&mut self, kind: Kind, doc: &[u8], strict: bool) -> Selection {
        if doc
            .iter()
            .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            return Selection::default();
        }
        let candidate = self
            .prefilter
            .as_ref()
            .is_none_or(|p| p.may_match(kind, doc, &mut self.scratch));
        if !candidate && !strict {
            return Selection::default();
        }
        self.select_with(kind, doc, candidate, None)
    }

    /// The engine result for one document, with the matcher only if the
    /// document is a `candidate` of the prefilter. `yaml`: the validity of
    /// YAML input from an earlier check.
    fn select_with(
        &self,
        kind: Kind,
        doc: &[u8],
        candidate: bool,
        yaml: Option<crate::yaml::Validity>,
    ) -> Selection {
        let matcher = self.matcher.as_ref().expect("prepared");
        let test = |text: &[u8]| matcher.is_match(text);
        let never = |_: &[u8]| false;
        // Without a section pattern (--strict with line filters) the engine
        // only checks the syntax.
        let candidate = candidate && !self.cfg.patterns.is_empty();
        let query = Query {
            is_match: if candidate { &test } else { &never },
            keys: !self.cfg.values_only,
            values: !self.cfg.keys_only,
            scope: match self.cfg.select {
                Select::Own => Scope::Own,
                Select::Parent(n) => Scope::Parent(u32::from(n)),
                Select::Top => Scope::Top,
            },
        };
        match kind {
            Kind::Json | Kind::Jsonl => crate::json::select(doc, &query),
            Kind::Toml => crate::toml::select(doc, &query),
            Kind::Xml => crate::xml::select(doc, &query),
            Kind::Yaml => match yaml {
                Some(validity) => crate::yaml::select_valid(doc, &query, validity),
                None => crate::yaml::select(doc, &query),
            },
        }
    }

    /// Writes the output of one document and reports its parse error.
    /// `doc` can end with the line ending after the document (JSON Lines).
    fn output<W: Write>(
        &mut self,
        kind: Kind,
        doc: &[u8],
        selection: &Selection,
        label: &[u8],
        first_line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let syntax = Syntax::of(kind);
        let upto = match &selection.error {
            None => doc.len(),
            Some(e) => memrchr(b'\n', &doc[..e.offset]).map_or(0, |i| i + 1),
        };
        if self.passes_lines() {
            let matched = self.cfg.patterns.is_empty();
            self.emitter.inverted(
                doc,
                &selection.members,
                syntax,
                upto,
                first_line,
                matched,
                sink,
            )?;
        } else {
            self.emitter.selected(
                doc,
                &selection.members,
                &selection.hits,
                syntax,
                first_line,
                sink,
            )?;
        }
        self.report_parse_error(kind, doc, selection.error.as_ref(), label, first_line, sink)
    }

    // Keep conversion code out of the byte-exact writer's hot path.
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn output_converted<W: Write>(
        &mut self,
        kind: Kind,
        doc: &[u8],
        selection: &Selection,
        label: &[u8],
        first_line: u64,
        invert: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        let format = self.cfg.output.expect("conversion was requested");
        let mut doc = doc;
        let mut first_line = first_line;
        let mut selection = std::borrow::Cow::Borrowed(selection);
        let mut restarted = false;
        // YAML after a syntax error: the offset of `doc` in the input, and
        // the validity of the input (one check for all of the stream).
        let mut checked: Option<(usize, crate::yaml::Validity)> = None;
        loop {
            let restart = if kind == Kind::Yaml {
                selection
                    .error
                    .as_ref()
                    .and_then(|error| crate::convert::yaml_restart(doc, error.offset))
            } else {
                None
            };
            let (one, many, multiple) = if kind == Kind::Yaml {
                let stream = crate::convert::yaml_documents(
                    doc,
                    &selection,
                    invert,
                    sink.syntax_highlighting(),
                );
                let multiple = stream.multiple;
                (None, Some(stream), multiple)
            } else {
                let one = crate::convert::document(
                    kind,
                    doc,
                    &selection,
                    invert,
                    format,
                    sink.syntax_highlighting(),
                );
                (one.transpose(), None, kind == Kind::Jsonl)
            };
            let options = crate::convert::Output {
                format,
                stream: multiple
                    || restarted
                    || restart.is_some()
                    || self.cfg.files.len() > 1
                    || self.cfg.recursive,
                pretty: self.cfg.pretty.unwrap_or_else(|| sink.interactive()),
                encoding: self.conversion_encoding,
                line_buffered: self.cfg.line_buffered,
            };
            // The located errors come in input order: their lines are
            // counted on from the error before.
            let mut lines = (0, first_line);
            for document in one.into_iter().chain(many.into_iter().flatten()) {
                let document = document.and_then(|document| {
                    if format == OutputFormat::Toml && self.converted_any {
                        return Err(crate::convert::Error::Message(
                            "TOML output accepts only one document (use -o json or -o yaml)".into(),
                        ));
                    }
                    document.validate(format)?;
                    Ok(document)
                });
                match document {
                    Ok(document) => {
                        if format == OutputFormat::Yaml && sink.converted_header() {
                            let name = String::from_utf8_lossy(label).replace(
                                |ch: char| {
                                    ch.is_control()
                                        || matches!(ch, '\u{2028}' | '\u{2029}' | '\u{feff}')
                                },
                                " ",
                            );
                            if sink.syntax_highlighting() {
                                let style = sink.theme().file_header();
                                highlight::write_style(
                                    &mut sink.styled_writer(),
                                    style,
                                    &[b"# ==> ", name.as_bytes(), b" <=="],
                                )?;
                                sink.writer_mut().write_all(b"\n")?;
                            } else {
                                writeln!(sink.writer_mut(), "# ==> {name} <==")?;
                            }
                            if self.cfg.line_buffered {
                                sink.flush()?;
                            }
                        }
                        if sink.syntax_highlighting() {
                            let theme = sink.theme();
                            document.write_themed(&mut sink.styled_writer(), theme, options)?;
                        } else {
                            document.write(sink.writer_mut(), options)?;
                        }
                        sink.converted_document();
                        self.converted_any = true;
                    }
                    Err(error) => {
                        sink.flush()?;
                        match error {
                            crate::convert::Error::Message(msg) => {
                                crate::report(&[label, b": ", msg.as_bytes()])
                            }
                            crate::convert::Error::Located { offset, message } => {
                                if offset < lines.0 {
                                    lines = (0, first_line);
                                }
                                let (line, column) = position(kind, doc, offset, lines);
                                lines = (offset, line);
                                let msg = format!(":{line}:{column}: {message}");
                                crate::report(&[label, msg.as_bytes()]);
                            }
                        }
                        self.failed = true;
                    }
                }
            }
            self.report_parse_error(kind, doc, selection.error.as_ref(), label, first_line, sink)?;
            let Some(next) = restart else { return Ok(()) };
            first_line += line_breaks(kind, doc, 0..next);
            let (start, validity) =
                checked.get_or_insert_with(|| (0, crate::yaml::Validity::of(doc)));
            *start += next;
            doc = &doc[next..];
            // The rest of the stream: without the prefilter and the check of
            // the input, which read all of the rest (the matcher gives the
            // same result).
            let validity = Some(validity.after(*start));
            selection = std::borrow::Cow::Owned(self.select_with(kind, doc, true, validity));
            restarted = true;
        }
    }

    fn report_parse_error<W: Write>(
        &mut self,
        kind: Kind,
        doc: &[u8],
        error: Option<&FormatError>,
        label: &[u8],
        first_line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        // -l: an error after the file was listed is not reported without
        // --strict (spec 7). With line filters the file is listed only when
        // a line stays, so a filtered-out match keeps the error.
        if self.cfg.files_with_matches && !self.cfg.strict && !self.cfg.invert && sink.should_stop()
        {
            return Ok(());
        }
        if let Some(e) = error {
            sink.flush()?;
            let (line, column) = position(kind, doc, e.offset, (0, first_line));
            let name = if kind == Kind::Jsonl {
                "JSON"
            } else {
                kind.name()
            };
            let text = format!(
                ":{line}:{column}: invalid {name}: {} (use -f text to read it as text)",
                e.message
            );
            #[cfg(not(test))]
            crate::report(&[label, text.as_bytes()]);
            #[cfg(test)]
            self.messages
                .push(format!("{}{text}", String::from_utf8_lossy(label)));
            self.failed = true;
        }
        Ok(())
    }

    /// JSON Lines: each line is one document.
    fn stream<R: Read, W: Write>(
        &mut self,
        label: &[u8],
        prefix: &[u8],
        source: Fused<R>,
        sink: &mut Sink<W>,
        select_output: &impl Fn(&mut Sink<W>, InputEncoding),
    ) -> Result<(), text::Error> {
        let info = InputEncoding::of(self.cfg.encoding, prefix);
        select_output(sink, info);
        if self.converting() {
            self.select_conversion_encoding(info);
        } else if sink.syntax_highlighting() {
            sink.highlight_structured_input(ColorSyntax::for_format(Kind::Jsonl));
        }
        let (encoding, skip) = convert(info);
        let reader = (&prefix[skip..]).chain(source);
        match encoding {
            None => self.records(label, reader, sink),
            Some(encoding) => {
                let mut reader = Decoding::new(encoding, reader);
                self.records(label, &mut reader, sink)?;
                if reader.incomplete {
                    sink.flush().map_err(text::Error::Output)?;
                    return Err(incomplete_utf16());
                }
                Ok(())
            }
        }
    }

    fn records<R: Read, W: Write>(
        &mut self,
        label: &[u8],
        mut reader: R,
        sink: &mut Sink<W>,
    ) -> Result<(), text::Error> {
        let mut buf = std::mem::take(&mut self.chunk);
        if buf.len() < CHUNK {
            buf.resize(CHUNK, 0);
        }
        let result = (|| {
            let mut filled = 0;
            let mut scan_from = 0;
            let mut line = 1;
            let mut eof = false;
            loop {
                match reader.read(&mut buf[filled..]) {
                    Ok(0) => eof = true,
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(text::Error::Input(e)),
                }
                let end = if eof {
                    filled
                } else {
                    memrchr(b'\n', &buf[scan_from..filled]).map_or(0, |i| scan_from + i + 1)
                };
                if end > 0 {
                    line = self
                        .chunk_records(label, &buf[..end], line, sink)
                        .map_err(text::Error::Output)?;
                    // -l can stop at the first match, but --strict checks
                    // all records.
                    if sink.should_stop() && !self.cfg.strict {
                        return Ok(());
                    }
                    buf.copy_within(end..filled, 0);
                    filled -= end;
                }
                if eof {
                    return Ok(());
                }
                scan_from = filled;
                if filled == buf.len() {
                    // One line is longer than the buffer.
                    buf.resize(buf.len() * 2, 0);
                }
            }
        })();
        self.chunk = buf;
        result
    }

    /// Processes the complete lines of one chunk. `first_line` is the line
    /// number of `chunk[0]`. Returns the line number after the chunk.
    fn chunk_records<W: Write>(
        &mut self,
        label: &[u8],
        chunk: &[u8],
        first_line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<u64> {
        if self.converting() {
            return self.convert_records(label, chunk, first_line, sink);
        }
        let fast = self.prefilter.is_some() && !self.cfg.strict;
        let invert = self.passes_lines();
        let mark = self.cfg.patterns.is_empty();
        let mut lines = LineCursor::new(first_line);
        // -v: the start of the lines that are output unchanged.
        let mut kept = 0;
        let themed = sink.syntax_highlighting();
        let mut consumed = 0;
        let mut literal: Option<Option<usize>> = None;
        let mut escape: Option<Option<usize>> = None;
        let mut pos = 0;
        while pos < chunk.len() {
            let start = if fast {
                let p = self.prefilter.as_ref().expect("fast path");
                let next = |cache: &mut Option<Option<usize>>,
                            find: &dyn Fn(usize) -> Option<usize>| {
                    match *cache {
                        Some(Some(at)) if at >= pos => Some(at),
                        Some(None) => None,
                        _ => {
                            let at = find(pos);
                            *cache = Some(at);
                            at
                        }
                    }
                };
                let a = next(&mut literal, &|from| p.find_literal(chunk, from));
                let b = next(&mut escape, &|from| p.find_json_escape(chunk, from));
                let Some(at) = a.into_iter().chain(b).min() else {
                    break;
                };
                memrchr(b'\n', &chunk[pos..at]).map_or(pos, |i| pos + i + 1)
            } else {
                pos
            };
            let end = line_end(chunk, start);
            pos = end;
            let selection = self.select(Kind::Jsonl, content(&chunk[start..end]), self.cfg.strict);
            if selection.members.is_empty() && selection.error.is_none() {
                continue;
            }
            if themed && !invert {
                sink.highlight_skip(&chunk[consumed..start]);
                consumed = start;
            }
            if self.cfg.whole_records {
                // -w: the complete record, one time; with -v the record goes
                // (the lines before it are kept). A record with a syntax
                // error is never printed whole.
                if invert {
                    self.pass_lines(chunk, kept..start, &mut lines, mark, sink)?;
                    kept = end;
                    if themed {
                        sink.highlight_skip(&chunk[start..end]);
                    }
                }
                let number = lines.line_at(chunk, start);
                if !invert && selection.error.is_none() {
                    self.emitter
                        .record(&chunk[start..end], &selection.hits, number, sink)?;
                    consumed = end;
                }
                let record = &chunk[start..end];
                self.report_parse_error(
                    Kind::Jsonl,
                    record,
                    selection.error.as_ref(),
                    label,
                    number,
                    sink,
                )?;
                if sink.should_stop() && !self.cfg.strict {
                    return Ok(0);
                }
                continue;
            }
            if invert {
                self.pass_lines(chunk, kept..start, &mut lines, mark, sink)?;
                kept = end;
            }
            let number = lines.line_at(chunk, start);
            self.output(
                Kind::Jsonl,
                &chunk[start..end],
                &selection,
                label,
                number,
                sink,
            )?;
            consumed = end;
            if sink.should_stop() && !self.cfg.strict {
                return Ok(0);
            }
        }
        if invert {
            self.pass_lines(chunk, kept..chunk.len(), &mut lines, mark, sink)?;
        } else if themed {
            sink.highlight_skip(&chunk[consumed..]);
        }
        sink.chunk_done()?;
        Ok(lines.line_at(chunk, chunk.len()))
    }

    /// -v: outputs the lines of `chunk[range]` unchanged. With -w a blank
    /// line is not a record: it is not output and not counted.
    fn pass_lines<W: Write>(
        &self,
        chunk: &[u8],
        range: Range<usize>,
        lines: &mut LineCursor,
        mark: bool,
        sink: &mut Sink<W>,
    ) -> io::Result<()> {
        if !self.cfg.whole_records {
            if range.start < range.end {
                let number = lines.line_at(chunk, range.start);
                sink.lines(&chunk[range], number, mark)?;
            }
            return Ok(());
        }
        let mut run = range.start;
        let mut at = range.start;
        while at < range.end {
            let end = line_end(chunk, at);
            if blank(&chunk[at..end]) {
                if run < at {
                    let number = lines.line_at(chunk, run);
                    sink.lines(&chunk[run..at], number, mark)?;
                }
                if sink.syntax_highlighting() {
                    sink.highlight_skip(&chunk[at..end]);
                }
                run = end;
            }
            at = end;
        }
        if run < range.end {
            let number = lines.line_at(chunk, run);
            sink.lines(&chunk[run..range.end], number, mark)?;
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn convert_records<W: Write>(
        &mut self,
        label: &[u8],
        chunk: &[u8],
        mut line: u64,
        sink: &mut Sink<W>,
    ) -> io::Result<u64> {
        for doc in chunk.split_inclusive(|&byte| byte == b'\n') {
            let doc = content(doc);
            let mut selection = self.select(Kind::Jsonl, doc, true);
            let mut invert = self.cfg.invert;
            if self.cfg.whole_records && selection.error.is_none() {
                // -w: the complete record is converted, or nothing.
                let keep = selection.members.is_empty() == invert;
                selection.members.clear();
                if keep {
                    selection.members.push(0..doc.len());
                }
                invert = false;
            }
            self.output_converted(Kind::Jsonl, doc, &selection, label, line, invert, sink)?;
            line += 1;
        }
        sink.chunk_done()?;
        Ok(line)
    }
}

fn fixed_format(format: Format) -> Option<Kind> {
    match format {
        Format::Auto | Format::Text => None,
        Format::Json => Some(Kind::Json),
        Format::Jsonl => Some(Kind::Jsonl),
        Format::Yaml => Some(Kind::Yaml),
        Format::Toml => Some(Kind::Toml),
        Format::Xml => Some(Kind::Xml),
    }
}

/// True if `b` is JSON white space.
fn space(b: &u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

/// True if `text` holds only JSON white space.
fn blank(text: &[u8]) -> bool {
    text.iter().all(space)
}

/// True if `text` (white space removed at the two ends) is on one line.
fn one_line(text: &[u8]) -> bool {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let start = text.iter().position(|b| !space(b)).unwrap_or(text.len());
    let end = text
        .iter()
        .rposition(|b| !space(b))
        .map_or(start, |i| i + 1);
    memchr::memchr(b'\n', &text[start..end]).is_none()
}

/// The error for `-w` on input that is not JSON Lines.
fn not_json_lines(format: &str) -> text::Error {
    text::Error::Input(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("--whole (-w) is only for JSON Lines input; this input is {format} (use -f jsonl)"),
    ))
}

/// The number of line breaks in `doc[range]`: LF, and for YAML also a lone
/// CR (YAML reads CR, LF and CR LF as line breaks).
fn line_breaks(kind: Kind, doc: &[u8], range: std::ops::Range<usize>) -> u64 {
    let start = range.start;
    let lf = crate::emit::count_lf(&doc[range.clone()]);
    if kind != Kind::Yaml {
        return lf;
    }
    let lone_cr = memchr::memchr_iter(b'\r', &doc[range])
        .filter(|&i| doc.get(start + i + 1) != Some(&b'\n'))
        .count() as u64;
    lf + lone_cr
}

/// The 1-based line and column (in characters) of `doc[offset]`. `from`:
/// an offset not after `offset` and its line (`(0, first line of doc)`),
/// where the count of lines starts.
fn position(kind: Kind, doc: &[u8], offset: usize, from: (usize, u64)) -> (u64, usize) {
    let (from, first_line) = from;
    let before = &doc[..offset];
    let start = if kind == Kind::Yaml {
        before
            .iter()
            .enumerate()
            .rev()
            .find(|&(i, &b)| b == b'\n' || (b == b'\r' && doc.get(i + 1) != Some(&b'\n')))
            .map_or(0, |(i, _)| i + 1)
    } else {
        memrchr(b'\n', before).map_or(0, |i| i + 1)
    };
    let line = first_line + line_breaks(kind, doc, from..offset);
    // The column counts characters, not bytes.
    let column = 1 + before[start..]
        .iter()
        .filter(|&&b| !(0x80..0xc0).contains(&b))
        .count();
    (line, column)
}

/// True if `prefix` is a proper start of a byte-order mark.
fn bom_open(prefix: &[u8]) -> bool {
    matches!(prefix, [] | [0xef] | [0xef, 0xbb] | [0xff] | [0xfe])
}

/// Reads once into `buf`, up to `limit` bytes in total.
fn read_some<R: Read>(source: &mut Fused<R>, buf: &mut Vec<u8>, limit: usize) -> io::Result<()> {
    let old = buf.len();
    buf.resize(limit.max(old + 1), 0);
    let result = loop {
        match source.read(&mut buf[old..]) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => break other,
        }
    };
    buf.truncate(old + *result.as_ref().unwrap_or(&0));
    result.map(|_| ())
}

fn incomplete_utf16() -> text::Error {
    text::Error::Input(io::Error::new(
        io::ErrorKind::InvalidData,
        "incomplete UTF-16 code unit at end of input",
    ))
}

/// The encoding to convert from (`None`: UTF-8, no conversion) and the
/// length of the byte-order mark to skip.
fn convert(info: InputEncoding) -> (Option<&'static Encoding>, usize) {
    let encoding = info.encoding();
    ((encoding != UTF_8).then_some(encoding), info.mark_len())
}

/// The encoding that the XML declaration names, if it is not UTF-8. A
/// UTF-16 name is ignored: the declaration was read as ASCII.
fn xml_declared(doc: &[u8]) -> Result<Option<&'static Encoding>, String> {
    // The declaration: `<?xml` and a blank (not `<?xml-stylesheet`), at
    // the very start of the document, up to `?>`.
    let Some(rest) = doc.strip_prefix(b"<?xml") else {
        return Ok(None);
    };
    if !rest.first().is_some_and(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let Some(end) = memchr::memmem::find(rest, b"?>") else {
        return Ok(None);
    };
    // Its pseudo-attributes: name = "value" or 'value'.
    let mut text = &rest[..end];
    loop {
        text = text.trim_ascii_start();
        let name_end = text
            .iter()
            .position(|&b| b == b'=' || b.is_ascii_whitespace())
            .unwrap_or(text.len());
        if name_end == 0 {
            return Ok(None);
        }
        let name = &text[..name_end];
        let Some(after) = text[name_end..].trim_ascii_start().strip_prefix(b"=") else {
            return Ok(None);
        };
        let after = after.trim_ascii_start();
        let Some(&quote) = after.first().filter(|&&q| q == b'"' || q == b'\'') else {
            return Ok(None);
        };
        let Some(close) = memchr::memchr(quote, &after[1..]) else {
            return Ok(None);
        };
        let value = &after[1..1 + close];
        text = &after[close + 2..];
        if name != b"encoding" {
            continue;
        }
        // A replacement encoding (iso-2022-kr and others) is unknown, as
        // for --encoding (spec 9.1).
        return match Encoding::for_label_no_replacement(value) {
            Some(e) if e == UTF_8 || is_utf16(e) => Ok(None),
            Some(e) => Ok(Some(e)),
            None => Err(format!(
                "unknown encoding '{}' in the XML declaration (use --encoding)",
                String::from_utf8_lossy(&crate::escape_controls(value, false))
            )),
        };
    }
}

/// Decodes `src` into `out` (cleared first).
fn decode_into(decoder: &mut Decoder, src: &[u8], out: &mut String, last: bool) {
    out.clear();
    decode_append(decoder, src, out, last);
}

fn decode_append(decoder: &mut Decoder, src: &[u8], out: &mut String, last: bool) {
    let need = decoder
        .max_utf8_buffer_length(src.len())
        .unwrap_or(src.len() * 3 + 16);
    out.reserve(need);
    let (_, read, _) = decoder.decode_to_string(src, out, last);
    debug_assert_eq!(read, src.len());
}

/// Converts a whole document to UTF-8 with an exact reserve: a first pass
/// counts the output length (review: a reserve of 3 bytes for each input
/// byte made a legacy document use 3.8 times its size).
fn decode_whole(encoding: &'static Encoding, src: &[u8], out: &mut Vec<u8>) {
    // The decoder can stop with output space left (it reserves the worst
    // case for the next piece): decode through a buffer in both passes.
    let mut piece = [0u8; 16 * 1024];
    let mut pass = |out: &mut dyn FnMut(&[u8])| {
        let mut decoder = encoding.new_decoder_without_bom_handling();
        let mut at = 0;
        loop {
            let (result, read, written, _) = decoder.decode_to_utf8(&src[at..], &mut piece, true);
            at += read;
            out(&piece[..written]);
            if result == encoding_rs::CoderResult::InputEmpty {
                break;
            }
        }
    };
    let mut len = 0;
    pass(&mut |bytes| len += bytes.len());
    if out.capacity() > 2 * len + 1024 {
        *out = Vec::new();
    }
    out.clear();
    out.reserve_exact(len);
    pass(&mut |bytes| out.extend_from_slice(bytes));
    debug_assert_eq!(out.len(), len);
}

/// A reader that converts its source to UTF-8.
struct Decoding<R> {
    decoder: Decoder,
    source: R,
    raw: Vec<u8>,
    out: String,
    at: usize,
    eof: bool,
    /// Bytes read, for the UTF-16 completeness check.
    total: u64,
    utf16: bool,
    /// The input ended inside a UTF-16 code unit.
    incomplete: bool,
}

impl<R: Read> Decoding<R> {
    fn new(encoding: &'static Encoding, source: R) -> Decoding<R> {
        Decoding {
            decoder: encoding.new_decoder_without_bom_handling(),
            source,
            raw: vec![0; 64 * 1024],
            out: String::new(),
            at: 0,
            eof: false,
            total: 0,
            utf16: is_utf16(encoding),
            incomplete: false,
        }
    }
}

impl<R: Read> Read for Decoding<R> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        while self.at == self.out.len() {
            if self.eof {
                return Ok(0);
            }
            let n = loop {
                match self.source.read(&mut self.raw) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => break other?,
                }
            };
            self.total += n as u64;
            self.eof = n == 0;
            let mut src = &self.raw[..n];
            if self.eof && self.utf16 && self.total % 2 == 1 {
                // Only an incomplete unit at the end is an error (spec
                // 5.1); drop it instead of making U+FFFD.
                self.incomplete = true;
                src = &[];
            }
            decode_into(
                &mut self.decoder,
                src,
                &mut self.out,
                self.eof && !self.incomplete,
            );
            self.at = 0;
        }
        let n = dst.len().min(self.out.len() - self.at);
        dst[..n].copy_from_slice(&self.out.as_bytes()[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
#[path = "structured_property.rs"]
mod property;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_lines_pass_skipped_records_in_input_order() {
        use crate::highlight::test_scanner::Scanner;
        use crate::sink::SinkOptions;

        let bytes =
            b"{\"first\": \"OPEN!\"}\n\n{\"middle\": \"needle\", \"keep\": 1}\n{\"last\": 2}";
        for invert in [false, true] {
            for whole_records in [false, true] {
                let cfg = Config {
                    patterns: vec!["needle".into()],
                    format: Format::Jsonl,
                    invert,
                    whole_records,
                    ..Config::default()
                };
                let mut structured = Structured::new(&cfg);
                structured.prepare().unwrap();
                let trace = std::rc::Rc::default();
                let mut sink = Sink::new(
                    Vec::new(),
                    SinkOptions {
                        color: true,
                        syntax_highlight: Some(None),
                        ..SinkOptions::default()
                    },
                );
                sink.set_test_scanner(Box::new(Scanner {
                    trace: std::rc::Rc::clone(&trace),
                    word: b"OPEN!",
                    active: false,
                }));
                structured.chunk_records(b"-", bytes, 1, &mut sink).unwrap();
                assert_eq!(trace.borrow().seen, bytes, "{invert} {whole_records}");
            }
        }
    }

    #[test]
    fn encodings() {
        use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1251};
        let c = |bytes: &[u8], forced| convert(InputEncoding::of(forced, bytes));
        assert_eq!(c(b"{}", None), (None, 0));
        assert_eq!(c(b"\xef\xbb\xbf{}", None), (None, 3));
        assert_eq!(c(b"\xff\xfe{\0", None), (Some(UTF_16LE), 2));
        assert_eq!(c(b"\xfe\xff\0{", Some(UTF_16LE)), (Some(UTF_16BE), 2));
        assert_eq!(c(b"{\0", Some(UTF_16LE)), (Some(UTF_16LE), 0));
        assert_eq!(
            c(b"\xef\xbb\xbf{", Some(WINDOWS_1251)),
            (Some(WINDOWS_1251), 3)
        );
        assert_eq!(c(b"\xff\xfe", Some(WINDOWS_1251)), (Some(WINDOWS_1251), 0));
        assert_eq!(c(b"\xff\xfe", Some(UTF_8)), (None, 0));
    }

    #[test]
    fn xml_declaration() {
        use encoding_rs::WINDOWS_1251;
        assert_eq!(xml_declared(b"<a/>"), Ok(None));
        assert_eq!(
            xml_declared(b"<?xml-stylesheet encoding=\"madeup\"?>"),
            Ok(None)
        );
        assert_eq!(xml_declared(b"<?xml version=\"encoding\"?>"), Ok(None));
        assert_eq!(
            xml_declared(b"<?xml version=\"1.0\"?><a encoding=\"madeup\"/>"),
            Ok(None)
        );
        assert_eq!(xml_declared(b"<?xml version=\"1.0\"?><a/>"), Ok(None));
        assert_eq!(
            xml_declared(b"<?xml version='1.0' encoding = 'windows-1251'?>"),
            Ok(Some(WINDOWS_1251))
        );
        assert_eq!(
            xml_declared(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>"),
            Ok(None)
        );
        assert_eq!(
            xml_declared(b"<?xml version=\"1.0\" encoding=\"utf-16\"?>"),
            Ok(None)
        );
        assert!(xml_declared(b"<?xml version=\"1.0\" encoding=\"nope\"?>").is_err());
    }

    #[test]
    fn decoding_reader_splits_anywhere() {
        use encoding_rs::UTF_16LE;
        let text = "{\"k\":\"Привет\"}\n".repeat(5000);
        let mut raw = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            raw.extend_from_slice(&unit.to_le_bytes());
        }
        let mut reader = Decoding::new(UTF_16LE, &raw[2..]);
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert_eq!(out, text);
        assert!(!reader.incomplete);
        let mut reader = Decoding::new(UTF_16LE, &raw[2..raw.len() - 1]);
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert!(reader.incomplete);
        assert_eq!(out, text.as_bytes()[..text.len() - 1]);
    }
}
