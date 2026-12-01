# Report: issue 01b, fixes and optimizations of the text core (worktree i01-opus)

Branch `i01-opus`, merged with `main` up to `d7adcfa` (no merge into `main`, no push). Commits of this task:

| Commit | Content |
|---|---|
| `81055c6` | Part A: all correctness items (O1 to O7, spec rulings, astra items, `forbid(unsafe_code)`), independent model test, cases of Sol and Neon |
| `ff0d961` | Parent levels `-pp`, `-pN`, `--parent=N` (addition from the coordinator) |
| `a750b2a`, `dadba6a`, `c34fc04` | Gate input generator `scripts/make-gate-inputs.py`, gate script `scripts/gates.py`, A/B script `scripts/ab.py` |
| `928ecfa` | B1: block skip under `-p`/`-t` |
| `a1cf094` | B2: no test below a selected section under `-p` (all levels) |
| `8c53731` | B3: 8-byte block record, no block copy under `-c`, unselected block output whole |
| `a49aad2`, `cb20673` | B5: number and mark in one write, `Sink::line`; 256 KiB output buffer |
| `598be48` | Default tab width 4 (addition from the coordinator) |
| `1d75982`, `590282e` | Merge of `main` (JSON engine), and a fix of the merged `Cargo.toml` |

## Checks

- `cargo test`: all pass. Text core: 26 unit tests (36 in the library with the JSON tests of `main`), 23 CLI tests (`tests/cli.rs`), 139 conformance cases in 8 files (`tests/cases/`), 2 model tests (`tests/model.rs`: 5 000 random rounds, and a fixed matrix of 9 inputs × 9 patterns × 4 selections × invert × `-n` × `-c` × 7 read sizes). JSON tests of `main` pass too.
- Model test in release mode, extra rounds: 3.6 million random rounds with 11 seeds over the course of the task, all pass.
- `cargo clippy --all-targets -- -D warnings`: clean. `cargo fmt --check`: clean.
- The new CLI tests were run against the old `main` build (`c3789f8`): 7 of them failed there (closed stderr, `(?R)`, `--line-buffered`, `is a directory`, count after a read error, second `-` after `--until`, usage errors), and pass now.

## Part A: correctness

| Item | What changed | Test |
|---|---|---|
| O1 `(?R)` | Patterns are parsed with the default flags of the `regex` crate. Only the line form of the pattern changes `^`, `$`, `\A`, `\z` to multi-line anchors (exact on one line content, and the buffer scan needs it). `\A`/`\z` now also use the scan. | `tests/cli.rs` `inline_flags_keep_the_meaning_of_the_regex_crate`; `matcher.rs` `agrees_with_the_regex_crate` (33 patterns × 8 buffers against `regex::bytes`) |
| O1 model | `tests/model.rs` now matches each line with `regex::bytes` (dev-dependency `regex`), with its own line split and indentation; the pattern set has inline flags (`(?R)`, `(?m)`, `(?mR)`, `(?s)`, `(?x)`, `(?U)`, `(?i)`), `\A`, `\z`, `\b`, `\B`, CR classes, empty matches; `-i` and `-F` are random. Neon's fixed chunk-size matrix is added. | The first run found the `(?R)^b$` difference |
| O2 | No `eprintln!`. Messages go through `report()`, which ignores a failed write to stderr. | `closed_stderr_does_not_abort` |
| O3 / G14 | Blank lines before the first block under `-p`/`-t` are dropped, or printed at once with `-v`; no record. | `text.rs` `blank_lines_before_the_first_block_are_not_held` |
| O4 / G5 | An input with a read error gets no count line. | `read_error_gives_no_count_line` |
| O6 | `--help=x` and `--version=x` are usage errors. | `usage_errors_exit_2`, `cli.rs` tests |
| O7 | `Matcher::with_target(patterns, opts, Target::Values)`: the crate meaning on a whole value (LF is data, `^`/`$` are value bounds), no scan. Unit tests only. | `matcher.rs` `value_mode_treats_lf_as_data` |
| Rulings | `(standard input)` (already), `--no-filename` without `FILE:` on counts (already), LF between two outputs (already), messages without the OS number and `is a directory`, `--tab-width` 1 to 255, `--line-buffered`, file names as original bytes on Unix, `-v -c` counts output lines (already; the Sol case changed to this ruling). | `tab_width_limits`, `line_buffered_output_comes_before_the_end_of_input`, `file_names_are_printed_as_bytes` (skips itself on APFS, which rejects names that are not UTF-8) |
| astra | A second `-` continues after the `--until` line of the first: one read buffer for all inputs, and `Text::process` keeps the unread rest of stdin. Exact tab stops for all widths 1 to 255. | `second_stdin_operand_continues_after_until`; `lines.rs` `indent_is_exact_for_all_tab_widths`; model with widths 100, 254, 255 |
| 9 | `#![forbid(unsafe_code)]` | — |
| Cases | `from_sol_edges.case` (14), `from_neon_edges.case` (31) added; one Sol case changed to the `-v -c` ruling; two Neon/own cases now pass `--tab-width 8` (see below). | — |

