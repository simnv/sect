# Confirmation review of `sect` at bfc28b5

**Verdict: accept with fixes. 0 blockers, 1 major defect, 3 minor defects.**

All 25 items of the final review (`11-final-review-astra.md`) are closed: 22 are fixed and 3 are closed by a ruling. The changes that had no review have one major defect, in the YAML conversion reader: after a conversion error in one document, an alias in a later document can get a false error, and that document is lost. The text speed work, `-w`, the globs, `-l` with line filters, the lone CR positions and the output escapes showed no result defect in about 50,000 differential runs.

Method: release binary of `main` at bfc28b5, Rust 1.100.1, arm64 macOS. `cargo test --release -- --test-threads=4` passed: 335 tests, 0 failed, 6 ignored. No speed benchmark was run. Commands below read stdin and need `target/release` in `PATH`.

## Part A: re-test of the final review

| ID | Item | Status | Observation |
|---|---|---|---|
| B1 | An alias copy drops nested collections | Fixed | `{"b":{"inside":[1,2],"after":3}}`, exit 0. The sequence form gives `{"b":[[1,2],3]}`. |
| B2 | Archives without third-party notices | Fixed | `THIRD-PARTY-NOTICES` (2582 lines, with the WHATWG text of `encoding_rs`) is in `dist-workspace.toml` (`include`), in all 5 archive plans, in the 5 archives of `dist build --artifacts=lies`, and in the crate. `sect --third-party-notices` prints the same bytes. `scripts/generate-third-party-notices.py --check` and `scripts/check-release-assets.py` pass. |
| M1 | Shift_JIS output: U+00A5 and U+203E | Fixed | Bytes `76 3a 20 22 5c 75 30 30 61 35 22 0a` (`v: "\u00a5"`) and `{"v":"\u00a5"}`. U+203E gives `\u203e`. |
| M2 | A conversion error stops later documents | Fixed, but see N1 | `{"a":"yes"}`, the tag error at `3:4`, `{"c":"yes"}`, exit 2. |
| M3 | A core tag on a selected key is not checked | Fixed | Empty stdout, tag error at `1:1`, exit 2. |
| M4 | A custom tag on a collection | Closed by a ruling | "A tag outside the core schema on a mapping or sequence is dropped and the collection stays a collection." Output `{"v":[]}`. |
| M5 | Full YAML inversion uses more than 3 times the input | Closed by a ruling | "Memory: with `-o`, a dense selection ... is an accepted limit." The second sentence of the ruling is met: a stream of 300 documents (126 MB) had a peak of 200 MiB with `-o json -v zzneedle` and 124 MiB without `-o`. I did not measure the 250 MB single document again. |
| M6 | `-l` waits for the end of a structured input | Closed by a ruling | "`-l` and reading: ... it is read to its end before the file name is printed." The probe still prints `False`. |
| M7 | `-l` with a filtered-out match hides a later error | Fixed | YAML error at `2:7`, exit 2, with `--exclude hit` and with `--include xyz`. JSON: error at `2:8`, exit 2. |
| M8 | An include glob brings back hidden and ignored files | Fixed | `a.yml` only, also with `-f text` and `-f yaml`. |
| M9 | CRLF checkout breaks the conformance cases | Fixed | `.gitattributes` gives `eol=lf` to `tests/cases/**`, `tests/data/**`, `src/encoding/labels.txt` and `THIRD-PARTY-NOTICES`. The reproducer with `core.autocrlf=true` has 0 case files with CR, and the conformance test passes on them. No run on a hosted Windows machine. |
| M10 | Scoop `extract_dir` | Fixed | The two `extract_dir` settings are gone. The ZIP has `sect.exe` and `section.exe` at its root. |
| M11 | Release jobs inherit write access | Fixed | Workflow default is `contents: read`. Only `host` and `announce` have `contents: write`. No `pull_request` trigger; the plan for pull requests is in `ci.yml` with read access. Note: `announce` has only a checkout step and does not need write access. |
| M12 | Tag expression in shell source | Fixed | The first step of `plan` checks the tag against `^v?[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$`. All later uses read `RELEASE_TAG` from `env` in quotes. No `github.ref_name` is in a `run` script. The three expressions that stay in `run` (`matrix.install_dist.run`, `matrix.packages_install`, `matrix.dist_args`) come from the dist plan, not from the tag. |
| M13 | An alias key of an omitted pair forces its anchor | Fixed | `{"wanted":"yes"}`, exit 0. |
| m1 | Lone CR in error positions | Fixed | Tag error at `2:6`. Syntax errors also count a lone CR (`a: 1\rb: [@\r` gives `2:5`), also after CRLF, a UTF-8 mark and in UTF-16 input. |
| m2 | Depth error without a position | Fixed | `1:134: document is nested too deeply for output conversion`. |
| m3 | Library tests of the packaged crate do not build | Fixed | In the extracted crate, `cargo test --lib --offline --release` passes 122 tests. |
| m4 | `cargo fmt` on one platform only | Fixed | The `fmt` job of `ci.yml` has the three-OS matrix. |
| m5 | README: sniff of other extensions | Fixed | README lines 425 to 428. |
| m6 | README: syntax errors always reported | Fixed | README line 428 names the prefilter and `-l`. |
| m7 | README: "brackets" for `--cisco` | Fixed | README line 110. |
| m8 | README: incomplete UTF-16 unit | Fixed | README line 434. |
| m9 | README: "enclosing block" | Fixed | README line 3. |
| m10 | README: `--pretty` with a stream | Fixed | README line 405 and the help text. |

