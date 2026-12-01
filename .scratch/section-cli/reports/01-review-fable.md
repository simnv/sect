# Review of issue 01 (text-mode core): Opus, Neon, Sol

Reviewer: fable. Date: 2026-12-02. Commits: Opus `573cf3c`, Neon `773fd5f`, Sol `e9b4bd2`.
Paths in this report are relative to each worktree (`i01-opus`, `i01-neon`, `i01-sol`). `sect` in a command means `target/release/sect` of the named candidate.

## 1. Verdict

**Recommended: Opus. Ranking: 1. Opus, 2. Sol, 3. Neon.**

Opus has no blocker and no major defect. The three main reasons:

1. **Best base for the next issues.** The sink takes runs of complete lines (`Sink::lines(bytes, first, matched)`, `src/sink.rs:132`) and does the filters, numbers, headers and count itself. It does not depend on `Config`. A format engine that gives byte ranges can call it almost unchanged. The engine keeps the held output on a read error (`src/text.rs:72-76`), which issue 03 needs for an incomplete UTF-16 unit.
2. **Best hot path.** One regex search over the whole chunk when no section is open, output in large runs, no copy of a `-p`/`-t` block that is inside one chunk, CRLF input stays on the fast path. Neon has a part of this design. Sol has none of it.
3. **Best evidence of correctness.** A model test with a reader that returns random small reads (`tests/model.rs`), 81 conformance cases, unit tests for the matcher. My probes found only small defects, and each has a short fix.

Sol is second: it is small (800 lines), clear and correct, but it tests each line separately and its sink depends on `Config`. Neon is third: it has a quadratic scan on long lines from a pipe, fast paths that stop for CRLF input and for patterns with `(?`, and the most complex engine (`process_chunk`, 250 lines).

Defect count: Opus 0 blocker, 0 major, 7 minor. Neon 0 blocker, 2 major, 10 minor. Sol 0 blocker, 1 major, 8 minor.

## 2. What I did

- Read all of `src/` and the test files of each candidate.
- Hand probes on files, errors, `-c`, `-`, CRLF, no final LF, invalid UTF-8, option forms, closed pipes, empty input, `--tab-width`, empty-match patterns, `--begin`/`--until`. All three agree, except the points in sections 3 and 5.
- A targeted differential: 41 unusual patterns (`(?-m)`, `\A`, `\z`, `(?s)`, `\r$`, `(?R)`, `\b`, `a\nb`, `(?x)`, empty-match patterns) × 14 option sets × 6 stage forms on 4 files (LF, CRLF, mixed, 500 kB each, which crosses the chunk size). 13 776 runs. 88 differences, all from one pattern, `(?R)b$` (defect O1). The `-v -c` difference is not counted.
- A chunk-boundary test: 23 option sets × 3 files × 3 candidates, file input against the same bytes written to stdin in random pieces of 1 to 7, 300 and 70 000 bytes. 621 runs, 0 differences. No candidate has a chunk-boundary defect that I could find.
- A 100 MB line: time and peak memory. A 1 GB block under `-p`: by reasoning.
- No Windows target is installed, so I did not run `cargo check --target`. I searched for platform-specific code instead.

## 3. Defects

### Opus

