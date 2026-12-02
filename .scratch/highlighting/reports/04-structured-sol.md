# Issue 04 structured highlighting

Commit a93a5cd adds streaming scanners for JSON, JSON Lines, YAML, TOML and XML. It replaces the existing Structured family stub. There are no changes to the registry API, highlighter trait, renderer, sink or producers, and there are no new dependencies. Conversion uses the output-format writer from issue 01 for JSON, YAML and TOML.

The selection engines expose hit ranges, not a complete token stream. The scanners use byte offsets and keep only the state necessary for later lines. The JSON scanner tracks container marks outside strings across skipped bytes. The JSON Lines scanner does not need context between records. YAML tracks block indentation, flow collections and quote state. TOML tracks collections and multiline strings. XML tracks comments, CDATA, tag attributes and declarations.

The tests compare 2,373 key and value hits from valid structured conformance inputs against scanner spans. The golden tests and randomized strip test pass. The CLI tests check real structured selection and lines filtered from within multiline values. They also check that the output format controls conversion highlighting when --syntax names a different input syntax.

## Checks

- cargo test -j 4 -- --test-threads=4 passed 375 tests with 6 pre-existing ignores, including both Python PTY tests.
- cargo clippy -j 4 --all-targets -- -D warnings passed.
- cargo fmt --check and rustfmt --edition 2024 --check src/highlight/registry/structured.rs passed.
- The focused hostile-input test increased each input size 8x. The observed ratios were JSON 8.39x print / 8.17x skip, JSON Lines 8.41x print (skip is a no-op), YAML 8.40x / 8.13x, TOML 8.29x / 7.90x, and XML 7.96x / 8.92x.

## Performance

Release CLI, existing 250 MB synthetic fixtures from scripts/make-structured-inputs.py, output to /dev/null. Rates count source bytes, without ANSI bytes.

- All lines printed with -f text --syntax FORMAT --begin . --highlight always --theme sect-dark --color-depth 24. Five measured runs per format after a warm-up. Medians were JSON 340.4 MB/s, JSON Lines 300.5 MB/s, YAML 243.5 MB/s, TOML 267.1 MB/s, and XML 273.0 MB/s. This isolates the scanner and writer from selection-engine and per-line filter costs.
- Sparse M2 JSON with -f json needle records.json. Nine paired runs after warm-up, alternate order. The baseline --highlight never --color always ran at 912.6 MB/s. --highlight always ran at 748.1 MB/s and kept 81.97% of baseline throughput. The margin is small, so repeat this gate after integration.

## Choices

TOML dates and times use Time. XML text and CDATA content use String. YAML anchors, aliases and tag properties use Tag. YAML number and literal styles follow YAML 1.2 core spellings. If a plain YAML scalar starts with an apparent number or literal and continues on later lines, the line-only scanner cannot change the style it already emitted for the first line. Inputs that do not parse still get best-effort highlighting. No product decision or change to a shared producer was necessary.

Logs: /private/tmp/sect-hl04-test.log, /private/tmp/sect-hl04-focused.log, /private/tmp/sect-hl04-final-bench.log.
