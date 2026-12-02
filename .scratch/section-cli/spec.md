# Spec: `sect` (also installed as `section`)

Status: agreed with the user on 2026-12-01. Research is in `research/`.

## 1. Purpose

`sect` is a command-line filter that works like the Cisco IOS output modifier `| section`, on Linux, macOS and Windows. It reads a file or stdin, finds the lines (or keys and values) that match a regular expression, and prints each match together with its block. For plain text the block comes from indentation. For JSON, JSON Lines, YAML, TOML and XML the block is the matched member with its whole subtree, printed as the ORIGINAL source bytes.

Unique value against existing tools: Cisco-style sections, structured formats with byte-exact output, no query path, automatic format detection, one static binary.

## 2. Names and packaging

- Crate: `sect-cli`. Library target `sect_cli`. Two binaries with the same behavior: `sect` and `section`.
- Language: Rust, stable toolchain. Licence at publication: `MIT OR Apache-2.0`. Do not copy code from the GPL tool `auerswal/section`.
- The repository is local and private until milestone 4. No remote, no publish, no release pipeline before that.

## 3. Command line

```
sect [OPTIONS] PATTERN [FILE...]
sect [OPTIONS] (-e PATTERN | --begin RE | --until RE | --include RE | --exclude RE)... [FILE...]
```

- With no FILE, or FILE `-`, the input is stdin.
- If `-e` or one of the line-filter options is present, all positional arguments are FILEs. If not, the first positional argument is the section PATTERN.
- No pattern and no line filter: usage error, exit code 2.

| Option | Meaning |
|---|---|
| `-e, --regexp RE` | Section pattern. Repeatable. A line matches if one of the patterns matches. |
| `-i, --ignore-case` | Match without case. Default is case-sensitive, as on Cisco IOS. |
| `-F, --fixed-strings` | Patterns are literal strings. |
| `--cisco` | Cisco regex dialect: `_` matches start of line, end of line, space, comma, `{`, `}`, `(`, `)`. `\_` is a literal underscore. |
| `-p, --parent[=N]` | For each match, select the section of its ancestor N levels up. Default N is 1 (the direct parent). Forms: `-p`, `-pp` (each `p` adds one level), `-p2` (digits attached to the short option), `--parent=2`. A separate word is never the level: in `-p 2 file`, `2` is the pattern. |
| `-t, --top` | For each match, select the top-level section that contains it. |
| `-v, --invert` | Print all lines EXCEPT the selected sections. |
| `-c, --count` | Print only a count (see 4.5). |
| `--begin RE` | Drop all lines before the first line that matches RE. |
| `--until RE` | Stop after the first line that matches RE (that line is printed). |
| `--include RE` | After section selection, keep only lines that match RE. Repeatable (any). |
| `--exclude RE` | After section selection, drop lines that match RE. Repeatable (any). |
| `-n, --line-number` | Prefix each line with its input line number (see 4.6). |
| `--tab-width N` | Width of a tab for indentation, 1 to 255. Default 4. |
| `--line-buffered` | Flush the output after each line (for `tail -f \| sect ... \| other`). |
| `-f, --format FMT` | `auto` (default), `text`, `json`, `jsonl`, `yaml`, `toml`, `xml`. |
| `-k, --key` / `-V, --value` | Structured formats: test only keys / only scalar values. |
| `-w, --whole` | JSON Lines: print the complete record that holds a selection (see section 7). Other formats and text: a usage error. |
| `-o, --output FMT` | Structured formats: convert the selection to `json`, `yaml` or `toml` (milestone 4). |
| `-r, --recursive` | Walk directory operands. Obeys `.gitignore`, skips hidden and binary files. |
| `-g, --glob GLOB` | With `-r`: include or exclude (`!GLOB`) paths. Repeatable. |
| `-l, --files-with-matches` | Print only the names of files with a selection. |
| `--no-filename` | Do not print file headers. |
| `--color WHEN` | `auto` (default), `always`, `never`. `NO_COLOR` is obeyed. |
| `--output-encoding ENC` | Encoding of the output: an encoding name as for `--encoding`, or `same` (the encoding of the input). Default: see 5.1. |
| `--encoding ENC` | `auto` (default) or an encoding name as in `iconv -f`: `utf-8`, `utf-16le`, `utf-16be`, `windows-1251`, `cp866`, `koi8-r`, `iso-8859-1`, `shift_jis`, `gbk` and the other names of the WHATWG Encoding Standard. |
| `-h, --help`, `--version` | Usual meaning. |

