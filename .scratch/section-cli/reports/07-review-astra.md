# Issue 07 engine review

| Engine | Verdict | Blocker | Major | Minor |
|---|---|---:|---:|---:|
| TOML | Accept with fixes | 0 | 3 | 0 |
| XML | Accept with fixes | 0 | 2 | 3 |

Reviewed the combined tree at `118a00c`, whose parent is `5784ffa`. The outstanding issues affect which bytes issue 09 will print, remove, count, or diagnose. All line references are to that tree. In the tables, `\n` denotes a source newline.

## TOML

| Severity | File and line | Input and observed result | Proposed fix |
|---|---|---|---|
| Major | `src/toml.rs:542` | `[a]\nx=1\n[z]\nv=0\n[a.b]\ny=2`, values-only match on `1`. Parent(1) selects the physical section as requested. Parent(2) and Parent(90) still return only `[a]\nx=1`. Top includes the discontiguous `[a.b]` section too. An oversized parent level should reach the entire outermost table. | Keep the exact-depth physical-section case. When the walk continues above it, request the outer logical group, including when its path has one segment. |
| Major | `src/toml.rs:253`, `src/toml.rs:549` | `a.x=1\n[a.b]\ny=2`, values-only Top on `2`, yields only `[a.b]\ny=2`. Top on `1` yields only `a.x=1`. Both values belong to the same top-level table in tomllib. Issue 07 requires the top-level table with its sub-sections. | Preserve dotted assignment prefixes for logical Top expansion. Keep Own as the source pair. Include only qualifying pairs from the root section. |
| Major | `src/toml.rs:77`, `src/toml.rs:218`, `src/toml.rs:620` | `[a]\nx=1\n[a.b]\ny='hit'\nbroken=\n`, values-only Top on `hit`. Error at 29, zero members. The complete `[a]\nx=1` section precedes the error and belongs to the group selected by the completed `y` assignment. | Record the logical request and its array-entry identity once its matching member is complete. Resolve it even when the current physical section cannot close. Emit only completed ranges. |

**Acceptance rule.** Allow duplicate assignments, conflicting table definitions and numbers beyond a machine integer's range as source occurrences. Validate delimiters, string escapes, numeric spelling and calendar values. Document this as syntax-oriented selection in the format contract. Detecting definition conflicts throughout a file would require state proportional to unrelated definitions. The current policy is reasonable for printing original bytes. An invalid February 29 produced a diagnostic, and a fractional timestamp with a space separator and signed offset reached the matcher verbatim.

**Memory and panic paths.** Collections and members use explicit vectors. The five-token scalar buffer checks capacity before writing. EOF stays in the lexer iterator. Member pops and indexing require balanced internal transitions. The leaf parser relies on its dependency to emit an event and an input-relative span on success (`src/toml.rs:394`). No reachable panic was observed. The logical-group trie is flat and stores prefixes of requested paths. For R matched, disjoint paths of depth D, up to O(R × D) trie nodes can remain live, even when there are only R output ranges. A decoded scalar can also require temporary storage proportional to its length. State the actual bound if retaining this design.

**Newlines.** Both basic and literal multiline strings with embedded CRLF reached the matcher with CRLF. Python tomllib returned LF for both. The distinction affects equality and regex matches even when original member bytes agree. Specify whether the matcher preserves source newlines or normalizes to LF. Preserve original bytes in either case.

## XML

| Severity | File and line | Input and observed result | Proposed fix |
|---|---|---|---|
| Major | `src/xml.rs:297`, `tests/xml_engine.rs:55` | `<r><a><b><c/></b></a></r>`, keys-only `c`. Parent(90) selects all of `r`. Top selects `a`. Spec §7 caps parents at the top-level member, which issue 07 defines for XML as the child of the root. This can cause inverse output to remove siblings as well. The candidate test expects the current behavior. | Clamp non-root targets at depth one, retain depth zero for a root match, and update the seam example and regression expectation. |
| Major | `src/xml.rs:114` | With declaration `encoding="ISO-8859-1"` and text bytes `C3 A9`, Expat supplies U+00C3 U+00A9. The engine silently matches U+00E9. The same bytes are valid under either interpretation, so UTF-8 validation cannot catch it. | Specify the decoding owner. For raw input, honor the declaration or report an unsupported encoding at the declaration. If issue 09 supplies predecoded bytes, signal that fact so a stale declaration cannot trigger a second decode. |
| Minor | `src/xml.rs:126` | `<?123 hi?><r/>` and `<?XML hello?><r/>` both succeed. The PI target must be an XML name and case variants of xml are reserved. | Validate the target before skipping PI content. |
| Minor | `src/xml.rs:118` | `<?xml version="1.0" extra="yes"?><a/>` succeeds. The engine reads the version and silently accepts the unexpected pseudo-attribute. | Check declaration grammar, including field order and permitted values. |
| Minor | `src/xml.rs:258` | An XML 1.1 document with literal U+0080 inside `<x>` succeeds. XML 1.1 restricts this character to a character reference. | Apply version-specific literal-character validation, or explicitly support only XML 1.0 and diagnose version 1.1. |

