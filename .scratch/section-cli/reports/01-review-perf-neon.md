# Issue 01 Performance & Memory Review (`sect` Text-Mode Core)

Reviewer: performance review (read-only audit of `i01-opus`, `i01-neon`, `i01-sol`).  
Date: 2026-12-02.  
Commits benchmarked (pre-built release binaries, identical `[profile.release]`: `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`):
- **Opus**: `i01-opus` @ `573cf3c` (1.5 MB binary; `regex-automata 0.4.19`, `regex-syntax 0.8.12`, `memchr 2.8.3`, `lexopt 0.3.2`)
- **Neon**: `i01-neon` @ `773fd5f` (1.3 MB binary; `regex 1.13.2` -> `regex-automata 0.4.19`, `memchr 2.8.3`, `lexopt 0.3.2`)
- **Sol**: `i01-sol` @ `e9b4bd2` (1.3 MB binary; `regex 1.13.2` -> `regex-automata 0.4.19`, `memchr 2.8.2`, `lexopt 0.3.2`)

---

## 1. Executive Summary & Recommendation

**Recommendation: select `i01-opus` on both speed and memory**, fix its narrow `(?R)` regex flag-default leak (a ~10-line fix), and port Neon's column-0 block-skip prefilter into `Blocks::chunk` plus Sol's byte-skip for `-p/-t -c`.

- **Speed ranking**: **1. Opus** (wins **35 of 47** cases; beats `rg` on sparse literal, anchored, no-literal, zero-literal, `-i`, `-v`, `-n`, and CRLF) > **2. Neon** (wins **10 of 47**, notably 1.6x–4.3x faster on LF multi-block `-p`/`-t`, but suffers 3.3x–6.1x cliffs on zero-literal `^`, `--include`, `--begin`+`--until`, and CRLF, plus a 103x O(N^2) cliff on cross-line regexes) > **3. Sol** (wins **2 of 47** on 100%-match `^prefix`, steady 1.7–2.2 GB/s everywhere, 4.5x–6x slower than Opus on sparse scans).
- **Memory ranking**: **1. Opus** (constant **2.6–3.5 MiB** on 1 GB streaming; lowest worst-case `-p`/`-t` memory at **`O(B + 40·L)`** -> **1,097 MiB** emitted on a 500 MB / 16.1M-line single block) > **2. Sol** (lowest constant streaming baseline at **2.2–3.0 MiB** and best `-p -c` at **741 MiB** because it skips copying bytes when counting; **`O(B + 48·L_nb)`** -> **1,222 MiB** emitted on 500 MB `-t`) > **3. Neon** (**2.8–3.3 MiB** streaming; highest `-p`/`-t` at **`O(B + 56·L)`** -> **1,345 MiB** emitted on 500 MB `-t`, +248 MiB over Opus).
- **Three headline numbers** (warm page cache, 990 MB Cisco config & 500 MB single block):
  1. **10.19 GB/s** (`i01-opus`, sparse literal `'router bgp 65042'`) vs **9.15 GB/s** (Neon), **1.86 GB/s** (Sol), **7.71 GB/s** (`rg`), **0.166 GB/s** (`/usr/bin/grep`), **0.048 GB/s** (`/usr/bin/awk` — 212x slower).
  2. **10.30 GB/s vs 2.40 GB/s** on sparse `-p` (`-p '255\.255\.254'`): Neon's single major advantage over Opus (4.3x faster), and Opus's #1 cheapest optimization target.
  3. **2.73 MiB** streaming RSS on 990 MB stdin (`i01-opus`, constant across 50–990 MB) and **1,097 MiB** vs **1,222 MiB** (Sol) vs **1,345 MiB** (Neon) emitted RSS on the 500 MB worst-case single block under `-t`.
- **Correctness audit**: **1 proved spec bug in Neon** (zero-width EOF match without trailing LF, e.g. `printf 'foo' | sect '\b$'` silently drops the match), **1 proved narrow regex-flag leak in Opus** (`printf 'a\rb\n' | sect '(?R)a$'` activates CRLF anchors without `(?m)`), and **Sol cleared** of all suspicions.

---

## 2. Environment, Shared Inputs & Methodology

- **Machine**: Apple M5 Pro (15 cores, arm64), 48 GiB RAM, macOS Darwin 27.2.0.
- **Baselines**: `ripgrep 16.0.0` (`/opt/homebrew/bin/rg`), BSD `grep 2.6.0-FreeBSD` (`/usr/bin/grep`), BSD `awk 20200816` (`/usr/bin/awk`).
- **Timing method**: `hyperfine` was not installed; measurements ran strictly serially (one command at a time, no parallel jobs) via Python `time.perf_counter_ns()` after warming all files into the OS page cache and running 2 warmup executions (5 for startup, 1 for slow `grep`/`awk`).
  - `sect` and `rg` throughput: **7 timed runs** per case; reported as median GB/s (decimal `1 GB = 10^9 B`), median wall time (ms), and full `[min..max]` GB/s spread.
  - `grep` and `awk` baselines: **5 timed runs** per case.
  - Startup latency: **30 timed runs** per case.
  - Peak RSS: `/usr/bin/time -l` (`maximum resident set size` and `peak memory footprint`, in MiB = `2^20 B`), median of 3 runs (2 runs on the 50–500 MB block-growth sweeps).
- **Output equivalence check**: Every benchmark case in the main tables was SHA-256 verified before timing; all three candidates produced byte-identical output and exit codes on every timed case (and the `awk` one-liner matched `sect` byte-for-byte on `^router bgp 65042$`).

### Shared Inputs (created in `/tmp/sect-perf-bench`, deleted after measurement)

| ID | File | Size (bytes) | Size | Lines | Structure |
|---|---|---:|---:|---:|---|
| **(a)** | `cisco_1gb.cfg` | 990,001,133 | 990.0 MB | 36,203,213 | Realistic Cisco IOS-like config: 82% `interface`, 10% `policy-map`, 5% `router bgp`, 2% `ip access-list`, 1% `router ospf`, blank lines every 17 stanzas; `router bgp 65042` = 495 stanzas (135 KB); unique `--begin`/`--until` markers at 30%/70%. |
| **(b)** | `deep_nesting.cfg` | 199,279,558 | 199.3 MB | 4,849,620 | 20 indentation levels (0..38 spaces), long blocks (~1,900 lines / ~78 KB each), `DEEP_LEAF_TARGET` at depth 19 in 5% of blocks. |
| **(c)** | `long_lines_10kb.cfg` | 198,343,587 | 198.3 MB | 19,500 | ~10.2 KB per line, 5-line stanzas (1 header + 4 indented children); `LONG_LINE_MATCH` / `LONG_CHILD_MATCH` near offset 10,150 in 1% of stanzas. |
| **(d)** | `all_match.cfg` | 248,876,806 | 248.9 MB | 8,200,000 | Every 5-line stanza matches `^interface` (output == 100% of input). |
| **(e)** | `huge_block_500mb.cfg` | 499,955,472 | 500.0 MB | 16,112,005 | Single column-0 header followed by 16.1M indented lines (worst case for `-p`/`-t`); `NEEDLE_AT_START` near line 3 and `NEEDLE_AT_END` on the last line. |
| **(f)** | `cisco_250mb_crlf.cfg` | 248,776,800 | 248.8 MB | 8,776,536 | Bonus CRLF (`\r\n`) copy of `(a)`'s stanza mix to isolate CRLF scanning behavior. |

