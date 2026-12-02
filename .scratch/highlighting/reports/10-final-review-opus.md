# Final review of syntax highlighting (release 0.2.0), model opus

Scope: `git diff v0.1.0..main -- src tests Cargo.toml` at `9930f72`, on macOS arm64.
The reference contract is `.scratch/highlighting/spec.md`. Earlier findings from
`01-review-astra.md`, `11-security-astra.md`, `11-security-neon.md` and
`11-scanners-fixes.md` are not repeated unless they are still open.

**Verdict: fix F1 and F2 before the release.** F1 hides hits, line numbers and
file headers after one byte of a legacy encoding. F2 makes the Windows CI job fail
on every commit since the terminal query removal. F3 and F4 are medium. The other
findings are low.

`B=target/release/sect` (built with `cargo build --release -j 2`). Commands run
from the repo root.

## Findings

| ID | Severity | Title | File:line |
|---|---|---|---|
| F1 | high | A raw byte 0x90, 0x98, 0x9D, 0x9E or 0x9F stops all styles, also the hit style, for the rest of the output | `src/highlight/input_escape.rs:108`, `:116-127`; `src/sink.rs:83` |
| F2 | high | `cargo test` fails on Windows CI: 4 tests in `highlight_themes.rs` | `tests/highlight_themes.rs:427`, `:457`, `:463`, `:559` |
| F3 | medium | At depth 16, most theme colors become gray: `shutdown`, comments, strings, numbers and `ERROR` look the same | `src/highlight/theme.rs:430-436`, `:492-502` |
| F4 | medium | Wall-clock linearity tests fail on shared macOS CI runners | `tests/highlight_text.rs:151`, `tests/highlight_markdown.rs:334` |
| F5 | low | 0.1 flags still put a raw LF of the user value into a diagnostic | `src/color.rs:100`, `src/cli.rs` (`-f`, `-o`, `--encoding`, `--output-encoding`) |
| F6 | low | Module docs and a module name no longer match the code | `src/highlight/mod.rs:5-6`, `src/highlight/terminal.rs:1` |
| F7 | low | Windows code paths have no test that reaches them | `src/highlight/terminal.rs:133-137`, `src/walk.rs:205-233` |
| F8 | low | Three earlier reproducers fail on `main` for expected reasons | `reports/11-repro-astra/check.py:50`, `pty_check.py:87`, `11-repro-neon/m2-typeahead-and-stdin.py` |
| F9 | low | `highlight::detect` copies the selection order of `State`; tests check only `detect` | `src/highlight/registry.rs:183`, `src/highlight/state.rs:37-44` |

### F1 (high). One raw C1 byte stops all styles for the rest of the output

`control_at` (`input_escape.rs:116`) reads a byte 0x80 to 0x9F that is not part of
a valid UTF-8 character as a C1 control. `intro` (`:108`) makes 0x90 (DCS), 0x98
(SOS), 0x9E (PM) and 0x9F (APC) open a control string, and 0x9D opens an OSC. The
string stays open until `ESC \`, 0x9C, CAN or SUB. Normal text almost never has
one of these. While the string is open, the renderer writes no syntax style, no hit
style, no line number style and no header style. `Output::input_escape`
(`sink.rs:83`) is not reset between inputs, so the effect continues into all later
files.

These bytes are normal characters in common legacy encodings: Shift_JIS and CP932
lead bytes 0x81 to 0x9F (most kanji), GBK lead bytes, Windows-1252 `˜ ž Ÿ`, CP866
capital Cyrillic letters, CP437 `É ¥ ₧ ƒ`. Without `--encoding`, `sect` reads
these files as raw bytes. A terminal in UTF-8 mode does not read a raw 0x9E as a
C1 control: it shows U+FFFD. Thus the rule protects nothing on a UTF-8 terminal and
hides the hits. With `--highlight never --color always`, the hit is visible.
Highlighting is on by default on a terminal, so this is a regression from 0.1.

Reproducer (Shift_JIS description `東京本社` contains byte 0x9E):

```sh
printf 'interface Gi0/1\n description 東京本社\n shutdown\nrouter bgp 1\n neighbor 192.0.2.1 needle\n' \
  | iconv -f utf-8 -t shift_jis > /tmp/sjis.cfg