| # | Severity | Place | Evidence |
|---|---|---|---|
| O1 | minor | `src/matcher.rs:68-72` | All patterns are parsed with `multi_line(true)`. This changes the meaning of the `R` flag. `printf 'b\r\r\n' \| sect '(?R)b$'` prints the line; Neon, Sol and the `regex` crate do not match (`$` without `m` is the end of the text). Fix: parse without `multi_line` for the per-line regex, and change `Look::Start`/`Look::End` to the LF forms only in the scan regex. |
| O2 | minor | `src/lib.rs:40,53,84,153,191` | `eprintln!` panics when stderr is a closed pipe, and the profile has `panic = "abort"`. `(sleep 0.2; sect a m1 m2 m3 2>&1 >/dev/null) \| (exec true)` gives exit code 134. Neon and Sol give 2. Fix: `let _ = writeln!(io::stderr().lock(), ...)`. |
| O3 | minor | `src/text.rs:462-480` | `-p`/`-t` hold blank lines that come before the first block: one 40-byte record for each line. `yes '' \| head -20000000 \| sect -p x` uses 771 MB (Neon and Sol: 3 MB). Spec 4.7 permits only the current top-level block. Fix: output or drop blank lines while no block is open. |
| O4 | minor | `src/lib.rs:150-164` | After a read error, `end_file` still prints a count. `sect -c a < DIR` prints `0` and the error. Neon and Sol print only the error. The Opus report (point 8) says that a failed input gets no count line. |
| O5 | minor | `src/text.rs:62` | Each input gets a new 256 KiB buffer that is set to zero. With `-r` on many small files this is a cost for each file. |
| O6 | minor | `src/cli.rs:151-152` | `sect --help=1` and `--version=1` are accepted. Sol gives a usage error. |
| O7 | minor (design) | `src/matcher.rs:68-83`, `219-246` | The matcher is specific to lines: `^`/`$` are multi-line and LF is removed from all classes and literals. Issue 05 tests JSON values after unescape, and a value can contain LF. `is_match` on such a value gives wrong results (`^` matches after an inner LF, `a\nb` never matches). Issue 05 must add a second compile mode for values. |

Not counted as a defect: the direct use of `regex-automata` and `regex-syntax` in place of the `regex` crate (see gap G10), and the label `(standard input)` (gap G2).

### Neon

| # | Severity | Place | Evidence |
|---|---|---|---|
| N1 | major | `src/text.rs:82` | After each read, `memrchr` scans the whole valid buffer, not only the new bytes. A long line from a pipe is scanned again for each 64 KiB read: quadratic time. `cat long2.txt \| sect 'x$'` (100 MB line): 1.27 s. Opus 0.09 s, Sol 0.06 s. From a file the time is normal (0.08 s), because one read fills the buffer. |
| N2 | major (design) | `src/matcher.rs:167-170`, `182-188` | The chunk search stops for each chunk that contains a CR and for each pattern that contains `(?` (a text test, not a syntax test). All CRLF input and all patterns such as `(?:a\|b)` or `(?i)x` use the per-line path. The `--cisco` translation of issue 03 makes `(?:^\|$\|[ ,{}()])`, so each Cisco pattern loses the fast path. |
| N3 | minor | `src/text.rs:41-42` | Integer overflow in the indentation. `printf '\t a\n b\nc\n' \| sect --tab-width 18446744073709551615 a` prints ` b` as a part of the section (the column wraps to 0). Opus and Sol print only the first line. A debug build panics. |
| N4 | minor | `src/lib.rs:122-130`, `145-153`; `src/text.rs:50-55` | `run_reader` returns one `io::Error` for input and output. An output error is reported for the input file and the loop continues. `(trap '' XFSZ; ulimit -f 8; sect '' big.txt f1 > out)` prints `sect: big.txt: File too large (os error 27)` and then `sect: write error: ...`. Opus and Sol print one write error and stop. |
| N5 | minor | `src/text.rs:78`; `src/lib.rs:123-129` | A read error returns before `proc.finish`. Under `-p`/`-t` the held block is lost. Issue 03 needs "output of the valid part, then the error". |
| N6 | minor | `src/text.rs:121-137` | Each pending blank line has a 16-byte record in addition to its bytes. `(printf 'x\n'; yes '' \| head -20000000) \| sect x` uses 141 MB. Opus 24 MB, Sol 23 MB. |
| N7 | minor | `src/text.rs:641`, `654`, `195` | Lines of a selected section go to the sink one at a time (no run). Each line of a `-p`/`-t` block is copied to the block buffer. `-p y` on the 100 MB line: 228 MB (Opus 133 MB). |
| N8 | minor | `src/text.rs:347-596`; `src/lib.rs:49-84`, `116-158` | `process_chunk` is one function of 250 lines with three fast paths and four copies of the "feed lines" loop. `run_config` has five copies of the compile-and-report block, and the stdin and file arms are copies of each other. |
| N9 | minor | `src/sink.rs:67-82`, `107-155` | The sink seam leaks. The engine must ask `can_bulk_emit`, `needs_match_flag` and `counts_sections_only`, must split the lines, and must give `raw` and `content` for each line. A format engine must repeat this logic. |
| N10 | minor | `src/sink.rs:48`; `src/lib.rs:161` | No flush before the end of the run or a full 256 KiB buffer. `tail -f log \| sect x` on a terminal shows nothing for a long time. |
| N11 | minor | `src/config.rs:158` | `--help=1` is accepted. |
| N12 | minor | `tests/` | No test puts chunk ends at random places, although the engine has the most chunk state of the three. The model test of Opus is the correct tool for this. |

