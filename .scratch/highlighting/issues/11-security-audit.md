# 11: Security audit of highlighting

Status: resolved
Blocked by: 02, 03, 04, 05, 06, 07, 08, 09

## Scope

A maximum-depth defensive security review of all highlighting code, by two reviewers on different models (neon xhigh and astra high, as in `../../section-cli/reports/14-security-*.md`). Each writes `reports/11-security-<model>.md` with reproducers.

Check at least:

- Escape injection: input bytes that the renderer could emit as or merge into an escape sequence (ESC, CSI, OSC, C1, DEL in content, in fence info strings, in file names, in syntax and theme names from `--syntax`, `--theme`, `SECT_THEME`).
- The strip property (spec 3) on hostile input; no style leak across lines, files, errors and a closed pipe.
- Linear time and bounded memory of every scanner and of the context skip (long lines, many quotes, deep nesting, unclosed banners, fences, `/*`, multi-line strings, many short spans).
- OSC 11 query: no hang, no read of input that belongs to the user, terminal state restored on every exit path (signals, panic=abort, closed pipe), no query in a pipe or a background job, no trust in the reply bytes (bounded length, strict parse).
- `COLORTERM`, `TERM`, `COLORFGBG`, `WT_SESSION`, `SECT_THEME` parsing with hostile values.
- Panics (index out of range, UTF-8 boundaries) on random bytes: fuzz each highlighter.
- New dependencies: licence, maintenance, `unsafe` use.

## Done when

Both reports exist, every finding is fixed or recorded with a user decision, and spec 9.1-style rulings are added to the highlighting spec.

## Comments

2026-12-02: Both reports are in `reports/11-security-astra.md` and `11-security-neon.md`. Fixed on main: B1-B4 and S4 (issue 01 fixes, 566145d), T1-T10 / H-2, H-3, M-1 to M-4 by the user ruling "no terminal query" (8d5bcd9, spec 9.3), L-2 and I-1.3 (8d5bcd9), H-1/S1, S3, S5, L-3, I-1.1, I-1.2 (bd91025), S2 partly (fa8fc79; gate changed by user decision, spec 11). Rulings are in spec 2, 3, 7.2, 9.3 and 11.
