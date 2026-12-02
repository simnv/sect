//! Format detection (spec section 6): the file extension, then a sniff of
//! the first bytes of the input.
//!
//! The sniff selects a structured format only on complete evidence inside
//! the window:
//!
//! - XML: a complete XML declaration or start tag. Before the start tag,
//!   skip white space, XML comments, and processing instructions.
//! - JSON Lines: the first two non-blank lines are each one complete JSON
//!   value, and the first one is an object or an array. (A file of scalar
//!   lines, such as numbers, stays text.)
//! - JSON: the whole input is one complete JSON value (an object, an array
//!   or a scalar). An input longer than the window that is not JSON Lines
//!   is text: a value that the window cuts is not evidence.
//! - YAML: a document start mark followed by a mapping line, or a block
//!   collection with enough evidence to distinguish it from text.
//!
//! A wrong guess loses nothing: a whole document that the sniff selected
//! and that does not parse is read again as text (see `structured`).
//!
//! Everything else is text: TOML is never sniffed (it overlaps INI files).
//! The sniff reads more input only while a format is still possible.

use std::ffi::OsStr;
use std::path::Path;

use crate::format::{Query, Scope};

mod implicit_yaml;

/// The size of the sniff window.
pub const SNIFF_LEN: usize = 16 * 1024;

/// A structured format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Json,
    Jsonl,
    Toml,
    Xml,
    Yaml,
}

impl Kind {
    /// The name of the format in error messages.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Json => "JSON",
            Kind::Jsonl => "JSON Lines",
            Kind::Toml => "TOML",
            Kind::Xml => "XML",
            Kind::Yaml => "YAML",
        }
    }
}

/// The format that the extension of `path` names, if any (ASCII case is
/// ignored).
pub fn by_extension(path: &Path) -> Option<Kind> {
    let ext = path.extension().and_then(OsStr::to_str)?;
    let lower = ext.to_ascii_lowercase();
    Some(match lower.as_str() {
        "json" => Kind::Json,
        "jsonl" | "ndjson" => Kind::Jsonl,
        "toml" => Kind::Toml,
        "xml" => Kind::Xml,
        "yaml" | "yml" => Kind::Yaml,
        _ => return None,
    })
}

/// True if the extension of `path` names a text format that is never
/// sniffed as a structured format (Markdown front matter looks like YAML).
pub fn never_sniffed(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .is_some_and(|ext| matches!(ext.as_str(), "md" | "markdown" | "mdx" | "txt" | "log"))
}

/// The result of a sniff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sniff {
    Text,
    Format(Kind),
    /// The window does not decide yet: read more.
    More,
}

/// Keep the positions of work that can continue across reads.
#[derive(Default)]
pub(crate) struct Sniffer {
    head: usize,
    seen: usize,
    phase: Phase,
    intro: Intro,
}

#[derive(Default)]
enum Phase {
    #[default]
    Lead,
    Hash,
    XmlComment,
    XmlInstruction,
    XmlTag {
        quote: Option<u8>,
    },
    Legacy,
    JsonCompound {
        retry_at: usize,
        lines: u8,
        has_text: bool,
    },
    MarkedYaml(MarkedYaml),
    FirstYaml,
    ImplicitYaml,
    ScalarLine,
    ScalarTail,
}

enum MarkedYaml {
    Directive,
    Marker { after_directive: bool },
    Body,
}

#[derive(Default, PartialEq, Eq)]
enum Intro {
    #[default]
    Empty,
    Hash,
    Xml,
}

