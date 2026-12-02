# Issue 08 review fixes

The two review reports overlap. The changes below address the agreed rulings in spec section 8 and do not add dependencies.

Worktree `i08-sol` ends at `195a1b406d00277bcb75986acf7d8c46e2cc2fa1`. The review patch is `d4ce708`, and the tested YAML merge resolutions are `c6d2907`. Local main `66a9816`, including YAML integration merge `6381bd5`, is an ancestor. No push or merge into main was made.

| Fable finding | Fix |
|---|---|
| 1. Sparse TOML conversion used GiB of replay state | Stream lexer tokens, build only selected values, retain semantic key identities, and retire each array-of-tables epoch when the next begins. |
| 2. XML lost mixed-content whitespace | Normalize XML line endings, preserve inner spaces across runs, honor inherited `xml:space`, and protect CDATA from trimming. Text-only and empty elements become strings. |
| 3. Converted files produced invalid or silently merged streams | Bypass display headers. JSON is compact and line-delimited in streams. YAML uses document starts and file comments. A second TOML document errors and suggests JSON and YAML. |
| 4. XML byte-exact throughput regression | The converter now calls `read_event_into`. The byte-exact slice reader has one `read_event` call site again. The A/B helper accepts a minimum ratio so this can be checked against a release baseline. |
| 5. Omitted deep values consumed the output depth limit | JSON skips irrelevant collections iteratively, XML replays events without recursive descent, and TOML replays with an explicit stack and a flat table arena. The depth limit applies to projected values. |
| 6. Inconsistent TOML semantic errors | Validate duplicate and conflicting key/table declarations, including inside omitted inline tables. Report the source line and column. |
| 7. TOML output errors lacked a position | Report a key path for unrepresentable values, duplicate keys and invalid roots before writing. |
| 8. YAML 1.1 regarded some numbers as strings | Emit decimal integers and explicit decimal mantissas and signed exponents where needed. Normalize nonfinite spellings for both schemas. |
| 9. Complete serialized output duplicated memory | Stream the serializers directly to the configured sink. Validate representability before writing. Fully retained JSON-to-JSON documents replay validated tokens through serde_json's compact or pretty formatter without constructing a tree. |
| 10. Empty TOML document was one LF | Emit zero bytes and still count it as a document for exit status and single-document enforcement. |
| 11. Malformed auto-detected input fell back to text | Report positions for recognizable malformed JSON and XML. The detected-text usage error names `-f FMT`. Conversion validates records even when there is no hit. |
| 12. Surrogates silently changed data | Validate escape pairs in converted JSON input, including omitted strings. This does not change matching or default output. |
| 13. Legacy output encoding lost characters | Stream escapes in JSON and YAML for characters not representable in the target encoding, leaving representable characters intact. |

Astra's six findings are covered by rows 2, 3, 4, 5 and 8. The plain-string XML mapping and whole-document rejection on syntax errors follow the coordinator's rulings. The revised spec also records table headers, JSON duplicate-name preservation, TOML numeric/date fidelity, and stream exit semantics.

## YAML integration

The local branch merged main's YAML integration and its follow-up reports. Conversion reads events into one sparse, flat graph per document and drops that graph before reading the next document. A scalar with no path to a selection or an anchor is discarded. The output depth limit applies only during construction of retained values. Reusing the flat graph avoids recursive destruction on omitted deep input. Alias bindings are recorded at the opening event so a later nested anchor can shadow them. A bounded reader prevents libyaml's `fill_buf` loop from decoding the entire input into characters in one allocation.

The stream counts input documents before filtering, so one selected record from several still uses stream framing. Output is written only at a complete document boundary. Recovery resumes at the next explicit document marker after an error, and an explicit end also permits the implicit next document accepted by the input engine. Multi-file headers, the second-TOML-document error, legacy encoding, and numeric normalization use the shared conversion path.

## Evidence

- At final HEAD, `cargo test -- --test-threads=2` passed 292 tests with six ignored and no failures. The conformance runner checked 400 cases, 87 in conversion-specific files. Clippy with `--all-targets -- -D warnings`, rustfmt, the whitespace check against main, `cargo check --target x86_64-pc-windows-msvc --all-targets`, and the local release build passed. Windows was checked, not executed. The worktree was clean. The local linker emitted environment-only Xcode cache permission warnings.
- The first red run failed 3 of 8 conversion integration tests and 24 of 77 conversion fixtures. Focused cases and the projection model passed after the fixes.
- Independent checks passed 240 TOML round trips through Python's `tomllib`, numeric YAML output through PyYAML 1.1 and ruamel.yaml 1.2 readers, and 4,500 malformed/truncated JSON, JSON Lines, TOML and XML conversion probes without a panic or invalid emitted JSON.
- The final A/B on Fable's 22,114,652-byte XML fixture versus pre-08 commit `115598b` used 31 timed, reversed-order pairs after four warm-up pairs. Sparse hit wall time was 98.19 → 99.30 ms (0.989× throughput), with user CPU 92.94 → 94.13 ms (0.987×). Strict miss wall time was 93.89 → 95.11 ms (0.987× throughput), with user CPU 88.49 → 89.87 ms (0.985×). Stdout, stderr and exit status matched exactly. The pre-YAML benchmark measured 0.992× and 0.999× wall-time throughput. The large regression is gone on this fixture, but identical throughput across workloads is not established.
- A recreated 221,000,000-byte TOML fixture with 1.5 million array-of-tables entries and one matched value peaked at 214.41 MiB RSS, versus 214.23 MiB for the same byte-exact run and 3,597.69 MiB for the old converter on the identical generated fixture. Fable's original fixture measured 4,319 MiB with the old converter.
- The 250 MB JSON selected-string fixture went from 480.17 MiB to 241.86 MiB RSS. A fully retained 8,000,003-byte JSON array of 4,000,001 small numbers went from 135.09 MiB with tree retention to 10.89 MiB with complete-document replay.
- On the new YAML review's 800,020-byte fixture, RSS went from 17.06 MiB on the original YAML plug-in to 4.44 MiB with conversion and 4.20 MiB byte-exact. A 33,200,020-byte sparse YAML fixture peaked at 163.98 MiB with sparse replay but before the bounded reader. It now peaks at 35.42 MiB converted and 35.12 MiB byte-exact.

## Limits

- The new YAML plug-in review's parser replacement is not part of these review fixes. The inherited `libyaml-safer` reader still aborts with signal 6 in the final release on valid cases `L24T/01` and `WZ62`. The debug binary before the buffer change returned 224 successful outputs, 18 no-output results, 64 errors, and two panics on the 308 bundled valid cases. The errors include second-parser rejections and unrepresentable keys. Also reproduced a value difference: the engine matches a literal NEL in a quoted scalar, while the second parser renders it as a space. Unifying conversion with the native YAML engine's decoded events is needed to close these blockers.
- The universal 3× memory ceiling is not met for all shapes. An 8,000,020-byte JSON document with one removed scalar and 4,000,001 retained small numbers peaked at 135.48 MiB. Streaming the serializer removes the serialized buffer, not the retained tree in this case. A general fix requires streaming partial projection and attention to selection-range and alias storage. Measurements here use process peak RSS, not heap allocation counts.
- The rule about unrepresentable characters in JSON/YAML follows section 8 and does not change byte-exact or TOML output encoding.
