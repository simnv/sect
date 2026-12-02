//! Command-line parsing (spec section 3).

use std::ffi::OsString;

use encoding_rs::Encoding;

use crate::color::ColorChoice;
use crate::encoding;
use crate::highlight::{self, Syntax};
use crate::text::Select;

pub use crate::encoding::OutputEncoding;

/// Input format (`-f`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Auto,
    Text,
    Json,
    Jsonl,
    Yaml,
    Toml,
    Xml,
}

impl Format {
    /// True for a structured format (not `auto` or `text`).
    pub fn is_structured(self) -> bool {
        !matches!(self, Format::Auto | Format::Text)
    }
}

/// Structured output format (`-o`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Json,
    Yaml,
    Toml,
}

/// All settings of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Section patterns (`PATTERN` or `-e`). Empty: all lines of the range pass.
    pub patterns: Vec<String>,
    pub ignore_case: bool,
    pub fixed_strings: bool,
    pub cisco: bool,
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
    pub output: Option<OutputFormat>,
    /// JSON indentation override. None uses the terminal default.
    pub pretty: Option<bool>,
    /// Structured formats: test only keys (`-k`).
    pub keys_only: bool,
    /// JSON Lines: print the complete record that holds a selection (`-w`).
    pub whole_records: bool,
    /// Structured formats: test only scalar values (`-V`).
    pub values_only: bool,
    /// Structured formats: check the syntax of each document, also where
    /// the prefilter skips the engine (`--strict`).
    pub strict: bool,
    pub recursive: bool,
    pub globs: Vec<String>,
    pub files_with_matches: bool,
    pub encoding: Option<&'static Encoding>,
    pub output_encoding: Option<OutputEncoding>,
    pub no_filename: bool,
    pub color: ColorChoice,
    pub highlight: highlight::Choice,
    pub syntax: Option<Syntax>,
    /// The value of `--theme`. `SECT_THEME` is read only when highlighting is on.
    pub theme: Option<String>,
    pub color_depth: Option<u16>,
    /// Input operands. Empty: stdin (or current directory with `-r`). `-` is stdin.
    pub files: Vec<OsString>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            patterns: Vec::new(),
            ignore_case: false,
            fixed_strings: false,
            cisco: false,
            select: Select::Own,
            invert: false,
            count: false,
            begin: None,
            until: None,
            include: Vec::new(),
            exclude: Vec::new(),
            line_number: false,
            tab_width: 4,
            line_buffered: false,
            format: Format::Auto,
            output: None,
            pretty: None,
            keys_only: false,
            whole_records: false,
            values_only: false,
            strict: false,
            recursive: false,
            globs: Vec::new(),
            files_with_matches: false,
            encoding: None,
            output_encoding: None,
            no_filename: false,
            color: ColorChoice::Auto,
            highlight: highlight::Choice::Auto,
            syntax: None,
            theme: None,
            color_depth: None,
            files: Vec::new(),
        }
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Run(Box<Config>),
    Help,
    Version,
    EncodingList,
    SyntaxList,
    ThemeList,
    ThirdPartyNotices,
}

pub const USAGE: &str = "\
Usage: sect [OPTIONS] PATTERN [FILE...]
       sect [OPTIONS] (-e PATTERN | --begin RE | --until RE | --include RE | --exclude RE)... [FILE...]";

pub const HELP: &str = "\
Print lines (or structured members) matching PATTERN together with their
section, like the Cisco IOS output modifier '| section'. Supports indented
text, JSON, JSON Lines, YAML, TOML and XML.