impl Sniffer {
    /// Read a UTF-8 window that extends the window from the last call.
    /// `full` means that the raw input reached the window limit.
    pub(crate) fn sniff(&mut self, window: &[u8], eof: bool, full: bool) -> Sniff {
        let eof = eof && window.len() <= SNIFF_LEN;
        let done = eof || full || window.len() >= SNIFF_LEN;
        let window = &window[..window.len().min(SNIFF_LEN)];
        let window = window.strip_prefix(b"\xef\xbb\xbf").unwrap_or(window);
        let more = if done { Sniff::Text } else { Sniff::More };
        loop {
            let rest = &window[self.head..];
            match self.phase {
                Phase::Lead => {
                    if let Some(i) = rest.iter().position(|b| !b.is_ascii_whitespace()) {
                        self.head += i;
                    } else {
                        self.head = window.len();
                        return more;
                    }
                    let rest = &window[self.head..];
                    match rest[0] {
                        b'#' if self.intro != Intro::Xml => {
                            self.phase = Phase::Hash;
                            self.intro = Intro::Hash;
                            self.seen = self.head + 1;
                        }
                        b'<' if self.intro != Intro::Hash => {
                            if rest.starts_with(b"<!--") {
                                self.phase = Phase::XmlComment;
                                self.seen = self.head + 4;
                            } else if b"<!--".starts_with(rest) && !done {
                                return more;
                            } else if rest.starts_with(b"<?") {
                                if self.intro == Intro::Empty {
                                    if b"<?xml".starts_with(rest) && !done {
                                        return more;
                                    }
                                    if rest.get(2..5) == Some(b"xml")
                                        && rest.get(5).is_some_and(u8::is_ascii_whitespace)
                                    {
                                        return self.start_xml(rest, done);
                                    }
                                }
                                self.phase = Phase::XmlInstruction;
                                self.seen = self.head + 2;
                            } else {
                                return self.start_xml(rest, done);
                            }
                            self.intro = Intro::Xml;
                        }
                        _ if self.intro == Intro::Xml => return Sniff::Text,
                        _ => self.phase = Phase::Legacy,
                    }
                }
                Phase::Hash => {
                    let Some(i) = memchr::memchr(b'\n', &window[self.seen..]) else {
                        self.seen = window.len();
                        return more;
                    };
                    self.head = self.seen + i + 1;
                    self.phase = Phase::Lead;
                }
                Phase::XmlComment | Phase::XmlInstruction => {
                    let comment = matches!(self.phase, Phase::XmlComment);
                    let marker = if comment { b"--" } else { b"?>" };
                    let Some(i) = memchr::memmem::find(&window[self.seen..], marker) else {
                        self.seen = window.len().saturating_sub(1).max(self.seen);
                        return more;
                    };
                    let end = self.seen + i;
                    if comment {
                        match window.get(end + 2) {
                            Some(b'>') => self.head = end + 3,
                            None => {
                                self.seen = end;
                                return more;
                            }
                            _ => return Sniff::Text,
                        }
                    } else {
                        if !xml_instruction(&window[self.head + 2..end]) {
                            return Sniff::Text;
                        }
                        self.head = end + 2;
                    }
                    self.phase = Phase::Lead;
                }
                Phase::XmlTag { mut quote } => {
                    if done {
                        return xml(rest, true);
                    }
                    for &b in &window[self.seen..] {
                        match quote {
                            Some(q) if b == q => quote = None,
                            None if matches!(b, b'\'' | b'"') => quote = Some(b),
                            None if b == b'>' => return xml(rest, false),
                            _ => {}
                        }
                    }
                    self.seen = window.len();
                    self.phase = Phase::XmlTag { quote };
                    return more;
                }
                Phase::Legacy => {
                    if rest[0] == b'%' || rest.starts_with(b"---") {
                        self.phase = Phase::MarkedYaml(if rest[0] == b'%' {
                            MarkedYaml::Directive
                        } else {
                            MarkedYaml::Marker {
                                after_directive: false,
                            }
                        });
                        self.seen = self.head;
                        continue;
                    }
                    if !done && b"---".starts_with(rest) {
                        return more;
                    }
                    if self.intro == Intro::Empty
                        && (matches!(rest[0], b'{' | b'[') || scalar_start(rest[0]))
                    {
                        let result = json(rest, eof, done);
                        if result != Sniff::Text {
                            if result == Sniff::More {
                                self.phase = if scalar_start(rest[0]) {
                                    if rest.contains(&b'\n') {
                                        Phase::ScalarTail
                                    } else {
                                        Phase::ScalarLine
                                    }
                                } else {
                                    let (mut lines, mut has_text) = (0, false);
                                    json_lines_seen(rest, &mut lines, &mut has_text);
                                    Phase::JsonCompound {
                                        retry_at: window.len() * 2,
                                        lines,
                                        has_text,
                                    }
                                };
                                self.seen = window.len();
                            }
                            return result;
                        }
                    }
                    let column_zero = self.head == 0 || window[self.head - 1] == b'\n';
                    if !column_zero || !implicit_yaml::can_start(rest[0]) {
                        return Sniff::Text;
                    }
                    self.phase = Phase::FirstYaml;
                    self.seen = self.head;
                }
                Phase::JsonCompound {
                    mut retry_at,
                    mut lines,
                    mut has_text,
                } => {
                    let old_lines = lines;
                    json_lines_seen(&window[self.seen..], &mut lines, &mut has_text);
                    self.seen = window.len();
                    // Check each of the first two record boundaries at once.
                    // Between them, double the size before another parse.
                    if done || lines > old_lines || window.len() >= retry_at {
                        let result = json(rest, eof, done);
                        if result != Sniff::More {
                            return result;
                        }
                        retry_at = window.len() * 2;
                    }
                    self.phase = Phase::JsonCompound {
                        retry_at,
                        lines,
                        has_text,
                    };
                    return more;
                }
                Phase::MarkedYaml(ref state) => {
                    let Some((line, next)) = complete_line(window, self.head, &mut self.seen, eof)
                    else {
                        return more;
                    };
                    self.phase = Phase::MarkedYaml(match state {
                        MarkedYaml::Directive => {
                            if !line
                                .strip_prefix(b"%YAML")
                                .is_some_and(|after| matches!(after.first(), Some(b' ' | b'\t')))
                            {
                                return Sniff::Text;
                            }
                            MarkedYaml::Marker {
                                after_directive: true,
                            }
                        }
                        MarkedYaml::Marker { after_directive } => {
                            if is_marker(line) {
                                MarkedYaml::Body
                            } else if *after_directive
                                && (is_blank_or_comment(line) || line.starts_with(b"%"))
                            {
                                MarkedYaml::Marker {
                                    after_directive: true,
                                }
                            } else {
                                return Sniff::Text;
                            }
                        }
                        MarkedYaml::Body => {
                            if !is_blank_or_comment(line) {
                                return if mapping_line(line) {
                                    Sniff::Format(Kind::Yaml)
                                } else {
                                    Sniff::Text
                                };
                            }
                            MarkedYaml::Body
                        }
                    });
                    self.head = next;
                    self.seen = next;
                }
                Phase::FirstYaml => {
                    let Some((line, _)) = complete_line(window, self.head, &mut self.seen, eof)
                    else {
                        return more;
                    };
                    if !mapping_line(line) {
                        return Sniff::Text;
                    }
                    self.phase = Phase::ImplicitYaml;
                }
                Phase::ImplicitYaml => {
                    if !done {
                        return Sniff::More;
                    }
                    let end = if eof {
                        window.len()
                    } else {
                        memchr::memrchr(b'\n', window).map_or(0, |i| i + 1)
                    };
                    return if implicit_yaml::evidence(&window[..end], !eof) {
                        Sniff::Format(Kind::Yaml)
                    } else {
                        Sniff::Text
                    };
                }
                Phase::ScalarLine => {
                    if !done && complete_line(window, self.head, &mut self.seen, false).is_none() {
                        return more;
                    }
                    // JSON scalars cannot cross a line break. Check the
                    // full first line once, then only its trailing space.
                    self.phase = Phase::Legacy;
                }
                Phase::ScalarTail => {
                    return if window[self.seen..]
                        .iter()
                        .any(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                    {
                        Sniff::Text
                    } else if eof {
                        Sniff::Format(Kind::Json)
                    } else {
                        self.seen = window.len();
                        more
                    };
                }
            }
        }
    }

    fn start_xml(&mut self, rest: &[u8], done: bool) -> Sniff {
        let result = xml(rest, done);
        if result == Sniff::More {
            self.seen = self.head;
            self.phase = Phase::XmlTag { quote: None };
        }
        result
    }
}

#[cfg(test)]
fn sniff(window: &[u8], eof: bool, full: bool) -> Sniff {
    Sniffer::default().sniff(window, eof, full)
}

/// Check the target of an XML processing instruction other than a declaration.
fn xml_instruction(body: &[u8]) -> bool {
    let target = body
        .split(|b| b.is_ascii_whitespace())
        .next()
        .unwrap_or_default();
    target.first().is_some_and(|&b| name_start(b))
        && target[1..].iter().all(|&b| name_char(b))
        && !target.eq_ignore_ascii_case(b"xml")
}

/// Count at most two lines with content. The count excludes a partial line.
fn json_lines_seen(bytes: &[u8], lines: &mut u8, has_text: &mut bool) {
    if *lines == 2 {
        return;
    }
    for &b in bytes {
        if b == b'\n' {
            *lines += u8::from(*has_text);
            *has_text = false;
            if *lines == 2 {
                return;
            }
        } else if !b.is_ascii_whitespace() {
            *has_text = true;
        }
    }
}

fn xml(rest: &[u8], done: bool) -> Sniff {
    const DECL: &[u8] = b"<?xml";
    let more = if done { Sniff::Text } else { Sniff::More };
    if rest.len() <= DECL.len() && DECL.starts_with(rest) {
        return more;
    }
    let tag = if let Some(after) = rest.strip_prefix(DECL) {
        start_tag(after, true)
    } else {
        match rest[1..].first() {
            Some(&b) if name_start(b) => start_tag(&rest[1..], false),
            _ => Tag::No,
        }
    };
    match tag {
        Tag::Yes => Sniff::Format(Kind::Xml),
        Tag::No => Sniff::Text,
        Tag::Open => more,
    }
}

/// Return a complete line and the start of the next line.
/// `seen` advances when the line needs more input.
fn complete_line<'a>(
    bytes: &'a [u8],
    start: usize,
    seen: &mut usize,
    eof: bool,
) -> Option<(&'a [u8], usize)> {
    let (end, next) = match memchr::memchr(b'\n', &bytes[*seen..]) {
        Some(i) => (*seen + i, *seen + i + 1),
        None if eof && start < bytes.len() => (bytes.len(), bytes.len()),
        None => {
            *seen = bytes.len();
            return None;
        }
    };
    let line = &bytes[start..end];
    Some((line.strip_suffix(b"\r").unwrap_or(line), next))
}

