//! Recursive directory traversal, glob filtering and binary-file detection
//! (spec section 5).

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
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
        builder.add(glob).map_err(|e| {
            let glob = crate::escape_diagnostic_value(glob);
            match e {
                ignore::Error::Glob { err, .. } => format!("invalid glob '{glob}': {err}"),
                _ => format!("invalid glob '{glob}': {e}"),
            }
        })?;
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
    /// The errors of a `Partial` error that are not returned yet.
    pending: VecDeque<WalkError>,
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
        pending: VecDeque::new(),
    })
}

impl Iterator for DirWalk {
    type Item = Result<PathBuf, WalkError>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(err) = self.pending.pop_front() {
            return Some(Err(err));
        }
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
                    self.pending = walk_errors(&err, self.strip_dot).into();
                    if let Some(err) = self.pending.pop_front() {
                        return Some(Err(err));
                    }
                }
            }
        }
        None
    }
}

/// The errors in `err`: one for each error of a `Partial` error (report
/// 14, neon L-3).
fn walk_errors(err: &ignore::Error, strip_dot: bool) -> Vec<WalkError> {
    let mut out = Vec::new();
    collect_errors(err, None, &mut out);
    for e in &mut out {
        if strip_dot && let Some(p) = &e.path {
            e.path = Some(
                p.strip_prefix(".")
                    .map(Path::to_path_buf)
                    .unwrap_or(p.clone()),
            );
        }
    }
    out
}

/// Adds the errors in `err` to `out`. The outer path wins over an inner one.
fn collect_errors(err: &ignore::Error, path: Option<&Path>, out: &mut Vec<WalkError>) {
    let mut push = |message: String| {
        out.push(WalkError {
            path: path.map(Path::to_path_buf),
            message,
        })
    };
    match err {
        ignore::Error::WithPath { path: p, err } => collect_errors(err, path.or(Some(p)), out),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            collect_errors(err, path, out)
        }
        ignore::Error::Partial(errs) if !errs.is_empty() => {
            for e in errs {
                collect_errors(e, path, out);
            }
        }
        ignore::Error::Io(io_err) => push(io_message(io_err)),
        other => push(strip_os_error(&other.to_string())),
    }
}

/// Opens a file that the walk found. Returns `None` if the name is now a
/// symbolic link or the opened handle is not a regular file (the tree
/// changed after the walk read the directory): such a file is skipped, as
/// the walk skips it (spec 9.1). On Unix the open does not follow a
/// symbolic link in the last component and does not block on a FIFO.
pub fn open_regular(path: &Path) -> io::Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open a link itself, not its target.
        options.custom_flags(0x0020_0000);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) => {
            // O_NOFOLLOW on a symbolic link: skip it, as the walk does.
            return match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.file_type().is_symlink() => Ok(None),
                _ => Err(e),
            };
        }
    };
    let meta = file.metadata()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Ok(None);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT that is not a link (cloud files and
        // others): the data needs a normal open. The standard library has
        // no open relative to a handle, so this second open uses the name.
        if meta.file_attributes() & 0x400 != 0 {
            let file = File::open(path)?;
            return Ok(file.metadata()?.is_file().then_some(file));
        }
    }
    Ok(Some(file))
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
    fn partial_errors_are_all_reported() {
        // Report 14 (neon L-3 item 2): each error of a Partial error.
        let err = ignore::Error::WithPath {
            path: PathBuf::from("./top"),
            err: Box::new(ignore::Error::Partial(vec![
                ignore::Error::Io(io::Error::from(io::ErrorKind::PermissionDenied)),
                ignore::Error::WithPath {
                    path: PathBuf::from("./top/.ignore"),
                    err: Box::new(ignore::Error::Glob {
                        glob: Some("a[".into()),
                        err: "unclosed character class".into(),
                    }),
                },
            ])),
        };
        let errors = walk_errors(&err, true);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(errors[0].path.as_deref(), Some(Path::new("top")));
        assert_eq!(errors[1].path.as_deref(), Some(Path::new("top")));
        assert!(errors[1].message.contains("a["), "{:?}", errors[1]);
    }

    #[cfg(unix)]
    #[test]
    fn walked_files_open_only_as_regular_files() {
        // Reports 14 (astra M5, neon I-1 item 3): no symlink is followed,
        // a FIFO does not block, and only a regular file is read.
        let dir = std::env::temp_dir().join(format!("sect-walk-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file.txt");
        std::fs::write(&file, b"data\n").unwrap();
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let fifo = dir.join("fifo");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(open_regular(&file).unwrap().is_some());
        assert!(open_regular(&link).unwrap().is_none());
        assert!(open_regular(&dir).unwrap().is_none());
        let (tx, rx) = std::sync::mpsc::channel();
        let fifo_path = fifo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(open_regular(&fifo_path).map(|f| f.is_some()));
        });
        let opened = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("open of a FIFO blocks");
        assert!(!opened.unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_open_regular_reads_files_without_following_symlinks() {
        use std::{fs, io::Read, os::windows::fs::symlink_file};

        let dir = std::env::temp_dir().join(format!("sect-walk-open-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.txt");
        let link = dir.join("link.txt");
        fs::write(&path, b"data\n").unwrap();
        let mut bytes = Vec::new();
        open_regular(&path)
            .unwrap()
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, b"data\n");
        match symlink_file(&path, &link) {
            Ok(()) => {
                assert!(open_regular(&link).unwrap().is_none());
                fs::remove_file(&path).unwrap();
                assert!(open_regular(&link).unwrap().is_none());
            }
            Err(err) if err.raw_os_error() == Some(1314) => {
                eprintln!("Symlink checks need Windows symlink permission.");
            }
            Err(err) => panic!("cannot create test symlink: {err}"),
        }
        fs::remove_dir_all(&dir).unwrap();
    }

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
