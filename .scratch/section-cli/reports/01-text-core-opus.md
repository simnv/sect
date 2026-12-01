# Report: issue 01, text-mode core (worktree i01-opus)

## Result

- Commits: `36f8c92` (implementation), `455b6b9` (CRLF scan, clean-up, benchmark scripts), and the commit that adds this report. Branch `i01-opus`.
- `cargo test`: all pass. 16 unit tests, 16 CLI integration tests (`tests/cli.rs`), 81 conformance cases (39 given, 42 new in `tests/cases/text_options.case` and `tests/cases/text_edges.case`), and 1 differential model test (`tests/model.rs`, 5,000 random rounds by default).
- Model test: in addition, 1.8 million rounds in release mode with 6 seeds (`SECT_MODEL_SEED=N SECT_MODEL_ROUNDS=300000 cargo test --release --test model`), all pass.
- `cargo clippy --all-targets -- -D warnings`: clean. `cargo fmt --check`: clean.
- `cargo build --release`: OK. `target/release/sect` works on files and on stdin.
- Windows: not checked. The Windows target is not installed on this machine. The code uses no platform-specific API.

## Modules

- `cli.rs`: `lexopt` parser that makes one plain `Config`.
- `matcher.rs`: `Matcher` hides the regex engine. It parses each pattern with `regex-syntax` (same syntax and flags as `regex::bytes`), removes LF from classes and literals (line content never has LF), and compiles one `regex-automata` meta regex (the engine of `regex::bytes`). `LineSearch` finds matching lines in a buffer.
- `text.rs`: the range stage and the section engines. The input goes in as bytes from a reader.
- `sink.rs`: the shared sink. It does the line filters, line numbers (`N:`/`N-`), headers, count and the buffered write. Engines give it runs of lines, a "matched" mark, and one call for each selected section.
- `lines.rs`: line end, content without LF/CRLF, indentation, blank test.

## Engine design

- Reading: a 256 KiB buffer filled with `read`. Each read is cut at its last LF with `memrchr`, and the complete lines go through the stages. The partial last line moves to the front of the buffer. The buffer grows only for a line that is longer than the buffer.
- Buffer scan: when no section is open, the engine does not test line by line. It runs one regex search over the rest of the chunk, maps the match to its line with `memrchr`/`memchr`, and skips all lines before it in one step. Multi-line `^`/`$` and the LF ban make a buffer match a line match. Special cases: a match that includes the CR of CRLF is tested again on its line. For `$` in a buffer with CR, a second regex (where `$` also matches before CR) finds candidates, and each candidate is tested again. `\A`, `\z` and single-line `^`/`$` use the per-line test. Unit tests and the model test compare scan and per-line results.
- Default mode and `-v` (`Stream`): the state is only the indentation of the open section and the pending blank lines. The lines of a section go to the sink in large runs (one write per run), not line by line. Blank lines inside a section wait until the next non-blank line shows whether they belong to the section. Memory is constant (about 3 MiB peak RSS on 250 MB, also on stdin).
- `-p` and `-t` (`Blocks`): a block starts at each line that has no parent (the stack of open sections is empty). No later line can select a line before such a line, so the engine holds only the current block: one small record per line (offset, indentation, matched, selected, last line of its section), and the block bytes. If the block is in the current chunk, it is not copied. When the block ends, one pass marks the union of selected sections, counts the maximal sections, and writes runs. With `-t`, a block that already has a selection does not test more lines (except with `-n`).
- Range: `--begin` and `--until` use the same buffer scan on each chunk. The engine gets only the part of the chunk inside the range. After the `--until` line, reading stops.
- Output: `BufWriter` (128 KiB) on a locked stdout. Line numbers are formatted without allocation. When stdout is a terminal, the output is flushed after each input chunk. A closed pipe (`EPIPE`) ends the program with exit code 0 and no message.

## Throughput

Input: `python3 scripts/make-bench-input.py /tmp/sectbench/big.txt 250`. This gives 250 MB, 9.85 million lines, Cisco-like blocks (85 % interface, 10 % policy-map, 5 % router bgp). Command: `scripts/bench.sh /tmp/sectbench/big.txt`. Apple Silicon Mac, file in page cache, output to `/dev/null`. Wall time:

| Command | Time | Throughput |
|---|---|---|
| `sect 'router bgp' big.txt` (80,761 sections) | 0.042 s | 6.0 GB/s |
| `sect -c '^router bgp' big.txt` | 0.041 s | 6.1 GB/s |
| `sect -n '^router bgp' big.txt` | 0.058 s | 4.3 GB/s |
| `sect '^interface' big.txt` (85 % of the input is output) | 0.166 s | 1.5 GB/s |
| `sect -v '^interface' big.txt` | 0.163 s | 1.5 GB/s |
| `sect -p activate big.txt` | 0.144 s | 1.7 GB/s |
| `sect -t activate big.txt` | 0.144 s | 1.7 GB/s |
| `sect --include remote-as big.txt` | 0.038 s | 6.6 GB/s |
| `sect -i 'ROUTER BGP 65001$' big.txt` | 0.064 s | 3.9 GB/s |
| `cat big.txt \| sect '^router bgp'` (stdin) | 0.090 s | 2.8 GB/s |
| `sect 'bgp 65001$'` on the same file with CRLF endings | 0.02 s | about 12 GB/s |
| `sect '\Arouter bgp' big.txt` (per-line fallback) | 0.15 s | 1.7 GB/s |
| reference: `rg '^router bgp' big.txt` | 0.060 s | 4.1 GB/s |
| reference: `/usr/bin/grep '^router bgp' big.txt` | 1.33 s | 0.19 GB/s |
| reference: `rg -v '^interface' big.txt` | 0.317 s | 0.8 GB/s |

The first run of a newly built binary on macOS takes about 0.3 s more, because the system checks the new binary. The table shows repeated runs. The output of `sect` on this file is the same as the output of a small awk implementation for four patterns (md5 compared).

## Points where the spec is not clear, and what I chose

1. `-c` with `-v`: the count is the number of output lines (after the line filters), not the number of selected sections. The exit code then agrees with `-v` without `-c`.
2. `-n` with `-v`: the printed lines are not in a selected section, so they never match. All get `N-`, as the rule in 4.6 says.
3. `-v`, `-p`, `-t` with no section pattern: no effect. All lines of the range pass (4.4 stage 2).
4. Exit code when line filters remove all selected lines: 1, because no line was output. With `-c` and a section pattern the exit code follows the count, which line filters do not change.
5. The blank-line rule of 4.2 applies only to section patterns. `--begin`, `--until`, `--include` and `--exclude` can match a blank line (for example `--exclude '^$'`).
6. The label for stdin in headers and counts is `(standard input)`.
7. With several inputs, if the output of one input ends without LF, an LF is added before the output of the next input (with or without headers). One input: output bytes are unchanged.
8. `-c` with several inputs prints `FILE:COUNT` for each input that was read, also when the count is 0. With `--no-filename` it prints only the counts, one per line. No line for an input that could not be opened.
9. A read error in the middle of an input: the output selected so far is printed, the error goes to stderr, and the exit code is 2.
10. `--tab-width` must be 1 or more; 0 is a usage error.
11. Options of later issues (`-r`, `-g`, `-l`, `-o`, `-k`, `-V`, `--color`, `--encoding`, `--cisco`) and `-f json|jsonl|yaml|toml|xml` give `option ... is not supported yet` or `format ... is not supported yet`, exit code 2.
12. Patterns and option values must be valid UTF-8 (a usage error otherwise). Input bytes can be anything.
13. Spec 3 says "the `regex` crate, byte API". I use its two engine crates directly (`regex-syntax` to parse, `regex-automata` meta regex to match). This is the same syntax, flags and engine as `regex::bytes::Regex`, and it adds no crate to the build. It is necessary for the LF ban and the CR-aware scan regex.
14. Output flushing when stdout is a terminal is not in the spec. I flush after each input chunk so that `tail -f log | sect x` shows output at once.

I found no given case that contradicts the spec.
