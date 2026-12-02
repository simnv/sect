# Review: the YAML plug-in (fable)

Scope: the diff `c32c59a..6381bd5` without `src/yaml.rs` and `src/yaml/`. All results are from a release binary of `6381bd5` (built from `git archive`, because `main` moved to `b17b08e` during the review). The column "main" gives the state at `b17b08e` for each defect.

## Verdict

**Accept with fixes** for the byte-exact mode (detection, routing, emitter, prefilter). **Reject** `-o` with YAML input in its present design: the second parser aborts on valid YAML and can give a different value with no message.

Counts: **2 blockers, 7 majors, 6 minors.** One major and one minor are already fixed on `main` (`b17b08e`).

What is good:

- The prefilter rule is sound for all spellings that I attacked, with one exception (M1). Differential test: 27 000 cases (18 000 random documents, 9 000 runs over the yaml-test-suite), default output and exit code compared with `--strict` and with a run that cannot skip. 0 differences for valid input.
- The emitter with `-v` kept the YAML valid in 1 725 of 1 725 samples on real files.
- Engine acceptance on real files: 5 998 of 6 000 (the 2 others are bad on purpose). `-v` with no match is byte-equal to the input for all of them.
- `cargo test --release` passes.

## Defects

| # | Severity | Where | Command or input | Result | main |
|---|---|---|---|---|---|
| B1 | blocker | `src/convert/yaml.rs:103` (`parser.parse()`), `libyaml-safer-0.3.0/src/scanner.rs:166` | `printf 'k: \|\n ab' \| sect -f yaml -o json ab` (a block scalar at the end of input with no final LF; `\|`, `>`, each chomping indicator, also `- \|`) | Panic "unexpected end of input", abort, exit code 134. Without `-o` the same input gives exit code 0. 20 of 6 000 real files have no final LF. | open |
| B2 | blocker | same, `scanner.rs:1112` | `printf '{\n  foo : !!str,\n  !!str : bar,\n}\n' \| sect -f yaml -o json -v zzz` (yaml-test-suite WZ62) | Panic "TODO: What is expected here?", exit code 134. | open |
| M1 | major | `src/prefilter.rs:176-182`, `:188` | `printf 'k: \|\n  a' \| sect -f yaml -c -e 'a\n'` | Prints 0, exit code 1. With `-e 'a\n' -e '[^\s\S]'` (no prefilter): 1, exit code 0. The engine gives `a` + LF to the pattern, and the source has no white space after `a`. Also `-F $'a\n'`, `>`, `\|+`, `- >+`. | open |
| M2 | major | `src/detect.rs:132` (`yaml`) | `printf -- '---\ntitle: My post\n---\n# Heading\n\nSome paragraph text here.\nMore text.\n' > post.md; sect Heading post.md` | Exit code 1, no output: the file is valid YAML (two documents, the heading is a comment). `-f text` prints `# Heading`. `sect paragraph post.md` prints two lines, text mode one. `-c '^#'` differs from text mode for 15 of 1 409 Markdown files with front matter on this computer. | open |
| M3 | major | `src/convert/yaml.rs` (`parse`: a full tree of the stream before the prune) | `sect -o json needle records.yaml` (250 MB) | Peak memory 4.16 GB (16.7 times the input), 6.3 s (4.4 times the byte-exact run). `-o json -v zzneedle`: 5.69 GB (22.8 times). Spec 8: not above 3 times; omitted values are not built. | small selection fixed (254 MB); `-v` is 4.87 GB (19.5 times) |
| M4 | major | `src/convert/yaml.rs`, `Converter::root` (`self.keep.at(root.pos())`) | `printf -- '--- !!str\nd e\n--- &n foo\n---\nplain\n' \| sect -f yaml -o json -e ''` | Prints only `"plain"`. Two documents are lost with no message (byte-exact mode prints the three). The event position is the tag or anchor; the member range of a root scalar is the scalar token only. | open |
| M5 | major | `src/convert/yaml.rs` (second parser, YAML 1.1) | `printf 'key: &an:chor value\n' \| sect -f yaml -o json key` (suite Y2GN) | `{"key":":chor value"}`. Correct: `"value"`. A changed value with no message. | open |
| M6 | major | `src/convert/yaml.rs:103` (`Err(_) if error => break`), `src/structured.rs:214-224` | `printf 'a: 1\nb: [\n' \| sect -f yaml -o json a`; the same bytes after `---` in `x.txt` | Prints `{"a":1}`, then the error. Spec 8: no converted document. The sniffed file gives "--output (-o) requires structured input" and no position. (At `6381bd5` JSON, TOML and XML do the same.) | fixed |
| M7 | major | `src/emit.rs` (line expansion; rule in spec 7) | `sect -n cloud main.yml` on an Ansible playbook (`- name: Include cloud ...` / `  import_playbook: cloud.yml`) | `5:name: Include cloud provisioning playbook` at column 0, then `6:  import_playbook: cloud.yml` at column 2. Two keys of one mapping print at different columns; the output reads as "import_playbook is a child of name". Same for `- containerPort: 53` in a Kubernetes manifest and with CRLF. See spec gap 1. | open |
| m1 | minor | `src/convert/yaml.rs:105` | yaml-test-suite, `-o json -v zz` | 51 of 308 valid inputs are rejected by the second parser (16.6 %), 14 more have a collection key. Real files: 0 of 5 998. The message is `sect: FILE: cannot convert YAML input: Parser error: line 1 column 1: ...`: the library text and its position, not `FILE:LINE:COL: message` (`src/format.rs`, "Error text"). | open (64 errors, 2 aborts, 1 wrong value) |
| m2 | minor | `src/convert/serialize.rs` | `printf 'm: 1e3\n' \| sect -f yaml -o yaml m` | `m: 1e3`. Spec 8: `1.0e+3`. | fixed |
| m3 | minor | `src/convert/yaml.rs`, `scalar` | `printf 'o: -0\nD: !!int abc\nC: !!bool yes\n' \| sect -f yaml -o json -v zz` | `{"o":0,"D":"abc","C":"yes"}`: the sign of `-0` is lost ("numbers keep their digits"); content that does not fit its core tag becomes a string with no message. | open |
| m4 | minor | `src/emit.rs` (`-v`) | `printf 'ports:\n- containerPort: 53\n  name: dns\n' \| sect -f yaml -v containerPort` | `- ` with a space at the end of the line. The YAML is valid. See spec gap 2. | open |
| m5 | minor | `src/structured_property.rs:304` (`yaml_doc`), `:599-720` | — | Each generated document ends with LF, so the oracle test cannot find M1 and no test gives B1. There is no test of `-o` memory and no run of the yaml-test-suite through `-o`. | open |
| m6 | minor | engine (not in scope; root cause of M1) | `printf 'k: \|\n  a' \| sect -f yaml -c -e 'a\n' -e '[^\s\S]'` | The text for the pattern is `a` + LF; the input has no LF. PyYAML gives `a`. | open |

