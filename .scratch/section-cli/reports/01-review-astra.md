# Issue 01 review — Astra

**Choose Sol. Ranking: Sol, Neon, Opus.** Sol has no blocker. Three reasons decide the choice.

1. Sol preserves byte-regex semantics, exact tab-stop ordering across its accepted numeric range, and unread stdin after a range ends. Opus changes valid regex results. Both competitors lose descendants at large tab widths.
2. Sol puts the four stages in roughly 800 lines of source. Its range visitor, section union and per-file sink each have one job. This matters when adding a second engine or a decoder that can fail after producing valid bytes.
3. Its scanner borrows complete lines, scans each new fragment once for LF and avoids retaining raw block bytes in section-count mode. Sparse matches still cost a visit per line. Opus has the best bulk search and output design, but its line-specific regex transformations would have to be disentangled before using the matcher for structured values.

Neon ranks second for keeping the canonical byte regex separate from its optional chunk prefilter. Opus ranks third because its optimized matcher already gives a different answer on ordinary-sized input and its parent engine can accumulate arbitrarily many lines before any block starts. This ranking concerns the foundation for issues 02, 03 and 05. No timings were collected.

## Defects

Counts are per distinct issue below. The unspecified semantics of inverted counts and repeated stdin are excluded. Locations are relative to the named worktree. Commands use its release binary as `sect`. Fixtures are `printf x >a; printf 'x\r\n' >b; printf z >c; mkdir dir`, with no file named `missing`.

| Candidate | Severity | File and line | Failure and evidence |
|---|---|---|---|
| Sol | minor | src/text.rs:302 | An input error bypasses the final block sweep. The nonblocking stdin probe below returns 2 with no stdout, although both complete lines already form a selected parent block. Preserve that prefix when introducing the issue 03 decoder. |
| Neon | major | src/text.rs:42 | On this 64-bit target, `printf '\tx\n\t y\n' \| sect --tab-width=18446744073709551615 x` loses the child. Column arithmetic wraps in release and can panic with overflow checks enabled. |
| Neon | major | src/text.rs:81 | On a long line arriving in small pipe writes, each successful read searches the whole accumulated prefix backwards for LF. With fixed-size reads, total bytes scanned grow quadratically. Search only the newly filled region. |
| Neon | minor | src/lib.rs:148 | A sink write failure during processing is reported as an input error and later files are still read. The same undifferentiated error type treats an input-side BrokenPipe as successful output closure. Propagate separate input/output errors as in Sol. |
| Neon | minor | src/text.rs:77 | A midstream input error drops a selected buffered block. See nonblocking stdin probe. |
| Neon | minor | src/sink.rs:46 | `sect -c --no-filename x a b` prints bare counts. Section 4.5 specifies FILE:COUNT for multiple files and section 5 describes suppression of headers. |
| Neon | minor | src/config.rs:159 | `sect --help=junk` prints help and succeeds. The valueless flag accepts an attached argument. |
| Neon | minor | src/config.rs:40 | Lossy path conversion makes distinct Unix filename bytes indistinguishable in headers and count labels. Source finding. On a filesystem accepting non-UTF-8 names, use two files named with hex FF and FE after the same prefix and run `sect -c x file1 file2` with their actual byte names. |
| Opus | major | src/matcher.rs:71 | `printf 'z\rx\ny\n' \| sect '(?R)^x'` prints the first line. `printf 'x\ry\n' \| sect '(?R)x$'` also selects. Without explicit multiline mode, these anchors are line-content boundaries. A lone interior CR is data under 4.1. Opus forces multiline even in the canonical matcher. Reproduces with `--include '(?R)^x'` too. |
| Opus | major | src/text.rs:474 | Every leading blank gets a BlockLine and its bytes are retained at chunk end (line 497). A stream of blank lines under `-p x` grows memory without any top-level block. In inverted mode output is also unnecessarily delayed. Drop or emit leading blanks immediately. |
| Opus | minor | src/lines.rs:33 | Same maximum-width command as Neon loses the child. Saturation prevents a panic but makes distinct columns equal. |
| Opus | minor | src/sink.rs:209 | `sect --no-filename x a b` inserts an LF after a. Actual bytes are `x\nx\r\n`; literal concatenation is `xx\r\n`. The inter-file header layout has been suppressed. |
| Opus | minor | src/lib.rs:113 | Same bare-count result as Neon with `-c --no-filename`. |
| Opus | minor | src/cli.rs:151 | Same attached help argument accepted as Neon. |
| Opus | minor | src/lib.rs:40 | An unwritable stderr triggers a panic in the usage-error handler. With the closed-reader probe below, the release process terminated with SIGABRT. The others returned 2. |
| Opus | minor | src/lib.rs:132 | Same lossy Unix header/count filename issue as Neon. |

