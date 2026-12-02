# Scanner audit fixes

Branch `simnv/hl11-scanners` starts at `eb41015`. The branch has no new dependency, regex scanner or unsafe code.

| Finding | Commit | Change and regression test |
|---|---|---|
| H-1 / S1 | `7fa7398` | Read a quoted value before scanning its whitespace field, unless a secret mode needs the field. The VRP and Comware test counts word bytes and checks that all 4,096 quotes get string spans. It counted 25,171,974 word bytes before the fix. |
| I-1 items 1 and 2 | `af3466d` | Require an interface number before the VRP span includes the separator. Use the actual command remainder after Junos prefixes. Tests cover a trailing space, a valid spaced interface and prefixed Junos commands. |
| S5 | `fdf88a8`, `85b4c0d` | Give each opening bracket one slot. Paint complete links in opening order. The test checks the outer link style and counts visits for nested and adjacent links. It counted 153,212 visits before the fix, against a limit of 10,240. |
| S3 | `f6c6f06`, `c4ec360` | Store at most 1,024 structured container frames or Markdown list columns. Tests check retained capacity, the fallback and recovery. The compact TOML test checks that an inner array close does not end the fallback early. |
| L-3 | `66d08fe`, `e2cda47` | Keep input escapes outside all generated styles. Test the neon fixture in every syntax with and without a hit. Other cases cover C1, DCS, a charset escape and an OSC across output lines. |
| S2 | `88bbd84` | Prefilter skipped blocks or lines. Use the existing state transition when a prefilter cannot rule out a change. The IOS work counter goes from 16,384 scanner calls to zero for the test block. A second test compares the spans after every complete-line split in all 18 syntax fixture sets. |

Structured scanners count excess containers without storing their frames. They resume syntax styles after enough containers close. A new JSON Lines record resets the state. A YAML document marker outside quotes can also reset it. Markdown resumes at a known indentation or when the quote container ends. Hit ranges are separate from scanner styles.

The renderer passes source escape bytes through. It does not sanitize them. It keeps its state across lines sent to the writer. It suppresses a line reset, number style or file header style if that style would fall inside a source sequence. Converted output already escapes C1 characters in its serializers.

## Sparse gate

Use the release build on macOS arm64 with Rust 1.100.1. Send stdout to `/dev/null`. Time nine runs after two warm-up runs per command. Alternate the order. The times are wall-clock medians in milliseconds. Divide the off time by the on time to get retained throughput.

IOS uses the 990,000,142-byte M1 file from `scripts/make-gate-inputs.py` and the pattern `^router bgp 65042$`. The other text syntaxes use about 192 MB of syntax-specific records with one hit in 10,000 records. The structured rows use the 250 MB files from `scripts/make-structured-inputs.py` and the pattern `needle`.

The commands use an explicit syntax. The off command uses `--highlight never --color always`. The on command uses `--highlight always --theme sect-dark`.

Use [11-scanners-gate.py](11-scanners-gate.py) to repeat the run. Give it the base binary, the candidate binary, the M1 file and the structured fixture directory.

| Syntax | Off (ms) | On (ms) | Retained |
|---|---:|---:|---:|
| ios | 132.68 | 228.46 | 58.1% |
| iosxe | 25.40 | 43.73 | 58.1% |
| nxos | 25.36 | 43.85 | 57.9% |
| iosxr | 25.61 | 43.42 | 59.0% |
| eos | 25.54 | 44.15 | 57.8% |
| vrp | 25.50 | 38.84 | 65.6% |
| comware | 25.54 | 38.97 | 65.5% |
| junos | 26.05 | 61.85 | 42.1% |
| routeros | 25.67 | 56.25 | 45.6% |
| fortios | 25.57 | 72.53 | 35.3% |
| sros | 25.16 | 61.33 | 41.0% |
| markdown | 25.51 | 66.21 | 38.5% |
| text | 25.91 | 25.62 | 101.1% |
| json | 379.12 | 470.36 | 80.6% |
| jsonl | 91.70 | 91.39 | 100.3% |
| yaml | 1325.52 | 1697.14 | 78.1% |
| toml | 1224.46 | 1598.09 | 76.6% |
| xml | 1043.81 | 1258.06 | 83.0% |

Only text, JSON, JSON Lines and XML meet 80% in this run. Do not waive the gate for the other syntaxes.

In a separate five-run check, the base IOS run took 107.04 ms off and 1,410.14 ms on. It retained 7.6%.

The IOS regression test shows that skipped blocks without markers no longer call the full scanner. The prefilter still makes separate searches for quotes and two command words. A single pass for candidate detection, or reuse of the text producer's existing search pass, is the next optimization to test.

## Highlighting off

Compare the base and candidate release binaries with `--highlight never` and stdout redirected. Use the same files, search and run order for each pair.

| Benchmark | Base (ms) | Candidate (ms) | Retained |
|---|---:|---:|---:|
| M1 literal | 93.70 | 94.15 | 99.5% |
| M1 anchored | 106.39 | 107.18 | 99.3% |
| M2 JSON | 314.78 | 319.54 | 98.5% |

The off-path medians differ by at most 1.5% in this run.

## Verification