Options:
  -e, --regexp RE        Section pattern (repeatable; matches if any matches)
  -i, --ignore-case      Match without case
  -F, --fixed-strings    Patterns are literal strings
      --cisco            Use Cisco regex boundaries (_)
  -p, --parent[=N]       Select the ancestor section N levels up (default 1;
                         -pp is 2, -p3 is 3)
  -t, --top              Select the top-level section of each match
  -v, --invert           Print everything except the selected sections
  -c, --count            Print only the count of selected sections (or lines
                         with -v or no section pattern)
      --begin RE         Drop the lines before the first line that matches RE
      --until RE         Stop after the first line that matches RE (inclusive)
      --include RE       After selection, keep only matching lines (repeatable)
      --exclude RE       After selection, drop matching lines (repeatable)
  -n, --line-number      Prefix each line with its line number
      --tab-width N      Width of a tab for indentation, 1 to 255 (default 4)
      --line-buffered    Flush the output after each line
  -f, --format FMT       Input format: auto (default), text, json, jsonl, yaml,
                         toml or xml
  -o, --output FMT       Convert the structured selection to json, yaml or toml
      --pretty           With -o json: indent a single document by two spaces
                         (default on a terminal). Streams stay compact
      --compact          With -o json: compact output (default when piped or
                         streaming)
  -w, --whole            JSON Lines: print the complete record that holds a
                         selection (with -v: the records with no selection).
                         A blank line is not a record
  -k, --key              Structured formats: test only keys
  -V, --value            Structured formats: test only scalar values
      --strict           Structured formats: validate every document and JSON
                         Lines record (do not skip non-matching ones)
  -r, --recursive        Walk directories (obeys .gitignore, skips hidden and
                         binary files)
  -g, --glob GLOB        With -r: include or exclude (!GLOB) paths (repeatable)
  -l, --files-with-matches
                         Print only the names of files with a selection
      --encoding ENC     Input encoding (default auto; 'list' prints names)
      --output-encoding ENC
                         Output encoding, or 'same' to use the input encoding
      --no-filename      Do not print file headers
      --color WHEN       When to use color: auto (default), always or never
                         (auto respects NO_COLOR and TERM=dumb)
      --highlight WHEN   Syntax colors: auto (default) on a terminal with color,
                         always to force color even with NO_COLOR or a pipe
                         (for less -R), or never to color only hits and file
                         headers. --color never wins. -c and -l have no
                         syntax colors
      --syntax NAME      Syntax for colors only (default: detected from the
                         format, the extension or the content)
      --list-syntaxes    Print syntax names, families and aliases
      --theme NAME       Theme of syntax colors (also SECT_THEME). A family
                         name (sect, solarized, gruvbox) selects its light
                         variant if COLORFGBG names a light background, else
                         its dark variant
      --list-themes      Print theme names, families and backgrounds
      --color-depth N    Colors of the terminal: 24 (bit), 256 or 16
                         (default from COLORTERM and TERM)
  -h, --help             Print this help
      --version          Print the version
      --third-party-notices
                         Print third-party license texts

