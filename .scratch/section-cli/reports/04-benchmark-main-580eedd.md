# Benchmark of main at 580eedd (low power mode)

The machine was in low power mode (`pmset` powermode 1). Absolute numbers are not valid as gate results. Ratios to other tools on the same run are valid.

## Text gates (`scripts/gates.py /tmp/sect-gates --runs 5`)

- All rows with an `rg` ratio pass the ratio: sparse literal 1.22x, anchored sparse 1.08x, no-literal regex 1.06x, zero-literal anchored regex 1.17x, `-i` sparse 1.12x, CRLF sparse regex 1.22x. Start-up 2.96 ms against 3.65 ms for `rg`.
- All four memory gates pass: streaming 3.67 MiB and 3.69 MiB (limit 5.0), worst case 637 MiB and 157 MiB (limit 956).
- Five rows are below their absolute floor in this mode: dense `^interface` on the Cisco file (1.39 against 1.8 GB/s) and on the all-match file (1.28 against 1.5), `-p` and `-t` on the 500 MB single block piped to `wc` (0.71 against 1.2), `-t` single block (0.83 against 1.2). Issue 12 adds margin for these rows. A run in normal power mode is still necessary.

## Structured formats (`scripts/structured-bench.py /tmp/sect-structured --runs 3`, 250 MB each)

| Format | sect (default) | sect `--strict` | sect, no match (default) | jq select | jq parse only |
|---|---:|---:|---:|---:|---:|
| JSON | 699 MB/s | 704 | 5661 | 38 | 47 |
| JSON Lines | 3143 | 525 | 3160 | 48 | 75 |
| TOML | 185 | 183 | 5901 | | |
| XML | 215 | 213 | 5987 | | |
| YAML | 173 | 175 | 3943 | | |

Ratios to `jq select`: JSON 18x; JSON Lines 65x with the prefilter and 11x with `--strict`.

## After issue 12 (main at 8f05516, low power mode, `--runs 5`)

| Row | Floor | 580eedd | 8f05516 |
|---|---|---:|---:|
| Dense `^interface` (Cisco) | 1.8 GB/s | 1.39 | 2.12 |
| Dense `^interface` (all-match) | 1.5 GB/s | 1.28 | 2.62 |
| `-t` 500 MB single block | 1.2 GB/s | 0.83 | 1.43 |
| `-p` 500 MB single block piped to `wc` | 1.2 GB/s | 0.71 | 1.15 |
| `-t` 500 MB single block piped to `wc` | 1.2 GB/s | 0.71 | 1.17 |

All `rg` ratio rows pass (1.06x to 1.25x). The memory gates pass: streaming 3.64 MiB, worst case 546 MiB and 156 MiB. Rows below the absolute floor in low power mode: the two piped rows above, the no-literal regex (1.99 against 2.2 GB/s, 1.06x `rg`) and the zero-literal anchored regex (1.72 against 1.8 GB/s, 1.16x `rg`). The old and new binaries give the same output (MD5) on eight large cases. A run in normal power mode is still necessary for the absolute floors.

Issue 09 item "JSON and JSON Lines throughput against `jq`": see the structured table above.