$B --highlight always --syntax ios -e description -e needle /tmp/sjis.cfg | cat -v
#  ^[[1;97;41mdescription^[[0m M-^SM-^LM-^KM-^^M-^V{M-^N?
#  neighbor 192.0.2.1 needle            <- no hit style
$B --highlight never --color always -e description -e needle /tmp/sjis.cfg | cat -v
#  neighbor 192.0.2.1 ^[[1;31mneedle^[[0m

printf 'caf\x9e needle\n' > /tmp/a.txt; printf 'foo needle\n' > /tmp/b.txt
$B --highlight always needle /tmp/a.txt /tmp/b.txt | od -c
# the header of b.txt and its hit have no style
```

The same cause makes `reports/11-repro-astra/check.py` fail: the mutated line
`  quitS\x88\x1f\xd0rm\xea\x9f\xf7\xfa\xd3` ends without a reset, because the
invalid byte 0x9F opens an APC string.

Fix: spec 3 names "raw C1 bytes" explicitly, so change the spec and the code
together. Recommended: recognize ESC and the UTF-8 C1 characters (`C2 80` to
`C2 9F`) only. Copy raw bytes 0x80 to 0x9F as data, with no effect on styles.
If raw C1 must stay blocked, block only the single byte and never open a string
from a raw byte. Do not split a character of a legacy multibyte encoding with a
style sequence. Add tests with Shift_JIS, Windows-1252 and CP866 input. Each
test has a hit on a later line and in a second file.

### F2 (high). Windows CI fails on `highlight_themes.rs`

The `Build & test (windows-latest)` job fails on `main` (runs 46899945670,
46907210632 and 46911057855 for `9930f72`). The 4 failing tests:

- `highlighting_on_a_terminal_writes_and_reads_nothing_else` (`:427`),
  `background_job_is_not_stopped_and_writes_only_its_output` (`:457`),
  `no_highlighting_on_a_terminal_writes_and_reads_nothing_else` (`:463`): the
  Python helper imports `pty`, and Windows has no `termios`
  (`ModuleNotFoundError: No module named 'termios'`). The tests have no
  `#[cfg(unix)]`. The tests in `walk_color.rs:426` and `convert_model.rs:468`
  have it.
- `diagnostics_cut_long_values` (`:559`): a 50,000-byte argument is longer than
  the Windows command-line limit of 32,767 characters (`os error 206`, panic at
  `:73`).

Reproducer: `gh run view 46911057855 --job 143566474351 --log-failed`.

Fix: put `#[cfg(unix)]` on the three PTY tests (or on `pty_run` and its callers).
Use a value of about 1,000 bytes in `diagnostics_cut_long_values`: the cut is at
128 bytes. Keep the 50,000-byte `SECT_THEME` case, because an environment value
has a larger limit, or make it smaller as well.

### F3 (medium). Depth 16 makes most classes gray

`nearest_16` picks the nearest of the 16 xterm default colors with a weighted
RGB distance (`theme.rs:430`). The pastel palettes are nearer to gray (127,127,127)
and to white than to the saturated ANSI colors. For `sect-dark`, the roles red,
orange, yellow, green and comment all become 90. For `nord`, all roles except
`subtle`, `yellow` and `cyan` become 90. Depth 16 is the default when `TERM` has no
`256color` and `COLORTERM` is not set: `TERM=xterm`, `screen`, `linux`, a Windows
console without `WT_SESSION`, and a legacy Windows console (always 16).

```sh
printf '! comment\ninterface Gi0/1\n description "uplink"\n mtu 1500\n shutdown\n' \
  | $B --highlight always --syntax ios --color-depth 16 -v zzz | cat -v
# ^[[90m! comment   ^[[90m"uplink"   ^[[90m1500   ^[[90mshutdown   (all 90)
printf 'ERROR x\n' | $B --highlight always --syntax text --color-depth 16 -v zzz | cat -v
# ^[[1;90mERROR      (bold gray)
```

Spec 7.1 requires that `no`/`undo` and `shutdown` are distinct and comments are
dim. At depth 16 a shutdown looks like a comment. Fix: at depth 16, map each role
to a fixed ANSI index (red 31/91, green 32, yellow 33, blue 34/94, magenta 35,
cyan 36, comment 90, subtle 37). Do not use the nearest RGB color. Add a test that
checks, for each variant at depth 16, that `comment`, `negation`, `state-down`,
`state-up`, `string`, `number` and `log-error` have different styles.