## 1. Prefilter

The argument of the author holds: without a backslash, NEL, LS and PS, the text of a scalar is the source with runs of white space changed to other non-empty runs and `''` changed to `'`. I found no spelling that joins two characters or adds a character, except the end of input (M1).

Attacks with no difference between default, `--strict` and a run without prefilter (`-e '[^\s\S]'` added: it has no required literal):

- A literal over a line break in a plain scalar, a single-quoted and a double-quoted scalar, `|` and `>` with `+`, `-`, no indicator and an indentation indicator 1 to 3, more-indented lines, blank lines, a tab in the content, trailing spaces, CRLF, lone CR.
- `''` and `''''` in single quotes, `*a` as `*a`, anchors, tags, `~`, `null`, an empty value with `^$`, complex keys, `<<`, flow collections, comments between tokens.
- `-i` with `ſ`, `K` (Kelvin sign), `Σ`/`ς`, `ß`; `-F`; `--cisco` with `_`; two `-e`; `^`, `$`, `\s`, `.`, a group with `+`, an alternation; `-k`, `-V`, `-v`, `-c`, `-p`, `-t`, `-n`, `-l`; streams of 1 to 3 documents with the literal in one of them.

Note for the test design: `--strict` is not a reference. In `Structured::select` (`src/structured.rs`), a document that the prefilter rejects is parsed under `--strict` with the matcher `never`. A wrong prefilter gives the same wrong result with `--strict`. Only a run without prefilter shows the fault.