## Additions from the coordinator

- **Parent levels** (spec 3 and 4.3 of `806e4ae`): `Select::Parent(u8)`. Each `-p` adds 1, `-pN` and `--parent=N` add N; the sum must be 1 to 255. `lexopt` cannot split digits from a short option, so `split_parent_levels` rewrites `-p2`/`-vp3n` to `--parent=2` before parsing. It knows which short and long options take a value, so `-ep2`, `-e -p2`, `--regexp -p2` and the arguments after `--` stay unchanged. A separate word is never the level. The block engine selects stack position `depth - N` (the top if there are fewer ancestors); `-t` is the same code with N = infinity. Tests: `cli.rs` `parent_levels`, `parent_level_errors`; `tests/cases/text_parent_levels.case` (12 cases); model with random levels 1 to 4, 5 and 255.
- **Default tab width 4** (spec 3 of `d7adcfa`): default and help text changed. Neon's "tab stop" case and my "tab and eight spaces" case pass `--tab-width 8`; my "tab is eight columns" case is now "tab is four columns by default", and one more case checks the default stop. CLI test changed in the same way; parser test `default_tab_width_is_four`.

## Part B: performance

Power mode: the Mac switched to low power mode during part B (`pmset -g`: `powermode 1`). The table below gives ALL pairs measured again, both sides in one run, alternating A and B, 2 warm-up and 9 timed rounds, median GB/s, **low power mode**. The commit messages contain the first measurements: B1 to B3 in normal mode; for B5 the power state is not known (both sides in the same state).

| Step | Case | Input | Before GB/s | After GB/s | Ratio |
|---|---|---|---:|---:|---:|
| B1 | `-p 255\.255\.254` | cisco_1gb.cfg | 1.04 | 5.55 | 5.33x |
| B1 | `-t 255\.255\.254` | cisco_1gb.cfg | 1.07 | 5.45 | 5.09x |
| B1 | `-p activate` | cisco_1gb.cfg | 1.00 | 3.65 | 3.64x |
| B1 | `-t activate` | cisco_1gb.cfg | 1.05 | 3.62 | 3.44x |
| B2 | `-p NEEDLE_AT_START` | huge_block_500mb.cfg | 0.62 | 0.70 | 1.14x |
| B2 | `-p neighbor` | cisco_1gb.cfg | 2.77 | 2.96 | 1.07x |
| B2 | `-p -c neighbor` | cisco_1gb.cfg | 2.66 | 3.00 | 1.13x |
| B2 | `-pp activate` | cisco_1gb.cfg | 3.35 | 3.33 | 1.00x |
| B3 | `-t NEEDLE_AT_END` | huge_block_500mb.cfg | 0.45 | 0.51 | 1.14x |
| B3 | `-p NEEDLE_AT_END` | huge_block_500mb.cfg | 0.50 | 0.57 | 1.13x |
| B3 | `-p -c NEEDLE_AT_END` | huge_block_500mb.cfg | 0.50 | 0.64 | 1.28x |
| B3 | `-v -p activate` | cisco_1gb.cfg | 0.84 | 0.94 | 1.12x |
| B3 | `-p neighbor` | cisco_1gb.cfg | 3.13 | 3.07 | 0.98x |
| B5 one write | `-n ^interface` | cisco_1gb.cfg | 0.42 | 0.49 | 1.17x |
| B5 one write | `-n ^interface` | all_match.cfg | 0.45 | 0.52 | 1.15x |
| B5 one write | `-n -t activate` | cisco_1gb.cfg | 2.35 | 2.54 | 1.08x |
| B5 256 KiB buffer | `^interface` | cisco_1gb.cfg | 0.86 | 0.88 | 1.02x |
| B5 256 KiB buffer | `^interface` | all_match.cfg | 0.77 | 0.74 | 0.97x |
| B5 256 KiB buffer | `-v ^interface` | cisco_1gb.cfg | 0.82 | 0.81 | 0.99x |

