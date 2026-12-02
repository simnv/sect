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
