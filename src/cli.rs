//! Command-line parsing (spec section 3).

use std::ffi::OsString;

use crate::text::Select;

/// Input format (`-f`). Only text mode exists in this milestone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Auto,
    Text,
}

/// All settings of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Section patterns (`PATTERN` or `-e`). Empty: all lines of the range pass.
    pub patterns: Vec<String>,
    pub ignore_case: bool,
    pub fixed_strings: bool,
    pub select: Select,
    pub invert: bool,
    pub count: bool,
    pub begin: Option<String>,
    pub until: Option<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub line_number: bool,
    pub tab_width: usize,
    /// Flush the output after each line (`--line-buffered`).
    pub line_buffered: bool,
    pub format: Format,
    pub no_filename: bool,
    /// Input operands. Empty: stdin. `-` is stdin.
    pub files: Vec<OsString>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            patterns: Vec::new(),
            ignore_case: false,
            fixed_strings: false,
            select: Select::Own,
            invert: false,
            count: false,
            begin: None,
            until: None,
            include: Vec::new(),
            exclude: Vec::new(),
            line_number: false,
            tab_width: 8,
            line_buffered: false,
            format: Format::Auto,
            no_filename: false,
            files: Vec::new(),
        }
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Run(Config),
    Help,
    Version,
}

pub const USAGE: &str = "\
Usage: sect [OPTIONS] PATTERN [FILE...]
       sect [OPTIONS] (-e PATTERN | --begin RE | --until RE | --include RE | --exclude RE)... [FILE...]";

pub const HELP: &str = "\
Print the lines that match PATTERN together with their indented section,
like the Cisco IOS output modifier '| section'.

Options:
  -e, --regexp RE        Section pattern (repeatable; a line matches if one matches)
  -i, --ignore-case      Match without case
  -F, --fixed-strings    Patterns are literal strings
  -p, --parent           Select the section of the parent of each match
  -t, --top              Select the top-level section of each match
  -v, --invert           Print all lines except the selected sections
  -c, --count            Print only the number of selected sections
      --begin RE         Drop the lines before the first line that matches RE
      --until RE         Stop after the first line that matches RE
      --include RE       After selection, keep only the lines that match RE
      --exclude RE       After selection, drop the lines that match RE
  -n, --line-number      Prefix each line with its line number
      --tab-width N      Width of a tab for indentation, 1 to 255 (default 8)
      --line-buffered    Flush the output after each line
  -f, --format FMT       Input format: auto (default) or text
      --no-filename      Do not print file headers
  -h, --help             Print this help
      --version          Print the version

With no FILE, or FILE '-', read stdin.
Exit status: 0 if a line was selected, 1 if not, 2 on error.";

/// Parses the arguments (without the program name). The error is a usage
/// message for the user.
pub fn parse<I>(args: I) -> Result<Action, String>
where
    I: IntoIterator,
    I::Item: Into<OsString>,
{
    use lexopt::prelude::*;

    let mut cfg = Config::default();
    let mut positional: Vec<OsString> = Vec::new();
    let (mut parent, mut top) = (false, false);
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Short('e') | Long("regexp") => cfg.patterns.push(text(parser.value())?),
            Short('i') | Long("ignore-case") => cfg.ignore_case = true,
            Short('F') | Long("fixed-strings") => cfg.fixed_strings = true,
            Short('p') | Long("parent") => parent = true,
            Short('t') | Long("top") => top = true,
            Short('v') | Long("invert") => cfg.invert = true,
            Short('c') | Long("count") => cfg.count = true,
            Long("begin") => cfg.begin = Some(text(parser.value())?),
            Long("until") => cfg.until = Some(text(parser.value())?),
            Long("include") => cfg.include.push(text(parser.value())?),
            Long("exclude") => cfg.exclude.push(text(parser.value())?),
            Short('n') | Long("line-number") => cfg.line_number = true,
            Long("tab-width") => {
                let value = text(parser.value())?;
                cfg.tab_width = match value.parse::<u8>() {
                    Ok(n) if n > 0 => usize::from(n),
                    _ => {
                        return Err(format!(
                            "invalid tab width '{value}': use a number from 1 to 255"
                        ));
                    }
                };
            }
            Short('f') | Long("format") => {
                let value = text(parser.value())?;
                cfg.format = match value.as_str() {
                    "auto" => Format::Auto,
                    "text" => Format::Text,
                    "json" | "jsonl" | "yaml" | "toml" | "xml" => {
                        return Err(format!("format '{value}' is not supported yet"));
                    }
                    _ => {
                        return Err(format!(
                            "invalid format '{value}': use auto, text, json, jsonl, yaml, toml or xml"
                        ));
                    }
                };
            }
            Long("no-filename") => cfg.no_filename = true,
            Long("line-buffered") => cfg.line_buffered = true,
            Short('h') => return Ok(Action::Help),
            Long("help") => {
                no_value(&mut parser, "--help")?;
                return Ok(Action::Help);
            }
            Long("version") => {
                no_value(&mut parser, "--version")?;
                return Ok(Action::Version);
            }
            Short('r' | 'g' | 'l' | 'o' | 'k' | 'V')
            | Long(
                "recursive" | "glob" | "files-with-matches" | "color" | "colour" | "encoding"
                | "cisco" | "output" | "key" | "value",
            ) => {
                let name = match arg {
                    Short(c) => format!("-{c}"),
                    Long(l) => format!("--{l}"),
                    Value(_) => unreachable!(),
                };
                return Err(format!("option '{name}' is not supported yet"));
            }
            Value(v) => positional.push(v),
            _ => return Err(arg.unexpected().to_string()),
        }
    }
    cfg.select = if top {
        Select::Top
    } else if parent {
        Select::Parent
    } else {
        Select::Own
    };
    let has_filter = !cfg.patterns.is_empty()
        || cfg.begin.is_some()
        || cfg.until.is_some()
        || !cfg.include.is_empty()
        || !cfg.exclude.is_empty();
    let mut operands = positional.into_iter();
    if !has_filter {
        let pattern = operands.next().ok_or("no pattern given")?;
        cfg.patterns.push(text(Ok(pattern))?);
    }
    cfg.files = operands.collect();
    Ok(Action::Run(cfg))
}

