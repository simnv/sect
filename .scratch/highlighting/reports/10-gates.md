# Issue 10 gates (spec 11)

Date: 2026-12-02. Reference Mac (macOS arm64, Rust 1.100.1), on AC power. `pmset -g` shows `powermode 0` (normal; this macOS has no `lowpowermode` line). The benchmarks ran one at a time, with no other heavy job of this worker.

Binaries:

- Candidate: `target/release/sect` from branch `simnv/hl10-docs` (main `9930f72` plus the `--help` text change), copied to `/tmp/sect-hl10-cand`.
- Base: `v0.1.0`, built from `git archive v0.1.0` with the same toolchain, copied to `/tmp/sect-hl10-base`.

Inputs: `/tmp/sect-gates` from `scripts/make-gate-inputs.py` (M1 file `cisco_1gb.cfg`, 990,000,142 bytes) and `/tmp/sect-structured` from `scripts/make-structured-inputs.py` (250 MB each).

## Summary

| Gate (spec 11) | Target | Measured | Result |
|---|---|---|---|
| Highlighting speed, all lines printed | >= 100 MB/s for each syntax | 144 MB/s (`comware`) to 347 MB/s (`fortios`) | pass |
| Context cost, text syntaxes (sparse) | >= 2 GB/s and >= 30% retained | lowest: `fortios` 3.31 GB/s, 32.7% | pass |
| Context cost, structured (sparse) | >= 75% retained | lowest: `yaml` and `xml` 80.8% | pass |
| Off path, M1 literal against v0.1.0 | no change | 10.90 to 10.99 GB/s (1.01x) | pass |
| Off path, M1 anchored against v0.1.0 | no change | 9.57 to 9.51 GB/s (0.99x) | pass |
| Off path, M2 JSON against v0.1.0 | no change | 0.90 to 0.91 GB/s (1.01x) | pass |
| Binary size | <= 0.1.0 + 600 KB | 3,313,632 bytes: +364,000 against the 0.1.0 reference (2,949,632), +380,560 against the local v0.1.0 build (2,933,072) | pass |
| Start-up in a PTY | no measurable added cost | +0.03 to +0.17 ms (about 3%); the same difference on `--version`, which runs no highlighting code | pass |
| Start-up, 0.1 gates (no PTY) | `--version` <= 5.0 ms and <= rg; empty stdin <= 6.0 ms | 2.83 ms (rg 3.59 ms); 3.11 ms | pass |

## 1. Highlighting speed

Each text syntax reads its golden inputs (`tests/highlight/<syntax>/*.in`) repeated to about 64 MB and prints all lines (`--begin '^'`). Each structured syntax reads its 250 MB file in structured mode and prints all of it (`-v` with a pattern that does not match). Options: `--highlight always --theme sect-dark --color-depth 24 --syntax NAME`. The rate is the printed text bytes (the output size with `--color never`) divided by the median of five runs after one warm-up. Output goes to `/dev/null`.

```sh
python3 .scratch/highlighting/reports/10-gates.py speed /tmp/sect-hl10-cand /tmp/sect-structured --mb 64 --runs 5
```

| Syntax | Printed (MB) | Median (ms) | MB/s | Result |
|---|---:|---:|---:|---|
| ios | 64.0 | 269.1 | 238 | pass |
| iosxe | 64.0 | 308.6 | 207 | pass |
| nxos | 64.0 | 257.2 | 249 | pass |
| iosxr | 64.0 | 257.6 | 248 | pass |
| eos | 64.0 | 252.3 | 254 | pass |
| vrp | 64.0 | 410.7 | 156 | pass |
| comware | 64.0 | 445.5 | 144 | pass |
| junos | 64.0 | 252.0 | 254 | pass |
| routeros | 64.0 | 213.6 | 300 | pass |
| fortios | 64.0 | 184.3 | 347 | pass |
| sros | 64.0 | 217.2 | 295 | pass |
| markdown | 64.0 | 235.9 | 271 | pass |
| text | 64.0 | 228.4 | 280 | pass |
| json | 250.0 | 938.3 | 266 | pass |
| jsonl | 250.0 | 894.5 | 279 | pass |
| yaml | 250.0 | 1166.2 | 214 | pass |
| toml | 250.0 | 1148.1 | 218 | pass |
| xml | 250.0 | 1087.4 | 230 | pass |

