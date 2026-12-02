# YAML as a full structured format (opus)

Task: after the issue 09 review fixes, plug the YAML engine of issue 06 (on main since f963a7f) into structured mode. Branch `i09-opus`, after `git merge main` (c32c59a).

## Result

| Point | What was done | Tests |
|---|---|---|
| 1. Dispatch, `-f yaml` | `-f yaml` (also `-f yml`) selects YAML; the engine arm is `crate::yaml::select`. `--begin`/`--until` with `-f yaml` is a usage error, as for the other formats. | `cli::tests`, `tests/cli.rs` |
| 2. Detection | Extensions `.yaml` and `.yml` (ASCII case ignored). The sniff selects YAML only on complete evidence: the input starts with a `---` line (or with `%YAML`, other directives and then a `---` line), and the first line after it that is not blank and not a comment is a complete mapping line (`key:` or `key: value`, a plain or quoted key, also after `- `). All other input is text. A wrong sniff (the engine finds a syntax error) goes back to text from the first byte with no error; with `-f` or the extension the error stays. | `detect::tests::yaml_needs_a_document_mark_and_a_mapping_line`, `yaml_input`, `yaml_rules.case` |
| 3. Emitter | The shared emitter with `Syntax::of(Yaml)`: complete lines, a `#` comment after a member, `,` rules for flow collections (no trailing-comma rule: YAML permits it). The engine gives the leading comment lines of a member and its trailing deeper comments; the emitter prints them. Column padding for a member that starts inside a line (`a` in `- a:` with deeper lines), `-v` (document marks stay), `-c`, `-n`, hit colors, multi-document streams, the source line ending (CR LF) for a member inside a line. | `tests/cases/yaml_*.case`, `yaml_input` |
| 4. Prefilter | Sound by construction for YAML spellings (below). | `prefilter::tests::yaml_spellings`, both property tests |
| 5. `-o` with YAML input | `src/convert/yaml.rs`: the events of `libyaml-safer` (already a dependency for YAML output) over the prefix that the engine validated, a tree of each document, then a pruned copy with the members of the engine at their paths. Aliases are resolved (the anchored node is copied whole); merge keys `<<` are not expanded. Scalars get the types of the YAML 1.2 core schema. One output document for each input document with output. | `convert::yaml::tests::core_schema`, `random_yaml_flow_paths_and_values_follow_engine_ranges`, cases with `-o` |
| 6. Encodings | As for the other formats: the byte-order mark, `--encoding` (UTF-16 with and without a mark, legacy encodings), conversion to UTF-8 before the engine, `--output-encoding same`. | `yaml_input` |

New conformance cases: `yaml_kubernetes.case` (multi-document manifests), `yaml_ansible.case` (a playbook, found by the sniff), `yaml_home_assistant.case` (`!include`, comments, no document mark), `yaml_compose.case` (flow sequences, `-v` of a flow item, `-o toml`), `yaml_rules.case` (block scalars, folding, empty values, aliases, merge keys, comments, escapes, parse errors, the fall-back).

## The YAML prefilter, and why it is sound

A YAML file is one stream: the engine runs on the whole stream, so the prefilter decides for the whole stream.

- A backslash anywhere: the engine runs (double-quoted escapes). NEL, LS or PS anywhere: the engine runs.
- Without them, the text of a scalar differs from its raw bytes only in white space and quotes. Line folding and the indentation of multi-line, quoted and block scalars change a run of spaces, tabs, CR and LF into another non-empty run (a space, an LF, more LF); `''` in a single-quoted scalar is `'`. Each other character is as written, in the same order, and two characters that are side by side in the text are side by side in the raw bytes (only an escaped line break joins two lines with nothing between, and it needs a backslash).
- So: each run of white space becomes one space and each run of `'` becomes one `'`, in the literals and in the document (in pieces of 64 KiB). If no changed literal is in the changed document, no scalar can match. A literal without white space and without `'` needs only the raw search.
- An alias is tested as `*name`, which is in the raw bytes. Anchors and tags are not tested; they only add bytes.

The oracle test checks this: YAML documents with random spellings (double-quoted escapes `\x`, `\u`, `\U`, short escapes, `\ `; single quotes with `''`; plain and quoted values folded over lines; literal `|2-` and folded `>2-` block scalars; flow items; CRLF), half of them with no backslash so that only the folding rule can prove a match. Options at random as in the other formats. A mutation that removes the folding rule, the quote rule or the backslash rule makes the test fail.

## Throughput

Apple silicon, low power mode, 250 MB YAML (`scripts/make-structured-inputs.py --only yaml`: 1.33 million block sequence items, each a mapping with a comment, a flow sequence and a nested mapping; one in 10 000 holds "needle"). `scripts/structured-bench.py --format YAML --runs 3`, median, decimal MB/s:

