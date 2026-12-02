# 08: Output conversion (`-o`)

Status: ready-for-agent
Milestone: M4
Blocked by: 05, 06, 07
Owner: Codex sol high fast

## Goal

`-o json|yaml|toml` as spec section 8: one merged document that is a pruned copy of the input tree with each selected member at its original path.

## Scope

- A second code path that builds values for the selected members only, with the path from the root. Unselected siblings are not built.
- Input formats: JSON, JSON Lines, YAML, TOML, XML. Output formats: JSON, YAML, TOML.
- Rules:
  - Object keys keep input order. A selected array element keeps its place in a shorter array (order kept, unselected elements dropped).
  - JSON Lines input: one merged output record per input record that has a selection (JSON output is then JSON Lines).
  - YAML multi-document input: one output document per input document that has a selection.
  - XML input: an element becomes an object; attributes are keys with the prefix `@`; text is the key `#text`; repeated child elements become an array.
  - TOML output cannot hold `null` or a root that is not a table: this is an error with a clear message, exit code 2.
  - Numbers keep their source text where the output format permits it (no float round trip damage); dates from TOML become strings in JSON.
  - YAML anchors and aliases are resolved in converted output.
- JSON output is pretty-printed with 2 spaces on a terminal and compact when piped; `--pretty` / `--compact` override.
- `-o` with `-f text` (or detected text) is a usage error. `-o` with `-v` prints the document without the selected members. `-c`, `-n`, `--include`, `--exclude` with `-o`: `-c` works as without `-o`; the others are a usage error.

## Constraints

- The default (byte-exact) path must not become slower or use more memory.
- Serializers: `serde_json` for JSON; for YAML and TOML choose maintained crates and name them in the report.
- New cases under `tests/cases/convert_*.case` for each input and output pair.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; the work is committed on the worktree branch.

## Comments