### Sol

| # | Severity | Place | Evidence |
|---|---|---|---|
| S1 | major (design) | `src/text.rs:55-89`, `170`, `295` | Each line is cut and given to the matcher separately. There is no search over the buffer, so sparse matches do not make the run faster. The reports of the candidates give about 1.6 GB/s for Sol and about 6 GB/s for Opus on a sparse pattern (the speed reviewer has the exact numbers). To add a buffer search, the `range` closure design must change. |
| S2 | minor | `src/sink.rs:38-62`, `87`, `112` | The sink holds `&Config` and `&Matchers` and decides the header with `config.files.len() > 1` inside `line()`. `-r` with one directory operand needs headers, so this must change for issue 02. |
| S3 | minor | `src/lib.rs:65`, `95` | No flush before the end of the run or a full 128 KiB buffer (same as N10). |
| S4 | minor | `src/text.rs:302-303` | A read error returns with `?` before `block.emit`. The held `-p`/`-t` block is lost (same as N5). |
| S5 | minor | `src/lib.rs:53-62` | Windows: `File::open` on a directory fails with "Access is denied" before the `is_dir` test. The message is then not "is a directory". Neon tests `path.is_dir()` after a failed open (`src/lib.rs:174-186`); Opus tests before the open. |
| S6 | minor | `src/matcher.rs:44-70`, `100-104` | The literal fast path decides regex meaning by hand, and `_` is in its permitted set (line 60), so `--cisco` must go around it. Two or more patterns compile to a `RegexSet`, which gives no match positions; color needs positions. |
| S7 | minor | `tests/`, `src/lib.rs:3-6` | No unit test. All modules are private, so no test can call the engine directly. The random oracle of the report is `target/i01-oracle.py`, outside git. 53 cases and 11 CLI tests are the complete in-tree evidence. |
| S8 | minor | `src/text.rs:93-103`; `src/sink.rs:95` | 128-bit arithmetic for the indentation of each line, and `write!` with the format machinery for each line number. Both are in the hot loop. |
| S9 | minor | `src/text.rs:218-221` | Each line of a `-p`/`-t` block is copied to the block buffer (`-p y` on the 100 MB line: 195 MB). |

## 4. Behavior that differs between candidates

| Command | Opus | Neon | Sol | Note |
|---|---|---|---|---|
| `sect -n '(?R)b$'` on `b\r\r\n` | match | no match | no match | O1 |
| `sect a f1 - < f1` (header for stdin) | `==> (standard input) <==` | `==> - <==` | `==> - <==` | G2 |
| `sect -c --no-filename a f1 f2` | `1`, `1` | `1`, `1` | `f1:1`, `f2:1` | G3 |
| `sect --no-filename a nolf f1` (`nolf` has no final LF) | adds LF between the files | joins ` b` and `a` into ` ba` | joins | G4 |
| `sect -c a < DIR` | error and `0` | error | error | O4 |
| `sect --help=1` | help, exit 0 | help, exit 0 | usage error, exit 2 | O6, N11 |
| `--tab-width 18446744073709551615` on `\t a`, ` b` | 1 line | 2 lines | 1 line | N3 |
| stderr is a closed pipe | abort, exit 134 | exit 2 | exit 2 | O2 |
| stdout write error (not a closed pipe) | `sect: write error: File too large` | names the input file, continues | `sect: stdout: File too large (os error 27)` | N4 |
| error text | `No such file or directory`, `Is a directory` | with ` (os error 2)`, `is a directory` | same as Neon | G6 |
| usage error | adds `Try 'sect --help' ...` | message only | message only | cosmetic |

