# Report: issue 06, YAML engine (worktree i06-yaml-opus)

## Result

- Branch `i06-yaml-opus`, on main `806e4ae` (the `Scope::Parent(n)` contract). Main has since merged the JSON engine; the only conflict to expect is the `[dev-dependencies]` section of `Cargo.toml` (both sides add one line).
- Files: `src/yaml.rs` (entry point, parser, selection), `src/yaml/scanner.rs`, `src/yaml/scalar.rs`, `src/yaml/cursor.rs`, one `pub mod yaml;` line in `src/lib.rs`, `tests/yaml.rs`, `tests/yaml_random.rs`, `examples/yaml_bench.rs`, `Cargo.toml`/`Cargo.lock` (dev-dependency `saphyr-parser` 0.4.1, for the differential tests and the benchmark only). No runtime dependency is added.
- `cargo test`: all pass (228 tests, 6 ignored, in the whole crate). YAML: 17 unit tests in `src/yaml*`, 17 integration tests in `tests/yaml.rs` (Kubernetes, Ansible, Home Assistant, docker-compose, block scalars, comments, non-ASCII, CRLF and CR, BOM, multi-document, anchors and merge keys, flow, empty values, errors, invalid UTF-8, keys and values flags, 10 000-level nesting, a 2 MB one-line JSON document, every prefix and every bit flip of the four realistic fixtures), 12 in `tests/yaml_review.rs` (the review items), 3 in `tests/yaml_random.rs` (model test, damage test, YAML test suite), 19 in `tests/yaml_neon.rs` and 15 in `tests/yaml_sol.rs` (tests of the other candidates).
- `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check`: clean.

## Design

No parser crate. The engine is a scanner and a parser in the design of libyaml (the design of `yaml-rust2` and `saphyr-parser`), written over the input bytes. I measured `saphyr-parser` first: its event loop alone runs at about 80 MB/s on the benchmark file, its markers count characters (each offset needs a mapping to bytes), it drops comments (the leading-comment rule then needs a second scan of the source), and its alias events carry an id, not the name. A byte-offset scanner removes the mapping, sees the comments, and runs about 4 times faster.

- **Scanner** (`scanner.rs`): indentation stack, `BlockEnd` tokens, simple keys with the 1024-byte limit, a token queue in which the `Key` and block-start tokens are inserted when a `:` follows. All positions are byte offsets. A column is `pos - line_start`. Indentation is made of spaces, so in block context this is the character column; in a flow collection a token can follow non-ASCII text, so there the scanner counts characters when the byte column is less than four times the indentation.
- **Scalars** (`scalar.rs`): the scanner finds only the extent. The text for the matcher is made when the query tests the token: a one-line scalar without escapes is a borrowed slice of the input; the others are decoded into one reused buffer. Quoted and block scalars are decoded by running the same scan function again with an output buffer, so scan and decode cannot disagree.
- **Parser** (`yaml.rs`): the libyaml state machine with an explicit state stack (no recursion). It produces no events. It drives the selector directly.
- **How spans are found.** The selector has a stack of open members. The parser opens a member at the first token of each mapping entry (the key with its anchor and tag, `?`, or a lone `:`) and of each sequence item (`-` in block context, the first token in flow context), and closes it at the next entry or at the end of the collection. The end of a member is the end of the last token that the parser took (`last_end`). Comments, line breaks, indentation and `,` are never tokens, so they are never at the end of a member. A simple key token has zero width, so it does not move `last_end`.
- **Leading comments.** While the scanner skips comments, it keeps the current run of comment-only lines at one column (start, column, start of the next line). A block key or `-` that is the first token of the line directly after the run, at the same column, gets the start of the run as its member start.
- **Scopes.** Index 0 of the stack is the root node of the document. A hit in the innermost member (index d) marks index d (`Own`), `max(d - n, 1)` (`Parent(n)`), or 1 (`Top`); a root scalar (d = 0) marks itself. A marked member gives its range when it closes. Members close inner first, so a selected member removes the selected members inside it from the end of the result list: the list stays sorted and without overlap.
- **Errors.** On an error, the open members are dropped; the closed members that end at or before the error offset and the hits inside them stay. The input is checked with one `str::from_utf8` pass; the parser takes no token that goes past the first invalid byte and reports `invalid UTF-8` there.
- **Memory** in addition to the input: the state, indentation, simple-key and member stacks (proportional to the nesting depth), the token queue (bounded by the 1024-byte simple-key window), one buffer for the largest tested scalar that needs decoding, the anchor names of the current document (borrowed slices, for the alias check), the `%TAG` handles of the document, and the result. Measured with a counting allocator (`examples/yaml_bench.rs`): peak heap of one `select` is about 1 KiB on the 100 MB Kubernetes stream and about 36 KiB on a 100 MB one-line JSON array.

## Throughput

`cargo run --release --example yaml_bench` (100 MB stream of Kubernetes-like documents with comments, flow mappings, quoted and block scalars, anchors, Cyrillic text; made in memory), Apple M5 Pro, best of 5 runs, `select` alone:

