# 04: JSON, JSON Lines, YAML, TOML, XML and converted output

Status: ready-for-agent
Blocked by: 01

## Scope

Spec 7.4, 7.5 and 8. Keys, strings, numbers, literals, comments, tags, anchors, aliases, attributes, punctuation. Use the parser token positions where an engine gives them at low cost, else a lexer that agrees with the parser on the conformance inputs (a test compares both). Context across lines: TOML multi-line strings, YAML block scalars and multi-line flow and quoted scalars, XML comments, CDATA and multi-line attribute values.

`-o` output is highlighted in its output format.

## Done when

Golden files for each format (including sections that start inside a multi-line value), 100 MB/s, the 80% context gate on the M2 JSON benchmark, linear-time tests.