Fix for M1 (one of the two): the engine adds no LF to a block scalar when the input ends without a line break (as PyYAML does); or `yaml_folded_has_literal` adds one white-space byte after the last piece. The first is the correct one; the second is a guard that costs nothing. Add a property case for input without a final LF.

Wrong sniff and the prefilter: when the prefilter skips, no fall-back to text occurs. This is correct: a text match needs the literal in the raw bytes, and then the prefilter does not skip. I verified `-v`, `-c` and `-n -v`: the same bytes on the two routes.

## 2. Detection

Correct as text: a Cisco configuration, a log, a unified diff (`--- a/file` then `+++`), a `git format-patch` mail, an HTTP header block, an email, TOML, `----`, YAML without `---` on stdin. A wrong sniff with CRLF came back byte-equal. `--- text` + `key: v` is sniffed, fails in the engine and is text.

M2 is the one fault. Choice 1 of the author names it and accepts it; the measure (15 of 1 409 files, 1.1 %) and the result (a heading that `sect Heading file.md` cannot find, exit code 1) say that it must not stay. Proposed rule in spec gap 3.

## 3. Emitter

Checked by hand on a Kubernetes manifest (8 documents), a compose file, Ansible playbooks, a GitHub workflow, Helm values:

- Complete lines, leading comment lines, deeper trailing comments, block scalars, `-p`, `-pp`, `-t`, `-c`, `-n` (`N:` on hit lines only), color spans (key or value only, the comment after the value has no color), CRLF, flow items (`-v '^a$'` on `[a, b, c]` gives `[b, c]`): as a person expects.
- Not as a person expects: M7. This is the most frequent YAML shape (`- name: x` in Ansible, Kubernetes, workflows).
- `-v` and the bare `- `: valid YAML in all samples (261 of them had a bare `- `). `- ` then a deeper line is a mapping item; `- ` alone is a null item.
- Several documents: the members of all documents print with no mark between them (`a: 1`, `c: 3`). This follows "no separators between sections"; I accept it.

## 4. `-o` with YAML input

Measures of the second parser (`libyaml-safer` 0.3.0):

| Corpus | Engine accepts | Conversion fails | Abort | Different value |
|---|---:|---:|---:|---:|
| 6 000 real files (`~/Projects`, Homebrew) | 5 998 | 0 | 0 | 0 (5 files: `.inf` is `"inf"` in JSON, the rule of issue 08) |
| yaml-test-suite, 308 valid | 308 | 51 parser + 14 collection key | 2 | 1 |
| Random and mutated suite inputs | — | — | many: each block scalar at the end of input with no LF | — |

Judgement: **a second YAML parser is not acceptable.** Three reasons: (1) it panics on valid input and the release profile has `panic = "abort"`, so no guard in `sect` can catch it; (2) two grammars (1.1 and 1.2) can read one input as two values with no error (M5), and the spec says that conversion changes no value without a message; (3) positions of two parsers must agree for the prune, and they do not (M4).

Smallest sound design: the engine is the one reader.

1. The engine gets a second entry point next to `select`: `events(input, &mut dyn FnMut(Event))`. Events: document start and end, mapping and sequence start and end, scalar (the decoded text that `is_match` gets today, the style plain or not, the tag, the source span), alias (name, span), anchor name on the next node. The scanner and all checks are shared with `select`; no new grammar.
2. The converter reads the events with the member ranges. Outside a kept range it counts depth only and builds nothing. Inside it builds `Value` directly. This gives the memory rule of spec 8.
3. Anchors: keep the byte span of each anchored node, not a tree. An alias in kept output replays `events` over that span (the node budget counts replayed nodes). No tree for anchors that no kept alias uses.
4. Spans come from one scanner, so M4 cannot occur.

