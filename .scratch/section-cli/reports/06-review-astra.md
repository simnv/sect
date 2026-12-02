# Issue 06 YAML engine review

**Choose Sol (0611448), then Opus (4048d95), then Neon (3994188).** Sol has two major range defects below and no blocker. Both have small reproductions suitable for issue 06 regression tests. I would fix both before enabling YAML in issue 09.

1. Sol preserves completed matches across scanner errors and diagnoses prohibited characters. On `[yes, @]` it returns the first item and an error at byte 6. Both competitors lose the item. On an unescaped U+0081 both competitors can incorrectly report success.
2. Sol puts YAML grammar in one maintained parser and keeps approximately 684 lines of selection and source-mark logic in the project. Its two verified errors concern recovering token boundaries. Opus adds ownership of the grammar, Unicode limits and scalar decoding. Neon adds two implementations of member selection and accepts invalid multi-root input on the fast path.
3. Sol pays a measurable throughput cost, especially on ordinary manifests. All three kept process memory close to the size of the 100 MB input in the no-match test. The scope change specifies correctness, a depth limit and memory behavior but sets no minimum throughput. Opus would be my second choice if a measured product requirement ruled out Sol.

## Reproduced defects

Counts refer to independent failure mechanisms. **Sol 2, Opus 6, Neon 4.** A blocker here means a common parser decision can silently turn structurally invalid input into successful output. Coordinates below are zero-based, end-exclusive byte offsets. Source references are relative to the named candidate at its reviewed commit. Escapes in examples denote actual input characters unless stated otherwise.

| Engine | Severity | Source | Reproduction and consequence |
|---|---|---|---|
| Sol | Major | src/yaml.rs:624 | Suite Y79Y/001, `foo: \|\n \t\nbar: 1\n`. The decoded first value is TAB LF. Matching that value returns member 0..6 and hit 5..6. The actual scalar content is on the following line. Issue 09 prints only the header. Preserve physical lines containing content beyond the block indentation, including a tab. Neon returns member 0..9 and hit 5..9. |
| Sol | Major | src/yaml.rs:326 | Suite 6PBE, `---\n?\n- a\n- b\n:\n- c\n- d\n`. Matching only `^a$` returns 8..9. Sol treats the element as a sequence item but omits its dash. Its indentless-sequence recovery only handles a mapping value. Issue 09 sees a non-whitespace prefix and emits bare `a`. Include the dash when selecting an item under this interpretation of complex keys. |
| Opus | Major | src/yaml.rs:271 | `[yes, @]`, values matching `yes`. Error at 6, empty result. The comma establishes the end of 1..4 before the scanner fails. Preserve completed entries across scanner lookahead. |
| Opus | Major | src/yaml.rs:64 | `a: a<U+0081>b\n` is accepted, including the prohibited character in the hit. UTF-8 validity alone is insufficient. Report the first prohibited source character at byte 4. |
| Opus | Major | src/yaml/scanner.rs:244 | Repeat `é` 600 times followed by `: ok\n`. A valid 600-character implicit key is misread as a root scalar followed by an error at byte 1200. Count Unicode characters for YAML’s 1024-character simple-key limit. |
| Opus | Major | src/yaml.rs:300 | `top:\n  a: x\n  # last\nnext: z\n`, select key `top`. Ends at 11 instead of 20. The deeper comment lies inside the selected block. Expanding the last token’s line cannot recover a following line. |
| Opus | Major | src/yaml/scalar.rs:312 | `a: \|\n  x  \n` loses both final content spaces from member and color hit. Y79Y/001 loses the entire tab-content line as in Sol. The end tracks the last nonblank byte instead of the last content line. |
| Opus | Major | src/yaml.rs:518 | On `spec:` and value regex `^$`, the empty scalar never reaches the matcher. Sol and Neon select 0..5 with a zero-width hit at 5. The Opus suite oracle also filters out empty plain scalars at tests/yaml_random.rs:80. |
| Neon | Blocker | src/yaml.rs:2215 | `  a: x\nb: y\n` has a second root with no document separator. Fast returns 2..6 and 7..11 without error. Forced fallback, Sol and Opus return only 2..6 and error at 7. After popping the last container, require a document boundary before accepting another root. |
| Neon | Major | src/yaml.rs:110 | `[yes, @]` loses the complete first item on a fallback scanner error, like Opus. Retain the completed prefix for issue 09. |
| Neon | Major | src/yaml.rs:52 | `a: a<U+0081>b\n` succeeds and colors through the prohibited character. Adding a tagged second document to force fallback also succeeds. Apply a common character check to both tiers. |
| Neon | Minor | src/yaml.rs:402 | `# lead\nx\n`, select value `x`. Returns 0..8 instead of 7..8. The exception attaches comments to keys. A scalar document selects its value. This changes normal and inverted output. |

