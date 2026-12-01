# 01: Text-mode core

Status: ready-for-agent
Milestone: M1
Mode: competition. Three implementers build this task separately, each in its own worktree. Reviewers select one result.

## Goal

Implement the text (indentation) mode of `sect` as the spec defines it: `.scratch/section-cli/spec.md`, sections 3, 4 and 5. Read the spec first. Read `research/04-semantics-verified.md` if a Cisco behavior is not clear.

## In scope

- Argument parsing for: `PATTERN`, `FILE...`, `-`, `-e`, `-i`, `-F`, `-p`, `-t`, `-v`, `-c`, `--begin`, `--until`, `--include`, `--exclude`, `-n`, `--tab-width`, `-f text|auto` (both mean text for now), `--no-filename`, `-h/--help`, `--version`. Short options can be combined (`-vp`), and `--opt=value` works. `--` ends the options.
- Input from stdin and from one or more files, with the `==> FILE <==` headers of spec section 5.
- The four stages in the fixed order of spec 4.4, the count rules of 4.5, the line numbers of 4.6.
- Exit codes and error messages of spec section 5. Quiet exit on a closed output pipe.
- CRLF input and a last line without LF, as spec 4.1.
- Input that is not valid UTF-8 must work (byte API).

## Not in scope (later issues, but do not block them)

`-r`, `-g`, `-l`, color, `--encoding` and byte-order marks, `--cisco`, structured formats, `-o`. An option that is not in scope gives a clear "not supported yet" error with exit code 2.

## Design constraints

- Library crate `sect_cli` holds the logic; the two binaries call `sect_cli::run()`. Keep these module seams, because later issues add formats and decoration:
  - argument parsing produces one plain `Config` struct;
  - a matcher type that hides `regex::bytes` (later: `--cisco`, key/value targets);
  - the text engine takes input bytes or a reader plus the matcher, and tells a sink which lines are selected and which of them matched;
  - one shared sink does the line filters, line numbers, headers, count and the buffered write. Structured formats will reuse this sink.
- Speed is a main goal of the product. Use byte slices, `memchr` for line ends, matchers compiled one time, a large buffer on a locked stdout, and no allocation per line in the default mode. Default mode and `-v` must use constant memory on stdin of any size; `-p` and `-t` hold at most the current top-level block (spec 4.7). Do not load the whole input when a streaming method exists. Do not add threads.
- Suggested crates: `regex`, `memchr`, `lexopt`. Keep the dependency list short. No `clap`. No `unsafe`.
- The code must build on Windows also (no Unix-only API without a `cfg`).

## Method

Test-first. `tests/cases/*.case` holds the conformance cases (format: see `tests/conformance.rs`). All given cases must pass. Do not change the expected output of a given case; if you think a case contradicts the spec, report it and continue with the spec text. Add your own cases for each behavior that has none (files and headers, CRLF, no final LF, invalid UTF-8, tabs, option forms, error paths). Tests that need files or raw bytes go in a separate Rust integration test.

Toolchain: run `export PATH=/opt/homebrew/opt/rustup/bin:$PATH` first; `cargo` is not on the default PATH. Run at most one heavy cargo job at a time and keep test threads small.

## Done when

- `cargo test` passes, `cargo clippy --all-targets -- -D warnings` is clean, `cargo fmt --check` is clean.
- `cargo build --release` succeeds and `target/release/sect` works on a file and on stdin.
- The work is committed on the branch of your worktree (commit messages without `Co-Authored-By` lines). Do not merge and do not push.
- Your report gives: the commit id, the test count, the clippy and fmt results, a short description of the engine design (how streaming and `-p`/`-t` buffering work), the throughput you measured on a text file of 200 MB or more made by you (command and numbers), and each point where the spec was not clear and what you chose.

## Comments
