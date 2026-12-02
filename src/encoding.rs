//! Input and output encodings (spec section 5.1).

mod input;
mod output;

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

pub(crate) use input::Input;
pub(crate) use output::Writer;

/// Output encoding requested on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputEncoding {
    Same,
    Named(&'static Encoding),
}

/// The encoding of an input and the mark consumed before its text.
#[derive(Clone, Copy)]
pub(crate) struct InputEncoding {
    encoding: &'static Encoding,
    mark: Option<&'static [u8]>,
}

impl InputEncoding {
    /// The encoding of an input from `--encoding` and the byte-order mark at
    /// the start of `prefix` (spec 5.1, rulings after the issue 03 review):
    /// a UTF-16 mark wins over a named UTF-16 encoding, `--encoding` wins
    /// over other marks, and a UTF-8 mark is skipped when a legacy encoding
    /// is named.
    pub(crate) fn of(forced: Option<&'static Encoding>, prefix: &[u8]) -> InputEncoding {
        let marked = Encoding::for_bom(prefix).map(|(e, _)| e);
        let encoding = match (forced, marked) {
            (Some(forced), Some(marked)) if is_utf16(forced) && is_utf16(marked) => marked,
            (forced, marked) => forced.or(marked).unwrap_or(UTF_8),
        };
        let mark = marked
            .filter(|&m| m == encoding || (m == UTF_8 && !is_utf16(encoding)))
            .and_then(bom);
        InputEncoding { encoding, mark }
    }

    /// An encoding without a mark (for example from an XML declaration).
    pub(crate) fn unmarked(encoding: &'static Encoding) -> InputEncoding {
        InputEncoding {
            encoding,
            mark: None,
        }
    }

    pub(crate) fn encoding(&self) -> &'static Encoding {
        self.encoding
    }

    /// The length of the consumed byte-order mark.
    pub(crate) fn mark_len(&self) -> usize {
        self.mark.map_or(0, <[u8]>::len)
    }
}

// From encoding_rs 0.8.44's label table, grouped by canonical name. Keep the
// replacement encoding and its aliases out of this list.
pub(crate) const NAMES: &str = include_str!("encoding/labels.txt");

pub(crate) fn named(option: &str, name: &str) -> Result<&'static Encoding, String> {
    Encoding::for_label_no_replacement(name.as_bytes()).ok_or_else(|| {
        let same = if option == "--output-encoding" {
            "\nUse 'same' to keep the input encoding."
        } else {
            ""
        };
        let name = crate::escape_diagnostic_value(name);
        format!(
            "{option}: unknown encoding '{name}'\nSupported encodings:\n{}{same}",
            NAMES.trim_end()
        )
    })
}

fn bom(encoding: &Encoding) -> Option<&'static [u8]> {
    if encoding == UTF_8 {
        Some(b"\xef\xbb\xbf")
    } else if encoding == UTF_16LE {
        Some(b"\xff\xfe")
    } else if encoding == UTF_16BE {
        Some(b"\xfe\xff")
    } else {
        None
    }
}

pub(crate) fn is_utf16(encoding: &Encoding) -> bool {
    encoding == UTF_16LE || encoding == UTF_16BE
}