Until then: remove `libyaml-safer` from the input side, or make `-o` with YAML input an error. A guard such as "add LF at the end" removes B1 but not B2.

Types, with `-o json`: `yes`, `no`, `on`, `off`, `y` are strings; `0o17` is 15; `0x1F` is 31; `012` is 12; `1_000` and `0b101` and `1:30` are strings; `~`, `null`, `Null` and an empty value are null; timestamps are strings; `! 12` and `"12"` are strings; `!!int "12"` is 12; a 23-digit integer keeps its digits. This is the 1.2 core schema: correct. YAML output puts quotes around `yes`, `on`, `y`, `n` and such keys, so a 1.1 reader gets strings: correct.

Aliases are resolved (`z: *b` gives the copy). Merge keys stay as `"<<"`. A "billion laughs" input (12 levels of 10 aliases) fails in 0.03 s with "the aliases make a document that is too large"; a wide one (900 000 items, 50 aliases) in 0.15 s. Only alias copies count against the limit, so a large document without aliases is not limited. A collection key is an error only if its pair is in the output (`-e z` on the same file works).

## 5. Errors, exit codes, `-l`, `--strict`, encodings, memory, speed

- Errors: `sect: FILE:LINE:COL: invalid YAML: ... (use -f text ...)`, exit code 2, members before the error printed. Correct. Invalid UTF-8 is an error at its byte.
- `-l`: `err.yaml` (error after the match) is listed, exit code 0; with `--strict` the error and exit code 2. With no match the prefilter skips and the error is not seen (exit code 1); `--strict` reports it. This agrees with the rulings.
- `--strict` with line filters only validates. `--begin` with `-f yaml` and `-k` with `-V` are usage errors. Empty input, white space only and comments only: exit code 1 and no error.
- Encodings: UTF-16 with a mark, `--encoding utf-16le`, `cp1251` with a Cyrillic pattern, `--output-encoding same` (round trip byte-equal), `-o json` after decoding: correct.
- Nesting: 20 000 `[`, and 6 000 nested block mappings: no crash; `-o` gives "nested too deeply".

250 MB file (`scripts/make-structured-inputs.py`), one run each:

| Command | Time | Ratio to `sect needle` | Peak memory | Ratio to input |
|---|---:|---:|---:|---:|
| `sect needle` | 1.43 s | 1.0 | 253 MB | 1.01 |
| `sect --strict needle` | 1.44 s | 1.0 | 253 MB | 1.01 |
| `sect '.*needle.*'` (no prefilter) | 1.45 s | 1.0 | 254 MB | 1.02 |
| `sect -v needle` | 1.46 s | 1.0 | 253 MB | 1.01 |
| `sect -l needle` | 1.43 s | 1.0 | 253 MB | 1.01 |
| `sect -c zzneedle` (skip, raw search) | 0.06 s | 0.04 | 253 MB | 1.01 |
| `sect -c 'zz needle'` (skip, folded search) | 0.34 s | 0.24 | 253 MB | 1.01 |
| `sect --strict -c zzneedle` | 1.35 s | 0.94 | 253 MB | 1.01 |
| `sect -o json needle` | 6.31 s | 4.4 | 4.16 GB | 16.7 |
| `sect -o json -v zzneedle` | 8.86 s | 6.2 | 5.69 GB | 22.8 |
| `sect -f text needle` | 0.02 s | 0.014 | 3 MB | 0.01 |

The byte-exact mode holds the stream one time: correct. `-l` does not stop early, because the stream is one engine run; acceptable.

## 6. The choices of the author

The report has 8 choices.

