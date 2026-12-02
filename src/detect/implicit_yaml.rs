//! Evidence for YAML without a document start mark.

use super::YamlLines;
use crate::yaml::{self, Events, Props, Role, ScalarRef};

/// Exclude indicators that cannot start a supported block key or item.
pub(super) fn can_start(b: u8) -> bool {
    !b",[]{}#&*!|>%@`<".contains(&b)
}

pub(super) fn evidence(input: &[u8], cut: bool) -> bool {
    if (YamlLines {
        rest: input,
        eof: !cut,
    })
    .any(|line| line.iter().find(|&&b| b != b' ') == Some(&b'\t'))
    {
        return false;
    }
    let shape = Shape {
        input,
        documents: 0,
        root: None,
        depth: 0,
        item_map: false,
        keys: 0,
        item_keys: 0,
        nested: false,
        aligned: 0,
    };
    let (shape, valid) = yaml::prefix_events(input, shape, cut);
    valid && shape.documents == 1 && shape.keys >= 3 && shape.nested && shape.aligned < 2
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Root {
    Mapping,
    Sequence,
}

struct Shape<'a> {
    input: &'a [u8],
    documents: usize,
    root: Option<Root>,
    depth: usize,
    item_map: bool,
    /// Root mapping keys, or the largest key count in one root sequence item.
    keys: usize,
    item_keys: usize,
    nested: bool,
    aligned: usize,
}

impl<'a> Events<'a> for Shape<'a> {
    fn document_start(&mut self) {
        self.documents += 1;
    }

    fn collection_start(&mut self, role: Role, map: bool, _: Props<'a>, start: usize) {
        let block = !matches!(self.input.get(start), Some(b'[' | b'{'));
        if self.depth == 0 && role == Role::Root && block {
            self.root = Some(if map { Root::Mapping } else { Root::Sequence });
        }
        if self.root == Some(Root::Sequence) && self.depth == 1 && role == Role::Item {
            self.item_map = block && map;
            self.item_keys = 0;
        }
        if block && role == Role::Value && (self.root == Some(Root::Mapping) || self.item_map) {
            self.nested = true;
        }
        self.depth += 1;
    }

    fn collection_end(&mut self, _: usize) {
        self.depth -= 1;
        if self.depth == 1 {
            self.item_map = false;
        }
    }

    fn scalar(&mut self, role: Role, _: Props<'a>, scalar: ScalarRef<'a>) {
        if role != Role::Key {
            return;
        }
        let span = scalar.span();
        match (self.root, self.depth) {
            (Some(Root::Mapping), 1) if span.start == 0 || self.input[span.start - 1] == b'\n' => {
                self.keys += 1;
            }
            (Some(Root::Sequence), 2) if self.item_map => {
                self.item_keys += 1;
                self.keys = self.keys.max(self.item_keys);
            }
            _ => return,
        }
        let after = &self.input[span.end..];
        let pos = after
            .iter()
            .take_while(|&&b| matches!(b, b' ' | b'\t'))
            .count();
        if let Some(after) = after[pos..].strip_prefix(b":") {
            let gap = after
                .iter()
                .take_while(|&&b| matches!(b, b' ' | b'\t'))
                .count();
            if (gap >= 2 || after.first() == Some(&b'\t'))
                && after
                    .get(gap)
                    .is_some_and(|&b| !matches!(b, b'\r' | b'\n' | b'#'))
            {
                self.aligned += 1;
            }
        }
    }
}
