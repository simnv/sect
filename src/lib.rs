//! `sect`: Cisco-style `section` filter. See `.scratch/section-cli/spec.md`.
//!
//! Pipeline: [`cli::parse`] makes a [`cli::Config`]; the patterns become
//! [`matcher::Matcher`]s; [`text::Text`] runs the range and section stages
//! on each input; the [`sink::Sink`] does the line filters, line numbers,
//! headers, count and the buffered write.

#![forbid(unsafe_code)]

mod cisco;
pub mod cli;
mod encoding;
pub mod format;
pub mod json;
pub mod lines;
pub mod matcher;
pub mod sink;
pub mod text;
pub mod toml;
pub mod xml;

use std::borrow::Cow;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, IsTerminal, Write};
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
        Ok(Action::EncodingList) => print(&format!("{}\n", encoding::NAMES)),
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
fn report(parts: &[&[u8]]) {
    let mut err = io::stderr().lock();
    let mut line = b"sect: ".to_vec();
    for part in parts {
        line.extend_from_slice(part);
    }
    line.push(b'\n');
    let _ = err.write_all(&line);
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
            let patterns = patterns
                .iter()
                .map(|pattern| cisco::translate(pattern))
                .collect::<Result<Vec<_>, _>>()?;
            Matcher::new(&patterns, opts).map(Some)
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

    let stdin_only = [OsStr::new("-")];
    let inputs: Vec<&OsStr> = if cfg.files.is_empty() {
        stdin_only.to_vec()
    } else {
        cfg.files.iter().map(|f| f.as_os_str()).collect()
    };
    let several = inputs.len() > 1;
    let count = cfg.count.then(|| {
        if section.is_some() && !cfg.invert {
            Count::Sections
        } else {
            Count::Lines
        }
    });
    let stdout = io::stdout();
    let interactive = stdout.is_terminal();
    let output = io::BufWriter::with_capacity(256 * 1024, stdout.lock());
    let sink_options = SinkOptions {
        include,
        exclude,
        line_numbers: cfg.line_number,
        count,
        headers: several && !cfg.no_filename,
        count_labels: several && !cfg.no_filename,
        flush_chunks: interactive,
        line_buffered: cfg.line_buffered,
    };
    let text = Text::new(TextOptions {
        section: section.as_ref(),
        select: cfg.select,
        invert: cfg.invert,
        begin: begin.as_ref(),
        until: until.as_ref(),
        tab_width: cfg.tab_width,
    });

    if let Some(mode) = cfg.output_encoding {
        let output = encoding::Writer::new(output, mode);
        execute_inputs(
            cfg,
            &inputs,
            Sink::new(output, sink_options),
            text,
            encoding::Writer::select,
            encoding::Writer::finish,
        )
    } else {
        execute_inputs(
            cfg,
            &inputs,
            Sink::new(output, sink_options),
            text,
            |_, _| {},
            |_| Ok(()),
        )
    }
}

fn execute_inputs<W: Write>(
    cfg: &Config,
    inputs: &[&OsStr],
    mut sink: Sink<W>,
    mut text: Text<'_>,
    select_output: impl Fn(&mut W, &'static encoding_rs::Encoding),
    finish_output: impl FnOnce(&mut W) -> io::Result<()>,
) -> u8 {
    let mut any_error = false;
    let mut any_selected = false;
    // Bytes of stdin that were read but not used (after an --until line).
    let mut stdin_rest = Vec::new();
    let mut stdin_encoding = encoding::Input::default();
    let mut file_rest = Vec::new();
    for &input in inputs {
        let label = label(input);
        let result = if input == "-" {
            sink.start_file(&label);
            stdin_encoding.process(
                io::stdin().lock(),
                cfg.encoding,
                &mut stdin_rest,
                &mut text,
                &mut sink,
                &select_output,
            )
        } else {
            match open(input) {
                Ok(file) => {
                    sink.start_file(&label);
                    let result = encoding::Input::default().process(
                        file,
                        cfg.encoding,
                        &mut file_rest,
                        &mut text,
                        &mut sink,
                        &select_output,
                    );
                    file_rest.clear();
                    result
                }
                Err(e) => Err(text::Error::Input(e)),
            }
        };
        match result {
            Ok(()) => {}
            Err(text::Error::Input(e)) => {
                // No count line for an input with a read error (spec 4.5).
                report(&[&label, b": ", message(&e).as_bytes()]);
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
    if any_error {
        2
    } else if any_selected {
        0
    } else {
        1
    }
}

/// The label of an input in headers, counts and errors: the file name as
/// its original bytes on Unix (spec 5).
fn label(input: &OsStr) -> Cow<'_, [u8]> {
    if input == "-" {
        return Cow::Borrowed(b"(standard input)");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Cow::Borrowed(input.as_bytes())
    }
    #[cfg(not(unix))]
    match input.to_string_lossy() {
        Cow::Borrowed(s) => Cow::Borrowed(s.as_bytes()),
        Cow::Owned(s) => Cow::Owned(s.into_bytes()),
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