`-p` and `-t` together: `-t` wins. `-i`, `-F` and `--cisco` apply to all patterns of the run, the line-filter patterns included. `-F` and `--cisco` together is a usage error.

Regex engine: the syntax and the engine of the `regex` crate on bytes (direct use of `regex-syntax` and `regex-automata` is permitted, because a search over a whole buffer needs it), so input that is not valid UTF-8 still works. No backreferences, no lookaround. A pattern is applied to the content of one line with the default flags of the `regex` crate: `^` and `$` are the start and the end of the line content, and inline flags (`(?i)`, `(?m)`, `(?R)`, ...) keep the meaning that the crate gives them on that one line. A fast path must never change a result.

More option rules: `-v`, `-p` and `-t` have no effect without a section pattern. `--begin` or `--until` given more than one time: the last one is used. A pattern or option value that is not valid UTF-8 is a usage error. `--help` and `--version` accept no value (`--help=x` is a usage error).

## 4. Text mode (indentation)

### 4.1 Lines and indentation

- A line ends at LF. A CR immediately before the LF is part of the line ending: patterns do not see it, and it is printed unchanged. A last line without LF is a line; it is printed without an added LF.
- The indentation of a line is the display width of its leading spaces and tabs. A tab advances to the next multiple of `--tab-width`.
- A blank line (empty, or only spaces and tabs) has no indentation.

### 4.2 Section, parent, top

- The **section** of a non-blank line H is H plus all following lines up to, but not including, the next non-blank line with indentation less than or equal to the indentation of H. Blank lines inside the section belong to it. Blank lines at the end of the section do not belong to it.
- The **parent** of a line L is the nearest preceding non-blank line with indentation less than the indentation of L. A line can have no parent.
- The **top** of a line L is the last line found when you go from L to its parent again and again.
- A blank line never matches a section pattern and is never a header.

### 4.3 Selection

- Default: each line that matches a section pattern selects its own section (Cisco IOS behavior: a match on a child line does not print the parent).
- `-p` with level N: each matching line selects the section of its ancestor N levels up (N = 1 is the parent, N = 2 is the parent of the parent). If the line has fewer than N ancestors, it selects the section of its top; with no parent, its own section. N is 1 to 255.
- `-t`: each matching line selects the section of its top.
- The output is the union of the selected sections. Each input line is printed one time at most, in input order.
- `-v`: the output is all lines that are NOT in the union.
- Under `-p` and `-t`, blank lines that come before the first block are not held: they are dropped, or printed at once with `-v`.

### 4.4 Stages and their order

One run can combine the operations. The order is fixed:

1. **Range**: `--begin` and `--until`. Lines outside the range do not exist for the later stages (they cannot be parents). With both options, `--until` is searched in the lines after the `--begin` line.
2. **Section**: `PATTERN` / `-e` with `-p`, `-t`, `-v`. If there is no section pattern, all lines of the range pass.
3. **Line filter**: `--include`, then `--exclude`.
4. **Count**: `-c`.

### 4.5 Count

- With a section pattern and no `-v`: `-c` prints the number of selected sections that are not inside another selected section. Line filters do not change this number.
- With a section pattern and `-v`: `-c` prints the number of output lines after the line filters.
- With no section pattern: `-c` prints the number of lines that pass stage 3.
- The count is one decimal number and LF. With more than one file, the form is `FILE:COUNT` for each input that was read without error; `--no-filename` removes the `FILE:` prefix. An input with a read error gets no count line.

### 4.6 Line numbers

`-n` prints the 1-based input line number before each line: `N:` for a line that matches a section pattern (or for all lines when there is no section pattern), `N-` for the other lines. Example: `2: class VOICE`, `3-  priority percent 10`.

### 4.7 Memory

Default mode and `-v` in default mode use constant memory (plus pending blank lines). `-p` and `-t` hold at most the current top-level block.

## 5. Input, output, exit codes