## Part B: new defects

### Major

**N1. After a conversion error, an anchored scalar in the same document shifts the anchor numbers of the stream.** `src/convert/yaml.rs:806` (`scalar`) and `:839` (`empty`) return when the document has failed, before `self.bind(props)`. Pass 1 (`Scan::bind`, line 194) numbers every anchor of the stream. Pass 2 then gives lower numbers to all later anchors, and `needed` is read at the wrong index. An anchored node that an alias needs is not recorded, and the alias fails. This is against the ruling "A conversion error of one YAML document does not stop the documents after it" (the fix of M2).

```sh
printf 'a: !!int x\nb: &p 1\n---\nc: &q 2\nd: *q\n' | sect -f yaml -o json .
```

Actual: empty stdout, exit 2, and two errors:

```
sect: (standard input):1:4: cannot convert YAML input: the node does not fit its tag !!int
sect: (standard input):5:4: cannot convert YAML input: an alias inside its own anchored node
```

Expected: the error at `1:4` only, stdout `{"c":2,"d":2}`, exit 2. Without the anchor `&p` in the first document, the output is correct. A third document without aliases is printed. The result is a false error and a lost document, not wrong data: aliases are found by name, and only the "needed" flag is read at the wrong index. Fix: bind the anchor before the test of `self.failed` in `scalar` and `empty` (as `collection_start` does), and add a test with an anchored scalar and an anchored empty value after the error.

### Minor

**N2. A `---` line after an open flow collection in a block sequence or explicit key: the error is one line late and the next document is lost.** The parser stops at the marker, but `Parser::cause` (`src/yaml.rs`) reports the later error of the scanner. `convert::yaml::restart` then looks for a marker from the error line, and the marker is before it.

```sh
printf -- '- [a\n---\nz: 26\n' | sect -f yaml -o json -v zzzz
```

Actual: empty stdout, `3:1: invalid YAML: invalid indentation in a flow collection`, exit 2. Expected: an error at `2:1`, stdout `{"z":26}`, exit 2. The same input without `- ` gives `2:1: expected ',' or ']'` and `{"z":26}`. `? [a` and `? {a: 1` have the same defect. The scanner and the cause rule did not change after ca1536f, so this is probably older than the reviewed range.

**N3. `-w` with `-f auto`: a stream of one record, and an empty stream, are errors.** The sniff calls one complete value "JSON" and empty input "text", and `-w` then refuses the input. The result depends on the number of records in a pipe.

```sh
printf '{"a":1}\n' | sect -w a            # one record
printf '{"a":1}\n{"b":2}\n' | sect -w a   # two records
printf '' | sect -w a                     # no record
```

Actual: `sect: (standard input): --whole (-w) is only for JSON Lines input; this input is JSON (use -f jsonl)`, exit 2. Then `{"a":1}`, exit 0. Then `... this input is text (use -f jsonl)`, exit 2. Expected: `{"a":1}` and exit 0 for one record, and exit 1 with no message for the empty stream (as `-f jsonl` gives). This follows the letter of the spec (section 6 and the `-w` rule), so it needs a ruling: with `-w` and `-f auto`, read a one-line JSON value as one record and an empty input as no record.

**N4. `-c -v -w` counts blank lines as records.** With `-v -w`, a blank line is a record with no selection: it is printed and counted. With `-o` it gives no document.

```sh
printf '{"a":1}\n\n{"hit":2}\n \n' | sect -f jsonl -c -v -w hit
printf '{"a":1}\n\n{"hit":2}\n \n' | sect -f jsonl -v -w -o json hit
```