### F4 (medium). Wall-clock linearity tests fail on CI

`long_hostile_lines_scale_linearly` (`highlight_text.rs:151`, `ratio < 3.2`)
failed on `Build & test (macos-latest)` in run 46907210632. A Markdown linearity
test (`highlight_markdown.rs:334`) failed in run 46899945670. Shared runners give
irregular timings, so these tests fail without a code change. Fix: count the work
(the scanners already have work counters in the audit fixes), or compare 1x and
8x sizes with a wider limit and the minimum of more runs. Keep the wall-clock
checks as `#[ignore]` manual tests.

### F5 (low). Diagnostics of 0.1 flags keep a raw LF

The fixes escape `--syntax`, `--theme`, `--highlight`, `--color-depth` and
`SECT_THEME`. The 0.1 flags do not escape LF:

```sh
$B --color $'a\nb' x /dev/null 2>&1 | od -c | head -2   # ... ' a \n b ' ...
```

The same applies to `-f`, `-o`, `--encoding` and `--output-encoding`. This is
older than the highlighting work, but it breaks product spec 9.1 in the same way
as audit L-1. Fix: use `escape_diagnostic_value` in `ColorChoice::parse`
(`color.rs:100`) and in the other parse errors.

### F6 (low). Module docs do not match the code

- `src/highlight/mod.rs:5-6`: "For an existing family, replace its stub
  constructor in that family's file." No stub is left. Remove the sentence.
- `src/highlight/terminal.rs`: the module selects the theme and the depth from
  flags and the environment. It does not touch the terminal. Its name keeps the
  old design. Rename it to `select.rs` or `environment.rs`.
- No dead code from the terminal query: `Cargo.lock` has no `terminal-colorsaurus`,
  `terminal-trx` or `xterm-color`. `libc` is used only by `walk.rs:203`. No
  `allow(dead_code)` was added.

### F7 (low). Windows paths have no test

- `legacy_console()` (`terminal.rs:133`) is true only on a real console without
  virtual terminal support. CI writes to a pipe, so the function always returns
  false there. If `--color-depth 24` is given on such a console, the 24-bit
  sequences go to `anstream`'s wincon adapter, which cannot show them. Do one
  manual check on Windows 10 `conhost` with VT off. Consider ignoring an explicit
  `--color-depth` above 16 on a legacy console.
- `walk::open_regular` on Windows (`walk.rs:205-233`, `FILE_FLAG_OPEN_REPARSE_POINT`
  and the second open for other reparse points) has only a `#[cfg(unix)]` test.
- Linux has no `cfg` path of its own in the scope. Linux CI passes.

### F8 (low). Obsolete reproducers

These scripts fail against `main`, but the product behavior is correct under the
ruling of spec 9.3:

- `11-repro-astra/pty_check.py:87` expects a sent query.
- `11-repro-neon/m2-typeahead-and-stdin.py` case 2 sends EOF only after a query,
  so the process is killed (exit -9). A manual check (type a line, then `^D`) gave
  exit 0, the typed line printed with its hit, and no OSC 11.
- `11-repro-astra/check.py:50` requires a reset on each line. Spec 3 now allows a
  line that ends inside an input escape. See F1 for the case that it found.

Mark them as historical or update them.

### F9 (low). Two copies of the selection order

The CLI selects the syntax in `State::text_input` and `State::detect`
(`state.rs:37-67`). The public `highlight::detect` (`registry.rs:183`) has the
same order again. `tests/highlight_junos.rs` and `tests/highlight_markdown.rs`
test `detect`, not the path of the CLI. Let `State` call `detect`, or test
through the CLI.

## Spec conformance