- Exit code 0: one line or more was selected (for `-c`: the count is more than 0). 1: no selection. 2: error (usage, unreadable file, parse error). With more than one file: 2 if an error occurred, else 0 if a file had a selection, else 1.
- Output is the original bytes of the selected lines. No separators between sections.
- More than one FILE operand, or `-r`: before the output of each file that has a selection, print `==> FILE <==` and LF, and one empty line between files. `--no-filename` stops this. The label of stdin is `(standard input)`. On Unix the file name is printed as its original bytes.
- If the output of one input ends without LF and the output of another input follows, one LF is added between them (with and without headers). The output for one input alone stays byte-exact.
- A read error in the middle of an input: print what was selected from the complete lines read so far (a held `-p`/`-t` block included), then the error, exit code 2, and continue with the next operand.
- When stdout is a terminal, the output is flushed after each input chunk. `--line-buffered` flushes after each line on any output.
- The exit code follows the final output: if the line filters remove all selected lines, the exit code is 1.
- `--highlight auto` uses syntax colors when stdout is a terminal and color is on.
- `--highlight always` turns on color and syntax colors, also in a pipe and with `NO_COLOR`.
- `--highlight never` keeps the 0.1 styles. Hits are bold red and file headers are bold when color is on.
- `--color never` always wins. The program adds no escape sequence.
- In a pipe, `--color always` without `--highlight always` uses only the 0.1 styles.
- `-c` and `-l` never use syntax colors. When syntax colors are off, the program does not run the highlighter.
- A closed output pipe (for example `sect x f | head -1`) ends the program quietly with exit code 0.
- Errors go to stderr in the form `sect: FILE: message`, without the OS error number. A directory gives `sect: DIR: is a directory`. A failed write to stderr is ignored (no abort).
- A directory operand without `-r` is an error for that operand; the other operands are processed.
- `-r`: files are processed in sorted path order. A file with a NUL byte in its first 8 KiB (and no UTF-16 byte-order mark) is binary and is skipped.

### 5.1 Encoding

- Input that starts with a UTF-16 LE or BE byte-order mark is decoded, and the output is UTF-8.
- A UTF-8 byte-order mark is skipped for matching and is not printed.
- All other input is processed as bytes and copied unchanged. CRLF stays CRLF.
- `--encoding NAME` overrides the detection. The names are those of the WHATWG Encoding Standard as the `encoding_rs` crate implements them (about 40 encodings with their usual aliases, for example `cp1251`, `windows-1251`, `koi8-r`, `cp866`/`ibm866`, `latin1`, `shift_jis`, `euc-jp`, `gbk`, `gb18030`, `big5`, `euc-kr`). The system `iconv` library is not used: the binary stays static and equal on all platforms. An unknown name is a usage error that lists the supported names. `--encoding list` prints the names.
- With a named encoding other than UTF-8, the input is decoded, patterns match the decoded text (so a Cyrillic pattern finds text in a `cp1251` file), and the output is UTF-8. A byte sequence that is not valid in the encoding becomes U+FFFD.
- `--output-encoding NAME` encodes the output in NAME. `same` means the encoding of the input (the detected or named one), so a `cp1251` or UTF-16 file comes out in its own encoding. Default without the option: decoded input gives UTF-8, byte-path input is copied unchanged. `--output-encoding` on byte-path input treats the input as UTF-8. A character that the output encoding cannot hold becomes `?`. UTF-16 output starts with a byte-order mark. File headers and counts are written in the output encoding too.
- Rulings after the issue 03 review:
  - `--output-encoding same` on byte-path input (no decoding) copies the bytes unchanged: no validation and no encoder.
  - With `same`, the output has a byte-order mark if and only if the input had one (UTF-16 and UTF-8), so a round trip is byte-equal. With a named UTF-16 output encoding, the output starts with a mark.
  - The round trip with `same` is byte-equal for input that is valid and canonical in the WHATWG encoding. Other input (for example non-canonical Shift_JIS or Big5 extension bytes) can differ.
  - The output of one run has one encoding. With `same` and more than one input, it is the encoding of the first input that is read; later inputs are converted to it. At most one byte-order mark, at the start of the output.
  - `--encoding` wins over a byte-order mark, with two exceptions: a UTF-16 mark of the other byte order wins over a named UTF-16 encoding, and a leading UTF-8 mark is skipped when a legacy encoding is named.
  - Only an incomplete UTF-16 unit at the end is an error. Other incomplete sequences are invalid data and become U+FFFD.
  - With `--output-encoding`, file names in headers and counts are encoded too (a name that is not valid UTF-8 gets U+FFFD or `?`).
  - `latin1` and `iso-8859-1` mean windows-1252, as in the WHATWG standard; bytes 0x80 to 0x9F differ from `iconv -f ISO-8859-1`. The label `utf-16` means little-endian.
  - The name `replacement` is not accepted. `--encoding list` prints one canonical name on each line, followed by its aliases separated by spaces (the format of `iconv -l`).
  - Windows console: output that is not UTF-8 cannot go to a console; this is a write error that names redirection. Handled in the Windows task.
