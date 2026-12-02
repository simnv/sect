# 09: Structured-mode integration

Status: ready-for-agent
Milestone: M2 / M3
Blocked by: 01b, 02, 03, 05 (JSON engine); 06 and 07 plug in when they are merged

## Goal

Connect the format engines (`src/format.rs` seam: `select(input, query) -> Selection`) to the command line, so that `sect PATTERN file.json` works as spec sections 6 and 7 define.

## Scope

- Options `-f/--format`, `-k/--key`, `-V/--value`. `-p`/`-t` map to `Scope::Parent`/`Scope::Top`.
- Format detection of spec section 6: `-f`, then extension, then a sniff of up to 16 KiB; stdin is replayed after the sniff with no data loss. `--begin`/`--until` with `-f auto` select text; with an explicit structured format they are a usage error. A format with no engine yet is text in `auto` mode and an error with an explicit `-f`.
- Encoding: the engines read UTF-8 only. Before an engine runs, use the byte-order mark, `--encoding`, and for XML the `encoding` attribute of the XML declaration to convert the input (the decoder of issue 03). See spec section 7, "Encoding of structured input".
- The value matcher: the plain-value compile mode of the matcher (issue 01b, item 6).
- Reading: a structured document is read completely (memory map for a regular file where safe, or a read to the end). JSON Lines is streamed line by line with constant memory: each line is one document for the JSON engine.
- The emitter, shared by all formats:
  - Line expansion: if only spaces or tabs are before the member on its first line, and after its last byte the line holds only spaces, tabs, an optional `,` and (for YAML and TOML) an optional `#` comment, print the complete source lines. If not, print the member bytes and LF.
  - A member that starts in the middle of a line and has more than one line is printed with spaces up to the column of its start before its first line (spec section 7).
  - `-v`: print the input without the selected members. A member that fills complete lines is removed with its lines; a member inside a line is removed with one adjacent separator (`,`) so that pretty JSON stays valid where possible.
  - `-c`: the number of members. `-n`: line numbers of the printed lines, `N:` for a line that contains a hit. Line filters, headers, color (hits), `-l` and exit codes as in text mode, through the existing sink.
  - Parse error: print what was selected before the error, then `sect: FILE:LINE:COL: message` (the text names `-f text`), exit code 2. For JSON Lines the error names the line, and processing continues with the next line.
- Conformance cases `tests/cases/json_*.case` (later `yaml_*`, `toml_*`, `xml_*`) for each rule, and a property test: each output byte comes from the input in order.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; text mode speed is unchanged (run the M1 gates); JSON and JSON Lines throughput against `jq` is in the report; the work is committed on the worktree branch.

## Comments
