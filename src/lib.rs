//! `sect`: Cisco-style `section` filter. See `.scratch/section-cli/spec.md`.
//!
//! Pipeline: [`cli::parse`] makes a [`cli::Config`]; the patterns become
//! [`matcher::Matcher`]s; [`text::Text`] runs the range and section stages
//! on each input; the [`sink::Sink`] does the line filters, line numbers,
//! headers, count and the buffered write.

#![forbid(unsafe_code)]

mod cisco;
pub mod cli;
pub mod color;
mod convert;
mod detect;
mod emit;
mod encoding;
pub mod format;
pub mod highlight;
pub mod json;
pub mod lines;
pub mod matcher;
mod prefilter;
pub mod sink;
mod structured;
pub mod text;
pub mod toml;
pub mod walk;
pub mod xml;
pub mod yaml;

use std::borrow::Cow;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use cli::{Action, Config};
use matcher::{MatchOptions, Matcher};
use sink::{Count, Sink, SinkOptions};
use text::{Text, TextOptions};

/// Entry point for the `sect` and `section` binaries.
pub fn run() -> ExitCode {
    run_with_args(std::env::args_os().skip(1))
}

/// Runs with the given arguments (without the program name).
pub fn run_with_args<I>(args: I) -> ExitCode
where
    I: IntoIterator,
    I::Item: Into<std::ffi::OsString>,
{
    let code = match cli::parse(args) {
        Ok(Action::Run(cfg)) => execute(&cfg),
        Ok(Action::Help) => print(&format!("{}\n\n{}\n", cli::USAGE, cli::HELP)),
        Ok(Action::Version) => print(&format!("sect {}\n", env!("CARGO_PKG_VERSION"))),
        Ok(Action::EncodingList) => print(encoding::NAMES),
        Ok(Action::SyntaxList) => match highlight::list_syntaxes(&mut io::stdout().lock()) {
            Ok(()) => 0,
            Err(e) => output_error(&e),
        },
        Ok(Action::ThemeList) => match highlight::list_themes(&mut io::stdout().lock()) {
            Ok(()) => 0,
            Err(e) => output_error(&e),
        },
        Ok(Action::ThirdPartyNotices) => print(include_str!("../THIRD-PARTY-NOTICES")),
        Err(msg) => {
            report(&[msg.as_bytes(), b"\nTry 'sect --help' for more information."]);
            2
        }
    };
    ExitCode::from(code)
}

fn print(text: &str) -> u8 {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => 0,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(e) => output_error(&e),
    }
}

/// Writes `sect: PARTS...` and LF to stderr. A failed write is ignored.
/// Control characters show as escapes, except LF (spec 9.1).
pub(crate) fn report(parts: &[&[u8]]) {
    let mut err = io::stderr().lock();
    let mut line = b"sect: ".to_vec();
    for part in parts {
        line.extend_from_slice(&escape_controls(part, true));
    }
    line.push(b'\n');
    let _ = err.write_all(&line);
}