---

## 3. Benchmark Results

### 3.1 Start-Up Latency (30 runs, warm binary)

| Case | Opus median (spread) | Neon median (spread) | Sol median (spread) | `rg` median (spread) |
|---|---:|---:|---:|---:|
| `--version` | 3.53 ms (1.12 ms) | **3.44 ms** (0.63 ms) | 3.45 ms (1.59 ms) | 4.74 ms (1.67 ms) |
| Empty stdin, literal (`'router bgp 65042'`) | 3.63 ms (1.31 ms) | 3.57 ms (0.94 ms) | **3.56 ms** (1.21 ms) | — |
| Empty stdin, regex (`'[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ 255'`) | 3.79 ms (0.88 ms) | 3.70 ms (0.96 ms) | **3.69 ms** (1.16 ms) | — |

All three candidates start in **3.4–3.8 ms** (~1.2 ms faster than `rg`), thanks to `lexopt`. Opus's dense-DFA compilation adds only **~0.09 ms** on empty regex startup.

### 3.2 Main 1 GB Cisco Config `(a)` — Throughput (7 runs; baselines 5–7 runs; output to `/dev/null`)

Format: **median GB/s** (`[min..max]` GB/s). Bold marks the fastest `sect` candidate.

| Case | Output | Opus | Neon | Sol | `rg` (plain line) | Other Baselines |
|---|---:|---:|---:|---:|---:|---:|
| Literal, few (`'router bgp 65042'`) | 135 KB | **10.19** `[10.09..10.30]` | 9.15 `[9.01..9.24]` | 1.86 `[1.82..1.92]` | 7.71 `[7.58..7.84]` | `grep` 0.166 / `C grep` 0.172 |
| Literal `-F`, few (`-F 'router bgp 65042'`) | 135 KB | 10.85 `[10.72..11.06]` | **11.05** `[10.67..11.22]` | 1.91 `[1.88..1.96]` | 8.10 `[7.82..8.42]` | `C grep -F` 0.171 |
| Literal, 5% (`'router bgp'`) | 60.6 MB | **8.91** `[8.80..9.11]` | 7.09 `[6.94..7.17]` | 1.85 `[1.82..1.91]` | 8.26 `[8.19..8.31]` | — |
| Literal, many (`'interface'`) | 826 MB | **2.61** `[2.43..2.67]` | 1.83 `[1.79..1.90]` | 1.77 `[1.74..1.79]` | 3.71 `[3.66..4.02]` | — |
| Anchored, few (`'^router bgp 65042$'`) | 135 KB | **9.73** `[9.49..9.97]` | 9.57 `[9.45..9.91]` | 2.23 `[2.13..2.25]` | 7.80 `[7.69..7.89]` | `awk` section **0.048** `[0.048..0.048]` |
| Anchored, 5% (`'^router bgp'`) | 60.6 MB | **7.47** `[7.35..7.53]` | 6.28 `[6.06..6.53]` | 2.21 `[2.13..2.22]` | — | — |
| Anchored, many (`'^interface GigabitEthernet'`) | 825 MB | **2.03** `[1.81..2.06]` | 1.38 `[1.36..1.39]` | 1.82 `[1.79..1.86]` | — | — |
| Anchored, many (`'^interface'`) | 825 MB | **2.24** `[2.13..2.28]` | 1.60 `[1.58..1.62]` | 1.86 `[1.83..1.90]` | — | — |
| No-literal regex (`'[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ 255'`) | 143 MB | **2.85** `[2.59..2.98]` | 1.83 `[1.75..1.86]` | 1.16 `[1.09..1.21]` | 2.40 `[2.30..2.48]` | `grep -E` 0.072 `[0.072..0.072]` |
| No-literal sparse (`'... 255\.255\.254'`) | 143 KB | **11.02** `[10.89..11.24]` | 9.72 `[9.48..9.85]` | 1.48 `[1.39..1.55]` | — | — |
| Zero-literal anchored (`'^[a-z]{6} [a-z]{3} [0-9]{5}$'`) | 60.6 MB | **2.32** `[2.15..2.36]` | 0.70 `[0.65..0.71]` | 2.09 `[2.06..2.16]` | 2.13 `[1.98..2.15]` | — |
| `-i` few (`-i 'ROUTER BGP 65042'`) | 135 KB | **5.34** `[5.12..5.57]` | 4.96 `[4.84..5.16]` | 1.12 `[1.06..1.16]` | 4.41 `[4.07..4.68]` | — |
| `-i` 5% (`-i 'ROUTER BGP'`) | 60.6 MB | **4.90** `[4.58..5.12]` | 4.29 `[4.10..4.35]` | 1.09 `[0.89..1.14]` | — | — |
| `-p` 5% (`-p 'activate'`) | 25.7 MB | 2.34 `[2.29..2.37]` | **6.51** `[6.21..6.65]` | 1.38 `[1.30..1.40]` | — | — |
| `-p` few (`-p '255\.255\.254'`) | 851 KB | 2.40 `[2.35..2.43]` | **10.30** `[10.24..10.58]` | 1.14 `[1.12..1.16]` | — | — |
| `-t` 5% (`-t 'activate'`) | 60.6 MB | 2.40 `[2.32..2.46]` | **6.25** `[6.09..6.39]` | 1.43 `[1.27..1.45]` | — | — |
| `-t` few (`-t '255\.255\.254'`) | 851 KB | 2.22 `[2.18..2.28]` | **9.22** `[8.66..9.39]` | 1.07 `[1.06..1.15]` | — | — |
| `-v` drop 82% (`-v '^interface'`) | 165 MB | **2.28** `[2.25..2.34]` | 1.97 `[1.64..2.00]` | 1.96 `[1.92..1.98]` | 1.11 `[1.09..1.14]` | — |
| `-v` drop 0.01% (`-v '^router bgp 65042$'`) | 990 MB | **8.55** `[8.30..8.78]` | 7.60 `[7.28..7.66]` | 1.71 `[1.61..1.74]` | — | — |
| `-c` 5% (`-c '^router bgp'`) | 7 B | **8.73** `[8.62..8.83]` | 7.87 `[7.81..8.01]` | 2.14 `[2.01..2.21]` | 8.91 `[8.37..9.08]` | — |
| `-c` few (`-c '^router bgp 65042$'`) | 4 B | **9.80** `[9.56..9.99]` | 9.61 `[9.55..9.77]` | 2.26 `[2.21..2.30]` | — | — |
| `--include` only (`--include 'remote-as'`) | 8.8 MB | **10.42** `[10.08..10.54]` | 1.71 `[1.69..1.75]` | 2.12 `[1.99..2.17]` | — | — |
| `--include` few (`--include 'router bgp 65042'`) | 10 KB | **10.47** `[10.27..10.71]` | 1.74 `[1.65..1.78]` | 2.14 `[1.95..2.16]` | — | — |
| `--begin` + `--until` (30%–70% range)¹ | 400 MB | **14.45** `[13.89..14.67]` | 3.96 `[3.79..4.10]` | 2.95 `[2.92..2.97]` | — | — |
| `--begin` + `--until` + `-e '^router bgp 65042$'`¹ | 55 KB | **11.42** `[11.27..11.81]` | 4.50 `[4.30..4.59]` | 2.79 `[2.59..2.82]` | — | — |
| `-n` few (`-n '^router bgp 65042$'`) | 169 KB | 7.80 `[7.34..8.22]` | **7.93** `[7.54..8.17]` | 2.23 `[2.15..2.26]` | 7.57 `[7.31..7.69]` | — |
| `-n` 5% (`-n '^router bgp'`) | 75.9 MB | **6.17** `[6.07..6.25]` | 5.46 `[5.40..5.54]` | 2.03 `[1.99..2.05]` | — | — |