**DTD rule.** Treat a well-delimited DOCTYPE, including its internal subset, as opaque. Match predefined entities and numeric references. Report an unsupported named entity at its reference, retaining earlier complete elements. Avoid external resource loading. Full DTD validation, default attributes and custom entity expansion can be excluded for this tool if the supported subset is explicit. An unused internal declaration allowed selection of the root. A declared custom entity used in text gave an error at the reference. This rule also means key-only queries can encounter an unsupported value. Comments, PIs and DTD bytes inside a selected enclosing source range should follow normal byte-range semantics.

**Memory and panic paths.** Element closure uses a vector, with no recursive traversal. The closing-tag pop assumes quick-xml rejects unmatched end tags. Attribute span arithmetic at lines 172–199 depends on borrowed subslices of the same input and quote-delimited values. CDATA slicing depends on event delimiters. Keep the borrowed-reader assumption explicit when changing dependency features. One million open elements closed successfully. The reused set of attribute names retains capacity for the widest tag, even on a no-match document of depth one. Temporary decoded text scales with the largest normalized value. Amend the seam's memory claim to include these terms or change the algorithm. Neither engine builds a DOM.

## Checks performed

I built an external temporary copy offline and called the public engines directly. Every custom call ran `Selection::check`. All 13 existing direct integration tests passed. The two ignored release benchmarks passed separately, with one job at a time.

- **TOML differential.** Python tomllib supplied the logical key set and scalar values for the candidate's real Cargo.toml, the dizzy3 project's real pyproject.toml and a CRLF fixture with dotted and quoted keys, comments on a header and key, split sections, an array-of-tables entry, nested inline tables and arrays, both multiline string forms and a date. Keys agreed across all three. Value multisets agreed except for the multiline newline convention above. A TOML object model collapses repeated header segments, so the key-set comparison does not establish their multiplicity. Direct source-slice checks covered manifest pairs, array items, attached comments, and Own, Parent(1), Parent(2), oversized Parent and Top. For example, the manifest matches returned exactly `name = "sect-cli"` and `"skoolkit==10.1"`.
- **XML differential.** Python Expat reported all 426 keys and 268 values in the real Commons IO 2.21.0 POM in engine order. I independently computed enclosing byte intervals from Expat start/end positions and compared Own selections for all 339 distinct key/value equality queries. All member slices agreed. The one-line SVG fixture included a UTF-8 BOM, declaration, internal subset, PI, namespace prefix, both attribute quote styles, numeric and named references, self-closing tags, mixed text before and after a child, comment and CDATA. All six key and seven value callbacks agreed. Direct checks preserved the CDATA whitespace, selected the enclosing element for tail text and kept separators outside member spans. Valid XML at depths 10,000 and 1,000,000 returned exactly the innermost element for a values-only match. Ancestor checks covered Own, Parent(1), Parent(2), oversized Parent and Top.
- **Damage.** I tried every prefix including empty and complete, then flipped the low bit at every individual byte of a short nested sample for each engine. All 31 TOML and 37 XML selections passed the invariants. The candidate's generated-damage tests also passed. Range invariants alone cannot detect an omitted member, an incorrect ancestor, or a token decoded to the wrong text.

## Speed and proposed gains

| Engine | Input | Author median | Review runs, MB/s | Review median |
|---|---:|---:|---|---:|
| TOML | 44,138,906 bytes | 252.3 MB/s | 238.7, 243.8, 249.3 | 243.8 MB/s |
| XML | 209,999,960 bytes | 357.1 MB/s | 359.0, 359.4, 364.5 | 359.4 MB/s |

Both fixtures use Own scope, both matcher channels and one rare hit. These are elapsed throughput measurements. The following cost attribution is from the code paths and fixture contents, without a sampled CPU profile.

- TOML performs UTF-8 validation, lexing, leaf-event parsing and scalar validation on the single-pass fixture. Grouped queries can parse every scalar three times at lines 29, 620 and 642. On validated input, make the two replays walk header and section boundaries with the lexer, preserving multiline strings, comment ownership and the first pass's completion boundary. For groups without array-entry identity, one replay should suffice. Measure Top on split sections separately before changing the fast path.
- XML repeatedly reads tags, validates names and processes many short ASCII text runs. Lines 228–250 scan for character validity, forbidden text, UTF-8, normalization and references. The fixture has no attributes and no escaped text. A validated, unchanged text run could borrow the reader's string through matching and skip normalization/unescape work when their trigger bytes are absent. Measure ASCII and reference-heavy inputs separately. The widest-tag hash set is relevant for attribute-heavy SVG, outside this POM-style benchmark.

## Decisions for issue 09

Specify that a discontiguous TOML logical group produces one member range per physical piece. With the present seam, `-c` counts those ranges. Define the XML root exception for Parent and the caller's encoding state. Agree on multiline TOML newline handling and whether XML whitespace-only runs participate in empty-pattern matches. Preserve lexical hit spans for coloring even when decoded matching changes length. These decisions can be tested at the engine seam before adding CLI fixtures.
