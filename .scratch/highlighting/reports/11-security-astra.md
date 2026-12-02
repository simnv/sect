# Security review of syntax highlighting for sect 0.2.0

| ID | Severity | Title | File:line |
|---|---|---|---|
| B1 | medium | Highlighting can corrupt a valid UTF-8 character | src/highlight/registry/ios.rs:113 |
| B2 | medium | ISO-2022-JP output contains visible style commands | src/lib.rs:279 |
| T1 | medium | A terminal color reply can abort the process | xterm-color 1.0.2/src/lib.rs:103 |
| T2 | medium | The query consumes input typed by the user | terminal-colorsaurus 1.0.3/src/xterm.rs:136 |
| T3 | medium | Exit during the query can leave Unix input modes changed | terminal-trx 0.2.6/src/unix.rs:260 |
| T4 | medium | Windows setup can leave input mode changed after an error | terminal-trx 0.2.6/src/windows.rs:171 |
| T5 | medium | The foreground check can inspect a different terminal | src/highlight/terminal.rs:132 |
| T6 | medium | The 100 ms timeout covers only part of the query | terminal-colorsaurus 1.0.3/src/xterm.rs:123 |
| T7 | low | The reply has no byte limit | terminal-colorsaurus 1.0.3/src/xterm.rs:135 |
| T8 | low | A valid reply in two reads can select the wrong theme | terminal-colorsaurus 1.0.3/src/xterm.rs:140 |
| T9 | low | The macOS path passes immutable storage to a system call that writes | terminal-trx 0.2.6/src/unix.rs:302 |
| T10 | low | A reopened macOS descriptor can exceed the polling limit | terminal-colorsaurus 1.0.3/src/io/poll/macos.rs:22 |
| S1 | medium | The VRP scanner repeatedly reads part of the same word | src/highlight/registry/vrp.rs:381 |
| S2 | medium | Sparse IOS highlighting misses the 80% throughput gate | src/highlight/registry/ios.rs:151 |
| S3 | medium | Structured syntax can retain unbounded nesting state on a stream | src/highlight/registry/structured/json.rs:131 |
| S4 | medium | Dense hits and compact conversion increase peak memory | src/sink.rs:836, src/highlight/state.rs:169 |
| S5 | low | The Markdown link pass has no linear sort bound | src/highlight/registry/markdown/inline.rs:369 |
| B3 | low | A newline in a theme or syntax name splits a diagnostic | src/lib.rs:91 |
| B4 | info | The blank separator between file headers has no reset | src/sink.rs:685 |

**Release assessment.** Resolve the terminal query and output integrity findings before enabling automatic highlighting in 0.2.0. For a release that keeps automatic colors, using the existing `COLORFGBG` and dark fallback without querying the terminal would remove T1–T10 from the default path. That change requires a decision on highlighting spec §9.3. It would leave the scanner and encoder findings open.

Reviewed `v0.1.0` (`a6f196c`) through `c7589d2` on macOS arm64 with Rust 1.100.1. The next two commits through `0de23dd` changed review documents only. The table gives paths in the reviewed tree or the named locked crate. **Measured** means an observation of the CLI or OS. **Source** means a conclusion from the locked code. Source findings give an inspection command or an exact code path. They do not claim a measured crash, resource limit, or signal outcome. All terminal traffic in these checks went to disposable PTYs.

Run the examples from the repo root. Set `B=target/release/sect` and `R=.scratch/highlighting/reports/11-repro-astra`. For crate source checks, set `D` to the registry source directory that contains `terminal-colorsaurus-1.0.3`.

## B1. Highlighting can corrupt a valid UTF-8 character

**Measured.** The IOS banner scanner stores one byte of the delimiter, except for caret notation. It can end a string span inside the closing delimiter. VRP also stores a single byte at `vrp.rs:355` and returns the offset after that byte at `:613`. The renderer writes a reset there. The default raw output can therefore contain invalid UTF-8 in the styled stream. With named UTF-8 output, the encoder replaces both parts of the character. Removing the styles cannot restore the text.

`"$B" -f text --syntax ios --exclude absent --theme sect-dark --color-depth 16 --output-encoding utf-8 --highlight always "$R/banner.txt" | od -An -tx1`

