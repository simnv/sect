# Changelog

All notable changes to this project will be documented in this file.

## 0.1.0 (2026-12-02)

Initial release of `sect` (also installed as `section`).

- Indentation-based section filtering like Cisco IOS `| section`, including `-p`/`--parent[=N]`, `-t`/`--top`, `-v`/`--invert`, `-c`/`--count`, `-n`/`--line-number`, `--tab-width`, and `--line-buffered`.
- Regex matching with `-e`/`--regexp`, `-i`/`--ignore-case`, `-F`/`--fixed-strings`, and `--cisco` boundary syntax.
- Pipeline range and line filters: `--begin`, `--until`, `--include`, `--exclude`.
- Automatic format detection (`-f auto`) and byte-exact structured section filtering for JSON, JSON Lines, YAML, TOML, and XML, with `-k`/`--key`, `-V`/`--value`, and `--strict`.
- `-w`/`--whole` for JSON Lines: print, invert, count or convert complete records that hold a selection. Blank lines are not records; with `-f auto`, one JSON value on one line is one record, and an empty input has no record.
- Pruned structured conversion via `-o json|yaml|toml`, with `--pretty` and `--compact` for JSON output.
- Recursive directory search (`-r`/`--recursive`, `-g`/`--glob`, `-l`/`--files-with-matches`, `--no-filename`), terminal color (`--color`, `NO_COLOR`), and WHATWG input/output encodings (`--encoding`, `--output-encoding`).
