# YAML plug-in review at 6381bd5

**Verdict: reject.** The byte-preserving selection path passed the differential checks. Conversion aborts on two valid upstream fixtures and can silently change scalar values and alias targets. The release build succeeded. Scope was c32c59a..6381bd5, excluding the YAML engine implementation.

## Defects

The examples use the release binary. Unless stated otherwise, pass the example on stdin with `-f yaml`. In input examples, `\n` denotes a line break.

| Severity | File and line | Observed behavior and required change |
|---|---|---|
| blocker | src/convert/yaml.rs:105 | The bundled valid fixtures L24T/01 and WZ62 each terminate `--strict -o json '.*'` with SIGABRT. The dependency panics in scanner.rs at lines 166 and 1112 respectively. Enforce the engine's no-panic contract on conversion through its scanner. |
| major | src/convert/yaml.rs:105 | 45 additional valid fixtures accepted by selection get a parser/scanner error from conversion, including 4MUZ/00. Even successful conversion can change data. For `v: "a<U+0085>b"` with an actual NEL, a fixed value pattern containing the NEL matches, while `-o json '^v$'` writes an ASCII space in its place. Use the same decoded events for both paths. |
| major | src/convert/yaml.rs:170 | On `a: &x [ &x inner ]\nb: *x`, `-o json '^b$'` gives an array containing “inner”. The latest preceding anchor is the scalar, so b must be the string “inner”. Allocate and bind collection anchors at the opening event. Closing the collection should fill its reserved slot. |
| major | src/convert/yaml.rs:305 | On `? [a, b]\n: val`, the pattern `^a$` selects an item of a complex key. Adding `-o json` gives exit 1 and empty stdout. Searching for `val` instead gives the intended collection-key diagnostic. Check intersections inside key subtrees before pruning. |
| major | src/convert/yaml.rs:193 | `ok: yes\nbad: [@` with `-o json ok` prints a fabricated partial document before exit 2. Section 8 requires empty stdout for that document. Commit converted output at a successful document boundary. Earlier complete documents can still be emitted. |
| major | src/convert.rs:87 | `a: yes\n---\na: no` with `-o toml '^a$'` succeeds and emits duplicate TOML keys separated by a comment. Reject a second selected document with the specified alternatives, including across file operands. |
| major | src/structured.rs:497, src/sink.rs:474 | Two files containing `a: 1` and `a: 2` with `sect -o json a a.yml b.YAML` get ordinary file headers on stdout. JSON consumers cannot read the records. YAML output also gets uncommented headers. The newly enabled YAML route reaches the shared text header writer. Make converted output framing invocation-wide. |
| major | src/convert/serialize.rs:100, src/convert/yaml.rs:515 | `f: 1e3` with `-o yaml '^f$'` emits `f: 1e3`. Section 8 specifically requires `1.0e+3` for 1.1/1.2 interoperability. Normalize exponent notation when emitting YAML. |
| major | src/convert/yaml.rs:65 | A document with `other:`, 100,000 indented `- abc` entries, and `wanted: true` is 800,020 bytes. Selecting only `wanted` took 17,530,880 bytes peak RSS with JSON conversion versus 3,964,928 without it. The extra 13.6 MB alone is 17 times the input. Skip omitted nodes and release each finished document per §8. |
| minor | src/structured.rs:346 | On extensionless `---\na: yes\nbad: [@`, `sect -o json yes` reports only that output requires structured input. Preserve the YAML error position for a wrong sniff with conversion as required by §8. |
| minor | src/convert.rs:83 | With `foo: x\n---\nbar: y`, `-o yaml foo` omits the document mark and `--pretty -o json foo` emits multiline JSON. Stream framing depends on the number of surviving outputs. Base it on multiple input documents/files per §8. |
| minor | src/detect.rs:220 | A marker followed by `'don''t': yes` or `-foo: val` is detected as text. Both are complete mapping lines. Consume doubled single quotes inside keys and permit leading indicators where plain scalar grammar permits. |
| minor | src/detect.rs:155 | Extensionless `--- {\na: v\n}` with `-o json '^a$'` converts successfully. The first line contains flow content after the marker. For the author's strict marker-line rule, allow only trailing separation and an optional comment. |

**Count: 1 blocker, 8 major, 4 minor.** The header, malformed-prefix and sniff-fallback behavior also involve pre-existing shared code. The examples above exercise them through newly enabled YAML input.

## Selection, detection and emission

The release conformance runner passed, as did both repository prefilter property tests and the YAML CLI integration test. The additional seed-920 differential ran 500 valid streams. It compared status, stderr and output under default and strict modes, and against an otherwise identical stream with one inert comment byte changed to a backslash. That forces the engine, including when strict mode alone would still substitute a never-match query. The test restores the comment byte before comparing emitted source. All 500 agreed. The test is included below.

The cases exercise folded and literal blocks, explicit indentation and chomping in both orders, multiline plain and quoted values, doubled quotes, tabs, CRLF, escaped values, anchors, alias spelling, tags, merge and collection keys, empty values, nullable regexes, fixed strings, classes, Unicode case folding, Cisco boundaries, repeated patterns, keys and values, inversion, counting and multi-document selection. The conservative whole-stream fallback for backslash, NEL, LS and PS is consistent with the engine contract. The search carries both run state and a normalized literal overlap across 64 KiB boundaries.

Both file extensions selected YAML including uppercase. A directive plus marker plus mapping converted on stdin. Cisco, log, ordinary patch, HTTP, email and TOML samples stayed text on stdin. Markdown beginning with front matter and a YAML-valid body selected YAML. A wrong sniff restored source for text selection in the release integration test. The same test checked UTF-16 LE with BOM, explicit UTF-16 BE, CP1251 and same-encoding output, CRLF inline members, color around only the hit, no-match exits 1/2 without/with strict on malformed input, and file listing exits 0/2 when syntax fails after a match.

