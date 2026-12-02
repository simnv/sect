# Issue 08 review (Fable): output conversion (`-o json|yaml|toml`)

Scope: diff `115598b..94a9bdc` on `main`. Release build of `94a9bdc`. No code was changed.

## Verdict

**Accept with fixes.** 0 blockers, 4 major defects, 9 minor defects.

The merged document is correct. In about 48,000 differential conversions, no selected member was at a wrong path, no value was different, no unselected sibling was present, and the key order and array order were always the input order. The four major defects are outside that core: memory of TOML input, XML mixed text, output for more than one input, and the XML speed of the default path.

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean on `main`.

## What was tested

| Test | Method | Result |
|---|---|---|
| Merged document | Python generator (`/tmp/r08/diff.py`). Each key and each scalar has a unique id. The selection comes from `sect -n` without `-o` (ids in the output, line numbers for TOML headers). The expected pruned tree is computed from that selection and compared with the parsed `-o` output (`json`, PyYAML, `tomllib`). Inputs: JSON (compact and pretty), JSON Lines, TOML (tables, sub-tables, arrays of tables, dotted keys, inline tables), XML (attributes, repeated children, entities). Options: `-p`, `-pp`, `-p3`, `-t`, `-k`, `-V`, `-v`, and combinations. 4 seeds. | 48,408 conversions. No mismatch. Only difference: exit code with `-v` (spec gap G4). |
| Same selection as default mode | The expected tree is built from the default output, so each pass also proves that `-o` and the default mode select the same members. `-c` and `-l` with `-o` use the default path. | Equal. |
| Value fidelity, JSON input | 67 keys and values (list of point 2 of the task), full conversion with `-v -o FMT NOMATCH`, round trip with `json`, PyYAML (YAML 1.1), ruamel.yaml (YAML 1.2), `tomllib`. | JSON and TOML: equal. YAML 1.2: equal. YAML 1.1: defect 8. |
| Value fidelity, TOML input | 45 members (all integer radixes, floats, `inf`/`nan`, 5 date forms, 4 string forms, quoted and dotted keys, arrays of tables), compared with `tomllib`. | TOML to TOML: equal, source spelling kept. JSON, YAML: defect 8 and choices C4. |
| XML mapping | 27 hand cases. | Defect 2, proposal in section "XML mapping". |
| Malformed input | 4,500 mutated documents (`/tmp/r08/fuzz.py`), all three outputs. | No panic, no abort. Each JSON output parsed. One difference: defect 6. |
| Default path speed | Baseline `115598b` and `94a9bdc`, 21 interleaved runs, 22 MB XML. | Defect 4. |
| Memory | 200 to 250 MB documents, `/usr/bin/time -l`. | Defect 1 and defect 9. |

Limits of the differential test: no TOML comments, no XML mixed content, no empty container as an array element, no YAML input (not implemented).

## Defects