/// A document start line: `---`, then only blanks and a comment.
fn is_marker(line: &[u8]) -> bool {
    let Some(after) = line.strip_prefix(b"---") else {
        return false;
    };
    match after.iter().position(|&b| b != b' ' && b != b'\t') {
        None => true,
        Some(i) => i > 0 && after[i] == b'#',
    }
}

/// True if the stream (a YAML document that the sniff selected, now in
/// memory) has the evidence after each `---` line: the next line that is
/// not blank and not a comment is a mapping line or a block sequence item.
/// The sniff checked the first one; a Markdown file with front matter
/// fails at its second `---`.
pub fn yaml_stream_evidence(text: &[u8]) -> bool {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let mut lines = YamlLines {
        rest: text,
        eof: true,
    };
    while let Some(line) = lines.next() {
        if !line.starts_with(b"---") {
            continue;
        }
        if !is_marker(line) {
            return false;
        }
        let next = loop {
            match lines.next() {
                None => return false,
                Some(l) if is_blank_or_comment(l) => continue,
                Some(l) => break l,
            }
        };
        let item = next.first() == Some(&b'-') && matches!(next.get(1), None | Some(b' ' | b'\t'));
        if !(item || mapping_line(next)) {
            return false;
        }
        // The line after the marker can be a marker again only if it
        // passed as evidence: it did not.
    }
    true
}

/// The complete lines of a window (the last one also without LF at the end
/// of the input), without the line end.
struct YamlLines<'a> {
    rest: &'a [u8],
    eof: bool,
}

impl<'a> Iterator for YamlLines<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        let (line, rest) = match memchr::memchr(b'\n', self.rest) {
            Some(i) => (&self.rest[..i], &self.rest[i + 1..]),
            None if self.eof && !self.rest.is_empty() => (self.rest, &self.rest[..0]),
            None => return None,
        };
        self.rest = rest;
        Some(line.strip_suffix(b"\r").unwrap_or(line))
    }
}

fn is_blank_or_comment(line: &[u8]) -> bool {
    match line.iter().position(|&b| b != b' ' && b != b'\t') {
        None => true,
        Some(i) => line[i] == b'#',
    }
}

