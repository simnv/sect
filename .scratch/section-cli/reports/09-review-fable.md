# Review of issue 09: structured-mode integration (Fable)

Scope: `git diff 3d1c411 5460657` on `main`. Binary: `cargo build --release` at `5460657`. The code was not changed. `cargo test --release` passes.

## Verdict

**Accept with fixes.** One blocker: the prefilter skips a valid XML document that matches (defect 1). Fix defect 1 and defect 2 before the milestone closes. The other items are small.

The design is sound in all other areas that I attacked: the JSON and TOML prefilter rules, the JSON Lines fast path, the stdin replay, the emitter, the error positions, the encodings, memory and speed.

## Defects

| # | Severity | Where | Command or input that shows it | What is wrong |
|---|---|---|---|---|
| 1 | blocker | `src/prefilter.rs:265` (`xml_reference`, `take(12)`) | `printf '<r><a>&#x0000000000041;BC</a></r>\n' > z.xml; sect ABC z.xml` gives exit code 1. `sect -e ABC -e '[^\s\S]' z.xml` (no prefilter) prints `<a>&#x0000000000041;BC</a>`, exit code 0. Also `&#00000000065;` (decimal, 11 digits). | The prefilter looks for the `;` of a reference in the next 12 bytes only. XML permits any number of leading zeros, and the engine decodes them. A longer reference is copied as text, the literal is not found, and the document is skipped. `--strict` gives the same wrong result (the engine runs with a query that matches nothing). `-v` and `-c -v` are wrong too: `sect -v` prints the element that must be removed. |
| 2 | major | `src/structured.rs:164-181` (`route`), `src/detect.rs:93-119` and `:187-194` | `printf '<h1 align="center">needle</h1>\n\nSome *needle* text\n' > R.md; sect needle R.md` prints one line, then `invalid XML: text outside the root element`, exit code 2. `printf '<stdin>:1: needle error\n<stdin>:2: other\n' \| sect needle`: no output, exit code 2. `printf '<html>\n<body>\n<p>needle<br>\n</body>\n</html>\n' \| sect needle`: no output, exit code 2. A pretty JSON text that is cut after more than 16 KiB: `invalid JSON`, exit code 2 (a cut below 16 KiB is text). `( printf '<needle'; sleep 2; printf ' is text\n' ) \| sect needle`: XML error. | A sniff that is wrong does not go back to text. Matching lines are lost and the exit code is 2. Markdown and HTML files that start with a tag are frequent, so `sect -r PATTERN dir` reports errors for them. The document is in memory and nothing is written before the engine returns, so a fall-back is possible (see the proposed rule 1). |
| 3 | minor | `src/emit.rs:45-48` (`expand`) and `src/emit.rs:249-276` (`inline`) | `printf '<r>a, <n>needle</n> b</r>\n' > c.xml; sect -v needle c.xml` prints `<r>a b</r>`. `printf '<r>\n  <n>needle</n>,\n  text\n</r>\n' > c2.xml; sect needle c2.xml` prints `  <n>needle</n>,`. | The `,` rule is applied to XML. `-v` deletes a comma that is text content. Apply the `,` rule to JSON and TOML only (a flag, as `comments` is for `#`). |
| 4 | minor | `src/emit.rs:261-275` (`inline`), `src/emit.rs:214-216` (line removal); author's choice 11 | `printf '{\n  "a": 1,\n  "needle": 2\n}\n' > t.json; sect -v needle t.json` prints `{`, `  "a": 1,`, `}`. Also `printf '{"a": 1,\n "needle": 2}\n'`: `-v` leaves `{"a": 1,` and ` }`. | `-v` of the last member of a container leaves a trailing comma, so the usual pretty JSON becomes invalid. The search for the `,` before the member stops at the line start. This is "where possible": see the proposed rule 2. |
| 5 | minor | `src/detect.rs:78-83` with `src/detect.rs:98-103` | `printf '\n\n<?xml version="1.0"?><r><needle/></r>\n' \| sect needle` gives `invalid XML: misplaced XML declaration`, exit code 2. | The sniff skips white space before `<?xml`, but the engine (correctly) rejects a declaration that is not at the start. The sniff selects XML for an input that the engine always rejects. Accept `<?xml` at offset 0 only (after a byte-order mark), or use the fall-back of defect 2. |
| 6 | minor | `src/structured.rs:651-659` (`decode_into`), `:303-311` | `/usr/bin/time -l sect --encoding cp1251 needle records.json` (250 MB): peak memory 957 MiB. Without `--encoding`: 241 MiB. | A whole document in a legacy encoding uses 3.8 times its size: the raw buffer stays, and the reserve for the decoded text is 3 bytes for each input byte. Decode in pieces and release the raw buffer, or reserve the input length and grow. |
| 7 | minor | `src/emit.rs:150-158` | `printf '{\r\n  "b": {"needle": 2}\r\n}' > crlf.json; sect needle crlf.json \| xxd` shows `"needle": 2` and LF. A line-expanded member of the same file ends with CR LF. | A member inside a line gets LF also in a CRLF file, so one output has two line endings. Spec gap: see the proposed rule 5. |
| 8 | minor | `src/detect.rs:181-185` | `( printf '[needle no newline'; sleep 2; printf '\n' ) \| sect --line-buffered needle`: the line comes after 2 s. | A stream that starts with `[` or `{` waits for a complete first line (or 16 KiB), also when the bytes read so far are already not JSON. Small effect: log lines come complete. No fix necessary if the rule is written down. |
| 9 | minor | `src/structured_property.rs:143-185` | Read the generator. | The property test uses a small fixed word list (one XML reference form, two `\u` forms). It did not find defect 1. Add references with leading zeros, upper-case hex digits, surrogate pairs, short escapes and literals that the escapes make. My differential test is described below; it found defect 1 in the first 400 documents. |

