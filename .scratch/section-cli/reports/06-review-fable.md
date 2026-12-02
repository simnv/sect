# Review: issue 06, YAML engine (three candidates)

Reviewer: Fable. Date: 2026-12-02.
Candidates: Opus `4048d95`, Neon `3994188`, Sol `0611448`. No candidate was changed.

## Verdict

**Recommended: Opus.** Ranking: **1. Opus, 2. Sol, 3. Neon.**

The 3 main reasons:

1. **Opus is the only candidate with no blocker.** Sol and Neon break `Selection::check` on valid YAML with an explicit key (`: ? a\n: b`). Neon also has quadratic time on a long line (a 1.8 MB one-line JSON document takes 182 s; Opus takes 0.02 s) and its fast tier accepts invalid YAML. In 750 000 mutated documents and 3.8 million damaged documents, Opus had no panic, no hang and no `check` failure.
2. **Opus is the fastest on 4 of 5 inputs**: 3 to 4.5 times faster than the two `saphyr-parser` candidates. Neon is faster (1.9 times) only on pure block YAML with no anchor, tag or folded scalar. One such construct anywhere in the input sends Neon to its fallback tier for the whole input, where it is 4 times slower than Opus.
3. **Opus has the design that the project can keep correct.** The scanner works in byte offsets and sees comments, so the engine has no character-to-byte mapping and no second scan of the source to find `:`, `-`, `?` and quotes. That second scan is the cause of the Sol and Neon blockers. The Opus tests are the strongest: a model test with exact expected ranges, the yaml-test-suite, and a differential test against `saphyr-parser` (a dev-dependency only).

Opus has 3 major defects. Each one is a small, local change (see the table). Fix them before the merge or directly after it.

## What I did

- **Harness** (outside the repositories): one binary with the three engines and the two Neon tiers (`select_fast`, `select_saphyr`, made public in a copy). It compares members, hits, error presence and the texts given to the matcher, for 7 queries (`Own`, `Parent(1)`, `Parent(2)`, `Top`; keys, values, both).
- **yaml-test-suite** (data release 2022-01-17, 402 cases): validity against the `error` files, and the decoded texts against the `test.event` files.
- **Real files**: 2220 YAML files of this machine (Ansible, Kubernetes and Flux manifests, Helm values, docker-compose, ESPHome and Home Assistant configuration, workflow files). 550 of them were also compared with PyYAML marks (66 477 scalar tokens).
- **Mutation fuzz**: 849 seeds (the suite and real files), 900 000 mutated documents in 4 runs (750 000 for the three engines, 400 000 for the two Neon tiers), with reduction of each difference class to a small example.
- **Damage**: each prefix and each bit flip of the 849 seeds: 3.8 million inputs for each engine.
- **Depth and size**: 10 000 levels in 7 shapes; inputs of 100 MB and 123 MB.
- **Speed**: one process at a time, best of 4, two rounds, the `fat` LTO profile of the project.

## Results in short

| Check | Opus | Neon | Sol |
|---|---|---|---|
| yaml-test-suite: validity, 402 cases | 402 agree | 402 agree | 402 agree |
| yaml-test-suite: decoded texts (not empty) | all agree | all agree | all agree |
| Token spans against PyYAML, 66 477 tokens | equal (1) | equal (1) | equal (1) |
| Panic or hang, all runs | none | none (2) | none |
| `Selection::check` failures, mutation fuzz | 0 | yes (explicit keys) | yes (explicit keys) |
| `Selection::check` failures, 3.8 M damaged inputs | 0 | 2 inputs | 0 |
| `Parent(99)` equal to `Top`, 849 seeds | equal | equal | equal |
| 10 000 levels, block and `- - -` | correct | correct | correct |
| 10 000 levels, flow | correct | clean error at level 255 | clean error at level 255 |
| Peak memory, 100 MB Kubernetes stream | input + 0 | input + 0 | input + 0 |
| Neon fast tier against its fallback, real files (2021 accepted) | | no difference | |
| Neon fast tier against its fallback, 400 000 mutations | | 1 class: accepts invalid YAML | |