Same in all three (and correct against the spec): headers only for files with a selection, one empty line between files, exit code 2 with a missing file or a directory and the other operands processed, CRLF kept and not seen by `$`, a lone CR stays in the content, last line without LF, invalid UTF-8 copied unchanged and matched with `(?-u)`, `-vp`, `--opt=value`, `--`, unknown option, missing value, `-c=1`, closed output pipe (exit 0, no message, also with an endless stdin), empty input (exit 1, `-c` prints `0`), `--tab-width 0`/`-1`/`4.0`/empty (usage error), patterns that match the empty string (all non-blank lines match, blank lines never), `--begin` and `--until` on the same line (`--until` is searched after the `--begin` line).

## 5. Memory and long lines

100 MB line without LF in the middle of the input (`long2.txt`), peak RSS and time:

| Run | Opus | Neon | Sol |
|---|---|---|---|
| `sect 'x$' long.txt` | 133 MB, 0.08 s | 133 MB, 0.08 s | 100 MB, 0.04 s |
| `sect -p y long2.txt` | 133 MB, 0.04 s | 228 MB, 0.07 s | 195 MB, 0.05 s |
| `cat long2.txt \| sect 'x$'` | 133 MB, 0.09 s | 133 MB, **1.27 s** | 100 MB, 0.06 s |

All three hold the complete line, which is necessary to match it. Opus and Neon double the buffer (128 MiB for 100 MB); Sol grows a `Vec` to the line length.

1 GB block under `-p` (reasoning, not run). All three hold the block bytes plus one record for each line: Opus 40 bytes for each line (`BlockLine`, `src/text.rs:402-412`), Neon 56 bytes (`src/text.rs:158-166`), Sol 48 bytes for each non-blank line (`Header`, `src/text.rs:192-199`). With lines of 40 bytes, the records are as large as the block: about 2.0 GB (Opus), 2.4 GB (Neon), 2.2 GB (Sol), and more for a short time when a `Vec` grows. This agrees with spec 4.7, but the record is too large in all three. Sol does not copy the block bytes under `-c` (`src/text.rs:218-221`). No candidate starts to output a `-t` block when its top line is already selected.

## 6. Code quality

| Subject | Opus | Neon | Sol |
|---|---|---|---|
| `src/` lines (with unit tests) | 1763 | 2179 | 810 |
| Seams of the issue | All four. `Config` is plain; `Matcher` hides the engine; `text::process(opts, reader, sink)`; `Sink` is generic and does not know `Config`. | All four, but the sink seam leaks (N9). | Present, but the sink holds `Config` and `Matchers` (S2), and all modules are private. |
| Clarity | Good. Module and function comments give the invariants. `matcher.rs` (HIR changes) and `Stream::chunk` need care. | Low in `text.rs` (N8). | High. The shortest and simplest code. |
| Error handling | Input and output errors are separate types (`text::Error`). O2 is the one weak point. | One `io::Error` for both (N4). | Separate types. |
| Tests | 16 unit, 16 CLI, 81 cases, model test with random read sizes. | 13 unit, 10 CLI, 4 case files. No boundary test. | 0 unit, 11 CLI, 53 cases. |
| Dependencies | `lexopt`, `memchr`, `regex-automata`, `regex-syntax` (6 packages in the lock file). | `lexopt`, `memchr`, `regex` (7 packages). | Same as Neon. |
| Windows | No platform-specific code. | No platform-specific code. | `cfg(unix)` for the label bytes, with a fallback. S5. |
| `unsafe` | None. | None; `#![forbid(unsafe_code)]`. | None. |
| Panic on user input | O2 only. Three `expect` calls on internal invariants (`src/text.rs:130`, `286`; `src/cli.rs:161`), which I could not trigger. Indentation saturates. | N3 wraps in release, panics in debug. Two `expect` calls on invariants. | None found. |

## 7. Fitness for the next issues

**(a) Color and `-r` (issue 02).**
- Opus: easy. Headers are a sink option (`SinkOptions::headers`), separate from the number of operands. `start_file`/`end_file` fit a file walk. For color, the engine already has an "exact marks" mode for `-n` (`Sink::line_numbers`, `src/sink.rs:117`); color uses the same switch, so the plain path stays on runs. The matcher is one regex, so match positions are available. `-l` needs a "stop this input" signal from the sink; `Range::chunk` already has a `done` result.
- Neon: medium. The header rule is `multiple_files` (rename it). `needs_match_flag` is the color switch. `RegexSet` gives no positions for two or more patterns.
- Sol: medium. The header rule and the count label use `config.files.len()` (S2). `RegexSet` and four literal variants need a position API (S6).