Count: 1 blocker, 1 major, 7 minor.

## What I tested

### 1. Prefilter

- Reading: the JSON rule (each backslash starts an escape; the decoded stream holds each string) agrees with the engine (`src/json.rs:171-231`, the same surrogate rule). The TOML rule (a backslash runs the engine; CR with a literal that has LF runs the engine) agrees with `src/toml.rs:226-346`: keys are tested one segment at a time, numbers and dates as written. The XML rule agrees with `src/xml.rs:310-366` except for defect 1. The literal sets come from the same parse as the matcher (`src/matcher.rs:98-109`, the same `-i`, `-F` and `--cisco` treatment).
- `--strict` cannot show a prefilter error: when the prefilter says "no match", `--strict` runs the engine with a query that matches nothing. So a test "default equals `--strict`" is not sufficient. My reference is a run with one more pattern, `-e '[^\s\S]'`: it matches nothing and has no literal set, so the prefilter is off.
- Differential test (`/tmp/sect-rev/fuzz.py`, not in the repository): random valid documents of the four formats, with each character written raw or as an escape (JSON `\uXXXX` in both cases, surrogate pairs, lone surrogates, `\/` and the short escapes; XML entities, decimal and hex references with leading zeros, CDATA, comments, attributes with tab and LF, CRLF; TOML basic, literal and multi-line strings, line-end backslash, `\U`, quoted and dotted keys, CRLF). Patterns: literals, anchors, alternation, classes, `(?i)`, `.`, `\b`, `+`, `.*x`, optional groups, one or two `-e`. Options at random: `-i`, `-F`, `--cisco`, `-k`, `-V`, `-v`, `-c`, `-n`, `-l`, `-p`, `-pp`, `-t`. For each case three runs must be equal in output, messages and exit code: default, `--strict`, reference. Result: see "Differential test result" below.
- Window limits: a literal that is made by escapes and lies across the 64 KiB piece boundary of the decoded text, for 100 offsets, JSON and XML: always found.
- Encodings: with `--encoding cp1251` and UTF-16 the document is converted before the prefilter; `\u` escapes and character references that make Cyrillic literals are found.

### 2. Detection

