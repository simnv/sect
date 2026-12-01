# Report: issue 06, YAML engine (worktree i06-yaml-opus)

## Result

- Branch `i06-yaml-opus`, on main `806e4ae` (the `Scope::Parent(n)` contract). Main has since merged the JSON engine; the only conflict to expect is the `[dev-dependencies]` section of `Cargo.toml` (both sides add one line).
- Files: `src/yaml.rs` (entry point, parser, selection), `src/yaml/scanner.rs`, `src/yaml/scalar.rs`, `src/yaml/cursor.rs`, one `pub mod yaml;` line in `src/lib.rs`, `tests/yaml.rs`, `tests/yaml_random.rs`, `examples/yaml_bench.rs`, `Cargo.toml`/`Cargo.lock` (dev-dependency `saphyr-parser` 0.4.1, for the differential tests and the benchmark only). No runtime dependency is added.
- `cargo test`: all pass. 17 unit tests in `src/yaml*`, 17 integration tests in `tests/yaml.rs` (Kubernetes, Ansible, Home Assistant, docker-compose, block scalars, comments, non-ASCII, CRLF and CR, BOM, multi-document, anchors and merge keys, flow, empty values, errors, invalid UTF-8, keys and values flags, 10 000-level nesting, a 2 MB one-line JSON document, every prefix and every bit flip of the four realistic fixtures), 3 tests in `tests/yaml_random.rs` (model test, damage test, YAML test suite).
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

- **YAML test suite** (`yaml-test-suite` data release 2022-01-17, 402 cases; run with `YAML_TEST_SUITE=<checkout> cargo test --test yaml_random yaml_test_suite`): for every case, the engine gives the same scalars (role, decoded text, start offset) as `saphyr-parser` and the same valid/invalid decision as the suite's `error` files. 402 of 402 agree.
- **Model test** (`generated_documents_match_the_model`): a generator writes random YAML streams (block and flow collections, indentless and compact sequences, all scalar styles including multi-line plain, multi-line quoted and block scalars with chomping, anchors, aliases, tags, comments that belong to a member or not, CRLF, BOM, several documents) and records, while it writes, the byte range of each member and each scalar token with its decoded text. For random patterns, flags and scopes (`Own`, `Parent(1..4)`, `Top`), the engine result must be byte-equal to the result computed from the model. Each document is also compared with `saphyr-parser`. 400 rounds by default; I ran 300 000 rounds with 3 seeds in release mode, all pass (`SECT_YAML_SEED`, `SECT_YAML_ROUNDS`).
- **Damage test** (`damaged_documents`): generated documents with truncation, byte changes, insertions and deletions (including NUL, BOM bytes and invalid UTF-8). No panic, `Selection::check` holds for three scopes, and where both parsers accept the input they give the same scalars and agree on validity. 1500 rounds by default; I ran 8 seeds of 50 000 rounds in release mode (400 000 damaged documents, of which about 183 000 are valid for both parsers): no failure. Two documented exemptions (below) are not counted as differences.
- **Deep nesting**: 10 000 levels of `[`, of `{a: `, and of `- ` on one line, a 2000-level block mapping, and an unclosed 10 000-level flow sequence: correct results or a clean error, no stack use.

## Known limits

- Scalars inside a complex key (`? [a, b]`, `[a, b]: v`) are tested as items of their collection (with `values`), not as keys.
- An empty node (implicit null, `a:`) is not tested; `a: ~` and `a: null` are.
- Control characters other than NUL are not rejected. `%YAML` checks only the `N.N` form, not the version number.
- The 1024-byte limit of an implicit key applies in flow context too (YAML 1.2, 7.4.2); libyaml applies it only in block context. This also bounds the token queue on one-line JSON.
- Differences from `saphyr-parser`, both on the side of the YAML 1.2 spec: anchors belong to one document (the saphyr iterator keeps them for the stream, so an alias to an anchor of an earlier document is an error here only); `[? ]` (a flow pair with an empty explicit key) is valid here, saphyr rejects it. `%XX` escapes in tags are checked as UTF-8; saphyr rejects valid 3- and 4-byte escapes.
- Error offsets are where the error is found; for an unclosed quoted scalar and a bad block scalar header, the start of the scalar (as libyaml). The messages are short and do not name `-f text` (issue 09 adds that).

## Points where the contract or the issue was not clear, and what I chose

1. **Leading comments of sequence items.** The issue says comment lines above a key belong to the member. I apply the same rule to block sequence items (`-`), so an Ansible task keeps the comment above it with `-p`. The rule needs the key or `-` to be the first token of its line, the same column, and no blank line between. In `- key: v`, only the `-` can own comment lines (at its column); `key` is not the first token of its line. As a consequence, the header comment of a file belongs to the first top-level member.
2. **Comment lines after the last entry of a block** (more indented, before a less indented key) are not part of the member: the member ends at its last token. They are not part of the next member either (another column).
3. **Block scalars.** The member and the hit end at the last non-blank byte of the content; trailing blank lines (also with `|+`) are not part. The hit starts at the `|` or `>`. An empty block scalar ends after its header (`f: |`).
4. **Empty values.** `a:` is the member `a:`; an empty item is the member `-`; `{a}` is the member `a`.
5. **Properties.** An anchor or tag before a key is part of the member start (`&k key: v`); hits are only the scalar or alias token, never the anchor or tag. An alias is tested as `*name` and is not expanded; `<<` is an ordinary key.
6. **Single-pair mappings in a flow sequence** (`[a: 1]`): the pair and the item have the same range, so I made them one member. `Parent(1)` of `1` in `k: [a: 1]` is `k: [a: 1]`, not the same pair again.
7. **Root node.** In each document of a stream, a scalar root is "the whole document" and selects itself for all scopes. A root collection is never a member; `Top` and `Parent(n)` stop at the top-level member.
8. **Error and complete inner members.** "Members that END before the error offset" includes complete items inside an unclosed collection: in `b: [2, 3` the item `2` is returned for `Own`, but `Parent(1)` returns nothing (its container is not complete).
9. **Decoded text.** Line breaks inside scalars are given to the matcher as LF (YAML line folding and normalization), also for CRLF input. Numbers, booleans and null are given as written.
10. **`Scope::Parent(0)`** acts as `Own`.
11. **Invalid UTF-8** is an error at its first byte (as the JSON acceptance rule on main), also in a comment; members before it are returned.