¹ `--until` stops reading at 70% of the file (~693 MB read); GB/s is computed over total file size (990 MB) for consistency — effective read throughput on bytes scanned is ~10.1 GB/s for Opus, ~2.8 GB/s for Neon, ~2.1 GB/s for Sol.

### 3.3 File vs Stdin (`cat f | sect`) and `/dev/null` vs Pipe (`| wc -c`) on `(a)`

| Comparison | Pattern / Mode | Opus | Neon | Sol | `rg` |
|---|---|---:|---:|---:|---:|
| File operand -> `/dev/null` | `'^router bgp 65042$'` | **9.73** `[9.49..9.97]` | 9.57 `[9.45..9.91]` | 2.23 `[2.13..2.25]` | 7.80 |
| Stdin (`cat f \| sect`) -> `/dev/null` | `'^router bgp 65042$'` | 2.85 `[2.61..3.46]` | **3.17** `[3.07..3.41]` | 1.71 `[1.68..1.85]` | 3.72 |
| File operand -> `/dev/null` | `'^router bgp'` (5%) | **7.47** `[7.35..7.53]` | 6.28 `[6.06..6.53]` | 2.21 `[2.13..2.22]` | — |
| Stdin (`cat f \| sect`) -> `/dev/null` | `'^router bgp'` (5%) | **3.65** `[3.41..3.87]` | 3.52 `[3.33..3.82]` | 1.95 `[1.81..1.99]` | — |
| File operand -> `\| wc -c` | `'^router bgp 65042$'` (135 KB out) | **9.75** `[9.56..9.86]` | 9.46 `[9.14..9.75]` | 2.30 `[2.26..2.34]` | — |
| File operand -> `/dev/null` | `'^interface'` (825 MB out) | **2.24** `[2.13..2.28]` | 1.60 `[1.58..1.62]` | 1.86 `[1.83..1.90]` | — |
| File operand -> `\| wc -c` | `'^interface'` (825 MB out) | **1.56** `[1.37..1.61]` | 1.22 `[1.20..1.31]` | 1.43 `[1.38..1.45]` | — |

On stdin, macOS POSIX pipe bandwidth (~3.0–3.7 GB/s across `cat | ...`) caps both Opus and Neon (even `rg` caps at 3.72 GB/s). On heavy output piped to `wc -c` (825 MB), pipe write + `wc -c` consumes ~190–200 ms across all candidates, keeping the same ordering (Opus 1.56 > Sol 1.43 > Neon 1.22 GB/s).

### 3.4 Stress Inputs `(b)`–`(e)` & Bonus CRLF `(f)` (7 runs; 5 runs on `huge -t | wc -c`)

| Input | Case | Output | Opus | Neon | Sol | `rg` |
|---|---|---:|---:|---:|---:|---:|
| **(b)** Deep 20-level (199 MB) | Default `'DEEP_LEAF_TARGET'` | 9.3 KB | **10.25** `[10.19..10.64]` | 9.25 `[8.87..9.42]` | 1.80 `[1.77..1.89]` | — |
| **(b)** Deep 20-level (199 MB) | `-p 'DEEP_LEAF_TARGET'` | 17.3 KB | 2.16 `[2.08..2.21]` | **3.44** `[3.26..3.48]` | 1.34 `[1.27..1.38]` | — |
| **(b)** Deep 20-level (199 MB) | `-t 'DEEP_LEAF_TARGET'` | 10.0 MB | 1.90 `[1.86..1.95]` | **3.21** `[2.99..3.28]` | 1.29 `[1.24..1.37]` | — |
| **(c)** 10 KB lines (198 MB) | Default `'LONG_LINE_MATCH'` | 2.0 MB | **9.49** `[9.11..9.71]` | 8.26 `[8.07..8.72]` | 7.93 `[7.81..8.20]` | 7.81 |
| **(c)** 10 KB lines (198 MB) | `-p 'LONG_CHILD_MATCH'` | 2.0 MB | **8.14** `[7.91..8.20]` | 7.50 `[7.38..7.81]` | 7.52 `[6.82..7.66]` | — |
| **(c)** 10 KB lines (198 MB) | `-t 'LONG_CHILD_MATCH'` | 2.0 MB | **8.20** `[7.33..8.29]` | 7.34 `[7.27..7.43]` | 7.30 `[7.22..7.56]` | — |
| **(d)** All-match (249 MB) | `'^interface'` -> `/dev/null` | 249 MB | 1.53 `[1.51..1.55]` | 1.57 `[1.54..1.63]` | **1.85** `[1.81..1.89]` | 2.49 |
| **(d)** All-match (249 MB) | `'^interface'` -> `\| wc -c` | 249 MB | 1.12 `[0.97..1.13]` | 0.99 `[0.95..1.08]` | **1.13** `[1.10..1.15]` | — |
| **(e)** 500 MB block (500 MB) | Default `'NEEDLE_AT_END'` | 23 B | **9.70** `[9.00..10.40]` | 8.62 `[8.05..9.26]` | 2.11 `[2.04..2.16]` | — |
| **(e)** 500 MB block (500 MB) | `-p 'NEEDLE_AT_END'` | 42 B | **1.36** `[1.27..1.47]` | 0.74 `[0.73..0.76]` | 1.04 `[0.99..1.08]` | — |
| **(e)** 500 MB block (500 MB) | `-t 'NEEDLE_AT_END'` -> `/dev/null` | 500 MB | **1.38** `[1.31..1.41]` | 0.58 `[0.49..0.63]` | 0.85 `[0.84..0.89]` | — |
| **(e)** 500 MB block (500 MB) | `-t 'NEEDLE_AT_END'` -> `\| wc -c` | 500 MB | **1.35** `[1.28..1.43]` | 0.67 `[0.67..0.69]` | 0.91 `[0.89..0.94]` | — |
| **(e)** 500 MB block (500 MB) | `-t 'NEEDLE_AT_START'` | 500 MB | **1.58** `[1.45..1.64]` | 0.95 `[0.90..0.97]` | 0.82 `[0.78..0.90]` | — |
| **(f)** CRLF (249 MB) | Literal `'router bgp 65042'` | 34 KB | **8.13** `[7.99..8.31]` | 1.41 `[1.37..1.48]` | 1.62 `[1.56..1.70]` | — |
| **(f)** CRLF (249 MB) | Anchored `'^router bgp 65042$'` | 34 KB | **8.05** `[7.47..8.36]` | 2.17 `[2.07..2.29]` | 1.85 `[1.81..1.89]` | 7.86 (`--crlf`) |
| **(f)** CRLF (249 MB) | Fixed `-F 'router bgp 65042'` | 34 KB | 8.30 `[8.27..8.49]` | **8.32** `[8.19..8.55]` | 1.68 `[1.64..1.72]` | — |
| **(f)** CRLF (249 MB) | `-p '255\.255\.254'` | 213 KB | **1.99** `[1.87..2.04]` | 1.05 `[1.02..1.08]` | 0.91 `[0.89..0.92]` | — |
| **Pathological** (5 MB of `(a)`) | Cross-line `'interface[^Z]*65042'` | 0 B | **0.932** (5.4 ms) | 0.009 (558.9 ms) | 0.657 (7.6 ms) | — |

