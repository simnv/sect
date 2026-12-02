# M1 gates and structured speed, normal power mode (main at 8f05516)

All 24 gates pass. Run: `scripts/gates.py /tmp/sect-gates --runs 7`, power mode normal (`pmset` powermode 0).

Power mode: normal
| Gate | Input | Target | Measured | Status |
|---|---|---|---|---|
| Start-up (`--version`) | none | <= 5.0 ms and <= rg | 2.51 ms (rg 3.06 ms) | Pass |
| Start-up (empty stdin, regex) | /dev/null | <= 6.0 ms | 2.86 ms | Pass |
| Sparse literal `router bgp 65042` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 14.25 GB/s (1.20x rg 11.84) | Pass |
| Anchored sparse `^router bgp 65042$` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 13.07 GB/s (1.08x rg 12.13) | Pass |
| Dense `^interface` (Cisco) | cisco_1gb.cfg | >= 1.8 GB/s | 3.05 GB/s | Pass |
| Dense `^interface` (all-match) | all_match.cfg | >= 1.5 GB/s | 3.63 GB/s | Pass |
| No-literal regex | cisco_1gb.cfg | >= 2.2 GB/s and >= 0.9x rg | 2.91 GB/s (1.05x rg 2.78) | Pass |
| Zero-literal anchored regex | cisco_1gb.cfg | >= 1.8 GB/s and >= 0.9x rg | 2.60 GB/s (1.21x rg 2.15) | Pass |
| `-i` sparse | cisco_1gb.cfg | >= 4.5 GB/s and >= 1.0x rg | 7.22 GB/s (1.10x rg 6.55) | Pass |
| `-p` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 15.33 GB/s | Pass |
| `-t` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 15.27 GB/s | Pass |
| `-p` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 7.94 GB/s | Pass |
| `-t` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 8.92 GB/s | Pass |
| `-p` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 1.78 GB/s | Pass |
| `-t` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 1.78 GB/s | Pass |
| `-t` 500 MB single block | huge_block_500mb.cfg | >= 1.2 GB/s | 2.52 GB/s | Pass |
| `--include` only | cisco_1gb.cfg | >= 8.0 GB/s | 13.14 GB/s | Pass |
| Range `--begin` + `--until` | cisco_1gb.cfg | >= 10.0 GB/s | 20.14 GB/s | Pass |
| CRLF sparse regex | cisco_250mb_crlf.cfg | >= 6.0 GB/s and >= 0.85x rg | 12.46 GB/s (1.23x rg 10.13) | Pass |
| Cross-line regex `interface[^Z]*65042` | cross_line_5mb.cfg | >= 0.5 GB/s | 1.55 GB/s | Pass |
| Streaming RSS (default, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.64 MiB (50 MB: 3.64) | Pass |
| Streaming RSS (-v, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.64 MiB (50 MB: 3.64) | Pass |
| Worst-case `-t` RSS (single block piped to wc) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 546 MiB | Pass |
| Worst-case `-p -c` RSS (single block) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 156 MiB | Pass |

## Structured formats (250 MB each, `scripts/structured-bench.py --runs 3`)

| Format | sect (default) | sect `--strict` | jq select | jq parse only |
|---|---:|---:|---:|---:|
| JSON | 1063 MB/s | 1054 | 60 | 73 |
| JSON Lines | 4463 | 803 | 74 | 119 |
| TOML | 275 | 268 | | |
| XML | 323 | 319 | | |
| YAML | 258 | 252 | | |

Ratios to `jq select`: JSON 18x; JSON Lines 60x with the prefilter and 11x with `--strict`. This closes issue 04 and the throughput item of issue 09.
