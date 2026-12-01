//! Input and output encodings (spec section 5.1).

mod input;
mod output;

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};

pub(crate) use input::Input;
pub(crate) use output::Writer;

/// Output encoding requested on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputEncoding {
    Same,
    Named(&'static Encoding),
}

// Canonical WHATWG names and common aliases. Encoding::for_label also
// accepts the other aliases in the standard.
pub(crate) const NAMES: &str = "\
big5, euc-jp, euc-kr, gb18030, gbk, ibm866 (cp866), iso-2022-jp,\n\
iso-8859-2, iso-8859-3, iso-8859-4, iso-8859-5, iso-8859-6, iso-8859-7,\n\
iso-8859-8, iso-8859-8-i, iso-8859-10, iso-8859-13, iso-8859-14, iso-8859-15,\n\
iso-8859-16, koi8-r, koi8-u, macintosh, replacement, shift_jis, utf-8,\n\
utf-16be, utf-16le, windows-874, windows-1250, windows-1251 (cp1251),\n\
windows-1252 (latin1, iso-8859-1), windows-1253, windows-1254, windows-1255,\n\
windows-1256, windows-1257, windows-1258, x-mac-cyrillic, x-user-defined";

pub(crate) fn named(option: &str, name: &str) -> Result<&'static Encoding, String> {
    Encoding::for_label(name.as_bytes()).ok_or_else(|| {
        format!("{option}: unknown encoding '{name}'\nSupported encodings:\n{NAMES}")
    })
}

pub(crate) fn is_utf16(encoding: &Encoding) -> bool {
    encoding == UTF_16LE || encoding == UTF_16BE
}