(1) The only difference is that a PyYAML mark includes the tag of a tagged scalar (33 scalars). The engines agree with each other.
(2) No hang in the fuzz runs, but see the quadratic time defect.

Line classes for issue 09 on real files (25 177 full-line members, 16 185 inline members): the three candidates give the same classes. No candidate gives a member that starts a line and ends in the middle of a line.

## Speed (ratios, same machine state)

Time of `select`, no match, keys and values tested. Opus = 1.0. A larger number is slower.

| Input | Opus | Neon | Sol |
|---|---:|---:|---:|
| Kubernetes stream, block style, 100 MB | 1.0 | 0.52 | 4.5 |
| The same, ASCII only | 1.0 | 0.50 | 4.3 |
| Anchors, aliases, tags, merge keys, 30 MB | 1.0 | 4.2 | 4.0 |
| Flow style on several lines, 30 MB | 1.0 | 3.3 | 3.0 |
| Long block scalars (`\|`, `>-`, `\|+`), 30 MB | 1.0 | 2.1 | 3.1 |
| One-line JSON array, 1.8 MB | 1.0 | 8300 | 3.2 |

The two rounds agree within 2 %. With a match (`Top`, 1 member) the ratios are the same.

## Defects

Severity: **blocker** = do not merge with it; **major** = wrong result or wrong decision on input that users can have; **minor** = small or rare.

### Opus (0 blockers, 3 major, 4 minor)

| # | Severity | Where | Defect | Input that shows it |
|---|---|---|---|---|
| O1 | major | `src/yaml.rs:280` (`take`, `last_end`), rule 2 of its report | Comment lines after the last entry of a block are not in the member. The issue says "comments inside the block" belong to it. With `-v` the comments stay as orphans. Seen in real ESPHome and Helm files (commented-out settings at the end of a section). | `x:\n  a: 1\n  # tail\ny: 2`, key `x`: Opus `0..9`, Sol and Neon `0..18` |
| O2 | major | `src/yaml.rs:492`, `:518`, `:544` (the empty node is skipped) | An empty value is not tested. The contract says "test each scalar value", and the issue says "as the parser gives it" (the parser gives an empty scalar). `-V '^$'` finds nothing. 83 of 2220 real files give a different result for `^$`. | `d:` with pattern `^$`: Opus nothing; Sol and Neon member `d:`, hit `2..2` |
| O3 | major | `src/yaml/scanner.rs:34` (`KEY_LIMIT`) | The 1024 limit of an implicit key is counted in bytes, not characters, and is applied to keys of a flow mapping. Valid YAML and valid JSON are rejected. | `жжж…(600 letters): 1` gives `a mapping value is not allowed here`; `{"kkk…(1100)": 1}` gives `expected ',' or '}'` |
| O4 | minor | `src/yaml/scalar.rs:181` | A block scalar ends at the last non-blank byte. Trailing spaces of the last content line are content, so they are in the value but not in the range. No effect after line expansion. | `a: \|\n  x  ` : Opus `0..8`, the others `0..10` |
| O5 | minor | `src/yaml/scanner.rs:606` | A bad `%TAG` prefix is accepted. Control characters other than NUL are accepted (stated in its report). | `%TAG ! "\n---` : no error |
| O6 | minor | `src/yaml.rs:256` (rule 6 of its report) | The pair of `[a: 1]` and its sequence item are one member, so `Parent(1)` goes one level higher than in Sol and Neon. See contract gap 7. | `: [: a]`, pattern `a`, `Parent(1)`: Opus `0..7`, the others `3..6` |
| O7 | minor | 2656 lines in 4 files | A hand-written YAML scanner is code that the project owns. The risk is controlled by the suite test and the differential test, but they must run in CI (the suite test is skipped when `YAML_TEST_SUITE` is not set). | |

