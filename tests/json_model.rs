use std::cell::RefCell;
use std::ops::Range;

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::json::select;
use serde_json::value::RawValue;

const BOM: &[u8] = b"\xef\xbb\xbf";
const SCOPES: [Scope; 5] = [
    Scope::Own,
    Scope::Parent(1),
    Scope::Parent(2),
    Scope::Parent(u32::MAX),
    Scope::Top,
];
const MODES: [(bool, bool); 4] = [(true, true), (true, false), (false, true), (false, false)];
const STRINGS: &[(&str, &str)] = &[
    (r#""""#, ""),
    (r#""hit""#, "hit"),
    (r#""h\u0069t""#, "hit"),
    (r#""a\"b""#, "a\"b"),
    (r#""hello\tworld\n""#, "hello\tworld\n"),
    (r#""\b\f\r\/\\""#, "\x08\x0c\r/\\"),
    (r#""\u0000""#, "\0"),
    (r#""\ud83c\udf30""#, "🌰"),
    (r#""\ud83c""#, "�"),
    (r#""\udf30""#, "�"),
    (r#""\u1234\ud83c\ud83c\udf30""#, "ሴ�🌰"),
    ("\"а𝄞é\"", "а𝄞é"),
    (
        r#""long plain text before an escaped \"quote\"""#,
        "long plain text before an escaped \"quote\"",
    ),
    (
        r#""long plain text that borrows its complete contents""#,
        "long plain text that borrows its complete contents",
    ),
];
const NUMBERS: &[&str] = &[
    "0",
    "-0",
    "1",
    "12",
    "-7.92e+2",
    "1e-8",
    "8E805",
    "99999999999999999999999999999",
];

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % limit
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Key,
    Number,
    Scalar,
}

struct Token {
    span: Range<usize>,
    text: &'static [u8],
    kind: TokenKind,
    member: usize,
}

struct Member {
    span: Range<usize>,
    parent: Option<usize>,
}

// The generator knows the offsets and decoded text as it writes the source.
// The reference never tokenizes source or asks the engine where a member ends.
#[derive(Default)]
struct Document {
    source: Vec<u8>,
    members: Vec<Member>,
    tokens: Vec<Token>,
}

impl Document {
    fn generate(rng: &mut Random) -> Self {
        let mut doc = Self::default();
        if rng.below(4) == 0 {
            doc.source.extend_from_slice(BOM);
        }
        doc.space(rng);
        doc.write_member(rng, 5, None, false);
        doc.space(rng);
        doc
    }

    fn space(&mut self, rng: &mut Random) {
        let options: &[&[u8]] = &[b"", b"", b" ", b"\r\n\t  "];
        self.source
            .extend_from_slice(options[rng.below(options.len())]);
    }

    fn token(&mut self, member: usize, kind: TokenKind, raw: &str, text: &'static str) {
        let start = self.source.len();
        self.source.extend_from_slice(raw.as_bytes());
        self.tokens.push(Token {
            span: start..self.source.len(),
            text: text.as_bytes(),
            kind,
            member,
        });
    }

    fn write_member(&mut self, rng: &mut Random, depth: usize, parent: Option<usize>, key: bool) {
        let member = self.members.len();
        self.members.push(Member {
            span: self.source.len()..0,
            parent,
        });
        if key {
            let (raw, text) = STRINGS[rng.below(STRINGS.len())];
            self.token(member, TokenKind::Key, raw, text);
            self.space(rng);
            self.source.push(b':');
            self.space(rng);
        }

        let kind = rng.below(if depth == 0 { 3 } else { 6 });
        match kind {
            0 => {
                let raw = NUMBERS[rng.below(NUMBERS.len())];
                self.token(member, TokenKind::Number, raw, raw);
            }
            1 => {
                let raw = ["false", "true", "null"][rng.below(3)];
                self.token(member, TokenKind::Scalar, raw, raw);
            }
            2 => {
                let (raw, text) = STRINGS[rng.below(STRINGS.len())];
                self.token(member, TokenKind::Scalar, raw, text);
            }
            _ => {
                let object = kind == 3;
                self.source.push(if object { b'{' } else { b'[' });
                for child in 0..rng.below(5) {
                    if child > 0 {
                        self.space(rng);
                        self.source.push(b',');
                    }
                    self.space(rng);
                    self.write_member(rng, depth - 1, (member != 0).then_some(member), object);
                }
                self.space(rng);
                self.source.push(if object { b'}' } else { b']' });
            }
        }
        self.members[member].span.end = self.source.len();
    }

    fn scoped_member(&self, mut member: usize, scope: Scope) -> usize {
        let levels = match scope {
            Scope::Own => 0,
            Scope::Parent(levels) => levels,
            Scope::Top => u32::MAX,
        };
        for _ in 0..levels {
            let Some(parent) = self.members[member].parent else {
                break;
            };
            member = parent;
        }
        member
    }

    fn expected(&self, cut: usize, accepted: bool, query: &Query<'_>) -> Selection {
        let mut selection = Selection::default();
        // A shorter, syntactically valid root number is itself a complete document.
        if accepted && cut < self.members[0].span.end {
            let span = self.members[0].span.start..cut;
            assert!(self.tokens[0].kind == TokenKind::Number);
            if query.values && (query.is_match)(&self.source[span.clone()]) {
                selection.members.push(span.clone());
                selection.hits.push(span);
            }
            return selection;
        }
        let unfinished_number = if accepted {
            None
        } else {
            self.tokens
                .iter()
                .find(|token| token.kind == TokenKind::Number && token.span.end == cut)
                .map(|token| token.member)
        };
        for token in &self.tokens {
            let enabled = if token.kind == TokenKind::Key {
                query.keys
            } else {
                query.values
            };
            if !enabled || token.span.end > cut || !(query.is_match)(token.text) {
                continue;
            }
            selection.hits.push(token.span.clone());
            let target = self.scoped_member(token.member, query.scope);
            let span = &self.members[target].span;
            if span.end <= cut && Some(target) != unfinished_number {
                selection.members.push(span.clone());
            }
        }
        selection.members.sort_unstable_by_key(|span| span.start);
        let mut end = 0;
        selection.members.retain(|span| {
            if span.start < end {
                return false;
            }
            end = span.end;
            true
        });
        selection.hits.retain(|hit| {
            selection
                .members
                .iter()
                .any(|span| span.start <= hit.start && hit.end <= span.end)
        });
        selection
    }
}

fn accepted_by_serde(input: &[u8]) -> bool {
    // RawValue validates grammar without converting numbers or rejecting lone
    // surrogate escapes. Validate the original Unicode before asking it to parse.
    let input = input.strip_prefix(BOM).unwrap_or(input);
    std::str::from_utf8(input).is_ok_and(|text| serde_json::from_str::<&RawValue>(text).is_ok())
}

#[test]
fn generated_spans_and_decoded_tokens_match_the_reference() {
    let mut rng = Random(0x9e3779b97f4a7c15);
    let predicates: [fn(&[u8]) -> bool; 2] = [|_| true, |text| text == b"hit" || text.len() > 5];
    for _ in 0..600 {
        let doc = Document::generate(&mut rng);
        assert!(accepted_by_serde(&doc.source));
        for (keys, values) in MODES {
            let tokens: Vec<_> = doc
                .tokens
                .iter()
                .filter(|token| {
                    if token.kind == TokenKind::Key {
                        keys
                    } else {
                        values
                    }
                })
                .map(|token| token.text)
                .collect();
            for scope in SCOPES {
                for predicate in predicates {
                    let query = Query {
                        is_match: &predicate,
                        keys,
                        values,
                        scope,
                    };
                    let expected = doc.expected(doc.source.len(), true, &query);
                    let calls = RefCell::new(Vec::new());
                    let result = select(
                        &doc.source,
                        &Query {
                            is_match: &|text| {
                                calls.borrow_mut().push(text.to_vec());
                                predicate(text)
                            },
                            ..query
                        },
                    );
                    assert_eq!(result.check(doc.source.len()), Ok(()));
                    assert_eq!(result, expected, "{:?}", doc.source);
                    assert_eq!(*calls.borrow(), tokens);
                }
            }
        }
    }
}

#[test]
fn every_prefix_keeps_only_complete_selected_members() {
    let mut rng = Random(0x63ac4ef00311c347);
    for _ in 0..240 {
        let doc = Document::generate(&mut rng);
        for cut in 0..doc.source.len() {
            let input = &doc.source[..cut];
            let accepted = accepted_by_serde(input);
            for (keys, values) in MODES {
                for scope in SCOPES {
                    let query = Query {
                        is_match: &|_| true,
                        keys,
                        values,
                        scope,
                    };
                    let expected = doc.expected(cut, accepted, &query);
                    let result = select(input, &query);
                    assert_eq!(result.check(input.len()), Ok(()));
                    let offset = if (1..3).contains(&cut) && BOM.starts_with(input) {
                        0
                    } else {
                        cut
                    };
                    assert_eq!(
                        result.error.as_ref().map(|error| error.offset),
                        (!accepted).then_some(offset),
                        "{input:?}"
                    );
                    assert_eq!(result.members, expected.members, "{input:?} {scope:?}");
                    assert_eq!(result.hits, expected.hits, "{input:?} {scope:?}");
                }
            }
        }
    }
}

#[test]
fn mutated_documents_agree_with_serde_on_acceptance() {
    let mut rng = Random(0x455eb2af01982b77);
    let bytes = b"\0\xff\xef\xbb\xbf\t\n\r \"\\uD089Ff0e-+{},:[]yt";
    for _ in 0..3_000 {
        let doc = Document::generate(&mut rng);
        for change in 0..4 {
            let mut input = doc.source.clone();
            let pos = rng.below(input.len());
            let byte = bytes[rng.below(bytes.len())];
            match change {
                0 => input[pos] = byte,
                1 => {
                    input.remove(pos);
                }
                2 => input.insert(rng.below(input.len() + 1), byte),
                _ => input[pos] ^= 1 << rng.below(8),
            }
            let (keys, values) = MODES[rng.below(MODES.len())];
            let result = select(
                &input,
                &Query {
                    is_match: &|_| true,
                    keys,
                    values,
                    scope: SCOPES[rng.below(SCOPES.len())],
                },
            );
            assert_eq!(result.check(input.len()), Ok(()));
            assert_eq!(
                result.error.is_none(),
                accepted_by_serde(&input),
                "{input:?} {:?}",
                result.error
            );
        }
    }
}