/// `key:` or `key: value` with a plain or quoted key, after indentation
/// and `- ` marks.
fn mapping_line(line: &[u8]) -> bool {
    mapping_separator(line).is_some()
}

/// The start of a block key after indentation and any sequence marks.
pub(crate) fn mapping_key_start(line: &[u8]) -> usize {
    let mut i = 0;
    loop {
        while line.get(i) == Some(&b' ') {
            i += 1;
        }
        match line.get(i..i + 2) {
            Some(b"- " | b"-\t") => i += 2,
            _ => return i,
        }
    }
}

pub(crate) fn mapping_separator(line: &[u8]) -> Option<usize> {
    let i = mapping_key_start(line);
    let key_end = match line.get(i) {
        Some(&q @ (b'"' | b'\'')) => {
            let mut j = i + 1;
            loop {
                match line.get(j) {
                    None => return None,
                    Some(b'\\') if q == b'"' => j += 2,
                    // `''` in a single-quoted key is a quote.
                    Some(b'\'') if q == b'\'' && line.get(j + 1) == Some(&b'\'') => j += 2,
                    Some(&b) if b == q => break j + 1,
                    Some(_) => j += 1,
                }
            }
        }
        // A plain key: not an indicator, but `-`, `?` and `:` can start one
        // if a character that is not a blank follows.
        Some(&b)
            if !b"-?:,[]{}#&*!|>'\"%@` \t".contains(&b)
                || (b"-?:".contains(&b)
                    && line.get(i + 1).is_some_and(|&n| n != b' ' && n != b'\t')) =>
        {
            let mut j = i;
            loop {
                match line.get(j) {
                    None => return None,
                    Some(b':') if matches!(line.get(j + 1), None | Some(b' ' | b'\t')) => break j,
                    Some(b'#') if matches!(line[j - 1], b' ' | b'\t') => return None,
                    Some(_) => j += 1,
                }
            }
        }
        _ => return None,
    };
    let mut j = key_end;
    while matches!(line.get(j), Some(b' ' | b'\t')) {
        j += 1;
    }
    (j - i <= 1024
        && line.get(j) == Some(&b':')
        && matches!(line.get(j + 1), None | Some(b' ' | b'\t')))
    .then_some(j)
}

/// True for a value after two or more blanks, or after an initial tab.
/// A comment or a line end is not a value.
pub(crate) fn aligned_mapping_value(after_colon: &[u8]) -> bool {
    let gap = after_colon
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t'))
        .count();
    (gap >= 2 || after_colon.first() == Some(&b'\t'))
        && after_colon
            .get(gap)
            .is_some_and(|&b| !matches!(b, b'\r' | b'\n' | b'#'))
}

fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn name_char(b: u8) -> bool {
    name_start(b) || b.is_ascii_digit() || b == b'-' || b == b'.'
}

/// Whether `text` starts with a complete, plausible tag.
enum Tag {
    Yes,
    No,
    /// The window ends inside the tag.
    Open,
}

/// Checks a start tag after its `<` (`decl`: after `<?xml`): the name (not
/// for a declaration), then attributes `name="value"` or `name='value'`
/// with blanks before each, then `>` or `/>` (`?>` for a declaration, which
/// needs a blank after `xml` and one attribute at least).
fn start_tag(text: &[u8], decl: bool) -> Tag {
    let mut i = 0;
    if !decl {
        while text.get(i).is_some_and(|&b| name_char(b)) {
            i += 1;
        }
    }
    let mut attributes = 0;
    loop {
        let blank_start = i;
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let Some(&b) = text.get(i) else {
            return Tag::Open;
        };
        let end: &[u8] = if decl { b"?>" } else { b">" };
        if !decl && b == b'/' {
            return match text.get(i + 1) {
                Some(b'>') => Tag::Yes,
                Some(_) => Tag::No,
                None => Tag::Open,
            };
        }
        if b == end[0] {
            if decl && attributes == 0 {
                return Tag::No;
            }
            return match text.get(i..i + end.len()) {
                Some(found) if found == end => Tag::Yes,
                Some(_) => Tag::No,
                None => Tag::Open,
            };
        }
        // An attribute needs a blank before it.
        if i == blank_start || !name_start(b) {
            return Tag::No;
        }
        while text.get(i).is_some_and(|&b| name_char(b)) {
            i += 1;
        }
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match text.get(i) {
            Some(b'=') => i += 1,
            Some(_) => return Tag::No,
            None => return Tag::Open,
        }
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let quote = match text.get(i) {
            Some(&q @ (b'"' | b'\'')) => q,
            Some(_) => return Tag::No,
            None => return Tag::Open,
        };
        match text[i + 1..].iter().position(|&b| b == quote || b == b'<') {
            Some(k) if text[i + 1 + k] == quote => i += k + 2,
            Some(_) => return Tag::No,
            None => return Tag::Open,
        }
        attributes += 1;
    }
}

/// How a piece of the window parses as JSON.
#[derive(PartialEq, Eq)]
enum Parse {
    /// One complete value.
    Complete,
    /// A valid start of a value that the end of the piece cuts.
    Prefix,
    Invalid,
}

fn parse(piece: &[u8]) -> Parse {
    let never = |_: &[u8]| false;
    let query = Query {
        is_match: &never,
        keys: false,
        values: false,
        scope: Scope::Own,
    };
    match crate::json::select(piece, &query).error {
        None => Parse::Complete,
        Some(e) if e.offset >= piece.len() => Parse::Prefix,
        Some(_) => Parse::Invalid,
    }
}