## Differential decisions and integration

The supplied 4,000-document summary has 67 disagreements, 41 on documents where an engine reports an error. The text prints only the first 40 witnesses. Replaying seed 11 with all witnesses enabled reproduced all 67 and revealed case 2626. An error on a later token does not excuse a range difference on a complete earlier member. The original comparison records error presence; its summary does not establish agreement on offsets.

- **Indentation before an attached comment.** Sol includes it, Opus and Neon start at the hash. Both include the required comment lines and issue 09 emits or removes the same complete lines. Prefer the hash as a canonical raw start, consistent with excluding indentation before an ordinary key. Keep color on the matched token. This is a contract gap, not 62 independent Sol defects.
- **Indented comments after the last child.** Cases 704 and 2203 favor Sol and Neon. The scope expressly includes comments inside the selected block. A comment below its last child at a deeper indentation must survive line expansion. A comment at the next sibling’s indentation directly above that sibling belongs to the sibling.
- **Spaces on a block scalar’s final content line.** Case 1245 favors Sol and Neon. The trailing space is scalar content. Line expansion can mask a short member end, but the raw hit used for color remains wrong. The suite’s tab-only scalar shows that a whole line can disappear.
- **Comment before a root scalar.** Case 1308 favors Sol and Opus. The line before a scalar document is outside its value. The later syntax error does not transfer ownership of that comment.
- **Implicit empty value.** Case 2626 favors Sol and Neon. Issue 06 says to match the scalar text as supplied by the parser, including an empty plain scalar. A zero-width hit at the insertion point is valid under Selection::check.
- Extra seeds 18 and 781, 250 inputs each, gave 10 and 6 Sol-only differences respectively. Ten of those 16 inputs had errors. These runs included random scope, side restriction and hits. A separate seed-606 source model used 160 streams with known decoded text, member and hit byte ranges, including directives, document ends, complex keys, merge keys, anchors, aliases, local tags, folded/quoted/plain multiline text, flow across lines, explicit indentation/chomping, comments, tabs, non-ASCII, LF/CRLF and optional BOM. All three passed the modeled selections.
- For `- name: x\n  port: 80\n`, own member 2..9 correctly emits `name: x` plus LF. The dash precedes it on the line. A containing item starts at the dash. For `{a: 1, b: 2}`, the braces and sibling likewise prevent line expansion. For BOM-prefixed `a: x` all three return 3..7. The emitter should treat the initial BOM as an encoding prefix when testing for leading indentation. For malformed quoted escapes parsers can point to the escape introducer or the invalid escape letter. Issue 09 can map either byte offset to a diagnostic, but it must preserve members already complete there.

## Independent checks

**YAML test suite.** I ran the three release harnesses on all 402 local `in.yaml` files in the 2022 suite. All agreed with the suite error flags and passed `Selection::check`. Comparing members and hits on the valid cases revealed 12 differences for Own, both sides, regex dot. Several are complex-key policy differences (M5DY, RZP5, XW4D, V9D5, Q9WF and M2N8), others concern comment ownership (S4JQ, DBG4, 9WXW). The 6PBE and Y79Y/001 findings in the table are externally visible even though the validity checks pass. The Opus author’s scalar/role/start comparison is a separate test.

**Deployment files.** I ran each implementation on five local files and two realistic fixtures. For each file I chose a unique simple scalar value, queried that value only and checked every returned member and hit against PyYAML compose marks converted to UTF-8 byte offsets. The choice avoids implicit-type conversions and gives one expected pair per file. All 21 selections matched. This samples one lookup per document.

| Source under ~/Projects unless labeled fixture | Expected member | Expected hit |
|---|---:|---:|
| home-ops Kubernetes kubelet-serving-cert-approver deployment.yaml | 4..23 | 16..23 |
| home-ops/infrastructure/talos/cluster-test/cni/values.yaml | 4..34 | 26..34 |
| ansible/mac/ansible/site.yml | 25..35 | 32..35 |
| dc1/nginx/compose.yaml | 312..335 | 321..335 |
| home-ops/.github/workflows/meta-enforce-labels.yaml | 209..231 | 218..231 |
| Home Assistant automation fixture, state trigger and light service | 57..72 | 67..72 |
| OpenAPI fixture, paths and quoted response code | 0..14 | 9..14 |