- stdin in small pieces (JSON, JSON Lines, text): correct, no byte lost. A pipe that stays open: text starts at once; JSON Lines starts after the second line (choice 5); `-f jsonl` starts at once.
- Text that looks like JSON goes to text: `system {` configs, `{master:0}`, `[2024-01-01] ...`, `[1] ...`, `[]` then text, Markdown links, YAML, a JSON text cut below 16 KiB.
- Wrong results: defect 2 (tags, a cut above 16 KiB), defect 5.
- `{}\n{}\nneedle text` is JSON Lines with an error on line 3. This is strong evidence by the rule; I accept it.
- A `.json` file that holds JSON Lines: `unexpected text after JSON value` at 2:1, exit code 2. See the proposed rule 3.
- Byte-order marks (UTF-8, UTF-16), empty input, white space only, `--begin`/`--until` (text in `auto`, usage error with `-f json`), `-f yaml` (error), `.yaml` (text): as the spec says. Under `-r`, a file with NUL in its first 8 KiB is skipped, also with the extension `.json`.

### 3. Emitter

Line expansion with trailing comma, TOML comments, CRLF and a last line without LF; a member inside a line; column padding with tabs and multi-byte characters; adjacent and nested members; `-v`, `-c`, `-c -v`, `-n`, `--include`/`--exclude` with the exit code; headers for seven files of four formats; hit colors with `-n` and with padding; `--output-encoding` (UTF-16 with color, `same` with cp1251 and UTF-16). All correct except defects 3, 4 and 7.

### 4. Parse errors

The form is `sect: FILE:LINE:COL: invalid FORMAT: MESSAGE (use -f text to read it as text)`. Line and column are correct after a byte-order mark, with CRLF, with multi-byte characters, for UTF-16 input, in JSON Lines (also after blank lines), for TOML and XML. The members before the error are printed, the exit code is 2, JSON Lines continues with the next record, the next file is processed.

### 5. Option combinations

`-p`, `-pp`, `-p3`, `--parent=3`, `-t` (JSON, JSON Lines, TOML, XML), `-l` (also with `-v` and with filters), `-r` over mixed formats, `-g`, `--line-buffered` (each JSON Lines record comes at once), a closed output pipe (exit code 0, no message), stdin together with files, a file that is written again and again during 1200 runs (no crash, no hang; no memory map is used).

### 6. Memory and speed

Apple silicon, 250 MB inputs of the author's generator.

| Case | Time | Peak memory |
|---|---:|---:|
| JSON Lines, default | 0.09 s | 3.2 MiB |
| JSON Lines, `--strict` | 0.59 s | 3.2 MiB |
| JSON Lines, `.*needle.*` (no prefilter) | 0.71 s | 3.9 MiB |
| JSON Lines, `-v` | 0.10 s | 3.4 MiB |
| JSON Lines, stdin | 0.10 s | 3.2 MiB |
| JSON, `needle` | 0.43 s | 241 MiB |
| JSON, no match, default / `--strict` | 0.05 s / 0.38 s | 241 MiB |
| JSON, stdin | 0.50 s | 243 MiB |
| JSON, `--color always -n .` (all tokens match) | 1.29 s | 615 MiB |
| JSON, `--encoding cp1251` | 0.48 s | 957 MiB (defect 6) |
| TOML / XML, `needle` | 1.67 s / 1.32 s | 241 MiB |

JSON Lines memory is constant. A JSON document uses its size. The 615 MiB case is the result list (members and hits), which the engine contract permits.

## The author's 14 choices