| Input and query | `select` | `saphyr-parser` events only |
|---|---:|---:|
| Kubernetes stream, keys and values tested, no match | 186 to 200 MB/s | 48 to 54 MB/s |
| Kubernetes stream, keys only | 203 MB/s | |
| Kubernetes stream, nothing tested (parse and spans only) | 204 to 208 MB/s | |
| Kubernetes stream, values `web-7`, `Own` (3 members) / `Top` (2) | 194 to 202 MB/s | |
| 100 MB one-line JSON array, keys and values, no match | 94 to 99 MB/s | 15 to 16 MB/s |

Peak heap of `select`: 1 KiB (Kubernetes stream), 36 KiB (one-line JSON).

At the start of the session (load average about 12, before the other jobs grew), the first version measured 300 MB/s on the same input (saphyr 82 MB/s). In interleaved runs at the end, the final version is 6 to 24 % faster than the first one (181 to 221 MB/s against 170 to 183 MB/s), so the lower numbers in the table come from the machine load, not from the code. Two changes gave most of the gain: the scanner is not inlined at each `peek` of the parser (the parser and selection had cost as much time as the scanner), and a direct stale check of the one simple key in block context.

The machine had other heavy jobs during the whole session (load average 9 to 110 while I measured), so these numbers are lower bounds. `yq` is not installed on this machine, so I compared with the `saphyr-parser` event loop on the same input (events only: no byte offsets, no selection, no comments).

## Verification

- **YAML test suite** (`yaml-test-suite` data release 2022-01-17, 402 cases, vendored in `tests/data/yaml-test-suite.txt`; runs in `cargo test`): for every case, the engine gives the same scalars (role, decoded text, start offset; for empty nodes role and text) as `saphyr-parser` and the same valid/invalid decision as the suite's `error` files. 402 of 402 agree; a difference fails the test.
- **Model test** (`generated_documents_match_the_model`): a generator writes random YAML streams (block and flow collections, indentless and compact sequences, all scalar styles including multi-line plain, multi-line quoted and block scalars with chomping, anchors, aliases, tags, comments that belong to a member or not, CRLF, BOM, several documents) and records, while it writes, the byte range of each member and each scalar token with its decoded text. For random patterns, flags and scopes (`Own`, `Parent(1..4)`, `Top`), the engine result must be byte-equal to the result computed from the model. Each document is also compared with `saphyr-parser`. 400 rounds by default; I ran 300 000 rounds with 3 seeds in release mode, all pass (`SECT_YAML_SEED`, `SECT_YAML_ROUNDS`).
- **Damage test** (`damaged_documents`): generated documents with truncation, byte changes, insertions and deletions (including NUL, BOM bytes and invalid UTF-8). No panic, `Selection::check` holds for three scopes, and where both parsers accept the input they give the same scalars and agree on validity. 1500 rounds by default; I ran 8 seeds of 50 000 rounds in release mode (400 000 damaged documents, of which about 183 000 are valid for both parsers): no failure. Two documented exemptions (below) are not counted as differences.
- **Deep nesting**: 10 000 levels of `[`, of `{a: `, and of `- ` on one line, a 2000-level block mapping, and an unclosed 10 000-level flow sequence: correct results or a clean error, no stack use.

## Review fixes (after the competition)

Both reviews (`06-review-fable.md`, `06-review-astra.md`) and the decided YAML rules of spec section 7. Each item has a failing test first, in `tests/yaml_review.rs`.

| Item | Fix |
|---|---|
| Fable O1, Astra (trailing comments) | When a selected block member closes, the comment lines after its last token that are deeper than its key or `-` are added (blank lines between them too, trailing blank lines not). Members that close one after the other go on from the scan before, so each line is read at most two times. |
| Fable O2, Astra (empty values) | Each empty node (`key:`, `- `, `{a}`, `[a: ]`, a node with only an anchor or a tag, an empty key) is tested as `""`, with a zero-width hit after the last token before it. An empty document is not tested. |
| Fable O3, Astra (key limit) | 1024 characters, in block context and for a pair in a flow sequence only. Characters are counted only for a key longer than 1024 bytes, from where the last count stopped. |
| Fable O4, Astra (block scalar end) | The range ends at the last byte of the last content line, with trailing blanks; a tab-only content line counts (Y79Y/001). |
| Astra (`[yes, @]`) | A scanner error found while tokens are queued is kept until the parser has taken them. `yes` is returned, error at 6. |
| Astra, Fable O5 (prohibited characters, `%TAG`) | One more pass after the UTF-8 check finds the first character outside YAML `c-printable` (C0 other than tab, LF, CR; DEL; C1 other than NEL; U+FFFE, U+FFFF). It is an error at its byte, as invalid UTF-8 is. The `%TAG` handle and prefix are checked. |
| Fable O6, gap 7 (`[a: 1]`) | The pair is a member inside the item. |
| Gap 9 (root scalar) | The range is the scalar token only, without its anchor and tag. |
| Fable O7, Astra (suite in CI) | The 402 `in.yaml` files of the suite are in `tests/data/yaml-test-suite.txt` (MIT, licence file next to it). A difference from the suite `error` flag fails the test. The oracle compares empty scalars too (role and text; saphyr puts their start at the next token). |
| Fable idea 5, Astra (tests of the other candidates) | `tests/yaml_neon.rs` and `tests/yaml_sol.rs`: their test files, with changes only where a decided rule differs from their rule (complex keys, comment start at `#`, no flow depth limit). They found no further defect. |
| Fable idea 6 | The fuzz seeds, a 1 MB one-line JSON array with a time limit, a 600-letter Cyrillic key and an 1100-byte flow key are tests. |