Actual: `3`, and one document `{"a":1}`. Expected by "`-c -w` counts records": `1`. The count `3` agrees with the general rule for `-v -c` (output lines), so this is a spec gap. Add one sentence to the `-w` rule.

## Part B: what was tested and passed

The test scripts are not in the repository. Each one makes random input with a seed, runs the release binary, and compares stdout and the exit code with a slow reference.

**1. YAML conversion and the stepping parser.**
- 7,300 random streams of 1 to 3 documents with anchors and aliases at all nesting levels, in block and flow style, with anchor names that are used again. For each stream: full conversion (`-v zzzz`) and selection by key (`-k '^KEY$'`, two keys), and for 2,400 of them also inversion by key, against a Python model that resolves the aliases and prunes the tree. PyYAML 6 was a second reference for the full conversion. 0 differences.
- Errors in the middle of a stream: 960 streams with a valid document, one of 20 broken fragments and a last valid document, with four separator forms. The first document is always printed. The last document is printed in all cases but those of N2. Conversion errors (tag, collection key, alias to an earlier document, TOML second document) keep the later documents, apart from N1.
- Memory: see M5. The extra memory of a stream is the anchor and alias tables of pass 1, not the converted documents.
- The compact sequence items of the YAML writer (`- - a`, `- k: v`, `- ? long key`) load in PyYAML and in `sect` with the same values, also for keys of 1100 characters.

**2. Text speed work of issue 12.** A Python model of spec section 4 (range, sections, `-p`/`-t`, `-v`, `-c`, `-n`, `--tab-width`, line filters, exit code) with `re` on line contents. 7,800 cases, 0 differences. The inputs have the shapes of each fast path: column-zero prefix patterns with dense sections, gaps of more than 512 bytes, runs of one-space siblings of more than 4096 bytes below a parent, a selected block root with blank lines at its end, CRLF, lone CR, tabs, a last line without LF, and 300 to 900 KB inputs that cross the 256 KiB read buffer. Input came from a file, from one pipe write, and from a pipe in up to 13 parts. In 2,300 of the cases the options were forced to the fast paths (plain output, `^literal`, `-p`/`-t` without `-v`). In addition, `^int` against `^int.*` gave equal output on a UTF-8 mark, UTF-16 input and output, bytes that are not UTF-8, several files with and without headers, `-n`, `--line-buffered` and `--tab-width 1`.

**3. `-w/--whole`.** 9,000 random JSON Lines inputs (escaped spellings such as `\u0068it`, nested values, numbers, CRLF, blank lines, a last record without a line end) with `-v`, `-c`, `-n`, `-i`, `-F`, `-k`, `-V` and one or two patterns. The default run (prefilter) and the `--strict` run were each compared with a Python model on `json`. 0 differences. By hand: color of hits, `-o json|yaml|toml`, `-l`, line filters, headers for several files, UTF-16 with `--output-encoding same`, records with a syntax error (not printed, error reported, `-v` drops them), and the usage errors for the other formats.

**4. Globs, `-l`, lone CR.** 26 glob forms (positive, negative, anchored, directory, `**`, an absolute root, two roots): no hidden or ignored file comes back, and a negative directory glob prunes the directory. `-l` with `--include`/`--exclude` in text, JSON, JSON Lines, YAML, TOML and XML lists a file only when a line stays, and reports the syntax error when none stays. Lone CR: see m1.

**5. Output escapes.** 20,500 conversions of random JSON documents (keys and strings with U+00A5, U+203E, U+2212, half-width kana, C1 controls, U+0098, U+2028, U+FEFF, U+FFFD, supplementary characters, quotes and backslashes) to JSON, YAML and TOML in Shift_JIS, windows-1251, UTF-16LE, UTF-16BE, EUC-JP, GBK, KOI8-R, IBM866 and windows-1252. Each output was read back by `sect` with `--encoding`, and for the encodings where the Python codec has the WHATWG table also by Python with `json`, PyYAML and `tomllib`. 0 differences. A YAML key that grows past 1024 characters when its characters become escapes is written as an explicit key.

## Notes for the release (not counted as defects)

- The hand-changed release workflow has had no hosted run. `dist plan --tag v0.1.0` works locally. A tag whose version is not the package version (for example `v0.1.0-rc.1` now) stops in `dist plan`, after the tag check.
- `OWNER` is still in `Cargo.toml` (`repository`), `dist-workspace.toml` (`tap`), `packaging/scoop/sect.json` and the README. `publish = false` is still set. The changelog entry is "unreleased", so the release title would be "0.1.0 (unreleased)".
- With `-w` and `-f auto` in a recursive walk, each file that is not JSON Lines gives one error line and exit 2. This follows the spec.
