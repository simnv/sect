# 06: YAML

Status: ready-for-agent
Milestone: M3
Blocked by: 05
Mode: competition. Three implementers build this task separately. Reviewers select one result.

## Scope change (2026-12-02): engine only

The seam is fixed in `src/format.rs`: read its module documentation first, it is the contract. This task now delivers ONLY the engine module(s) with the entry point `pub fn select(input: &[u8], query: &Query<'_>) -> Selection`. Format detection, expansion to complete lines, `-v`, `-c`, `-n`, output, the CLI options and JSON Lines streaming are issue 09 and are NOT a part of this task. Where the text below names CLI options or output, read it as the rule that the engine must make possible (which member, which range, which scope).

Files you may change: your engine module(s) under `src/`, one `pub mod` line for each in `src/lib.rs`, `Cargo.toml` and `Cargo.lock` for your parser dependency, and new test files under `tests/`. Do not change other files: other workers change them at the same time.

Tests: unit tests in the module and an integration test file that calls `sect_cli::<module>::select` directly. Check `Selection::check` on each result, and add a property or fuzz-style test with random documents and random damage (truncation, byte flips): no panic, invariants hold. Add a deep-nesting test (10 000 levels). Report the throughput of `select` alone on a large input (a small `examples/` or test-only timing program is acceptable).

## Goal

YAML mode with byte-exact output, on the format seam of issue 05. This is the highest technical risk of the project: see `research/03-rust-tech.md`, section 1 (YAML rows) and risk 2.

## Scope

- Parse with `saphyr-parser` events (or another parser if you prove it better). Its markers count characters, not bytes: build and test a character-to-byte mapping that is correct for non-ASCII text, CRLF and a byte-order mark.
- Keys and scalar values are tested (plain, quoted, block scalars `|` and `>`; the tested text is the scalar value as the parser gives it). `-k`, `-V`, `-p`, `-t`, `-v`, `-c`, `-n`.
- A selected member is printed as its complete source lines: the key line, the nested block, comments inside the block. Comment lines directly above the key at the same indentation belong to the member. Trailing blank lines do not.
- Sequences: a match on a scalar item selects that item; a match in a mapping inside a sequence item selects that member; `-p` on it selects the sequence item (with its `- ` mark).
- Flow style (`{a: 1, b: [2, 3]}`) on one line: print the member bytes and LF, as one-line JSON.
- Multi-document streams (`---`), anchors and aliases (an alias is a scalar value with the text `*name`; do not expand), tags, merge keys (no expansion).
- Detection: extension `.yaml` / `.yml`; sniff only on a leading `---` line or `%YAML`, plus mapping lines. Other input stays `text`.
- Parse errors as spec section 7.

## Constraints

- No full DOM if the parser permits it. Memory can grow with the open ancestors, not with the document size, where possible; state clearly in the report what you reached.
- All existing conformance cases stay green. New cases under `tests/cases/yaml_*.case`: Kubernetes manifests, Ansible playbooks, Home Assistant configuration, docker-compose files, block scalars, comments, non-ASCII, CRLF, multi-document.
- The property test of issue 05 applies: each output range is a sub-slice of the input.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; throughput on a YAML file of 100 MB or more is in the report, compared with `yq`; the work is committed on the worktree branch; the report describes the offset mapping and its known limits.

## Comments