- Without `--encoding`, there is no guess of legacy encodings: input without a byte-order mark stays on the byte path. ASCII patterns then still work on all ASCII-compatible encodings.

## 6. Format detection

Try `-f` first, then the file extension, then the content. The supported extensions are `.json`, `.jsonl`/`.ndjson`, `.yaml`/`.yml`, `.toml`, and `.xml`. The extensions `.md`, `.markdown`, `.mdx`, `.txt`, and `.log` select text without a content sniff. With `-f auto`, `--begin` and `--until` select text. With an explicit structured format, these options are a usage error.

The sniff reads at most 16 KiB. It examines at most 16 KiB after input decoding. It uses these rules:

- JSON and JSON Lines need complete JSON values as described in section 7.
- XML needs a complete declaration or a plausible root start tag. Before the root tag, skip white space, complete XML comments, and complete processing instructions. A declaration gives evidence only before any comment or processing instruction. A comment or instruction alone gives no evidence. An HTML fragment that also meets the XML rules can select XML. If parsing fails, the usual text fallback applies.
- For YAML, skip leading blank lines and lines that start with `#` after indentation. A `---` line can follow these lines or an initial `%YAML` directive. The next line that is not blank or a comment must be a mapping line, which can follow a sequence mark. The stream check in section 7 also applies. Markdown front matter followed by a heading or prose fails that check. Without a known text extension, it is ambiguous if the body itself looks like another YAML document.
- For YAML without `---`, the first line with content must start in column zero and look like a mapping key, optionally after a sequence mark. Examine only LF or CRLF lines. A final line without a line break counts only at EOF. The YAML engine must report one document with one of these shapes:

  - A block mapping with at least three scalar keys in column zero.
  - A block sequence with at least one directly contained block mapping that has at least three scalar keys.

  At least one value in the mapping or in a directly contained mapping item must contain a block mapping or block sequence. Reject indentation that contains a tab. Also reject two or more of the counted key lines if the colon and its value have two or more spaces or a tab between them. At the end of a cut window, an error at the end of the last complete line or an open quoted scalar does not disprove the prefix. This exception does not apply at EOF.

Otherwise, use text. The sniff never selects TOML, because TOML and INI can have the same form.

A format that is not implemented yet in the current milestone is processed as `text` in `auto` mode, and is a clear error with an explicit `-f`.

## 7. Structured mode (milestones 2 and 3)