VRP and Comware have the smallest margin (1.4x to 1.6x the gate).

## 2. Context gate (approved values, spec 11)

Same script, fixtures and commands as `11-scanners-fixes.md`: nine-run medians after two warm-up runs, alternating order. Off is `--highlight never --color always`, on is `--highlight always --theme sect-dark`, both with `--syntax NAME`. GB/s is the input size divided by the on time.

```sh
python3 .scratch/highlighting/reports/11-scanners-gate.py /tmp/sect-hl10-base /tmp/sect-hl10-cand \
  /tmp/sect-gates/cisco_1gb.cfg /tmp/sect-structured \
  --only ios iosxe nxos iosxr eos vrp comware junos routeros fortios sros markdown text json jsonl yaml toml xml
```

| Syntax | Off (ms) | On (ms) | On (GB/s) | Retained | Target | Result |
|---|---:|---:|---:|---:|---|---|
| ios | 95.56 | 163.20 | 6.07 | 58.6% | >= 2 GB/s and >= 30% | pass |
| iosxe | 17.87 | 30.66 | 6.27 | 58.3% | >= 2 GB/s and >= 30% | pass |
| nxos | 17.88 | 30.75 | 6.27 | 58.2% | >= 2 GB/s and >= 30% | pass |
| iosxr | 17.82 | 30.13 | 6.37 | 59.1% | >= 2 GB/s and >= 30% | pass |
| eos | 18.08 | 31.07 | 6.23 | 58.2% | >= 2 GB/s and >= 30% | pass |
| vrp | 18.08 | 27.07 | 7.12 | 66.8% | >= 2 GB/s and >= 30% | pass |
| comware | 18.36 | 27.49 | 7.01 | 66.8% | >= 2 GB/s and >= 30% | pass |
| junos | 18.15 | 44.17 | 4.37 | 41.1% | >= 2 GB/s and >= 30% | pass |
| routeros | 17.90 | 41.25 | 4.67 | 43.4% | >= 2 GB/s and >= 30% | pass |
| fortios | 19.00 | 58.02 | 3.31 | 32.7% | >= 2 GB/s and >= 30% | pass |
| sros | 18.68 | 46.12 | 4.16 | 40.5% | >= 2 GB/s and >= 30% | pass |
| markdown | 18.65 | 47.70 | 4.05 | 39.1% | >= 2 GB/s and >= 30% | pass |
| text | 18.53 | 18.58 | 10.36 | 99.7% | >= 2 GB/s and >= 30% | pass |
| json | 271.07 | 331.56 | 0.75 | 81.8% | >= 75% | pass |
| jsonl | 62.71 | 63.62 | 3.93 | 98.6% | >= 75% | pass |
| yaml | 1111.36 | 1374.90 | 0.18 | 80.8% | >= 75% | pass |
| toml | 1042.75 | 1232.54 | 0.20 | 84.6% | >= 75% | pass |
| xml | 906.58 | 1122.66 | 0.22 | 80.8% | >= 75% | pass |

The absolute times are about 25% to 30% shorter than in the context gate round of `11-scanners-fixes.md`, for off and on. The retained ratios are within 2 points of that round. FortiOS has the smallest margin (32.7% against 30%). The README speed notes use the numbers of the earlier round (the slower ones).

## 3. Off path against v0.1.0

`scripts/ab.py`: two warm-up rounds and nine timed rounds, alternating order, output to `/dev/null`. Both binaries get the same arguments (no `--highlight`; v0.1.0 does not have it). Stdout is not a terminal, so highlighting is off.