### Sol (1 blocker, 1 major, 6 minor)

| # | Severity | Where | Defect | Input that shows it |
|---|---|---|---|---|
| S1 | blocker | `src/yaml.rs:499` (`mapping_value_end`), `:429` (`begin_member`) | `Selection::check` fails on valid YAML with an explicit key. The engine looks for `:` and `?` in the source after the parser event and takes the wrong one. Found only with `?` or an empty key in the input. | `: ? a\n: b`, pattern `.`: members `2..7` and `6..9` overlap. `---\n?\n-\n: d`, pattern `^$`: hit `7..7` is not in a member |
| S2 | major | the design (`saphyr-parser` events) | 3 to 4.5 times slower than Opus on each input, 9 times slower than Neon on block YAML. | speed table |
| S3 | minor | `src/yaml.rs:462`, `:568` | With leading comment lines, the member starts at the start of the line, so the indentation is in the range. The contract says that the indentation is not in the range. All 36 Sol cases that the differential file prints are this convention and no other class. | `  #\n  R:` : Sol `0..8`, the others `2..8` |
| S4 | minor | `src/yaml.rs:461` (`if key`) | Comment lines above a `-` item do not belong to the item. See contract gap 1. With `-p` an Ansible task loses its comment. | `# c\n- src: a`, `Parent(1)`: Sol `4..12`, the others `0..12` |
| S5 | minor | `src/yaml.rs:27` | On each error the valid prefix is parsed a second time and the matcher is called two times for each token. | any input with an error |
| S6 | minor | `saphyr-parser` | Limits of the parser: flow nesting stops at 255 levels (`recursion limit exceeded`), and valid `&q[? : r]` is rejected. | `[` 10 000 times |
| S7 | minor | `src/yaml.rs:624` (`trim_ascii_end`) | A content line of a block scalar that holds only a tab is not in the range. | `\|\n \t` : text is `\t\n`, range `0..1` |
| S8 | minor | tests, report | No report in the worktree (the issue asks for one). One random test with invariants only: no test compares ranges with a model or with the suite. | |

### Neon (2 blockers, 2 major, 6 minor)

| # | Severity | Where | Defect | Input that shows it |
|---|---|---|---|---|
| N1 | blocker | `src/yaml.rs:865` (`line_col`), `:884` (`line_start_if_indent_only`); callers `:294`, `:325`, `:407`, `:447`, `:914` | Quadratic time. The fallback tier walks back to the start of the line for each node. | One-line JSON array: 0.2 MB 2.7 s, 0.4 MB 10.7 s, 0.9 MB 44.6 s, 1.8 MB 182 s. 123 MB did not end in 9 minutes (Opus: 1.4 s) |
| N2 | blocker | `src/yaml.rs:623` to `:743` (key and value bounds from the source) | `Selection::check` fails on valid YAML with an explicit key, and on 2 damaged inputs of the suite. Same cause as S1. | `: ? a\n: b`, pattern `.`: hit `8..9` is not in a member |
| N3 | major | `src/yaml.rs:2215` (`align_to_indent`, the `None` arm) | The fast tier accepts invalid YAML: after the root collection closes, a line with less indentation opens a second root in the same document. 1.1 % of the mutated documents. | ` a: 1\nb: 2` : fast tier gives 2 members and no error; the fallback and the other engines give an error at 6 |
| N4 | major | 3833 lines in one file | Three parsers to keep correct: the fast subset parser (1500 lines), the fallback engine with source scans, and `FastStrInput` (`:1442` to `:1830`), a copy of the internal `Input` trait of `saphyr-parser` with about 40 methods that must follow each release of the parser. Each rule exists two times and must give equal results. | |
| N5 | minor | `src/yaml.rs:647` (`on_container_end`) | The member of an empty explicit key includes the line break. | `?\n` with `^$`: member `0..2` |
| N6 | minor | `src/yaml.rs:97` (one parser for the stream) | An alias to an anchor of an earlier document is accepted. Sol and Opus give an error (YAML: anchors belong to one document). | `&a x\n---\n*a` |
| N7 | minor | `src/yaml.rs:89` | When the fast tier stops, its work is lost and the matcher is called a second time for the tokens before that point. On the anchor and flow inputs the fallback is 5 to 11 % slower than Sol. | `a: 1\nb: &x 2` : the matcher gets `a`, `1`, `b` two times |
| N8 | minor | `src/yaml.rs:913` (`attach_leading_comments`), `:269` (`begin_node`) | Rules that only Neon has: comment lines belong to an item of a flow collection and to a root scalar; a scalar inside a complex key is a key and selects the outer pair. See contract gaps 5, 6, 9. | `# Private\n!foo "bar"` : member `0..20` |
| N9 | minor | `saphyr-parser` | Same limits as S6. | |
| N10 | minor | report | No report in the worktree. `select_saphyr` alone also fails `check` on `...\n-` with `^$` (the fast tier hides it). | |

