# Changelog

All notable changes to this project will be documented in this file.

## 0.2.1 (2026-12-03)

- Detect YAML from pipes without a `---` mark when the input has enough block structure. This includes `kubectl get -o yaml` output.
- Accept leading comments before a YAML document mark and leading XML comments or processing instructions before an XML root tag.
- Detect YAML and TOML syntax in text mode. Markdown detection no longer uses list marks alone.
- Keep plain-text colors for command tables such as `kubectl describe` output. Plain text colors `True` and `False` as states.

## 0.2.0 (2026-12-02)

Syntax highlighting. Output to a terminal shows the syntax of the printed text in color. The printed bytes do not change.

- Highlighting for network device configurations (IOS-like: `ios`, `iosxe`, `nxos`, `iosxr`, `eos`; VRP-like: `vrp`, `comware`; `junos`, `routeros`, `fortios`, `sros`), Markdown, plain text and logs, and JSON, JSON Lines, YAML, TOML, and XML. Converted output (`-o`) gets the colors of its output format.
- `--highlight auto|always|never`: on by default when stdout is a terminal and color is on. `--highlight always` also colors a pipe (for example `| less -R`). `--color never` always wins, and `-c` and `-l` output has no syntax colors.
- Syntax detection from the structured format, the `.md` and `.markdown` extensions, or a score over the first 64 KiB. `--syntax NAME` sets the syntax; `--list-syntaxes` prints the names, families and aliases.
- Built-in themes `sect`, `solarized`, `gruvbox` (each with a dark and a light variant), `nord`, and `dracula`, with `--theme`, `SECT_THEME`, and `--list-themes`. A family name selects the light variant when `COLORFGBG` names a light background. `sect` never queries the terminal.
- 24-bit, 256 and 16 colors from `COLORTERM`, `WT_SESSION` and `TERM`, or `--color-depth 24|256|16`.
- Hits keep their own style, which replaces the syntax style. A section that starts inside a banner, a code fence, a multi-line string or a comment gets the colors of that context.
- `sect` does not style escape sequences in the input. They stay byte-exact. Output encodings that cannot carry escape sequences as plain bytes (UTF-16, ISO-2022-JP) have no color.
- When highlighting is off, `sect` does not run the highlighting code, and the speed is the same as in 0.1.0.

Security fixes from the review of 0.1.0:

- File names in `==> FILE <==` headers, `FILE:COUNT` lines and `-l` lists, and all messages on stderr, show control characters as escapes (`\x1b`, `\u{9b}`). The selected content stays byte-exact; the README tells how to read untrusted input on a terminal.
- `-r` opens each file without following a symbolic link and without blocking on a FIFO or other special file, and reads it only if the opened handle is a regular file.
- An XML declaration that names a WHATWG replacement encoding (for example `iso-2022-kr`) is an unknown encoding.
- YAML: each alias copy is charged to the byte budget before the copy, and a copy past the budget is an error at the alias. `0x` and `0o` integers with more than 1,024 digits are a conversion error. Deep flow keys, many errors in one stream, and many tag handles stay linear in time.
- TOML: deep array-table paths stay linear in time. JSON and TOML output escape C1 control characters, as YAML output does.
- Release workflows: pinned actions and tool downloads, attested release assets (`gh attestation verify`), and publishing tokens in a protected `release` environment.

## 0.1.0 (2026-12-02)

Initial release of `sect` (also installed as `section`).

- Indentation-based section filtering like Cisco IOS `| section`, including `-p`/`--parent[=N]`, `-t`/`--top`, `-v`/`--invert`, `-c`/`--count`, `-n`/`--line-number`, `--tab-width`, and `--line-buffered`.
- Regex matching with `-e`/`--regexp`, `-i`/`--ignore-case`, `-F`/`--fixed-strings`, and `--cisco` boundary syntax.
- Pipeline range and line filters: `--begin`, `--until`, `--include`, `--exclude`.
- Automatic format detection (`-f auto`) and byte-exact structured section filtering for JSON, JSON Lines, YAML, TOML, and XML, with `-k`/`--key`, `-V`/`--value`, and `--strict`.
- `-w`/`--whole` for JSON Lines: print, invert, count or convert complete records that hold a selection. Blank lines are not records; with `-f auto`, one JSON value on one line is one record, and an empty input has no record.
- Pruned structured conversion via `-o json|yaml|toml`, with `--pretty` and `--compact` for JSON output.
- Recursive directory search (`-r`/`--recursive`, `-g`/`--glob`, `-l`/`--files-with-matches`, `--no-filename`), terminal color (`--color`, `NO_COLOR`), and WHATWG input/output encodings (`--encoding`, `--output-encoding`).
