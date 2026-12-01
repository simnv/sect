# Issue 07 review (Fable): TOML engine and XML engine

Candidate: branch `i07-toml-xml-sol`, commits `118a00c` (TOML) and `5784ffa` (XML).
Reviewed against `src/format.rs`, issue 07 ("Scope change: engine only"), spec section 7 and issue 09.
The implementation was not changed. All work was done in a temporary copy, which is deleted.

## Verdicts

| Engine | Verdict | Blocker | Major | Minor |
| --- | --- | ---: | ---: | ---: |
| TOML (`src/toml.rs`) | **accept with fixes** | 0 | 1 | 4 |
| XML (`src/xml.rs`) | **accept with fixes** | 0 | 1 | 7 |

Both engines are correct on member ranges, safe on damaged input and safe on deep nesting.
The two major items are about scope and encoding rules, and each needs a decision in the contract before issue 09 uses the engine.

## What I ran

| Check | TOML | XML |
| --- | --- | --- |
| Author's tests, clippy (`-D warnings`), rustfmt | pass | pass |
| Hand-made documents (all items of the task list) | about 100 probes | about 130 probes |
| Real files | 694 files (Cargo.toml, pyproject.toml, other; 377 are valid TOML) | 987 files (pom, SVG, plist, other; 836 are well-formed) |
| Reference | Python `tomllib` (TOML 1.1) | Python `xml.parsers.expat` (names as written, byte offsets) |
| Keys and values against the reference | equal for all valid files | equal: 144 801 names, 101 784 values (5 files differ, see X8) |
| One token selected at a time, scopes own, 1, 2, 3, 99, top | 88 374 runs, `check` OK, member parses again to the same value | 506 064 runs, `check` OK, each range equal to the reference element range |
| Truncation at each byte and byte mutations, 54 queries each | 24 897 documents: 0 panics, 0 `check` failures, same error offset for all queries | 24 551 documents: 0 panics, 0 `check` failures, same error offset for all queries |
| Acceptance against the reference on these mutations | 60 differences, all semantic (duplicate or conflicting definitions) | 1 737 accepted that expat rejects, all in the XML declaration, a PI target or the DOCTYPE; 66 rejected that expat accepts, all `version` values that are not `1.0` or `1.1` |
| Nesting 10 000 and 1 000 000 levels (closed and not closed) | pass, arrays and inline tables, 80 to 140 MB peak at 1 000 000 | pass, 110 to 170 MB peak at 1 000 000 |

Member ranges: no separator bytes at the start or the end of any member (no space, tab, line end or comma). The only added bytes are the comment lines above a key or header.

## TOML engine

### Defects

| # | Severity | Where | Input that shows it | Problem |
| --- | --- | --- | --- | --- |
| T1 | major | `src/toml.rs:540-547` (also `193-203`) | `[dependencies]\nserde = "1"\n\n[dependencies.tokio]\nversion = "1"\n`, match key `serde` | The table member has two definitions. `Parent(1)`, `Parent(2)` and `Parent(99)` give `[dependencies]` only (the physical section). `Top` gives both sections. A header match on `dependencies` with `Own` gives both sections. So `Parent(n)` with fewer than `n` containers is not "the outermost one", and it is smaller than the member that a header match gives. Second form: in `[server]`, `[server.tls]`, `[server.tls.deep]`, key `cert` with `Parent(1)` gives `[server.tls]` without `[server.tls.deep]`, but `Parent(2)` gives all three. The differential run shows `Parent(99)` not equal to `Top` in 1 798 of 88 374 runs. |
| T2 | minor | `src/toml.rs:319-328` (decode of the scalar) | `k = 0x`, `k = 0b`, `k = 0o` | Accepted with no error. `tomllib` rejects them. The author's report says that token spelling is validated. These are the only grammar differences that I found. |
| T3 | minor | `src/toml.rs:615-651` | Any match that selects a table (header match, `Parent` above the section, `Top` in a table) | The engine parses the document three times, and the two replays validate each scalar and date again. Measured on 60 MB of real Cargo.toml text: 170 MB/s with no table request, 43 MB/s with table requests. The author's figure is for the one-pass case only. |
| T4 | minor | `src/toml.rs:17-26` | `k = 1\nj = "\xff"\n` | The offset is correct (11), but the message is `invalid basic string`. The cause (invalid UTF-8) is lost because the lexer gets only the valid prefix. |
| T5 | minor | `tests/toml_engine.rs` | n/a | No test for CRLF, a byte-order mark, `Top` on a key in a table with sub-tables, `Parent` larger than the depth in a table, comment lines above a header, or a real Cargo.toml / pyproject.toml. All these work (I tested them), but nothing protects them. |

