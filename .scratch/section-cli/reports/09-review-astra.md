# Issue 09 review

**Verdict — reject.** At `5460657` the prefilter silently drops a member of a valid XML document. Strict mode misses the same member. The release build and the existing Cargo test suite passed. The review covers the diff from `3d1c411`. All commands below use the local release binary. Counts are **1 blocker, 8 major, 1 minor**.

## Defects

Inputs in the table are stdin unless a file is specified. In examples spanning lines, `\n` denotes LF.

| Severity | File and line | Reproduction, impact and fix |
|---|---|---|
| Blocker | src/prefilter.rs:265 | Feed `<r>&#0000000000000065;</r>` to `sect -f xml A`. Both default and strict exit 1 with empty output. The equivalent `.*A.*` prints the element and exits 0. XML allows leading zeroes, but the prefilter searches only 12 bytes for the semicolon. Share the engine's reference semantics or conservatively admit long numeric references. Cover decimal and hex in attributes and text with an engine-only oracle. |
| Major | src/detect.rs:192 | Feed `b'[\n' + b'1,\n'*6000 + b'needle\n'` to `sect needle`. Auto commits to JSON on a prefix and exits 2 with no stdout. Text prints the final line and exits 0. An incomplete value at the 16 KiB limit is insufficient evidence under §6. Return text and replay the entire prefix. |
| Major | src/detect.rs:114 | `<note to self: needle\n` with `sect needle` exits 2, losing the matching line. A space after a name triggers XML before there is an opening tag. Require a complete syntactically plausible start tag within the window. |
| Major | src/structured.rs:571 | `sect -f jsonl --strict -l hit` on `{"hit":0}\nBAD\n` prints the name and exits 0 with empty stderr. A matching record suppresses validation of all later records. Continue validating after the sink has emitted the name, including later chunks, and return 2 for the bad record. |
| Major | src/structured.rs:620 | `sect -f xml x` on `<?xml-stylesheet encoding="madeup"?><x/>` exits 2 with an unknown-declaration-encoding diagnostic. This valid processing instruction cannot declare the document encoding. Check the target boundary after `xml` before scanning attributes. |
| Major | src/emit.rs:216 | `sect -f xml -v a` on `<r><a/>, text</r>` emits `<r>text</r>`, deleting the first two characters of the surviving text node. Commas have no separator role in XML. Pass format-specific separator rules to inversion and expansion. Positive selection also absorbs the sibling comma on `<r>\n<a/>,\n</r>`. |
| Major | src/emit.rs:34 | Run `sect 1 file.json >/dev/null` on a single-line array of 50k, 100k and 200k ones. Elapsed times were 0.046, 0.166 and 0.649 s. Each member searches back to the same start of line. Cache line boundaries across ordered members for selection and inversion. |
| Major | src/emit.rs:155 | Run `sect -k x file.json >/dev/null` on `{"x":"…"}` containing 250 million ASCII `a` characters. Peak RSS was 503,005,184 bytes. The one hit adds only one range, but the emitter copies its whole member to append LF. Send borrowed bytes and a separate terminator through the sink. Handle padding similarly. |
| Major | src/structured.rs:255 | Start `sect -f jsonl --line-buffered 1`, write and flush `1\n`, and keep stdin open. No stdout appeared during a one-second wait. Closing stdin immediately produced `1\n`. The unconditional four-byte BOM read blocks on a complete short record. Stop probing as soon as the existing bytes rule out a BOM. |
| Minor | src/detect.rs:89 | A complete JSON string `"\u00e9"` with `sect -V é` exits 1. Explicit JSON prints the source string and exits 0. Section 6 includes complete JSON values. Recognize standalone string/scalar documents at EOF, or explicitly narrow the spec to objects and arrays and document the effect on scalar-first JSON Lines. |

## Validation

The 600-case differential below compared stdout, stderr and status in separate release-binary processes. All pairs agreed. The existing 6,000-case property also passed. Default/strict agreement alone misses the XML blocker because both call the same prefilter and strict substitutes an always-false matcher on a rejected candidate (src/structured.rs:355).

Separate positive probes matched a JSON surrogate pair followed by an escaped slash, XML CDATA, a folded TOML string, CP1251 JSON, and a literal split across the decoded 64 KiB boundary in both JSON modes. A byte-at-a-time auto JSON Lines pipe produced output after its second LF while still open. Recursive traversal printed sorted headers for JSON, text and XML and skipped a NUL-containing JSON file. Closing the output pipe yielded status 0. A concurrent truncation probe completed without a crash and returned the pre-truncation count. The outcome of that race is timing-dependent.

On UTF-8-BOM JSON Lines with CRLF, a bad second record `{"é":?}` reported line 2, column 6, and the good records on either side printed with prefixes `1:` and `3:`. Exit status was 2. Existing conformance and integration tests also exercised precedence, text replay, range options, line expansion, padding, adjacent/nested selections, counts, filters, color and output encodings. The source-byte property covers undecorated output. Its allowance for added whitespace is permissive, so the exact-byte emitter fixtures matter.

