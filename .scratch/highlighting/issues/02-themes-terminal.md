# 02: Themes, color depth, light/dark detection

Status: ready-for-agent
Blocked by: 01

## Scope

- The eight themes of spec 9.1, with values from the published palettes, mapped to all classes of spec 6 and to the hit, header and line number styles. The hit style must differ from every class style in each theme (a test checks this).
- `--theme`, `SECT_THEME`, family names picking dark or light, `--list-themes`.
- Depth detection and nearest-color mapping to 256 and 16 colors, `--color-depth` (spec 9.2). Windows: `WT_SESSION`, `anstream` fallback.
- OSC 11 query with the rules of spec 9.3 (`terminal-colorsaurus` allowed). Tests for each case where no query must happen.
- `THIRD-PARTY-NOTICES` entries for the palettes.

## Done when

- A test shows that no query occurs when stdout is not a terminal, when a variant is named, and when `TERM=dumb`.
- A manual check on this Mac (Ghostty or iTerm2 dark and light, Terminal.app) is recorded in the issue comments.