The real-file corpus comprised 42 YAML files under home-ops/kubernetes/clusters/cluster-test plus k8s-home/samba-values.yaml, algo/algo-master/playbooks/cloud-post.yml, dmmon/haos/heating/package.yaml, docker-ghidra/docker-compose.yml and portograph/.github/workflows/ci.yml. All 47 passed strict selection and all 47 converted to JSON for `.*`. These counts measure acceptance, not independent value equivalence. Hand inspection of `sect -k '^ports$' docker-ghidra/docker-compose.yml` showed exactly the original indented ports key and its quoted sequence item. Parent selection grew from 27 bytes to 152 for the service and 449 for the enclosing services block. Scope, count, numbering, color and inversion ran on samples from all six requested families. The release conformance cases supplied the byte-for-byte assertions for comments, inline padding, multiline items, flow style and block scalars.

## Conversion measurements and rulings

The upstream corpus has 308 labeled valid and 94 labeled invalid inputs. Strict selection accepted all 308 valid and rejected all 94 invalid. On the valid set with `--strict -o json '.*'`, 223 exited 0, 24 exited 1, 45 exited 2 with second-parser diagnostics, 14 exited 2 for collection keys and two aborted. The second parser alone therefore produced errors or aborts on 47/308 (15.3%). These fixture frequencies are not estimates of prevalence in deployments.

The author's report actually lists eight choices.

1. Agree on a conservative leading marker and mapping, including the front-matter ambiguity. Document the YAML fallback in §7 and fix the marker/key recognition above.
2. Agree on the observable `-l` rule. The current whole-stream read still waits for EOF. The passing late-error test establishes the exit status only. Document this latency or make the selector incremental before promising early input termination.
3. Keep the sequence indicator when deleting the first key and siblings survive. A line containing only a dash and separation, followed by a deeper mapping, is valid YAML. With no surviving children it is also valid, but denotes null. Preserve sequence length in byte mode and document this consequence. Select the sequence item itself to remove the item.
4. Agree on one JSON/YAML output per surviving input document and omitting empty documents. Apply §8 framing across the entire invocation and reject a second TOML document.
5. Reject the second parser. Add an optional event consumer at the existing scanner/selection boundary carrying document start/end, collection open/close, key/value role, byte span, decoded scalar, style, tag, anchor and alias. The selector can remain range-based. In conversion mode, replay the engine with the selected ranges, retain ancestor containers and selected nodes, and index anchored spans for deferred resolution. Materialize referenced anchors lazily. Use the document-end event to commit output. This avoids a second grammar and the full-stream DOM. In the type probe, yes/no/on/off, 1_000 and an ISO date stayed strings, 0o17 became 15 and ~ became null. Alias expansion kept the literal merge key and its mapping value.
6. Agree on stringifying scalar keys and diagnosing selected collection keys. Apply it when a selection lands inside the key too. Unselected collection keys need no conversion.
7. Agree on an expansion budget. The existing nested-alias integration check passed in the 0.07-second structured CLI test group with exit 2, empty stdout and a “too large” diagnostic. A node count is not a byte ceiling. Include scalar/key byte costs if the advertised limit is memory.
8. Agree on whole-stream fallback for any backslash. Its cost is bounded by the ordinary engine path and the differential found no missed selections.

## Release performance

Three sequential, warm-file runs per condition on the existing 250,000,124-byte records.yaml, stdout discarded. Times are medians, RSS from macOS wait4. For an absent literal, default count took 0.066 s versus 1.343 s strict (20.3× faster). For a present literal, default took 1.422 s versus 1.409 s strict (0.99× throughput). Selection peaked at 253,198,336 bytes (1.013× file size). These ratios compare modes at this commit.

## Reproducible differential

Run from the checkout root with Python 3 after the release build.

```python
import random,re,subprocess as s,collections,pathlib
b='target/release/sect'
def run(d,*args):
 p=s.run([b,*args],input=d,capture_output=True)
 return p.returncode,p.stdout,p.stderr
rng=random.Random(920)
base=['plain: foo\n  bar',"q: 'foo\n  bar'","q: 'don''t'",'q: "foo\n  bar"','plain: foo\tbar','a: &a [~]\nb: *a\nc: {<<: *a}','? [a, b]\n: !local val','q: CAFÉ','q:','q: [foo, # comment\n    bar]','q: "foo\\u0020bar"']+[f'q: {s}{h}\n  foo\n  bar\n' for s in '|>' for h in ('','+','-','2','2+','+2','2-','-2','1','9')]
for n in range(500):
 v=('---\n# guard0\n'+rng.choice(base).replace('  foo\n  bar','         foo\n         bar')+'\n---\nfinal: onlyonce\n').encode()
 if n%2:v=v.replace(b'\n',b'\r\n')
 p=rng.choice(['foo bar','foo\nbar',"don't",'café','^$','[ab]','^foo','foo\tbar','~',r'\*a','onlyonce','_foo_','.*','<<'])
 args=['-f','yaml']+rng.choice([[],['-k'],['-V']])+rng.choice([[],['-v'],['-c'],['-p'],['-t']])+rng.choice([[],['-i'],['-F'],['--cisco']])+['-e',p]+rng.choice([[],['-e','xyz']])
 a=run(v,*args); c=run(v,'--strict',*args); f=run(v.replace(b'guard0',b'guar\\0'),*args)
 assert a==c and a[0]!=2 and a==(f[0],f[1].replace(b'guar\\0',b'guard0'),f[2]),(n,v,args,a,c,f)
print('500 differential passed',flush=True)
```
