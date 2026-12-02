# 02: Themes, color depth, light/dark detection

Status: ready-for-agent
Blocked by: 01

## Scope

- The eight themes of spec 9.1, with values from the published palettes, mapped to all classes of spec 6 and to the hit, header and line number styles. The hit style must differ from every class style in each theme (a test checks this).
- `--theme`, `SECT_THEME`, family names picking dark or light, `--list-themes`.
- Depth detection and nearest-color mapping to 256 and 16 colors, `--color-depth` (spec 9.2). Windows: `WT_SESSION`, `anstream` fallback.
- OSC 11 query with the rules of spec 9.3 (`terminal-colorsaurus` allowed). Tests for each case where no query must happen.
- `THIRD-PARTY-NOTICES` entries for the palettes.

## Done when

- A test shows that no query occurs when stdout is not a terminal, when a variant is named, and when `TERM=dumb`.
- A manual check on this Mac (Ghostty or iTerm2 dark and light, Terminal.app) is recorded in the issue comments.

## Comments

### 2026-12-02, worker (branch `simnv/hl02-themes`)

Implemented. The code is in `src/highlight/theme.rs` (palettes, styles at each depth) and `src/highlight/terminal.rs` (depth, `COLORFGBG`, OSC 11 query). Tests: `tests/highlight_themes.rs` and unit tests in both files.

Decisions:

- A family name or the default with no query (a pipe, `TERM=dumb`) uses `COLORFGBG` if set, else dark. The spec gives this fallback only for an error or a timeout.
- `--theme` with an unknown name is a usage error (exit 2). An unknown `SECT_THEME` gives a warning on stderr and the default theme, and only when highlighting is on.
- `--list-themes` prints `NAME<TAB>FAMILY<TAB>dark|light`, one row for each variant.
- `terminal-colorsaurus` does not prevent `SIGTTOU`: it puts the terminal in raw mode with `tcsetattr`, and the system stops a background job. Before the query, sect compares `rustix::process::getpgrp()` with `rustix::termios::tcgetpgrp()` on the terminal that the query uses (the first of stdin, stdout and stderr that is a terminal, else `/dev/tty`). It queries only when they are equal. On any error (for example, no controlling terminal), sect does not query. `rustix` (MIT OR Apache-2.0, Unix only, features `std`, `termios`, `process`) has safe APIs, so `#![forbid(unsafe_code)]` stays. An earlier version started an external program for this check; the review removed it (PATH lookup, a fork, output formats that differ between systems).
- On a Windows console where `anstream` uses the wincon API, the detected depth is 16 (`anstream` drops 24-bit and 256 colors there). `--color-depth` still overrides it.
- 256 colors: nearest of xterm colors 16 to 255 (the first 16 change with the terminal settings). 16 colors: nearest of the xterm default values. The distance is `2*dR^2 + 4*dG^2 + 3*dB^2`.
- The sect themes use Tokyo Night colors from tokyonight.nvim (Apache-2.0, "MIT or similar"). The generator of `THIRD-PARTY-NOTICES` now also reads `third-party/*.txt` for sources that are not crates.

Automated checks (PTY from `pty.fork`, so the PTY is the controlling terminal): no query when stdout is a pipe, when a variant is named (flag or `SECT_THEME`), with `TERM=dumb`, or when highlighting is off. A light answer selects `sect-light`; a DA1-only answer uses `COLORFGBG`; no answer ends after the budget. A background job of a job-control shell is not stopped (this test hangs when the foreground guard is removed).

Manual check on this Mac:

- Orca terminal (xterm.js, dark): sect sends the query, the terminal answers, and sect selects `sect-dark` at 24-bit. `time -p` shows 0.00 s. `sect needle FILE &` in zsh ends with "done", not "suspended (tty output)".
- Ghostty, iTerm2 and Terminal.app, dark and light: not done yet; a human must change the terminal profile. Check: `printf 'INFO needle\n' | sect needle`. `INFO` is light blue `#7dcfff` on a dark profile and teal `#007197` on a light profile. Terminal.app sets `TERM=xterm-256color` and no `COLORTERM`, so it shows the 256-color form of these colors.

Speed (release, 200 MB log, `--begin '^'`, output to `/dev/null`): 505 to 548 MB/s with `--highlight always` at depth 24, 256 and 16 and with `nord`. `--highlight never --color always` gives 475 MB/s in the same run. Start-up in a PTY: 3.7 ms with a variant name, 3.9 ms with an answer, 4.2 ms with a DA1-only answer, 113 ms with no answer. Binary: +83,104 bytes against the base commit (3,049,008 to 3,132,112).

### 2026-12-02, worker (branch `simnv/hl11-query`): no terminal query

The security audit (`reports/11-security-astra.md` T1 to T10, `reports/11-security-neon.md` H-2, H-3, M-1 to M-4) found problems in the OSC 11 query: a hostile reply can abort sect, the query reads input that the user typed, and an exit during the query can leave the terminal in raw mode. The user ruled that sect never queries the terminal (spec 9.3, new text). This change applies the ruling. It replaces the query parts of the comment above.

- Removed: the OSC 11 and DA1 query, the 100 ms budget, and the foreground check. Removed dependencies: `terminal-colorsaurus` and `rustix`, and with them `terminal-trx`, `xterm-color`, `mio`, `errno`, `bitflags`, `linux-raw-sys` and `wasi`. `libc` stays (`src/walk.rs` uses it). sect has no raw mode and reads no terminal input.
- Light or dark: a family name and the default select the light variant only when `COLORFGBG` names a light background (`fg;bg` or `fg;default;bg`, background 7 or 9 to 15). Any other value, or no value, selects the dark variant. The parser is now strict: one or two `;`, and the background is ASCII digits only (`15`, `0;+15`, `0; 15` and `0;15;` cannot be parsed). `--theme`, `SECT_THEME` and `--list-themes` do not change. The `--help` text of `--theme` now names `COLORFGBG`.
- Audit L-2: sect reads `SECT_THEME` with `var_os`. A value that is not empty and is not UTF-8 or not a theme name gives one warning and the default family. In the warning, control characters and bytes that are not UTF-8 show as escapes (`\xff`). An empty `SECT_THEME` is the same as no `SECT_THEME`. An empty `WT_SESSION` does not select 24-bit colors.
- Audit I-1 item 3: each diagnostic that shows a user value (theme, syntax, highlight mode, color depth, `SECT_THEME`) shows at most 128 bytes of the escaped value and then `...`. The cut does not split an escape or a UTF-8 character (`escape_diagnostic_bytes` in `src/lib.rs`).
- Tests: the PTY query tests are removed. New PTY tests (`tests/highlight_themes.rs`) run sect in a new session with the PTY as the controlling terminal, stdin, stdout and stderr, and type one line before sect starts. They check that the terminal shows only the output of sect (the same bytes as a pipe run, with CR LF), that `stty -g` does not change, and that the typed line stays for the next reader. A background job of a job-control shell is not stopped. A control run shows that the helper finds a program that reads the terminal, sets raw mode, or writes a query. Other new tests: `COLORFGBG` light, dark and values that cannot be parsed; empty, non-UTF-8 and long `SECT_THEME`; empty `WT_SESSION`; long values for each flag.
- Binary (release, macOS arm64): 3,330,640 bytes before, 3,297,120 bytes after (-33,520).
- The manual checks of the light profiles in the comment above are not necessary for the query any more. A light terminal must set `COLORFGBG` (for example iTerm2 or rxvt) or the user sets `SECT_THEME=sect-light`.
