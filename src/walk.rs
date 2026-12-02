//! Recursive directory traversal, glob filtering and binary-file detection
//! (spec section 5).

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use encoding_rs::Encoding;
use ignore::WalkBuilder;
use ignore::overrides::{Override, OverrideBuilder};
use memchr::memchr;

/// Number of leading bytes checked for a NUL byte when skipping binary files.
pub const BINARY_SNIFF_LEN: usize = 8 * 1024;

/// Returns true if the leading bytes of a file indicate binary data:
/// a NUL byte in the first 8 KiB and no UTF-16 byte-order mark (spec 5).
/// When a UTF-16 encoding is explicitly requested via `--encoding`, the file
/// is never skipped as binary even without a byte-order mark.
pub fn is_binary(prefix: &[u8], forced_encoding: Option<&'static Encoding>) -> bool {
    if forced_encoding.is_some_and(crate::encoding::is_utf16) {
        return false;
    }
    if prefix.starts_with(&[0xFF, 0xFE]) || prefix.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    let window = &prefix[..prefix.len().min(BINARY_SNIFF_LEN)];
    memchr(0, window).is_some()
}

/// Reads up to [`BINARY_SNIFF_LEN`] bytes from `file` into `buf` (clearing
/// `buf` first). The read bytes can then be tested with [`is_binary`] and
/// passed straight into the text engine without seeking.
pub fn read_prefix(file: &mut File, buf: &mut Vec<u8>) -> io::Result<()> {
    buf.clear();
    let mut chunk = [0u8; BINARY_SNIFF_LEN];
    while buf.len() < BINARY_SNIFF_LEN {
        let want = BINARY_SNIFF_LEN - buf.len();
        match file.read(&mut chunk[..want]) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Validates `-g` / `--glob` patterns up front so invalid syntax is a usage
/// error even when no directory is walked.
pub fn validate_globs(globs: &[String]) -> Result<(), String> {
    if globs.is_empty() {
        return Ok(());
    }
    build_overrides(Path::new("."), globs).map(|_| ())
}

fn build_overrides(root: &Path, globs: &[String]) -> Result<Override, String> {
    let mut builder = OverrideBuilder::new(root);
    for glob in globs {
        builder
            .add(glob)
            .map_err(|e| format!("invalid glob '{glob}': {e}"))?;
    }
    builder.build().map_err(|e| format!("invalid glob: {e}"))
}

/// An error reported while walking a directory.
#[derive(Debug)]
pub struct WalkError {
    pub path: Option<PathBuf>,
    pub message: String,
}

/// Single-threaded recursive file iterator in sorted path order.
pub struct DirWalk {
    inner: ignore::Walk,
    strip_dot: bool,
}

/// Walks `root` recursively in sorted path order, obeying `.gitignore`,
/// skipping hidden entries, and applying `globs` (`!GLOB` excludes).
///
/// When `strip_dot` is true (implicit current directory walk), a leading `./`
/// or `.\` prefix is stripped from yielded file paths.
pub fn walk_dir(root: &Path, globs: &[String], strip_dot: bool) -> Result<DirWalk, String> {
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .require_git(false)
        .sort_by_file_path(|a, b| a.cmp(b));
    if !globs.is_empty() {
        // Not as walker overrides: an override wins over the hidden and
        // ignore rules, and `-g` must not bring back hidden or ignored
        // files (spec 7). The filter sees only entries that those rules
        // keep.
        let overrides = build_overrides(root, globs)?;
        builder.filter_entry(move |dent| {
            let dir = dent.file_type().is_some_and(|t| t.is_dir());
            !overrides.matched(dent.path(), dir).is_ignore()
        });
    }
    Ok(DirWalk {
        inner: builder.build(),
        strip_dot,
    })
}

impl Iterator for DirWalk {
    type Item = Result<PathBuf, WalkError>;

    fn next(&mut self) -> Option<Self::Item> {
        for entry in self.inner.by_ref() {
            match entry {
                Ok(dent) => {
                    if dent.file_type().is_some_and(|ft| ft.is_file()) {
                        let path = dent.into_path();
                        let path = if self.strip_dot {
                            path.strip_prefix(".")
                                .map(Path::to_path_buf)
                                .unwrap_or(path)
                        } else {
                            path
                        };
                        return Some(Ok(path));
                    }
                }
                Err(err) => {
                    return Some(Err(format_walk_error(&err, self.strip_dot)));
                }
            }
        }
        None
    }
}

fn format_walk_error(err: &ignore::Error, strip_dot: bool) -> WalkError {
    let (path, msg) = extract_error_parts(err);
    let path = path.map(|p| {
        if strip_dot {
            p.strip_prefix(".").map(Path::to_path_buf).unwrap_or(p)
        } else {
            p
        }
    });
    WalkError { path, message: msg }
}

fn extract_error_parts(err: &ignore::Error) -> (Option<PathBuf>, String) {
    match err {
        ignore::Error::WithPath { path, err } => {
            let (_, msg) = extract_error_parts(err);
            (Some(path.clone()), msg)
        }
        ignore::Error::WithDepth { err, .. } => extract_error_parts(err),
        ignore::Error::WithLineNumber { err, .. } => extract_error_parts(err),
        ignore::Error::Partial(errs) => {
            if let Some(first) = errs.first() {
                extract_error_parts(first)
            } else {
                (None, strip_os_error(&err.to_string()))
            }
        }
        ignore::Error::Io(io_err) => (None, io_message(io_err)),
        other => (None, strip_os_error(&other.to_string())),
    }
}

fn io_message(e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::IsADirectory {
        return "is a directory".to_string();
    }
    strip_os_error(&e.to_string())
}

fn strip_os_error(text: &str) -> String {
    match text.find(" (os error ") {
        Some(i) => text[..i].to_string(),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_detection_checks_first_8k_and_utf16_boms() {
        use encoding_rs::{UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1251};

        assert!(!is_binary(b"", None));
        assert!(!is_binary(b"plain text\n", None));
        assert!(is_binary(b"abc\0def", None));

        // NUL at byte 8191 is binary; NUL at byte 8192 is outside the first 8 KiB.
        let mut at_end = vec![b'a'; BINARY_SNIFF_LEN];
        at_end[BINARY_SNIFF_LEN - 1] = 0;
        assert!(is_binary(&at_end, None));

        let mut past_8k = vec![b'a'; BINARY_SNIFF_LEN + 1];
        past_8k[BINARY_SNIFF_LEN] = 0;
        assert!(!is_binary(&past_8k, None));

        // UTF-16 LE and BE BOMs are not binary even though they contain NUL bytes.
        assert!(!is_binary(b"\xFF\xFEa\0b\0\n\0", None));
        assert!(!is_binary(b"\xFE\xFF\0a\0b\0\n", None));
        assert!(!is_binary(b"\xFF\xFEa\0b\0\n\0", Some(UTF_8)));

        // Explicit UTF-16 encoding never skips BOM-less UTF-16 files as binary.
        assert!(!is_binary(b"a\0b\0\n\0", Some(UTF_16LE)));
        assert!(!is_binary(b"\0a\0b\0\n", Some(UTF_16BE)));
        // Other explicit encodings still skip binary files with NUL bytes.
        assert!(is_binary(b"abc\0def", Some(WINDOWS_1251)));

        // UTF-8 BOM with NUL is still binary.
        assert!(is_binary(b"\xEF\xBB\xBFabc\0", None));
    }

    #[test]
    fn glob_validation_rejects_unclosed_bracket() {
        assert!(validate_globs(&[]).is_ok());
        assert!(validate_globs(&["*.rs".into(), "!target/**".into()]).is_ok());
        assert!(validate_globs(&["[unclosed".into()]).is_err());
    }
}
