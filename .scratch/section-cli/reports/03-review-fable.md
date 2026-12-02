# Review of issue 03 (encodings, Cisco regex dialect)

Reviewer: Fable. Scope: `650e2d9..2f3f235` on `main`. No code was changed.

## Verdict

**Accept with fixes.** No blocker. 2 major defects, 6 minor defects. Both major defects are in `--output-encoding same`. The decoder, the encoders, the Cisco translation and the byte path are correct in all tests that I ran.

## What was tested

Release binaries of both commits were built outside the repository (`git archive` to `/tmp/sect-rev`). The reference was the system `iconv` of macOS.

| Area | Result |
|---|---|
| `cargo test` (83 tests), `clippy -D warnings`, `fmt --check` on `2f3f235` | Clean |
| 16 encoding cases (UTF-16 LE/BE: forced without mark, forced with mark, auto with mark; cp1251, koi8-r, cp866, latin1, shift_jis, euc-jp, gbk, gb18030, big5, euc-kr). 15 option sets each (`PATTERN`, `-n`, `-c`, `-p`, `-pp`, `-t`, `-v`, `-v -c`, `--include`, `--exclude`, `--begin`/`--until`, `-i`), file and stdin, compared with the UTF-8 run | All equal (stdout, stderr, exit code) |
| Explicit `--output-encoding NAME` compared with `iconv` of the UTF-8 output (`PATTERN`, `-n -p`, `-c`) | All equal |
| Round trip with `--output-encoding same` | Byte-equal for 14 of 16 cases. Not equal for forced UTF-16 LE/BE without a mark (defect 2) |
| Input split in two writes at each byte position (surrogate pairs and multi-byte sequences included), and 5 runs with random pieces of 1 to 5 bytes, for each encoding | All equal |
| Invalid sequences, lone surrogates, odd byte count, one byte, mark only, CRLF in UTF-16, empty input | Correct. U+FFFD for invalid data, error and exit code 2 for the odd byte after the valid part |
| Headers, counts, `-n` prefixes in UTF-16 and cp1251 output | Encoded correctly |
| Unmappable characters (cp1251, windows-1252, iso-2022-jp, x-user-defined) | `?`. ISO-2022-JP returns to ASCII before `?` |
| Closed output pipe (`head -1`, `head -c 20`) with decoder and with encoder | Quiet, exit code 0 |
| Read error in the middle (TCP reset on stdin) on the byte path, UTF-16, cp1251 with `same`, `-c`, two `-` operands | Complete lines and held `-p`/`-t` block printed, then the error, exit code 2. No count line (spec 4.5) |
| Memory: 256 MB UTF-16 file, 6 option sets | 3.2 to 3.4 MiB peak for all. A 50 MB line with no LF uses 72 MiB on the decode path and on the byte path (equal) |
| `--cisco`: 742 patterns (42 fixed, 700 random with escapes, classes with `]` first, ranges, nested classes, nested and named groups, all quantifiers) × LF and CRLF input × 4 option forms, compared with a reference translation written in Python | 0 differences |
| `--cisco` by hand: `_*`, `_+`, `_?`, `_{2}`, `^_`, `_$`, `(?x)` with comments, `-i`, all four line filters, `-F` conflict in both orders, 3000 `_`, `(_{100}){100}` | Correct |
| Byte-path speed, 250 MB, 12 cases, 11 interleaved rounds | Ratio new/base of the medians: 0.88 to 1.12, no direction. No regression |

## Defects