For the closing section sign, plain output contained `c2 a7 0a`. Styled output contained `ef bf bd 1b 5b 30 6d ef bf bd 1b 5b 30 6d 0a`. This example requires no byte-level match. Hits can also end inside a character because `render.rs:49` accepts byte ranges. Keep selection byte-based. Choose style boundaries at complete characters for valid UTF-8, and keep the raw path for invalid source bytes. Test both a scanner boundary and a hit boundary.

## B2. ISO-2022-JP output contains visible style commands

**Measured.** The named output encoder receives both source text and generated SGR. ISO-2022-JP cannot encode a literal ESC as text. The unmappable-character branch at `src/encoding/output.rs:168` writes `?`. The output contains extra printable characters, including on an ordinary ASCII word. This also matters to a caller that strips styles before it reads converted output.

`"$B" -f text --syntax text --exclude absent --theme sect-dark --color-depth 16 --highlight always --output-encoding iso-2022-jp "$R/display.txt" | od -An -tx1`

Styled stdout began `3f 5b 33 37 6d 49 4e 46 4f` and ended `3f 5b 30 6d 0a`. The plain output began `49 4e 46 4f` and retained the normal ISO-2022-JP shift sequences around the Japanese text. Keep generated styles separate from the text encoder. Define the wire format for stateful and UTF-16 output, including `--output-encoding same`. If a format cannot support the strip rule, suppress styling for that format and document the choice.

## T1. A terminal color reply can abort the process

**Source.** `background_color` accepts a reply and passes its color field to `xterm-color`. Its hexadecimal color parser validates UTF-8, divides the **byte** length into three parts, then indexes a `str` at those offsets. Valid UTF-8 can have a non-character boundary at either cut. Rust panics at that slice. The release profile uses `panic = "abort"`. A program reading an invalid reply can therefore terminate instead of using the theme fallback. This parser runs **after** the query guard returns. This particular panic is separate from T3.

Inspect `sed -n '76,109p' "$D/xterm-color-1.0.2/src/lib.rs"` and `Cargo.toml:63`. Require ASCII hexadecimal digits and legal component widths before splitting. Parse byte slices with checked offsets. Return a parse error for all other input. Also reject signs in color channels if the protocol requires hex digits only.

## T2. The query consumes input typed by the user

**Measured.** The terminal has one input queue for keys and replies. The library reads through ESC, then reads through delimiters for DA1. Bytes before the reply go into a temporary vector. A 32-byte buffered reader can also take bytes after the reply. Dropping the reader discards those bytes. When stdin and the query terminal are the same device, the user's first input to `sect` can be lost. File operands do not protect type-ahead for the next shell command.

In `python3 "$R/pty_check.py"`, the simulated user typed the ordinary line `FIRST` during the query and `SECOND` after the timeout. The selection accepted both lines. `sect` exited 0 at `SECOND`. The capture included `SECOND` and contained no `FIRST`. Inspect `terminal-colorsaurus/src/xterm.rs:123` through `:161` for the read and discard. Prefer a passive background setting on a shared input terminal. A query implementation that owns the input stream must retain and deliver unrelated bytes to their intended reader.

## T3. Exit during the query can leave Unix input modes changed

**Source.** The guard turns off `ICANON` and `ECHO` before sending the request. Its destructor is the only restoration path and ignores an error from `tcsetattr`. Default SIGINT and SIGTERM termination and `panic=abort` do not run Rust destructors. If the process terminates in this interval, input can remain invisible or be delivered without line editing after `sect` exits.

Inspect `terminal-trx/src/unix.rs:107`, `:260` and `src/unix/attr.rs:21` in 0.2.6, together with `Cargo.toml:63`. The PTY helper checked both bits on successful return, timeout and an ordinary error exit. Those cases restored the settings. Use a detection method that needs no mode change, or give restoration to an owner that survives child termination. For recoverable errors, check and handle the result of restoring the mode.

## T4. Windows setup can leave input mode changed after an error

**Source.** The library successfully changes console input mode, then attempts to change console output mode. The second operation can return an error before the guard exists. No code on that path rolls back the first change. A Windows user can be left with changed input behavior even though theme selection returned its fallback normally.

Inspect `sed -n '158,199p' "$D/terminal-trx-0.2.6/src/windows.rs"`. Install the input rollback guard immediately after changing input mode. Keep it until both operations have succeeded. Check this with a failing output-mode operation on a Windows runner.