### Correct behavior that I confirmed

- Dotted keys, quoted keys (`"quoted key"`, `'q.k'."x y"`): each segment is tested as decoded text; the hit span has the quotes.
- Split tables, `[x.y.z]` before `[x]`, arrays of tables: an entry of `[[bin]]` owns its `[bin.opts]` and `[[bin.sub]]`; a match in entry 2 never selects entry 1.
- Inline tables and arrays, nested: levels are exact (`z = "deep"` → `{ z = "deep" }` → `y = [...]` → `{ x = 1, y = ... }` → `arr = ...`).
- Multi-line basic and literal strings, dates (`1979-05-27 07:32:00.5` is one scalar), `inf`, `-nan`, booleans: value text is as written; strings are decoded.
- Comment lines: a run of full comment lines directly above a key or header belongs to it; a blank line (also a line of spaces) breaks the run; a comment at the end of a line stays out of a pair and stays in a section; the indentation before the first comment is not in the range.
- CRLF: the range ends before `\r\n`. A byte-order mark is skipped.
- Errors: members that end before the error stay; an open section is dropped; error offset is the same for each query.

### Code quality, panics, memory, stack

- No recursion: `collections` and `members` are explicit stacks. 1 000 000 levels pass.
- Panic paths: 6 `expect`, 1 `unreachable!`, index by `depth - 1` in `Section::request` and `select_member`. I found no input that reaches them (24 897 mutations in a debug build with overflow checks, 694 real files). The invariants hold by construction: the lexer always gives `Eof`, a header has one segment or more, `n > depth` before `n - depth`.
- Memory: stacks proportional to depth, result vectors, the current header path, a trie of requested paths. No table index. One weak point: the trie has one `HashMap` for each node. A header with 1 000 000 dotted segments uses 477 MB and runs at 10 MB/s. This is not a real input; a `Vec` of children or one map keyed by (node, segment) removes it.
- `leaf()` keeps only the last event of `parse_value`. It is correct today because the token window is one scalar, but a comment that says so would help.
- The design is clear and the comments explain the hard parts (array entry epochs, the token window of 5).

### Speed

My machine had a load average of 42 from other work, so absolute figures are lower than the author's: 170 MB/s on the author's kind of fixture (the author: 252 MB/s), 170 to 180 MB/s on real Cargo.toml text. Use the ratios.

Where the time goes (sampled, no match, real Cargo.toml text): the `toml_parser` lexer about 30 %, scalar decode and string validation about 17 %, `validate_trivia` (decode of each comment and newline) about 14 %, key decode about 8 %, the engine's own token logic about 20 %.

Cheap gains:

1. Replays without validation (T3). In the replays, do not call `leaf`, `decode_scalar` or the date parser: pass 1 has validated the same bytes. Stop the replays at the error offset of pass 1.
2. One replay in place of two. Pass 1 can keep the current array-entry start for each open header path (memory proportional to the path depth), so the identity of an anchor is known in pass 1. Then one replay emits the sections.
3. No replay for the common case: when all requests are `Following` coverage for a path that has no array-of-tables prefix, the sections are found in the same pass (they come after the header).
4. `validate_trivia`: test a newline token inline (`\n` or `\r\n`), and scan a comment for control bytes with one loop, in place of `source.get` and the crate decoder.
5. Keys and plain atoms go through `&mut dyn EventReceiver` and `&mut dyn ErrorSink` one token at a time. For a single-token key or atom, call the `Raw` decoder directly.

### Limit: no semantic validation

The engine accepts duplicate keys, a table defined two times, a key used as a value and as a table, and numbers out of range. This is acceptable for a tool that prints original bytes: detection needs an index of all defined paths, which the "No DOM" rule forbids, and the output is still the bytes the user wrote. It agrees with the JSON rule ("Duplicate keys are each tested").