With no FILE, or FILE '-', read stdin (with -r and no FILE, search '.').
Exit status: 0 if anything was selected, 1 if nothing matched, 2 on error.";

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
    // Sum of the parent levels (spec 3: each -p adds one, -pN and
    // --parent=N add N).
    let mut parent: u32 = 0;
    let mut top = false;
    let args = split_parent_levels(args.into_iter().map(Into::into).collect());
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(argument_error)? {
        match arg {
            Short('e') | Long("regexp") => cfg.patterns.push(text(parser.value())?),
            Short('i') | Long("ignore-case") => cfg.ignore_case = true,
            Short('F') | Long("fixed-strings") => cfg.fixed_strings = true,
            Long("cisco") => {
                no_value(&mut parser, "--cisco")?;
                cfg.cisco = true;
            }
            Short('p') => parent += 1,
            Long("parent") => {
                parent += match parser.optional_value() {
                    None => 1,
                    Some(value) => level(&text(Ok(value))?)?,
                };
            }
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
                        let value = crate::escape_diagnostic_value(&value);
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
                    "json" => Format::Json,
                    "jsonl" => Format::Jsonl,
                    "toml" => Format::Toml,
                    "xml" => Format::Xml,
                    "yaml" | "yml" => Format::Yaml,
                    _ => {
                        let value = crate::escape_diagnostic_value(&value);
                        return Err(format!(
                            "invalid format '{value}': use auto, text, json, jsonl, yaml, toml or xml"
                        ));
                    }
                };
            }
            Short('r') | Long("recursive") => cfg.recursive = true,
            Short('g') | Long("glob") => cfg.globs.push(text(parser.value())?),
            Short('l') | Long("files-with-matches") => cfg.files_with_matches = true,
            Long("color" | "colour") => cfg.color = ColorChoice::parse(&text(parser.value())?)?,
            Long("highlight") => cfg.highlight = highlight::Choice::parse(&text(parser.value())?)?,
            Long("syntax") => {
                let name = text(parser.value())?;
                cfg.syntax = Some(Syntax::parse(&name).ok_or_else(|| {
                    let name = crate::escape_diagnostic_value(&name);
                    format!("unknown syntax '{name}': use --list-syntaxes to see the names")
                })?);
            }
            Long("list-syntaxes") => {
                no_value(&mut parser, "--list-syntaxes")?;
                return Ok(Action::SyntaxList);
            }
            Long("theme") => {
                let name = text(parser.value())?;
                if !highlight::is_theme(&name) {
                    let name = crate::escape_diagnostic_value(&name);
                    return Err(format!(
                        "unknown theme '{name}': use --list-themes to see the names"
                    ));
                }
                cfg.theme = Some(name);
            }
            Long("list-themes") => {
                no_value(&mut parser, "--list-themes")?;
                return Ok(Action::ThemeList);
            }
            Long("color-depth") => {
                let value = text(parser.value())?;
                cfg.color_depth = Some(match value.as_str() {
                    "24" => 24,
                    "256" => 256,
                    "16" => 16,
                    _ => {
                        let value = crate::escape_diagnostic_value(&value);
                        return Err(format!("invalid color depth '{value}': use 24, 256 or 16"));
                    }
                });
            }
            Long("encoding") => {
                let name = text(parser.value())?;
                cfg.encoding = match name.as_str() {
                    "auto" => None,
                    "list" => return Ok(Action::EncodingList),
                    _ => Some(encoding::named("--encoding", &name)?),
                };
            }
            Long("output-encoding") => {
                let name = text(parser.value())?;
                cfg.output_encoding = Some(if name == "same" {
                    OutputEncoding::Same
                } else {
                    OutputEncoding::Named(encoding::named("--output-encoding", &name)?)
                });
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
            Long("third-party-notices") => {
                no_value(&mut parser, "--third-party-notices")?;
                return Ok(Action::ThirdPartyNotices);
            }
            Short('k') | Long("key") => cfg.keys_only = true,
            Short('w') | Long("whole") => cfg.whole_records = true,
            Short('V') | Long("value") => cfg.values_only = true,
            Long("strict") => {
                no_value(&mut parser, "--strict")?;
                cfg.strict = true;
            }
            Short('o') | Long("output") => {
                let value = text(parser.value())?;
                cfg.output = Some(match value.as_str() {
                    "json" => OutputFormat::Json,
                    "yaml" => OutputFormat::Yaml,
                    "toml" => OutputFormat::Toml,
                    _ => {
                        let value = crate::escape_diagnostic_value(&value);
                        return Err(format!(
                            "invalid output format '{value}': use json, yaml or toml"
                        ));
                    }
                });
            }
            Long(name @ ("pretty" | "compact")) => {
                let pretty = name == "pretty";
                no_value(&mut parser, if pretty { "--pretty" } else { "--compact" })?;
                cfg.pretty = Some(pretty);
            }
            Value(v) => positional.push(v),
            _ => return Err(argument_error(arg.unexpected())),
        }
    }
    if cfg.cisco && cfg.fixed_strings {
        return Err("--cisco cannot be used with --fixed-strings (-F)".into());
    }
    if cfg.keys_only && cfg.values_only {
        return Err("--key (-k) cannot be used with --value (-V)".into());
    }
    if cfg.whole_records {
        if !matches!(cfg.format, Format::Auto | Format::Jsonl) {
            return Err(
                "--whole (-w) is only for JSON Lines input (use -f jsonl or -f auto)".into(),
            );
        }
        if cfg.begin.is_some() || cfg.until.is_some() {
            return Err("--whole (-w) cannot be used with --begin or --until".into());
        }
    }
    if cfg.format.is_structured() && (cfg.begin.is_some() || cfg.until.is_some()) {
        return Err("--begin and --until cannot be used with a structured format (-f)".into());
    }
    if cfg.output.is_some()
        && let Some(option) = [
            (cfg.format == Format::Text, "-f text"),
            (cfg.line_number, "--line-number (-n)"),
            (!cfg.include.is_empty(), "--include"),
            (!cfg.exclude.is_empty(), "--exclude"),
            (cfg.begin.is_some(), "--begin"),
            (cfg.until.is_some(), "--until"),
        ]
        .into_iter()
        .find_map(|(present, option)| present.then_some(option))
    {
        return Err(format!("{option} cannot be used with --output (-o)"));
    }
    if cfg.pretty.is_some() && cfg.output != Some(OutputFormat::Json) {
        return Err("--pretty and --compact require --output json".into());
    }
    if parent > 255 {
        return Err(format!("parent level {parent} is too large: use 1 to 255"));
    }
    cfg.select = if top {
        Select::Top
    } else if parent > 0 {
        Select::Parent(parent as u8)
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
    if cfg.whole_records && cfg.patterns.is_empty() {
        return Err("--whole (-w) needs a section pattern".into());
    }
    Ok(Action::Run(Box::new(cfg)))
}