## T5. The foreground check can inspect a different terminal

**Source.** `sect` checks the first terminal in stdin, stdout, stderr order. The locked Unix library opens the first terminal in **stderr, stdout, stdin** order. If the streams go to different terminals, permission to query one terminal says nothing about the other. The query can change or read the other terminal, use its background for stdout, or encounter job control. A foreground check before opening another descriptor also leaves a race with a job-control change.

Compare `src/highlight/terminal.rs:131` with `terminal-trx/src/unix.rs:18`. The suite passed its ordinary background-job test. A separate child with a PTY for all three streams and no controlling terminal emitted no query. Both cases use matching descriptors and do not resolve the split-terminal defect. Select the output terminal once, compare its identity and foreground group, and use that same handle throughout. Fall back when ownership is uncertain.

## T6. The 100 ms timeout covers only part of the query

**Source.** The caller subtracts time spent in the foreground check. The library then opens and locks the terminal, changes its mode, writes two requests and flushes before the reader starts its own clock. Restoration also happens outside that clock. Unix mode changes use `TCSADRAIN`, which waits for output to drain. After polling for readiness the library makes a separate blocking read. A stalled output device, lock contention, or another reader can hold execution outside the read deadline.

Inspect `terminal-colorsaurus/src/xterm.rs:108` through `:125`, `src/io/term_reader.rs:18` and `:33`, and `terminal-trx/src/unix/attr.rs:21`. On non-macOS Unix there is a second pre-read issue. `terminal-trx/src/unix.rs:279` creates a vector with capacity 64 and length zero. The `ERANGE` retry at `:287` calls `reserve(64)`, which already fits. A longer terminal pathname can repeat the same lookup indefinitely.

The local silent PTY completed normally. Its shell-inclusive 123.5 ms does not establish a deadline violation by itself. Use one absolute deadline for acquisition, writes and reads. Use nonblocking operations or skip the query when an operation cannot be bounded. Correct the pathname retry to increase the actual capacity with a finite limit.

## T7. The reply has no byte limit

**Source.** Both the OSC reader and the DA1 consumer append to growable vectors while they search for delimiters. The 32-byte buffer limits one read. It does not limit the sum allocated for one answer. A fast peer can make the allocation much larger than a valid color reply even inside the read deadline. DA1 accepts a loose delimiter pattern and can consume unrelated bytes.

Inspect `terminal-colorsaurus/src/xterm.rs:134` and `:154`, and `src/io/read_until.rs:20`. In the local PTY test a finite 2,048-byte answer returned to the fallback. No maximum accepted reply size follows from this observation. Use a small fixed protocol buffer, apply the byte budget to both replies and all discarded prefixes, and check the whole DA1 frame. Return an error as soon as the budget is used.

## T8. A valid reply in two reads can select the wrong theme

**Measured.** The library reads through the leading ESC. It then inspects `r.buffer()` for the next byte without requesting another byte. If the first read ends there, the library takes the unsupported-terminal branch. This is possible on an ordinary terminal link that delivers a response in pieces.

`python3 "$R/pty_check.py"` returned light for a complete light reply. The same bytes delivered in two writes 5 ms apart selected dark. Both exited 0 and restored the mode settings. Make the parser wait for the next protocol byte within the original deadline. Test each legal division of a normal reply.

## T9. The macOS path passes immutable storage to a system call that writes

**Source.** When a terminal stream cannot be reused for reading and writing, the dependency reopens its pathname. On macOS `F_GETPATH` writes that path into an immutable local array passed through a shared Rust reference. The storage has sufficient length. The FFI call lacks a writable pointer with the required aliasing contract. Optimized code can rely on that reference remaining immutable.

Inspect `sed -n '295,307p' "$D/terminal-trx-0.2.6/src/unix.rs"`. Declare the buffer mutable, pass `as_mut_ptr()`, and find the terminator within its length after success. An ordinary PTY opened read/write uses the borrowed-file path. No runtime memory-corruption observation is claimed.

## T10. A reopened macOS descriptor can exceed the polling limit

**Source.** A reopened terminal gets a new descriptor. `poll_read` assumes that any valid descriptor fits `fd_set`. Locked `libc` 0.2.191 explicitly panics on an out-of-range index in `FD_SET`. The release process can abort in the raw-mode window, before the fallback and restoration.

