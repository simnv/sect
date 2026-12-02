# Issue 01 review fixes

The start commit was `0de23dd`. The branch has these changes.

| Finding | Change | Test |
|---|---|---|
| 1 | Move style boundaries to complete UTF-8 characters. Do not change the match or the selection. | `byte_hits_keep_complete_characters_with_output_encoding` checks the default output, named UTF-8, Windows-1252, and `same`. It checks theme and legacy hits. |
| 2 | Disable all color when the output encoding is not ASCII-compatible. Send generated styles directly to stdout for compatible encodings. | `non_ascii_compatible_output_disables_all_color`, `same_output_encoding_uses_the_first_input_for_color_policy`, and the encoding cases in `walk_color`. |
| 3 | Record the setext decision in spec 7.2. The scanner still does not read ahead. | Existing Markdown tests, including the setext cases. |
| 4 | Keep the hit marks of source keys and values through conversion. The output serializer applies the marks to the corresponding output tokens. | `converted_hits_follow_token_identity` checks `-k`, `-V`, repeated text, `-w -o json`, YAML aliases, TOML table keys, and XML attributes and text. `conversion_uses_output_syntax_even_with_explicit_input_syntax` checks the output token classes and the hit style. |
| 5 | Write styles at serializer token boundaries. The converted output no longer uses a line scanner or a line buffer. | `scripts/check-highlight-rss.py` checks the 16 MiB compact JSON string from the review. |
| 6 | Merge the iterator of matches with the syntax spans. Write each range of bytes with the same style in one call. | `scripts/check-highlight-rss.py` checks the 1 MiB line of adjacent hits from the review. |
| 7 | Escape the rejected flag values and the environment value before the diagnostic writer receives them. | `diagnostics_escape_control_characters_in_theme_and_color_options` checks LF, ESC, and a C1 control character. |
| 8 | Write a reset before the separator LF between themed file headers. | `theme_header_separator_has_a_reset` checks a final line without LF and a second file with CRLF. |
| 9 | Check generated sequences and source segments separately. Add ESC and literal SGR bytes to the random input. | `strip_accepts_literal_sgr_in_source`, `strip_random_inputs_for_all_syntaxes`, and `goldens`. |
| 10 | Keep the environment read out of disabled paths, including incompatible `same` output. Do not read `SECT_THEME` when `--theme` supplies the name. | The disabled-path case in `theme_flag_env_and_depth_select_the_styles` and `explicit_theme_does_not_read_sect_theme`. |

The old byte-hit test produced U+FFFD in named UTF-8. Version 0.1 also encoded
styles as UTF-16 code units and changed ANSI ESC to `?` in ISO-2022-JP.
Its UTF-32 label was unsupported. The label is still unsupported.

Findings 4 and 5 required a converter change. The replay records the hit
by source position, not by text. The JSON, YAML, and TOML serializers now
identify each emitted token without a second scan or a copy of the output
line. A YAML alias copy uses the hit of the alias, not a hit of its anchor.
If several XML text runs become one output value, a hit in any run marks
that value.

The CLI and Markdown fence scanners use the same debug check as the tag
renderer. It checks sorted, nonempty, non-overlapping spans within the
line content.

## Verification

`cargo test -j 4 -- --test-threads=4` passed on macOS arm64 in a debug build.
The total was 443 passed and 8 ignored, with no failures. The PTY tests ran.
`cargo clippy -j 4 --all-targets -- -D warnings`, `cargo fmt --check`, and
`python3 scripts/generate-third-party-notices.py --check` passed.
An independent CLI check passed 156 strip comparisons across all 39
canonical encoding names. It used named and `same` output with theme
and legacy color.

## Performance

The release measurements use decimal MB/s and send stdout to `/dev/null`.
Each result is the median of nine timed runs after one warm-up run. The
binary order alternates. The 0.1 reference is the `v0.1.0` tag.
That release does not have the `--highlight` flag.

| Workload | 0.1 | Start | Final |
|---|---:|---:|---:|
| M1 sparse literal, highlighting off | 9,209.8 | 9,236.2 | 9,214.7 |
| M1 sparse anchored, highlighting off | 8,300.2 | 8,666.4 | 8,564.2 |
| M2 JSON, highlighting off | 686.5 | 697.1 | 706.4 |
| M1 sparse text, highlighting on | — | 634.4 | 625.3 |
| M2 JSON, highlighting on | — | 559.4 | 561.0 |
| Dense plain text, highlighting on | — | 134.9 | 126.2 |
| Dense JSON, highlighting on | — | 216.3 | 212.9 |

M1 uses the 990 MB `cisco_1gb.cfg` fixture from
`scripts/make-gate-inputs.py`, with `router bgp 65042` and
`^router bgp 65042$`. M2 uses the 250 MB `records.json` fixture from
`scripts/make-structured-inputs.py`, with `-f json needle`.
The M1 themed run sets `--syntax ios`. The dense text run repeats
`INFO port=Gi0/1 192.0.2.1 needle` and selects `needle` in text mode.
The dense JSON run is a pretty array of small objects and uses
`-f json -v zznever` to print all bytes.

With highlighting off, all final rates are within 1.4% of the start
commit. Dense text is 6.4% slower than the start commit. The direct ASCII
style path and the no-hit span loop increased dense JSON from 151.2 to
212.9 MB/s in the last interleaved run. The M1 context cost is still far
above the spec 11 target, as it was at the start. The fixes do not change
the IOS scanner.

`wait4` reports the peak RSS. Each cell is the median of three runs.

| Input | Start, never | Start, always | Final, never | Final, always |
|---|---:|---:|---:|---:|
| 1 MiB text line | 5,455,872 B | 25,640,960 B | 5,439,488 B | 5,406,720 B |
| 16 MiB compact JSON string | 20,168,704 B | 36,995,072 B | 20,152,320 B | 20,168,704 B |

Run `python3 scripts/check-highlight-rss.py target/release/sect` to repeat
the RSS check. Both inputs failed the check at the start. Both passed
with the final binary.

## Commits

- `d78648b` Escape highlight diagnostics and defer theme lookup.
- `f792c8a` Keep ANSI styles separate from output encoding and stream text hits.
- `6d16683` Reset the themed separator between files.
- `6359883` Check source bytes and generated styles separately.
- `145f6da` Record the setext heading rule.
- `94fb13e` Keep UTF-8 characters whole in raw output.
- `39dd429` Stream converted styles and preserve token hits.
- `d5a66ec` Render ASCII styles and unhit spans directly.
