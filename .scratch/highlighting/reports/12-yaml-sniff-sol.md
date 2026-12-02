# YAML and XML sniff, and syntax scores

## Results

- The release binary at `64f6a4b` colored the piped deployment as Markdown. It marked only the `statsd` substring. The same bytes from a `.yaml` file used YAML colors and marked the full scalar.
- The new pipe and the `.yaml` file produce identical 24-bit output. The uncolored output matches the kubectl example in the README byte for byte.
- All seven unmarked YAML examples select YAML. These are a Kubernetes object, a Kubernetes List with an indentless sequence, Helm values, Compose, a GitHub Actions workflow, an Ansible playbook, and a manifest with leading comments.
- The 19 negative cases in the colon-text corpus stay text. They include both kubectl descriptions, network output, logs, headers, flat configuration files, a shell script, and Markdown.
- A sequence of block mappings can qualify. A scalar sequence and a flow root cannot. Markdown extensions still force text. A typical Markdown body after front matter fails the YAML stream check.
- Marked YAML accepts leading comments. XML accepts leading comments and processing instructions before the root. Markdown and invalid XML fragments fall back to text. A well-formed XML fragment can also be valid HTML.
- YAML gets syntax colors in text mode. Markdown needs more than list marks. Pipfile, Cargo.toml, and pyproject.toml fixtures get TOML colors without TOML matching. The plain INI, systemd, and git config fixtures get text colors.

The exact format and syntax rules are in product spec section 6 and
highlighting spec section 5.2. The format scan reads at most 16 KiB.
The YAML engine checks the unmarked candidate once, at EOF or at the cap.
The prolog and line cursors do not reread completed bytes. Checks on an
open compound JSON value use a geometric size schedule and the first two
record boundaries.

## Local checks

- `cargo test -j 4 --no-fail-fast -- --test-threads=4`: 479 passed,
  10 ignored, and no failures. The conformance test covers 444 cases.
  macOS PTY tests ran.
- `cargo clippy -j 4 --all-targets -- -D warnings`,
  `cargo fmt --all -- --check`, and the third-party notices check passed.

## Performance

Apple silicon on AC power with Low Power Mode off. The release binaries
use the same compiler and profile. The baseline is `64f6a4b`.
The candidate is `9f63cfe`. No local build or test ran during the gates.

### Start-up

Paired medians from 31 timed runs per binary after ten warm-up rounds.
The version and small-file runs send stdout to a PTY.

| Case | Baseline | Candidate |
|---|---:|---:|
| Version | 3.485 ms | 3.471 ms |
| Empty stdin with regex | 3.586 ms | 3.554 ms |
| Small file, highlighting off | 3.650 ms | 3.663 ms |
| kubectl pipe, highlighting off | 3.502 ms | 3.613 ms |

### M1 gates

`python3 scripts/gates.py /tmp/sect-gates --sect BINARY`, with default
run counts and output to a pipe or `/dev/null`. The table uses the
targeted repeat when the first round missed a floor.

| Gate | Candidate | Result |
|---|---:|---|
| Start-up, version | 3.08 ms vs rg 3.25 ms | Pass on repeat |
| Start-up, empty stdin | 3.29 ms | Pass |
| Sparse literal | 8.28 GB/s, 1.17x rg | Pass |
| Anchored sparse | 10.15 GB/s, 1.04x rg | Pass on repeat |
| Dense, Cisco | 2.19 GB/s | Pass |
| Dense, all-match | 2.80 GB/s | Pass |
| No-literal regex | 2.44 GB/s, 1.13x rg | Pass on repeat |
| Zero-literal anchored regex | 2.07 GB/s, 1.26x rg | Pass |
| Case-insensitive sparse | 4.52 GB/s, 1.09x rg | Pass |
| Sparse multi-block, parent and top | 9.27 and 9.27 GB/s | Pass |
| 5% multi-block, parent and top | 5.37 and 7.16 GB/s | Pass |
| Single block to `wc`, parent and top | 1.41 and 1.42 GB/s | Pass |
| Single block, top | 1.77 GB/s | Pass |
| Include only | 8.42 GB/s | Pass |
| Begin and until | 13.58 GB/s | Pass |
| CRLF sparse | 9.83 GB/s, 1.14x rg | Pass |
| Cross-line regex | 1.09 GB/s | Pass |
| Default and invert at 1 GB stdin | 3.78 and 3.78 MiB | Pass |
| Single-block RSS, top and parent count | 546 and 156 MiB | Pass |

The candidate first measured 5.07 ms for version, 7.33 GB/s for
anchored sparse, and 2.06 GB/s for no-literal regex. These runs
missed the absolute floors. The baseline also missed the single
parent-block floor once. Both binaries passed these rows on repeat.

### M1 and M2 with highlighting off

`scripts/ab.py` alternates the binaries and reports nine timed runs
after two warm-up rounds. Both commands have `--highlight never`.

| Case | Baseline (GB/s) | Candidate (GB/s) | Ratio |
|---|---:|---:|---:|
| M1 sparse literal | 9.83 | 9.92 | 1.01x |
| M1 anchored sparse | 9.09 | 9.34 | 1.03x |
| M1 no-literal regex | 2.36 | 2.37 | 1.00x |
| M2 JSON | 0.90 | 0.90 | 1.00x |