Compare `terminal-colorsaurus/src/io/poll/macos.rs:17` and `:22` with `libc-0.2.191/src/unix/bsd/mod.rs:547`. Check the descriptor against `FD_SETSIZE` before changing modes, or use an appropriate polling interface without that bound. The locked Rust code checks the array index. The identified consequence is an abort.

## S1. The VRP scanner repeatedly reads part of the same word

**Source.** `Vrp::command` calls `word`, which scans to whitespace or the end of the line. The quoted-string branch then advances only to the end of the first quoted value. The next iteration can search the same remaining word again. As the number of short quoted values in one whitespace field increases, the sum of the remaining suffix lengths is quadratic. VRP and Comware share the function. The `no_close` flag covers only a search that failed to find a closing quote.

Inspect `src/highlight/registry/vrp.rs:381`, `:396`, `:401` and `:622`. The ordinary VRP scaling result below measures complete fixture lines and does not measure this case. Handle a quote before searching for the end of its word, or retain that word end until the cursor passes it. Verify the fix with a byte-visit counter.

## S2. Sparse IOS highlighting misses the 80% throughput gate

**Measured.** On the M1 file, 990,000,142 bytes, the anchored sparse search took **95.1 ms** with old-style colors and **1,199.5 ms** with highlighting. Highlighted throughput was **7.9%** of baseline. The M2 JSON search on 250,000,246 bytes retained **81.2%** (281.8 ms and 347.1 ms). Each value is the median of three measured runs after warm-up, alternating order.

Use the M1 fixture from `scripts/make-gate-inputs.py`. Run each command with stdout redirected to `/dev/null` and time the process.

~~~sh
"$B" --highlight never --color always '^router bgp 65042$' /tmp/sect-gates/cisco_1gb.cfg
"$B" --highlight always --theme sect-dark '^router bgp 65042$' /tmp/sect-gates/cisco_1gb.cfg
~~~

A separate fixed-string search took 80.5 ms with old-style colors, 1,075.4 ms with automatic syntax, 1,075.2 ms with explicit IOS, and 80.9 ms with explicit text. `Ios::skip` calls the full line scanner for every skipped line. Add a conservative state-change prefilter for skipped IOS text. Retain the current context transitions on every candidate line.

## S3. Structured syntax can retain unbounded nesting state on a stream

**Source.** JSON, YAML and TOML push an entry for each open container. An open container can cross a line and a skipped chunk. Explicit `--syntax` works in text mode, where a structured parser does not impose a depth limit. A stream of short lines can therefore keep growing scanner memory even when the sink prints little. JSON Lines clears its logical depth at each new record. A single record can still determine its retained vector capacity. Markdown list state also grows with open list depth across lines, although later levels require deeper indentation. Its eight-marker cap applies to one line only.

Inspect `registry/structured/json.rs:27` and `:131`, `structured/yaml.rs:140`, `structured/toml.rs:67`, and `registry/markdown.rs:500` under `src/highlight/`. On normal nested fixtures the CLI preserved data. These pushes establish the growth bound, independent of RSS sampling. Set a documented depth or memory limit for styling. On overflow, preserve the source bytes and degrade to a simpler style until a safe reset point.

## S4. Dense hits and compact conversion increase peak memory

**Measured and source.** Text highlighting collects all nonempty hit ranges before writing any part of the line. A range uses two machine words even if the adjacent ranges have the same style. For converted output, `Converted::write` stores all serializer fragments up to LF. For compact JSON this can hold the entire output document in addition to the source. It then needs space for syntax spans. None of these allocations has a styling budget.

For the conversion measurement, write one ordinary JSON object with `keep` as the key and an ASCII string as its value. Run `"$B" -f json -o json --compact keep FILE` with `--color never` and with `--highlight always --theme sect-dark`. Redirect stdout to `/dev/null`. Darwin `wait4` gave these median child RSS values in three runs.

| String bytes | Plain RSS bytes | Highlighted RSS bytes |
|---:|---:|---:|
| 1,048,576 | 4,440,064 | 6,602,752 |
| 4,194,304 | 7,585,792 | 11,829,248 |

Inspect `src/sink.rs:825` and `src/highlight/state.rs:136`. Feed ordered match ranges to the renderer as an iterator. Stream serializer token events or use a bounded style buffer for compact output. Verify the copy count and identical plain output.

