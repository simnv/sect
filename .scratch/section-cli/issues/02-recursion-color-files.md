# 02: Recursion, globs, file list, color

Status: needs-triage
Milestone: M1
Blocked by: 01
Owner: agy neon high

## Goal

Add the file-walk and terminal decoration parts of spec section 5 to the selected text-mode core.

## Scope

- `-r, --recursive`: walk directory operands with the `ignore` crate. Obey `.gitignore`, skip hidden files, process files in sorted path order, skip binary files (a NUL byte in the first 8 KiB and no UTF-16 byte-order mark). With `-r` and no operand, walk the current directory.
- `-g, --glob GLOB`, repeatable, `!GLOB` excludes.
- `-l, --files-with-matches`: print only the names of files with a selection, one per line. Stop reading a file at its first selection.
- `--color auto|always|never` and `NO_COLOR`: matched text bold red, file headers bold. Color only when stdout is a terminal or with `always`. Must work in Windows Terminal and in the old Windows console (enable virtual terminal processing or use a crate such as `anstream`). The color code must stay off the plain byte path: piped output keeps its speed.
- A directory operand without `-r` is an error for that operand (`sect: DIR: is a directory`), exit code 2, other operands are processed.

## Constraints

- Do not change the text engine behavior. All existing conformance cases stay green.
- Add conformance or integration tests for each item, with a temporary directory tree for `-r`, `-g`, `.gitignore`, binary skip and sort order.
- Single thread. Parallel file processing is a later performance decision.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; the work is committed on the worktree branch; the report lists the commit id, new tests, and each unclear point of the spec.

## Comments
