Implement issue 08 of the syntax highlighting feature of `sect` (Rust CLI, repo root = your worktree).

Read first, in this order:
1. `.scratch/highlighting/spec.md` (the contract for the whole feature; all decisions are final).
2. `.scratch/highlighting/issues/08-routeros-fortios-sros.md` (your task and its "Done when").
3. `src/highlight/mod.rs` (the seam from issue 01: trait, registry, renderers, sink calls; follow its rules), `tests/highlighting.rs` and `tests/highlight/` (golden and strip-property harnesses), `GLOSSARY.md`.

Other workers implement other issues (02, 04, 05-09) at the same time in other worktrees. Reuse the shared token checks of issue 03 in `src/highlight/tokens.rs` (addresses, MACs, numbers, status words, quotes) and the plain-text scanner in `src/highlight/registry/text.rs` as a model; add to `tokens.rs` only new shared checks, and list them in your report. Stay inside the files of your issue: your own file(s) under `src/highlight/`, your registry line, your golden files under `tests/highlight/<syntax>/`, and your own test file `tests/highlight_<topic>.rs`. If you must change the core seam (`src/highlight/mod.rs`, `render.rs`, `state.rs`, `registry.rs`, `sink.rs`, `text.rs`, `structured.rs`), keep the change minimal and list it in your report, because other workers may change the same file.

Constraints:
- Hand-written code, no regex engine in the highlight path. No `unsafe`. No new dependency. Keyword lists: only from the sources that spec 7.1 and your issue allow; record the source of each list in the code and add each source with its licence text to `THIRD-PARTY-NOTICES`.
- Speed: at least 100 MB/s of printed output for your syntax, linear time on hostile input (add a test that measures work or a time ratio at two input sizes). Report the numbers.
- Run at most 4 heavy jobs at the same time on this machine (other workers run too): use `cargo test -j 4`, `--test-threads=4`.
- Rust: `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` must be clean. Some tests run sect in a PTY (python3 pty); make sure they run and pass.
- Fixtures are synthetic (spec 12): documentation addresses, example names, no real secrets.
- Write docs and comments in ASD-STE100 Simplified Technical English.
- Commit on your branch with clear messages. Do not add Co-Authored-By lines. Do not push and do not merge to main.

Detection: register your family and variant markers in the scoring step (spec 5.2) and add tests that realistic samples of every other family do NOT score as yours.

Report (in worker_done): commits, what you implemented, changes to the core seam (if any), speed and linear-time numbers, test results, and anything in the spec that was unclear or that you had to decide.
Placement: this machine (local), the user named it.