/// Splits off the next non-blank line: `(line content, rest, complete)`.
/// `complete` is false if the line has no LF yet.
fn next_line(text: &[u8]) -> Option<(&[u8], &[u8], bool)> {
    let start = text.iter().position(|b| !b.is_ascii_whitespace())?;
    let text = &text[start..];
    Some(match memchr::memchr(b'\n', text) {
        Some(i) => (&text[..i], &text[i + 1..], true),
        None => (text, &text[text.len()..], false),
    })
}

fn json(rest: &[u8], eof: bool, done: bool) -> Sniff {
    let more = if done { Sniff::Text } else { Sniff::More };
    // JSON Lines (or one JSON value on one line).
    if let Some((first, after, complete)) = next_line(rest)
        && matches!(first.first(), Some(b'{' | b'['))
        && (complete || eof)
        && parse(first) == Parse::Complete
    {
        return match next_line(after) {
            None if eof => Sniff::Format(Kind::Json),
            None => more,
            Some((second, _, complete)) => match parse(second) {
                Parse::Complete if complete || eof => Sniff::Format(Kind::Jsonl),
                Parse::Invalid => Sniff::Text,
                _ if eof => Sniff::Text,
                _ => more,
            },
        };
    }
    // One value, over many lines or a scalar: complete only at the end of
    // the input. Before it, a start that is already invalid is text.
    if eof {
        return match parse(rest) {
            Parse::Complete => Sniff::Format(Kind::Json),
            _ => Sniff::Text,
        };
    }
    // A cut inside a line can split a token: a prefix of a valid value is
    // never invalid, so an invalid start is text at once, also before the
    // first line end (review: no wait on "[" with no line end).
    if parse(rest) == Parse::Invalid {
        return Sniff::Text;
    }
    more
}

/// True if a whole JSON document (white space removed at the start) has a
/// complete value on its first line and more than white space after that
/// line: a `.json` file that holds JSON Lines.
pub fn json_lines_in_json(text: &[u8]) -> bool {
    let start = text
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .unwrap_or(text.len());
    let rest = &text[start..];
    let Some(lf) = memchr::memchr(b'\n', rest) else {
        return false;
    };
    !rest[lf..]
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        && parse(&rest[..lf]) == Parse::Complete
}

