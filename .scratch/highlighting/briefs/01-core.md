Implement issue 01 of the syntax highlighting feature of `sect` (Rust CLI, repo root = your worktree).

Read first, in this order:
1. `.scratch/highlighting/spec.md` (the contract for the whole feature; all decisions are final).
2. `.scratch/highlighting/issues/01-core-seam.md` (your task and its "Done when").
3. `GLOSSARY.md` (use its terms in names and docs), `src/color.rs`, `src/sink.rs`, `src/lib.rs`, `src/cli.rs`, `src/text.rs`, `src/structured.rs`.

What you deliver:
- The `src/highlight/` module with the seam: the token class enum (spec 6), the highlighter trait (one call per printed line that returns sorted, non-overlapping class spans; one call that advances the state over bytes that are not printed), the syntax registry (names, aliases, families of spec 5.1, with stubs for the syntaxes that later issues implement: a stub returns no spans), the detection framework (spec 5.2: extension step, a scoring step into which each family registers its markers; it never waits for more input), the escape renderer (spec 3 and 4) and the tag renderer (spec 12).
- A plain-text stub highlighter that colors only log-level words, so that the path works end to end.
- One placeholder dark theme at depth 24 only. Parse `--theme`, `--list-themes`, `--color-depth` and `SECT_THEME`, but issue 02 wires them (accept the values, ignore them for now, document that in a TODO naming issue 02).
- CLI: `--highlight auto|always|never`, `--syntax NAME`, `--list-syntaxes`, and the rules of spec 2 exactly. Update `--help`.
- Sink: highlighted lines, headers and line numbers in theme styles, hit style over the syntax style, and a call that passes the bytes that are not printed (spec 8). Text mode and structured mode call it, only when highlighting is on. When highlighting is off, the old code path must run unchanged.
- Test harnesses that later issues reuse: the golden test runner (`tests/highlight/<syntax>/NAME.in` and `NAME.tags`, an env var or a small script to regenerate the tags files) and the strip property test (spec 3).
- Update `.scratch/section-cli/spec.md` sections 5 and 8 as spec 10 of the highlighting spec says.
- Module docs in `src/highlight/mod.rs` that explain the seam to the workers of issues 02-09: they will add one file per syntax family and must not need to change the core. Make that true: adding a syntax must be one new file plus one registry line.

Constraints:
- Hand-written code, no regex engine and no highlighting crate in the highlight path. No `unsafe`.
- Keep the 0.1 speed with highlighting off: run the M1 sparse benchmark and the M2 JSON benchmark before and after (see `scripts/` and `.scratch/section-cli/reports/04-*`), with `--highlight never`, and report the numbers.
- Run at most 4 heavy jobs at the same time on this machine (other workers run too): use `cargo test -j 4` style limits and `--test-threads=4`.
- Rust is at `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` must be clean.
- Write docs and comments in ASD-STE100 Simplified Technical English.
- Commit on your branch with clear messages. Do not add Co-Authored-By lines. Do not push and do not merge to main.

Report (in worker_done): the commit list, the seam API in short (trait, registry, renderer, sink calls), the benchmark numbers before and after, the test results, and anything in the spec that was unclear or that you had to decide.
Placement: this machine (local), the user named it.