| # | Severity | Where | Command or input | What happens |
|---|---|---|---|---|
| 1 | major | `src/convert/toml.rs:18-45`, `:200-275` | `sect -o json 'eth777777$' huge.toml` (221 MB, 1.5 M `[[interface]]` items, one match) | Peak memory 4,319 MiB. The default mode uses 215 MiB. JSON and XML input use no additional memory for the same selection (197 and 244 MiB). Cause: the token list and the event list of the whole document are in two `Vec`s, and each key, table and array item gets a `Table` slot (two `String` copies of the key and a `HashMap` entry), also when it is not selected (`Slot::Leaf(None)`). This is against the issue rule "Unselected siblings are not built". |
| 2 | major | `src/convert/xml.rs:34-41`, `:147-159` | `printf '<r><p>Hello <b>big</b> world</p></r>' \| sect -f xml -o json p` | `{"r":{"p":{"#text":"Helloworld","b":{"#text":"big"}}}}`. Each text run is trimmed before the runs are joined, so words of mixed content are joined: the value is damaged. Same for `x<!-- c --> y`. |
| 3 | major | `src/structured.rs:461-490` | `sect -o yaml --no-filename b p.json a.json` | Output `a:\n  b: 1\nb: 2\n`: the documents of two files are read as ONE YAML document (silent merge). TOML is the same (`# ---` is written only between JSON Lines records). With headers, the line `==> p.json <==` is in the stream, so the output with more than one file (or `-r`) is not valid JSON, YAML or TOML. |
| 4 | major | `src/convert/xml.rs:25` | `sect eth119999 big.xml` (22 MB), default path | 100.3 ms to 105.0 ms (+4.5 %), stable in 4 runs with different patterns. The slowdown is real. See "Cost" for the cause and a fix that was measured. The issue constraint "the default path must not become slower" is not met. |
| 5 | minor | `src/convert/json.rs:28`, `src/convert/xml.rs:45`, `src/convert/toml.rs:42` | `{"sel":1,"deep":[[[... 200 levels ...]]]}` with `sect -o json sel` | `document is nested too deeply for output conversion`, exit code 2. The limit (128; XML 64 elements) is applied to the input, also to siblings that are not selected. The default mode prints `"sel":1`. The limit must apply to the depth of the kept tree only. |
| 6 | minor | `src/convert/toml.rs:253-275` | `printf 'a = 1\na = 2\n' \| sect -f toml -o json a` | `conflicting key "a"`, exit code 2. The default mode prints both lines, exit code 0. But `[a]` two times is merged without an error. `-o` finds some semantic TOML errors and the default mode finds none (gap G6). |
| 7 | minor | `src/convert/serialize.rs:126`, `:228`, `:251`, `:262` | `sect -o toml -v ZZZ f.json` | `TOML output cannot represent null` (and the integer, duplicate key and root messages) give no key path and no line. In a large document the user cannot find the value. |
| 8 | minor | `src/convert/serialize.rs:96-111` | JSON `1e5`, `1E400`; TOML `5e+22`, `0o755`, `0xDEAD_beef`, `0b1101` with `-o yaml` | `1e5`, `1E400`, `5e+22` and `0o755` are strings for a YAML 1.1 reader (PyYAML: a float needs `.` and a signed exponent). Radixes are not consistent: hexadecimal and octal keep their radix, binary becomes decimal. Proposed rule in gap G7. |
| 9 | minor | `src/convert/serialize.rs:13-35`, `src/structured.rs:485` | `sect -o json -v ZZZZ huge.json` (203 MB) | Peak 1,466 MiB (7 times the input); XML 2,285 MiB (9 times). The tree, one `String` for each key, and the complete serialized output are in memory together. The spec permits the tree; the output buffer can be written to the sink as a stream. |
| 10 | minor | `src/convert/serialize.rs:234-237` | `printf '{"a":1}' \| sect -f json -o toml -v a` | The output is one empty line. An empty TOML document should be empty output (zero bytes) or follow gap G4. |
| 11 | minor | `src/structured.rs:219-224` | `printf 'a = 1\n' \| sect -o json a` and `printf '{"a": 1, oops}\n' \| sect -o json a` | `--output (-o) requires structured input`. The message does not name `-f`. In the second case the sniff found JSON and the syntax error is not reported, because the input falls back to text. With `-o`, text is never a permitted result: report the syntax error. |
| 12 | minor | `src/json.rs:30-54` | `{"a":"\ud800"}` with `-o json` | The lone surrogate becomes U+FFFD in the converted value, with no message. This rule is correct for the text given to a pattern, but here it changes data (gap G8). |
| 13 | minor | `src/structured.rs:485` | `printf '{"a":"é日"}' \| sect -f json -o json --output-encoding latin1 a` | `{"a":"é?"}`. JSON output can hold the character as `\u65e5`; `?` loses it. YAML double-quoted strings can do the same. |

Not a defect, found during the test: `two.json` (a complete value on line 1, a second value on line 2) is an error in the default mode too, against the issue 09 ruling. This is older than this diff.

## Value fidelity (point 2)

Correct: big integers and long decimals are copied as text in all three outputs (no float round trip). `-0`, `-0.0`, `1E400`, `0e0` keep their spelling. Escapes, control characters (`\u0000`, `\u001f`, `\u007f`, U+0085, U+2028, U+FEFF), non-ASCII, empty strings, empty containers and booleans are equal after the round trip. TOML output uses `\u001B` for ESC, so a TOML 1.0 reader accepts it. `null`, a non-table root, an integer outside 64 bits and a duplicate key give a clear error and exit code 2 with `-o toml`. Duplicate JSON keys stay in JSON output and are an error in YAML and TOML output only when both are in the output.

YAML quoting is safe: all keys and strings that are not `[A-Za-z_][A-Za-z0-9_-]*`, and the words `null true false y n yes no on off` in any case, are double-quoted. All 67 cases (`yes`, `on`, `null`, `1`, `~`, `2024-01-01`, `1:30`, `0x1F`, `.inf`, keys with `:`, `#`, dots, empty key, multi-line, leading and trailing spaces, a key of 2,000 characters) parse back equal with PyYAML and ruamel.yaml.

TOML keys are quoted where necessary (`"a.b"`, `""`, `"a:b"`); bare keys `1`, `012`, `true`, `null` are valid TOML and parse back equal.

## XML mapping (point 3)