### 3.5 Peak Resident Memory (`/usr/bin/time -l`, MiB)

#### Across Workloads (median of 3 runs)

| Workload | Opus RSS | Neon RSS | Sol RSS | Notes |
|---|---:|---:|---:|---|
| `(a)` 990 MB default (file) | 2.94 | 2.92 | **2.42** | `rg`: 5.52 MiB |
| `(a)` 990 MB default (stdin pipe) | 2.75 | 2.92 | **2.28** | `rg`: 5.41 MiB |
| `(a)` 990 MB `-v '^interface'` (stdin pipe) | 3.00 | 3.23 | **2.27** | Constant memory |
| `(a)` 990 MB `-p 'activate'` / `-t 'activate'` | 2.92 | 3.02 | **2.42** | Small top-level blocks |
| `(a)` 990 MB `-c` / `-n` / `--include` / `--begin`+`--until` | 2.92–3.48 | 2.97–3.34 | **2.33–2.97** | All <= 3.5 MiB |
| `(b)` 199 MB deep 20-level `-p` | 3.05 | 3.30 | **2.78** | ~78 KB top-level blocks |
| `(c)` 198 MB 10 KB lines (default / `-p`) | 2.92 / 2.98 | 3.03 / 3.12 | **2.44 / 2.53** | 50 KB stanzas fit in chunk |
| `(d)` 249 MB all-match | 3.19 | 3.20 | **2.41** | Constant memory |
| `(e)` 500 MB single block — default | 2.81 | 2.77 | **2.30** | Constant memory |
| `(e)` 500 MB single block — `-p NEEDLE_AT_END` (`/dev/null`) | 841.7 | 928.9 | **805.8** | macOS COW pages un-faulted (see §6) |
| `(e)` 500 MB single block — `-t NEEDLE_AT_END` (`/dev/null`) | **841.7** | 1,345.1 | 1,221.9 | Opus bypasses `BufWriter` to `/dev/null` |
| `(e)` 500 MB single block — `-t NEEDLE_AT_END \| wc -c` | **1,097.4** | 1,345.1 | 1,221.9 | **True emitted RSS** (all pages read) |
| `(e)` 500 MB single block — `-p -c NEEDLE_AT_END` | 841.7 | 928.9 | **741.5** | Sol skips copying block bytes in `-c` |

#### Stdin Constant-Memory Proof (default and `-v`, piped via `head -c N cisco_1gb.cfg | ...`)

| Streamed Input | Opus (default / `-v`) | Neon (default / `-v`) | Sol (default / `-v`) |
|---:|---:|---:|---:|
| 50 MB | 2.62 / 3.00 MiB | 2.78 / 3.23 MiB | 2.17 / 2.27 MiB |
| 200 MB | 2.66 / 3.00 MiB | 2.81 / 3.23 MiB | 2.19 / 2.27 MiB |
| 500 MB | 2.70 / 3.00 MiB | 2.86 / 3.23 MiB | 2.23 / 2.27 MiB |
| 990 MB | 2.73 / 3.00 MiB | 2.91 / 3.23 MiB | 2.28 / 2.27 MiB |

Across a **20x increase** in piped stdin size (50 MB -> 990 MB), RSS stays completely flat (+0.11 MiB drift in default mode, +0.00 MiB in `-v` mode). All three strictly satisfy spec §4.7 constant memory in default and `-v` modes.

#### Single-Block Memory Growth Curve under `-p` / `-t` (prefixes of `huge_block_500mb.cfg`)

| Block Bytes (`B`) | Lines (`L`) | Mode | Opus RSS | Neon RSS | Sol RSS |
|---:|---:|---|---:|---:|---:|
| 47.7 MiB (50 MB) | 1,611,349 | `-p` / `-t` / `-p -c` | 83.5 / 83.4 / 83.5 | 115.3 / 141.6 / 115.3 | 102.9 / 129.0 / **77.7** |
| 95.4 MiB (100 MB) | 3,222,692 | `-p` / `-t` / `-p -c` | 160.6 / 160.6 / 160.6 | 223.1 / 275.3 / 223.1 | 198.4 / 250.4 / **151.4** |
| 238.4 MiB (250 MB) | 8,056,723 | `-p` / `-t` / `-p -c` | 424.1 / 424.1 / 424.1 | 468.3 / 676.5 / 468.3 | 406.7 / 614.8 / **372.7** |
| 476.8 MiB (500 MB) | 16,112,005 | `-p` / `-t` (`/dev/null`) / `-p -c` | 841.7 / **841.7** / 841.7 | 1,032.9 / 1,345.1 / 928.9 | 805.8 / 1,221.9 / **741.5** |
| 476.8 MiB (500 MB) | 16,112,005 | `-t \| wc -c` (all pages faulted) | **1,097.4** | 1,345.1 | 1,221.9 |

---

## 4. Rankings

### Speed Ranking
1. **`i01-opus`** — Fastest in **35/47** cases; leads by 1.4x–6.1x on dense matches, no-literal/zero-literal regexes, `--include`, `--begin`+`--until`, huge blocks, and CRLF. Only significant deficit is LF multi-block `-p`/`-t`.
2. **`i01-neon`** — Fastest in **10/47** cases; leads by 1.6x–4.3x on LF multi-block `-p`/`-t` and edges Opus by 1.8% on `-F`, but has severe architectural cliffs on CRLF (5.8x slower), `--include` (6.1x slower), `--begin`+`--until` (3.7x slower), anchored zero-literal regex (3.3x slower), huge single blocks (2.4x slower), and cross-line regexes (103x slower).
3. **`i01-sol`** — Fastest in **2/47** cases (`all_match.cfg` 100% `^prefix`); consistent 1.7–2.2 GB/s everywhere, but lacks whole-buffer search so it trails Opus by 4.5x–6x on sparse/moderate workloads.

### Memory Ranking
1. **`i01-opus`** — Best worst-case `-p`/`-t` scaling (`O(B + 40·L)`, **1,097 MiB** emitted vs Neon's 1,345 MiB and Sol's 1,222 MiB on 500 MB `-t`), clean power-of-two chunk growth, and constant **2.6–3.5 MiB** in streaming modes.
2. **`i01-sol`** — Lowest constant-memory baseline (**2.2–3.0 MiB**, ~0.5 MiB below Opus) and best `-p -c` (**741 MiB**, skips block bytes), second on emitted `-t` (`O(B + 48·L_nb)`, **1,222 MiB**).
3. **`i01-neon`** — Highest RSS in both streaming (**2.8–3.3 MiB**) and `-p`/`-t` (`O(B + 56·L)`, **1,345 MiB** emitted, plus non-power-of-two line-by-line `Vec` doubling up to 832 MiB virtual capacity on a 477 MiB block).