Proposed rule for spec section 7:

> TOML acceptance: the TOML 1.1 grammar, with the spelling of each token and the range of date and time fields. Duplicate keys, redefined tables and conflicting definitions are not errors: each one is tested and can be selected. No limit on the size of a number. A logical table is identified by its path, so two `[a]` headers are the same table for `-p` and `-t`. A UTF-8 byte-order mark at the start is skipped. Bytes that are not valid UTF-8 are an error.

T2 is inside "the spelling of each token", so it must be fixed for this rule to be true.

## XML engine

### Defects

| # | Severity | Where | Input that shows it | Problem |
| --- | --- | --- | --- | --- |
| X1 | major | `src/xml.rs:114-119` | `<?xml version="1.0" encoding="ISO-8859-1"?><a><b>caf\xc3\xa9</b></a>`; also 11 real UTF-16 files of the corpus | The declared encoding is ignored, and no layer owns it. Latin-1 bytes that are also valid UTF-8 are matched as the wrong text with no error. Other Latin-1 bytes and UTF-16 input give `cannot decode input using UTF-8`. The author gives this to the integration layer, but issue 09 does not have this duty. 1.3 % of the real XML files on this machine are UTF-16. See the rule below. |
| X2 | minor | `src/xml.rs:297-298` | `<r><deep><d2><d3>leaf</d3></d2></deep></r>`, value `leaf` | `Parent(3)` and `Parent(99)` give the root `<r>` (the complete document). `Top` gives `<deep>`. Spec section 7 says "not past the top-level member"; issue 07 says "`-p` selects the parent element". The engine follows the issue. With `-p` on a child of the root, the output is the complete file. Needs a decision (contract gap 2). |
| X3 | minor | `src/xml.rs:253` | `<r>\n  <a>\n    one\n  </a>\n</r>`, value `one` | The hit span is the complete text run with its white space: `"\n    one\n  "` (3 lines). Issue 09 marks each line that holds a hit with `N:` and colors the hit, so two lines without the match get the mark. The hit must be the trimmed span. With references in the run this needs the trim on raw bytes (see gap 4). |
| X4 | minor | `src/xml.rs:251` | `<a>&#xA0;x&#xA0;</a>` matches `^x$`; `<a>\xc2\xa0</a>` is not tested | `str::trim` removes all Unicode white space (NBSP, U+2003, U+3000), also when it comes from a character reference. XML white space is space, tab, CR and LF only. |
| X5 | minor | `src/xml.rs:237-249` | `<!DOCTYPE a [<!ENTITY e "v">]><a><b>t</b><c>&e;</c></a>` | A reference to an entity that the DOCTYPE declares is an error (`unrecognized entity`), and all members after it are lost. expat accepts this document. No file of the real corpus has this, but XHTML and DocBook (`&nbsp;`, `&mdash;`) have it. See the rule below. |
| X6 | minor | `src/xml.rs:248`, `332` | `<a>&bogus;</a>`, `<a x=1/>` | Messages hold positions that are relative to an internal buffer: `at 1..6: unrecognized entity`, `position 4: attribute value must be enclosed`. Spec section 7 prints `FILE:LINE:COL: message`, so the user sees two different positions. Also: when the text has a CR, the error offset is the start of the text run, not the reference. |
| X7 | minor | `src/xml.rs:114-128` | `<?xml version="1.0" e]ncoding="UTF-8"?><a/>`, `<a><? pi?></a>`, `<a><?XML x?></a>`, `<!DOCTYPE r [ <!ELEMET r ANY> ]><r/>`, `<?xml version="1.2"?><a/>` | The content of the XML declaration, a PI target and the DOCTYPE is not checked (the first four are accepted). `version="1.2"` is rejected, but XML 1.0 edition 5 says that a 1.0 processor accepts `1.x`. No effect on the selection: these parts are never selected. |
| X8 | minor | `src/xml.rs:104-113` | `<a><![CDATA[x\r\ny]]></a>` | CDATA text keeps `\r\n`, but plain text is normalized to `\n`. A pattern with `\n` matches one and not the other. 5 real pom files show it. |