## Who is right in each class of disagreement

| Class | Who differs | Judge | Right |
|---|---|---|---|
| Member start with leading comments: line start or `#` | Sol | Contract: indentation is not in the range | Neon, Opus |
| Comment lines above a `-` item | Sol | Silent (the issue names only keys) | Gap 1; I propose Neon, Opus |
| Comment lines after the last entry of a block | Opus | Issue: "comments inside the block" | Sol, Neon |
| Empty value tested | Opus | Contract: "each scalar value" | Sol, Neon |
| Trailing spaces of the last block scalar line | Opus | Contract: "last byte of the value" | Sol, Neon |
| Scalars inside a complex key | Neon | Silent | Gap 5; I propose Sol, Opus |
| Comment above an item of a flow collection | Neon | Silent | Gap 6; I propose Sol, Opus |
| Comment above a root scalar | Neon | Contract: "selects the whole value" | Sol, Opus |
| Pair in a flow sequence `[a: 1]`, `Parent(1)` | Opus | Contract: the container "n levels up" | Gap 7; I propose Sol, Neon |
| Alias to an anchor of an earlier document | Neon | YAML 1.2 | Sol, Opus |
| `&q[? : r]` rejected | Sol, Neon | YAML 1.2 (valid) | Opus |
| Bad `%TAG` prefix accepted | Opus | YAML 1.2 (invalid) | Sol, Neon |
| Key longer than 1024 bytes in a flow mapping or with non-ASCII text | Opus | YAML 1.2 (valid) | Sol, Neon |
| Offset of an unknown escape: the escape or the start of the scalar | Opus | Silent | Both are legal; Opus is more exact |

The existing differential file: the Opus cases are O1 (2 cases) and O4 (1 case); the Neon case is a damaged document where Neon gives a comment line to a multi-line key.

## Fitness for issue 09

- **Line expansion.** The ranges of all three candidates work with the rule: a block member starts at the first non-space byte of its line and ends before the line break, a trailing `#` comment or `,`. Exceptions: S3 (no effect on the output), N5 (the member ends after the line break, so the rule prints the bytes and a second LF).
- **`-v`.** O1 leaves the trailing comment lines of a removed block in the output. Fix O1 before issue 09.
- **Hits for color.** Equal in the three candidates for scalars that are not empty: the token with its quotes, without anchor and tag; a block scalar from its `|` or `>`. Sol and Neon also give zero-width hits for empty values (`Selection::check` permits them); the emitter must accept a hit with no bytes.
- **Error offsets.** Equal or 1 to 2 bytes apart in 12 typical mistakes (tab in indentation, quote not closed, bad indentation, bracket not closed, `a: b: c`, alias with no anchor, invalid UTF-8). All are usable for `LINE:COL`. The messages are short and have no position. Sol and Neon pass the text of `saphyr-parser` (`while parsing a block mapping, did not find expected key`); Opus has its own text (`expected a mapping key`).