**(b) UTF-16 and `--cisco` (issue 03).**
- All three take a reader, so a decoding reader in front of the engine works, and the byte path does not change.
- Opus outputs the held lines before it reports a read error. Neon and Sol lose a held block (N5, S4).
- `--cisco` is a text change of the pattern before compilation in all three. In Opus the `$` of the translation selects the CR-aware scan, which exists. In Neon the translation stops the fast path (N2). In Sol the literal path must be skipped (S6).

**(c) A structured engine that gives byte ranges (issue 05).**
- Opus: the nearest fit. `Sink::lines` takes a byte run and a first line number; `Sink::section` counts members. Additions: a call for a member that is a part of a line ("bytes and LF"), and a match mark for each range. Risk: O7 (value matching).
- Neon: the format engine must split ranges into lines and must select between `emit_line` and `emit_raw_chunk` (N9).
- Sol: `FileSink::line(number, raw, matched)` is simple, but each range must be split into lines by the caller, and the sink is tied to `Config`.
- The sniff of issue 05 and the binary test of issue 02 need the first bytes before the engine starts. Sol has `BufRead` (peek is possible); Opus and Neon need a small reader that gives the sniffed bytes again. This is easy in all three.

## 8. Hot path design

| Subject | Opus | Neon | Sol |
|---|---|---|---|
| How matches are found | One search over the rest of the chunk when no section is open (`src/text.rs:271-283`, `src/matcher.rs:191-212`). Inside a section: `memchr` and indentation for each line, no regex (without `-n`). | Chunk search only for the default mode without `--until`, only with LF-only chunks and patterns without `(?` (N2). Other cases: per line. | Per line always. Fast compare for plain literals with `^`/`$` (`src/matcher.rs:44-70`). |
| Double scans | `memrchr` on the new bytes only. With `-n`, `count_lf` on skipped parts. With `--until`, one more search over the chunk. A CR test (`memchr`) for each chunk only if the pattern has `$`. | `memrchr` on the whole buffer (N1). A CR test for each chunk. Each candidate line is matched a second time. | None of note. `body()` is computed 2 or 3 times for a line. |
| Allocation per line | None. | None in the default mode. A `(u64, usize)` record for each pending blank line. | None. |
| Output | Runs of lines, one `write_all` for each run. `--exclude` keeps the run path (`src/sink.rs:138-153`). | Runs only for `-v` and "no pattern". Selected lines one at a time. Any line filter stops the run path. | One `sink.line` call for each line, with the header and filter tests in it. |
| `-p`/`-t` block | No copy when the block is inside one chunk; one copy of the open tail for each chunk. With `-t`, no more matching after the top is selected. | Copy of each line. Skips unselected blocks with the chunk search (`src/text.rs:474-568`). Skips matching below a selected ancestor. | Copy of each line (not under `-c`). Matches each line. |
| Long lines | Buffer doubles; only new bytes are scanned. | Buffer doubles; quadratic scan from a pipe (N1). | Partial line in a reused `Vec`. |
| Buffers | 256 KiB read (new for each input, O5), 128 KiB write, flush for each chunk on a terminal. | 256 KiB read, reused for all inputs; 256 KiB write. | 128 KiB read and write. |

## 9. Ideas that the winner (Opus) should take

From Sol:
- `src/args.rs:88-104`: reject a value on `--help` and `--version` (O6).
- `src/lib.rs:71-76` and `src/sink.rs:26-35`: keep the file label as bytes on Unix, so a file name that is not valid UTF-8 is printed exactly. Opus and Neon print a lossy name.
- `src/text.rs:218-221`: with `-c`, do not copy the block bytes under `-p`/`-t`.
- `src/text.rs:272-280`: do not hold blank lines when no block is open (the fix for O3).
- `src/lib.rs:49`: `let _ = writeln!(io::stderr().lock(), ...)` in place of `eprintln!` (the fix for O2; Neon does the same, `src/lib.rs:24`).
- `target/i01-oracle.py`: an oracle in a second language. Put it in the repository as an optional check.