| # | Choice | Judgement |
|---|---|---|
| 1 | Sniff: `---` must be the first line; Markdown front matter is sniffed and its body decides | The strict reading of "leading `---`" is correct. The front-matter part is not acceptable (M2). Rule: spec gap 3. |
| 2 | `-l` drops an error after a selection, for all whole-document formats | Agree. It is the ruling applied to one engine run. Keep `-l -v` and `--strict` as they are (error, exit code 2). |
| 3 | `-v` can leave a bare `- ` | Agree with the content, the YAML stays valid. Remove the space after `-`: spec gap 2. |
| 4 | `-o` with several documents; TOML output with `# ---` between documents | JSON and YAML: agree. TOML: disagree, spec 8 says that a second TOML document is an error that names `-o json` and `-o yaml`. (Fixed on `main`.) |
| 5 | Conversion with `libyaml-safer`; types of the 1.2 core schema | Types: agree. The second parser: disagree (section 4). |
| 6 | A collection key is an error; a scalar key of another type becomes its text | Agree. Add to the spec: a null key (`~`, empty) becomes its source text (`"~"`, `""`). |
| 7 | Alias copies limited to one million nodes for each document | Agree. Write the number in the spec and in the message. |
| 8 | One backslash in the stream runs the engine | Agree. It is simple and sound. A Windows path or a regex in one value turns the skip off for the file; accept this until a profile shows a need. |

## Spec gaps and proposed rules

1. **A one-line member after `- ` (M7).** Now: spaces up to the column only for a member with more than one line. Rule: "In YAML block context, a member that has only indentation and `- ` or `? ` marks before it on its line is printed with spaces up to its column, also when it has one line. With `-n` the spaces come after the number." Then two keys of one item align, and the output of several items stays readable. (Alternative: print the complete source line with its `- `; this equals text mode, but it shows an item mark that is not in the member.)
2. **`-v` and the first key of an item.** Rule: "When `-v` removes a member that follows a `- ` mark, the blanks between the mark and the member go too, so no line ends with white space. The mark stays: the item becomes the remaining lines, or null."
3. **Sniff and front matter (M2).** Rule: "YAML from the sniff (not `-f`, not the extension) needs the same evidence after each `---` line of the stream: the first line after it that is not blank and not a comment is a mapping line or a block sequence item. If not, the input is text from its first byte." The check is one pass for `\n---` over the stream that is in memory. A known text extension (`.md`, `.markdown`, `.mdx`, `.txt`, `.log`) that is never sniffed as YAML is a second, simpler guard.
4. **Block scalar at the end of input.** Rule: "A block scalar whose last line has no line break has no final LF in the text for the pattern (clip and keep)." This makes the prefilter argument complete.
5. **Prefilter and YAML.** Write the YAML rule in spec 7: backslash, NEL, LS, PS run the engine; white-space runs and `'` runs are folded in the literals and the stream; the end of input is white space.
6. **Conversion of YAML.** Add to spec 8: merge keys are not expanded (`"<<"` stays a key); aliases are copied; the copy limit and its message; a collection key in the output is an error; tags outside the core schema are dropped and the value is a string; a core tag that does not fit its content is an error (now a string with no message); `-0` keeps its sign; a root scalar with a tag or anchor is a document.
7. **One YAML reader.** Add to spec 8 or the seam in `src/format.rs`: "Conversion reads YAML through the engine. An input that the engine accepts converts or gives a located error; it never aborts and never has a second reading."
8. **`--strict` is not a prefilter reference.** Add to the test rules: the reference run of a prefilter test has no prefilter (`use_prefilter = false` or a pattern with no required literal).

## Method

Temporary files only in `/tmp/sect-review` (fuzzer, corpus lists, the 250 MB input). Real files: 6 000 `.yaml`/`.yml` and 11 493 Markdown files under `~/Projects`, `~/.claude` and Homebrew. Reference loaders: PyYAML (scalar text) and `ruamel.yaml` (structure and strings). No file of the repository was changed except this report; no commit.
