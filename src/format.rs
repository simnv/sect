//! The seam between structured-format engines and the shared output code.
//!
//! Each structured format (JSON, YAML, TOML, XML) has one engine module with
//! one entry point:
//!
//! ```ignore
//! pub fn select(input: &[u8], query: &Query<'_>) -> Selection
//! ```
//!
//! The engine parses `input` (one complete document, or one YAML stream),
//! tests keys and scalar values with `query.is_match`, and returns the byte
//! ranges of the selected members. It does no output and knows nothing about
//! the command line. The integration layer does the rest: format detection,
//! expansion of a member to complete source lines, `-v`, `-c`, `-n`, line
//! filters, color and the write.
//!
//! Rules for an engine:
//!
//! - **Keys and values.** If `query.keys`, test each key (for XML: element
//!   and attribute names). If `query.values`, test each scalar value. The
//!   bytes given to `is_match` are the decoded text: without quotes and with
//!   escapes resolved. Numbers, booleans and null are given as written.
//! - **Member.** A match on a key, or on a scalar that is the value of a key,
//!   selects the member: from the first byte of the key (with its quote) to
//!   the last byte of the value. A match on a scalar that is an array item
//!   selects that item. A match on a scalar that is the whole document
//!   selects the whole value. Separators around a member (a comma, the line
//!   end, the indentation before the key) are NOT in the range, except where
//!   the issue of a format says that leading comment lines belong to it.
//! - **Scope.** [`Scope::Own`]: the matched member. [`Scope::Parent`]`(n)`:
//!   the member (or array item) that contains the matched one `n` levels up
//!   (`1` is the direct container). With fewer than `n` containers, the
//!   outermost one; with no container, the matched member itself. [`Scope::Top`]: the member or
//!   item at the top level of the document that contains the match.
//!   Invariant for all formats: `Parent(n)` with `n` not less than the
//!   number of containers gives the same ranges as `Top`. The document root
//!   (the root object or array of JSON, the root element of XML, the root
//!   table of TOML) is not a container: `Parent` and `Top` stop at its
//!   children. Only a match on the root itself selects the root.
//! - **Input.** The input is UTF-8. A UTF-8 byte-order mark at the start is
//!   skipped, and it stays in the offsets (the first token starts at 3).
//!   Other encodings are converted by the integration layer before the
//!   engine runs.
//! - **Result order.** `members` is sorted by start, and no member overlaps
//!   or is inside another one: a member inside a selected member is dropped.
//!   `hits` holds the source span of each key or scalar token that matched
//!   (for color), sorted by start; a hit inside a nested selected member
//!   stays in the list.
//! - **Error text.** `FormatError::message` is the engine's own short text.
//!   A message of a parser library is mapped or cleaned: no position, no
//!   file name.
//! - **Errors.** On a syntax error, return the members that END before the
//!   error offset, and set `error`. Never panic on any input, and never
//!   overflow the stack on deep nesting (10 000 levels must work or give a
//!   clean error).
//! - **Time.** Time is linear in the input size, for every input. The match
//!   test is called one time at most for each key or scalar token of a valid
//!   input, in source order.
//! - **No DOM.** Do not build a tree of the document. Memory in addition to
//!   the input is proportional to the nesting depth and to the result.
//!
//! [`Selection::check`] verifies the result invariants; call it in tests.

use std::ops::Range;

/// Which member a match selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The matched member (default).
    Own,
    /// The container `n` levels above the matched member (`-p`, `-pp`,
    /// `--parent=N`). `n` is 1 or more.
    Parent(u32),
    /// The top-level member that contains the match (`-t`).
    Top,
}

/// What to look for in a document.
pub struct Query<'a> {
    /// Tests decoded key or value text.
    pub is_match: &'a dyn Fn(&[u8]) -> bool,
    /// Test keys (false with `-V`).
    pub keys: bool,
    /// Test scalar values (false with `-k`).
    pub values: bool,
    /// Which member a match selects.
    pub scope: Scope,
}

/// A syntax error at a byte offset of the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatError {
    /// Byte offset of the error in the input.
    pub offset: usize,
    /// Short text without a file name or position.
    pub message: String,
}

/// The result of one engine run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Byte ranges of the selected members: sorted, not overlapping.
    pub members: Vec<Range<usize>>,
    /// Source spans of the matched key and scalar tokens: sorted by start.
    pub hits: Vec<Range<usize>>,
    /// Set when the input has a syntax error.
    pub error: Option<FormatError>,
}

impl Selection {
    /// Verifies the invariants of a result for an input of `len` bytes.
    pub fn check(&self, len: usize) -> Result<(), String> {
        let mut end = 0;
        for m in &self.members {
            if m.start >= m.end || m.end > len {
                return Err(format!("member {m:?} is empty or outside the input"));
            }
            if m.start < end {
                return Err(format!("member {m:?} overlaps the one before it"));
            }
            end = m.end;
        }
        let mut start = 0;
        for h in &self.hits {
            if h.start > h.end || h.end > len {
                return Err(format!("hit {h:?} is outside the input"));
            }
            if h.start < start {
                return Err(format!("hit {h:?} is not in order"));
            }
            start = h.start;
            if !self
                .members
                .iter()
                .any(|m| m.start <= h.start && h.end <= m.end)
            {
                return Err(format!("hit {h:?} is not inside a member"));
            }
        }
        if let Some(e) = &self.error {
            if e.offset > len {
                return Err(format!("error offset {} is outside the input", e.offset));
            }
            if let Some(m) = self.members.last()
                && m.end > e.offset
            {
                return Err(format!("member {m:?} ends after the error offset"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    #[test]
    fn check_accepts_a_valid_result() {
        let s = Selection {
            members: vec![1..4, 6..9],
            hits: vec![1..2, 7..8],
            error: None,
        };
        assert_eq!(s.check(10), Ok(()));
    }

    #[test]
    fn check_rejects_overlap_and_stray_hits() {
        let overlap = Selection {
            members: vec![1..5, 4..9],
            ..Selection::default()
        };
        assert!(overlap.check(10).is_err());
        let stray = Selection {
            members: vec![1..4],
            hits: vec![5..6],
            error: None,
        };
        assert!(stray.check(10).is_err());
    }
}