| # | Severity | Place | Evidence | Problem |
|---|---|---|---|---|
| 1 | major | `src/encoding/output.rs:91-138` with `src/encoding/input.rs:66` | `printf 'router \xe6\n' \| sect --output-encoding same router \| xxd` gives `726f 7574 6572 20ef bfbd 0a` | `same` on byte-path input (no mark, no `--encoding`) validates the bytes as UTF-8. Each non-ASCII byte of a legacy file becomes U+FFFD, exit code 0. The option that must keep the encoding of the input destroys the data. The code follows the letter of spec 5.1 ("byte-path input is UTF-8"), so the rule must change first. See gap A. |
| 2 | major | `src/encoding/output.rs:52-57` | `printf 'a\0\n\0' \| sect --encoding utf-16le --output-encoding same a \| xxd` gives `fffe 6100 0a00` | `same` adds a byte-order mark to UTF-16 input that had none. The round trip is not byte-equal. Spec 5.1 says "UTF-16 output starts with a byte-order mark"; that sentence is correct for a named output encoding but not for `same`. See gap B. |
| 3 | minor | `src/encoding/input.rs:36-42` | `printf '\xfe\xff\0a\0\n' \| sect --encoding utf-16 .` gives `efbf bee6 8480 e0a8 80`, exit code 0 | The WHATWG label `utf-16` is UTF-16LE. On a file with a big-endian mark the result is wrong text with no error. `iconv -f UTF-16` obeys the mark. The same input with no option is correct. See decision 1. |
| 4 | minor | `src/lib.rs:186-209`, `src/encoding/output.rs:34-63` | `sect --output-encoding same router nolf.txt le.txt \| xxd` gives `...6e6f 6c66 fffe 0a00 0a00 3d00...` | With `same` and inputs of different encodings, the LF that completes the last line of file 1 and the empty separator line are written in the encoding of file 2 (after its mark). Under the author's own rule ("per input") the completing LF belongs to file 1. See decision 2. |
| 5 | minor | `src/encoding/input.rs:31-32` | `printf '\xef\xbb\xbfabc\n' \| sect --encoding cp1251 '^abc'` gives exit code 1 | With a forced legacy encoding the first bytes are not examined. A UTF-8 mark becomes the text `п»ї`, and `^` patterns fail on line 1. Acceptable if the rule is written (decision 1), but it surprises. |
| 6 | minor | `src/lib.rs:84-89`, `src/cisco.rs:7-10` | `sect --cisco '_\p{Foo}' </dev/null` prints `(?:^\|$\|[\x20,{}()])\p{Foo}` in the error | Syntax errors are found by the first parse and show the pattern of the user. Errors of the second stage (unknown Unicode property, size limit) show the translated pattern. Fix: on a compile error with `--cisco`, print the original pattern and only the `error:` line. |
| 7 | minor | `src/encoding/input.rs:157-161` | By reading | The result of `decode_to_utf8` is checked only with `debug_assert`. The capacity (`4 * CHUNK + 32`) is sufficient for all current encodings (worst case 3 bytes for each input byte), so there is no failure today. But in a release build a wrong assumption gives silent loss of input. Fix: loop while the result is `OutputFull`, or use `assert`. |
| 8 | minor | `src/encoding.rs:20-33`, `src/cli.rs:193-199` | `sect --output-encoding nope x` | The error for `--output-encoding` lists the names but not `same`. The list contains `replacement`, which is useless as input (all input becomes one U+FFFD) and is silently UTF-8 as output. Fix: add `same` to the message of `--output-encoding`; remove `replacement` from the list (or reject it). |

No panic path was found. `expect` at `output.rs:126` and `unwrap` at `cisco.rs:16` cannot fail by construction.

## The byte path (item 3)

Proof by reading:

- `lib.rs:147-166`: without `--output-encoding`, the sink type is `Sink<BufWriter<StdoutLock>>`, the same type as before. `encoding::Writer` is not in the type, so no encoder code is in the write path. The two closures are empty and are inlined.
- `input.rs:30-50`, `65-68`: with no `--encoding` (or `--encoding utf-8`) and no UTF-16 mark, `self.decoder` stays `None` and the input goes to `Text::process_prefetched` with the original reader. No `Decode` is allocated.
- The only added work is `probe`: one `read` of 1 byte into the read buffer of the text engine (up to 3 reads if the first bytes look like a mark). No copy: the engine continues in the same buffer (`text.rs:83-108`).

The speed measurement agrees (table above): differences are noise in both directions.

## Code quality and Windows