| # | Choice | Verdict |
|---|---|---|
| 1 | `--strict` | Agree with the ruling. The text needs additions: see below. |
| 2 | `-k` with `-V` is a usage error; no effect in text mode | Agree. |
| 3 | No section pattern: all lines pass, no engine run | Agree. Write in the spec that `-f json --include x` reads the input as lines and does not check the syntax. |
| 4 | A cut JSON text at end of input is text for the sniff | Agree. With the proposed rule 1 a cut above 16 KiB gets the same result. |
| 5 | JSON Lines sniff needs two lines | Agree. One complete line on an open pipe cannot be decided. |
| 6 | A document of white space only: no selection, no error | Agree for all formats, also with `--strict` (empty files are frequent under `-r`). Write it in the spec, because an empty JSON or XML document is not valid by its grammar. |
| 7 | Blank lines in JSON Lines are skipped; `-v` keeps them | Agree. |
| 8 | `-v` with a parse error prints the lines before the error line; nothing of a broken JSON Lines record | Agree. Note for the spec: without `--strict`, `-v` prints a broken record unchanged when the prefilter skips it (`{"a":@}` is printed by `sect -v needle`, and is an error with `--strict`). |
| 9 | `-c` with a parse error prints the count | Agree. |
| 10 | Error text, 1-based line, column in characters | Agree. For converted input the position is in characters of the decoded text, which is what an editor shows. |
| 11 | `-v` of a member that fills lines can leave a trailing comma | Do not agree: defect 4, proposed rule 2. |
| 12 | XML declaration: unknown name is an error; a UTF-16 name is ignored; the declaration is not rewritten | Agree. |
| 13 | Extension without ASCII case; the extension wins over the sniff | Agree, with the proposed rule 3 for `.json` that holds JSON Lines. |
| 14 | No memory map | Agree. Peak memory is the document size in both designs, and a file that changes cannot crash the program. |

## Proposed `--strict` text

The author's text is correct but not complete. Proposed text for the table of section 3:

> `--strict` | Structured formats: parse each document and each JSON Lines record completely. Without it, a document or record that cannot match is not parsed. The selection for valid input is the same with and without the option.

Proposed text for section 7, parse error item:

> Without `--strict`, a document or JSON Lines record is not parsed when no key and no value of it can match (no required literal of the pattern is in it, with escapes, entities and character references decoded). Then a syntax error in it is not reported, the exit code is 0 or 1, and `-v` prints it unchanged. This must never change the result for valid input. A pattern without a required literal (for example `.`) always parses all input.

## Spec gaps and proposed rules

1. **A wrong sniff (section 6).** "If the sniff selected JSON or XML (not `-f`, not the extension) and the document has a syntax error, the input is processed as text from its first byte, and no error is reported. JSON Lines from the sniff stays JSON Lines: an error names the line. With `-f` or an extension, a syntax error is always an error." Also: "`<?xml` is evidence only at the start of the input (after a byte-order mark)."
2. **`-v` and the comma (section 7).** "JSON: when the removed member is the last one of its container (no `,` after it), the `,` before it is removed too, also when that `,` is on an earlier line. The `,` rules apply to JSON and TOML, not to XML."
3. **`.json` with JSON Lines content (section 6).** "If a file with the extension `.json` has a complete value on its first line and a second value starts on a later line, it is processed as JSON Lines." Alternative: keep the error and add `-f jsonl` to the message. One of the two is necessary, because this file type is frequent.
4. **Prefilter and `-v` (section 7).** The note of choice 8 above.
5. **Line ending of an added line end (section 7).** "A member inside a line is printed with the line ending of its source line (CR LF in a CRLF file). At the end of input without a line ending, LF."
6. **White-space-only documents (section 7).** Choice 6 as a rule, for all formats, with and without `--strict`.
7. **`-l` and errors (section 5).** "`-l` stops reading a JSON Lines input at its first selection; errors in later records are not reported." This is what the code does (`sect -r -l needle dir` gives exit code 0 for a file that gives exit code 2 without `-l`).
8. **No section pattern (section 7).** Choice 3 as a rule.

## Differential test result

- With XML references that have leading zeros up to a name of 13 bytes: a mismatch in the first 400 documents (defect 1). Example: document `<n na='ß&apos;K-&#x000000000075;'></n>`, options `-v -e 'A\\\#' -e u`: the reference run removes the element, the default and `--strict` print it.
- With XML references of at most 3 leading zeros (below the 12-byte limit): two seeds, 14 000 documents (all valid), 4 cases for each document, 56 000 cases, 3 runs for each case. About 17 350 cases had a selection. **0 mismatches** between default, `--strict` and the reference, in output, messages and exit code.
- A second property run (539 cases with a selection, no `-v`): each output line is a contiguous piece of the input, in input order, after the removal of added leading blanks. 0 failures.

So, after the fix of defect 1, I found no input for which the prefilter changes a result for valid input.