Current behavior: every element is an object. `<mtu>9000</mtu>` is `{"#text": "9000"}`, `<e/>` is `{}`.

The plain string is better. `xq`, `yq` and `xmltodict` all use it, so `jq .cfg.mtu` gives `"9000"` as users expect, and YAML output becomes `mtu: "9000"` in place of three lines. The cost is that the shape depends on the presence of attributes; this is the usual and known trade.

Proposed rule:

1. The root object has one key: the name of the root element.
2. An element that has no attribute and no child element in the source is a string: its text. With no text it is the empty string `""` (not `null`, because TOML cannot hold `null`).
3. An element that has an attribute or a child element in the source is an object. Attributes come first as `@name`, then the children and `#text` in the order of their first occurrence. `#text` is present only if the text is not empty.
4. The shape comes from the source, not from the selection: an element that has child elements in the source stays an object when `-v` removes all of them (`{}`), and an ancestor that is not selected is an object with only the path children (no attributes, no text). This is the same principle as the current array rule.
5. Repeated children: an array if the name occurs more than one time under that parent in the source, also when only one occurrence is kept (current behavior, agreed).
6. Text: the runs (text, references, CDATA) are joined in source order with no trim, then space, tab, CR and LF are trimmed from the two ends of the result. CDATA content is not trimmed at its own ends: if the first or last run is CDATA, that end is kept. So `Hello <b>big</b> world` is `"Hello  world"`, `<a>  </a>` is `""`, `<c><![CDATA[  ]]></c>` is `"  "`. Mixed content loses the position of the child elements; this is documented as a loss.
7. Entities: the five predefined entities and character references are decoded. A reference to another entity (with a DOCTYPE) stays as written, `&name;` (current behavior, agreed).
8. Namespaces: no processing. A prefixed name stays as written (`x:d`); `xmlns` and `xmlns:x` are ordinary attributes (`@xmlns:x`). Current behavior, agreed.
9. Comments, processing instructions, the XML declaration and the DOCTYPE are dropped. All values are strings: no number or boolean detection.

Attribute values are already correct: references decoded, literal tab and LF become a space, no trim.

## TOML output style (point 4)

Current behavior is valid TOML and keeps the key order, but it is hard to read: each top-level member is one line (`prod = [{ name = "A", info = { w = 1 } }, {}, ...]`), and a large array of objects is one line of megabytes. TOML to TOML conversion changes `[tbl]` sections to inline tables.

Table headers are the better default. Proposed rule:

1. A member whose value is an object is a `[path]` section. An empty object is a header alone.
2. A member whose value is a non-empty array of objects only is a sequence of `[[path]]` sections.
3. All other values (scalars, arrays of scalars, mixed arrays, an object inside an array that is not an array of tables) are written inline, as now.
4. Order: inside each table, the inline members come first in input order, then the sections in input order. This is the only change of order that the TOML grammar makes necessary. The parsed order of a table changes only when a scalar follows an object in the input; TOML gives no meaning to key order.
5. A root that is not a table, `null`, a duplicate key and an integer outside the signed 64-bit range stay errors with exit code 2, with the key path in the message (defect 7).
6. Strings stay basic strings with escaped line breaks.

If strict input order is more important than readability, keep the inline style and add an option later. I recommend the headers.

## JSON output (point 5)

- Compact when piped, 2 spaces on a terminal (checked with a real PTY), `--pretty` and `--compact` override, the last one wins. `--pretty` without `-o json` is a usage error. Correct.
- JSON Lines input: one compact record for each input record that has a selection; empty lines give nothing; `--pretty` is ignored without a message (agreed, the help text says it).
- A record with a syntax error: the error is printed with its line, the other records are converted, exit code 2. Correct.
- Encoding: UTF-8, or `--output-encoding`. UTF-16 input with a mark gives UTF-8 output; `--output-encoding same` works. See defect 13.
- Line endings: always LF, also for CRLF input. A CR inside a string stays `\r`. Agreed; see gap G5.
- More than one input: defect 3.

## Errors and option rules (point 6)

| Case | Result | Judgment |
|---|---|---|
| `-o` with `-f text` | usage error, exit code 2 | correct |
| `-o` with detected text | `sect: FILE: --output (-o) requires structured input`, exit code 2, the next operands are processed | correct; message: defect 11 |
| `-o` with `-n`, `--include`, `--exclude`, `--begin`, `--until` | usage error, exit code 2 | correct |
| `-o` with `-c`, `-l` | as without `-o`; conversion errors are not reported | correct |
| `-o` with `--strict` | works; `-v` always validates each record | correct |
| `-o xml`, `-o JSON` | usage error that lists the formats | correct |
| `-o` with `-k -V` | usage error | correct |
| `-o` with `--color always`, `--line-buffered` | no color; output is correct | correct |
| Parse error in the middle, positive selection | a complete document from the valid prefix, then the error, exit code 2 | gap G1 |
| Parse error in the middle, `-v` | no document, the error, exit code 2 | correct |
| YAML input | `-f yaml`: `not supported yet`; `.yaml` file with `-o`: `requires structured input` | open: the YAML pairs of the issue scope are not delivered |