- The regex is tested against each key (element name, attribute name for XML) and each scalar value (as written in the source, without quotes; for JSON strings, after unescape). `-k` and `-V` restrict the test.
- A match selects the **member**: the key with its whole value subtree (`"key": {...}` in JSON, `key:` and its block in YAML, the key/value line or table in TOML, the element in XML). A match on a scalar in an array selects that array element.
- `-p` selects the member that contains the matched member; with level N, the container N levels up (not past the top-level member). `-t` selects the top-level member (child of the document root). With no containing member, the match selects itself.
- Output is the original bytes of each selected member, in input order, each one time at most. For formats where the member starts in the middle of a line (JSON on one line), the output is the member bytes and LF. For line-based layouts (YAML, pretty JSON, TOML) the output is the complete source lines of the member, so indentation and comments inside the member stay.
- `-v` is the input without the selected members (byte ranges removed; the result is not always a valid document).
- `-c` counts the selected members that are not inside another selected member.
- `--include` / `--exclude` filter the output lines.
- A structured member that starts in the middle of a line and has more than one line (for example `a` in `- a:` followed by deeper lines) is printed with spaces up to the column of its start before its first line, so the indentation of the block stays correct.
- Rulings after the issue 09 reviews:
  - `-k, --key` with `-V, --value` is a usage error. `-k`, `-V` and `--strict` have no effect on input that is processed as text.
  - Prefilter: without `--strict`, a document or record that cannot contain a match is not parsed. The prefilter must be sound: it skips only when it can prove that no key and no value matches; a spelling that it does not decode exactly as the engine does means no skip. Results for valid input never change. With `--strict`, every document and record is validated, also with `-l`, after a match, and with line filters alone under an explicit structured format; output and exit code are then the same as with no prefilter.
  - A wrong sniff: if the sniff selected JSON or XML (not `-f`, not the extension) and the document has a syntax error, the input is processed as text from its first byte and no error is reported. JSON Lines from the sniff stays JSON Lines: an error names the line. With `-f` or an extension, a syntax error is always an error. An incomplete JSON value at the end of the sniff window is not evidence. XML needs a complete plausible start tag; `<?xml` is evidence only at the start of the input (after a byte-order mark and white space).
  - A file with the extension `.json` that has a complete value on its first line and a second value on a later line is processed as JSON Lines.
  - `-v` and separators: the `,` rules apply to JSON and TOML inline containers, never to XML. When the removed JSON member is the last one of its container, the `,` before it is removed too, also when that `,` is on an earlier line.
  - A member inside a line is printed with the line ending of its source line (CR LF in a CRLF file); at the end of input without a line ending, LF.
  - A document or record that holds only white space is not an error and selects nothing, in all formats, with and without `--strict`.
  - `-l` stops reading an input at its first selection; without `--strict`, errors after that point are not reported.
- `-w`, `--whole` (user decision, 2026-12-02): for JSON Lines input, print the complete record (the source line) that holds a selection, one time for each record, in place of the members. `-v -w` prints the records with no selection. `-c -w` counts records. With `-o`, the complete record is converted. Hits are still colored and `-k`/`-V` still restrict the match. For other formats and for text, `-w` is a usage error with a clear message. A YAML stream is not in scope.
- Rulings for `-w` after the confirmation review (`reports/13-confirm-review-fable.md`): with `-w` and `-f auto`, an input that the sniff calls JSON and that is one value on one line is a JSON Lines stream of one record, and an empty input is a stream of no record (exit code 1, no message). A blank line is not a record: with `-w` it is not printed and not counted, also with `-v`.
- Rulings after the final review (`reports/11-final-review-astra.md`):
  - `-l` and reading: a JSON, YAML, TOML or XML input is one engine run, and it is read to its end before the file name is printed. Only JSON Lines and text stop at the first selection. This is an accepted limit.
  - `-l` with line filters: a file qualifies only when a line stays after `--include` and `--exclude`. If no line stays, a syntax error of the input is reported and the exit code is 2.
  - A tag outside the core schema on a mapping or sequence is dropped and the collection stays a collection. Only a scalar becomes a string.
  - A conversion error of one YAML document does not stop the documents after it: the error is reported, the exit code is 2, and the later documents are printed.
  - A core tag on a mapping key that stays in the output must fit its content, as for a value.
  - An alias in a pair that is not in the output is not resolved, and it cannot cause an error.
  - `-g` globs do not bring back hidden files or ignored files in a recursive walk.
  - Converted output in an encoding that cannot hold a character of a quoted string or key (also a character that the encoder maps to a different ASCII character, such as U+00A5 in Shift_JIS) uses a `\u` escape in JSON and YAML; in TOML too where the string form permits it.
  - Memory: with `-o`, a dense selection (for example `-v` on a complete document) can use more than 3 times the input size. This is an accepted limit. A YAML stream must release each converted document when it is printed.
  - With no section pattern (line filters only), structured input is passed as lines; an explicit structured format with `--strict` still validates.
  - Time and memory: selection of many members on one line is linear, and a member is not copied to add a line end or padding.