B4 (one read buffer for all inputs, low power mode): `sect -c 'description x1'` on 5 000 small files, 40 alternating runs: median 151.8 ms with a new zeroed 256 KiB buffer per input, 141.0 ms with one buffer (-7 %). In normal mode the same pair gave 91.0 ms and 87.6 ms (-4 %). The change itself is in the part A commit `81055c6`, because the second `-` operand needs the shared buffer; the "before" binary is the same code with one line changed back.

Memory (independent of the power mode), `huge_block_500mb.cfg` (500 MB, 16.1 M lines in one block):

| Case | Before B3 | After B3 |
|---|---:|---:|
| peak RSS `-t NEEDLE_AT_END \| wc -c` | 1242 MiB | 636 MiB |
| peak RSS `-p -c NEEDLE_AT_END` | 986 MiB | 157 MiB |

What each step does:

1. **B1 block skip.** Without `-v`, a block without a selection gives no output. When the current block has no selection, the engine takes the next match from the cached chunk search (`LineSearch::find`, which also works on CRLF), goes back with `memrchr` to the last column-0 non-blank line before it (such a line always starts a block, and all earlier blocks end there), and drops all lines before it without records. One attempt for each match keeps the cost linear, also in a 500 MB block.
2. **B2.** The block engine keeps the smallest stack position of a selected open section. A match whose target is at or below that position changes neither the output nor the count, so the line is not tested (except with `-n`). This is the old `-t` rule, generalized to all levels. A first version cost 2 to 4 % on sparse cases; the final version updates the position only when a section closes, and is neutral there.
3. **B3.** Block record of 8 bytes (u32 indentation with a blank marker, one flag byte) in place of 40: no byte offset and no section-end index. The output pass finds the union with the indentation of the outermost open selected section, and finds line ends only where the output decision changes. A block printed as one run needs no line search. Under `-c` (sections) the block bytes are not kept. A block without a selection is dropped at once, or written whole under `-v` (it has no matched line).
4. **B4.** See above.
5. **B5.** Number and mark formatted into one stack buffer and written with one `write_all`; `Sink::line` writes exactly one line without the general loop of `Sink::lines`. Output buffer 256 KiB: +5 % in the first (possibly normal-mode) measurement, neutral (0.97x to 1.02x) in low power mode; kept, because it costs nothing.

## M1 gates (section 9 of the performance review)

Inputs: `python3 scripts/make-gate-inputs.py /tmp/sect-gates` (the review deleted its inputs; the generator follows its description, and the output volumes match within a few percent: `interface` 808 MB (review 826), no-literal regex 148 MB (143), `-p 255\.255\.254` 856 KB (851), all-match 8.46 M lines (8.2 M)). Command: `python3 scripts/gates.py /tmp/sect-gates`. Median of 7 runs (start-up 30), output to `/dev/null` unless stated.

### Final state, low power mode (binary of `c34fc04`)

The absolute floors are not valid in low power mode. Gates with an `rg` ratio are decided on the ratio, measured in the same run.

