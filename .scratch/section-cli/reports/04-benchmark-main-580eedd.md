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
