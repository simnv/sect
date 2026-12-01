# Issue 05 JSON engine review

**Verdict — accept with fixes.** At commit `5ba0be7`, the walker returned the expected original byte ranges, including on partial documents and at one million levels. I found two defects against the written contract. Neither requires changing the scope or range model.

| Severity | File and line | Reproducing input and observed effect | Proposed fix |
|---|---|---|---|
| Major | `src/json.rs:111` | A scalar consisting of 4,301 nines returns an error at offset 4,301 and no selection. At 4,300 digits the entire scalar matches. The same cap applies to the integer part of a decimal. Issue 09 would report a parse failure and discard all subsequent matches in the document. | Recognize the JSON number grammar directly on the byte slice, accepting arbitrarily long digit runs. Upstreaming the change to jiter’s range reader would preserve the cursor API. No numeric conversion is needed. |
| Major | `src/json.rs:99`, also `src/json.rs:134` for keys | With keys only, an array containing a single string made of 4,194,304 escaped newlines returns zero hits and zero members. Nevertheless `known_str` decodes the whole 4 MiB value into jiter’s tape before the values flag is tested. Peak scratch grows with token length at constant depth and zero result. A very large ignored field therefore imposes a second large allocation. | For disabled token kinds, validate strings and obtain their source extent without materializing decoded bytes. Preserve validation of UTF-8 and surrogate pairs. For enabled kinds, document the scratch required by the callback contract below. |

## Independent checks

The candidate’s seven JSON unit tests and five ordinary JSON integration tests passed. I used the independent timing below in place of its ignored throughput test.

I built a release probe from a temporary copy. It called the public entry point and ran `Selection::check` on every result. An independent Python reference used `JSONDecoder.raw_decode` at each source token, recorded its start and end while walking punctuation and whitespace, then computed members from ancestor spans. Reading each key occurrence in source order preserved duplicates. I compared both lists of byte offsets, including quotes and interior whitespace. A separator or indentation byte mistakenly included at either end would fail the comparison.

- Seed 4977, 400 generated compact or indented documents, all three scopes, keys only, values only and both. Cases included root scalars, empty containers, arrays of arrays and matches at multiple depths. The explicit duplicate-key fixture included escaped quotes, surrogate pairs, escaped newlines and a key selecting a subtree with other hits. All expected ranges agreed.
- I truncated the duplicate-key fixture at every byte. For each scope and token mode I checked the exact completed ranges against the reference, plus every retained token hit. A half-open member range ending **at** the error offset survives. A selected container still open at the error contributes no range. Completed inner selections can survive under Own. Trailing garbage, NUL and malformed UTF-8 after a completed object kept the member and reported the first trailing byte. Malformed strings, raw NUL inside a string, and lone high and low surrogates after a matched item preserved its selection.
- At both 10,000 and 1,000,000 nested array levels, a single matching string produced its quoted span under Own, the innermost containing array under Parent, and the sole top-level item under Top. Keys only returned empty. All 4,477 calls in the main probe passed. Another 6,000 byte mutations agreed with Python on acceptance after applying the engine’s Unicode-scalar policy.
- The explicit frame vector avoids recursive descent and recursive destruction. I found no reachable bounds panic or integer overflow in the walker. The backwards indexing at `src/json.rs:149` relies on jiter having successfully consumed both the quoted key and its colon. On that path a closing quote bounds the backwards whitespace scan. Each selected descendant is popped at most once. Error cleanup walks sorted members and hits monotonically.

## Throughput and proposed gains

Release build on this machine, 600,000 copies of the candidate benchmark row in one array, including its escaped note. The literal was absent. Values below are medians of five in-memory passes per configuration, in decimal MB/s.

| Operation | MB/s |
|---|---:|
| jiter whole-document skip and finish | 1,583 |
| Engine traversal, both token kinds disabled | 1,020 |
| Engine traversal, both enabled, callback returns false | 869 |
| Engine traversal, both enabled, candidate benchmark’s literal matcher | 622 |

The reported 715 MB/s is plausible. This comparison attributes about 61% of the full run time to traversal and decoding already present with matching disabled, on this workload. Callback dispatch and matching together account for the remainder. These are elapsed-time differences between configurations. The jiter skip path does less work and has its own depth limit. The measurements establish neither a universal jiter ceiling nor a 2 GB/s replacement. I did not time jq. Its cited 100–300 MB/s range is a different workload unless parsing, selection and output are matched.

Start with validation-only handling of disabled token kinds. For sparse matches on compact objects, benchmark delaying the two whitespace scans at `src/json.rs:145` until a member start is needed. Preserve the separator position for containers that a descendant can select later. Measure a mandatory-literal token precheck against the real matcher before changing the callback interface.

Issue 09 owns the compiled pattern and can prove that some literals are mandatory. The engine receives an opaque predicate. A raw miss for A still matches a decoded Unicode escape spelling A, and a document containing no match can still have a reportable syntax error. A safe document precheck can suppress matcher calls when the mandatory bytes and all backslashes are absent under compatible case semantics. It must still validate the complete document, including each JSON Lines record. A memchr-only scan that skips validation measures different behavior. The benchmark row itself contains a backslash in every record, so this simple precheck would never eliminate a pass there.

## Contract gaps

- Specify numbers as validated lexical tokens with no digit-count or exponent-magnitude cap. Exact source output and matching as written require no bigint allocation.
- Specify UTF-8 with escapes decoding to Unicode scalar values. Reject an unpaired surrogate with a source-position diagnostic even when that token kind is disabled. A valid pair forms one decoded character for matching and retains the original escape bytes for printing. Replacement characters would silently change which patterns match.
- State the single-pass memory bound as depth, completed and provisional selections, plus the largest enabled escaped token. The contiguous decoded-slice callback needs that last term for arbitrary predicates. Top scope on a truncated array may have accumulated many provisional hits that are discarded on error. A bound based only on the final result omits them.
