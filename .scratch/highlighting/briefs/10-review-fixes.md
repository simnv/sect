Fix the findings of the final review of the syntax highlighting feature of `sect` (Rust CLI, repo root = your worktree, branched from current main). CI on main fails now (Windows and macOS), so this blocks release 0.2.0.

Read first: `.scratch/highlighting/reports/10-final-review-opus.md` (findings F1-F9 with reproducers), `.scratch/highlighting/spec.md` sections 3 and 9.2, and the CI logs: `gh run list --repo simnv/sect --limit 3` and `gh run view <id> --log-failed --repo simnv/sect`.

Fix all nine, each with a test that fails first where possible:
- F1 (high): a raw byte 0x80-0x9F that is not part of a valid UTF-8 character is NOT a C1 control for the renderer (a UTF-8 terminal shows U+FFFD for it). Treat only the UTF-8 form (C2 80 - C2 9F) as C1. Also reset the input escape state at the start of each input, so that an open control string in one file never affects the header, styles or hits of the next file. Update spec 3 with the rule. Test with Shift_JIS, Windows-1252 and CP866 bytes, and with an unterminated OSC in the first of two files.
- F2 (high): make `tests/highlight_themes.rs` pass on Windows: `cfg(unix)` on PTY tests, and no 50,000-byte command-line argument on Windows (use a smaller value or an env var there).
- F3 (medium): at depth 16, the classes that must differ (negation, state-down, state-up, comment, string, number, log levels, hit) must map to different ANSI colors in every theme. Use a hand-made 16-color role map for each theme (or one shared map for dark and one for light) in place of nearest-color mapping, and add a test that checks distinctness at depth 16 and 256.
- F4 (medium): replace wall-clock linearity tests with work counters (byte visits or loop counts) or with a large ratio margin that cannot fail on a shared CI runner. Check every test file that measures time, not only the two named ones.
- F5 (low): escape control characters (also LF) and cut to 128 bytes the user values in the diagnostics of the 0.1 flags (`-f`, `-o`, `--encoding`, `--output-encoding`, `--color`, and any other flag that echoes its value). Reuse the helper that the highlighting flags use.
- F6 (low): fix the module docs and rename `terminal.rs` to a name that matches what it does now (for example `environment.rs`).
- F7 (low): add tests that reach the Windows paths where possible (run on the Windows CI runner).
- F8 (low): mark the obsolete reproducers as obsolete in a short README in each reproducer folder (do not delete them).
- F9 (low): one selection-order function used by both `detect` and `State`.

Then push your branch to origin (`git push -u origin <branch>`; this is allowed for this task) and watch its CI run with `gh run watch --repo simnv/sect`. All three OS must pass. Do not merge to main.

Constraints: no `unsafe`, no new dependency. At most 4 heavy jobs (`cargo test -j 4`). Off-path speed must not change (M1 and M2 with `--highlight never`, before and after). `cargo test` (PTY tests included), clippy -D warnings, fmt --check, notices --check clean. ASD-STE100 for docs and comments. Commit with clear messages, no Co-Authored-By lines.

Report (in worker_done): commits, per finding the change and its test, the CI run URL and result for all three OS, and the off-path numbers.
Placement: this machine (local), the user named it.
