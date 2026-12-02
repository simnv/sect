# 01: Highlighting core and sink seam

Status: ready-for-agent
Blocked by: none

## Goal

The seam that every syntax plugs into, wired through the CLI and the sink, with the plain-text highlighter as a stub (only `log-*` words) so that the path works end to end.

## Scope

- `src/highlight/` module: the class enum (spec 6), a highlighter trait with two calls: one for a printed line (gives sorted, non-overlapping class spans within the line) and one for bytes that are not printed (advances the state only). A registry: syntax names, aliases, family, constructor (spec 5.1).
- Detection framework (spec 5.2): extension step and a scoring step that each family registers markers into. Never waits for more input.
- Renderers: an escape renderer (theme style per class, hit style over syntax, reset before each line ending; spec 3 and 4) and a tag renderer for golden tests (spec 12).
- A placeholder theme (`sect-dark` values may be rough; issue 02 makes the real themes) and depth 24 only (issue 02 adds the mapping).
- CLI: `--highlight auto|always|never`, `--syntax NAME`, `--list-syntaxes`; the rules of spec 2. `--theme`, `--list-themes`, `--color-depth` are parsed here and wired by issue 02.
- Sink: highlighted lines, headers and line numbers in theme styles; a call to pass non-printed bytes (spec 8). Text mode passes them. Structured mode passes them (issue 04 uses them).
- The strip property test harness (spec 3) and the golden test harness (spec 12) that later issues reuse.
- Update the product spec sections 5 and 8 (spec 10).

## Done when

- `sect --highlight always x file` prints the plain-text stub colors; `--highlight never` gives the 0.1 output; the pipe rules of spec 2 have CLI tests.
- The 0.1 gates do not change with highlighting off (`scripts/` benchmark).
- `cargo test`, clippy, fmt are clean on all three OS.