| Gate | Input | Target | Measured | Status |
|---|---|---|---|---|
| Start-up (`--version`) | none | <= 5.0 ms and <= rg | 8.94 ms (rg 13.00 ms) | Pass (rg ratio only; floor not valid in low power mode) |
| Start-up (empty stdin, regex) | /dev/null | <= 6.0 ms | 7.83 ms | not valid in low power mode |
| Sparse literal `router bgp 65042` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 5.29 GB/s (1.21x rg 4.36) | Pass (rg ratio only; floor not valid in low power mode) |
| Anchored sparse `^router bgp 65042$` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 4.76 GB/s (1.23x rg 3.88) | Pass (rg ratio only; floor not valid in low power mode) |
| Dense `^interface` (Cisco) | cisco_1gb.cfg | >= 1.8 GB/s | 0.79 GB/s | not valid in low power mode |
| Dense `^interface` (all-match) | all_match.cfg | >= 1.5 GB/s | 0.80 GB/s | not valid in low power mode |
| No-literal regex | cisco_1gb.cfg | >= 2.2 GB/s and >= 0.9x rg | 1.11 GB/s (1.01x rg 1.11) | Pass (rg ratio only; floor not valid in low power mode) |
| Zero-literal anchored regex | cisco_1gb.cfg | >= 1.8 GB/s and >= 0.9x rg | 1.07 GB/s (1.35x rg 0.80) | Pass (rg ratio only; floor not valid in low power mode) |
| `-i` sparse | cisco_1gb.cfg | >= 4.5 GB/s and >= 1.0x rg | 2.62 GB/s (1.17x rg 2.23) | Pass (rg ratio only; floor not valid in low power mode) |
| `-p` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 5.35 GB/s | not valid in low power mode |
| `-t` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 5.71 GB/s | not valid in low power mode |
| `-p` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 3.44 GB/s | not valid in low power mode |
| `-t` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 3.84 GB/s | not valid in low power mode |
| `-p` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 0.47 GB/s | not valid in low power mode |
| `-t` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 0.48 GB/s | not valid in low power mode |
| `-t` 500 MB single block | huge_block_500mb.cfg | >= 1.2 GB/s | 0.60 GB/s | not valid in low power mode |
| `--include` only | cisco_1gb.cfg | >= 8.0 GB/s | 4.77 GB/s | not valid in low power mode |
| Range `--begin` + `--until` | cisco_1gb.cfg | >= 10.0 GB/s | 7.38 GB/s | not valid in low power mode |
| CRLF sparse regex | cisco_250mb_crlf.cfg | >= 6.0 GB/s and >= 0.85x rg | 4.30 GB/s (1.05x rg 4.11) | Pass (rg ratio only; floor not valid in low power mode) |
| Cross-line regex `interface[^Z]*65042` | cross_line_5mb.cfg | >= 0.5 GB/s | 0.27 GB/s | not valid in low power mode |
| Streaming RSS (default, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.27 MiB (50 MB: 3.27) | Pass |
| Streaming RSS (-v, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.27 MiB (50 MB: 3.28) | Pass |
| Worst-case `-t` RSS (single block piped to wc) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 636 MiB | Pass |
| Worst-case `-p -c` RSS (single block) | huge_block_500mb.cfg | <= 956 MiB | 157 MiB | Pass |

### Before part B, normal power mode (binary of `ff0d961`, same inputs)

| Gate | Input | Target | Measured | Status |
|---|---|---|---|---|
| Start-up (`--version`) | none | <= 5.0 ms and <= rg | 2.96 ms (rg 3.73 ms) | Pass |
| Start-up (empty stdin, regex) | /dev/null | <= 6.0 ms | 3.10 ms | Pass |
| Sparse literal `router bgp 65042` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 11.48 GB/s (1.20x rg 9.58) | Pass |
| Anchored sparse `^router bgp 65042$` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 10.19 GB/s (1.05x rg 9.74) | Pass |
| Dense `^interface` (Cisco) | cisco_1gb.cfg | >= 1.8 GB/s | 1.77 GB/s | **Fail** |
| Dense `^interface` (all-match) | all_match.cfg | >= 1.5 GB/s | 1.60 GB/s | Pass |
| No-literal regex | cisco_1gb.cfg | >= 2.2 GB/s and >= 0.9x rg | 2.39 GB/s (1.07x rg 2.24) | Pass |
| Zero-literal anchored regex | cisco_1gb.cfg | >= 1.8 GB/s and >= 0.9x rg | 2.18 GB/s (1.19x rg 1.84) | Pass |
| `-i` sparse | cisco_1gb.cfg | >= 4.5 GB/s and >= 1.0x rg | 5.40 GB/s (1.09x rg 4.94) | Pass |
| `-p` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 2.06 GB/s | **Fail** |
| `-t` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 1.87 GB/s | **Fail** |
| `-p` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 1.94 GB/s | **Fail** |
| `-t` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 1.79 GB/s | **Fail** |
| `-p` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 0.99 GB/s | **Fail** |
| `-t` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 0.98 GB/s | **Fail** |
| `-t` 500 MB single block | huge_block_500mb.cfg | >= 1.2 GB/s | 1.20 GB/s | Pass |
| `--include` only | cisco_1gb.cfg | >= 8.0 GB/s | 9.39 GB/s | Pass |
| Range `--begin` + `--until` | cisco_1gb.cfg | >= 10.0 GB/s | 15.35 GB/s | Pass |
| CRLF sparse regex | cisco_250mb_crlf.cfg | >= 6.0 GB/s and >= 0.85x rg | 9.28 GB/s (1.23x rg 7.55) | Pass |
| Cross-line regex `interface[^Z]*65042` | cross_line_5mb.cfg | >= 0.5 GB/s | 0.94 GB/s | Pass |
| Streaming RSS (default, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.17 MiB (50 MB: 3.17) | Pass |
| Streaming RSS (-v, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.20 MiB (50 MB: 3.19) | Pass |
| Worst-case `-t` RSS (single block piped to wc) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 1242 MiB | **Fail** |
| Worst-case `-p -c` RSS (single block) | huge_block_500mb.cfg | <= 956 MiB | 986 MiB | **Fail** |

In normal mode before part B, the failing gates were the `-p`/`-t` multi-block cases (2.06 and 1.87 GB/s), the single-block `| wc -c` cases, both worst-case RSS gates, and dense `^interface` on the Cisco file (1.77 against 1.8). The B1 to B3 measurements in normal mode (commit messages) put `-p`/`-t` sparse at 11.8 and 12.2 GB/s (gate 6.0) and both RSS gates at 637 and 157 MiB (limit 956). A normal-mode run of the final gates was not possible after the switch to low power mode.

## Items not done, and why

- **Section 8, item 3 (prefix fast path; no `memrchr` when the match starts at the search start):** when the match starts at `at`, `memrchr` already gets an empty slice, so that part costs nothing. The hand-made `^prefix` compare was not done: the meta regex already has a literal prefilter, and I did not want a second matcher path that can change results (spec: a fast path must never change a result).
- **Section 8, item 4 (indentation fast path):** not done. `indent()` already stops at the first byte that is not a space or tab; a shortcut for column 0 still needs the blank test.
- **Absolute M1 gates in final form:** measured only in low power mode; not valid there (see above).
- **Dense `^interface` gate (1.8 GB/s, Cisco):** 1.77 GB/s before part B in normal mode; no normal-mode number after B5. Not tuned on low-power numbers, as asked.
- **Windows build:** not checked; the target is not installed. The new code uses `cfg(unix)` for file names as bytes, with a lossy fallback.
- **Ideas from the reviews that are not in the task list:** streaming a `-t` block once its top is selected; Sol's oracle in a second language (the model test is now independent of the production matcher instead).

## Choices where the spec text was not exact

1. `-p` levels add: `-p -p` is 2, `-p2 -p` is 3, `--parent=2` is 2. The sum must be at most 255 (a usage error otherwise).
2. Digits after a short `p` are the level only where `p` is an option letter: in `-ep2` and `-fp2` the rest is the option value.
3. `--line-buffered` flushes after each write of output lines (one line, or one run of lines from one chunk), which shows each line as soon as its chunk is read.
4. A read error on stdin from a directory gives `sect: (standard input): is a directory`.