/// `--help=x` and `--version=x` are usage errors (spec 3).
fn no_value(parser: &mut lexopt::Parser, name: &str) -> Result<(), String> {
    match parser.optional_value() {
        Some(_) => Err(format!("option '{name}' takes no value")),
        None => Ok(()),
    }
}

/// An option value or pattern as UTF-8 text.
fn text(value: Result<OsString, lexopt::Error>) -> Result<String, String> {
    value
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|v| format!("argument is not valid UTF-8: {}", v.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Config {
        match parse(args) {
            Ok(Action::Run(c)) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn first_positional_is_the_pattern() {
        let c = run(&["-i", "x", "a", "-", "b"]);
        assert_eq!(c.patterns, ["x"]);
        assert_eq!(c.files, ["a", "-", "b"]);
        assert!(c.ignore_case);
    }

    #[test]
    fn filters_make_all_positionals_files() {
        for args in [
            &["-e", "x", "a"][..],
            &["--begin", "x", "a"],
            &["--until=x", "a"],
            &["--include", "x", "a"],
            &["--exclude", "x", "a"],
        ] {
            assert_eq!(run(args).files, ["a"], "{args:?}");
        }
    }

    #[test]
    fn option_forms() {
        let c = run(&[
            "-vpn",
            "-ex",
            "--regexp=y",
            "--tab-width=4",
            "-ftext",
            "--",
            "-z",
        ]);
        assert!(c.invert && c.line_number);
        assert_eq!(c.select, Select::Parent);
        assert_eq!(c.patterns, ["x", "y"]);
        assert_eq!(c.tab_width, 4);
        assert_eq!(c.format, Format::Text);
        assert_eq!(c.files, ["-z"]);
        assert_eq!(run(&["-p", "-t", "x"]).select, Select::Top);
        assert_eq!(run(&["-e", "-x"]).patterns, ["-x"]);
        assert_eq!(run(&["--", "-x"]).patterns, ["-x"]);
    }

    #[test]
    fn last_begin_and_until_are_used() {
        let c = run(&["--begin", "a", "--begin=b", "--until", "c", "--until", "d"]);
        assert_eq!(c.begin.as_deref(), Some("b"));
        assert_eq!(c.until.as_deref(), Some("d"));
        assert!(run(&["--line-buffered", "x"]).line_buffered);
        assert_eq!(run(&["--tab-width", "255", "x"]).tab_width, 255);
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(["-h"]), Ok(Action::Help));
        assert_eq!(parse(["x", "--help"]), Ok(Action::Help));
        assert_eq!(parse(["--version"]), Ok(Action::Version));
    }

    #[test]
    fn usage_errors() {
        for args in [
            &[][..],
            &["-i"],
            &["-x", "p"],
            &["--tab-width", "0", "p"],
            &["--tab-width", "z", "p"],
            &["--tab-width", "256", "p"],
            &["--help=x"],
            &["--version=1"],
            &["-f", "json", "p"],
            &["-f", "csv", "p"],
            &["-r", "p"],
            &["--cisco", "p"],
            &["--color=never", "p"],
            &["-c=1", "p"],
            &["-e"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }
}