---

## 5. Hot-Path Comparison & Why the Numbers Differ

| Dimension | `i01-opus` | `i01-neon` | `i01-sol` |
|---|---|---|---|
| **Read strategy** | 256 KiB `Vec<u8>`, raw `read()`, `memrchr(b'\n')` on new bytes only, `copy_within` partial tail (`text.rs:52-97`) | 256 KiB `Vec<u8>`, raw `read()`, `memrchr(b'\n')` over full `..valid_len`, `copy_within` (`text.rs:10,50-94`) | 128 KiB `BufReader::fill_buf()`, `memchr_iter(b'\n')`, per-split-line `partial` Vec (`lib.rs:17,61`, `text.rs:56-89`) |
| **Regex / literal engine** | `regex-automata` `meta::Regex` (default features: **`dfa-build` dense DFA enabled**) + `without_lf` HIR rewrite (`matcher.rs:68-131,219-246`) | `regex::bytes::Regex` (only **`hybrid` lazy DFA**, no `dfa-build`) + `memmem::Finder` for `-F` (`matcher.rs:16-88`) | `Compiled::Prefix/Suffix/Exact/Substring(memmem)` for plain literals + `regex::bytes::Regex` per-line (`matcher.rs:34-70`) |
| **Whole-buffer search** | Unified `LineSearch` used in **Default, `-v`, `--begin`, `--until`, `--include`, `--exclude`, and `Blocks` (cached)** (`matcher.rs:134-213`, `text.rs:131,146,265,443`, `sink.rs:143,156`) | `ChunkPrefilter` used in **Default, `-v` (bulk only), `--begin`, and `-p`/`-t` (non-inverted, no `--until`)**; **NOT** in `--until`, `--include`, `--exclude`, or CRLF regex (`matcher.rs:154-177`, `text.rs:361,422,477`) | **None** — splits every line with `memchr_iter(b'\n')` and tests `is_match` per line (`text.rs:69,170,295`) |
| **Double matching** | **No** (when `!confirm && m.end() <= start + c.len()`, `LineSearch` trusts the scan match directly, `matcher.rs:205-206`) | **Yes** (`search_chunk` finds candidate, then `feed_default`/`feed_block` runs `sec.is_match(content)` again, `text.rs:467,650,741`) | N/A (single per-line test) |
| **CRLF handling** | Keeps whole-buffer scan! `Look::EndLF` builds a second `Look::EndCRLF` regex + candidate confirm only if chunk has `\r` (`matcher.rs:87-92,111`) | Scans **every** chunk with `memchr(b'\r', chunk)` (`text.rs:781`); if **any** `\r` exists, disables `RegexNoCr` completely (`matcher.rs:168-170`) | Strips `\r\n` per line (`sink.rs:6-11`) |
| **Output buffering & bulk emission** | 128 KiB `BufWriter`; bulk `write_all(&chunk[run..stop])` per section/unmatched run (`lib.rs:106`, `text.rs:277,343,365,538`, `sink.rs:228-241`) | 256 KiB `BufWriter`; bulk `emit_raw_chunk` **only** for unmatched `-v` skips and no-section fast path; **per-line `emit_line`** inside sections and selected blocks (`sink.rs:5,107,145`, `text.rs:255-284,641,654`) | 128 KiB `BufWriter`; strictly per-line `sink.line()` (`lib.rs:17,65`, `sink.rs:68-101`) |
| **Block (`-p`/`-t`) buffering** | Per-line `BlockLine` (40 B), bulk `owned.extend_from_slice(&chunk[base..])` per chunk, zero-copy `tail` for single-chunk blocks, no col-0 block skip (`text.rs:402-551`) | Per-line `BlockLine` (56 B), per-line `bytes.extend_from_slice(raw)`, **SIMD col-0 block skip** (`find_last_col0_nonblank`), but re-runs `is_match` on trailing lines after `ChunkHit::None` (`text.rs:158-299,486-568`) | Per-nonblank `Header` (48 B), per-line `bytes.extend_from_slice(raw)`, **skips copying `bytes` in `-c`**, no block prefilter (`text.rs:186-304`) |

### Concrete Explanations for the Biggest Gaps

1. **Why Opus beats Neon by 11% on LF literal regex (`10.19` vs `9.15 GB/s`), yet trails by 1.8% on `-F` (`10.85` vs `11.05 GB/s`)**:
   For regexes without `$`, Opus sets `Scan::Lines(None)` (`i01-opus/src/matcher.rs:91,112`) and never scans chunks for `\r`. Neon's `get_has_cr` (`i01-neon/src/text.rs:777-782`) calls `memchr(b'\r', chunk)` on **every** 256 KiB chunk whenever `RegexNoCr` is active — adding an extra full 1 GB pass over memory (~10 ms). Under `-F`, Neon's `ChunkPrefilter::Fixed` skips the `\r` check (`matcher.rs:141-143`) and reaches 11.05 GB/s.