/// A parent level: a number from 1 to 255.
fn level(value: &str) -> Result<u32, String> {
    match value.parse::<u8>() {
        Ok(n) if n > 0 => Ok(u32::from(n)),
        _ => {
            let value = crate::escape_diagnostic_value(value);
            Err(format!(
                "invalid parent level '{value}': use a number from 1 to 255"
            ))
        }
    }
}

/// Short options that take a value: the rest of their word, or the next
/// argument, is the value.
const SHORT_WITH_VALUE: &[char] = &['e', 'f', 'g', 'o'];

/// Long options that take a value (as the next argument if there is no `=`).
const LONG_WITH_VALUE: &[&str] = &[
    "--regexp",
    "--begin",
    "--until",
    "--include",
    "--exclude",
    "--tab-width",
    "--format",
    "--glob",
    "--color",
    "--colour",
    "--highlight",
    "--syntax",
    "--theme",
    "--color-depth",
    "--encoding",
    "--output",
    "--output-encoding",
];

/// Rewrites a short `p` with attached digits (`-p2`, `-vp3n`) as
/// `--parent=N`, because `lexopt` does not split digits from a short option.
/// Values of options (`-ep2`, `-e -p2`) and the arguments after `--` stay
/// unchanged.
fn split_parent_levels(args: Vec<OsString>) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let Some(word) = arg.to_str() else {
            out.push(arg);
            continue;
        };
        if word == "--" {
            out.push(arg);
            out.extend(args.by_ref());
            break;
        }
        if word.starts_with("--") {
            let takes_value = !word.contains('=') && LONG_WITH_VALUE.contains(&word);
            out.push(arg);
            if takes_value {
                out.extend(args.next());
            }
            continue;
        }
        if !word.starts_with('-') || word.len() < 2 {
            out.push(arg);
            continue;
        }
        let chars: Vec<char> = word[1..].chars().collect();
        let mut cluster = String::from("-");
        let mut i = 0;
        let mut value_follows = false;
        while i < chars.len() {
            let c = chars[i];
            if SHORT_WITH_VALUE.contains(&c) {
                cluster.extend(&chars[i..]);
                value_follows = i + 1 == chars.len();
                break;
            }
            let digits = chars[i + 1..]
                .iter()
                .take_while(|d| d.is_ascii_digit())
                .count();
            if c == 'p' && digits > 0 {
                if cluster.len() > 1 {
                    out.push(OsString::from(std::mem::replace(&mut cluster, "-".into())));
                }
                let level: String = chars[i + 1..i + 1 + digits].iter().collect();
                out.push(OsString::from(format!("--parent={level}")));
                i += 1 + digits;
                continue;
            }
            cluster.push(c);
            i += 1;
        }
        if cluster.len() > 1 {
            out.push(OsString::from(cluster));
        }
        if value_follows {
            out.extend(args.next());
        }
    }
    out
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
    value.map_err(argument_error)?.into_string().map_err(|v| {
        let value = crate::escape_diagnostic_bytes(v.as_encoded_bytes());
        format!("argument is not valid UTF-8: {value}")
    })
}

