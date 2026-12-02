Apply the security audit ruling on the terminal query of the syntax highlighting feature of `sect` (Rust CLI, repo root = your worktree, branched from current main).

Read first: `.scratch/highlighting/spec.md` section 9.3 (new ruling: sect never queries the terminal), `.scratch/highlighting/reports/11-security-astra.md` (T1-T10) and `11-security-neon.md` (H-2, H-3, M-1 to M-4, L-2, I-1 item 3), `src/highlight/terminal.rs`, `src/highlight/theme.rs`.

Do:
1. Remove the OSC 11 / DA1 query and the foreground check. Remove the `terminal-colorsaurus` and `rustix` dependencies (and every crate that only they pulled in). No raw mode and no terminal input anywhere in sect.
2. Implement spec 9.3: a family name (and the default) picks light when `COLORFGBG` names a light background, else dark. Keep `--theme`, `SECT_THEME`, `--list-themes`.
3. L-2: read `SECT_THEME` with `var_os`; a non-UTF-8 or unknown non-empty value gives one warning (control characters escaped) and the default. `WT_SESSION` counts only when it is not empty. An empty `SECT_THEME` is the same as unset.
4. I-1 item 3: in every diagnostic that echoes a user value (theme, syntax, highlight mode, color depth), cut the echoed value to 128 bytes and add `...`.
5. Tests: remove the PTY query tests; add tests that prove that sect writes nothing to the terminal and reads nothing from it when highlighting is on in a PTY (for example: no bytes other than the output, and typed input during the run stays available to the next reader), COLORFGBG light and dark and unparsable values, the env edge cases above.
6. Regenerate THIRD-PARTY-NOTICES with the generator; remove theme notices only if no theme uses them any more (themes stay). Update `.scratch/highlighting/issues/02-themes-terminal.md` with a comment that records this change.
7. Report the binary size before and after.

Constraints: no `unsafe`, no new dependency. At most 4 heavy jobs at the same time (another worker runs): `cargo test -j 4`, `--test-threads=4`. Rust: `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`. `cargo test` (PTY tests included), `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `python3 scripts/generate-third-party-notices.py --check` must be clean. ASD-STE100 for docs and comments. Commit on your branch; no Co-Authored-By lines; do not push or merge.

Report (in worker_done): commits, what you removed and changed, tests, binary size, decisions.
Placement: this machine (local), the user named it.
