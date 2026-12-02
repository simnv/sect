# Issue 08 output conversion

## Design

The existing engines still decide every selection. The structured route decodes input as before and branches into conversion once per whole document or JSON Lines chunk. Conversion functions are kept out of the byte-exact hot path by cold, non-inlined entry points. Without `-o`, the engine and byte emitter run without constructing conversion values or allocating conversion buffers. Count and file-list modes use the existing emitter even with `-o`.

The conversion module replays source positions against the selected ranges. JSON reuses the engine's string decoder and keeps number spans. TOML reuses the maintained parser's span events and keeps source-order path metadata, including the active item in each array of tables. It does not decode unselected scalar values. XML reuses quick-xml and the engine's character-data decoder, keeping sibling occurrence counts and source order even for omitted children. None of the passes contains a second matcher or changes `src/format.rs`. YAML input can add a separate replay arm when its selection engine lands.

The JSON serializer is `serde_json 1.0.154` with `raw_value`, promoted from a dev dependency, and its existing `serde_core 1.0.228` now supplies the serializer traits directly. The new packages are `libyaml-safer 0.3.0` for YAML events and `toml_writer 1.2.0+spec-1.1.0` for TOML syntax and string escaping. The selected values never round-trip through machine floats. [YAML emitter documentation](https://docs.rs/libyaml-safer/latest/libyaml_safer/struct.Emitter.html), [TOML writer documentation](https://docs.rs/toml_writer/latest/toml_writer/).

## Choices where the spec leaves room

- XML keeps the root name as a key. Attributes precede child or text fields. Mixed text and CDATA runs share a single `#text` string in source order. The regular runs use the engine's raw-whitespace trimming rule. Repeated child names keep an array even when only one occurrence survives. Their field position is the first source occurrence.
- JSON Lines emits one compact JSON record per line, even with `--pretty`. Normal JSON uses two spaces on a terminal by default and honors the last explicit toggle. JSON Lines to YAML uses `---` document starts. TOML defines no stream framing, so JSON Lines to TOML uses standalone documents separated by a reserved `# ---` line. TOML strings use escaped newlines so they cannot contain the delimiter as a line. Each file retains the existing filename header rules.
- A positive no-match emits no document. Inversion keeps surviving empty containers and unmatched valid JSON Lines records, while removing a selected document root entirely. Positive conversion recovers completed selections on a syntax error. Inversion of malformed input reports the error and omits that document rather than treating truncated text as values. Unmatched records still go through input validation when they must be serialized for inverted output.
- JSON output keeps duplicate JSON names in source order. YAML and TOML reject duplicate names because their mappings cannot represent them. TOML also rejects out-of-range signed integers, non-table roots and null at any depth. TOML inline tables preserve field order. TOML dates preserve their source spelling as strings in JSON and YAML and as dates in TOML. TOML's nonfinite floats keep their spelling as strings in JSON, which has no numeric representation for these values. YAML uses its core schema spellings.
- The replay and serializers bound output nesting and report an error for deeply nested conversion. YAML input and its anchor, alias and multi-document rules remain pending the YAML engine branch, as scoped by the dispatch.

## Validation

- Commit `f6410d148800f47bb25cd41f28707fcedac1f74e` on `i08-sol`. The worktree was clean after the commit. No merge or push.
- Test-first evidence. Against the original binary, 43 of the first 51 conversion fixtures failed and all three initial integration tests failed with the unsupported `-o` error. The final suite passed 187 tests with no failures and six existing ignores. Its conformance runner checked 311 fixtures, including 60 new conversion cases for all 12 available input/output pairs and conversion rules. The projection property checked 192 generated documents with own, parent and top scopes and inversion. The integration suite also covered a real PTY, encoded output, a 10,000-level nesting error and diagnostics for unrepresentable TOML.
- `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `git diff --check`, `cargo check --target x86_64-pc-windows-msvc --all-targets`, and `cargo build --release --bin sect` passed. The Windows target was checked, not executed. The macOS compiler printed sandbox-specific Xcode cache warnings during linking but completed the build.
- An independent TOML output smoke test parsed with Python's `tomllib`. A further 450 malformed/truncated JSON, TOML and XML probes produced no panic and each nonempty JSON result parsed.

## Release size and byte-exact checks

The stripped arm64 macOS binary went from 2,453,520 bytes at `0136ce3` to 2,585,984 bytes. Conversion and its dependencies add 132,464 bytes (+5.40%) combined after LTO. This measurement does not attribute bytes to individual packages.

The same six generated inputs and arguments produced byte-identical stdout and stderr and the same exit status before and after without `-o`. Each table cell compares the median of 13 interleaved runs per binary. Peak RSS includes mapped code and is not an allocation count.

| Byte-exact workload | Wall time, ms | Peak RSS, MiB |
|---|---:|---:|
| JSON, sparse hit, 15.9 MB | 37.15 → 37.88 | 18.38 → 18.44 |
| JSON Lines, sparse hit, 15.7 MB | 9.72 → 9.47 | 3.20 → 3.23 |
| JSON Lines, dense hit, 15.7 MB | 54.17 → 53.78 | 3.44 → 3.47 |
| JSON Lines, no hits, 15.7 MB | 8.25 → 8.31 | 3.06 → 3.11 |
| XML, sparse hit, 2.7 MB | 18.50 → 19.66 | 5.62 → 5.67 |
| TOML, sparse hit, 2.6 MB | 22.88 → 23.08 | 5.48 → 5.56 |

The initial conversion build slowed the larger 13 MB TOML fixture. One 25-run interleaved comparison measured 101.99 ms for the baseline, 104.38 ms before keeping the conversion functions cold, and 101.88 ms with the final code. A separate batch measured 94.64 → 95.94 ms on that fixture.

The XML byte-exact throughput requirement is not fully met in these measurements. The small fixture was 1.16 ms slower in the final batch. The larger 13.3 MB XML fixture measured 76.11 → 80.29 ms wall time and 70.99 → 75.21 ms user CPU. A follow-up build with the original XML engine source intact and a separate conversion decoder did not recover the difference (76.23 ms baseline, 80.00 ms final, 80.63 ms detached), so that experiment was reverted. The output comparison remained exact. The byte-exact route does not allocate conversion buffers or build values, but these runs do not establish exact throughput or heap parity.
