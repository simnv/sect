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
- `terminal-colorsaurus` does not prevent `SIGTTOU`: it puts the terminal in raw mode with `tcsetattr`, and the system stops a background job. The standard library cannot read the process groups without `unsafe` code. Before the query, sect asks the system `ps` tool for the TPGID and PGID of its own process (about 2.4 ms), and queries only if the job is in the foreground or has no controlling terminal. If `ps` fails, sect does not query. The 100 ms budget includes this time.
- On a Windows console where `anstream` uses the wincon API, the detected depth is 16 (`anstream` drops 24-bit and 256 colors there). `--color-depth` still overrides it.
- 256 colors: nearest of xterm colors 16 to 255 (the first 16 change with the terminal settings). 16 colors: nearest of the xterm default values. The distance is `2*dR^2 + 4*dG^2 + 3*dB^2`.
- The sect themes use Tokyo Night colors from tokyonight.nvim (Apache-2.0, "MIT or similar"). The generator of `THIRD-PARTY-NOTICES` now also reads `third-party/*.txt` for sources that are not crates.

Automated checks (PTY from `pty.fork`, so the PTY is the controlling terminal): no query when stdout is a pipe, when a variant is named (flag or `SECT_THEME`), with `TERM=dumb`, or when highlighting is off. A light answer selects `sect-light`; a DA1-only answer uses `COLORFGBG`; no answer ends after the budget. A background job of a job-control shell is not stopped (this test hangs when the foreground guard is removed).

Manual check on this Mac:

- Orca terminal (xterm.js, dark): sect sends the query, the terminal answers, and sect selects `sect-dark` at 24-bit. `time -p` shows 0.00 s. `sect needle FILE &` in zsh ends with "done", not "suspended (tty output)".
- Ghostty, iTerm2 and Terminal.app, dark and light: not done yet; a human must change the terminal profile. Check: `printf 'INFO needle\n' | sect needle`. `INFO` is light blue `#7dcfff` on a dark profile and teal `#007197` on a light profile. Terminal.app sets `TERM=xterm-256color` and no `COLORTERM`, so it shows the 256-color form of these colors.

Speed (release, 200 MB log, `--begin '^'`, output to `/dev/null`): 505 to 548 MB/s with `--highlight always` at depth 24, 256 and 16 and with `nord`. `--highlight never --color always` gives 475 MB/s in the same run. Start-up in a PTY: 3.7 ms with a variant name, 6.0 ms with an answer, 5.7 ms with a DA1-only answer, 114 ms with no answer. Binary: +117,840 bytes against the base commit.
