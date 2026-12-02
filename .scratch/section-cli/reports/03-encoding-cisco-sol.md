# Issue 03

Commit `5c8cfb33f26e5253498d3b94a2dca3fde96bbabf` on `i03-sol`. The worktree is clean.

## Verification

- `cargo test -j 1 -- --test-threads=2` passed 83 tests. That includes 36 library tests, 34 CLI tests, one harness for 145 conformance cases, seven JSON tests, three JSON model tests, and two text model tests. The manual JSON benchmark and one documentation example were ignored.
- `cargo clippy -j 1 --all-targets -- -D warnings` and `cargo fmt --check` passed.
- `rustup target add x86_64-pc-windows-msvc` and `cargo check -j 1 --target x86_64-pc-windows-msvc --all-targets` passed. Windows test execution remains unverified.
- Sandboxed macOS linking emitted an xcrun cache-permission warning. The test and release builds both succeeded.
- The UTF-16LE decoder used 3.45 MiB peak RSS on both 20 MB and 500 MB ASCII-derived UTF-16LE streams. Python reported the child process's RSS after the sandbox denied `time -l` access to `kern.clockrate`.

## Byte-path throughput

I ran `scripts/bench.sh` before and after against the same 250 MB fixture. The baseline was `650e2d9`. Both runs used AC power with macOS low power mode enabled. These are the paired medians from nine interleaved timing rounds after two warm-ups. Output went to `/dev/null` except for the explicit stdout-pipe measurement.

| Case | Before GB/s | After GB/s |
| --- | ---: | ---: |
| `^router bgp` | 4.91 | 4.93 |
| `router bgp` | 5.33 | 5.40 |
| `^interface` | 1.06 | 1.06 |
| `-v ^interface` | 1.11 | 1.11 |
| `-p activate` | 4.25 | 4.23 |
| `--include remote-as` | 5.97 | 5.97 |
| `^router bgp` with stdin from `cat` | 2.38 | 2.79 |
| `^router bgp` with stdout piped to `wc -c` | 4.56 | 4.58 |

The one-shot `bench.sh` measured 556 to 562 MB/s on the first anchored launch, 4,424 to 5,483 MB/s unanchored, and 871 to 2,072 MB/s through piped stdin. The paired medians control for launch and scheduling variation.

## Coverage and choices

- Added 11 CLI tests for BOM detection and CRLF, override and invalid sequences, named legacy input, discovery and usage errors, odd UTF-16, output and fallback, cp1251 round trip, encoded metadata, mixed encodings, stateful output, and repeated stdin.
- Added six Cisco cases for AS boundaries, anchors and escapes, character classes, line filters, fixed-string conflict, free spacing, and escape parity. Updated the obsolete unsupported Cisco case and changed the raw invalid-UTF-8 fixture's initial bytes so it exercises the byte path. The directory-as-stdin fixture is Unix-only. The missing-file test checks the label and error formatting across OS message wording.
- A forced encoding consumes a leading BOM only when it matches the forced encoding. Explicit UTF-8 keeps the byte path, so invalid bytes pass through unless output encoding was requested.
- For `same` with mixed operands, a file's encoding takes effect at its first output. Headers and separators use the following file's encoding. A new UTF-16 segment starts with a BOM. Empty selections create no segment.
- `--encoding list` works like help and prints canonical names with common aliases. WHATWG replacement output uses UTF-8 because that encoding only has a decoder.
- An odd trailing UTF-16 byte is an input error when reading reaches EOF. The complete prefix, including a final line without LF, is processed first. A full but malformed code unit decodes with replacement. An early `--until` still ends the selection without draining input.
- Cisco boundaries keep a literal space under `(?x)`. Capture names, class members, and escapes retain Rust regex syntax.
