# 05: JSON, JSON Lines and format detection

Status: ready-for-agent
Milestone: M2
Blocked by: 01, 02, 03
Owner: Codex sol high fast

## Scope change (2026-12-02): engine only

The seam is fixed in `src/format.rs`: read its module documentation first, it is the contract. This task now delivers ONLY the engine module(s) with the entry point `pub fn select(input: &[u8], query: &Query<'_>) -> Selection`. Format detection, expansion to complete lines, `-v`, `-c`, `-n`, output, the CLI options and JSON Lines streaming are issue 09 and are NOT a part of this task. Where the text below names CLI options or output, read it as the rule that the engine must make possible (which member, which range, which scope).

Files you may change: your engine module(s) under `src/`, one `pub mod` line for each in `src/lib.rs`, `Cargo.toml` and `Cargo.lock` for your parser dependency, and new test files under `tests/`. Do not change other files: other workers change them at the same time.

Tests: unit tests in the module and an integration test file that calls `sect_cli::<module>::select` directly. Check `Selection::check` on each result, and add a property or fuzz-style test with random documents and random damage (truncation, byte flips): no panic, invariants hold. Add a deep-nesting test (10 000 levels). Report the throughput of `select` alone on a large input (a small `examples/` or test-only timing program is acceptable).

## Goal

Add the first structured formats and the detection of spec section 6. This task also fixes the internal seam that YAML, TOML and XML use later (spec section 7, last item).

## Scope

- The format seam: a format engine takes the input bytes and the matcher and gives the ordered, merged byte ranges to print, plus which ranges hold a match (for color and `-n`). The existing sink does the rest. Text mode stays a streaming engine and must not become slower.
- JSON with `jiter` (or a hand-written scanner if a measurement shows a clear gain): no DOM. Keys and scalar values are tested as spec section 7 defines (strings after unescape, numbers and literals as written). `-k`, `-V`, `-p`, `-t`, `-v`, `-c`, `-n`.
- Output rule: the original bytes of each selected member. If the member starts at the first non-blank position of its line and ends at the last non-blank position of a line (pretty-printed JSON; a trailing comma is allowed), print the complete source lines. If not (JSON on one line), print the member bytes and LF.
- JSON Lines: each line is one document, constant memory, a parse error in one line is reported with its line number and processing continues with the next line; the exit code is then 2.
- A top-level value that is not an object or array: a scalar match selects the whole value.
- Detection: `-f`, then extension, then a sniff of up to 16 KiB. Only JSON and JSON Lines are detected in this task; the sniff must leave Cisco configs, YAML, logs and prose as `text`. Stdin must be replayed after the sniff with no data loss.
- Parse errors as spec section 7.

## Constraints

- All existing conformance cases stay green. New cases under `tests/cases/json_*.case` for each rule, with pretty and one-line JSON, nested arrays, escapes, duplicate keys, deep nesting (10 000 levels must not overflow the stack), large numbers, empty input, and invalid input.
- A property test: each output byte range is a sub-slice of the input, ranges are in order and do not overlap.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; throughput on a JSON file of 200 MB or more and on a JSON Lines file is in the report, compared with `jq`; the work is committed on the worktree branch.

## Comments