- Rulings after the YAML integration reviews (details: `reports/09y-review-fable.md`, "Spec gaps"):
  - In YAML block context, a member that has only indentation and `- ` or `? ` marks before it on its line is printed with spaces up to its column, also when it has one line. With `-n` the spaces come after the number.
  - When `-v` removes a member that follows a `- ` mark, the blanks between the mark and the member go too. The mark stays.
  - YAML from the sniff needs the same evidence after each `---` line of the stream (the next line that is not blank and not a comment is a mapping line or a block sequence item). If not, the input is text from its first byte. Files with the extensions `.md`, `.markdown`, `.mdx`, `.txt` and `.log` are never sniffed as a structured format.
  - A block scalar whose last line has no line break has no final LF in the text for the pattern.
  - YAML prefilter: a backslash, NEL, LS or PS in the stream runs the engine; white-space runs and `'` runs are folded in the literals and the stream; the end of input is white space.
  - Conversion reads YAML through the engine, never through a second parser: an input that the engine accepts converts or gives a located error. Merge keys are not expanded (`<<` stays a key); aliases are copied, with a copy limit and a clear error; a collection key in the output is an error; a tag outside the core schema is dropped and the value is a string; a core tag that does not fit its content is an error; `-0` keeps its sign; a root scalar with a tag or anchor is a document.
  - Test rule: the reference run of a prefilter test has no prefilter at all (`--strict` is not the reference).
- JSON acceptance: the RFC 8259 grammar. No limit on the length of a number. A lone surrogate escape (`\\uD800`) is accepted and is U+FFFD in the text given to the pattern. A UTF-8 byte-order mark at the start is skipped. Duplicate keys are each tested. Bytes that are not valid UTF-8 inside a string are an error.
- The document root is not a container: `-p` and `-t` stop at the children of the root (for XML: the child elements of the root element). Only a match on the root itself selects the root. `-p` with a level that is larger than the depth gives the same result as `-t`.
- TOML table member: the header, its own lines, and all its sub-table sections (`[a.b]`, `[[a.c]]`) wherever they are in the file. This one definition applies to a match on a header, to each `-p` level and to `-t`; `-p` on a key in a table selects that table member. A dotted pair `a.b.c = 1` is one member. Comment lines directly above a key or header belong to it; a comment run with no blank line between two sections belongs to the next header; comment lines above an array item do not belong to the item.
- XML acceptance: a well-formed document of XML 1.0 or 1.1. The DOCTYPE is skipped: its content is not checked and no declaration in it is read. The five predefined entities and character references are decoded. A reference to another entity is not an error when the document has a DOCTYPE: the text given to the pattern holds the reference as written (`&name;`); with no DOCTYPE it is an error. The content of the XML declaration and of processing instructions is not checked.
- XML text: a text run is trimmed of space, tab, CR and LF on the raw bytes (so `&#32;` stays), and the hit is the trimmed raw span. CDATA, a comment or a processing instruction ends a run: `<a>foo<![CDATA[bar]]>baz</a>` has three scalars. CDATA content is tested as written.
- Encoding of structured input: the engines read UTF-8. The integration layer looks at the byte-order mark, at `--encoding`, and for XML at the `encoding` of the XML declaration, and converts other encodings before the engine runs (the output is then UTF-8 unless `--output-encoding` says otherwise).
- YAML rules (after the issue 06 competition; the Opus engine was selected):
  - Leading comments: comment lines directly above a key or a block `-` at the same column, with no blank line between, belong to that member or item, in block context only. The member then starts at the `#` of the first comment line. The first key in `- key: v` cannot own comment lines.
  - Trailing comments: comment lines inside a block member that are indented deeper than its key belong to the member, also at its end.
  - Empty values (`key:`) are tested as the empty string, with a zero-width hit after the `:`. `~` and `null` are tested as written.
  - Complex keys (`? [a, b]`, `{a: 1}: v`) have no special rule: their scalars are tested as items and members of their own collection, and the outer pair is their container.
  - A pair in a flow sequence (`[a: 1]`) is a member inside the item.
  - Block scalar: the member goes from the key to the last byte of the last content line (a line with content beyond the block indentation, a tab included); no trailing blank lines, also with `|+`. An empty block scalar ends after its header.
  - Root scalar: the range is the scalar token only.
  - An anchor or tag before a key or value is in the member range and never in a hit. Anchors belong to one document: an alias to an anchor of an earlier document is an error. An alias is tested as `*name`.
  - Text for the pattern: line breaks inside a scalar are LF also for CRLF input; folding as YAML defines it.
  - The implicit key limit is 1024 characters (not bytes), in block context and for a pair in a flow sequence only.
  - Characters that YAML prohibits (for example unescaped C1 controls) are an error at their byte.
  - On a syntax error, members that are complete before the error are kept (`[yes, @]` keeps `yes`).
