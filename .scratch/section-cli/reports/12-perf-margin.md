# Issue 12: Speed margin for the dense and single-block text gates

Dense Cisco is 1.52x as fast as main. Dense all-match is 2.05x. On the single block, `-p` and `-t` with pipes reach 1.63x and 1.70x. `-t` to `/dev/null` reaches 2.00x.

## Profile before changes

The baseline is `main` at `580eedd`, built in release mode with Rust 1.100.1.
I used the existing inputs in `/tmp/sect-gates` on arm64 macOS in low power mode.
`sample` could not attach to the process in this session. I used a temporary release build with counters and stage timers instead. The timers measure instrumented code and are not the A/B results.

| Baseline workload | What the profile measured |
|---|---|
| Dense Cisco `^interface` | 5.66 million regex search requests, 33.93 million indentation checks, and 5.66 million section closes. The close calls sent about 808 MB to the sink. |
| Dense all-match `^interface` | 1.69 million regex search requests, 10.15 million indentation checks, and 1.69 million section closes. Almost all 250 MB went through these small writes to the sink. |
| 500 MB single block | The forward pass handled 19.89 million lines. The reverse search for a column-zero line took about 185 ms of the 485–487 ms chunk pass. About 42 ms of that pass went to copying 500 MB into the held block. |
| 500 MB single block finish | The record walk took 83–84 ms. The final write took about 101 ms through `wc -c` and less than 0.1 ms to `/dev/null`. The existing code already wrote this block as one run. |

## Changes

- For plain, non-inverted own-section output, use a literal prefix only when the parsed regex is exactly a start anchor followed by literal bytes that force column zero. Reject a literal with CR or LF. One newline iterator checks the start of each line and sends adjacent selected sections as one run. The regex still skips long gaps. A test first failed on three writes for three adjacent sections, then passed with one write and the same bytes.
- Reuse the reverse newline iterator when finding the last column-zero line before a match. The old loop started a separate search for each line. The new loop uses the same candidate bounds and column-zero check.
- When the root is selected and output needs no line numbers, the root already covers every non-blank line of its block. The engine counts one section, cuts trailing blanks, and sends the selected bytes to the sink. The general record walk still handles inversion, line numbers, and selections below the root.
- When the next match is far away, check whether the gap is all complete, non-blank lines with exactly one leading space. If the stack already has a sibling at that indent, the gap cannot contain a block boundary. Add ordinary records in bulk and keep the last sibling on the stack. If the check fails, use the general parser.
- Start the general regex scan's search for the line ending at the match end. A text match cannot consume LF, so this avoids scanning bytes that cannot contain the line ending. This recovered the margin on the no-literal regex gate.

The tests compare prefix recognition, reverse block discovery, and the sibling shape check with `regex::bytes`. They check the dense stream against the general regex engine across chunk breaks and regex skips. Block tests cover internal and trailing blanks, CRLF, and the parent and line number of a match after a batch.

## A/B by change

Each comparison alternated the binaries and used the median of at least nine timed runs per binary. The rows below compare each stage with `580eedd`.

| Stage | Cisco | All-match | `-p` pipe | `-t` pipe | `-t` to `/dev/null` |
|---|---:|---:|---:|---:|---:|
| Prefix stream and joined writes | 1.520x | 2.030x | — | — | — |
| Reused reverse scan and selected-root output | — | — | 1.160x | 1.161x | 1.188x |
| Added sibling batches | 1.515x | 2.046x | 1.651x | 1.699x | 1.909x |

I measured the reverse scan and selected-root output together. Before the final line-end change, the no-literal regex measured 0.9783x in 11 runs and 0.9806x in 23 runs. After the change it measured 0.9980x in a focused 17-run comparison.


## Final A/B against main

Both binaries ran in low power mode. The test alternated which binary ran first after two warm-up rounds. It used 11 timed rounds per binary and 30 for start-up. The ratio is main time divided by candidate time. Thus more than 1.0x is faster in every row. The harness checked both exit codes for the pipe rows.

The 5 MB cross-line regex first measured 0.9548x in 11 rounds. The run takes about 4–5 ms including process start. I repeated it for 101 rounds and show that median below. No confirmed non-target speed row was more than 2% slower. The lowest confirmed ratio was 0.9854x for version start-up.

| Workload | Main | Candidate | Ratio |
|---|---:|---:|---:|
| start-up version | 2.814 ms | 2.855 ms | 0.9854x |
| start-up empty regex | 3.181 ms | 3.170 ms | 1.0035x |
| sparse literal | 10.536 GB/s | 10.520 GB/s | 0.9985x |
| anchored sparse | 9.286 GB/s | 9.297 GB/s | 1.0011x |
| dense Cisco | 1.399 GB/s | 2.122 GB/s | 1.5168x |
| dense all-match | 1.277 GB/s | 2.618 GB/s | 2.0497x |
| no-literal regex | 2.000 GB/s | 1.989 GB/s | 0.9944x |
| zero-literal anchored regex | 1.720 GB/s | 1.715 GB/s | 0.9974x |
| -i sparse | 4.986 GB/s | 4.984 GB/s | 0.9994x |
| -p sparse multi-block | 11.231 GB/s | 11.207 GB/s | 0.9978x |
| -t sparse multi-block | 11.239 GB/s | 11.184 GB/s | 0.9951x |
| -p 5% multi-block | 5.486 GB/s | 5.498 GB/s | 1.0022x |
| -t 5% multi-block | 6.196 GB/s | 6.601 GB/s | 1.0654x |
| -p single block piped | 0.711 GB/s | 1.161 GB/s | 1.6327x |
| -t single block piped | 0.710 GB/s | 1.210 GB/s | 1.7041x |
| -t single block /dev/null | 0.833 GB/s | 1.669 GB/s | 2.0040x |
| --include only | 9.466 GB/s | 9.448 GB/s | 0.9982x |
| --begin + --until | 14.728 GB/s | 14.776 GB/s | 1.0032x |
| CRLF sparse regex | 9.347 GB/s | 9.337 GB/s | 0.9989x |
| Cross-line regex | 1.083 GB/s | 1.100 GB/s | 1.0156x |