The model test generator writes the new cases too: empty values, pairs in flow sequences, root scalars after properties, and trailing comment lines (with the expected ranges). 120 000 rounds in release mode with 3 seeds pass.

Not done: Fable idea 4 (a line-level fast path); the review says to do it only after a profile shows the need, and the speed is the same as before the fixes. Gap 13 (output of a member that starts in the middle of a line) belongs to issue 09.

Speed, before (4eca5d2) and after, interleaved runs in the same machine state (load average 5 to 9), median of 5 runs (3 for JSON), `select` time ratio before/after as throughput after/before:

| Input and query | after / before |
|---|---:|
| 100 MB Kubernetes stream, keys and values, no match | 0.96 (245 → 235 MB/s) |
| Same, keys only | 0.96 |
| Same, nothing tested | 0.96 |
| Same, values `web-7`, `Own` / `Top` | 0.95 / 0.95 |
| 100 MB one-line JSON array, all five queries | 1.00 to 1.02 |

The new prohibited-character pass is about 2 % of the Kubernetes time (9 ms per 100 MB). Two changes kept the hot loop as fast as before: the common case of the simple-key check stays inline (the long-key and stale cases are a separate function), and the selector handles a selected member in a separate function.

## Known limits

- Scalars inside a complex key (`? [a, b]`, `[a, b]: v`) are tested as items of their collection (with `values`), not as keys (decided rule).
- `%YAML` checks only the `N.N` form, not the version number.
- A key in a flow mapping has no length limit (decided rule), so the token queue holds the tokens of such a key until its `:` or its end.
- Differences from `saphyr-parser`, both on the side of the YAML 1.2 spec: anchors belong to one document (the saphyr iterator keeps them for the stream, so an alias to an anchor of an earlier document is an error here only); `[? ]` (a flow pair with an empty explicit key) is valid here, saphyr rejects it. `%XX` escapes in tags are checked as UTF-8; saphyr rejects valid 3- and 4-byte escapes.
- Error offsets are where the error is found; for an unclosed quoted scalar and a bad block scalar header, the start of the scalar (as libyaml). The messages are short and do not name `-f text` (issue 09 adds that).

## Points where the contract or the issue was not clear, and what I chose

1. **Leading comments of sequence items.** The issue says comment lines above a key belong to the member. I apply the same rule to block sequence items (`-`), so an Ansible task keeps the comment above it with `-p`. The rule needs the key or `-` to be the first token of its line, the same column, and no blank line between. In `- key: v`, only the `-` can own comment lines (at its column); `key` is not the first token of its line. As a consequence, the header comment of a file belongs to the first top-level member.
2. **Comment lines after the last entry of a block** (deeper than the key or `-`) belong to the member (decided rule, changed after the review).
3. **Block scalars.** The member and the hit end at the last byte of the last content line; trailing blank lines (also with `|+`) are not part. The hit starts at the `|` or `>`. An empty block scalar ends after its header (`f: |`).
4. **Empty values.** `a:` is the member `a:`; an empty item is the member `-`; `{a}` is the member `a`. The empty node is tested as `""` (decided rule, changed after the review).
5. **Properties.** An anchor or tag before a key is part of the member start (`&k key: v`); hits are only the scalar or alias token, never the anchor or tag. An alias is tested as `*name` and is not expanded; `<<` is an ordinary key.
6. **Single-pair mappings in a flow sequence** (`[a: 1]`): the pair is a member inside the item, with the same range (decided rule, changed after the review). `Parent(1)` of `1` in `k: [a: 1]` is the item `a: 1`, `Parent(2)` is `k: [a: 1]`.
7. **Root node.** In each document of a stream, a scalar root is "the whole document" and selects itself for all scopes; its range is the scalar token only. A root collection is never a member; `Top` and `Parent(n)` stop at the top-level member.
8. **Error and complete inner members.** "Members that END before the error offset" includes complete items inside an unclosed collection: in `b: [2, 3` the item `2` is returned for `Own`, but `Parent(1)` returns nothing (its container is not complete). This also holds for a scanner error after queued tokens (`[yes, @]` keeps `yes`).
9. **Decoded text.** Line breaks inside scalars are given to the matcher as LF (YAML line folding and normalization), also for CRLF input. Numbers, booleans and null are given as written.
10. **`Scope::Parent(0)`** acts as `Own`.
11. **Invalid UTF-8** is an error at its first byte (as the JSON acceptance rule on main), also in a comment; members before it are returned. A character that YAML does not allow is an error at its byte in the same way.