2. **Why Opus beats Neon by 3.3x on `^[a-z]{6} [a-z]{3} [0-9]{5}$` (`2.32` vs `0.70 GB/s`)**:
   Confirmed via `cargo tree -e features -i regex-automata`: Opus depends directly on `regex-automata` with default features, enabling `dfa-build`/`dfa-search` (dense accelerated DFA), whereas `regex = "1"` in Neon/Sol only enables `hybrid` (lazy DFA, no state acceleration). For `(?m)^...`, the dense DFA accelerates its start state with `memchr(b'\n')` (jumping line-to-line at 2.3–2.6 GB/s, even beating `rg`'s 2.13 GB/s). Without `dfa-build`, Neon's multi-line lazy DFA steps byte-by-byte across all 990 MB at 0.70 GB/s — actually **1.5x slower** than Neon's own per-line loop (`(?m)^...` disabling prefilter ran at 1.05 GB/s)!
3. **Why Neon beats Opus by 2.6x–4.3x on LF multi-block `-p`/`-t` (`10.30` vs `2.40 GB/s`)**:
   Neon's Fast Path 3 (`i01-neon/src/text.rs:477-568`) scans the 256 KiB chunk with `search_chunk` first and jumps directly to the last column-0 non-blank line before each hit (`find_last_col0_nonblank`, `text.rs:810-837`), completely bypassing line splitting, indentation parsing, stack ops, and `BlockLine` pushes for all unmatched blocks. Opus (`i01-opus/src/text.rs:446-496`) parses every line's `line_end`, `indent`, stack push/pop, and `BlockLine` even in blocks with zero matches.
4. **Why Opus beats Neon by 1.8x–2.4x on the 500 MB single block `-p`/`-t` (`1.38` vs `0.58 GB/s`)**:
   When a block spans all 500 MB (no column-0 lines to skip to), Neon's `ChunkHit::None` branch (`i01-neon/src/text.rs:516-522`) falls into `while pos < chunk.len() { self.feed_block(...) }`, which calls `sec.is_match(content)` **16.1 million times** despite `search_chunk` having just proved the chunk has zero matches! Neon also copies `bytes` line-by-line (16.1M `extend_from_slice` calls), uses a 56-byte `BlockLine`, and flushes `-t` via 16.1M individual `sink.emit_line` calls (`text.rs:235-287`). Opus caches `LineSearch::find` (O(1) per line when no match in chunk, `matcher.rs:152-154`), appends chunk bytes once per 256 KiB (`text.rs:497`), and emits the entire 500 MB block in one `sink.lines` call (`text.rs:545`).
5. **Why Opus beats Neon by 6.1x on `--include` (`10.42` vs `1.71 GB/s`) and 3.65x on `--begin`+`--until` (`14.45` vs `3.96 GB/s`)**:
   Opus reuses `Matcher::lines` whole-buffer scanning inside `Sink::lines` (`i01-opus/src/sink.rs:143,156`) and for both `--begin` and `--until` (`i01-opus/src/text.rs:131,146`). Neon disables all chunk prefilters whenever `--until` is set (`i01-neon/src/text.rs:415,424,480`) and has no chunk prefilter in `Sink` for `--include`/`--exclude` (`i01-neon/src/sink.rs:75,117-126`), falling back to per-line `is_match` across 36M lines.
6. **Why Opus beats Neon by 3.7x–5.8x on CRLF files (`8.13` vs `1.41 GB/s`)**:
   Neon's `RegexNoCr` bails out to per-line matching if any `\r` appears anywhere in the chunk (`i01-neon/src/matcher.rs:168-170`). Opus keeps full whole-buffer scanning on CRLF via `without_lf` + `Look::EndCRLF` (`i01-opus/src/matcher.rs:87-92,111,205`), beating even `rg --crlf` (8.05 vs 7.86 GB/s).
7. **Why Neon hits a 103x cliff on cross-line regexes (`interface[^Z]*65042`: 559 ms vs Opus 5.4 ms on 5 MB)**:
   Because Neon does not strip `\n` from negated character classes in `RegexNoCr`, `interface[^Z]*65042` matches from line 1 across hundreds of lines to the end of the chunk; Neon rejects line 1 via single-line `is_match`, advances by 1 line, and re-scans the entire remaining chunk -> **O(lines^2)** per chunk! Opus's `without_lf` (`i01-opus/src/matcher.rs:225-232`) removes `\n` from every `Class` and `Literal` at compile time, making cross-line matches impossible.
8. **Why Sol beats Opus on `all_match.cfg` (`1.85` vs `1.53 GB/s`) — Opus's second weak point**:
   On 1.64M tiny 5-line stanzas where every header matches `^interface`, Sol's `Compiled::Prefix(b"interface")` (`i01-sol/src/matcher.rs:66,113`) executes a single 9-byte `starts_with` per header. Opus calls `search.find(at)` -> `meta::Regex::find(Input::new(hay).range(at..))` + `memrchr` + `line_end` 1.64M times (`i01-opus/src/text.rs:273`, `matcher.rs:194-200`), even when `m.start() == at`! On `a_lit_many` / `a_anchored_many` where output is 825 MB, Opus still beats Neon by 1.43x–1.47x because Opus writes whole sections in one `write_all` whereas Neon double-matches and writes line-by-line.
9. **Why `sect` (Opus) beats `rg` on sparse scans (`10.19` vs `7.71 GB/s`)**:
   On a single 1 GB file in page cache, Opus reads sequential 256 KiB buffers with `read()` and runs `meta::Regex::find` directly over each warm L2-resident 256 KiB buffer with zero per-line dispatch when no section is open, while `rg` incurs slightly higher per-invocation setup/mmap/page-fault/line-sinking overhead on macOS (~31 ms delta on 990 MB).

---

## 6. Correctness Audit of Performance Shortcuts

We audited every performance shortcut in all three engines against `spec.md` §§3–5:

### 6.1 Proved Spec Bug in `i01-neon`: Silent Drop of Zero-Width Matches at EOF Without Trailing LF

- **Shortcut**: `i01-neon/src/matcher.rs:73,182-188` enables whole-chunk `RegexNoCr` whenever `!pat.is_empty() && !pat.contains("\\A"|...|"("?) && !re.is_match(b"")`, and `i01-neon/src/text.rs:376,448,527` drops any `ChunkHit::At(rel)` where `pos + rel >= chunk.len()`.
- **Why it breaks the spec**: Spec §4.1 states *"A last line without LF is a line"*. Patterns like `\b$` and `\b{end}` do **not** match `b""` (so `!re.is_match(b"")` passes), yet match zero-width at byte offset `chunk.len()` on an unterminated final line. Neon treats `abs == chunk.len()` as out-of-bounds and silently discards the match (or in `-v`, wrongly outputs the matched line!).
- **Reproducers** (all verified against all three binaries):
  ```sh
  printf 'foo' | sect '\b$'            # Opus: rc=0 "foo" | Sol: rc=0 "foo" | Neon: rc=1 ""  (BUG)
  printf 'foo' | sect -v '\b$'         # Opus: rc=1 ""    | Sol: rc=1 ""    | Neon: rc=0 "foo" (BUG)
  printf 'foo' | sect '\b{end}'        # Opus: rc=0 "foo" | Sol: rc=0 "foo" | Neon: rc=1 ""  (BUG)
  printf '!\n  foo' | sect -p '\b$'    # Opus: rc=0 "!\n  foo" | Sol: rc=0  | Neon: rc=1 ""  (BUG)
  printf '!\n  foo' | sect -t '\b$'    # Opus: rc=0 "!\n  foo" | Sol: rc=0  | Neon: rc=1 ""  (BUG)
  printf 'foo' | sect --begin '\b$'    # Opus: rc=0 "foo" | Sol: rc=0 "foo" | Neon: rc=1 ""  (BUG)
  printf '!\nfoo' | sect -c '\b$'      # Opus: rc=0 "1\n" | Sol: rc=0 "1\n" | Neon: rc=1 "0\n" (BUG)
  ```
- **Also checked and cleared in Neon**:
  - `ancestor_already_selected` (`text.rs:731-750`): **Cleared**. Every ancestor on `stack` strictly encloses `parent_idx`'s section, so skipping a nested match under `-p`/`-t` without `-n` preserves the union and maximal section count.
  - `find_last_col0_nonblank` (`text.rs:810-837`): **Cleared**. Any non-blank column-0 line strictly closes any prior block (even a prior indented top-level block), and lone `\r` at column 0 is handled correctly (`text.rs:828`).
  - Cross-line matches in `RegexNoCr` (`a\sb`, `a[^x]*b`): **Cleared for correctness** (advancing only to `line_end(m.start())` and re-checking `is_match` prevents false positives and false negatives), **but** causes the 103x O(N^2) performance cliff shown in §3.4.

### 6.2 Proved Narrow Regex-Flag Leak in `i01-opus`: `(?R)` Activates CRLF Anchors Without `(?m)`

- **Shortcut**: `i01-opus/src/matcher.rs:68-72` parses every user pattern with `ParserBuilder::new().utf8(false).multi_line(true)` so `^`/`$` become `Look::StartLF`/`Look::EndLF` for its whole-buffer scan.
- **Why it breaks the spec**: Spec §3 specifies `regex::bytes` (where `multi_line` is `false` by default, so `(?R)` has no effect unless `(?m)` is also enabled), and spec §4.1 states only a CR *immediately before LF* is part of the line ending (an internal `\r` in `a\rb\n` is ordinary line content). Because Opus secretly enables `multi_line(true)`, adding `(?R)` turns `^`/`$` into `Look::StartCRLF`/`Look::EndCRLF`, wrongly matching around internal `\r` bytes.
- **Reproducers**:
  ```sh
  printf 'a\rb\n' | sect '(?R)a$'      # Neon: rc=1 "" | Sol: rc=1 "" | Opus: rc=0 "a\rb\n" (BUG)
  printf 'a\rb\n' | sect '(?R)^b'      # Neon: rc=1 "" | Sol: rc=1 "" | Opus: rc=0 "a\rb\n" (BUG)
  printf 'a\rb\n' | sect '(?R:a$)'     # Neon: rc=1 "" | Sol: rc=1 "" | Opus: rc=0 "a\rb\n" (BUG)
  ```
- **Also checked and cleared in Opus**:
  - `without_lf` (`matcher.rs:219-246`): **Cleared**. Removing `\n` from literals and character classes is exact on single-line content and prevents cross-line matches (`a\nb`, `a\sb`, `(?s)a.b`, `a[^x]*b`).
  - `scan_from` empty matches at EOF (`matcher.rs:195-208`): **Cleared**. Correctly distinguishes trailing empty match after final `\n` (`start == hay.len()`) from `\b$` on an unterminated final line (`start < hay.len()`).
  - `Look::EndCRLF` candidate scan on CRLF (`matcher.rs:87-92,111,205`): **Cleared**. Every `EndLF` match on `content(line)` is a `EndCRLF` match on `line` (including double-CR `a\r\r\n` and no-LF EOF), and `confirm = true` re-validates on `content(line)`.
  - `-t` `lines.first()` check (`text.rs:471`): **Cleared**. Leading blank lines are flushed before the first non-blank line pushes into `lines[0]`.

### 6.3 `i01-sol`: Cleared

- `Compiled::literal` (`i01-sol/src/matcher.rs:44-70`) restricts to safe literal ASCII characters (`alphanumeric | ' ' | '\t' | '-' | '_' | '/' | ':'`) with optional `^`/`$` and tests per-line `body(raw)` only. No whole-buffer shortcuts, no flag leaks, no indentation skips. **All suspicions cleared.**

---

## 7. Memory Analysis & Exact Growth Rules

1. **Default & `-v` modes on stdin (Spec §4.7)**: Confirmed **O(1) constant memory** across 50 MB -> 990 MB piped stdin for all three implementations:
   - **Sol**: **2.17–2.28 MiB** (`128 KiB BufReader + 128 KiB BufWriter + pending blanks + longest split line`).
   - **Opus**: **2.62–3.00 MiB** (`256 KiB read buf + 128 KiB BufWriter + pending blanks + longest line`).
   - **Neon**: **2.78–3.23 MiB** (`256 KiB read buf + 256 KiB BufWriter + pending blanks + longest line`).
   - All three also bound extra memory only by pending blank runs inside an open section (and single line length > 256 KiB), exactly as spec §4.7 permits.
2. **Exact Growth Rule under `-p` and `-t`** for a top-level block of **`B` bytes**, **`L` total lines**, and **`L_nb` non-blank lines** (plus `Vec` doubling virtual headroom up to `2x`):
   - **Opus**: **`O(B + 40·L)`** resident bytes (`owned: Vec<u8>` + `lines: Vec<BlockLine>` where `size_of::<BlockLine>() == 40`: `start(8) + indent: Option<usize>(16) + last(8) + matched(1) + selected(1) + pad(6)`). For single-chunk blocks (`<= 256 KiB`), `owned` is **0 bytes** (zero-copy slice borrow, `text.rs:512-513`). On `huge_block_500mb.cfg` (`B = 476.8 MiB`, `L = 16.11M`): theoretical `476.8 + 614.6 = 1,091.4 MiB`, measured emitted RSS (`-t | wc -c`) = **`1,097.4 MiB`**.
   - **Sol**: **`O(B + 48·L_nb)`** in normal/`-v` modes, and **`O(48·L_nb)` in `-c` mode** (`bytes` is not copied when `config.count` is true, `text.rs:218`; `size_of::<Header>() == 48`: `column: u128(16) + number: u64(8) + start(8) + end(8) + matched(1) + selected(1) + pad(6)`; blank lines add 0 `Header` entries). On 500 MB: theoretical `476.8 + 737.6 = 1,214.4 MiB` (`737.6 MiB` in `-c`), measured = **`1,221.9 MiB`** (`741.5 MiB` in `-c`).
   - **Neon**: **`O(B + 56·L)`** resident bytes (`bytes: Vec<u8>` + `lines: Vec<BlockLine>` where `size_of::<BlockLine>() == 56`: `line_no(8) + start(8) + end(8) + content_end(8) + indent: Option<usize>(16) + matched(1) + selected_header(1) + pad(6)`). On 500 MB: theoretical `476.8 + 860.5 = 1,337.3 MiB`, measured = **`1,345.1 MiB`**.
3. **Note on macOS `/dev/null` RSS artifact**: In Table 3.5, `-p` to `/dev/null` reports lower RSS than `-t | wc -c` on all three candidates (Opus 842 vs 1,097 MiB; Neon 929 vs 1,345 MiB; Sol 806 vs 1,222 MiB) because macOS `libmalloc` `realloc` uses `mach_vm_copy` (COW remap) when doubling large `Vec<u8>` buffers; pages in the remapped prefix are not faulted back into pmap unless read during emission. Opus's `-t > /dev/null` stays at 842 MiB because Opus writes the whole 500 MB block in one `write(1, ptr, 500MB)` call bypassing `BufWriter`, and `/dev/null` never reads the user buffer; piping to `wc -c` faults all pages and reveals the true `B + 40·L = 1,097 MiB` working set.

---

## 8. Proposed Optimizations for `i01-opus` (Ordered by Expected Gain)

*(Prerequisite correctness fix, ~10 lines: in `i01-opus/src/matcher.rs:68-74`, parse first with `multi_line(false)` or detect `(?R)` without `(?m)` so `(?R)a$` does not activate `Look::EndCRLF` on internal `\r`.)*

1. **Port column-0 block-skip prefilter to `Blocks::chunk` (`i01-opus/src/text.rs:436-499`)** — **Expected gain: 2.5x–4.5x on multi-block `-p`/`-t` (2.3 -> ~9–10+ GB/s on LF, 2.0 -> ~7+ GB/s on CRLF!)**
   - When `!self.invert` and the current block has no selection yet (or after draining a selected block), use Opus's existing `search.find(at)` (which already works on CRLF!) to jump to the next matching line, then use `memrchr(b'\n')` backwards (`find_last_col0_nonblank`) to locate the nearest column-0 non-blank line at or before the hit and discard earlier unselected blocks without ever parsing their lines.
   - Bonus: unlike Neon, Opus's `LineSearch` works on CRLF too AND caches `find()`, so it avoids Neon's CRLF cliff and huge-block re-matching bug!
2. **Compact `BlockLine` from 40 B to 16 B (or 24 B) + skip copying `owned` in `-c` (`i01-opus/src/text.rs:402-412,497`)** — **Expected gain: -35% to -55% peak RSS on large `-p`/`-t` blocks (1,097 MiB -> ~720 MiB emitted, ~260 MiB in `-c`), +15–25% throughput on `huge_block_500mb` (less L2/DRAM traffic)**
   - Replace `indent: Option<usize>` (16 B) with `u32` using `u32::MAX` sentinel for blank (or saturating `u32`, 4 B; fallback only if indent >= `u32::MAX`), pack `matched` + `selected` into 2 bits of a `u32` flags/indent word, and store `last: u32` (line index within block) + `start: usize` (or `u64` offset) -> **`16 bytes` per `BlockLine`** (2.5x smaller than 40 B!).
   - When `!self.emit` (`-c` section counting), skip `self.owned.extend_from_slice(...)` completely (saving 477 MiB on a 500 MB block, beating Sol's 741 MiB down to ~260 MiB!).
3. **Fast prefix/literal check & avoid redundant `memrchr` when `m.start() == at` (`i01-opus/src/matcher.rs:194-200`, `text.rs:273`)** — **Expected gain: +25–35% on `all_match.cfg` (`1.53 -> ~2.0+ GB/s`) and +10–15% on dense anchored matches (`^interface`)**
   - For simple single case-sensitive `^prefix` / `literal` patterns (like Sol's `Compiled::Prefix`), test `chunk[at..].starts_with(prefix)` before entering `meta::Regex::find` when scanning immediately after closing a section; if it matches at `at`, skip `meta::Regex::find` and `memrchr` completely.
   - Even for general regexes in `scan_from`, skip `memrchr` whenever `m.start() == at` (already at a line start) and pass `m.end()` instead of `m.start()` to `line_end` (since `without_lf` guarantees `m.start()..m.end()` contains no `\n`).
4. **Skip `indent()` byte-by-byte loop inside open sections with leading-byte fast path (`i01-opus/src/lines.rs:29-39`, `text.rs:298`)** — **Expected gain: +10–20% on dense matches (`a_lit_many`, `all_match.cfg`, `huge_block`)**
   - When `header == 0` (the 95%+ common case in configs/logs: top-level column-0 section), a line continues the section iff its first byte is `b' '` or `b'\t'` and it is non-blank — and if `line[0] != b' ' && line[0] != b'\t' && line[0] != b'\n' && line[0] != b'\r'`, the section ends immediately in **1 byte comparison** without scanning or computing full indent width!
5. **Fast `-v` / dense `BufWriter` sizing & `Stream` bulk run with `-n`** — **Expected gain: +5–10% on `-n` dense (`6.17 -> ~6.6 GB/s`) and heavy-output pipes**
   - Bump `BufWriter` from 128 KiB to 256 KiB (aligning with the 256 KiB read chunk) and format `N:` / `N-` + `line` into a single contiguous write or unchecked scratch buffer instead of 3 separate `write_all` calls per line (`i01-opus/src/sink.rs:247-250`).

---

## 9. Proposed Milestone 1 Performance Targets (Pass / Fail Gates)

Baseline machine reference: Apple M5 Pro (arm64, warm page cache, single-threaded, decimal GB/s = `10^9 B/s`). Portable CI gates should use **both** the relative-to-`rg` ratio (hardware-independent) and absolute floors on the reference machine.

| Metric / Workload | Input | Proposed M1 Target (Pass / Fail) | `i01-opus` Today | Status |
|---|---|---|---:|---|
| **Start-up latency (`--version`)** | none | **<= 5.0 ms** median (and <= `rg --version`) | 3.53 ms | Pass |
| **Start-up latency (empty stdin, regex)** | `/dev/null` | **<= 6.0 ms** median | 3.79 ms | Pass |
| **Sparse literal scan** (`'router bgp 65042'`) | 1 GB Cisco | **>= 8.0 GB/s** AND **>= 1.0x `rg`** | 10.19 GB/s (1.32x `rg`) | Pass |
| **Anchored sparse scan** (`'^router bgp 65042$'`) | 1 GB Cisco | **>= 8.0 GB/s** AND **>= 1.0x `rg`** | 9.73 GB/s (1.25x `rg`) | Pass |
| **Dense literal / all-match** (`'^interface'`) | 1 GB Cisco / 250 MB all-match | **>= 1.8 GB/s** (Cisco 82%) / **>= 1.5 GB/s** (100% all-match) | 2.24 / 1.53 GB/s | Pass |
| **No-literal regex** (`'[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ 255'`) | 1 GB Cisco | **>= 2.2 GB/s** AND **>= 0.9x `rg`** | 2.85 GB/s (1.19x `rg`) | Pass |
| **Zero-literal anchored regex** (`'^[a-z]{6} [a-z]{3} [0-9]{5}$'`) | 1 GB Cisco | **>= 1.8 GB/s** AND **>= 0.9x `rg`** | 2.32 GB/s (1.09x `rg`) | Pass |
| **Case-insensitive (`-i`) sparse** | 1 GB Cisco | **>= 4.5 GB/s** AND **>= 1.0x `rg -i`** | 5.34 GB/s (1.21x `rg`) | Pass |
| **Parent / Top (`-p` / `-t`) sparse multi-block** | 1 GB Cisco | **>= 6.0 GB/s** (post-Opt #1; **>= 2.0 GB/s** pre-Opt #1) | 2.40 / 2.22 GB/s | Needs Opt #1 |
| **Parent / Top (`-p` / `-t`) 500 MB single block** | 500 MB block | **>= 1.2 GB/s** (both `/dev/null` and `\| wc -c`) | 1.36 / 1.35 GB/s | Pass |
| **Range (`--begin` + `--until`) & `--include` only** | 1 GB Cisco | **>= 8.0 GB/s** (`--include`), **>= 10.0 GB/s** (range) | 10.42 / 14.45 GB/s | Pass |
| **CRLF sparse regex** (`'^router bgp 65042$'`) | 250 MB CRLF | **>= 6.0 GB/s** AND **>= 0.85x `rg --crlf`** | 8.05 GB/s (1.02x `rg`) | Pass |
| **Cross-line regex** (`'interface[^Z]*65042'`) | 5 MB slice | **>= 0.5 GB/s** (no O(N^2) blowup) | 0.93 GB/s | Pass |
| **Streaming RSS (default & `-v`, 1 GB stdin)** | 1 GB stdin | **<= 5.0 MiB** peak RSS; **<= 0.5 MiB** growth from 50 MB to 1 GB | 2.73 / 3.00 MiB (+0.11 MiB) | Pass |
| **Worst-case `-p`/`-t` RSS (500 MB / 16.1M lines)** | 500 MB block | **<= `1.05·B + 48·L`** (<= 1,250 MiB); **<= `1.05·B + 24·L`** post-Opt #2 (<= 870 MiB) | 1,097 MiB (`B + 40·L`) | Pass |
