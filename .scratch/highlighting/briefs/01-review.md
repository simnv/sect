Review issue 01 of the syntax highlighting feature of `sect` (Rust CLI). This is a read-only code review: do not change code. Write your report to `.scratch/highlighting/reports/01-review-astra.md` in this workspace and commit only that file.

Read: `.scratch/highlighting/spec.md` (the contract), `.scratch/highlighting/issues/01-core-seam.md`, then the change: `git diff 6968710..4c630de -- src tests` (commits 04bb0c4 and 4c630de). Main files: `src/highlight/`, `src/sink.rs`, `src/text.rs`, `src/structured.rs`, `src/emit.rs`, `src/cli.rs`, `tests/highlighting.rs`.

Check:
1. Spec conformance: spec 2 (when on, pipe rules, `--color never` wins, `-c`/`-l`), 3 (strip property, reset before each line ending), 4 (hit style), 5.2 (detection never waits for input), 8 (non-printed bytes reach the highlighter in input order, only when highlighting is on), 10 (product spec edits).
2. The seam: can issues 02-09 add a syntax with one new file and one registry line? Is the trait enough for cross-line state (Markdown fences with a nested highlighter, IOS banners, YAML block scalars, TOML multi-line strings)? Is the span contract (sorted, non-overlapping, inside the line content) checked?
3. Correctness bugs: off-by-one at CRLF, lines without LF at EOF, `-n` with highlighting, multiple files and headers, `-v`, `-p`/`-t` held blocks, `--begin`/`--until`/`--include`/`--exclude` (are filtered-out lines passed as skipped bytes?), JSON Lines `-w`, read errors in the middle of an input.
4. The off path: with highlighting off, does any new cost or behaviour reach the 0.1 path?
5. Security: escape injection through content, syntax names, file names; unbounded memory; non-linear loops.

For each finding: severity (high/medium/low), file:line, a reproducer command where possible, and a fix suggestion. Run commands to confirm findings (Rust: `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`; use `cargo build --release -j 2` at most, other workers build at the same time).
Placement: this machine (local), the user named it.