fn argument_error(error: lexopt::Error) -> String {
    match error {
        lexopt::Error::UnexpectedOption(option) => {
            let option = crate::escape_diagnostic_value(&option);
            format!("invalid option '{option}'")
        }
        lexopt::Error::UnexpectedValue { option, value } => {
            let option = crate::escape_diagnostic_value(&option);
            let value = crate::escape_diagnostic_bytes(value.as_encoded_bytes());
            format!("unexpected argument for option '{option}': \"{value}\"")
        }
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Config {
        match parse(args) {
            Ok(Action::Run(c)) => *c,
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
        assert_eq!(c.select, Select::Parent(1));
        assert_eq!(c.patterns, ["x", "y"]);
        assert_eq!(c.tab_width, 4);
        assert_eq!(c.format, Format::Text);
        assert_eq!(c.files, ["-z"]);
        assert_eq!(run(&["-p", "-t", "x"]).select, Select::Top);
        assert_eq!(run(&["-e", "-x"]).patterns, ["-x"]);
        assert_eq!(run(&["--", "-x"]).patterns, ["-x"]);
    }

    #[test]
    fn parent_levels() {
        let level = |args: &[&str]| run(args).select;
        assert_eq!(level(&["-p", "x"]), Select::Parent(1));
        assert_eq!(level(&["-pp", "x"]), Select::Parent(2));
        assert_eq!(level(&["-ppp", "x"]), Select::Parent(3));
        assert_eq!(level(&["-p", "-p", "x"]), Select::Parent(2));
        assert_eq!(level(&["-p2", "x"]), Select::Parent(2));
        assert_eq!(level(&["-p17", "x"]), Select::Parent(17));
        assert_eq!(level(&["-vp3n", "x"]), Select::Parent(3));
        assert_eq!(level(&["--parent", "x"]), Select::Parent(1));
        assert_eq!(level(&["--parent=2", "x"]), Select::Parent(2));
        assert_eq!(level(&["--parent=255", "x"]), Select::Parent(255));
        assert_eq!(level(&["-p255", "x"]), Select::Parent(255));
        assert_eq!(level(&["-t", "-pp", "x"]), Select::Top);
        let c = run(&["-vp3n", "x"]);
        assert!(c.invert && c.line_number);
        // A separate word is never the level.
        let c = run(&["-p", "2", "file"]);
        assert_eq!(c.select, Select::Parent(1));
        assert_eq!(c.patterns, ["2"]);
        assert_eq!(c.files, ["file"]);
        let c = run(&["--parent", "2"]);
        assert_eq!(c.patterns, ["2"]);
        // Digits after a value option are its value.
        assert_eq!(run(&["-ep2"]).patterns, ["p2"]);
        assert_eq!(run(&["-e", "-p2"]).patterns, ["-p2"]);
        assert_eq!(run(&["--regexp", "-p2"]).patterns, ["-p2"]);
        assert_eq!(run(&["--", "-p2"]).patterns, ["-p2"]);
        let e = parse(["-fp2", "-e", "x"]).unwrap_err();
        assert!(e.contains("format 'p2'"), "-f takes the value p2: {e}");
    }

    #[test]
    fn parent_level_errors() {
        for args in [
            &["-p0", "x"][..],
            &["-p256", "x"],
            &["--parent=0", "x"],
            &["--parent=256", "x"],
            &["--parent=x", "x"],
            &["--parent=", "x"],
            &["-p200", "-p100", "x"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn structured_options() {
        for (name, format) in [
            ("auto", Format::Auto),
            ("text", Format::Text),
            ("json", Format::Json),
            ("jsonl", Format::Jsonl),
            ("yaml", Format::Yaml),
            ("yml", Format::Yaml),
            ("toml", Format::Toml),
            ("xml", Format::Xml),
        ] {
            assert_eq!(run(&["-f", name, "x"]).format, format);
        }
        let c = run(&["-k", "--strict", "x"]);
        assert!(c.keys_only && !c.values_only && c.strict);
        assert!(run(&["-w", "x"]).whole_records);
        assert!(run(&["--whole", "-f", "jsonl", "x"]).whole_records);
        for args in [
            &["-w", "-f", "json", "x"][..],
            &["-w", "-f", "text", "x"],
            &["-w", "--begin", "a", "x"],
            &["-w", "--include", "a"],
        ] {
            assert!(parse(args.iter().copied()).is_err(), "{args:?}");
        }
        let c = run(&["--value", "x"]);
        assert!(c.values_only && !c.keys_only && !c.strict);
        // --begin and --until select text in auto mode.
        assert_eq!(run(&["--begin", "a", "x"]).format, Format::Auto);
    }

    #[test]
    fn default_tab_width_is_four() {
        assert_eq!(run(&["x"]).tab_width, 4);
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
            &["-f", "csv", "p"],
            &["-k", "-V", "p"],
            &["-f", "json", "--begin", "x", "p"],
            &["-f", "xml", "--until=x", "p"],
            &["--strict=1", "p"],
            &["--cisco", "-F", "p"],
            &["--color=yes", "p"],
            &["--color"],
            &["-g"],
            &["-c=1", "p"],
            &["-e"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn recursion_globs_files_and_color_options() {
        let c = run(&[
            "-rl",
            "-g",
            "*.cfg",
            "--glob=!*.bak",
            "--color=always",
            "pat",
            "dir",
        ]);
        assert!(c.recursive);
        assert!(c.files_with_matches);
        assert_eq!(c.globs, ["*.cfg", "!*.bak"]);
        assert_eq!(c.color, ColorChoice::Always);
        assert_eq!(c.patterns, ["pat"]);
        assert_eq!(c.files, ["dir"]);

        assert_eq!(run(&["--colour", "never", "pat"]).color, ColorChoice::Never);
        assert_eq!(run(&["--color", "auto", "pat"]).color, ColorChoice::Auto);
        assert_eq!(run(&["pat"]).color, ColorChoice::Auto);
        assert_eq!(run(&["-gp2", "-e", "x"]).globs, ["p2"]);
    }
}