- JSON Lines: each line is one document. Memory is constant for input of any size.
- A parse error: print what was selected before the error, write `sect: FILE:LINE:COL: message` to stderr, exit code 2. The message names `-f text`.
- Recommended parsers (see `research/03-rust-tech.md`): `jiter` for JSON, `saphyr-parser` with a character-to-byte mapping for YAML, `toml_parser` for TOML, `quick-xml` for XML. No full DOM where the parser permits it.
- All formats implement one internal seam: given the input bytes and the matcher, produce the ordered, merged list of byte ranges to print. The sink (line numbers, color, headers, line filters, count) is shared with text mode.

## 8. Conversion (milestone 4)

Use `-o json|yaml|toml` to print a pruned copy of each selected input document. Selection uses the same members as section 7. A whole selected subtree is kept. Otherwise retain just the paths to selected members, with unselected siblings omitted. Arrays retain the relative order of the surviving items without holes. Objects retain input key order except where the TOML writer must move table sections below their parent table's values. Comments are not copied. YAML alias values are resolved within each input document.

- With `-v`, remove the selected members and retain the other values. If an existing root container loses every member, print its empty form. If the root itself is selected and removed, print no document.
- Exit 0 if at least one document was printed, 1 if none were printed, and 2 on error. An empty TOML document consists of zero bytes and still counts as a document. Other converted documents use LF and end with one LF.
- A syntax error produces no converted document for the affected input document or record. Report the position and continue with subsequent documents. A recognizable malformed JSON or XML opener gets a parser diagnostic instead of falling back to text when `-o` is active. Explicit text is a usage error. If detection yields text, the diagnostic names `-f FMT`.
- `-n`, `--include`, `--exclude`, `--begin` and `--until` cannot be used with `-o`. `-c` and `-l` retain their byte-exact behavior, including the absence of conversion errors. Converted data contains no color unless syntax highlighting is on. The highlighter uses the output format (highlighting spec 7.5).
- Output encoding follows section 5.1. In quoted JSON and YAML strings, characters that the selected output encoding cannot hold are emitted as Unicode escapes instead of `?`. JSON uses surrogate pairs for supplementary characters. An unpaired surrogate escape in a JSON string or key is a conversion error, even outside the selection.

### 8.1 Document streams

A single JSON document is compact when piped and is indented by two spaces on a terminal. `--pretty` and `--compact` override this default, and the last of the two flags wins. These flags require `-o json`.

YAML uses two-space block indentation, including sequences nested below mapping keys. Empty mappings and sequences are `{}` and `[]`. Strings and keys are double-quoted when their plain form could change their meaning in a YAML 1.1 or 1.2 reader.

For multiple input documents, including several operands, recursive input, JSON Lines records and YAML documents, print one output document per input document that survives the filter. JSON always uses one compact value per line in a stream, even with `--pretty`. YAML starts each stream document with `---`. Normal filename headers are never part of converted data. When filename labels would ordinarily be shown, YAML writes a comment `# ==> FILE <==` before each file's first output document. `--no-filename` suppresses that comment.

TOML output holds only one document per run. A second output document is an error that names `-o json` and `-o yaml`. Any first document already written remains on stdout.

### 8.2 XML mapping

- The root object has one key, the name of the XML root element. An element with no attributes or child elements in the source is a string. With no text it is the empty string.
- An element with an attribute or child element in the source is an object. Attributes come first as `@name`. Children and nonempty `#text` follow in order of first occurrence. An unselected ancestor retains only its selected child paths. Removing all children does not turn an object into a scalar.
- A child name that occurs more than once under the same parent is an array, even when only one occurrence survives. All text and attribute values are strings. Names and namespace declarations are lexical, with no URI expansion.
- Normalize XML line endings to LF and concatenate the direct text, references and CDATA in source order without trimming between runs. Unless inherited `xml:space` is `preserve`, trim ASCII space, tab, CR and LF from the outside of the joined text, without trimming into CDATA. This preserves significant mixed-content spaces but loses the positions of children within the text.
- Decode predefined entities and character references. Preserve other named references permitted by a DOCTYPE as written. Drop comments, processing instructions, declarations and the DOCTYPE.

