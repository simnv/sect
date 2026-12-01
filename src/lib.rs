//! `sect`: Cisco-style `section` filter. See `.scratch/section-cli/spec.md`.
//!
//! Pipeline: [`cli::parse`] makes a [`cli::Config`]; the patterns become
//! [`matcher::Matcher`]s; [`text::process`] runs the range and section stages
//! on each input; the [`sink::Sink`] does the line filters, line numbers,
//! headers, count and the buffered write.

pub mod cli;
pub mod lines;
pub mod matcher;
pub mod sink;
pub mod text;

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use cli::{Action, Config};
use matcher::{MatchOptions, Matcher};
use sink::{Count, Sink, SinkOptions};
use text::TextOptions;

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
        Err(msg) => {
            eprintln!(
                "sect: {msg}\n{}\nTry 'sect --help' for more information.",
                cli::USAGE
            );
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
        Err(e) => {
            eprintln!("sect: write error: {}", message(&e));
            2
        }
    }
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
            eprintln!("sect: {msg}");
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
    let mut sink = Sink::new(
        io::BufWriter::with_capacity(128 * 1024, stdout.lock()),
        SinkOptions {
            include,
            exclude,
            line_numbers: cfg.line_number,
            count,
            headers: several && !cfg.no_filename,
            count_labels: several && !cfg.no_filename,
            flush_chunks: interactive,
        },
    );
    let text = TextOptions {
        section: section.as_ref(),
        select: cfg.select,
        invert: cfg.invert,
        begin: begin.as_ref(),
        until: until.as_ref(),
        tab_width: cfg.tab_width,
    };

    let mut any_error = false;
    let mut any_selected = false;
    for &input in &inputs {
        let label = if input == "-" {
            "(standard input)".into()
        } else {
            input.to_string_lossy()
        };
        let mut opened = true;
        let result = if input == "-" {
            sink.start_file(&label);
            text::process(&text, io::stdin().lock(), &mut sink)
        } else {
            match open(input) {
                Ok(file) => {
                    sink.start_file(&label);
                    text::process(&text, file, &mut sink)
                }
                Err(e) => {
                    opened = false;
                    Err(text::Error::Input(e))
                }
            }
        };
        match result {
            Ok(()) => {}
            Err(text::Error::Input(e)) => {
                eprintln!("sect: {label}: {}", message(&e));
                any_error = true;
            }
            Err(text::Error::Output(e)) => return output_error(&e),
        }
        if !opened {
            continue;
        }
        match sink.end_file() {
            Ok(selected) => any_selected |= selected,
            Err(e) => return output_error(&e),
        }
    }
    if let Err(e) = sink.flush() {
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

/// Opens an input file. A directory is an error.
fn open(path: &OsStr) -> io::Result<File> {
    if std::fs::metadata(path)?.is_dir() {
        return Err(io::Error::other("Is a directory"));
    }
    File::open(path)
}

/// A closed output pipe ends the program quietly with exit code 0.
fn output_error(e: &io::Error) -> u8 {
    if e.kind() == io::ErrorKind::BrokenPipe {
        0
    } else {
        eprintln!("sect: write error: {}", message(e));
        2
    }
}

/// The error text without the " (os error N)" suffix.
fn message(e: &io::Error) -> String {
    let text = e.to_string();
    match text.find(" (os error ") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
}