### Correct behavior that I confirmed

- Element ranges are exact for 506 064 single-token selections on real files: start tag `<` to the `>` of the end tag, or the complete empty-element tag.
- Attributes with both quote kinds, `'two "q"'`, empty values, `x = "1"` with spaces; the hit span has the quotes; a missing space between attributes and a duplicate name are errors.
- Predefined entities and decimal and hexadecimal character references in text and attributes are decoded; attribute values are normalized (`&#10;` stays a line feed, a literal tab is a space).
- Comments, processing instructions, the declaration and the DOCTYPE (with an internal subset) are never tested and never selected.
- Namespaces: `n:item` and `xmlns:n` are tested as written.
- Mixed content: each text run between child elements is one scalar (`pre`, `post`, `tail`, `end`); the element that holds the run is selected.
- One-line XML, SVG, pom.xml, plist: equal to expat.
- A UTF-8 byte-order mark: skipped, and the offsets include its 3 bytes.
- Errors: completed elements before the error stay; not closed, wrong end tag, two roots, text outside the root, `<` and bare `&` in values, `]]>` in text, `--` in a comment, control characters, U+FFFE, surrogate references. On 24 551 mutations the element, attribute and text grammar never differs from expat.

### Code quality, panics, memory, stack

- No recursion; one `Vec<Element>` (24 bytes for each open element). `quick-xml` keeps the open names for the end-tag check, also proportional to depth.
- Panic paths: `self.stack.len() - 1` in `test` (`xml.rs:294`), `expect` in `close` (`xml.rs:207`), `start + 9..end - 3` for CDATA (`xml.rs:108`), `value_start - 1` (`xml.rs:199`). All are protected: `test` is called only with an open element, the reader rejects an end tag with no start tag, a CDATA event always has its 12 delimiter bytes. No panic in 24 551 mutations and 987 real files (debug build, overflow checks on).
- Fragile point: `xml.rs:172-175` computes offsets from pointer differences (`key.as_ptr().addr() - self.input.as_ptr().addr()`). It is correct only while `quick-xml` gives borrowed attribute data. If a later version gives an owned value, the subtraction wraps in release and panics in debug. Add a `debug_assert!` that the pointer is inside the input, or compute the offset from the iterator position.
- `HashSet<&[u8]>` for duplicate attributes (`xml.rs:21`, `184`) uses SipHash for each attribute name. A linear scan over a small `Vec` is faster for the usual 1 to 8 attributes.
- Memory: no DOM. Temporary strings only for text or values that need normalization or unescape.

### Speed

Same remark about machine load: I measured 150 to 175 MB/s on a 210 MB pom-style file (the author: 357 MB/s) and 130 to 155 MB/s on 216 MB of real XML files.

Where the time goes (2 807 samples, pom-style file, no match):

| Part | Share |
| --- | ---: |
| `quick-xml` reader and the engine loop | about 37 % |
| `core::str::from_utf8` (each event in `quick-xml`, and again in `Engine::text`) | 23 % |
| `is_name` (char-by-char test of each element name) | 10 % |
| `validate_chars` | 8 % |
| `unescape` | 6 % |
| `normalize_xml10_eols` (`xml_content`) | 5 % |

About half of the time is validation on bytes that are almost always plain ASCII. Cheap gains:

1. White-space-only text. In pretty XML each tag is followed by a run of line end and indentation. `text()` does `validate_chars`, a `]]>` search, `from_utf8`, EOL normalization, `unescape` and `trim` on it. Test first if all bytes are space, tab, CR or LF, and return.
2. Text with no `&` and no `\r` (one `memchr2`): skip `xml_content` and `unescape`, use the raw bytes.
3. `is_name`: an ASCII path with a 256-entry table; the `char` path only for bytes of 0x80 or more.
4. `validate_chars`: one scan of the complete input before the parse. Control bytes and U+FFFE/U+FFFF are illegal at every place of an XML document, so if the scan finds nothing, skip all later calls. If it finds a byte, keep the present path, so that an earlier syntax error still has priority.
5. Do not validate UTF-8 two times: `text()` slices the input again and calls `from_utf8`, but `quick-xml` has validated the same bytes for the event. Keep the `&str` of the event for a run of one event.
6. Duplicate attribute test with a linear scan (see above).

