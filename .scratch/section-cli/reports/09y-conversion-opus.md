# Report: YAML conversion reader on the engine (worktree i06-yaml-opus)

## Result

- `-o` with YAML input reads the YAML engine's events. There is no second parser: `libyaml-safer` is removed from `Cargo.toml` (main's new YAML emitter does not use it; nothing in `src` uses it).
- Files: `src/yaml.rs` (event interface), `src/yaml/scalar.rs` (no final LF rule), `src/convert/yaml.rs` (the reader, rewritten), one line in `src/convert.rs` (YAML conversion errors are located: `map_err(Error::from)`), `tests/yaml_convert.rs` (new), `tests/yaml_random.rs` (oracle note for the no-final-LF rule).

## Design

- **Engine events** (`yaml::events`, trait `Events`): document start and end (with "ended by a marker"), `%TAG`, member open and close (the members of `select`), collection start and end, scalar (a handle that decodes the text on request, the same text the matcher gets), empty node, alias. The parser is generic over the sink; `select` uses a sink with no code, so its speed does not change (A/B against `63645563`, same machine state: Kubernetes stream 237 → 236 MB/s median of 5, one-line JSON 126 → 128 MB/s).
- **Kept nodes**: a node is in the output if its innermost member is kept (`Keep::at` of the member start); a root collection only with `-v`; a root scalar at its own position. Containers on the path are made only when a child gives output. Omitted nodes are not built and their text is not decoded.
- **Anchors**: pass 1 (only if the input has a `*`) records the anchored spans and the aliases, and marks the anchored nodes that an alias in the output (or an alias key) needs, transitively. Pass 2 records only those nodes. Anchors are bound at their node event, so `a: &x [ &x inner ]` binds `x` to `inner`. An alias copies the recorded value within a limit (1 000 000 nodes or 64 MiB of text for each document): a "billion laughs" input fails in milliseconds with a located error. An alias inside its own anchored node is an error. Merge keys stay keys.
- **Keys**: a scalar key is decoded only when its entry has output. A collection key (or an alias to a collection) is an error only when its entry is in the output, also when the selection is inside the key; the error is located at the key.
- **Documents**: a document is given only at its end. With a syntax error, the document that the error ends gives nothing; earlier complete documents are given (the `Stream` interface of main is kept, as is `restart`). Anchors are released at each document end.
- **Types**: YAML 1.2 core schema. `-0` keeps its sign. A core tag that does not fit its node (`!!int abc`, `!!bool yes`, `!!seq x`, `!!str [a]`) is a located error. `!!float 1` is `1.0`. A tag outside the core schema is dropped and the value is a string; `!` gives a string. `%TAG` prefixes are applied.
- **Engine rule** (spec 7): a block scalar whose last line has no line break has no final LF in its text (the oracle adds it back before the comparison with `saphyr-parser`, which keeps the 1.1 behavior).

## Checks

- `cargo test`: 310 passed, 6 ignored. New: 6 unit tests in `src/convert/yaml.rs` (both reviews' reproducers, aliases and tags, alias limit, `-v`, deep omitted nesting, the whole suite in process with "each converted string is a text that the pattern sees", 4 000 damaged inputs) and 5 CLI tests in `tests/yaml_convert.rs` (all reproducers of both reviews, the suite and damaged inputs through the binary).
- `cargo clippy --all-targets -- -D warnings`, the same for `--target x86_64-pc-windows-msvc`, and `cargo fmt --check`: clean.
- YAML test suite through the release binary, `--strict -o json '.*'`: 94 of 94 invalid give exit 2; of 308 valid, 278 convert, 15 are empty documents (exit 1), 15 give the collection key error (complex keys in the output). With `-v zzzz`: 280, 13, 15. With `-o yaml '.*'` one more: 2JQS has two empty keys, which the YAML writer rejects as a duplicate key. No abort. Damaged inputs: 100 000 in process and 2 000 through the binary, no crash.
- Memory (peak RSS, release): review fixture (800 kB, select `wanted`): 4.01 MB with `-o json`, 3.95 MB without (the review measured 17.5 MB). 50 MB records file: small selection 53.2 MB (1.06 times the input, 53.0 MB without `-o`); `-o json -v zzneedle` 301 MB (6.0 times; the review measured 19.5 times).

## Not fixed

- `-v` on a whole document: 6 times the input, not 3. The output of `-v` is the whole document, and the shared tree (`convert::Value`, `Fields = Vec<(String, Value)>`) owns each key and has 32 to 56 bytes for each node. A lower bound needs borrowed keys in `Fields` or streaming serialization, in the shared conversion code (`src/convert.rs`, `serialize`), not in the YAML reader.
- An empty root node with only a tag or anchor (`--- !!str`) gives no document: it has no member range, so no pattern can select it (spec 7: an empty document is not tested).
- Items of the reviews in shared code (file headers, TOML second document, number spelling, sniff and marker rules, the prefilter, `-v` blanks after `- `) are for other tasks; the ones on main pass their tests.
