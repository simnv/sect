Do the final cross-model code review of the syntax highlighting feature of `sect` (Rust CLI) before release 0.2.0. This is a read-only review: do not change product code. Write `.scratch/highlighting/reports/10-final-review-MODEL.md` (MODEL = `opus`) in this workspace and commit only that file.

Scope: `git diff v0.1.0..main -- src tests Cargo.toml` (the highlighting feature, its fixes, and the 0.1 security fixes on main). Read first: `.scratch/highlighting/spec.md` (final contract), the earlier reports in `.scratch/highlighting/reports/` (01 review, 11 security audits, scanner fixes) so that you do not repeat fixed findings, and `src/highlight/mod.rs`.

Check:
1. Spec conformance, section by section (2, 3, 4, 5, 6, 7, 8, 9, 11). List each deviation.
2. Correctness: span contract, CRLF and last line without LF, multiple files, `-n`, `-v`, `-p`/`-t`, range and line filters, JSON Lines `-w`, `-o` hits, encodings, read errors, closed pipe, `--line-buffered`.
3. Each fix from the earlier reports is really fixed (run the reproducers in `reports/11-repro-*` and the commands in the 01 review).
4. Code quality that matters for maintenance: dead code from the removed terminal query, duplicated scanners or token checks, module docs that no longer match the code, tests that test nothing.
5. Windows and Linux: code paths under `cfg` that the macOS run does not test.

For each finding: severity (high/medium/low), file:line, reproducer, fix suggestion. Run commands to confirm (Rust: `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`; `cargo build --release -j 2` at most; a docs worker runs benchmarks at the same time, so do not run long benchmarks).
Placement: this machine (local), the user named it.