| Case | MB/s |
|---|---:|
| engine alone (`examples/yaml_bench.rs`, `select` without output) | 198 to 203 |
| `sect '.*needle.*'` (no prefilter: engine and output) | 172 |
| `sect --strict needle` | 176 |
| `sect needle` (default; "needle" is in the stream, so the engine runs) | 178 |
| `sect --strict -c zzneedle` (no match) | 184 |
| `sect -c zzneedle` (default, no match: the prefilter skips the stream) | 3861 |

Peak memory for `sect needle` on the 250 MB file: 253 MB (the stream and the result). `yq` is not installed on this computer.

## Points that were not clear, and what I chose

1. Sniff: "a leading `---` line" is read strictly: comment lines before `---` are not evidence (a Markdown file can start with `# Title` and `---`). A Markdown file with front matter (`---`, `title: x`) is sniffed as YAML; its body usually is not valid YAML, so it falls back to text, but a body that parses as YAML scalars is processed as YAML.
2. `-l` with a whole document: the ruling says that without `--strict` an error after the first selection is not reported. The whole document is parsed in one engine run, so I now drop the error of that run when `-l` has a selection (no `-v`). This also applies to JSON, TOML and XML documents (before, a JSON document with an error after a match gave exit 2 with `-l`).
3. `-v` in YAML block context can leave a `- ` with nothing after it (the member was the first key of the item). The spec says that `-v` output is not always a valid document.
4. `-o` with a multi-document stream: one output document for each input document with output. YAML output then has an explicit `---` before each document, JSON output one compact value on each line (as for JSON Lines), TOML output a `# ---` line between the documents. An empty document gives no output.
5. Conversion parses with `libyaml-safer` (a YAML 1.1 parser), over the prefix that the YAML engine accepted. Input that the engine accepts and libyaml rejects gives the error "cannot convert YAML input: ...". Scalar types follow the YAML 1.2 core schema (`yes`, `on` are strings; `0o17` is 15, `0x1F` is 31, `012` is 12, `.5` is 0.5, `.inf` and `.nan` as in the other formats).
6. A key that is a collection (`? [a, b]`) cannot be converted: an error. A scalar key of another type (`1: x`) becomes the text of the key.
7. Nested aliases that grow without limit ("billion laughs"): the copies of one document are limited to one million nodes, then an error.
8. One backslash anywhere in a YAML stream makes the prefilter run the engine on the whole stream. A finer rule would need the quoting context; I chose the simple rule that is sound by construction.

## Checks

- `cargo test --release`: 287 passed, 0 failed, 6 ignored (this includes the YAML engine tests from main).
- `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo check --target x86_64-pc-windows-msvc --all-targets`: clean.
- Text-mode A/B against main c32c59a (`scripts/ab.py`, interleaved, low power mode; GB/s main, then this branch, then the ratio). The ratios from 0.99x to 1.00x are in the noise of earlier runs (0.98x to 1.01x); the text path did not change, only the sniff of an input that starts with `-` or `%`.

| Pattern | Input | main | i09 | Ratio |
|---|---|---:|---:|---:|
| `router bgp 65042` | cisco_1gb.cfg | 10.22 | 10.12 | 0.99x |
| `^router bgp 65042$` | cisco_1gb.cfg | 9.07 | 8.96 | 0.99x |
| `^interface` | cisco_1gb.cfg | 1.38 | 1.38 | 1.00x |
| `^interface` | all_match.cfg | 1.27 | 1.27 | 1.00x |
| `-i ROUTER BGP 65042` | cisco_1gb.cfg | 4.91 | 4.91 | 1.00x |
| `-p activate` | cisco_1gb.cfg | 5.39 | 5.41 | 1.00x |
| `^router bgp 65042$` | cisco_250mb_crlf.cfg | 9.46 | 9.34 | 0.99x |
| `interface[^Z]*65042` | cross_line_5mb.cfg | 1.07 | 1.07 | 1.00x |
| `-t NEEDLE_AT_END` | huge_block_500mb.cfg | 0.84 | 0.84 | 1.00x |


## Addendum: fixes after the reviews of Fable and astra

Both reviews (`09y-review-fable.md`: 2 blockers, 7 majors, 6 minors; `09y-review-astra.md`: 1 blocker, 8 majors, 4 minors) are in this one section. The rulings are in spec section 7, "Rulings after the YAML integration reviews". The YAML conversion reader (`src/convert/yaml.rs`) and the YAML emitter (`src/convert/serialize.rs`) are rewritten by other workers; their defects are not in this list. Each fix has a test that failed before the fix.