**Totals:** Sol 1 minor. Neon 2 major + 5 minor = 7. Opus 2 major + 6 minor = 8. No blockers. Partial output on read failure and the two header interactions deserve explicit contract language. Their severity here reflects the existing output rules and the next issue's valid-prefix requirement.

To reproduce the two error-path probes on Unix, set `SECT` to an absolute binary path and run:

```python
import os, subprocess
exe = os.environ["SECT"]
r, w = os.pipe()
os.set_blocking(r, False)
os.write(w, b"r\n x\n")  # keep writer open; next read returns EAGAIN
p = subprocess.run([exe, "-p", "x"], stdin=r, capture_output=True)
print(p.returncode, p.stdout, p.stderr)
os.close(r)
os.close(w)
r, w = os.pipe()
os.close(r)
print(subprocess.run([exe, "--bad"], stderr=w).returncode)
os.close(w)
```

## Release-binary checks

- `sect x a c b` gave headers for a and b only, with an empty line after a's unterminated output. `sect x a missing dir b` diagnosed both bad operands, printed both good selections, and exited 2. `sect -c x a c dir missing b` printed `a:1\nc:0\nb:1\n` and exited 2 in all three. Opus strips the OS error number and capitalizes “Is a directory.” The other two retain the number on the missing-file error.
- `printf x | sect x - a` labels stdin `-` in Sol and Neon and `(standard input)` in Opus. `printf 'x\ny\n' | sect --until=x - -` emits two headers and both lines on Sol. Opus and Neon emit only x because the first reader discards the rest of the chunk. The bytes lost depend on read boundaries.
- `printf '\377\r\n \200' | sect -n '(?-u:\xFF)$'` gave hex `31 3a ff 0d 0a 32 2d 20 80` everywhere. This checks invalid UTF-8, CRLF matching, numbered descendant output and missing final LF together.
- Each binary copied a 100 MiB file consisting solely of x bytes with `sect '^x' big >out`. All three exited 0 and `cmp big out` succeeded. On a file containing 400,000 copies of `x\n`, each producer in `sect x lines | head -1` exited 0 with empty stderr. These were sequential correctness probes.
- `printf 'r\n x\nz' | sect -vp x` produced z. `printf %s -x | sect -- -x` produced -x. Empty stdin with `sect x` returned 1 and no output. `--bad` and missing-value `--include` returned 2 everywhere. Opus adds a help hint to both diagnostics. Long attached values worked for range and tab width.
- On `\nq`, `sect --include=` returned both lines, while `sect -n ''` returned only `2:q`. On `w\nx\ny\nx\nz`, `sect --begin=x --until=x` returned `x\ny\nx\n` in all three. Width 1 worked; 0, -1 and 2^64 were rejected in all three. Width 2^64−1 is in the defect table.

## Design, hot path and next tasks

All three have two minimal binary entry points, a plain parsed configuration, precompiled matchers and a shared buffered sink on locked stdout. None contains unsafe code or requires an unguarded Unix-only production API. Neon additionally forbids unsafe code at crate level. This was a macOS source and binary review. Windows execution and cross-compilation were not repeated. In Sol, the matcher's single-expression unwrap follows a length check, and ancestor indices refer to already pushed headers. The range and matcher expects in the other engines generally follow state invariants. The concrete overflow and stderr abort above are the user-triggerable panic hazards identified.

