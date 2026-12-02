# Issue 09: structured-mode integration (opus)

## Result

`sect PATTERN file.json`, `file.jsonl`, `file.toml`, `file.xml` and stdin with a sniff work, with `-k`, `-V`, `-p`/`-t`, `-v`, `-c`, `-n`, `--include`/`--exclude`, `-l`, `-r`/`-g`, headers, color of the hits, `--encoding`, `--output-encoding`, `--line-buffered` and the exit codes. New option `--strict` (coordinator ruling C).

Checks: `cargo test` 172 passed, 0 failed (6 ignored manual timing tests); `cargo clippy --all-targets -- -D warnings` clean; `cargo fmt --check` clean; `cargo check --target x86_64-pc-windows-msvc --all-targets` clean.

New tests: conformance `json_detect.case` (11), `json_output.case` (40), `json_lines.case` (17), `toml_mode.case` (11), `xml_mode.case` (12); `tests/structured_cli.rs` (8: extensions, error messages, headers and counts, `-r`, encodings, 10 000 levels, stdin replay, color); unit tests in `detect`, `emit`, `prefilter`, `structured`; the property test `structured::property` (6000 random documents of the four formats, 40 % damaged).

## Design

Modules: `src/detect.rs` (format detection), `src/emit.rs` (the emitter), `src/prefilter.rs` (literal prefilter), `src/structured.rs` (routing, reading, encoding, engine run, JSON Lines streaming), `src/structured_property.rs` (property test). Edits elsewhere are small: `cli.rs` (options), `lib.rs` (one `route` call at each of the three input sites, the exit code), `sink.rs` (`colors()` and `line_hits()` for span color), `color.rs` (`write_spans_line`).

### Detection

`-f`, then the extension (`.json`, `.jsonl`/`.ndjson`, `.toml`, `.xml`, `.yaml`/`.yml`; ASCII case ignored), then a sniff of at most 16 KiB. The sniff reads only while the evidence is open: on text the first read decides, so `tail -f log | sect x` starts at once. Rules: XML on `<?xml` and a space, or `<name` and a space, `>` or `/`. JSON Lines when the first two non-blank lines are each a complete JSON value and the first is an object or array (one line alone at end of input is JSON). JSON when the input starts with `{` or `[` and is one complete value, or the 16 KiB window is a valid start of one (cut at the last LF, or inside a long line when the window has no LF). The check uses the JSON engine with a query that tests nothing. For UTF-16 or a named encoding the window is decoded first. The sniffed bytes go back in front of the rest of the input (`Chain<&[u8], Fused<R>>`), so stdin loses nothing; `Fused` stops a second read after end of input on a terminal. YAML is a match arm that maps to text now: adding the engine is `Format::Yaml`, one `select` arm, the extension arm, a sniff rule and `comments` for YAML in the emitter.

### Reading and encoding

JSON, TOML, XML: a plain read to the end (no memory map, no `unsafe`; `File::read_to_end` reserves the file size). The byte-order mark, `--encoding` (with the issue 03 rulings), and for XML the `encoding` of the declaration select the conversion to UTF-8 (whole buffer with `encoding_rs`). A UTF-8 mark is cut off before the engine, so it is never printed. JSON Lines: chunks of complete lines (256 KiB, grows only for a longer line), constant memory; a small streaming decoder for other encodings. `select_output` gets the input encoding, so `--output-encoding same` works.

### Emitter

Shared by all formats, through the existing sink. Line expansion as the issue says (`#` comment only for TOML now; YAML later). A member that does not expand prints as its bytes and LF; the LF after the member in the input is used in place, else the member is copied once to a scratch buffer with an LF. Without `-n` and color the output goes to `Sink::lines` in bulk; with them line by line, `N:` for a line that holds a hit. Color paints the hit spans (new `Sink::line_hits`), not regex matches on the line. `-c` calls `Sink::section` for each member. `-v`: a member that fills complete lines is removed with its lines; a member inside a line with the `,` after it (and the spaces after that), else with the `,` before it, looking past an adjacent removed range (so `{"a":1,"b":2,"c":3}` without `b` and `c` is `{"a":1}`). Pieces of one output line are joined before they go to the sink, so the line filters see whole lines. Parse error: the members before the error (for `-v`, the lines before the error line), then a flush, then `sect: FILE:LINE:COL: invalid JSON: MESSAGE (use -f text to read it as text)`, exit 2. JSON Lines: the error names the line; the next line follows.