The release binary grew from 3,313,632 to 3,346,720 bytes.

## Final release measurements

The follow-up commit `36f1437` keeps the YAML parser error at its original
size. The initial candidate measured 0.97x on the 250 MB YAML fixture in
two paired runs. The final candidate measured 1.01x. It contains
3,330,224 bytes, an increase of 16,592 bytes over the baseline.

The full local suite and all local checks passed again after the follow-up.
The final release still produces identical colored output from the pipe
and the file.

| Paired start-up case | Baseline | Final |
|---|---:|---:|
| Version | 3.556 ms | 3.547 ms |
| Empty stdin with regex | 3.577 ms | 3.740 ms |
| Small file, highlighting off | 3.530 ms | 3.493 ms |
| kubectl pipe, highlighting off | 3.538 ms | 3.426 ms |

| Final A/B with `--highlight never` | Baseline (GB/s) | Final (GB/s) | Ratio |
|---|---:|---:|---:|
| M1 sparse literal | 10.83 | 10.83 | 1.00x |
| M1 anchored sparse | 10.00 | 9.84 | 0.98x |
| M1 no-literal regex | 2.27 | 2.29 | 1.01x |
| M2 JSON | 0.85 | 0.83 | 0.98x |
| Supplemental YAML | 0.21 | 0.21 | 1.01x |

### Final M1 gate output

Power mode: normal

| Gate | Input | Target | Measured | Status |
|---|---|---|---|---|
| Start-up (`--version`) | none | <= 5.0 ms and <= rg | 3.41 ms (rg 3.67 ms) | Pass |
| Start-up (empty stdin, regex) | /dev/null | <= 6.0 ms | 3.59 ms | Pass |
| Sparse literal `router bgp 65042` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 10.99 GB/s (1.17x rg 9.37) | Pass |
| Anchored sparse `^router bgp 65042$` | cisco_1gb.cfg | >= 8.0 GB/s and >= 1.0x rg | 9.84 GB/s (1.09x rg 9.01) | Pass |
| Dense `^interface` (Cisco) | cisco_1gb.cfg | >= 1.8 GB/s | 2.39 GB/s | Pass |
| Dense `^interface` (all-match) | all_match.cfg | >= 1.5 GB/s | 2.82 GB/s | Pass |
| No-literal regex | cisco_1gb.cfg | >= 2.2 GB/s and >= 0.9x rg | 2.40 GB/s (1.05x rg 2.29) | Pass |
| Zero-literal anchored regex | cisco_1gb.cfg | >= 1.8 GB/s and >= 0.9x rg | 2.08 GB/s (1.14x rg 1.81) | Pass |
| `-i` sparse | cisco_1gb.cfg | >= 4.5 GB/s and >= 1.0x rg | 5.62 GB/s (1.10x rg 5.13) | Pass |
| `-p` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 11.22 GB/s | Pass |
| `-t` sparse multi-block | cisco_1gb.cfg | >= 6.0 GB/s | 10.49 GB/s | Pass |
| `-p` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 6.23 GB/s | Pass |
| `-t` 5 % multi-block (`activate`) | cisco_1gb.cfg | >= 2.0 GB/s | 7.31 GB/s | Pass |
| `-p` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 1.39 GB/s | Pass |
| `-t` 500 MB single block piped to wc | huge_block_500mb.cfg | >= 1.2 GB/s | 1.23 GB/s | Pass |
| `-t` 500 MB single block | huge_block_500mb.cfg | >= 1.2 GB/s | 2.02 GB/s | Pass |
| `--include` only | cisco_1gb.cfg | >= 8.0 GB/s | 10.27 GB/s | Pass |
| Range `--begin` + `--until` | cisco_1gb.cfg | >= 10.0 GB/s | 15.55 GB/s | Pass |
| CRLF sparse regex | cisco_250mb_crlf.cfg | >= 6.0 GB/s and >= 0.85x rg | 9.60 GB/s (1.22x rg 7.87) | Pass |
| Cross-line regex `interface[^Z]*65042` | cross_line_5mb.cfg | >= 0.5 GB/s | 1.01 GB/s | Pass |
| Streaming RSS (default, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.72 MiB (50 MB: 3.70) | Pass |
| Streaming RSS (-v, stdin) | cisco_1gb.cfg via stdin | <= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB) | 3.70 MiB (50 MB: 3.70) | Pass |
| Worst-case `-t` RSS (single block piped to wc) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 546 MiB | Pass |
| Worst-case `-p -c` RSS (single block) | huge_block_500mb.cfg | <= 1.05 B + 24 L = 956 MiB | 156 MiB | Pass |

The repeat of the M2 JSON comparison measured 0.81 GB/s for the baseline
and 0.82 GB/s for the final binary (1.01x). The two rounds bracket parity.

## CI

GitHub Actions did not start a run for [draft PR #3](https://github.com/simnv/sect/pull/3) during the [reported outage](https://www.githubstatus.com/). The workflow is unchanged. The coordinator will check Linux, macOS, and Windows after recovery.
