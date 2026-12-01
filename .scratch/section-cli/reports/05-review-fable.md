# Issue 05 review: JSON engine (`i05-json-sol`, commit `5ba0be7`)

Reviewer: Fable. Date: 2026-12-02. Scope: `src/json.rs`, `tests/json.rs`, `Cargo.toml`. The implementation was not changed.

## Verdict

**Accept with fixes.**

The engine obeys the contract of `src/format.rs` on all inputs that I made. I found no wrong range, no panic, no stack problem and no invariant failure. The fixes are about inputs that the engine refuses (lone surrogates, long numbers), one weak point of the error rule, and the tests.

Defects: 0 blocker, 1 major, 6 minor.

## What I ran

All work was done in a temporary copy (`/tmp/sect-review-fable`) with `serde_json` as a development dependency. The worktree is not changed.

| Check | Size | Result |
|---|---|---|
| Candidate tests, `clippy -D warnings`, `fmt --check` | 5 tests | pass |
| Differential, valid documents: random trees (depth 6, pretty and one-line, 15 string forms with `\u` pairs, `\n`, escaped quotes, NUL, empty keys, duplicate keys, 8 number forms). The reference is the generator: it records the exact span of each key, scalar and member. 5 predicates, 3 scopes, 4 `keys`/`values` pairs. Compared: `members`, `hits`, and the sequence of texts given to `is_match` | 30 000 documents, 1.8 million runs, 562 511 members | all equal |
| Truncation at each byte, compared with the reference (members that end at or before the error offset, nested ones dropped) and with `serde_json` for valid or invalid | 3 000 documents, 1.34 million runs | all equal; the error offset was always the cut point |
| Mutation (replace, delete, insert, bit flip; bytes from a set with NUL, `0xFF`, BOM, surrogate bytes): valid or invalid compared with `serde_json::Value` | 200 000 documents, 600 000 runs | 0 disagreements |
| Invalid UTF-8 put at a random position: error offset compared with the first bad byte | 100 000 documents, 18 270 string errors | all equal |
| For each result: `Selection::check`; each member has no space, comma or colon at its edges and parses as a value or as one `"key": value`; each hit parses as a scalar | all runs above | pass |
| 80 handmade documents (scalars, empty containers, arrays in arrays, adjacent members, trailing garbage, trailing commas, comments, single quotes, `NaN`, `0x10`, `01`, `1.`, BOM, NUL, form feed, NBSP) | 3 scopes each | all as the contract says |
| Deep nesting, 10 000 and 1 000 000 levels: arrays, objects with a key match at each level, mixed; complete and truncated; 3 scopes | 36 runs | correct, see below |

Deep nesting, 1 000 000 levels (release build):

| Shape | Input | Time | Peak RSS of the process |
|---|---|---|---|
| `[[[…"hit"…]]]` | 2 MB | 9 ms | 30 MB |
| `{"hit":{"hit":…}}`, 1 000 001 hits | 8 MB | 17 ms | 45 MB |
| `[{"n":[{"n":…}]}]` (2 000 000 frames) | 8 MB | 21 ms | 60 MB |

The walk is a loop with an explicit `Vec<Frame>` (24 bytes for each level). There is no recursion in the engine or in the `jiter` calls that it uses. Memory is proportional to depth and to the result. There is no DOM. A chain of 200 000 selected ancestors closes in linear time (12 ms).

## Defects

| # | Severity | Place | Input that shows it | Detail |
|---|---|---|---|---|
| 1 | major | `src/json.rs:99`, `:134-137` (`known_str`, `known_object`, `next_key` of `jiter`) | `["hit", "\ud83d"]` gives error at 15, `unexpected end of hex escape`. `["hit", "\udc00"]` gives error at 14, `lone leading surrogate in hex escape` | A lone surrogate escape stops the whole document. Such text is permitted by the RFC 8259 grammar, and `JSON.stringify` writes it for each broken string (a cut emoji in a chat or log field). Python and Node read it; `jq` reads the lone low form. The tool prints original bytes and has no need for a valid `char`. This is not a violation of `format.rs`; it needs a spec ruling. See "Limits". |
| 2 | minor | `src/json.rs:111` (`known_number_bytes`) | `9` × 4301, or `{"n":<4301 digits>}`, gives `number out of range`. With 4300 digits there is no error. A fraction or exponent of 10 000 digits is accepted | The limit comes from the integer conversion guard of `jiter`. The engine does no conversion. A valid document is refused. Realistic but rare (an RSA-16384 modulus in decimal has 4933 digits). The error is clean and the offset points into the number. |
| 3 | minor | `src/json.rs:33`, `:195` (`span.end <= offset`) | `{"hit":12` (the start of `{"hit":123}`) returns the member `"hit":12`. `[12` with a match on all values returns `12` | A number has no end mark. When the error is at the end of the input and a number ends there, the number can be a part of a longer one. Strings and literals do not have this problem. Fix: drop a member whose last token is a number that ends exactly at the error offset. |
| 4 | minor | `src/json.rs:31` | `""` gives `EOF while parsing a value`; `"\udc00"` gives `lone leading surrogate` (it is a trailing one); `"\ud800"` gives `unexpected end of hex escape` | The message is the `Display` text of `jiter`. It is the text that the user reads, and conformance cases will hold it. An update of `jiter` can change it. Map `JsonErrorType` to texts that the project owns. |
| 5 | minor | `tests/json.rs:165-210` | — | The property test checks only invariants. No test compares ranges with an independent reference, and no test cuts a document at each byte. The generator has 4 scalar forms and 2 key forms. A wrong range that keeps the invariants passes. Add a generator that records the expected spans (my test file does this in about 250 lines). |
| 6 | minor | `src/json.rs:143-153` | none found | The key span is recovered from the cursor position: one byte back from the colon, then back over spaces. This depends on where `jiter` leaves its index after `known_object` and `next_key`. `self.input[end - 1]` is safe today. After a change in `jiter` the result is a wrong range or an index panic, with no signal. Add `debug_assert_eq!(self.input[start], b'"')` and `debug_assert_eq!(self.input[end - 1], b'"')`, and pin `jiter = "=0.19.0"`. |
| 7 | minor | `Cargo.toml` (`jiter`, `default-features = false`) | `cargo tree` | `jiter` adds 11 crates (`bitvec`, `lexical-parse-float`, `num-traits`, `smallvec` and their dependencies). The engine uses none of that code: it reads no number value and builds no `JsonValue`. With fat LTO the binary cost is small, but the build and the audit surface grow. This is one more argument for a small scanner of our own (see "Limits"). |