## Cost (point 7)

**Default path speed.** JSON, JSON Lines and TOML: no change, as in the author's table. XML: slower, and it is real.

| Build | `sect eth119999 big.xml` (22 MB) | `sect --strict ZZZZ big.xml` |
|---|---:|---:|
| baseline `115598b` | 100.8 ms | 96.6 ms |
| `94a9bdc` | 105.1 ms | 100.8 ms |
| `94a9bdc`, the converter does not call `read_event` (experiment) | 101.1 ms | 96.6 ms |
| `94a9bdc`, the converter uses `read_event_into(&mut buf)` (experiment) | 101.7 ms | 97.2 ms |

Cause: `src/convert/xml.rs:25` is a second call site of `quick_xml::Reader::<&[u8]>::read_event`. Before the change, `src/xml.rs:85` was the only caller, and with `lto = "fat"` and `codegen-units = 1` the compiler put the reader into the engine loop. With two callers it is a separate function, and the engine loop pays a call for each event. The change in `src/xml.rs` (a method became a free function) is not the cause; this agrees with the author's test with the original engine source. `#[cold]` on `output_converted` does not help, because the cost is in the engine.

Fix that was measured: in the converter, use the buffered reader, `let mut buf = Vec::new();` and `buf.clear(); let event = reader.read_event_into(&mut buf);`. This is a different instance of the reader code, so the engine keeps its single caller. The default path is then at the baseline (inside the noise of 1 ms), and the `-o json` output of the 22 MB file is byte-equal. Add a benchmark guard, because this depends on an inlining decision.

**Memory of `-o`.**

| Input | default, 1 match | `-o json`, 1 match | `-o json -V '^9000$'` (half of the items) | `-o json -v ZZZZ` (all) |
|---|---:|---:|---:|---:|
| JSON 203 MB | 197 MiB, 0.32 s | 197 MiB, 0.60 s | 508 MiB | 1,466 MiB, 6.5 s |
| XML 252 MB | 244 MiB, 1.15 s | 244 MiB, 1.76 s | 630 MiB | 2,285 MiB, 10.6 s |
| TOML 221 MB | 215 MiB, 1.06 s | **4,319 MiB**, 3.84 s | 4,331 MiB | 4,687 MiB, 10.1 s |

JSON and XML obey "unselected siblings are not built". TOML does not (defect 1). A full conversion costs 7 to 9 times the input (defect 9).

**Panic paths.** I read each `expect` and `unreachable!` in `src/convert/`. Each one is protected by the validation of the engine or by a check directly before it. 4,500 mutated inputs gave no panic. The recursion is limited (defect 5 is the bad side of this limit).

**Dependencies.**

| Crate | State | Judgment |
|---|---|---|
| `serde_json` 1.0.154 (`raw_value`), `serde_core` 1.0.228 | serde-rs, release 2026-10 | good; was a dev dependency |
| `toml_writer` 1.2.0 | toml-rs (same project as `toml_parser`), release 2026-11 | good |
| `libyaml-safer` 0.3.0 | one maintainer, last release 2025-12-22, about 119,000 downloads in total | a risk. It is a Rust port of the libyaml emitter and its output was correct in all tests. Only block mappings, block sequences, plain scalars and double-quoted scalars are used. An emitter of about 150 lines in the project can replace it; then the quoting rule and the number spelling are in one place. Decide: keep with the round-trip test in CI, or replace. |

Binary size: +132 KB (+5.4 %), from the author's report; not measured again.

## The author's choices (point 8)

