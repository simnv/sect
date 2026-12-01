# 01b: Fixes and optimizations of the selected text core

Status: ready-for-agent
Milestone: M1
Blocked by: 01
Owner: Opus high (author of the selected core)

## Context

The competition for issue 01 is decided: the Opus implementation is selected and is merged to `main`. Three reviews are in `.scratch/section-cli/reports/`: `01-review-fable.md`, `01-review-astra.md`, `01-review-perf-neon.md`. The spec has new rulings from the reviews: read the diff of `.scratch/section-cli/spec.md` against commit `9cf79c5` (sections 3, 4.3, 4.5, 5).

## Part A: correctness (do first, each with a failing test before the fix)

1. O1: the `(?R)` flag result differs from the `regex` crate (`printf 'b\r\r\n' | sect '(?R)b$'`, `printf 'a\rb\n' | sect '(?R)^b'`). The spec rule is now explicit: a fast path must never change a result. Fix it, and make the model test independent of the production matcher: its reference must match each line with the plain `regex` crate (as a dev-dependency), with a pattern generator that includes inline flags, `\A`, `\z`, `\b`, classes that can match CR, and empty-match patterns.
2. O2: no `eprintln!`; a failed write to stderr is ignored. No abort when stderr is a closed pipe.
3. O3 / G14: blank lines before the first block under `-p`/`-t` are not held.
4. O4 / G5: no count line for an input with a read error.
5. O6: `--help=x` and `--version=x` are usage errors.
6. O7: give the matcher a second compile mode for a plain value (no line rules: `^`/`$` are the start and end of the value, LF is ordinary data). Issue 05 uses it for JSON values. Unit tests only; no CLI use yet.
7. The new spec rulings: stdin label `(standard input)` (already so), `--no-filename` removes the `FILE:` prefix of counts, one LF between the outputs of two inputs when the first ends without LF, error text without the OS error number and `is a directory` in lower case, `--tab-width` 1 to 255, `--line-buffered`, file names printed as original bytes on Unix (see Sol: `i01-sol/src/lib.rs:71-76`, `src/sink.rs:26-35`), `-v -c` counts output lines (already so).
8. astra's two findings that Fable did not list: `printf 'x\ny\n' | sect --until=x - -` must print both lines (a second `-` operand continues where the first stopped; do not discard the rest of the chunk that was read), and exact column order for all accepted tab widths.
9. Add `#![forbid(unsafe_code)]`.

## Part B: performance (after part A, each change in its own commit with before and after numbers)

From `01-review-perf-neon.md` section 8, in this order:

1. Block skip under `-p`/`-t` without `-v`: when the next match is after the end of the current block, drop the block without line records (see Neon: `i01-neon/src/text.rs:474-568`; use the cached `LineSearch::find`). Target: 6 GB/s or more on the sparse multi-block case.
2. Under `-p`, do not test a line when an ancestor is already selected (as `-t` does now).
3. Smaller block record (16 or 24 bytes), and no copy of block bytes under `-c`.
4. One read buffer for all inputs (important for `-r` on many small files).
5. Number and separator of `-n` in one write; the other small items of section 8 if they measure well.

Keep the benchmark scripts in `scripts/` working and extend them so that they print the table of section 9 of the performance review (the M1 gates) with pass or fail.

## Constraints

- All conformance cases, CLI tests and the model test stay green. Take the useful test cases of the two other candidates: `i01-sol/tests/cases/text_edges.case`, `i01-neon/tests/cases/text_edge_cases.case` and the chunk-size matrix of Neon (`i01-neon/src/text.rs:1015`). Where a case contradicts the new spec rulings, change the case to the ruling.
- No `unsafe`. No new dependency except `regex` as a dev-dependency.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; the gates table is in the report with numbers; the work is committed on your branch (rebased on `main` first). Do not merge.

## Comments