| | Sol | Neon | Opus |
|---|---|---|---|
| Default path | Borrows lines from fill_buf, memchr_iter for LF, reusable partial-line and pending-blank vectors. Computes indentation, then tests a line unless already covered and unmarked. Single literals use memmem or anchored byte comparisons. One sink call per emitted line. | 256 KiB reusable read/write buffers. Whole-chunk fixed-string or multiline-regex prefilter when eligible, candidate line rechecked. Regex chunks containing CR, inline flags and empty-matching expressions fall back. Repeated ancestor-stack searches in parent mode and a 250-line process_chunk increase cost and maintenance. | Skips unselected regions with a chunk search, batches selected lines into single writes, caches next match and falls back on absolute anchors. May scan for CR, confirm on line content and count LF for numbering. Custom HIR rewriting replaces the requested high-level byte regex API. |
| Long lines and parent blocks | Partial lines append only newly read bytes. A 1 GB block under -p can retain ~1 GB of bytes plus a header per nonblank line, ancestor indices and vector spare capacity. Count-only omits raw bytes. | Grows and zero-fills the read buffer geometrically; retains its capacity for subsequent operands. A 1 GB block can retain ~1 GB plus one record per line including blanks and the stack. Count-only can still copy block bytes. | Doubles the read buffer but searches only newly read bytes. Borrows current-chunk block bytes, owns crossing blocks. A 1 GB crossing block needs ~1 GB plus per-line records and stack even for counts. |
| Color, recursion and filename-only output | Add span lookup to Matcher, request marks for color as well as numbering, and replace operand-count checks in FileSink with walk-aware settings. Add an early-stop return to the visitor for -l. | Sink already advertises needs_match_flag and can_bulk_emit; both must account for color. Move traversal above the duplicated stdin/file loops and route early-stop through the chunk processor. | Sink accepts runs, already tests terminal status. Separate need for match marks from line numbering so plain runs stay cheap; add a stop result at the first qualifying line. Operand loop can host the walker. |
| UTF-16 and Cisco | Wrap BufRead before range scanning and finalize the block on decode failure. Apply translation before the literal optimizer in the shared compile closure. | Wrap Read before run_reader; fix typed error propagation and valid-prefix finalization. Translate before constructing both regex and prefilter. | Wrap Read before process; already finalizes the engine on read errors. Translate before HIR generation. Retain a canonical, unmodified matcher for future scalar strings, including decoded LF. |
| Structured source ranges | Save the requested format in Config (currently discarded). Adapt ordered source ranges into calls to section and line with source line numbers. Add span metadata for matches that start mid-line or came from unescaping. | Already retains Format and offers slice input and a shared line sink. Adapt ranges to lines, separate selected-member count from physical lines, bypass text prefilters for structured values. | Already retains Format and supports raw runs. Split the whole-line sink assumption for inline members, and split text-only LF removal from scalar matching. An escaped JSON newline becomes an actual LF in the value given to the matcher. |

No design allocates a fresh string per ordinary input line. All retain high-water capacities while processing an input. Peak block memory depends heavily on line count, vector capacity and longest line, so “1 GB block” is not a 1 GB RSS bound. No 1 GB job was run. Sol and Neon use lexopt, memchr and regex. Opus depends directly on regex-automata and regex-syntax in place of regex; this buys control over chunk search at the cost of implementing line equivalence itself.

**Tests and ideas to take.** Keep Sol's byte-exact integration tests. Adopt Opus's committed model harness in tests/model.rs and its run-oriented sink fast path (src/sink.rs:132), with a reference matcher independent of the production compiler. Opus's model currently constructs the production Matcher at tests/model.rs:68, so it cannot independently validate its regex interpretation. Take Neon's chunk-size matrix (src/text.rs:1015), sink capability methods (src/sink.rs:74) and crate-level unsafe prohibition. Its reference and processor share the line matcher, so add byte-regex oracle cases separately. Sol's reported offline oracle lives under target and does not provide a committed regression test. The supplied conformance, clippy and fmt results were accepted as given.

## Contract decisions to record

- Use the literal operand `-` as the stdin label. Multiple `-` operands share one cursor. Stopping at --until leaves the next logical line for the next operand.
- With --no-filename, concatenate selected bytes unchanged. With headers, finish an unterminated output line and insert the one empty separator line. Keep FILE:COUNT for every successfully read operand, including zero, whenever multiple files were requested.
- On an input or decode failure, emit the selection determined by complete valid lines read so far, report the error and continue with later operands. Specify whether to emit a partial count; I suggest omitting it so it cannot be mistaken for a complete count.
- For -v -c with a section pattern, count maximal positively selected sections, consistent with 4.5. If counting emitted lines is preferred, state how include/exclude affect it. This choice did not affect the ranking.
- Define accepted tab widths and require exact column ordering for all accepted values. Require usage errors for attached values on valueless long options. On Unix, copy original operand bytes for header and count labels.
- State the streaming bound as fixed buffers plus the longest unfinished line and unresolved blank run; for parent/top permit one current block plus metadata proportional to its lines. Leading blanks have no possible parent and need no queue in parent/top mode.