| # | Choice | Judgment |
|---|---|---|
| C1 | XML: root name is a key; attributes first; one `#text` for all runs; repeated names keep an array when one occurrence is kept; field position is the first source occurrence | Agree, with two changes: text-only elements become strings and the trim is applied to the joined text (section "XML mapping", defect 2). |
| C2 | JSON Lines gives compact records also with `--pretty`; YAML uses `---`; TOML uses a `# ---` comment line between records; each file keeps the filename header | JSON and YAML: agree. `# ---`: accept, no TOML reader knows it but it is easy to split and cannot occur inside a value. Filename headers: disagree, see defect 3 and gap G2. |
| C3 | No match: no document. `-v` keeps empty containers and unmatched records, and removes a selected root fully. Positive conversion recovers completed selections after a syntax error. `-v` on malformed input prints only the error. | Agree, but not with the recovery: gap G1. Exit code: gap G4. |
| C4 | JSON keeps duplicate names; YAML and TOML refuse them. TOML refuses integers outside 64 bits, non-table roots and `null`. Dates are strings in JSON and YAML and dates in TOML. `inf` and `nan` are the strings `"inf"`, `"nan"` in JSON. YAML uses core schema spellings. | Agree. The string for `inf`/`nan` changes the type but keeps the data; `null` or an error are worse. Write it in the spec. YAML spellings: defect 8. Error messages: defect 7. |
| C5 | Conversion has a nesting limit and reports an error | Agree with a limit, but on the kept tree and not on the input (defect 5). 64 elements for XML is low for the input; it is acceptable for the output. |
| C6 | YAML input is not in this work | Accepted as scoped by the dispatch. 3 of the 15 pairs, anchors, aliases and YAML multi-document rules stay open. |

## Spec gaps and proposed rules

| # | Gap | Proposed rule |
|---|---|---|
| G1 | Parse error and positive `-o`. Now a complete, valid-looking document is printed from the prefix. A consumer that reads only stdout (`sect -o json ... \| jq`) gets a short document and no sign of the error. | With `-o`, a document or record with a syntax error gives no output document: only the error and exit code 2. This is the same rule as for `-v`. The byte-exact mode keeps its rule "print what was selected before the error". |
| G2 | More than one input (`FILE...`, `-r`) with `-o`. | One output document for each input that has a selection. Separators: JSON: one value on each line when compact (a value stream); YAML: each document starts with `---`; TOML: `# ---` between documents (the same line as for JSON Lines records). File headers: YAML and TOML get a comment line `# ==> FILE <==` before the document; JSON output prints no header. `--no-filename` removes the comment line only. |
| G3 | Section 8 does not give the XML mapping, the TOML style, the number rules and the unrepresentable cases. | Put the rules of this review into section 8 after the ruling: XML rules 1 to 9, TOML rules 1 to 6, C4. |
| G4 | Exit code with `-o -v`. Now: `k.name = 1` with `-v name` gives `{}` and exit code 0 (default: no output, 1); XML with the root selected gives no output and exit code 1 (default: prints the XML declaration, 0). | With `-o`, the exit code follows the converted output: 0 if a document was printed, 1 if none, 2 on error. With `-v`, a document whose members were all removed is printed as its empty root (`{}`, `[]`, an empty TOML document of zero bytes still counts as printed). A removed root gives no document. This is the current behavior; write it down. |
| G5 | Line endings and the end of the output. | Converted output always uses LF and ends with one LF, also for CRLF input. The source line ending is not kept. |
| G6 | TOML semantics (duplicate key, table defined two times, key redefined as a table). The engine does not check them; the converter checks a part. | Either the TOML engine checks them in all modes under `--strict`, or the converter refuses all of them (also a second `[a]` header) with `FILE:LINE:COL`. The same input must not be an error only with `-o` without a position. |
| G7 | Number spelling in YAML output. | Target: YAML 1.2 core schema, and a number must also be a number for YAML 1.1 readers. Integers of each radix are written in decimal (as in JSON output). A float with an exponent gets `.0` in the mantissa if it has no `.`, and `+` in the exponent if it has no sign (`1e5` becomes `1.0e+5`). All other digits are copied. `inf`, `nan`: `.inf`, `-.inf`, `.nan` (current). |
| G8 | A lone surrogate escape in a converted JSON string. | Keep U+FFFD (the engine rule) and state it in section 8, or make it an error with `-o`. I recommend the error: conversion must not change a value without a message. |
| G9 | Characters that the output encoding cannot hold. | With `-o json` and `-o yaml`, write them as `\uXXXX` escapes inside strings (a surrogate pair in JSON, `\UXXXXXXXX` in YAML). `?` stays only for TOML keys and for the byte-exact mode. |
| G10 | `-o` on stdin with TOML or with JSON or XML that has a syntax error. | When `-o` is present and the input is detected as text, the message names `-f FMT`. If the sniff selected JSON or XML and the document has a syntax error, report that error with its position (no text fallback with `-o`). |

## Open after this review

- Fix defects 1 to 4, then 5 to 13.
- Rulings for G1 to G10, the XML mapping and the TOML style; new cases under `tests/cases/convert_*.case` for each ruling.
- YAML input for `-o` (with the YAML engine).
