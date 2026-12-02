# sect

`sect` (also installed as `section`) prints the parts of a text or structured document that match a pattern, together with everything that belongs below them, as the Cisco IOS `| section` filter does.

## Text mode

**Text mode**:
The mode for indented text, where the structure comes only from indentation.
_Avoid_: plain mode, line mode

**Indentation**:
The display width of the spaces and tabs at the start of a line; a tab advances to the next multiple of the tab width. A blank line has no indentation.
_Avoid_: depth, level

**Blank line**:
A line that is empty or holds only spaces and tabs. It never matches a section pattern and is never a header.

**Section**:
A header line and all lines after it up to the next non-blank line with the same or less indentation. Blank lines at its end are not part of it.
_Avoid_: block, stanza, context

**Header**:
The first line of a section: the line that the section belongs to.
_Avoid_: section line, title

**Parent**:
The nearest earlier non-blank line with less indentation than a given line.
_Avoid_: owner, enclosing line

**Ancestor**:
A parent, or the parent of an ancestor. The ancestor at level N is N parent steps up; level 1 is the parent.
_Avoid_: grandparent (for level 2)

**Top**:
The last ancestor of a line: the one that has no parent itself.
_Avoid_: root, top-level line

**Cisco word**:
The `_` delimiter of Cisco patterns, which matches a word boundary such as a space, a comma, a brace or the start or end of the line.
_Avoid_: underscore token

## Selection

**Section pattern**:
A pattern that selects sections (text mode) or members (structured mode).
_Avoid_: search pattern, query

**Scope**:
What a match selects: its own section or member, the one of its ancestor at level N (parent scope), or the one of its top (top scope).
_Avoid_: mode, depth

**Selection**:
The union of all sections or members that the section patterns select in one input; each byte of it is printed at most one time.
_Avoid_: result, matches

**Inverted output**:
The input without the selection.
_Avoid_: negative match, exclusion

**Range**:
The lines from the first line that matches the begin pattern to the first line after it that matches the until pattern. Lines outside the range do not exist for the later stages.
_Avoid_: window, region

**Line filter**:
An include or exclude pattern that removes printed lines after the selection; it never changes what is selected.
_Avoid_: grep filter, post-filter

**Stage**:
One of the fixed steps of a run, in this order: range, section, line filter, count.
_Avoid_: pipe, step

**Count**:
The number of selected sections or members that are not inside another selected one; with inverted output, the number of printed lines.
_Avoid_: total, hit count

## Structured mode

**Structured mode**:
The mode for JSON, JSON Lines, YAML, TOML and XML, where the structure comes from the format grammar.

**Structured format**:
One of JSON, JSON Lines, YAML, TOML and XML.
_Avoid_: data format, typed format

**Format detection**:
The choice of the format of an input: the explicit format, then the file extension, then a sniff. All other input is text.
_Avoid_: autodetect, guessing

**Sniff**:
The check of the first 16 KiB of an input for strong evidence of a structured format.
_Avoid_: probe, heuristic

**Document**:
One complete value of a structured format: a JSON value, a YAML document, a TOML file or an XML root element.
_Avoid_: file, tree

**Document root**:
The outermost value of a document. It is not a container: parent and top scope stop at its children.
_Avoid_: top (that word is for the top-level member)

**Stream**:
A sequence of documents in one input: YAML documents between `---` marks, or JSON Lines records.
_Avoid_: multi-document, batch

**Record**:
One line of JSON Lines input, which holds one document.
_Avoid_: row, entry, line object

**Whole record**:
The complete record that holds a selection, printed in place of the selected members.
_Avoid_: full line, entire object

**Key**:
The name of a member: an object key, a mapping key, a TOML key, or an XML element or attribute name.
_Avoid_: field name, tag

**Scalar value**:
A value that is not a container: a string, number, boolean, null, date or XML text, tested as decoded text.
_Avoid_: leaf, primitive

**Member**:
A key with its complete value, an array item, or an XML element: the unit that a match selects in structured mode.
_Avoid_: node, field, entry, element (except for XML)

**Container**:
A member whose value holds other members: an object, mapping, array, table or XML element with children.
_Avoid_: parent node, collection

**Top-level member**:
A member that is a direct child of the document root.
_Avoid_: root member, top key

**Hit**:
The source text of a key or scalar value that matched a section pattern; it is the part that gets color.
_Avoid_: match span, highlight

**Prefilter**:
A fast check that skips a document or record when it can prove that nothing in it can match. It never changes the result for valid input.
_Avoid_: quick scan, pre-check

**Strict mode**:
The mode in which every document and record is checked for syntax errors, also when the prefilter could skip it.
_Avoid_: validate mode, pedantic mode

## Output

**Byte-exact output**:
The default output: the original bytes of the selection, with indentation, comments and line endings unchanged.
_Avoid_: raw output, original output

**Conversion**:
The output of each selected document as a new document in JSON, YAML or TOML.
_Avoid_: re-format, transcoding, export

**Pruned copy**:
A converted document that keeps the selected members at their original paths and omits all unselected siblings.
_Avoid_: subset, extract, projection

**Input encoding**:
The character encoding of an input: from the byte-order mark, the explicit encoding name, or the XML declaration; UTF-8 if none.
_Avoid_: charset, codepage

**Output encoding**:
The character encoding of the printed bytes; "same" means the input encoding of each input.
_Avoid_: target charset

## Highlighting

**Highlighting**:
The colors that show the syntax of the printed text. It adds color only; the text stays the same. It is not the color of a hit.
_Avoid_: syntax coloring, pretty-print, rendering

**Syntax**:
The language that highlighting uses for an input, for example `ios`, `junos`, `markdown`, `text` or `yaml`. It never changes what is selected.
_Avoid_: language mode, lexer, grammar

**Syntax family**:
A group of syntaxes with the same structure, for example the IOS-like family (`ios`, `iosxe`, `nxos`, `iosxr`, `eos`).
_Avoid_: vendor, platform

**Variant**:
One syntax inside a syntax family; it differs from the others only in its keywords and markers.
_Avoid_: dialect, flavor

**Token class**:
The kind of a piece of text for highlighting, for example comment, interface, address or secret. A theme gives each token class one style.
_Avoid_: scope, token type, category

**Theme**:
A named set of styles for the token classes, the hit, the file header and the line number. Some themes have a dark and a light variant.
_Avoid_: color scheme, palette

**Hit style**:
The style of a hit. It is different from every token class style, and on a hit it replaces the syntax style.
_Avoid_: match color, highlight color

**Color depth**:
The number of colors that the terminal can show: 24-bit, 256 or 16. Theme colors change to the nearest color that the terminal can show.
_Avoid_: color mode, palette size