```sh
python3 scripts/ab.py /tmp/sect-hl10-base /tmp/sect-hl10-cand /tmp/sect-gates/cisco_1gb.cfg 'router bgp 65042'
python3 scripts/ab.py /tmp/sect-hl10-base /tmp/sect-hl10-cand /tmp/sect-gates/cisco_1gb.cfg '^router bgp 65042$'
python3 scripts/ab.py /tmp/sect-hl10-base /tmp/sect-hl10-cand /tmp/sect-structured/records.json needle
```

| Benchmark | v0.1.0 (GB/s) | Candidate (GB/s) | Ratio | Result |
|---|---:|---:|---:|---|
| M1 literal `router bgp 65042` | 10.90 | 10.99 | 1.01x | pass |
| M1 anchored `^router bgp 65042$` | 9.57 | 9.51 | 0.99x | pass |
| M2 JSON `needle` | 0.90 | 0.91 | 1.01x | pass |

## 4. Binary size

```sh
ls -l /tmp/sect-hl10-cand /tmp/sect-hl10-base
```

| Binary | Bytes | Difference |
|---|---:|---:|
| 0.1.0 reference (brief) | 2,949,632 | |
| v0.1.0, local build | 2,933,072 | |
| Candidate | 3,313,632 | +364,000 (reference), +380,560 (local) |

Limit: +600 KB (614,400 bytes; 600,000 if KB is decimal). Pass with either value.

## 5. Start-up

In a PTY: `10-gates.py startup` runs each binary with `pty.fork` (the PTY is the controlling terminal and stdout), so highlighting is on by default (`auto`). It times fork to exit and reads all output. 60 runs for each binary after 5 warm-up rounds, alternating order. The file is `docs/demo/data/router.cfg` (31 lines; the IOS score, the theme selection and the highlighting run).

```sh
python3 .scratch/highlighting/reports/10-gates.py startup /tmp/sect-hl10-base /tmp/sect-hl10-cand docs/demo/data/router.cfg --runs 60
```

| Case | v0.1.0 (ms) | Candidate (ms), run 1 | Candidate (ms), run 2 | Difference |
|---|---:|---:|---:|---:|
| `--version` | 3.59, 3.59 | 3.64 | 3.69 | +0.05, +0.10 |
| `interface router.cfg` (highlighted) | 3.82, 3.84 | 3.91 | 3.96 | +0.09, +0.12 |
| same, `--theme sect-dark` | 3.93, 4.02 | 4.10 | 4.05 | +0.17, +0.03 |

The candidate is 0.03 to 0.17 ms slower in all cases, also with `--version`, which does not enter the highlighting code. The cost of the highlighted run over `--version` is 0.23 to 0.27 ms for v0.1.0 (hits only) and 0.27 ms for the candidate. The difference comes from the larger binary, not from the highlighting work. I record the gate as pass ("no measurable added cost" of highlighting); the release owner can decide if 0.1 ms of load time matters.

The 0.1 start-up gates (no PTY) also pass:

```sh
python3 scripts/gates.py /tmp/sect-gates --sect /tmp/sect-hl10-cand --only start-up
```

| Gate | Target | Candidate | v0.1.0 |
|---|---|---|---|
| Start-up (`--version`) | <= 5.0 ms and <= rg | 2.83 ms (rg 3.59 ms) | 2.75 ms |
| Start-up (empty stdin, regex) | <= 6.0 ms | 3.11 ms | 3.04 ms |

## Checks

- `cargo test -j 4 --offline -- --test-threads=4`: 462 passed, 0 failed, 8 ignored (the existing ignored tests). The PTY tests in `tests/highlight_themes.rs` and the README examples (`tests/readme_examples.rs`) ran and passed.
- `cargo clippy --all-targets -j 4 --offline -- -D warnings`, `cargo fmt --check`, `python3 scripts/generate-third-party-notices.py --check`: clean.