### 8.3 TOML mapping and numbers

TOML object fields become `[path]` tables, including empty objects. A nonempty array consisting only of objects becomes `[[path]]` tables. Other arrays are inline. An object inside such an array is an inline table. Within each table, write inline fields in input order, then header sections in input order. Strings are basic strings with escaped line breaks. A non-table root, null, a duplicate key or an integer outside the signed 64-bit range is not representable in TOML output and gives a conversion error with the key path. For TOML input, report duplicate and conflicting key or table definitions as errors with `FILE:LINE:COL`, including definitions outside the selection.

JSON output preserves duplicate keys in order. YAML and TOML reject duplicate keys that would appear in output. Keep number digits without a floating-point round trip and keep the original spelling when the format supports it. For JSON and YAML, nondecimal integers become decimal and separators unsupported by the target are removed. A YAML float with an exponent has a decimal point in the mantissa and an explicit exponent sign, for example `1e3` becomes `1.0e+3`. This lets YAML 1.1 and 1.2 readers recognize it as a number. TOML dates and times remain native in TOML and use their source spelling as strings in JSON and YAML. TOML nonfinite floats keep their spelling as JSON strings and become `.inf`, `-.inf` or `.nan` in YAML.

### 8.4 Cost

The default path without `-o` must not allocate conversion state or lose throughput. Conversion emits the result as a stream rather than allocating a second serialized document. Omitted values are skipped without recursion and are not materialized. Reject nesting that exceeds the limit of the retained output, not the depth of an omitted sibling. Conversion memory should not exceed three times the size of the input document.

## 9. Quality and performance

- Test-first. The conformance cases in `tests/cases/*.case` are the contract; `cargo test` runs them against the built binary. Each task adds cases.
- `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean. No `unsafe` unless a measurement proves the need and a comment explains the safety.
- "Superfast" has no fixed number yet. At the end of milestones 1 and 2, a benchmark compares `sect` with `rg`, `grep`, `awk`, `jq` on large inputs; targets are then set from the profile. Design for speed from the start: byte slices, `memchr` for line ends, one compiled matcher, a large buffered locked stdout, no per-line allocation.
- Start-up must stay small: prefer `lexopt` over `clap`.
- Must build and pass tests on Linux, macOS and Windows.

### 9.1 Security rulings (after `reports/14-security-astra.md` and `14-security-neon.md`)

- Every engine stays linear in time, also on hostile input (deep flow keys, many errors in one stream, many tag handles, deep TOML array-table paths). A test for each case measures work (or time ratios) at two input sizes.
- `-o` alias copies: each copied key, string and number is charged to the byte budget before the copy, with checked arithmetic. A copy that would pass the budget is a located error.
- `0x` and `0o` integers: more than 1024 digits is a located conversion error.
- Terminal safety: file names in headers, `FILE:COUNT` lines, `-l` lists and all diagnostics on stderr show control characters (C0, DEL, C1) as escapes (`\x1b`, `\u{9b}`). The selected content stays byte-exact (as in `grep` and `rg`); this is documented in the README. JSON and TOML output escape C1 controls, as YAML output does.
- `-r` opens each file without following a symlink and without blocking on a special file, and reads it only when the opened handle is a regular file.
- An XML declaration that names a WHATWG replacement encoding is an unknown encoding.

## 10. Milestones

1. **M1** Text mode, the stages, recursion, color, encoding, `--cisco`.
2. **M2** JSON and JSON Lines, format detection.
3. **M3** YAML, TOML, XML.
4. **M4** `-o` conversion, then licence files, publication and release pipeline (`cargo-dist`, Homebrew tap, Scoop).

## 11. Open points

- IOS behavior for `!` at column zero and for banner bodies is not verified by a device capture. Both follow the general indentation rule.