Items 1 to 4 are a few lines each. I expect 25 to 35 % more throughput on pretty XML.

### Limit: DTD

The engine skips the DOCTYPE (it only checks its position) and rejects each entity that is not predefined. For a tool that prints original bytes, not reading the DTD is correct: a non-validating processor is permitted to skip an external subset, and expansion of entities would make text that has no source bytes. But the error on a declared entity is too hard (X5).

Proposed rule for spec section 7:

> XML acceptance: a well-formed document of XML 1.0 or 1.1: one root element, matched tags, names, attributes, legal characters and references. The DOCTYPE is skipped: its content is not checked, no declaration in it is read, and no default attribute is added. The five predefined entities and character references are decoded. A reference to another entity is not an error when the document has a DOCTYPE: the text given to the pattern holds the reference as written (`&name;`). With no DOCTYPE it is an error. The content of the XML declaration and of processing instructions is not checked. The engine reads UTF-8 only; a UTF-8 byte-order mark is skipped.

Rule for the encoding (X1): the integration layer (issue 09) owns it. Before the engine runs, it looks at the byte-order mark and at the `encoding` of the XML declaration. If the input is not UTF-8 it either converts it with the `--encoding` machinery (the ranges then refer to the converted buffer, and the engine must continue to ignore the declaration, as it does now) or stops with an error that names `--encoding`. Add this to issue 09 and say in `format.rs` that the engine input is UTF-8.

## Contract gaps

1. **What is the table member in TOML, and where does `Parent` stop?** (T1) `format.rs` says "the outermost one"; spec section 7 says "not past the top-level member"; issue 07 says "`-p` on a key selects its table section" and "`-t` selects the top-level table with all its sub-table sections". Proposal: one definition, "the table member is the header, its own lines and its sub-table sections" for `Own` on a header (following sections) and for each `Parent` level and `Top` (all sections). Keep the issue's special case only if it is wanted: `Parent(1)` on a key gives the physical section. Add the invariant "`Parent(n)` with `n` not less than the number of containers gives the same ranges as `Top`" to `format.rs` for all formats, and test it in each engine.
2. **Is the XML root element a container?** (X2) For JSON the root object is not a member. If the XML root is the same, `Parent` must stop at the child of the root, and only a match on the root itself selects the root. If the root is a container, say so in spec section 7, because `-p` on a top-level element then prints the complete file.
3. **TOML dotted keys.** `a.b.c = 1` is one member; `Parent(1)` from segment `c` goes to the container of the pair, not to `a.b`. A root pair `a.b = 1` is not a part of table `a` for `Top` from `[a.c]`. Both are reasonable; write them down.
4. **XML text runs.** Not defined: (a) the trim set (propose space, tab, CR, LF only, on the raw bytes, so that `&#32;` and `&#xA0;` stay); (b) the hit span (propose the trimmed raw span); (c) that CDATA, a comment or a PI ends a run, so `<a>foo<![CDATA[bar]]>baz</a>` is three scalars and `foobar` does not match; (d) EOL normalization of CDATA (X8).
5. **TOML comments.** Comment lines above an array item do not belong to the item (the issue names keys and headers only). A comment run with no blank line between two sections goes completely to the next header. Comment lines at the end of a section stay in that section. Good rules; they are in the author's report but not in the issue.
6. **Error messages.** `FormatError.message` must be "short text without a file name or position", but upstream messages have positions (X6). Say in `format.rs` that the engine must map or clean upstream messages.
7. **Input encoding.** `format.rs` does not say that the input is UTF-8 or who handles a byte-order mark. Both engines skip a UTF-8 mark and keep it in the offsets; write this rule down for all engines.

## Fix list for the author

- TOML: T1 after the decision of gap 1; T2; T3 with TOML gains 1 and 2; T4; T5.
- XML: X3 and X4 together (trim on raw bytes with the XML white-space set); X5 with the rule above; X6; X8 after the decision of gap 4; XML gains 1 to 4; the pointer assertion.
- Contract and issue 09: X1 (encoding owner), gap 2 (X2).