## Full gates table

I ran `python3 scripts/gates.py /tmp/sect-gates --sect /tmp/sect-i12-end` with its default sample counts. The absolute floors do not apply in low power mode. The `rg` comparisons and all four memory limits passed. The sandbox blocked `/usr/bin/time -l` from reading `kern.clockrate`. I reran the four RSS rows with access to local macOS process accounting.

Power mode: low power

| Gate | Input | Target | Measured | Status |
|---|---|---|---|---|
| Start-up (`--version`) | none | <= 5.0 ms and <= rg | 2.92 ms (rg 3.19 ms) | Pass (rg ratio only, floor not valid in low power mode) |
| Start-up (empty stdin, regex) | /dev/null | <= 6.0 ms | 3.12 ms | not valid in low power mode |
| Sparse literal `router bgp 65042` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 10.54 GB/s (1.22x rg 8.64) | Pass (rg ratio only, floor not valid in low power mode) |
| Anchored sparse `^router bgp 65042$` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 9.30 GB/s (1.07x rg 8.65) | Pass (rg ratio only, floor not valid in low power mode) |
| Dense `^interface` (Cisco) | cisco_1gb.cfg | >= 1.8 GB/s | 2.12 GB/s | not valid in low power mode |
| Dense `^interface` (all-match) | all_match.cfg | >= 1.5 GB/s | 2.62 GB/s | not valid in low power mode |
| No-literal regex | cisco_1gb.cfg | >= 2.2 GB/s and >= 0.9x rg | 1.99 GB/s (1.05x rg 1.90) | Pass (rg ratio only, floor not valid in low power mode) |
| Zero-literal anchored regex | cisco_1gb.cfg | >= 1.8 GB/s and >= 0.9x rg | 1.71 GB/s (1.13x rg 1.51) | Pass (rg ratio only, floor not valid in low power mode) |
| `-i` sparse | cisco_1gb.cfg | >= 4.5 GB/s and >= 1.0x rg | 4.99 GB/s (1.11x rg 4.51) | Pass (rg ratio only, floor not valid in low power mode) |
| `-p` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 11.16 GB/s | not valid in low power mode |
| `-t` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 11.17 GB/s | not valid in low power mode |
| `-p` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 5.47 GB/s | not valid in low power mode |
| `-t` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 6.57 GB/s | not valid in low power mode |
| `-p` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 1.20 GB/s | not valid in low power mode |
| `-t` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 1.23 GB/s | not valid in low power mode |
| `-t` 500 MB single block | huge_block_500mb.cfg | >= 1.2 GB/s | 1.68 GB/s | not valid in low power mode |
| `--include` only | cisco_1gb.cfg | >= 8.0 GB/s | 9.43 GB/s | not valid in low power mode |
| Range `--begin` + `--until` | cisco_1gb.cfg | >= 10.0 GB/s | 14.63 GB/s | not valid in low power mode |
| CRLF sparse regex | cisco_250mb_crlf.cfg | >= 6.0 GB/s and >= 0.85x rg | 9.49 GB/s (1.24x rg 7.63) | Pass (rg ratio only, floor not valid in low power mode) |
| Cross-line regex `interface[^Z]*65042` | cross_line_5mb.cfg | >= 0.5 GB/s | 1.11 GB/s | not valid in low power mode |
| Streaming RSS (default, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.66 MiB (50 MB: 3.67) | Pass |
| Streaming RSS (-v, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.66 MiB (50 MB: 3.66) | Pass |
| Worst-case `-t` RSS (single block piped to wc) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 546 MiB | Pass |
| Worst-case `-p -c` RSS (single block) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 156 MiB | Pass |

## Verification

- `cargo test --release -- --test-threads=4` passed all 333 enabled tests, including the runner for all 417 conformance cases. The 6 pre-existing ignored tests stayed ignored.
- `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and `cargo check --target x86_64-pc-windows-msvc` passed.
- The write-batch test failed on main's three writes, then passed with one write and identical bytes.
- SHA-256 and byte counts matched main for both dense outputs and both single-block outputs.

## Not done

- No memory map, extra input pass, or change to pipe write sizes. The old code already sent the whole selected block to the sink as one write. The profile pointed to the scans and the record walk, and the final memory use is below the gate limits.
- No prefix shortcut for patterns that the parser cannot prove are column-zero literals. These patterns still use the general regex engine.
- No normal-power run. The same-power comparison is valid, but it does not establish the normal-power floors.