## S5. The Markdown link pass has no linear sort bound

**Source.** The inline lexer appends links in closing order. It sorts them by opening offset before it paints outer links. With nested and adjacent links the orders can differ. The comparison sort has an O(k log k) worst-case guarantee for k links. The source comment claims that all inline steps are linear. The ordinary Markdown fixture in the timing table does not establish this bound for all inputs.

Inspect `src/highlight/registry/markdown/inline.rs:365`. Record links by their opening position or walk recorded endpoints in their original byte order. Verify a linear count of visited entries while preserving precedence for outer links.

## B3. A newline in a theme or syntax name splits a diagnostic

**Measured.** `--syntax`, `--theme` and the `SECT_THEME` warning put the supplied name directly into a message. The common reporter preserves LF in every part so that it can print its own multiline help. A supplied name can therefore add a line to stderr and confuse a reader or line-based log. Matching file labels on stdout escape LF correctly.

An ordinary invalid two-line name, with the words `one` and `two`, produced these bytes between the quotes in stderr: `6f 6e 65 0a 74 77 6f`. Both flags returned 2. The environment warning had the same embedded LF and returned 0 for a matching input. Check `src/cli.rs:288`, `:298` and `src/highlight/terminal.rs:76`. Escape untrusted fields with `keep_lf=false` before adding trusted line breaks. Retain the formatting of the help line.

## B4. The blank separator between file headers has no reset

**Measured.** `"$B" --highlight always --theme sect-dark --exclude absent "$R/display.txt" "$R/banner.txt" | od -An -tx1` showed `1b 5b 30 6d 0a 0a`. The content line has its reset. The empty separator line ends with a bare LF. This violates the literal each-line rule in §3. The preceding line already ended in the default style, so this example did not leak a color.

Write a reset before this separator when syntax highlighting is active, or document the exception for a synthetic empty line. Test two files, including one whose final source line lacks LF.

## Checked, no finding

The statements below apply to the stated cases. Each reference to a finding identifies an exception.