| Section | Result |
|---|---|
| 2 When on | Conforms. Checked: pipe default, `--color always` in a pipe (0.1 style), `--highlight always` with `NO_COLOR` and `TERM=dumb`, `--color never` wins, `-c` and `-l` plain, UTF-16LE and ISO-2022-JP output without color, `same` with the first input. The off path does not create a `State` (`sink.rs:107`). |
| 3 Byte rules | Conforms to the text, but see F1: the raw C1 rule hides styles on legacy input. 729 text-mode and 66 structured-mode CLI comparisons: SGR stripped output = `--color never` output, same exit code and stderr. Each line ends with a reset. |
| 4 Hits | Conforms, except F1. Partial-character hits cover the full character (`(?-u:\xA9)` on `é`). Header and line-number styles are separate. |
| 5 Syntaxes | Conforms. `--list-syntaxes` lists all names, families and aliases. Detection: extension, score, plain text fallback. A stream does not stall: the first line of stdin comes out at once with `--line-buffered`. |
| 6 Classes | Conforms. All 29 classes exist; checked IOS, text and Markdown samples. |
| 7 Languages | Conforms. Banner, certificate and fenced-language contexts work. Keyword-list sources are in the code and in `THIRD-PARTY-NOTICES`. Note: the `comment` class has no SGR dim; it uses a muted color. Only `secret` is dim. F3 breaks "distinct" at depth 16. |
| 8 Context | Conforms. A match inside a banner or a certificate keeps the context style. |
| 9 Themes | Conforms. 8 variants, `--theme` wins over `SECT_THEME`, `COLORFGBG` selects the variant, a bad value gives dark and one escaped warning. No terminal query (no OSC 11 on a PTY). See F3 and F7. |
| 11 Performance | Not measured on the gate inputs (a docs worker runs the benchmarks). `11-repro-astra/check.py --scale`: 173 to 522 MB/s of output for each syntax, 4x input gives 2.5x to 3.0x time. 45 hostile inputs (1 MiB and 4 MiB, also as one line) scale linearly in all 18 syntaxes. Binary 3,313,632 bytes (about 0.4 MB more than the 2.9 MB of 0.1.0). |

## Correctness checks

- Span contract: the debug span check passes in the full test suite.
- CRLF and a last line without LF: the reset is before `\r\n`; a last line without LF
  ends with a reset; between files, `RESET LF` comes before the next header.
- Multiple files, `-n`, `-v`, `-p`, `-t`, `--begin`/`--until`, `--include`/`--exclude`:
  all 18 syntaxes in the comparison above, with LF, CRLF and no final LF.
- JSON Lines `-w` (with `-v`, `-n`, `-o yaml`) and `-o json|yaml|toml` hits: the
  hit style is on the converted token; `--highlight never --color always -o json`
  has no color.
- Encodings: UTF-16 input, `--output-encoding same`, Latin-1 with `same`. See F1
  for raw legacy bytes.
- Read errors: a directory and a missing file give the same messages and exit 2.
- Closed pipe: `| head -1` gives exit 0 and no message, also with
  `--line-buffered` and `-o json`.
- `--line-buffered`: the first line of text, JSON Lines `-w -n`, `-o yaml` and
  Markdown comes out while stdin stays open.

## Earlier fixes

| Report | Result |
|---|---|
| 01 review 1-10 | Fixed. Commands of findings 1, 2, 4 and 8 give the expected bytes. `scripts/check-highlight-rss.py` passes (1 MiB line and 16 MiB string). Finding 7 is fixed for the new flags; see F5 for 0.1 flags. |
| Astra B1-B4, S1-S5 | Fixed. `banner.txt` keeps `c2 a7`. The ISO-2022-JP run has no style. |
| Astra T1-T10, neon H-2, H-3, M-1 to M-4 | Fixed by the removal of the query. h2, h3, m1, m3 and m4 show no query and no change of terminal mode. |
| Neon H-1 | Fixed. VRP and Comware: 2x input gives 1.2x to 1.5x time. |
| Neon L-1, L-2, L-3 | Fixed. LF is escaped, non-UTF-8 `SECT_THEME` warns one time, empty `WT_SESSION` gives depth 16, the escape bytes fixture is the same in all five syntaxes. |
| Scanner fixes | Fixed. Gate approved by the user; not measured again. |

## Verification

- `cargo test -j 2 -- --test-threads=2`: 462 passed, 0 failed, 8 ignored (macOS arm64,
  debug).
- `cargo fmt --check` and `cargo clippy -j 2 --all-targets -- -D warnings`: pass.
- CI on `main`: Linux passes, Windows fails (F2), macOS fails by timing (F4) or by
  runner capacity.