Not defects, checked on purpose:

- The error rule. Members with `end <= offset` stay. `[null?` keeps `null` (end 5, error at 5). A member inside a selected ancestor that is not closed stays (`{"hit":{"ok":"hit",?` keeps `"ok":"hit"`). With `Parent` and `Top`, a match whose target is not closed gives nothing. All of this is what `format.rs` says, and the reference agrees on 1.34 million cut documents.
- The hit rule. A hit is in the list only if a returned member contains it. Hits of a dropped nested member stay. On an error, hits outside the kept members are removed (`retain_completed`).
- Dedupe. A key and its value that both match give one member and two hits.
- `close()` drops only trailing ranges with a larger start. This is correct because members close in order of their end, and a kept range with a smaller start is always closed before the current member starts.
- The offset for invalid UTF-8 after an escape (`jiter` reports an index in its decode buffer). The correction at `src/json.rs:21-28` is right in all 18 270 cases.
- Panic paths. No `unwrap`, no `unsafe`, no recursion. Index and slice places: `input[start..]` (`:25`, `start <= len`), `current_index() - 1` and `input[end - 1]` (`:149-150`, a key and a colon were read), `frames.get_mut(1)` (checked). No arithmetic that can overflow.
- `NaN`, `Infinity`, comments, single quotes, a trailing comma, raw control bytes in a string, NUL and concatenated documents are errors. `jq` and Python agree for all of them except `NaN`.

## Hot path

Measured on this machine during the review (other jobs were running): the candidate test gives **574 MB/s** (the report says 715). My program gives the same figure. Three corpora of 220 MB, pattern `needle`, 1 hit in 10 000 rows:

| Corpus | Bytes for each token | `select`, regex | `select`, `is_match` = false | `select`, no keys, no values | `jiter` `next_skip` (validation only) | Hand scan, no validation, regex | Hand scan, no validation, no matcher |
|---|---|---|---|---|---|---|---|
| rows (the candidate corpus) | 8.9 | 567 MB/s | 844 | 875 | 1360 | 783 | 1246 |
| pretty rows | 14.5 | 765 | 1057 | 1155 | 1672 | 956 | 1364 |
| long strings (log records) | 26.4 | 2184 | 2641 | 3075 | 4116 | 2589 | 3086 |

Where the 388 ms of the rows corpus go:

- about 42 % (162 ms): `jiter` validation of the bytes (the floor of `next_skip`);
- about 23 % (90 ms): the event walk, string decode into the buffer, frames, and the key span recovery;
- about 35 % (137 ms): 24.7 million calls of `is_match` through `&dyn Fn`, about 4 to 5 ns each. The regex is fast; the cost is the call for each token.

Is `jiter` the limit? No. A scanner with `memchr2` that validates nothing reaches only 1.25 GB/s on this corpus, and with UTF-8 and grammar checks it comes near `jiter`. The limit is the design "visit each token": at 9 bytes for each token no scanner gets to 2 GB/s. On long strings the engine is already at 2.2 GB/s. The figure of 2 GB/s and more is possible only when bytes are skipped without a parse.

Cheap gains, in order of value:

1. **A length test before the regex (belongs to issue 09, no engine change).** The closure that issue 09 builds can refuse a token shorter than the minimum match length of the pattern. With `t.len() >= 6 && memmem(...)` as the closure, the rows corpus goes from 567 to 733 MB/s (+29 %). Most JSON tokens are short keys, numbers and literals. `regex-syntax` gives `minimum_len` for a pattern.
2. **A prefilter (belongs to issue 09 and to the matcher, not to the engine).** The engine sees only an opaque closure, so it cannot know a literal. `memmem` over the document runs at 33 GB/s and `memchr` for `\` at 40 GB/s. The rule that is sound: if the matcher has a required literal, the raw bytes do not contain it, and the raw bytes contain no backslash, then no key and no value can match. Three limits:
   - A backslash anywhere cancels it (`hit`, `\/`). The candidate corpus has `\n` in each row, so a prefilter for the whole document never fires there. It is useful mainly for JSON Lines, line by line.
   - With `-i` or a pattern with no required literal, the matcher must supply the test. This is work for issue 01b or 09.
   - A skipped document is not validated. A broken line in JSON Lines then gives no error and exit code 1, not 2. This needs a spec ruling. If validation must stay, run `select` with `keys: false, values: false`: it costs 875 MB/s, so the gain is only the matcher part. A validation-only path in the engine with `next_skip` (1360 MB/s) is a possible small addition.
3. **In the engine, small:** with `values: false`, skip scalar values with `known_skip` (no decode into the buffer); pack `Frame` to 16 bytes. Each is a few percent. Not needed for acceptance.

Against `jq` (100 to 300 MB/s) the engine is 2 to 20 times faster as it is.

## Limits that the user will meet

| Input | `sect` now | `jq` 1.7.1 | Python `json` |
|---|---|---|---|
| `"\ud83d"` (lone high) | error | error | accepted |
| `"\ude00 x"` (lone low) | error | accepted, U+FFFD | accepted |
| integer of 5000 digits | error | accepted | error (the same 4300 limit) |
| BOM before the document | error at offset 0 | accepted | accepted |
| invalid UTF-8 in a string | error | accepted, U+FFFD | error |
| raw tab or NUL in a string | error | error | error |
| empty input | error | no output, exit 0 | error |

They are not acceptable as the last word for a tool whose output is the original bytes. The tool never converts a value, so a limit of a converter must not decide if a document is readable. Proposed rule for the spec:

> A JSON document is accepted if it matches the RFC 8259 grammar. Numbers have no length limit and are tested as written. A `\uXXXX` escape that is a lone surrogate is accepted; in the text given to the pattern it is U+FFFD; the output keeps the source bytes. Bytes in a string must be valid UTF-8, and raw control bytes are an error (the pattern is tested on text, and the error is exact and cheap to report). One BOM at the start of the input is skipped.

How to do it with `jiter` kept: `jiter` holds no state between calls except its index. On `NumberOutOfRange`, or on a surrogate error from `known_str`, the walker can scan that one token itself (number grammar, or a lossy string decode), then make a new `Jiter` on `&input[end..]` and add a base offset in one helper that replaces `cursor.current_index()`. A key needs the same plus a hand check of the colon. This is about 60 lines and the fast path does not change. The other way is a scanner of our own (about 300 lines): it removes the limits, the 11 crates and defect 6, and the measurement above says it is not slower. I recommend the patch now and the scanner only if the limits or the dependency become a real problem.

## Contract gaps (`src/format.rs`, for issue 09)

1. **A number next to an end-of-input error** (defect 3). The contract says "members that END before the error offset"; it does not say what "complete" means for a token with no end mark.
2. **Members inside a selected member that is not closed.** On an error with `Scope::Own` the engine returns the inner closed members (`"ok":"hit"`), which a complete document would hide under the outer member. `-c` then counts differently. The contract permits it; say it in words.
3. **Empty or blank input** is an error at offset `len`. Issue 09 must decide: no output and exit 1, or exit 2. For JSON Lines, blank lines must not go to `select`.
4. **BOM.** The engine does not skip it. Either issue 09 strips it and adds 3 to all offsets, or the engine skips it. Write which.
5. **A hit is the whole token** (a key with its quotes, a string with its quotes), not the part that the pattern matched. A match position in decoded text cannot be mapped to source bytes through escapes. Color in issue 09 therefore marks whole tokens. The contract says "span of each key or scalar token"; the spec text on color must agree.
6. **`keys: false, values: false`** validates and returns nothing. This is useful (see the prefilter) and not written down.
7. **Error message text** has no owner (defect 4). The contract says "short text"; conformance cases will fix the wording.
8. **`Parent` at depth 1.** A child of the root container selects itself, because the root container is not a member. The engine, the spec ("with no containing member") and my reference agree. One example in `format.rs` would stop a different reading in the YAML and TOML engines.
9. **Trailing content.** `{"a":1}\n{"b":2}` is `trailing characters` at the second document, with the members of the first one kept. Detection of JSON Lines is the task of issue 09; the engine cannot help.
10. **The text given to `is_match` can hold NUL and any control character** (from `\u0000`). The plain-value matcher of issue 01b must accept that.

## Left over

Nothing was changed in the worktree. The temporary copy is in `/tmp/sect-review-fable` (`tests/review.rs`, `examples/perf.rs`, `examples/mem.rs`); it can be deleted or used as the base for the test of defect 5.