| Checklist item | Method and result |
|---|---|
| Syntax and theme selection | Tested auto, always, never, color precedence, explicit themes, the lists, pipes and PTYs. The CLI enables the theme only for line output at `src/lib.rs:189`. Counts and names stayed unstyled. Detection samples at most 64 KiB. A stdin test obtained output before EOF. |
| Source control bytes and fence info | Read the renderer, theme builder, scanner registry and fence dispatch. Styles consist of built-in SGR parameters. The fence name selects from a closed list and has a 32-byte lookup limit. Content and fence bytes remain source data. The renderer does not copy an input byte into a generated style command. The source-byte check included literal SGR, raw and UTF-8 C1, DEL, ESC and invalid UTF-8. B1 and B2 affect output encoding. |
| Strip property, resets, files, errors and pipes | The independent CLI check verified source byte order, allowed SGR insertions and final resets. It compared LF, CRLF and a final line without LF. Repository tests also cover numbering, hit overlays, selection, inversion, converted output and file changes. An already closed output pipe returned 0 with empty stderr. A missing file after a successful query returned 2 and restored the mode. B4 applies to a generated separator. A reader that stops in the middle of a write cannot receive a promised future reset. |
| Filenames and diagnostics | A filename containing LF and DEL appeared as printable `\x0a` and `\x7f` in headers, counts and file lists. The error reporter escaped other tested C0, DEL and C1 characters. B3 applies to LF inside a diagnostic field. |
| IOS-like and VRP-like | Read the banner, certificate, quote, prompt, number and interface paths. IOS stores at most two delimiter bytes. VRP stores one. Neither stores an unclosed banner body. The IOS certificate and VRP key-body states have constant size. Tests compared skipped and printed context and measured unclosed constructs. See B1, S1 and S2. |
| Junos | Checked nested block comments, prompts, words, secret marking and quotes. Comment depth is a counter. The scanner advances past each delimiter. Secret marking inserts or updates one span at the terminating comment. Existing tests measured an unclosed comment at two sizes. |
| RouterOS, FortiOS and SR OS | Checked byte ranges, prompt parsers, quote resumption, separator handling and the shared appliance helpers. The quote scanner stores one quote and class. RouterOS also stores a finite continuation state. Each token loop advances or exits. Skipped and printed multiline context tests passed. |
| Markdown | Reviewed block, fence and inline code, including tabs, quote containers, unmatched comments, backticks and emphasis. Nested Markdown fences are limited to depth two. Backticks use a next-run table. Emphasis uses indexed delimiters and difference arrays. The suite checked long lines, unmatched markers, many spans and skip parity. See S3 and S5. |
| Plain text and common tokens | Checked both quote types, CSI, IP, MAC, number, URL and time parsing. IP strings pass checked UTF-8 conversion and have a 49-byte limit. The text scanner remembers failed quote searches by quote type for one line. The long-line tests and independent CLI runs completed. |
| JSON, JSONL, YAML, TOML and XML | Read all five scanners and the shared lexer. Checked quote termination, escaped line ends, YAML plain and block scalars, TOML multiline delimiters, and XML comments, CDATA and attributes. JSON skip uses fixed-size words and a scalar tail. XML retains lexical state without a stack of element names. The structured suite checked skip context and long inputs. See S3 and S4 for memory. |
| Context and output projection | Read the input-order calls in `src/text.rs` and `src/structured.rs`, and the forward span index at `src/emit.rs:584`. Ran the focused unit tests listed below. A source line can contribute to several output ranges while its syntax spans are reused. The new input resets its scanner. |
| Terminal gates and restoration on return | Existing tests passed for a single-terminal background job, DA1 only, named variants, `TERM=dumb`, a stdout pipe and highlighting disabled. The separate macOS PTY check covered a session without a controlling terminal. See T2–T6 for input ownership, abnormal exit and a split terminal. |
| Query framing and fallback | A complete light reply selected light. Silent, partial, printable garbage and a finite 2,048-byte answer all returned. OSC bytes went through the terminal query path. The color parser returns a color value to the theme selector and does not render reply bytes as content. T1, T7 and T8 qualify the parsing and buffering result. |
| Environment | Tested each of `COLORTERM`, `TERM`, `COLORFGBG`, `WT_SESSION`, `SECT_THEME` and `NO_COLOR` with an empty value, a 32,768-byte value, controls including DEL and C1, invalid UTF-8, and a newline. All 30 forced-highlight runs exited 0 in a pipe. All selected data still printed. Invalid Unicode theme values were ignored. The long unknown theme generated 32,841 diagnostic bytes. Known theme selection and `NO_COLOR` precedence passed the existing tests. See B3 for line splitting. |
| Dependency licences and notices | The manifests give MIT OR Apache-2.0 for terminal-colorsaurus 1.0.3, terminal-trx 0.2.6 and xterm-color 1.0.2. Rustix 1.1.6 permits MIT, Apache-2.0, or Apache-2.0 with the LLVM exception. Inspected all eleven tracked `third-party/*.txt` files, their source titles, licence texts and the generator. All are regular files in Git. The generator reads local files in sorted order and obtains locked Cargo metadata offline. `python3 scripts/generate-third-party-notices.py --check` exited 0. |
| Dependency maintenance and unsafe code | The local crates.io index records unyanked releases for rustix on 2026-10-27, terminal-colorsaurus and xterm-color on 2025-12-28, and terminal-trx on 2025-12-23. The index also records earlier releases of each. Rustix ships a security policy. `cargo audit --no-fetch --deny warnings` scanned 65 packages against 1,596 RustSec records, DB `9f3c50ad6` dated 2026-12-02, and exited 0. The dependency findings above come from source review. [Rustix upstream](https://github.com/bytecodealliance/rustix/releases) · [terminal-trx upstream](https://github.com/tautropfli/terminal-trx/releases) |
| Dependency startup | `sect` forbids unsafe code. Inspected the two rustix calls through their macOS libc wrappers, the terminal crate's polling calls, and terminal-trx descriptor borrowing, mode changes, path reopening and Windows handle code. Rustix selects a backend and probes the compiler at build time. The two terminal crates have no build script. Terminal detection starts only after the enabled-theme gate. A normal pipe with auto highlighting does not open a terminal for the query. |

### Measurements

`python3 "$R/check.py"` used one worker. It mutated 600 fixture lines for each of the 18 registered syntaxes with a deterministic seed and arbitrary byte values. It checked **10,800 mutations and 345,340 source bytes** against a separate `--color never` process. The CLI ran with `-f text` so every selected byte reached the requested lexer, including invalid structured input. The check verified the plain output against the input itself. For the styled output it allowed only copied bytes and complete 16-color SGR insertions. When literal input matched an SGR, it tried both possible origins. The check passed and no process panicked. Generated SGR cannot be distinguished from identical source bytes by a generic SGR stripper. The existing suite tests one literal case directly, while its broad random API test removes all input ESC bytes at `tests/highlighting.rs:105`.

`python3 "$R/check.py" --scale` repeated each syntax's normal fixture set to approximately 1 MiB and 4 MiB. The input multiplier was exactly four within each row. Output went to `/dev/null`. Times include process startup and are medians of three runs. MB/s uses actual output bytes from a separate run at the larger size. All these dense fixtures passed 100 MB/s. These timings describe these files only. S1 and S5 concern different input shapes.

| Syntax | 1× ms | 4× ms | Time ratio | Output MB/s |
|---|---:|---:|---:|---:|
| ios | 7.56 | 18.15 | 2.40 | 417.6 |
| iosxe | 7.19 | 20.66 | 2.87 | 382.1 |
| nxos | 7.36 | 18.95 | 2.57 | 388.9 |
| iosxr | 7.63 | 17.51 | 2.30 | 430.5 |
| eos | 6.11 | 16.44 | 2.69 | 458.7 |
| vrp | 8.85 | 26.78 | 3.03 | 262.9 |
| comware | 9.60 | 27.56 | 2.87 | 250.8 |
| junos | 6.83 | 17.26 | 2.53 | 436.5 |
| routeros | 6.40 | 15.19 | 2.37 | 526.2 |
| fortios | 5.85 | 13.65 | 2.34 | 506.6 |
| sros | 6.08 | 15.38 | 2.53 | 509.3 |
| markdown | 6.38 | 16.00 | 2.51 | 390.7 |
| text | 6.77 | 16.67 | 2.46 | 396.8 |
| json | 6.58 | 16.21 | 2.47 | 658.5 |
| jsonl | 6.18 | 15.13 | 2.45 | 814.0 |
| yaml | 6.34 | 15.98 | 2.52 | 601.2 |
| toml | 6.26 | 15.85 | 2.53 | 657.4 |
| xml | 6.08 | 15.47 | 2.54 | 694.9 |

The release binary measured 3,280,992 bytes. A separate locked release build of `v0.1.0` measured 2,933,072 bytes with the same compiler, a **347,920-byte increase** within the 600 KB gate. Alternating the binaries gave 2.792 ms and 2.819 ms for a short plain pipe, each the median of 31 runs. The M1 and M2 plain medians were 90.26 → 88.81 ms and 260.12 → 260.13 ms. These two workloads and startup showed no material off-path regression in this sample.

`python3 "$R/pty_check.py"` runs on macOS and compares the terminal settings before and after each ordinary exit. It excludes Darwin's kernel-managed `PENDIN` bit. Silent, partial, printable garbage and 2,048-byte replies took 116–124 ms including two `stty` processes and the shell. Complete light took 13.9 ms. The split reply took 23.6 ms. A missing file took 15.6 ms and returned 2. The time around the entire harness is not a measurement of time spent inside the library alone.

### Test commands and limits

~~~sh
export PATH=/opt/homebrew/opt/rustup/bin:$PATH
cargo build --release -j 2 --locked --offline
cargo test -j 2 --locked --offline --test highlighting --test highlight_ios \
  --test highlight_vrp --test highlight_junos --test highlight_appliances \
  --test highlight_structured --test highlight_markdown --test highlight_text \
  --test highlight_themes -- --test-threads=1
cargo test -j 2 --locked --offline --lib highlight -- --test-threads=1
cargo test -j 2 --locked --offline --lib json_lines_pass_skipped_records_in_input_order
python3 "$R/check.py"
python3 "$R/check.py" --scale
python3 "$R/pty_check.py"
~~~

The nine integration targets passed 61 tests and skipped two manual throughput tests. The two library commands passed 20 tests. The scale run above supplied separate timings. The review did not execute on Windows or Linux, force a release abort, deliver SIGINT or SIGTERM inside the raw-mode window, or run an exhaustion test. Those findings carry source evidence. Testing normal exit paths does not establish restoration after an abnormal exit. Fixes and release rulings are still open.