/// `text` for a terminal (spec 9.1): C0 controls and DEL show as `\x1b`,
/// C1 controls as `\u{9b}`, and a byte 0x80 to 0x9F that is not part of a
/// UTF-8 character as `\x9b`. With `keep_lf`, LF stays. Other bytes do not
/// change.
pub(crate) fn escape_controls(text: &[u8], keep_lf: bool) -> Cow<'_, [u8]> {
    let plain = |b: &u8| (0x20..0x7f).contains(b) || (*b == b'\n' && keep_lf);
    if text.iter().all(plain) {
        return Cow::Borrowed(text);
    }
    let mut out = Vec::with_capacity(text.len() + 8);
    for chunk in text.utf8_chunks() {
        for ch in chunk.valid().chars() {
            if !ch.is_control() || (ch == '\n' && keep_lf) {
                let mut buf = [0; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            } else if ch.is_ascii() {
                out.extend_from_slice(format!("\\x{:02x}", ch as u32).as_bytes());
            } else {
                out.extend_from_slice(format!("\\u{{{:x}}}", ch as u32).as_bytes());
            }
        }
        for &b in chunk.invalid() {
            if (0x80..0xa0).contains(&b) {
                out.extend_from_slice(format!("\\x{b:02x}").as_bytes());
            } else {
                out.push(b);
            }
        }
    }
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

/// The most bytes of a user value that a diagnostic shows (audit I-1).
const DIAGNOSTIC_VALUE_MAX: usize = 128;

/// A user value for a diagnostic line. See [escape_diagnostic_bytes].
pub(crate) fn escape_diagnostic_value(value: &str) -> String {
    escape_diagnostic_bytes(value.as_bytes())
}

/// A user value for a diagnostic line (spec 9.1). Control characters, LF
/// included, show as escapes as in [escape_controls]. A byte that is not
/// part of a UTF-8 character shows as `\xff`. If the result is longer than
/// 128 bytes, it stops at the last full character or escape that fits in
/// 128 bytes and gets `...`.
pub(crate) fn escape_diagnostic_bytes(value: &[u8]) -> String {
    let mut out = String::new();
    let mut piece = String::new();
    for chunk in value.utf8_chunks() {
        let valid = chunk.valid().chars().map(|ch| (Some(ch), 0));
        let invalid = chunk.invalid().iter().map(|&b| (None, b));
        for (ch, byte) in valid.chain(invalid) {
            piece.clear();
            match ch {
                Some(ch) if !ch.is_control() => piece.push(ch),
                Some(ch) if ch.is_ascii() => piece.push_str(&format!("\\x{:02x}", ch as u32)),
                Some(ch) => piece.push_str(&format!("\\u{{{:x}}}", ch as u32)),
                None => piece.push_str(&format!("\\x{byte:02x}")),
            }
            if out.len() + piece.len() > DIAGNOSTIC_VALUE_MAX {
                out.push_str("...");
                return out;
            }
            out.push_str(&piece);
        }
    }
    out
}

/// Runs the filter. Returns the exit code.
fn execute(cfg: &Config) -> u8 {
    let opts = MatchOptions {
        ignore_case: cfg.ignore_case,
        fixed: cfg.fixed_strings,
    };
    let compile = |patterns: &[String]| -> Result<Option<Matcher>, String> {
        if patterns.is_empty() {
            Ok(None)
        } else if cfg.cisco {
            Matcher::with_cisco(patterns, opts).map(Some)
        } else {
            Matcher::new(patterns, opts).map(Some)
        }
    };
    let compiled = (|| {
        Ok::<_, String>((
            compile(&cfg.patterns)?,
            compile(cfg.begin.as_slice())?,
            compile(cfg.until.as_slice())?,
            compile(&cfg.include)?,
            compile(&cfg.exclude)?,
        ))
    })();
    let (section, begin, until, include, exclude) = match compiled {
        Ok(m) => m,
        Err(msg) => {
            report(&[msg.as_bytes()]);
            return 2;
        }
    };
    if let Err(msg) = walk::validate_globs(&cfg.globs) {
        report(&[msg.as_bytes()]);
        return 2;
    }

    let stdin_only = [OsStr::new("-")];
    let cwd_only = [OsStr::new(".")];
    let implicit_cwd = cfg.recursive && cfg.files.is_empty();
    let inputs: Vec<&OsStr> = if implicit_cwd {
        cwd_only.to_vec()
    } else if cfg.files.is_empty() {
        stdin_only.to_vec()
    } else {
        cfg.files.iter().map(|f| f.as_os_str()).collect()
    };
    let several = cfg.recursive || inputs.len() > 1;
    let count = (cfg.count && !cfg.files_with_matches).then(|| {
        if section.is_some() && !cfg.invert {
            Count::Sections
        } else {
            Count::Lines
        }
    });
    let stdout = io::stdout();
    let interactive = stdout.is_terminal();
    let prints_lines = !cfg.files_with_matches && !cfg.count;
    let allows_color = prints_lines
        && !matches!(cfg.output_encoding, Some(cli::OutputEncoding::Named(e)) if !e.is_ascii_compatible());
    let use_syntax = allows_color && cfg.highlight.enabled(cfg.color, interactive);
    let use_color = allows_color && (use_syntax || color::enabled(cfg.color, interactive));
    let theme = || highlight::theme_for_run(cfg.theme.as_deref(), cfg.color_depth);
    let (highlight, highlight_skip_blank) = if use_color {
        if !cfg.invert && section.is_some() {
            (section.clone(), true)
        } else if include.is_some() {
            (include.clone(), false)
        } else {
            (None, false)
        }
    } else {
        (None, false)
    };
    let sink_options = SinkOptions {
        include,
        exclude,
        line_numbers: cfg.line_number,
        count,
        headers: several && !cfg.no_filename,
        count_labels: several && !cfg.no_filename,
        flush_chunks: interactive,
        line_buffered: cfg.line_buffered,
        files_with_matches: cfg.files_with_matches,
        color: use_color,
        highlight: if cfg.output.is_none() {
            highlight
        } else {
            None
        },
        highlight_skip_blank,
        syntax_highlight: use_syntax.then_some(cfg.syntax),
        theme: (use_syntax && cfg.output_encoding != Some(cli::OutputEncoding::Same)).then(theme),
    };
    let structured = structured::Structured::new(cfg);
    let text = Text::new(TextOptions {
        section: section.as_ref(),
        select: cfg.select,
        invert: cfg.invert,
        begin: begin.as_ref(),
        until: until.as_ref(),
        tab_width: cfg.tab_width,
    });

    match (use_color, cfg.output_encoding) {
        (false, None) => {
            let output = io::BufWriter::with_capacity(256 * 1024, stdout.lock());
            execute_inputs(
                cfg,
                &inputs,
                implicit_cwd,
                Sink::new(output, sink_options),
                text,
                structured,
                |_, _| {},
                |_| Ok(()),
            )
        }
        (true, None) => {
            let output =
                io::BufWriter::with_capacity(256 * 1024, color::stdout_writer(stdout.lock()));
            execute_inputs(
                cfg,
                &inputs,
                implicit_cwd,
                Sink::new(output, sink_options),
                text,
                structured,
                |_, _| {},
                |_| Ok(()),
            )
        }
        (false, Some(mode)) => {
            let output = encoding::Writer::new(
                io::BufWriter::with_capacity(256 * 1024, stdout.lock()),
                mode,
            );
            execute_inputs(
                cfg,
                &inputs,
                implicit_cwd,
                Sink::new(output, sink_options),
                text,
                structured,
                |sink, info| {
                    sink.writer_mut().select(info);
                },
                encoding::Writer::finish,
            )
        }
        (true, Some(mode)) => {
            let mut stdout = color::SelectStdout::new(stdout.lock());
            if mode != cli::OutputEncoding::Same {
                stdout.enable_color();
            }
            let output =
                encoding::Writer::new(io::BufWriter::with_capacity(256 * 1024, stdout), mode);
            execute_inputs(
                cfg,
                &inputs,
                implicit_cwd,
                Sink::new(output, sink_options).with_style_writer(encoding::Writer::style),
                text,
                structured,
                |sink, info| {
                    if let Some(compatible) = sink.writer_mut().select(info) {
                        if compatible {
                            sink.writer_mut().inner_mut().get_mut().enable_color();
                            if use_syntax {
                                sink.set_theme(theme());
                            }
                        } else {
                            sink.disable_color();
                        }
                    }
                },
                encoding::Writer::finish,
            )
        }
    }
}

/// Processes all input operands (walking directories when `cfg.recursive` is
/// set) and returns the exit code.
#[allow(clippy::too_many_arguments)]
fn execute_inputs<W: Write>(
    cfg: &Config,
    inputs: &[&OsStr],
    implicit_cwd: bool,
    mut sink: Sink<W>,
    mut text: Text<'_>,
    mut structured: structured::Structured<'_>,
    select_output: impl Fn(&mut Sink<W>, encoding::InputEncoding),
    finish_output: impl FnOnce(&mut W) -> io::Result<()>,
) -> u8 {
    let mut any_error = false;
    let mut any_selected = false;
    // Bytes of stdin that were read but not used (after an --until line).
    let mut stdin_rest = Vec::new();
    let mut stdin_encoding = encoding::Input::default();
    let mut file_rest = Vec::new();
    let mut walk_rest = Vec::new();
    let start_file = |sink: &mut Sink<W>, label: &[u8]| {
        // The raw writer preserves data bytes, but explicit output encoding
        // still interprets file labels as UTF-8 (spec 5.1).
        if cfg.output_encoding == Some(cli::OutputEncoding::Same) {
            sink.start_file(String::from_utf8_lossy(label).as_bytes());
        } else {
            sink.start_file(label);
        }
    };
    // The output so far comes before a message (spec 5).
    macro_rules! flush_report {
        ($($part:expr),+) => {{
            if let Err(e) = sink.flush() {
                return output_error(&e);
            }
            report(&[$($part),+]);
        }};
    }
    let mut stdin_prefix = Vec::new();
    let mut file_prefix = Vec::new();
    for &input in inputs {
        if input == "-" {
            let lbl = label(input);
            start_file(&mut sink, &lbl);
            let stdin = io::stdin().lock();
            let routed = structured.route(
                None,
                &lbl,
                stdin,
                &mut stdin_prefix,
                &mut sink,
                &select_output,
            );
            let result = match routed {
                structured::Route::Text(source) => stdin_encoding.process(
                    source,
                    cfg.encoding,
                    &mut stdin_rest,
                    &mut text,
                    &mut sink,
                    &select_output,
                ),
                structured::Route::Done(result) => result,
            };
            stdin_prefix.clear();
            match result {
                Ok(()) => {}
                Err(text::Error::Input(e)) => {
                    flush_report!(&lbl, b": ", message(&e).as_bytes());
                    any_error = true;
                    continue;
                }
                Err(text::Error::Output(e)) => return output_error(&e),
            }
            match sink.end_file() {
                Ok(selected) => any_selected |= selected,
                Err(e) => return output_error(&e),
            }
            continue;
        }
        if cfg.recursive {
            let lbl = label(input);
            match std::fs::metadata(input) {
                Err(e) => {
                    flush_report!(&lbl, b": ", message(&e).as_bytes());
                    any_error = true;
                    continue;
                }
                Ok(meta) if meta.is_dir() => {
                    let walk = match walk::walk_dir(Path::new(input), &cfg.globs, implicit_cwd) {
                        Ok(w) => w,
                        Err(msg) => {
                            flush_report!(msg.as_bytes());
                            return 2;
                        }
                    };
                    for item in walk {
                        let path = match item {
                            Ok(p) => p,
                            Err(err) => {
                                match err.path {
                                    Some(p) => flush_report!(
                                        &label(p.as_os_str()),
                                        b": ",
                                        err.message.as_bytes()
                                    ),
                                    None => flush_report!(err.message.as_bytes()),
                                }
                                any_error = true;
                                continue;
                            }
                        };
                        let flbl = label(path.as_os_str());
                        let mut file = match walk::open_regular(&path) {
                            Ok(Some(f)) => f,
                            Ok(None) => continue,
                            Err(e) => {
                                flush_report!(&flbl, b": ", message(&e).as_bytes());
                                any_error = true;
                                continue;
                            }
                        };
                        if let Err(e) = walk::read_prefix(&mut file, &mut file_rest) {
                            file_rest.clear();
                            flush_report!(&flbl, b": ", message(&e).as_bytes());
                            any_error = true;
                            continue;
                        }
                        if walk::is_binary(&file_rest, cfg.encoding) {
                            file_rest.clear();
                            continue;
                        }
                        start_file(&mut sink, &flbl);
                        let routed = structured.route(
                            Some(&path),
                            &flbl,
                            file,
                            &mut file_rest,
                            &mut sink,
                            &select_output,
                        );
                        let result = match routed {
                            structured::Route::Text(source) => encoding::Input::default().process(
                                source,
                                cfg.encoding,
                                &mut walk_rest,
                                &mut text,
                                &mut sink,
                                &select_output,
                            ),
                            structured::Route::Done(result) => result,
                        };
                        walk_rest.clear();
                        file_rest.clear();
                        match result {
                            Ok(()) => {}
                            Err(text::Error::Input(e)) => {
                                flush_report!(&flbl, b": ", message(&e).as_bytes());
                                any_error = true;
                                continue;
                            }
                            Err(text::Error::Output(e)) => return output_error(&e),
                        }
                        match sink.end_file() {
                            Ok(selected) => any_selected |= selected,
                            Err(e) => return output_error(&e),
                        }
                    }
                    continue;
                }
                Ok(_) => {}
            }
        }
        let lbl = label(input);
        let result = match open(input) {
            Ok(file) => {
                start_file(&mut sink, &lbl);
                let path = Path::new(input);
                let routed = structured.route(
                    Some(path),
                    &lbl,
                    file,
                    &mut file_prefix,
                    &mut sink,
                    &select_output,
                );
                let result = match routed {
                    structured::Route::Text(source) => encoding::Input::default().process(
                        source,
                        cfg.encoding,
                        &mut file_rest,
                        &mut text,
                        &mut sink,
                        &select_output,
                    ),
                    structured::Route::Done(result) => result,
                };
                file_prefix.clear();
                file_rest.clear();
                result
            }
            Err(e) => Err(text::Error::Input(e)),
        };
        match result {
            Ok(()) => {}
            Err(text::Error::Input(e)) => {
                // No count line for an input with a read error (spec 4.5).
                flush_report!(&lbl, b": ", message(&e).as_bytes());
                any_error = true;
                continue;
            }
            Err(text::Error::Output(e)) => return output_error(&e),
        }
        match sink.end_file() {
            Ok(selected) => any_selected |= selected,
            Err(e) => return output_error(&e),
        }
    }
    if let Err(e) = finish_output(sink.writer_mut()).and_then(|()| sink.flush()) {
        return output_error(&e);
    }
    if any_error || structured.failed {
        2
    } else if any_selected {
        0
    } else {
        1
    }
}

/// The label of an input in headers, counts and errors: the file name as
/// its original bytes on Unix (spec 5), with control characters shown as
/// escapes (spec 9.1).
fn label(input: &OsStr) -> Cow<'_, [u8]> {
    if input == "-" {
        return Cow::Borrowed(b"(standard input)");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        escape_controls(input.as_bytes(), false)
    }
    #[cfg(not(unix))]
    match input.to_string_lossy() {
        Cow::Borrowed(s) => escape_controls(s.as_bytes(), false),
        Cow::Owned(s) => Cow::Owned(escape_controls(s.as_bytes(), false).into_owned()),
    }
}

/// Opens an input file. A directory is an error.
fn open(path: &OsStr) -> io::Result<File> {
    if std::fs::metadata(path)?.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    File::open(path)
}

/// A closed output pipe ends the program quietly with exit code 0.
fn output_error(e: &io::Error) -> u8 {
    if e.kind() == io::ErrorKind::BrokenPipe {
        0
    } else {
        report(&[b"write error: ", message(e).as_bytes()]);
        2
    }
}

/// The error text without the " (os error N)" suffix (spec 5).
fn message(e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::IsADirectory {
        return "is a directory".to_string();
    }
    let text = e.to_string();
    match text.find(" (os error ") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
}