- `cargo test -j 4 --offline -- --test-threads=4` passed. It ran 456 tests, including the PTY tests. Eight existing tests were ignored.
- `cargo clippy --all-targets -j 4 --offline -- -D warnings`, `cargo fmt --check` and `python3 scripts/generate-third-party-notices.py --check` passed.

## Context gate round

The branch fast-forwarded to `56aa470`, the gate-round brief on top of `bd91025`. Both release builds include the removal of the terminal query. The candidate code is `3b8af9b`.

The network scanners search skipped bytes for candidates. They use the full line state machine on candidate lines. IOS, VRP and Junos keep a cursor for each independent marker search. This prevents a false positive in one search from restarting another search. The quote scanners can pass a complete quote pair on the same line without running the lexer. RouterOS also checks for a line ending after a backslash before it runs the lexer.

Markdown keeps only the last neutral line of an unindented run. It uses that line to set the paragraph and pipe flags. It searches for comment and fence terminators across the chunk. A top-level fence with no indentation passes complete runs to its inner scanner. The full block state still matters for lists, tables and nested containers. A lazy continuation can keep an earlier list open, so the last line alone cannot recover the list state.

YAML uses one pass for line breaks, colons and hash marks. It keeps the existing exact summary for simple block fields. The summary still depends on the state at the start of the line. For example, the same indented field can set a different minimum continuation column if the prior line left a plain scalar open. Flow and block scalar cases use the line state machine. TOML and XML seek candidates in the default state. JSON keeps its existing chunk scanner. JSON Lines and plain text have no state that crosses a line.

The IOS regression test fails on the previous per-line probes. It checks a false candidate at the front of a sparse chunk and an opener at its end. The extended split tests cover all 18 syntaxes. They pass complete lines on both sides of a skip boundary and compare the next spans with a full scan.

### Measurements

The run uses the same fixtures, commands and nine-run medians as the first round.

| Syntax | Off (ms) | On (ms) | Retained |
|---|---:|---:|---:|
| ios | 129.73 | 229.38 | 56.6% |
| iosxe | 24.58 | 43.43 | 56.6% |
| nxos | 24.71 | 43.50 | 56.8% |
| iosxr | 25.27 | 43.25 | 58.4% |
| eos | 24.07 | 42.93 | 56.1% |
| vrp | 24.40 | 38.22 | 63.8% |
| comware | 25.11 | 38.55 | 65.1% |
| junos | 25.28 | 62.79 | 40.3% |
| routeros | 25.27 | 58.68 | 43.1% |
| fortios | 23.82 | 73.98 | 32.2% |
| sros | 24.26 | 60.38 | 40.2% |
| markdown | 23.39 | 60.03 | 39.0% |
| text | 24.06 | 24.21 | 99.4% |
| json | 369.95 | 450.00 | 82.2% |
| jsonl | 87.96 | 89.89 | 97.9% |
| yaml | 1547.29 | 1986.69 | 77.9% |
| toml | 1460.47 | 1697.05 | 86.1% |
| xml | 1198.77 | 1516.32 | 79.1% |

Only text, JSON, JSON Lines and TOML meet 80% in this run. The gate stays open for the other syntaxes.

| Miss | Remaining work on the measured fixture |
|---|---|
| IOS family | The scanner still makes three independent searches per skipped range. The M1 check below isolates this cost. |
| VRP and Comware | The scanner still searches twice, once for each command fragment. |
| Junos, RouterOS, FortiOS and SR OS | The fixtures repeat quoted fields. Each pair still needs a search for its opener and a check for its closer. |
| Markdown | The fixture is a neutral run. The scanner still checks the first byte after each LF before it can use the last line's summary. |
| YAML | Each field can change the pending key or scalar state. The repeated flow lists and quoted values still need the exact lexer. |
| XML | The fixture has markup on nearly every line. The less common case of tag-free text can skip the lexer. |

A byte check found no quote, `banner` or `certificate` marker in the M1 file. A separate five-run check kept the M1 search and highlighting on. It took 131.60 ms with `--syntax text` and 234.79 ms with `--syntax ios`. The IOS candidate search adds work even when no skipped line needs the lexer.

The YAML lines `  key: value` and `   true` produce different styles on the last line after the prefixes `a: leaf` and `# comment`. This confirms that the last line alone cannot recover the plain scalar state.

The table gives the source of the remaining work, not a time profile of each operation. The candidate search cuts visits on mixed chunks with rare markers. It does not remove all extra passes on the gate fixtures. No further optimization was done after this measurement.

### Off path

| Benchmark | Base (ms) | Candidate (ms) | Retained |
|---|---:|---:|---:|
| M1 literal | 115.41 | 115.08 | 100.3% |
| M1 anchored | 131.60 | 131.06 | 100.4% |
| M2 JSON | 390.45 | 387.80 | 100.7% |

The off-path medians differ by less than 1%.

### Checks

- `cargo test -j 4 --offline -- --test-threads=4` passed. It ran 462 tests, including the PTY tests. Eight existing tests were ignored.
- `cargo clippy --all-targets -j 4 --offline -- -D warnings`, `cargo fmt --check` and `python3 scripts/generate-third-party-notices.py --check` passed.
