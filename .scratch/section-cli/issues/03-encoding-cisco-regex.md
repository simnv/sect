# 03: Encoding and the Cisco regex dialect

Status: needs-triage
Milestone: M1
Blocked by: 01
Owner: Codex sol high fast

## Goal

Add spec section 5.1 (encoding) and the `--cisco` option of spec section 3 to the selected text-mode core.

## Scope

- Encoding detection at the start of each input: UTF-16 LE and BE byte-order marks select decoding with `encoding_rs`, and the output is UTF-8. A UTF-8 byte-order mark is skipped for matching and is not printed. All other input stays on the byte path with no decoding and no copy.
- `--encoding NAME` overrides the detection. NAME is `auto` or a label of the WHATWG Encoding Standard, resolved with `encoding_rs::Encoding::for_label` (iconv-style names such as `cp1251`, `koi8-r`, `cp866`, `latin1`, `shift_jis`, `gbk`). An unknown name is a usage error that lists the supported names; `--encoding list` prints them. Decoded input gives UTF-8 output; invalid sequences become U+FFFD. No guess of legacy encodings without the option. See spec 5.1. An incomplete UTF-16 unit at the end of the input is an error message on stderr and exit code 2, after the output of the valid part.
- `--output-encoding NAME|same` as spec 5.1. `encoding_rs` has no UTF-16 encoder: write a small one (with a byte-order mark at the start of the output). Use the encoder API without replacement and write `?` for a character that cannot be mapped. The encoder sits between the sink and stdout, so headers, counts and line numbers are encoded too; when the option is absent there is no encoder in the write path.
- The decode path must stream (constant memory), and must not slow down the byte path.
- `--cisco`: translate each pattern before compilation. An unescaped `_` outside a character class becomes `(?:^|$|[ ,{}()])`. `\_` becomes a literal underscore. `_` inside `[...]` stays a literal underscore. `--cisco` with `-F` is a usage error. The translation applies to section patterns and to the line-filter patterns.
- Windows: the binary must build and pass the tests with the MSVC target. No Windows machine and no CI are available now (the repository is private and local). As a replacement, run `rustup target add x86_64-pc-windows-msvc` (or `x86_64-pc-windows-gnu`), then `cargo check --target` with that target, and report the result.

## Constraints

- Do not change the text engine behavior. All existing conformance cases stay green.
- Tests: `--output-encoding` to `cp1251`, `utf-16le` and `same` (round trip of a `cp1251` file is byte-equal), an unmappable character; `windows-1251`, `koi8-r` and `shift_jis` input with a non-ASCII pattern, an unknown name, `--encoding list`; UTF-16 LE and BE input with and without CRLF, UTF-8 mark, `--encoding` override, odd byte count, and `--cisco` cases from Cisco documentation (`_65001_`, `^_`, `\_`, `[_a]`).

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; the Windows target check result is in the report; the work is committed on the worktree branch; the report lists the commit id, new tests, and each unclear point of the spec.

## Comments