## Ideas the winner should take from the others

1. **From Sol and Neon: trailing comment lines** (fixes O1). After the last token of a block collection, comment lines that are indented deeper than the column of the member belong to the member, up to the next token. Blank lines between such comment lines stay; trailing blank lines do not. Both candidates implement this rule with the same result on real files.
2. **From Sol and Neon: test the empty value** (fixes O2). Give `""` to the matcher, with a zero-width hit directly after the `:` or `-`. The member is `key:`.
3. **From Sol and Neon: the last block scalar line ends at its last byte**, with trailing spaces (fixes O4).
4. **From Neon: the line-level fast path as an idea, not as a tier.** Neon is 1.9 times faster on block YAML because it finds the line end with `memchr` and reads `key: plain value` with no token queue. Opus can add this as a fast case inside its scanner (plain one-line key and value in block context), with one parser and one set of rules. Do this only after a profile shows the need.
5. **From Neon: the test `every_prefix_truncation_of_rich_document`** and its damaged edge inputs, as extra fixtures.
6. **From this review: keep the fuzz seeds.** Add `: ? a\n: b`, `?\n::`, `---\n?\n-\n: d`, ` a: 1\nb: 2`, a 1 MB one-line JSON array with a time limit, a 600-letter Cyrillic key and a flow key of 1100 bytes to the tests. Run the yaml-test-suite in CI (vendor the 402 `in.yaml` files or fetch them in the test job).

## Contract gaps with a proposed rule

1. **Leading comments of a sequence item.** Proposed: comment lines directly above a block `-` at the same column, with no blank line between, belong to the item. The first key in `- key: v` cannot own comment lines. (This is different from the TOML rule for array items; say so in the contract.)
2. **Start of a member with leading comments.** Proposed: the `#` of the first comment line, not the start of its line.
3. **Trailing comments of a block.** Proposed: idea 1 above.
4. **Empty values.** Proposed: idea 2 above. `~` and `null` are tested as written.
5. **Complex keys** (`? [a, b]`, `[a, b]: v`, `{a: 1}: v`). Proposed: no special rule. The scalars are tested as items and members of their own collection (with `values` for items); the outer pair is their container for `Parent`.
6. **Comments in flow collections.** Proposed: leading comment lines belong to a member only in block context.
7. **A pair in a flow sequence** (`[a: 1]`). Proposed: the pair is a member inside the item, as in the block form `- a: 1`. `Parent(1)` of the pair is the item (the same range).
8. **Block scalar range.** Proposed: from the `|` or `>` to the last byte of the last content line; no trailing blank lines, also with `|+`. An empty block scalar ends after its header.
9. **Root scalar.** Proposed: the range is the scalar token only: no comment lines, no `---`, no anchor or tag in the hit.
10. **Anchors and tags.** Proposed: an anchor or tag before a key is in the member range and never in a hit. Anchors belong to one document: an alias to an earlier document is an error.
11. **Text for the matcher.** Proposed: line breaks inside a scalar are LF also for CRLF input; folding as YAML defines it; an alias is `*name`.
12. **Implicit key limit.** Proposed: 1024 characters, in block context and for a pair in a flow sequence only.
13. **A member that starts in the middle of a line and has several lines** (`Own` on `a` in `- a:\n    b: 1`). The engine range is correct, but the line expansion of issue 09 prints `a:` at column 0 and the next lines with their indentation. Proposed for issue 09: print spaces up to the column of the member start before the first line of such a member.
14. **Calls of the matcher.** Proposed: at most one call for each token of a valid input, in source order. (Neon and Sol call it two times after a retry.)
15. **Time.** Proposed: add "time is linear in the input size" to the engine rules. The contract has a rule for memory and for stack depth, and none for time; N1 passes each written rule.