**Neon tier check.** I compiled a temporary copy exposing the two existing entry points. For fast-accepted inputs I compared full selections and the decoded bytes passed to the matcher against the forced fallback. With Own and Parent(1), suite inputs, 548 targeted key/value/comment variations and 6,000 random indentation/indicator documents, the fast tier accepted 2,136 input/scope combinations. There were 302 differences. This adversarial distribution is not an estimate of field incidence. The dedented-second-root example above reproduces through the public entry point and explains a class that would be missed by only checking range invariants. Multiline plain and quoted values, literal content containing an indented document end, inline hashes, a colon followed by space, tabs and unusual keys were included.

**Damage, depth and memory.** For each engine I tried all 89 byte truncation positions and one high-bit flip at every position of the same UTF-8/BOM, CRLF, directive, alias, tagged complex-key and block-scalar fixture. All 534 invocations returned without panic or invariant failure. With 10,000 nested flow sequences around `x`, Opus returned the leaf 10000..10001. Neon and Sol returned a clean error at 255, allowed by the contract. On the same just-over-100,000,000-byte block Kubernetes stream and absent query, peak process RSS from macOS wait4 was 102,907,904 bytes Opus, 102,924,288 Neon, 103,038,976 Sol. These include the input buffer and runtime. They support bounded additional storage on this workload only. Anchor tables, a single huge decoded scalar and large result sets have different costs.

**Speed.** Relative throughput, Sol = 1.00 within each row. Same 5 MB input, release binaries, no-match regex on both sides. Median of three serial runs in rotating order on this machine in low-power mode. Timings include process startup, reading the file, regex setup and result validation. They are end-to-end harness ratios, not isolated pure-parser throughput.

| Input | Sol | Opus | Neon |
|---|---:|---:|---:|
| Block Pod stream, containers and image | 1.00 | 4.30 | 9.36 |
| Stream with anchor, local tag and alias per document | 1.00 | 5.09 | 1.27 |
| Nested flow map/sequence stream | 1.00 | 3.42 | 0.97 |
| Literal scalars with long content lines | 1.00 | 2.22 | 3.63 |

## What to retain and what to specify

Adopt Opus’s generator that records expected decoded values and spans as it writes, its prefix/bit-flip corpus, and the optional external suite comparison. Make a mismatch with a suite error flag fail the test. The Opus test at tests/yaml_random.rs:177 currently logs this condition and gates on the Saphyr comparison. Preserve its direct check of the scope ladder. Bring over Neon’s tab-content regression and explicit tests for both literal content and retained interior comments. Sol’s parser dependency handles grammar changes in one place. Opus has 2,656 lines across four engine files plus 1,485 lines in its two principal test files, with Saphyr only as a development dependency. Neon has 3,833 lines in one engine source including unit tests, 1,168 integration-test lines and a runtime parser dependency. Sol has 684 engine lines and 617 integration-test lines, with a runtime parser dependency. All have damage tests. Sol’s narrower implementation and error-recovery behavior outweigh its speed disadvantage here. Candidate test, fmt and clippy results are from their supplied validation.

Proposed decisions for the shared YAML specification:

- Begin an attached key comment at the first hash. Attach a same-indent run only to a key. Sequence dashes and root scalars start their own members. Sol follows that item rule on S4JQ. Opus and Neon include the preceding comment. Define ownership before implementing inversion.
- For a collection used as a complex key, specify the scope and matcher side separately. I favor treating every scalar inside the key as key text and selecting the containing key/value pair on Own. This matches Neon’s intent. An alternate local-position interpretation gives the individual items that Opus and Sol return. Until settled, test both side restrictions explicitly and avoid treating the majority as an oracle. Whichever policy is chosen, a range presented as a block sequence item must include its dash.
- In a block scalar, exclude line terminators and trailing genuinely empty lines from raw spans. Preserve content bytes beyond indentation, including a tab that constitutes the whole line. Chomping affects decoded matching independently of raw span ownership.
- On errors, include a complete member ending at the reported offset if its completion is established by the grammar. Never promote a truncated token merely because it would parse at artificial EOF. Preserve established boundaries such as a comma before a failing sibling. Use the first prohibited byte for encoding/character errors and define whether malformed escapes point to the backslash or the following character.
