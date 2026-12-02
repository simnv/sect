//! Syntax highlighting for byte-exact output.
//!
//! Implement [Highlighter] in one file per syntax family. Expose a
//! `FAMILY` constant with its variants, detection markers and constructor.
//! Add the module name to `registry!` in `registry.rs`. For an existing
//! family, replace its stub constructor in that family's file.
//!
//! The constructor receives the requested [Syntax]. Use it to select the
//! variant's keywords. Do not select sections or interpret terminal escapes.
//!
//! Use the same state transitions for printed lines and skipped bytes.
//! Both calls get source bytes, in input order. The sink scans a source line
//! once even when structured output prints parts of it on different lines.
//! Use byte offsets for [Span]. The renderers preserve all source bytes.
//!
//! Add `tests/highlight/<syntax>/NAME.in` and `NAME.tags`. Run
//! `SECT_REGENERATE_TAGS=1 cargo test --test highlighting goldens` to
//! regenerate tags. Check the tags before you add them.

mod input_escape;
mod registry;
mod render;
mod state;
mod terminal;
mod theme;
mod tokens;

use std::ops::Range;

pub(crate) use input_escape::InputEscape;
pub use registry::{Syntax, detect, list_syntaxes};
pub use render::{write_escapes, write_tags};
pub(crate) use render::{write_line, write_style};
pub(crate) use state::State;
pub(crate) use terminal::theme_for_run;
pub use theme::{Depth, Theme, is_theme, list_themes};

/// The value of `--highlight`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Auto,
    Always,
    Never,
}

impl Choice {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "auto" => Ok(Self::Auto),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            _ => {
                let value = crate::escape_diagnostic_value(value);
                Err(format!(
                    "invalid highlight mode '{value}': use auto, always or never"
                ))
            }
        }
    }

    /// True if syntax highlighting is on. The caller excludes counts and names.
    pub fn enabled(self, color: crate::color::ColorChoice, terminal: bool) -> bool {
        use crate::color::ColorChoice;
        color != ColorChoice::Never
            && match self {
                Self::Always => true,
                Self::Auto => terminal && crate::color::enabled(color, terminal),
                Self::Never => false,
            }
    }
}

macro_rules! classes {
    ($($name:ident => $tag:literal),+ $(,)?) => {
        /// A syntax token class. A theme gives each class a style.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Class { $($name),+ }

        impl Class {
            pub const fn name(self) -> &'static str {
                match self { $(Self::$name => $tag),+ }
            }
        }
    };
}

classes! {
    Comment => "comment", Keyword => "keyword", Section => "section",
    Negation => "negation", StateDown => "state-down", StateUp => "state-up",
    Interface => "interface", Address => "address", Mac => "mac",
    Number => "number", String => "string", Secret => "secret",
    Prompt => "prompt", Url => "url", Key => "key", Literal => "literal",
    Tag => "tag", Punctuation => "punctuation", Heading => "heading",
    Emphasis => "emphasis", Strong => "strong", Code => "code", Link => "link",
    ListMarker => "list-marker", LogError => "log-error", LogWarn => "log-warn",
    LogInfo => "log-info", LogDebug => "log-debug", Time => "time",
}

/// A non-empty byte range of one source line, with a token class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub class: Class,
}

impl Span {
    pub const fn new(start: usize, end: usize, class: Class) -> Self {
        Self {
            range: start..end,
            class,
        }
    }
}

/// A scanner for one input. Each call advances its state.
pub trait Highlighter {
    /// Append sorted, non-overlapping spans to the empty `spans` buffer.
    /// The line includes its original ending, if it has one. Do not put
    /// spans in the line ending. The caller can reuse the buffer.
    fn line(&mut self, line: &[u8], spans: &mut Vec<Span>);

    /// Advance over complete source lines that are not printed.
    /// The last line can have no LF at the end of the input.
    fn skip(&mut self, bytes: &[u8]);
}

pub(super) fn scan_line(scanner: &mut dyn Highlighter, line: &[u8], spans: &mut Vec<Span>) {
    scanner.line(line, spans);
    render::check_spans(line, spans);
}

#[cfg(test)]
pub(crate) mod test_scanner {
    use std::{cell::RefCell, rc::Rc};

    use super::{Class, Highlighter, Span};
    use crate::lines::content;

    #[derive(Default)]
    pub(crate) struct Trace {
        pub seen: Vec<u8>,
        pub printed: Vec<Vec<u8>>,
    }

    pub(crate) struct Scanner {
        pub trace: Rc<RefCell<Trace>>,
        pub word: &'static [u8],
        pub active: bool,
    }

    impl Scanner {
        fn advance(&mut self, bytes: &[u8]) {
            if bytes.windows(self.word.len()).any(|part| part == self.word) {
                self.active = true;
            }
            self.trace.borrow_mut().seen.extend_from_slice(bytes);
        }
    }

    impl Highlighter for Scanner {
        fn line(&mut self, line: &[u8], spans: &mut Vec<Span>) {
            self.advance(line);
            self.trace.borrow_mut().printed.push(line.to_vec());
            let end = content(line).len();
            if self.active && end > 0 {
                spans.push(Span::new(0, end, Class::Comment));
            }
        }

        fn skip(&mut self, bytes: &[u8]) {
            self.advance(bytes);
        }
    }
}