| Review item | Fix | Test |
|---|---|---|
| Fable M1, m6: the prefilter skips a block scalar at the end of input with no line break (`k: \|` + `  a`, pattern `a\n`) | Engine (`src/yaml/scalar.rs`, the smallest change): a block scalar whose last content line has no line break gets no final LF in the text. Prefilter: the end of input counts as white space in the folded search, so the argument is complete also without the engine change. The engine tests that compare with saphyr-parser accept exactly this one difference (`same` in `tests/yaml_random.rs`). | `yaml::scalar::tests::block_scalars`, `prefilter::tests::yaml_spellings`, `structured::property::block_scalars_at_the_end_of_input` (a mutation of the engine and the prefilter makes it fail), `yaml_review_fixes` |
| Fable M2: Markdown with front matter is read as YAML | The sniff needs the evidence after each `---` line of the stream (the next line that is not blank and not a comment is a mapping line or a block sequence item); the check runs on the whole stream before the engine. If not, the input is text from its first byte. The extensions `.md`, `.markdown`, `.mdx`, `.txt` and `.log` are never sniffed. | `detect::tests::yaml_evidence_after_each_marker`, `detect::tests::never_sniffed_extensions`, `yaml_review.case`, `yaml_review_fixes` |
| Fable M7: a one-line member after `- ` is printed at column 0 | In YAML, a member with only indentation and `- ` or `? ` marks before it on its line gets spaces up to its column, also with one line; with `-n` the spaces come after the number. | `emit::tests::item_marks`, `yaml_review.case`, `yaml_ansible.case` (one expected output changed) |
| Fable m4, astra choice 3: `-v` leaves `- ` with a trailing blank | When `-v` removes a member after a `- ` mark and the line ends after it, the blanks between the mark and the member go too; the mark stays. Before a comment the blank stays (`-# c` would be a scalar). | `yaml_review.case` |
| Fable m5: generated documents always end with LF | Both property tests now make YAML input without a final line break (25 %), clip block scalars in the spelling test, and patterns with LF. | `structured::property::*` |
| Fable spec gap 8, task item 6: `--strict` is not a reference | The property tests already compare with `use_prefilter = false`. The new integration helper `same_as_no_prefilter` adds a pattern with no literal (`[^\s\S]`). | `yaml_review_fixes` |
| astra minor (detect.rs:220): `'don''t': yes` and `-foo: val` are not evidence | A single-quoted key can hold `''`; a plain key can start with `-`, `?` or `:` when a character that is not a blank follows. | `detect::tests::yaml_needs_a_document_mark_and_a_mapping_line` |
| astra minor (detect.rs:155): `--- {` is evidence | After `---` only blanks and a comment are permitted. | same, `yaml_review.case` |

Shared items that astra found through YAML (task item 5), checked on main after the merge:

- Headers in converted output for two YAML files: on main they are YAML comments (`# ==> a.yml <==`) and JSON output has no headers. Fixed on main.
- A malformed prefix with `-o` (`a: 1` + `b: [`): no converted document, the error with its position. Fixed on main.
- A wrong sniff with `-o`: the YAML error with its position (`xnoext:4:1: invalid YAML`). Fixed on main. A `.txt` file is now never sniffed, so `-o` there gives "requires structured input (use -f FMT ...)".
- A second TOML document is an error; stream framing comes from the input documents. Fixed on main.

Not fixed here, with the reason:

- Fable B1, B2, M3, M4, M5, m1, m2, m3 and astra blocker and majors in `src/convert/yaml.rs` and `src/convert/serialize.rs` (second parser, panics, memory, anchors, collection keys inside keys, value changes, `1.0e+3`, `-0`, core tags): these files are rewritten by the YAML engine author and the i08-sol worker; the task forbids edits there.
- astra choice 2: `-l` does not stop reading early for a YAML stream: the stream is one engine run, so the input is read to its end before the first selection is known. The exit status follows the ruling. An incremental selector is a change of the engine contract.

Checks at the commit: `cargo test --release` 298 passed, 0 failed, 6 ignored (`tests/readme_examples.rs` included); `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` and `cargo check --target x86_64-pc-windows-msvc --all-targets` clean.

Text-mode A/B against main 56e01f7 (`scripts/ab.py`, interleaved, low power mode; GB/s main, then this branch, then the ratio):

| Pattern | Input | main | i09 | Ratio |
|---|---|---:|---:|---:|
| `router bgp 65042` | cisco_1gb.cfg | 10.51 | 10.54 | 1.00x |
| `^router bgp 65042$` | cisco_1gb.cfg | 9.26 | 9.28 | 1.00x |
| `^interface` | cisco_1gb.cfg | 1.39 | 1.39 | 1.00x |
| `^interface` | all_match.cfg | 1.27 | 1.28 | 1.01x |
| `-i ROUTER BGP 65042` | cisco_1gb.cfg | 4.94 | 4.95 | 1.00x |
| `-p activate` | cisco_1gb.cfg | 5.42 | 5.44 | 1.00x |
| `^router bgp 65042$` | cisco_250mb_crlf.cfg | 9.46 | 9.49 | 1.00x |
| `interface[^Z]*65042` | cross_line_5mb.cfg | 1.03 | 1.03 | 0.99x |
| `-t NEEDLE_AT_END` | huge_block_500mb.cfg | 0.84 | 0.84 | 1.00x |