From Neon:
- `src/lib.rs:113` and `src/text.rs:50-58`: one read buffer for all inputs (the fix for O5; important for `-r`).
- `src/lib.rs:3`: `#![forbid(unsafe_code)]`.
- `src/text.rs:731-741`: under `-p`, do not test a line when an ancestor is already selected. Opus does this only for `-t` (`src/text.rs:471`).
- `src/text.rs:474-568`: under `-p`/`-t` without `-v`, skip blocks before the next match and make no line records for them. Opus has the cached next-match offset (`LineSearch::find`) and can do this with less code: if the next match is after the end of the block, drop the block.
- `src/sink.rs:203-216`: number and separator in one `write_all` (Opus uses two, `src/sink.rs:247-248`).
- `src/lib.rs:180-192`: the text `is a directory` (lower case), which is the form in issue 02.

For all (not in a candidate): a smaller block record (32-bit indentation, flags in one byte, no `last` index), and output of a `-t` block as a stream after its top is selected.

## 10. Spec gaps and proposed rules

| # | Gap | What the candidates do | Proposed rule |
|---|---|---|---|
| G1 | `-c` with `-v` and a section pattern. | Sol: number of selected sections. Opus, Neon: number of output lines. | The number of output lines after the line filters. Then the exit code agrees with `-v` without `-c`. |
| G2 | Label of stdin in headers and in `FILE:COUNT`. | Opus `(standard input)`; Neon, Sol `-`. | `(standard input)`, as `grep` does. A file with the name `-` cannot be confused with it. |
| G3 | `--no-filename` with `-c` and more than one file. | Opus, Neon: counts only. Sol: `FILE:COUNT`. | `--no-filename` removes the `FILE:` prefix also. |
| G4 | The output of a file ends without LF and a second file follows (with `--no-filename`). | Opus adds LF. Neon, Sol join the two lines. | Add one LF between the outputs of two inputs. The output for one input stays byte-exact. |
| G5 | Read error in the middle of an input. | Opus prints what is selected so far. Neon, Sol can lose a held block. | Same as the parse error of spec 7: print what was selected before the error, then the message, exit code 2. With `-c`: no count line for that input. |
| G6 | Text of error messages. | Opus removes ` (os error N)`; Neon, Sol keep it. `Is a directory` or `is a directory`. | `sect: FILE: message` without the OS error number. For a directory: `is a directory` (issue 02 text). |
| G7 | `-v`, `-p`, `-t` without a section pattern. | All three: no effect. | State this in the spec, or make it a usage error. I recommend "no effect". |
| G8 | Flush of the output. | Opus: after each chunk when stdout is a terminal. Neon, Sol: never before the end. | Flush after each input chunk when stdout is a terminal. Consider `--line-buffered` for `tail -f \| sect \| other`. |
| G9 | Inline regex flags and anchors. | Per-line `^`/`$`; Opus differs for `R` (O1). | A pattern is applied to the content of one line with the default flags of the `regex` crate. `^` and `$` are the start and the end of the content. Inline flags keep the meaning of the crate. |
| G10 | "Regex engine: the `regex` crate". | Opus uses `regex-syntax` and `regex-automata` directly (same syntax and engine, one package less). | Permit this, because the buffer search needs the HIR. Change the spec text to "the syntax and engine of the `regex` crate". |
| G11 | Limits of `--tab-width`. | All: 1 to the largest `usize`. | 1 to 255. Larger values have no use and make overflow cases (N3). |
| G12 | `--begin` or `--until` given two times. | All: the last one is used. | State "the last one is used", or make them repeatable ("any") as `--include`. |
| G13 | A pattern or option value that is not valid UTF-8. | All: usage error. | State it. |
| G14 | Blank lines before the first block under `-p`/`-t`. | Opus holds them (O3). | They are not a part of a block: print them (`-v`) or drop them immediately. |
| G15 | Exit code when the line filters remove all selected lines. | All: 1 (with `-c` and a section pattern: from the count). | State it. |