With 250 MB sparse-match benchmark files, default/strict JSON took 0.464/0.438 s and peaked at 253.1/253.1 MB RSS. JSON Lines took 0.110/0.567 s (5.2× speedup) and peaked at 3.34/3.49 MB. On a 25 MB record-aligned prefix RSS was 3.36/3.42 MB. These are local single-run elapsed times and process peaks measured with wait4. JSON Lines memory scales with the longest record. The sparse JSON fixture does not exercise the large-member copy.

## Specification decisions

| Author's choice | Review ruling |
|---|---|
| 1. Prefilter and errors | Agree with ruling C. Require selection equivalence to a full engine on every valid input, including encoded spellings. |
| 2. Key/value flags | Agree. Reject simultaneous restrictions. Ignore structured switches for inputs routed to text. |
| 3. Filters alone | Agree with line passthrough for ordinary runs. Explicit structured format plus strict should validate while applying filters. Today `sect -f xml --strict --include .` passes `<broken` with status 0. If passthrough must take priority, state the exception in the strict option itself. |
| 4. Truncated JSON | Agree. Apply the same complete-evidence rule when the window fills. |
| 5. JSON Lines sniff | Agree on two complete nonblank records. Document the first-record shape if restricted. Explicit JSON Lines should release each complete record immediately with line buffering. |
| 6. Empty documents | Agree with treating empty/whitespace input as zero members. State this explicit validation exception even for forced JSON/XML. Preserve surviving whitespace for inversion. |
| 7. Blank records | Agree. Ignore them for matching and validation, preserve them for inversion and original line numbering. |
| 8. Inverted parse error | Agree. Emit the surviving prefix through the last complete line before the error. Resume after a bad JSON Lines record. |
| 9. Count on parse error | Agree. Count completed selections and return 2. For inversion, count surviving output lines under §4.5. |
| 10. Error positions | Agree. Use one-based decoded character positions after the initial BOM. |
| 11. Inverted complete lines | Preserve line layout where possible. If removing the final JSON sibling leaves a dangling comma on the previous line, remove that comma alone. For example, removing b from a pretty two-key object should leave valid JSON. Preserve character data in XML. Specify punctuation ownership by format. |
| 12. XML declaration | Agree with an error for an unknown declared encoding and preserving original source spelling on output. Restrict lookup to the actual declaration. State the ASCII-readable UTF-16 exception and option/BOM precedence. |
| 13. Extensions | Agree with ASCII case-insensitive extensions taking priority over sniffing. |
| 14. Whole document read | Agree. Reading into an owned buffer handles changing file sizes. The emitter should borrow that buffer. |

**Proposed strict wording.** For inputs routed to a structured format, validate the entire document or every nonblank JSON Lines record, including after a file name has been printed by `-l`. Report syntax errors and return status 2. With line filters alone, retain line-filter output semantics and validate the structured input. Empty and whitespace-only inputs have no members. In ordinary mode the implementation may skip parsing a document or record when it proves no decoded key or value eligible for this search can match. A skipped input can suppress a syntax diagnostic. Both modes must produce the full engine's selections on valid inputs.

## Reproducible differential

Run this Python script from the repository root after the release build.

```python
import subprocess as s, random,json, html, tempfile,time,select,os
B='target/release/sect'
def run(a,d):
 p=s.run([B,*a],input=d,capture_output=True);return p.returncode,p.stdout,p.stderr
r=random.Random(9046); patterns=[['-e',p] for p in ['ab|é','[αéA]','(?i)abc','^ab','b$','','x*','😀','/', 'absent','^$','ab/c']]+[['-F','a.b'],['--cisco','_ab_'],['-e','α','-e','ab']]
for j in range(600):
 vals=r.choices(['é','α','😀','ab','ab/c','abc','a.b','', 'A','a&b',' / '],k=5);fmt=r.choice(['json','jsonl','xml','toml']);k,v,*rest=vals
 if fmt=='xml':d='<r>'+''.join('<v a="'+html.escape(x)+'">'+''.join('&#'+str(ord(c))+';' for c in x)+'</v>' for x in vals)+'</r>'
 elif fmt=='toml':d='\n'.join('k%d = '%i+json.dumps(x,ensure_ascii=False) for i,x in enumerate(vals))
 elif fmt=='jsonl':d='\n'.join(json.dumps({x:v}) for x in vals)
 else:d=json.dumps({k:[v,rest]},ensure_ascii=r.choice([True,False])).replace('/','\\/')
 a=['-f',fmt,*r.choice([[],['-k'],['-V']]),*r.choice([[],['-v'],['-c'],['-vc'],['-l'],['-pp'],['--parent=3'],['-t']]),*r.choice(patterns)]
 d=d.encode();assert run(a,d)==run(['--strict',*a],d),(a,d)
print('600 pairs passed')
```