- The structure is good: `Input` owns detection and the decoder, `Writer` owns the output state, `Text` and `Sink` are almost not touched. The static dispatch in `execute_inputs` is the correct method to keep the byte path free.
- The decode path streams: two fixed buffers (8 KiB and 32 KiB). The UTF-16 odd byte is held outside the decoder, which is the correct method to see the incomplete unit.
- `Writer::write` holds an incomplete UTF-8 sequence between calls (maximum 3 bytes). Correct at each split.
- `NAMES` is a hand-made copy of the list of `encoding_rs`. I checked it: 40 encodings, all present. A unit test that resolves each name with `Encoding::for_label` would prevent drift.
- Windows, by reading: the new code has no OS-specific call. One behaviour to know: Rust `Stdout` on a Windows console refuses bytes that are not valid UTF-8, so `--output-encoding cp1251` or UTF-16 to a console (not a pipe or file) will give a write error and exit code 2. This is a limit of the standard library, and it also applies to legacy files on the byte path (it existed before this issue). It is worth one sentence in the spec. Windows tests were not run (the author's `cargo check` for MSVC is the only evidence).
- Test gaps: no test for a split surrogate pair or multi-byte sequence at a read boundary in the middle of a file, no test for a read error on the decode path, no test for lone surrogates. All work now; tests would hold them.

## Decisions of the author's report (item 5)

1. **Byte-order mark against an override** ("a forced encoding consumes the mark only when it agrees"). Agree in general: the override wins, as the spec says. Two additions:
   - For a forced UTF-16 encoding and a UTF-16 mark of the other byte order, obey the mark (as `iconv -f UTF-16` does). A UTF-16 file that starts with U+FFFE does not exist in practice; the present result is always wrong text (defect 3).
   - For a forced legacy encoding, a leading UTF-8 mark (`EF BB BF`) is skipped (defect 5). This is not a valid start of text in any of the legacy encodings in practice.
2. **Mixed `same` output** (each file in its own encoding, a new mark for each UTF-16 segment). Disagree. The result is a stream that no program can read: marks in the middle, a 1-byte LF after UTF-16 text. Proposed rule: the output of one run has one encoding. With `same`, it is the encoding of the first input that is read; later inputs are converted to it, and characters that it cannot hold become `?`. One mark at the start of the output at most. This also removes defect 4.
3. **The replacement encoding** (UTF-8 output). The choice is harmless, but the name has no use. Proposed rule: `replacement` is not accepted for `--encoding` and `--output-encoding` (usage error) and is not in the list.
4. **The list format** (comma-separated, wrapped, aliases in parentheses). Disagree for `--encoding list`: it cannot be used with `grep` or in a completion script. Proposed rule: one canonical name on each line, followed by its common aliases separated by spaces (the format of `iconv -l`). The wrapped form can stay in the usage error.
5. **Odd UTF-16 at the end** (error and exit code 2 after the valid part; a complete but invalid unit is U+FFFD). Agree. It matches the issue text. See gap D for the same case in other encodings.
6. **Cisco free spacing** (the boundary class is written with `\x20`, so it stays correct under `(?x)`). Agree. A `_` in a comment is not changed, `\x5f` is a literal underscore, a `_` in a group name stays. All tested.

## Spec gaps and proposed rules

- **A. `same` on byte-path input.** Now: validated as UTF-8 (defect 1). Rule: "`--output-encoding same` on byte-path input copies the bytes unchanged; no validation and no encoder." A named output encoding on byte-path input keeps the present rule (the input is UTF-8).
- **B. Byte-order marks with `same`.** Rule: "With `same`, the output has a byte-order mark if and only if the input had one (UTF-16 and UTF-8). With a named UTF-16 output encoding, the output starts with a mark." The first part makes the round trip byte-equal (defect 2). For UTF-8 it changes the present text "is not printed" only for `same`.
- **C. Limits of the round trip.** `same` is byte-equal only when each input sequence is the form that the encoder writes. Found: Shift_JIS `ED 40` comes back as `FA 5C`; Big5 `87 40` (a Hong Kong extension that the WHATWG encoder does not write) comes back as `?`; gb18030 `80` comes back as `A2 E3`; an invalid sequence comes back as `?`. Rule: write this limit in 5.1 ("byte-equal for input that is valid and canonical in the WHATWG encoding"). No code change.
- **D. Incomplete multi-byte sequence at the end.** UTF-16 with an odd byte is an error (exit code 2). A lone lead byte of Shift_JIS, GBK and so on at the end is U+FFFD with exit code 0. Rule: keep both, and write it: "only an incomplete UTF-16 unit is an error; other incomplete sequences are invalid data and become U+FFFD."
- **E. File names in headers with an output encoding.** Section 5 says the name is printed as its original bytes; 5.1 says headers are in the output encoding. Now 5.1 wins: the name is read as UTF-8 and encoded (a name that is not UTF-8 gets U+FFFD or `?`). Rule: write that 5.1 wins when `--output-encoding` is present.
- **F. `latin1` and `iso-8859-1`.** These are windows-1252 (WHATWG). Bytes `80` to `9F` differ from `iconv -f ISO-8859-1`. Rule: one sentence in 5.1, so that "as in `iconv -f`" in section 3 is not read as equal behaviour.
- **G. Label `utf-16`.** See decision 1. If the rule is not accepted, write that `utf-16` means little-endian.
- **H. Windows console.** See the Windows note: non-UTF-8 output to a console is a write error. Write it in 5.1 or handle it in a later issue.
