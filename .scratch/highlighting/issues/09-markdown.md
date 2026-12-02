# 09: Markdown

Status: ready-for-agent
Blocked by: 01

## Scope

Spec 7.2: highlight the source, never render. Headings (ATX and setext), emphasis, strong, code spans, fenced (backtick and tilde, info string) and indented code, links and images (inline, reference, autolinks), list and quote markers, tables, rules, HTML comments across lines. Fenced code in a known language uses the registry of issue 01 to get that highlighter (with its own state inside the fence); unknown languages get `code`. The fence state is the cross-line context (spec 8): a section that starts inside a fence must be colored as code.

Detection: `.md`/`.markdown` and the Markdown score (spec 5.2).

## Done when

Golden files (README of this repo is a good input; a fence with JSON and one with IOS config), a section that starts inside a fence, 100 MB/s, linear-time tests (many backticks, unclosed fences).