/// True if `b` can start a JSON scalar.
fn scalar_start(b: u8) -> bool {
    matches!(b, b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_eof(text: &str) -> Sniff {
        sniff(text.as_bytes(), true, false)
    }

    #[test]
    fn extensions() {
        let ext = |p: &str| by_extension(Path::new(p));
        assert_eq!(ext("a.json"), Some(Kind::Json));
        assert_eq!(ext("dir/A.JSON"), Some(Kind::Json));
        assert_eq!(ext("a.jsonl"), Some(Kind::Jsonl));
        assert_eq!(ext("a.ndjson"), Some(Kind::Jsonl));
        assert_eq!(ext("Cargo.toml"), Some(Kind::Toml));
        assert_eq!(ext("pom.xml"), Some(Kind::Xml));
        assert_eq!(ext("a.yml"), Some(Kind::Yaml));
        assert_eq!(ext("a.yaml"), Some(Kind::Yaml));
        assert_eq!(ext("a.cfg"), None);
        assert_eq!(ext("json"), None);
        assert_eq!(ext(".json"), None);
    }

    #[test]
    fn json_and_json_lines() {
        assert_eq!(at_eof("{\"a\": 1}\n"), Sniff::Format(Kind::Json));
        assert_eq!(at_eof("\u{feff}  [1, 2]"), Sniff::Format(Kind::Json));
        assert_eq!(
            at_eof("{\n  \"a\": [1,\n 2]\n}\n"),
            Sniff::Format(Kind::Json)
        );
        assert_eq!(at_eof("{\"a\":1}\n{\"b\":2}\n"), Sniff::Format(Kind::Jsonl));
        assert_eq!(at_eof("[1]\r\n\r\n[2]"), Sniff::Format(Kind::Jsonl));
        // A complete scalar document (review minor item).
        assert_eq!(at_eof("42\n"), Sniff::Format(Kind::Json));
        assert_eq!(at_eof("\"\\u00e9\"\n"), Sniff::Format(Kind::Json));
        assert_eq!(at_eof("true"), Sniff::Format(Kind::Json));
        // Not complete evidence.
        assert_eq!(at_eof("1\n2\n"), Sniff::Text);
        assert_eq!(at_eof("\"a\"\n\"b\"\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\": 1\n"), Sniff::Text);
        assert_eq!(at_eof("[section]\nkey = 1\n"), Sniff::Text);
        assert_eq!(at_eof("[INFO] started\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\":1}\nnot json\n"), Sniff::Text);
        assert_eq!(at_eof("{\"a\":1}\n{\n\"b\":2}\n"), Sniff::Text);
        assert_eq!(at_eof("{ a }\n"), Sniff::Text);
        assert_eq!(at_eof("2024-01-01 start\n"), Sniff::Text);
        assert_eq!(at_eof("nullable\n"), Sniff::Text);
    }

    #[test]
    fn a_prefix_of_json_waits_and_an_invalid_start_does_not() {
        let line =
            br#"{"a": [1, -2.5e+3, true, false, null], "b\u00e9\n": {"c": "d\"e"}, "f": []}"#;
        for end in 1..line.len() {
            assert_eq!(
                sniff(&line[..end], false, false),
                Sniff::More,
                "{}",
                String::from_utf8_lossy(&line[..end])
            );
        }
        let pretty = b"[\n  {\"a\": 1},\n  {\"b\": \"x y\"}\n";
        for end in 1..pretty.len() {
            assert_eq!(sniff(&pretty[..end], false, false), Sniff::More);
        }
        assert_eq!(sniff(b"[needle no newline", false, false), Sniff::Text);
        assert_eq!(sniff(b"{master:0", false, false), Sniff::Text);
        assert_eq!(sniff(b"[1] x", false, false), Sniff::Text);
    }

    #[test]
    fn marked_yaml_needs_a_mapping_line() {
        let yaml = Sniff::Format(Kind::Yaml);
        assert_eq!(at_eof("---\napiVersion: v1\nkind: Pod\n"), yaml);
        assert_eq!(at_eof("---\r\n# c\r\n\r\n- hosts: all\r\n"), yaml);
        assert_eq!(at_eof("%YAML 1.2\n%TAG ! tag:x,2000:\n---\na: 1"), yaml);
        assert_eq!(at_eof("--- # doc\n\"quoted key\": [1]\n"), yaml);
        assert_eq!(at_eof("---\n- - a:\n"), yaml);
        assert_eq!(at_eof("\u{feff}---\nk: v\n"), yaml);
        // Not evidence.
        assert_eq!(at_eof("apiVersion: v1\nkind: Pod\n"), Sniff::Text);
        assert_eq!(at_eof("---\n# Title\n\nSome text\n"), Sniff::Text);
        assert_eq!(at_eof("---\n- item\n"), Sniff::Text);
        assert_eq!(at_eof("----\na: 1\n"), Sniff::Text);
        assert_eq!(at_eof("---\n"), Sniff::Text);
        assert_eq!(at_eof("---\nhttp://x\n"), Sniff::Text);
        assert_eq!(at_eof("---\na #: 1\n"), Sniff::Text);
        assert_eq!(at_eof("%YAMLx\n---\na: 1\n"), Sniff::Text);
        assert_eq!(at_eof("%YAML 1.2\na: 1\n"), Sniff::Text);
        assert_eq!(at_eof("-- x\n"), Sniff::Text);
        assert_eq!(at_eof("-1\n"), Sniff::Format(Kind::Json));
        // Review: doubled quotes and an indicator that starts a plain key.
        assert_eq!(at_eof("---\n'don''t': yes\n"), yaml);
        assert_eq!(at_eof("---\n-foo: val\n"), yaml);
        assert_eq!(at_eof("---\n:x: val\n"), yaml);
        assert_eq!(at_eof("---\n- x: val\n"), yaml);
        // Review: only blanks and a comment after the marker.
        assert_eq!(at_eof("--- {\na: v\n}\n"), Sniff::Text);
        assert_eq!(at_eof("--- text\na: v\n"), Sniff::Text);
        assert_eq!(at_eof("---#x\na: v\n"), Sniff::Text);
        // Open evidence waits; a full window decides.
        assert_eq!(sniff(b"--", false, false), Sniff::More);
        assert_eq!(sniff(b"---\n", false, false), Sniff::More);
        assert_eq!(sniff(b"---\nkey: va", false, false), Sniff::More);
        assert_eq!(sniff(b"---\nkey: value\n", false, false), yaml);
        assert_eq!(sniff(b"---\n", false, true), Sniff::Text);
    }

    #[test]
    fn yaml_evidence_after_each_marker() {
        assert!(yaml_stream_evidence(
            b"---\na: 1\n---\n- b\n--- # c\n\n# x\nc: 2\n"
        ));
        assert!(yaml_stream_evidence(b"\xef\xbb\xbf---\r\na: 1\r\n"));
        assert!(yaml_stream_evidence(b"---\na: |\n  ---\n"));
        // Markdown front matter: the body after the second marker.
        assert!(!yaml_stream_evidence(
            b"---\ntitle: My post\n---\n# Heading\n\nSome text.\n"
        ));
        assert!(!yaml_stream_evidence(b"---\na: 1\n---\n"));
        assert!(!yaml_stream_evidence(b"---\na: 1\n--- x\nb: 2\n"));
        assert!(!yaml_stream_evidence(b"---\na: 1\n----\n"));
        assert!(yaml_stream_evidence(b"---\na: 1\n...\n"));
    }

    #[test]
    fn never_sniffed_extensions() {
        for name in ["a.md", "b.MARKDOWN", "c.mdx", "d.txt", "e.Log"] {
            assert!(never_sniffed(Path::new(name)), "{name}");
        }
        for name in ["a", "a.yaml", "a.cfg", "md"] {
            assert!(!never_sniffed(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn json_lines_in_a_json_file() {
        assert!(json_lines_in_json(b"{\"a\":1}\n{\"b\":2}\n"));
        assert!(json_lines_in_json(b"\n 1\r\n\r\n2"));
        assert!(json_lines_in_json(b"{\"a\":1}\nBAD\n"));
        assert!(!json_lines_in_json(b"{\"a\":1}\n\n"));
        assert!(!json_lines_in_json(b"{\"a\":1}"));
        assert!(!json_lines_in_json(b"{\n\"a\":1\n}\n{}\n"));
        assert!(!json_lines_in_json(b"[1,\n2]\n"));
    }

    #[test]
    fn needs_more_only_while_open() {
        assert_eq!(sniff(b"{\"a\":1}\n", false, false), Sniff::More);
        assert_eq!(sniff(b"{\"a\":1}\n{\"b\"", false, false), Sniff::More);
        assert_eq!(
            sniff(b"{\"a\":1}\n{\"b\":2}\n", false, false),
            Sniff::Format(Kind::Jsonl)
        );
        assert_eq!(sniff(b"{\n  \"a\": 1,\n", false, false), Sniff::More);
        assert_eq!(sniff(b"{\n  a\n", false, false), Sniff::Text);
        assert_eq!(sniff(b"interface x\n", false, false), Sniff::Text);
        assert_eq!(sniff(b"2024-01-01 x\n", false, false), Sniff::Text);
        assert_eq!(sniff(b"42\n", false, false), Sniff::More);
        assert_eq!(sniff(b"", false, false), Sniff::More);
        assert_eq!(sniff(b"  ", false, false), Sniff::More);
        assert_eq!(sniff(b"<", false, false), Sniff::More);
        assert_eq!(sniff(b"<?xm", false, false), Sniff::More);
        assert_eq!(sniff(b"<roo", false, false), Sniff::More);
        assert_eq!(sniff(b"<a b=\"c", false, false), Sniff::More);
    }

    #[test]
    fn a_full_window_without_complete_evidence_is_text() {
        // The review case: an incomplete value at the window limit.
        let mut pretty = b"[\n".to_vec();
        while pretty.len() < SNIFF_LEN {
            pretty.extend_from_slice(b"1,\n");
        }
        assert_eq!(sniff(&pretty, false, false), Sniff::Text);
        let mut line = b"[".to_vec();
        while line.len() < SNIFF_LEN {
            line.extend_from_slice("\"vàlue\",".as_bytes());
        }
        assert_eq!(sniff(&line[..SNIFF_LEN], false, false), Sniff::Text);
        let mut records = b"{\"a\":1}\n{\"b\":\"".to_vec();
        records.resize(SNIFF_LEN, b'x');
        assert_eq!(sniff(&records, false, false), Sniff::Text);
        let mut tag = b"<a b=\"".to_vec();
        tag.resize(SNIFF_LEN, b'x');
        assert_eq!(sniff(&tag, false, false), Sniff::Text);
    }

    #[test]
    fn xml() {
        assert_eq!(
            at_eof("<?xml version=\"1.0\"?><a/>"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("<?xml version='1.0' encoding=\"x\" ?>"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("\n<project>\n</project>\n"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(
            at_eof("<svg xmlns=\"x\" a = 'b'\n  c=\"d\">"),
            Sniff::Format(Kind::Xml)
        );
        assert_eq!(at_eof("<a/>"), Sniff::Format(Kind::Xml));
        assert_eq!(at_eof("<ns:a>"), Sniff::Format(Kind::Xml));
        // Not a complete plausible start tag.
        assert_eq!(at_eof("<note to self: needle\n"), Sniff::Text);
        assert_eq!(at_eof("<a b=c>"), Sniff::Text);
        assert_eq!(at_eof("<a b=\"c\"d=\"e\">"), Sniff::Text);
        assert_eq!(at_eof("<a b=\"<\">"), Sniff::Text);
        assert_eq!(at_eof("<a / >"), Sniff::Text);
        assert_eq!(at_eof("<?xml?>"), Sniff::Text);
        assert_eq!(at_eof("<?xml version=\"1.0\""), Sniff::Text);
        assert_eq!(at_eof("<?xml-stylesheet href=\"a\"?>"), Sniff::Text);
        assert_eq!(at_eof("<!DOCTYPE html>"), Sniff::Text);
        assert_eq!(at_eof("<1>"), Sniff::Text);
        assert_eq!(at_eof("< a>"), Sniff::Text);
        assert_eq!(at_eof("<"), Sniff::Text);
        assert_eq!(at_eof("<abc"), Sniff::Text);
        assert_eq!(at_eof("<a=b>"), Sniff::Text);
    }

    #[test]
    fn text_inputs() {
        for text in [
            "",
            "\n\n",
            "!\nversion 15.2\ninterface Gi0/1\n",
            "a: 1\nb: 2\n",
            "a = 1\n[b]\n",
            "2024-01-01 12:00:00 INFO start\n",
            "Hello, world.\n",
        ] {
            assert_eq!(at_eof(text), Sniff::Text, "{text:?}");
        }
    }

    #[test]
    fn implicit_yaml_corpus() {
        let cases = [
            (
                "kubectl object",
                "apiVersion: v1\nkind: Pod\nmetadata:\n  name: example\n",
            ),
            (
                "kubectl list",
                "apiVersion: v1\nkind: List\nitems:\n- kind: ConfigMap\n  metadata:\n    name: example\n",
            ),
            (
                "helm values",
                "USER-SUPPLIED VALUES:\nreplicaCount: 2\nimage:\n  repository: example\n",
            ),
            (
                "compose config",
                "name: example\nservices:\n  web:\n    image: example\nnetworks:\n  default: {}\n",
            ),
            (
                "workflow",
                "name: Verify\non: [push]\njobs:\n  check:\n    runs-on: ubuntu-latest\n",
            ),
            (
                "playbook",
                "- name: Example\n  hosts: all\n  tasks:\n    - name: Check\n      ansible.builtin.debug:\n        msg: example\n",
            ),
            (
                "commented manifest",
                "# Example\n\n# Source: example\napiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: sample\n",
            ),
        ];
        for (name, input) in cases {
            assert_eq!(at_eof(input), Sniff::Format(Kind::Yaml), "{name}");
        }
    }

    #[test]
    fn colon_text_corpus() {
        let cases = [
            (
                "describe pod",
                "Name:             example\nNamespace:        sample\nPriority:         0\nLabels:\n  app: example\n",
            ),
            (
                "describe node",
                "Name:               node-a\nRoles:              worker\nLabels:\n  role: example\nAnnotations:\n  zone: sample\n",
            ),
            (
                "IOS",
                "!\nversion 15.2\ninterface GigabitEthernet0/1\n description Link: sample\n",
            ),
            (
                "Junos",
                "system {\n    host-name sample;\n}\ninterfaces {\n}\n",
            ),
            (
                "VRP",
                "#\nsysname Example\n#\ninterface GigabitEthernet0/0/1\n",
            ),
            (
                "show",
                "Interface              Status      Protocol\nGigabitEthernet0/1     up          up\n",
            ),
            (
                "syslog",
                "Dec  2 00:01:02 example worker: state: ready\nDec  2 00:01:03 example worker: state: done\n",
            ),
            (
                "app log",
                "level: info\nmessage: starting\nlevel: warn\nmessage: retry\n",
            ),
            ("INI", "[general]\nname: example\nmode: test\nsize: 3\n"),
            (
                "HTTP headers",
                "Host: example.invalid\nAccept: */*\nX-Trace: sample\nX-Mode: test\n",
            ),
            ("dotenv", "APP_NAME=example\nAPP_MODE=test\nAPP_SIZE=3\n"),
            (
                "Java properties",
                "app.name: example\napp.mode: test\napp.size: 3\n",
            ),
            (
                "email headers",
                "From: sender@example.invalid\nTo: recipient@example.invalid\nSubject: Example\nX-Details: An example\n  continued here\n",
            ),
            (
                "shell script",
                "#!/bin/sh\n# Example\nprintf '%s\\n' example\n",
            ),
            (
                "Markdown with hash lines",
                "# Example\n# Another heading\n\n- One\n- Two\n",
            ),
            (
                "tab indentation",
                "name: example\nkind: sample\ndata:\n\titem: value\n",
            ),
            (
                "syntax error",
                "name: example\nkind: sample\ndata:\n  item: [@\n",
            ),
            ("sequence of scalars", "- one\n- two\n- three\n"),
            (
                "flow root",
                "{name: example, kind: sample, data: {item: value}}\n",
            ),
        ];
        for (name, input) in cases {
            assert_eq!(at_eof(input), Sniff::Text, "{name}");
        }
    }

    #[test]
    fn implicit_yaml_uses_complete_lines_and_tolerates_a_cut_value() {
        let yaml = Sniff::Format(Kind::Yaml);
        let header = "name: example\nkind: sample\ndata:\n  item: value\n";
        for tail in ["  more: [\n", "  more: \"start\n"] {
            let input = format!("{header}{tail}");
            assert_eq!(at_eof(&input), Sniff::Text);
            assert_eq!(sniff(input.as_bytes(), false, true), yaml);
        }
        let mut input = header.as_bytes().to_vec();
        input.resize(SNIFF_LEN, b'@');
        assert_eq!(sniff(&input, false, true), yaml);
        let too_late = format!("{}{}", "#".repeat(SNIFF_LEN), format_args!("\n{header}"));
        assert_eq!(at_eof(&too_late), Sniff::Text);
        assert_eq!(
            sniff(
                b"name: example\nkind: sample\ndata:\n  item: v",
                false,
                true
            ),
            Sniff::Text
        );
    }

    #[test]
    fn leading_yaml_and_xml_comments() {
        for input in [
            "\n# Licence\n# Source: example\n\n---\nname: example\n",
            "# Licence\n%YAML 1.2\n---\nname: example\n",
        ] {
            assert_eq!(at_eof(input), Sniff::Format(Kind::Yaml));
        }
        for input in [
            "<!-- generated -->\n<root><name>example</name></root>\n",
            "\n<!-- one --><?test mode=\"example\"?>\n<!-- two -->\n<root/>\n",
            "<?test?>\n<root/>\n",
        ] {
            assert_eq!(at_eof(input), Sniff::Format(Kind::Xml));
        }
        for input in [
            "<!-- generated -->\n# Heading\n\nSome text.\n",
            "<!-- a cut comment\n<root/>\n",
            "<?test a cut instruction\n<root/>\n",
            "<!-- generated -->\n<div hidden>Example<br></div>\n",
            "<!-- bad -- comment -->\n<root/>\n",
            "<!-- generated -->\n<?xml version=\"1.0\"?>\n<root/>\n",
        ] {
            assert_eq!(at_eof(input), Sniff::Text, "{input:?}");
        }
    }

    #[test]
    fn sniff_is_independent_of_read_boundaries() {
        let cases = [
            ("\n# Source: example\n---\nname: example\n", Kind::Yaml),
            (
                "\n# Example\nname: example\ntype: test\ndata:\n  value: test\n",
                Kind::Yaml,
            ),
            (
                "<!-- generated -->\n<?theme dark?>\n<!-- sample -->\n<root/>",
                Kind::Xml,
            ),
        ];
        for (input, kind) in cases {
            let mut probe = Sniffer::default();
            let bytes = input.as_bytes();
            for end in 0..bytes.len() {
                assert_eq!(
                    probe.sniff(&bytes[..end], false, false),
                    Sniff::More,
                    "{input:?} at {end}"
                );
            }
            assert_eq!(
                probe.sniff(bytes, true, false),
                Sniff::Format(kind),
                "{input:?}"
            );
        }
        for (input, kind) in [
            (b"{\"a\": 1}\n\n{\"b\": 2}\n".as_slice(), Kind::Jsonl),
            (b"<!-- comment --><root attr='x>y'/>".as_slice(), Kind::Xml),
        ] {
            let mut probe = Sniffer::default();
            for end in 0..input.len() {
                assert_eq!(probe.sniff(&input[..end], false, false), Sniff::More);
            }
            assert_eq!(probe.sniff(input, false, false), Sniff::Format(kind));
        }
    }
}
