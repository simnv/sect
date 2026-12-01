# 07: TOML and XML

Status: needs-triage
Milestone: M3
Blocked by: 05
Owner: Codex sol high fast

## Goal

TOML and XML modes with byte-exact output, on the format seam of issue 05.

## Scope: TOML

- Parse with `toml_parser` events and spans. No DOM.
- Members: a `key = value` pair (with a multi-line value), a table (`[a.b]` header and its lines up to the next header), an array-of-tables entry (`[[a]]`), a member of an inline table.
- The regex tests each key segment (`a` and `b` of `a.b`), table header segments, and scalar values.
- A logical table can be split across the file (`[a]`, later `[a.b]`). The member of a matched table header is that header and its own lines, plus the following headers that are its sub-tables (`[a.b]`, `[[a.c]]`) wherever they are. The output keeps input order.
- `-p` on a key selects its table section. `-t` selects the top-level table with all its sub-table sections.
- Comment lines directly above a key or header belong to that member.

## Scope: XML

- Parse with `quick-xml` pull events and byte positions. No DOM.
- The regex tests element names, attribute names, attribute values and text content (trimmed; CDATA content as written). `-k` means element and attribute names, `-V` means attribute values and text.
- A match on a name, an attribute or the direct text of an element selects that element, from its start tag to its end tag. If the element fills complete source lines, print the complete lines; if not, print the element bytes and LF.
- `-p` selects the parent element. `-t` selects the child of the root element that contains the match.
- The XML declaration, comments, processing instructions and the DOCTYPE are never selected by default and are removed by nothing but `-v` rules (they stay in `-v` output).
- Namespaces: the name is tested as written (`ns:name`). No namespace resolution.

## Both

- Detection: extensions `.toml`, `.xml`; sniff for XML only (`<?xml` or a root tag at the start). TOML is never selected by a sniff (it overlaps INI).
- Parse errors as spec section 7.
- `-k`, `-V`, `-p`, `-t`, `-v`, `-c`, `-n`.
- New cases under `tests/cases/toml_*.case` and `tests/cases/xml_*.case` (Cargo.toml and pyproject files, split tables, inline tables, multi-line strings; pom.xml, SVG, one-line XML, CDATA, attributes, self-closing elements, 10 000 nesting levels).
- The property test of issue 05 applies.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; throughput on an XML file of 200 MB or more is in the report; the work is committed on the worktree branch.

## Comments
