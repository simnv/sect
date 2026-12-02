Fix the findings of the issue 01 review of the syntax highlighting feature of `sect` (Rust CLI, repo root = your worktree, branched from current main, which has all syntaxes and themes merged).

Read first: `.scratch/highlighting/reports/01-review-astra.md` (the findings, with reproducers; line numbers refer to an older commit, so find the code on main), `.scratch/highlighting/spec.md`, `src/highlight/mod.rs`.

Fix these findings. For each, first add a test that fails, then fix:

1. (High) A byte hit inside a UTF-8 character with a named output encoding gives U+FFFD. Rule: the strip property (spec 3) must hold for every output encoding that allows color. Move style changes to character boundaries when a boundary falls inside a character; keep the byte-match and selection semantics.
2. (Medium) Output encodings that cannot carry escape sequences as plain bytes (UTF-16, UTF-32, and stateful encodings such as ISO-2022-JP): add this rule to spec 2 and implement it: with such an output encoding there is no color at all (no highlighting, no hit and header style), as with `--color never`. For ASCII-compatible encodings, the escape bytes must never pass through a transcoder that can change them. Check what 0.1 did with `--color always` and these encodings and fix that too. Add end-to-end strip tests for named encodings and `same`.
4. (Medium) Converted output (`-o`) loses the hit style. Give the hit style to the converted keys and values that were hits (cover `-k`, `-V`, a repeated value in a field that is not a hit, JSON Lines `-w` against `-o json`). If this needs a large change in the converter, implement it and say so in the report.
5. (Medium) Compact converted output is buffered until LF (a second copy of the document). Highlight serializer output incrementally, so memory stays as with `--highlight never` (measure peak RSS on a 16 MiB string, as the review did).
6. (Medium) Text highlighting stores every hit before it writes the line. Merge a hit iterator with the syntax spans in the renderer; peak RSS on the review's 1 MiB line must stay close to `--highlight never`.
7. (Low) Escape control characters (also LF) in the user values of the `--syntax`, `--highlight`, `--color-depth`, `--theme` errors and the `SECT_THEME` warning (product spec 9.1).
8. (Low) Write a reset before the LF that separates files when the output uses a theme.
9. (Low) The strip harness must accept inputs that contain literal escape sequences: compare generated styles and source bytes separately. Then add ESC bytes to the random strip test input.
10. (Low) Read `SECT_THEME` only when highlighting is on.

Do not fix finding 3 (setext heading text): it is a decision. Add this ruling to spec 7.2: "The scanner never reads ahead, so that output streams line by line. A setext heading colors only its underline; the text line before it keeps the paragraph colors."

Also add a shared debug assertion that checks the span contract (sorted, non-empty, non-overlapping, inside the line content) after every scanner call in the CLI path, as the review suggests, and run the full test suite in a debug build with it.

Constraints:
- No `unsafe` (`#![forbid(unsafe_code)]`). No new dependency.
- With highlighting off, the 0.1 speed must not change: run the M1 sparse and M2 JSON benchmarks before and after with `--highlight never` and report the numbers. Report the highlighting speed of one text and one JSON input before and after, too.
- Run at most 4 heavy jobs at the same time (security audits run on this machine too): `cargo test -j 4`, `--test-threads=4`.
- Rust: `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`.
- `cargo test` (PTY tests included), `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `python3 scripts/generate-third-party-notices.py --check` must be clean.
- Write docs and comments in ASD-STE100 Simplified Technical English.
- Commit on your branch with clear messages, one commit per finding where practical. Do not add Co-Authored-By lines. Do not push and do not merge to main.

Report (in worker_done): commits, per finding what you changed and the test that proves it, the memory and speed numbers, and any decision you had to make.
Placement: this machine (local), the user named it.