### Prefilter, and why it is sound

From each pattern (after `--cisco`, with `-i`, `-F`) the `regex-syntax` literal extractor gives a finite set of prefix or suffix literals (the longer shortest literal wins); each match starts or ends with one, so it contains one. No set (for example `.`, `x*`, `.*a.*`): no prefilter. A document can be skipped only if no decoded key or value can contain a literal:

- If the raw bytes hold a literal: run the engine.
- JSON: in valid JSON a backslash occurs only in strings and each one starts an escape, so decoding all escapes from left to right holds each decoded string as a substring. If no escape that can make a literal character is present (`\u` only, or any backslash if a literal has `"` `\` `/` BS FF LF CR TAB), the raw bytes decide. Else the escapes are decoded: a raw run longer than `2 * (max literal length - 1)` cannot hold a match, so only the text near each escape is kept and searched in 64 KiB pieces (bounded memory for any document size). Surrogates as the engine decodes them.
- XML: references start with `&`; the five entities and character references are decoded the same way (also in CDATA and comments: this only adds text where the engine has raw text that the raw search already covered). Attribute values change tab/CR/LF to a space and text changes line ends to LF, so a literal with a space or LF never skips.
- TOML: a backslash, or a literal with LF in a document with CR (CRLF to LF in multi-line strings), runs the engine; numbers, dates and bare keys are tested as written.

JSON Lines fast path (no `--strict`): the chunk is searched for the next literal or relevant escape, and only that line goes to the engine; the lines between are skipped (or, with `-v`, copied in bulk). Without `--strict` a skipped document is not parsed, so its syntax errors are not reported. With `--strict` it is parsed with a query that matches nothing (same keys/values flags), which gives the same result as no prefilter, because the prefilter proved that no token matches. The property test checks: `--strict` equals a run without prefilter (output, messages, status) on all inputs; the default equals it on valid input; and each output byte comes from the input in order (an LF may be added after a member inside a line). On the damaged inputs the default skipped about half of the broken documents (980 of 1891 in one run), as designed.

Proposed spec text (section 3 table): `--strict` | Structured formats: parse each document and JSON Lines record completely. Without it, a document or record that cannot match (it does not contain a required literal of the pattern, escapes and entities considered) is skipped, and a syntax error in it is not reported. Section 7, parse error item, add: "Without `--strict`, a parse error is reported only in a document or record that the prefilter does not skip."

## Throughput

Apple M5 Pro, low power mode (pmset `powermode 1`), all numbers in the same state. Inputs: `scripts/make-structured-inputs.py /tmp/sect-structured` (250 MB each, one record in 10 000 has `needle`, one in 40 has a `\u` escape or character reference). Command: `scripts/structured-bench.py`, median of 5 runs, output to /dev/null. "Full engine" uses `.*needle.*` (no literal set, so no prefilter). yq and xq are not installed.

| Format | sect full engine | sect --strict | sect default | sect --strict, no match | sect default, no match | jq empty | jq select |
|---|---:|---:|---:|---:|---:|---:|---:|
| JSON (one 250 MB document) | 651 | 692 | 694 | 817 | 5394 | 45 | 38 |
| JSON Lines (1.43 M records) | 427 | 517 | 3040 | 517 | 3057 | 78 | 50 |
| TOML (one document) | 178 | 182 | 183 | 200 | 5483 | - | - |
| XML (one document) | 210 | 217 | 218 | 231 | 5426 | - | - |

MB/s, decimal. A JSON, TOML or XML file is one document: when the literal occurs in it, the engine parses all of it, so the default equals `--strict` there; the "no match" columns show the skip. JSON Lines with sparse matches: 3.0 GB/s, 7x the full engine and 60x `jq select`.

## Text mode speed

Gates (`scripts/gates.py /tmp/sect-gates`, low power mode) for the base `main` binary and this branch: all pass rows stay pass. A/B (`scripts/ab.py`, interleaved, same power state) on the rows that moved most in the sequential gate run:

| Case | base GB/s | new GB/s | ratio |
|---|---:|---:|---:|
| `^interface` cisco_1gb | 1.38 | 1.38 | 1.00x |
| `^router bgp 65042$` cisco_1gb | 8.93 | 8.97 | 1.00x |
| `^router bgp 65042$` CRLF 250 MB | 9.02 | 9.00 | 1.00x |
| `interface[^Z]*65042` 5 MB | 1.02 | 1.01 | 0.98x |
| `router bgp 65042` cisco_1gb | 10.11 | 10.14 | 1.00x |
| `-t NEEDLE_AT_END` 500 MB | 0.83 | 0.83 | 1.00x |

Start-up 3.27 ms (base 3.29). Streaming RSS 3.53 MiB (base 3.39; the 16 KiB sniff buffer and the larger binary).

## Points where the spec or issue was not clear, and what I chose

1. Prefilter and syntax errors: asked; ruling C (`--strict`).
2. `-k` and `-V` together: usage error. `-k`, `-V`, `--strict` in text mode: no effect (with `-f auto` a text input is normal).
3. No section pattern (only `--include`/`--exclude`) with a structured format: all lines pass, as in text mode (no engine run).
4. A truncated JSON document at end of input is text for the sniff (not strong evidence); with `-f json` it is a parse error.
5. JSON Lines sniff needs two lines, so a JSON Lines stream on stdin starts after its second line (`-f jsonl` starts at once).
6. A document of only spaces, tabs, CR and LF (also an empty file) is no selection and no error, in all formats.
7. Blank lines in JSON Lines are skipped; `-v` keeps them.
8. `-v` with a parse error prints the lines before the error line; for a broken JSON Lines record nothing of that record.
9. `-c` with a parse error prints the count of the members before the error (a parse error is not a read error, which gets no count).
10. Error text: `FILE:LINE:COL: invalid FORMAT: MESSAGE (use -f text to read it as text)`; LINE and COL are 1-based, COL counts characters.
11. Replaced by the ruling after the reviews: in JSON, `-v` of the last member of a container also removes the `,` before it, also on an earlier line. The `,` rules never apply to XML.
12. XML declaration: an unknown encoding name is an error for that input (exit 2); a UTF-16 name is ignored (the declaration was readable as ASCII). After the conversion the declaration still names the old encoding.
13. Extensions are matched without ASCII case (`a.JSON`). An extension wins over the sniff.
14. No memory map: a plain read to the end.

## Addendum: merge of main (issue 03 review fixes)

- `git merge main` into i09-opus; the four conflicts in `execute_inputs` are resolved: the structured route is called at each input site, files start with main's `start_file` closure (file labels with `--output-encoding same`), and `select_output` takes `encoding::InputEncoding`.
- One rule for both modes: the encoding rule of the text path moved to `InputEncoding::of(forced, prefix)` in `src/encoding.rs`, and `encoding/input.rs` and `structured.rs` both call it. So structured input follows the rulings of spec 5.1: a UTF-16 mark of either order wins over a named UTF-16, `--encoding` wins over other marks, a UTF-8 mark is skipped with a legacy encoding, and the consumed mark goes to the output writer, so `--output-encoding same` writes a mark if and only if the input had one. An encoding from an XML declaration has no mark. The writer of main keeps one output encoding for each run (the first input read), also when that input is structured.
- New tests (`tests/structured_cli.rs`): `--output-encoding same` with UTF-16 LE/BE with a mark, UTF-16 BE without a mark (named), the other byte order winning, cp1251, a UTF-8 mark (back only with `same`), an XML declaration, JSON Lines in UTF-16 without a mark; one encoding for each run (UTF-16 first: later UTF-8 JSON and text are converted, one mark; text first: a UTF-16 JSON input after it is written as UTF-8); headers in a named output encoding.
- New spec rule (section 7), in the emitter: a member that does not expand to complete lines and has more than one line is printed with blanks up to the column of its start before its first line: one space for each character before it, a tab for a tab (so alignment with tabs stays). `-n` and hit colors follow the padding. Unit tests in `emit.rs`, three conformance cases in `json_output.case`; the property test allows added blanks at the start of an output line.
- Checks after the merge: `cargo test` 182 passed, 0 failed, 6 ignored; clippy with `-D warnings`, `fmt --check` and the MSVC target check clean.
- Text-mode A/B against main 3d1c411 (`scripts/ab.py`, interleaved, low power mode, GB/s main / merged): `router bgp 65042` 8.97 / 9.07 (1.01x); `^router bgp 65042$` 7.92 / 7.96 (1.00x); `^interface` 1.39 / 1.36 (0.98x); `^interface` all-match 1.26 / 1.26 (1.00x); `-i` 4.83 / 4.82 (1.00x); `-p activate` 5.28 / 5.26 (1.00x); CRLF 8.70 / 8.81 (1.01x); cross-line 0.98 / 0.99 (1.00x); `-t` 500 MB block 0.83 / 0.82 (0.99x).

## Addendum: fixes after the reviews of astra and Fable

Both reviews (`09-review-astra.md`: 1 blocker, 8 major, 1 minor; `09-review-fable.md`: 1 blocker, 1 major, 7 minor, 8 spec gaps) are in this one section. The rulings are in spec section 7, "Rulings after the issue 09 reviews". Each fix has a test that failed before the fix.

| Review item | Fix | Test |
|---|---|---|
| astra blocker, Fable 1: the prefilter skips a valid XML document with a long reference (`&#x0000000000041;`) | The decoder of the prefilter is sound by construction: a reference is decoded with quick-xml's own functions (`resolve_char_ref`, `resolve_xml_entity`), with no length limit; a JSON escape that is not valid, or an XML reference that the engine does not decode, gives "do not skip". | `prefilter::tests::long_references_do_not_skip`; the oracle property test `prefilter_matches_the_engine_on_spellings` (below) |
| astra major (detect.rs:192), Fable 2: a wrong sniff loses lines and gives exit 2 | Detection needs complete evidence: an incomplete value at the window limit is text; XML needs a complete start tag with quoted attributes, or a complete `<?xml` declaration. If the sniff selected JSON or XML and the engine reports a syntax error, nothing is written and the whole input goes to text mode from its first byte. JSON Lines from the sniff stays JSON Lines. With `-f` or an extension an error stays an error. | `a_wrong_sniff_loses_nothing`, `detect::tests::*` |
| astra major (detect.rs:114): `<note to self: needle` is XML | The same complete start tag rule. | `a_wrong_sniff_loses_nothing` |
| astra major (structured.rs:571), Fable gap 7: `--strict -l` stops the check | `-l` stops at the first selection; with `--strict` the records after it are still parsed, also in later chunks. Line filters alone with an explicit format and `--strict` run the engine with a query that matches nothing. | `strict_checks_every_record` |
| astra major (structured.rs:620): `<?xml-stylesheet encoding=...?>` is read as the declaration | The target must be exactly `xml` followed by a blank; only the declaration's own pseudo-attributes are read. | `processing_instruction_is_not_the_declaration` |
| astra major (emit.rs:216), Fable 3: `,` rules applied to XML | `Syntax::of(kind)` per format: `,` separators for JSON, JSON Lines, TOML (and YAML later); none for XML. | `tests/cases/xml_mode.case` |
| astra major (emit.rs:34): many members on one line are quadratic | A `Columns` cache keeps the line start, the padding and the line end across the ordered members. 1 000 000 members on one line: linear (200 000 ones: 1.37 s before, 0.01 s after). | `many_members_on_one_line_take_linear_time` |
| astra major (emit.rs:155): a member is copied to add LF | The sink takes borrowed parts (`line_parts`, `bulk_parts`): padding, the member bytes, and a separate line end. A 250 MB member: peak RSS 503 MB before, 253 MB after. | `many_members_on_one_line_take_linear_time`, unit tests in `sink.rs` and `color.rs` |
| astra major (structured.rs:255): `--line-buffered` waits on the BOM probe | The probe reads only while the bytes so far can still be a byte-order mark. | `line_buffered_records_do_not_wait_for_more_input` |
| astra minor: a complete scalar document (`"\u00e9"`) is text | A complete JSON value at the end of input is JSON, a scalar too. | `detect::tests::json_and_json_lines` |
| Fable 4, astra choice 11: `-v` of the last JSON member leaves a trailing `,` | The `,` before the last member of a container is removed, also when it is on an earlier line, and also for a member inside a line. The line layout stays. | three cases in `json_output.case` |
| Fable 5: white space before `<?xml` | The engine rejects it; the sniff falls back to text with no error. | `white_space_before_the_xml_declaration_is_text` |
| Fable 6: 3.8 times the memory with a legacy `--encoding` | The whole document is decoded in two passes through a 16 KiB buffer: the first counts the UTF-8 length, the second fills an exact reserve. 250 MB JSON with `--encoding cp1251`: 957 MiB before, 480 MiB after. | `encodings_of_structured_input`, `one_output_encoding_for_each_run` |
| Fable 7: a member inside a line gets LF in a CRLF file | The member gets the line ending of its source line (CR LF in a CRLF file); when its line ends right after it, the source line end is printed in place; at the end of input with no line end, LF. | `inline_member_gets_the_line_ending_of_its_line` |
| Fable 8: the sniff waits on `[` with no line end | A start that is already not a prefix of a JSON value is text at once, also before the first line end. Each prefix of a valid line still waits. | `detect::tests::a_prefix_of_json_waits_and_an_invalid_start_does_not` |
| Fable 9, astra validation: the property test misses spellings | The new oracle compares the default and `--strict` runs with a run that has no prefilter, on valid documents of all four formats with random spellings: XML references with up to 22 leading zeros, hex digits in both cases, predefined entities; JSON `\u` escapes, surrogate pairs, short escapes; TOML `\u` and `\U`. Options at random: `-F` or a regular expression, `-i`, `-v`, `-c`, `-n`, `-l`, `-p`, `-pp`, `-t`, `--cisco`, `-k`, `-V`. 6000 rounds. It found the old 12-byte limit. The first property test (6000 rounds, damaged input) now also has `-l` and `--cisco`; with `-l` the `--strict` reference is a `--strict` run with no prefilter. | `structured::property::*` |
| Fable gap 3: a `.json` file that holds JSON Lines | A `.json` file (extension only) with a complete value on its first line and more than white space after that line is processed as JSON Lines; an error then names its line. | `json_file_with_json_lines_content`, `detect::tests::json_lines_in_a_json_file` |
| Proposed `--strict` text | The help text is the review's text. | none (help text) |

Items not fixed, with the reason:

- Fable 6, in part: peak memory with a legacy encoding is two times the input (the raw bytes and the UTF-8 text), not one time. The raw bytes must stay, because a wrong sniff goes back to text from the first byte and a `.json` file with JSON Lines is read again as records.
- Fable 8, in part: the sniff now decides at once, but text mode prints a line only when its line end comes, so `( printf '[needle no newline'; sleep 2; printf '\n' )` still shows the line after 2 s. This is the text-mode rule for all input.
- Known limit that the ruling permits: a sniffed JSON Lines input with a bad record after two good records reports the error (`{}\n{}\nneedle text`); it does not go back to text.

Merge of main (issue 08, output conversion, 94a9bdc): one conflict in `src/structured.rs`. The conversion path (`converting`, `output_converted`, `report_parse_error`, `convert_records`, `select(.., strict)`) is put into the reworked route: a wrong sniff with `-o` gives "--output (-o) requires structured input", and a `.json` file with JSON Lines is converted record by record.

Checks at the final commit: `cargo test --release` 199 passed, 0 failed, 6 ignored; `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` and `cargo check --target x86_64-pc-windows-msvc --all-targets` clean.

Text-mode A/B against main 94a9bdc (`scripts/ab.py`, interleaved, low power mode; GB/s main, then this branch, then the ratio):

| Pattern | Input | main | i09 | Ratio |
|---|---|---:|---:|---:|
| `router bgp 65042` | cisco_1gb.cfg | 10.27 | 10.30 | 1.00x |
| `^router bgp 65042$` | cisco_1gb.cfg | 9.06 | 9.07 | 1.00x |
| `^interface` | cisco_1gb.cfg | 1.38 | 1.38 | 1.00x |
| `^interface` | all_match.cfg | 1.25 | 1.25 | 1.00x |
| `-i ROUTER BGP 65042` | cisco_1gb.cfg | 4.88 | 4.88 | 1.00x |
| `-p activate` | cisco_1gb.cfg | 5.35 | 5.36 | 1.00x |
| `^router bgp 65042$` | cisco_250mb_crlf.cfg | 9.34 | 9.42 | 1.01x |
| `interface[^Z]*65042` | cross_line_5mb.cfg | 0.96 | 0.96 | 1.01x |
| `-t NEEDLE_AT_END` | huge_block_500mb.cfg | 0.84 | 0.83 | 1.00x |

