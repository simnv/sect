# Security Audit of Highlighting in `sect` (`main` at `c7589d2`)

- **Scope**: Diff from `v0.1.0` to `main` (`c7589d2`): `src/highlight/`, `src/sink.rs`, `src/text.rs`, `src/structured.rs`, `src/emit.rs`, `src/cli.rs`, `src/lib.rs`, `Cargo.toml`, `Cargo.lock` (`terminal-colorsaurus 1.0.3`, `terminal-trx 0.2.6`, `xterm-color 1.0.2`, `rustix 1.1.6`, `mio 1.2.5`, `libc 0.2.191`), `scripts/generate-third-party-notices.py`, and `third-party/`.
- **Date**: 2026-12-02
- **Reviewer**: Neon
- **Verdict**: **Fix before release 0.2.0.** One scanner (`vrp`/`comware`) has quadratic `O(N^2)` CPU time on adjacent quoted strings. The OSC 11 terminal query path (through `terminal-colorsaurus`, `terminal-trx`, and `xterm-color`) has a UTF-8 boundary panic that aborts `sect`, leaves the terminal in raw mode on `SIGINT`/`SIGTERM`/abort, has macOS `F_GETPATH` UB and `FD_SET` abort on `fd >= 1024`, discards user typeahead and interactive stdin, queries the wrong descriptor when `stderr` and `stdout` point to different terminals, and buffers reply bytes without a length limit.

## Summary

| ID | Severity | Title | Location |
|---|---|---|---|
| H-1 | high | Quadratic CPU time in VRP and Comware scanner on adjacent quoted strings | `src/highlight/registry/vrp.rs:381, 396-402` |
| H-2 | high | UTF-8 boundary panic in `xterm-color` aborts `sect` on a hostile OSC 11 reply | `src/highlight/terminal.rs:111` (`xterm-color-1.0.2/src/lib.rs:98-105`) |
| H-3 | high | Terminal stays in raw mode (`-icanon -echo`) on `SIGINT`, `SIGTERM`, or panic during OSC 11 query | `src/highlight/terminal.rs:104-117`, `Cargo.toml:63` (`terminal-trx-0.2.6/src/unix.rs:108-126, 260-266`) |
| M-1 | medium | macOS `terminal-trx` mutates an immutable stack buffer (`F_GETPATH` UB), and `terminal-colorsaurus` aborts on `fd >= 1024` in raw mode | `src/highlight/terminal.rs:111` (`terminal-trx-0.2.6/src/unix.rs:299-305`, `terminal-colorsaurus-1.0.3/src/io/poll/macos.rs:20-23`) |
| M-2 | medium | OSC 11 query reads and discards user typeahead and interactive stdin | `src/highlight/terminal.rs:104-117` (`terminal-colorsaurus-1.0.3/src/xterm.rs:134-162`) |
| M-3 | medium | Foreground check and query open standard descriptors in opposite order | `src/highlight/terminal.rs:131-143` (`terminal-trx-0.2.6/src/unix.rs:18-24`) |
| M-4 | medium | OSC 11 and DA1 reply reader buffers bytes with no length limit | `src/highlight/terminal.rs:111` (`terminal-colorsaurus-1.0.3/src/xterm.rs:134-162`, `src/io/read_until.rs:6-34`) |
| L-1 | low | Unescaped LF in `SECT_THEME` and highlighting flags splits stderr diagnostics into forged lines | `src/lib.rs:91`, `src/highlight/terminal.rs:76-78`, `src/cli.rs:287-318`, `src/highlight/mod.rs:51-53` |
| L-2 | low | Non-UTF-8 `SECT_THEME` is ignored with no warning, and empty `WT_SESSION=""` selects 24-bit color depth | `src/highlight/terminal.rs:27, 71-82, 158` |
| L-3 | low | Scanners split or pass through input escape sequences inconsistently | `src/highlight/registry/text.rs:39, 231-235`, `vrp.rs:455-472`, `junos.rs:126-143`, `structured/json.rs:25-52` |
| I-1 | info | Minor edge defects and dependency notes (`vrp` trailing space, `junos` marker slice, `SECT_THEME` echo length, Linux `mio` poll cost) | `src/highlight/registry/vrp.rs:447-452`, `junos.rs:382-386`, `terminal.rs:76-78` |

---

## Findings

### H-1: Quadratic CPU time in VRP and Comware scanner on adjacent quoted strings

- **Severity**: high
- **Location**: `src/highlight/registry/vrp.rs:381, 396-402`
- **Impact**:
  In `Vrp::command`, the loop calls `word(line, at)` at line 381 before it checks for a quote at line 396. `word()` scans forward to the next space or tab. When a line holds adjacent quoted strings with no spaces between them (such as `""` or `"a"` repeated), `word()` scans to the end of the line on each iteration, while `tokens::quoted()` at line 397 advances `at` by only 2 or 3 bytes. The total work is `O(N^2)` in the line length. This violates spec 11 ("Every scanner is linear in time on hostile input"). An untrusted 200 KB input takes 3.6 to 3.8 seconds, and a 1 MB input takes more than 90 seconds. The defect triggers for explicit `--syntax vrp`, explicit `--syntax comware`, and automatic VRP detection when the file starts with VRP markers (`#`, `sysname`, `undo shutdown`).
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/h1-vrp-quotes.py` against `./target/release/sect`:
  ```sh
  python3 .scratch/highlighting/reports/11-repro-neon/h1-vrp-quotes.py ./target/release/sect
  ```
- **Evidence**:
  Measured best-of-3 runtimes on `./target/release/sect`:
  ```text
  Case                         50KB    100KB    200KB   2N/N  4N/2N  rc
  vrp explicit ("")          246.1ms   996.8ms  3605.3ms  4.05x  3.62x   0
  comware explicit ("")      230.3ms   918.9ms  3799.5ms  3.99x  4.13x   0
  vrp auto-detected ("")     256.9ms   919.3ms  3829.8ms  3.58x  4.17x   0
  vrp explicit ("a")         164.1ms   638.1ms  2539.9ms  3.89x  3.98x   0
  ```
  Doubling the input size multiplies runtime by ~4.0x (`O(N^2)`).
- **Fix suggestion**:
  Move the `if line[at] == b'"' && !no_close` check above `let (word, end) = word(line, at);` in `Vrp::command`. When `pending != Pending::None` and a quoted string starts at `at`, give the quoted span `Class::Secret` (if `pending == Pending::Mode` or if only spaces follow the closing quote) without calling `word()` over the rest of the line first. Add a linear-time regression test in `tests/highlight_vrp.rs` with `b"\"\"".repeat(n)`.

---

### H-2: UTF-8 boundary panic in `xterm-color` aborts `sect` on a hostile OSC 11 reply

- **Severity**: high
- **Location**: `src/highlight/terminal.rs:111` (dependency `xterm-color-1.0.2/src/lib.rs:98-105`)
- **Impact**:
  Spec 9.3 requires `sect` to treat an invalid OSC 11 reply as an error and fall back to `COLORFGBG` or dark. In `xterm-color 1.0.2`, `parse_sharp` accepts `#` followed by UTF-8 bytes whose byte length is divisible by 3 and at most 12 (`3`, `6`, `9`, or `12`). It then slices `&input[0..chunk_size]` at byte offsets without checking UTF-8 character boundaries. A 10-byte OSC 11 reply containing `#` and a 3-byte UTF-8 character (for example `\x1b]11;#€\x07`, or `#éa`) causes a Rust panic. Because `Cargo.toml:63` sets `panic = "abort"`, the release binary terminates immediately with `SIGABRT` (exit -6 / 134), prints a panic message to the terminal, and prints no search results.
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/h2-osc11-utf8-panic.py` against `./target/release/sect`:
  ```sh
  python3 .scratch/highlighting/reports/11-repro-neon/h2-osc11-utf8-panic.py ./target/release/sect
  ```
- **Evidence**:
  Observed output on `./target/release/sect`:
  ```text
  reply_hex=1b5d31313b23e282ac071b5b3f36323b323263
  exit_status=-6 (negative = signal number; -6 = SIGABRT)
  pty_output:

  thread 'main' panicked at <CARGO_HOME>/registry/src/.../xterm-color-1.0.2/src/lib.rs:103:47:
  end byte index 1 is not a char boundary; it is inside '€' (bytes 0..3 of string)
  note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
  ```
- **Fix suggestion**:
  Replace `terminal-colorsaurus` with a small, bounded in-tree OSC 11 + DA1 query (or vendor/patch the parser), and validate `input.is_ascii()` and `input.bytes().all(|b| b.is_ascii_hexdigit())` before slicing any `#RRGGBB` color string. Report the upstream panic bug to `xterm-color`.

---

### H-3: Terminal stays in raw mode (`-icanon -echo`) on `SIGINT`, `SIGTERM`, or panic during OSC 11 query

- **Severity**: high
- **Location**: `src/highlight/terminal.rs:104-117`, `Cargo.toml:63` (dependency `terminal-trx-0.2.6/src/unix.rs:108-126, 260-266`)
- **Impact**:
  During the OSC 11 query (up to 100 ms), `terminal-trx` disables `ICANON` and `ECHO` with `tcsetattr(fd, TCSADRAIN, &termios)` while leaving `ISIG` enabled. Restoration runs only in `RawModeGuard::drop`. Neither `sect` nor `terminal-colorsaurus` blocks or handles `SIGINT`, `SIGTERM`, or `SIGHUP` while raw mode is active. If the user presses `Ctrl-C` (`SIGINT`) or a parent sends `SIGTERM` during the query (for example on a slow SSH link or a terminal that does not answer OSC 11 or DA1), `sect` exits immediately and never restores `termios`. The user's terminal stays in `-icanon -echo` mode: typed characters do not echo and line editing fails until the user runs `stty sane` or `reset`. Under `panic = "abort"` (`Cargo.toml:63`), any panic while `RawModeGuard` is alive also skips `Drop` and leaks raw mode (see M-1).
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/h3-signal-raw-mode.py` against `./target/release/sect`:
  ```sh
  python3 .scratch/highlighting/reports/11-repro-neon/h3-signal-raw-mode.py ./target/release/sect
  ```
- **Evidence**:
  Observed `termios.c_lflag` before and after `sect` exits on macOS:
  ```text
  SIGINT: exit=-2 lflag=0x5cb->0x4c3 ICANON:True->False ECHO:True->False
  SIGTERM: exit=-15 lflag=0x5cb->0x4c3 ICANON:True->False ECHO:True->False
  ```
  `0x5cb & ~(ICANON=0x100 | ECHO=0x008) = 0x4c3`. Both `ICANON` and `ECHO` stay cleared after exit.
- **Fix suggestion**:
  Block `SIGINT`, `SIGTERM`, `SIGHUP`, and `SIGTSTP` with `sigprocmask` (or install an async-signal-safe handler that restores saved `termios` and raises the signal again) across the short raw-mode window. Then restore `termios` and unblock signals before returning. Because the query window is at most 100 ms, temporary signal blocking (or a `pselect`/`ppoll` signal mask with an atomic flag) makes sure `termios` is restored on every signal exit path and prevents a broken terminal.

---

### M-1: macOS `terminal-trx` mutates an immutable stack buffer (`F_GETPATH` UB), and `terminal-colorsaurus` aborts on `fd >= 1024` in raw mode

- **Severity**: medium
- **Location**: `src/highlight/terminal.rs:111` (`terminal-trx-0.2.6/src/unix.rs:299-305`, `terminal-colorsaurus-1.0.3/src/io/poll/macos.rs:20-23`, `libc-0.2.191/src/unix/bsd/mod.rs:550-552`)
- **Impact**:
  Two defects in the macOS terminal query dependencies interact:
  1. **Undefined behavior in `terminal-trx 0.2.6` (`src/unix.rs:299-305`)**: When the chosen stdio terminal descriptor is not `O_RDWR` (for example `1>/dev/tty` opened `O_WRONLY`), `reopen_tty` calls `ttyname_r`, which declares an **immutable** zeroed buffer `let buf: [i8; PATH_MAX as usize] = [0; PATH_MAX as usize];` and passes `&buf` to `libc::fcntl(fd, F_GETPATH, &buf)`. Mutating through a shared reference is Undefined Behavior in Rust. In release builds (`opt-level = 3`), LLVM optimizes the read of `buf` assuming it stayed zero, so `reopen_tty` fails silently and skips the query (`queried=False`).
  2. **Non-unwinding panic + raw-mode leak in `terminal-colorsaurus 1.0.3` (`src/io/poll/macos.rs:20-23`)**: On macOS, `poll_read` uses `pselect` and calls `libc::FD_SET(fd, &mut readfds)` with no check that `fd < FD_SETSIZE` (1024). In `libc 0.2.191`, `FD_SET` panics when `fd >= 1024` inside an `extern "C"` function that cannot unwind, so even debug builds abort immediately (`SIGABRT`) without running `RawModeGuard::drop`. When `sect` inherits >= 1024 open descriptors from a parent process (or when `terminal-trx` fixes the `F_GETPATH` UB and reopens a tty at `fd >= 1024`), `sect` aborts and leaves the terminal stuck in `-icanon -echo` raw mode.
- **Reproducer**:
  Build debug and release binaries, then run `.scratch/highlighting/reports/11-repro-neon/m1-macos-fdset-and-fgetpath.py`:
  ```sh
  cargo build --locked --offline -j 2 --bin sect
  cargo build --release --locked --offline -j 2 --bin sect
  python3 .scratch/highlighting/reports/11-repro-neon/m1-macos-fdset-and-fgetpath.py
  ```
- **Evidence**:
  Observed output on macOS arm64:
  ```text
  debug   extra_fds=   0: exit=  0 queried=True  raw_leaked=False lflag=0x5cb->0x5cb
  debug   extra_fds=1030: exit= -6 queried=True  raw_leaked=True  lflag=0x5cb->0x4c3
    stderr: thread 'main' panicked at <CARGO_HOME>/registry/src/.../libc-0.2.191/src/unix/bsd/mod.rs:551:13:
    stderr: fd 1031 out of range: valid fds are 0..FD_SETSIZE (0..1024)
    stderr: note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
  release extra_fds=   0: exit=  0 queried=False raw_leaked=False lflag=0x5cb->0x5cb
  release extra_fds=1030: exit=  0 queried=False raw_leaked=False lflag=0x5cb->0x5cb
  ```
- **Fix suggestion**:
  Use `poll(2)` instead of `pselect(2)`/`FD_SET` on macOS (macOS `poll(2)` works on `/dev/tty` and PTY devices with any file descriptor number, unlike `kqueue`), or check `fd < FD_SETSIZE` before entering raw mode. Do not pass immutable `&buf` to `fcntl(F_GETPATH)`; use `let mut buf = [0; PATH_MAX]; buf.as_mut_ptr()`. Both fixes are simple if `sect` implements the ~80-line Unix query directly using `rustix` (already a dependency).

---

### M-2: OSC 11 query reads and discards user typeahead and interactive stdin

- **Severity**: medium
- **Location**: `src/highlight/terminal.rs:104-117` (`terminal-colorsaurus-1.0.3/src/xterm.rs:134-162`)
- **Impact**:
  `terminal-colorsaurus` calls `r.read_until(ESC, &mut buf)` on the terminal descriptor. Any bytes already in the terminal input queue — user typeahead typed while `sect` starts, or interactive input when `sect` reads stdin from the terminal — are read into `buf` and discarded:
  1. **User typeahead is lost and breaks theme detection**: Because `buf` collects all typeahead before `\x1b`, `parse_response` (`response.strip_prefix(b"\x1b]11;")`) fails on `<typeahead>\x1b]11;rgb:ffff/ffff/ffff\x07`, so `sect` falls back to dark even when the terminal answered light, and the user's keystrokes are gone.
  2. **Interactive stdin data is silently lost**: When a user runs `sect needle` with no file operand on a terminal and types or pastes input before the query completes, `terminal-colorsaurus` consumes that input from the shared TTY before `sect` starts reading stdin, causing `sect` to miss matches and exit 1.
  3. **Extra bytes buffered in `BufReader` (32 bytes)** after the DA1 reply are also dropped when `BufReader` is dropped at the end of `query()`.
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/m2-typeahead-and-stdin.py` against `./target/release/sect`:
  ```sh
  python3 .scratch/highlighting/reports/11-repro-neon/m2-typeahead-and-stdin.py ./target/release/sect
  ```
- **Evidence**:
  Observed output on `./target/release/sect`:
  ```text
  Case 1 (typeahead + light reply): exit=0 light=False dark=True
  Case 2 (stdin on TTY): exit=1 (1 = 'needle_from_user' was consumed and lost)
  ```
- **Fix suggestion**:
  1. Never run the OSC 11 query when `sect` will read stdin from the same terminal (`inputs` contains `-` and `stdin.is_terminal()`), so `sect` never steals its own stdin data.
  2. Before writing the OSC 11 query, check with `FIONREAD` or a zero-timeout `poll` whether input bytes are already pending in the terminal queue; if unread user input is waiting, skip the query and fall back to `COLORFGBG`/dark so typeahead is not stolen.
  3. Read 1 byte at a time (without a 32-byte `BufReader` lookahead) so bytes arriving after DA1 stay in the kernel queue for the shell.

---

### M-3: Foreground check and query open standard descriptors in opposite order

- **Severity**: medium
- **Location**: `src/highlight/terminal.rs:131-143` (`terminal-trx-0.2.6/src/unix.rs:18-24`)
- **Impact**:
  `foreground()` in `src/highlight/terminal.rs:131-142` checks descriptors in the order `stdin -> stdout -> stderr -> /dev/tty`, while `terminal-trx::terminal()` opens the terminal in the reverse order `stderr -> stdout -> stdin -> /dev/tty`. When `stdout` is the controlling foreground terminal (PTY A) and `stderr` points to a different terminal (PTY B, for example `sect needle file 2>/dev/ttysXXX`), `foreground()` checks `stdout` (PTY A, foreground, returns `true`), and `terminal-trx` then opens `stderr` (PTY B). `sect` puts PTY B into raw mode, writes `\x1b]11;?\x07\x1b[c` to PTY B, reads from PTY B, and applies PTY B's background color to output written to PTY A. Also, the `stderr` and `/dev/tty` branches in `foreground()` are unreachable because `may_query` already requires `stdout_terminal == true`.
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/m3-fd-order-mismatch.py` against `./target/release/sect`:
  ```sh
  python3 .scratch/highlighting/reports/11-repro-neon/m3-fd-order-mismatch.py ./target/release/sect
  ```
- **Evidence**:
  Observed output on `./target/release/sect`:
  ```text
  exit=0 PTY_A(stdout)_queried=False PTY_B(stderr)_queried=True PTY_A_used_light_from_B=True
  PTY_B raw bytes: b'\x1b]11;?\x07\x1b[c'
  ```
- **Fix suggestion**:
  Query the exact terminal that `stdout` refers to (or check `tcgetpgrp` on the exact descriptor that the query opens, in the same order: `stdout` first since highlighting writes to `stdout`, and skip the query if `stdout` is not the process's foreground controlling terminal).

---

### M-4: OSC 11 and DA1 reply reader buffers bytes with no length limit

- **Severity**: medium
- **Location**: `src/highlight/terminal.rs:111` (`terminal-colorsaurus-1.0.3/src/xterm.rs:134-162`, `src/io/read_until.rs:6-34`)
- **Impact**:
  In `terminal-colorsaurus 1.0.3`, `read_color_response` (`r.read_until(ESC, &mut buf)`, `read_until2(r, BEL, ESC, &mut buf)`, `r.read_until(b'\\', &mut buf)`) and `consume_da1_response` append to unbounded `Vec<u8>` buffers with no maximum byte count. Only the 100 ms wall-clock timeout stops reading. A valid OSC 11 reply is at most ~32 bytes (`\x1b]11;rgba:ffff/ffff/ffff/ffff\x1b\\`), and a DA1 reply is typically < 64 bytes. When a hostile or malfunctioning PTY streams bytes without a terminator, `sect` loops for the full 100 ms and allocates nearly 1 MB of reply bytes into `buf` (and on Linux, `terminal-colorsaurus/src/io/poll/unix.rs:13-14` creates a new `mio::Poll` epoll descriptor and allocates a 1024-event vector on every 32-byte chunk).
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/m4-osc11-huge-reply.py` against `./target/release/sect`:
  ```sh
  python3 .scratch/highlighting/reports/11-repro-neon/m4-osc11-huge-reply.py ./target/release/sect
  ```
- **Evidence**:
  Observed output on `./target/release/sect`:
  ```text
  exit=0 elapsed=0.104s bytes_buffered_without_limit=975121
  ```
  The query honored the ~100 ms timeout (`0.104s`), but accepted and buffered 975,121 bytes (~952 KiB) into `Vec<u8>` with no byte limit.
- **Fix suggestion**:
  Cap the OSC 11 and DA1 reply reads to a fixed stack buffer (for example 128 or 256 bytes total) and abort the query immediately when the limit is reached, returning `None` so `sect` falls back to `COLORFGBG`/dark in O(1) memory and microseconds.

---

### L-1: Unescaped LF in `SECT_THEME` and highlighting flags splits stderr diagnostics into forged lines

- **Severity**: low
- **Location**: `src/lib.rs:91`, `src/highlight/terminal.rs:76-78`, `src/cli.rs:287-318`, `src/highlight/mod.rs:51-53`
- **Impact**:
  Spec 9.1 and `tests/security_cli.rs:145-174` require stderr diagnostics to stay on one line with control characters escaped (as `label()` at `src/lib.rs:537` and `xml_declared()` at `src/structured.rs:1154` do by passing `keep_lf = false` to `escape_controls`). But `crate::report` (`src/lib.rs:91`) passes `keep_lf = true` for every part so that the static `\nTry 'sect --help'...` suffix stays on a second line. Because `SECT_THEME`, `--syntax`, `--theme`, `--highlight`, and `--color-depth` put their raw value into the error string without calling `escape_controls(..., false)`, an LF (`0x0a`) in any of those inputs is written verbatim to stderr and can forge a separate `sect: ...` diagnostic line. All other C0 controls, DEL, and C1 controls are escaped correctly.
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/l1-newline-stderr.sh` against `./target/release/sect`:
  ```sh
  sh .scratch/highlighting/reports/11-repro-neon/l1-newline-stderr.sh ./target/release/sect
  ```
- **Evidence**:
  Observed `od -c` output on stderr from `./target/release/sect`:
  ```text
  === SECT_THEME with LF and controls ===
  0000000    s   e   c   t   :       u   n   k   n   o   w   n       t   h
  0000020    e   m   e       '   b   a   d   \   x   1   b   [   3   1   m
  0000040   \n   s   e   c   t   :       f   o   r   g   e   d   '       i
  0000060    n       S   E   C   T   _   T   H   E   M   E   :       u   s
  0000100    e       -   -   l   i   s   t   -   t   h   e   m   e   s    
  0000120    t   o       s   e   e       t   h   e       n   a   m   e   s
  0000140   \n
  === --syntax with LF ===
  0000000    s   e   c   t   :       u   n   k   n   o   w   n       s   y
  0000020    n   t   a   x       '   b   a   d  \n   s   e   c   t   :    
  0000040    f   o   r   g   e   d   '   :       u   s   e       -   -   l
  ...
  ```
  Notice `\x1b` is escaped to `\x1b`, while `\n` at offset `0000040` (`SECT_THEME`) and `0000032` (`--syntax`) is written raw.
- **Fix suggestion**:
  In `crate::report` (`src/lib.rs:87-95`), escape each caller-supplied part with `escape_controls(part, false)` (or escape the interpolated user/env value with `escape_controls(val.as_bytes(), false)` in `terminal.rs:76` and `cli.rs`), and write the static `\nTry 'sect --help' for more information.` suffix separately.

---

### L-2: Non-UTF-8 `SECT_THEME` is ignored with no warning, and empty `WT_SESSION=""` selects 24-bit color depth

- **Severity**: low
- **Location**: `src/highlight/terminal.rs:27, 71-82, 158`
- **Impact**:
  1. `theme_for_run` (`src/highlight/terminal.rs:158`) reads environment variables with `std::env::var(key).ok()`. If `SECT_THEME` contains invalid UTF-8 bytes (for example `bad\xfftheme`), `var()` returns `Err(VarError::NotUnicode(_))`, `.ok()` turns it into `None`, and `select()` ignores it with no stderr warning. A valid-UTF-8 unknown theme name prints a warning.
  2. `depth()` (`src/highlight/terminal.rs:27`) checks `env("WT_SESSION").is_some()` instead of checking for a non-empty value (unlike `NO_COLOR` in `src/color.rs:62`, which ignores an empty value). Setting `WT_SESSION=""` enables 24-bit color depth even when `TERM=xterm` and `COLORTERM` is unset.
- **Reproducer**:
  Run `.scratch/highlighting/reports/11-repro-neon/l2-env-edge.sh` against `./target/release/sect`:
  ```sh
  sh .scratch/highlighting/reports/11-repro-neon/l2-env-edge.sh ./target/release/sect
  ```
- **Evidence**:
  Observed output on `./target/release/sect`:
  ```text
  non-utf8 SECT_THEME: rc= 0 stderr= b''
  empty WT_SESSION:    rc= 0 24bit_used= True stdout= b'\x1b[38;2;125;207;255mINFO\x1b[0m \x1b[1;38;2;255;255;255;48;2;135;37;54mneedle\x1b[0m\n'
  ```
- **Fix suggestion**:
  Read `SECT_THEME` with `std::env::var_os` (as `src/color.rs:44-45` already does for `NO_COLOR` and `TERM`), and emit the unknown-theme warning (escaped with `escape_controls(..., false)`) when it is non-empty and not valid UTF-8. Change the `WT_SESSION` check to `env("WT_SESSION").is_some_and(|v| !v.is_empty())`.

---

### L-3: Scanners split or pass through input escape sequences inconsistently

- **Severity**: low
- **Location**: `src/highlight/registry/text.rs:39, 231-235`, `src/highlight/registry/vrp.rs:455-472`, `src/highlight/registry/junos.rs:126-143`, `src/highlight/registry/structured/json.rs:25-52`
- **Impact**:
  Spec 3 states: "Control characters in the content stay byte-exact (spec 9.1 of the product spec). A highlighter never reads an escape in the input as its own."
  Testing raw CSI (`\x1b[31m`, `\x1b[0m`) and OSC (`\x1b]0;T\x07`) bytes in input content shows two contrasting behaviors across syntaxes:
  1. `text` (`text.rs:39, 231-235`) parses CSI (`\x1b[...`) and skips it as untokenized text so that `31m` is not colored, but it does not skip OSC (`\x1b]...`) and therefore inserts a `Number` escape around `0` inside `\x1b]0;T\x07`.
  2. `vrp`, `junos`, `routeros`, `json`, `jsonl`, and `toml` do not recognize CSI, so they insert theme escapes inside `\x1b[31m` (`[`, `31`, `31m`, `0m`) and `\x1b]0;T\x07`. The `ios`, `fortios`, `sros`, `markdown` (including fence info strings), `yaml`, and `xml` scanners pass `\x1b[31m`, `\x1b]0;T\x07`, and C1 `\xc2\x9b` through unchanged inside or outside spans.
  No scanner merges input bytes into a renderer escape sequence: every renderer escape is a complete SGR `\x1b[...m` ending with `m`, and every line ends with `\x1b[0m` before LF or CRLF. But if a user pipes content that contains ANSI SGR sequences into `sect --highlight always`, the output differs by syntax: `text` and `markdown` let the input's raw SGR/OSC run on the terminal, while `junos`/`json`/`toml`/`vrp` break the input's CSI into visible text (for example `31m`), and a single-pass SGR stripper removes the input's `\x1b[31m` on `text` but keeps it on `json`/`junos`.
- **Reproducer**:
  Input file `.scratch/highlighting/reports/11-repro-neon/l3-escape-bytes.in` (`\x1b[31mERROR\x1b[0m \x1b]0;T\x07\n`) and script `.scratch/highlighting/reports/11-repro-neon/l3-escape-bytes.sh`:
  ```sh
  sh .scratch/highlighting/reports/11-repro-neon/l3-escape-bytes.sh ./target/release/sect
  ```
- **Evidence**:
  Observed `od -c` output excerpts:
  ```text
  === syntax=text ===
  0000000  033   [   3   1   m 033   [   1   ;   3   8   ;   2   ;   2   5
  ...      E   R   R   O   R 033   [   0   m 033   [   0   m     033   ]
  0000072  033   [   3   8   ;   2   ;   2   5   5   ;   1   5   8   ;   1
  0000112  0   0   m   0 033   [   0   m   ;   T  \a 033   [   0   m  \n

  === syntax=json ===
  0000000  033 033   [   3   8   ;   2   ;   1   6   9   ;   1   7   7   ;
  0000020    2   1   4   m   [ 033   [   0   m 033   [   3   8   ;   2   ;
  0000040    2   5   5   ;   1   5   8   ;   1   0   0   m   3   1 033   [
  0000060    0   m   m ...
  ```
  In `text`, `\x1b[31m` stays intact and `\x1b]0;T\x07` is split around `0`. In `json`, `\x1b[31m` is split into `\x1b`, colored `[`, colored `31`, and plain `m`.
- **Fix suggestion**:
  Record an explicit spec 9.1-style ruling in `.scratch/highlighting/spec.md`: either (a) document that byte-exact content pass-through leaves raw escape bytes in input content unchanged and scanners do not sanitize or interpret them (removing or documenting the `text.rs:39` CSI exception), or (b) apply one consistent rule for `0x1b` across all scanners (or escape content control characters only on a TTY under an opt-in rule).

---

### I-1: Minor scanner edge defects and dependency notes

- **Severity**: info
- **Location**: `src/highlight/registry/vrp.rs:447-452`, `src/highlight/registry/junos.rs:382-386`, `src/highlight/terminal.rs:76-78`, `terminal-colorsaurus-1.0.3/src/io/poll/unix.rs:13-14`
- **Impact**:
  Four small non-security defects observed during full code inspection:
  1. **`vrp.rs:447-452`**: On a line ending with a space after an interface type name (`foo GigabitEthernet `), `word(line, end + 1)` returns an empty slice `b""`, `interface_number(b"")` returns `0 == number.len()`, and `Vrp::tokens` emits `Class::Interface` covering the trailing space (`GigabitEthernet `).
  2. **`junos.rs:382-386`**: In `edit_command(line)`, `let command = statement_head(line);` skips leading `inactive:`/`delete:` prefixes, then slices `line[command.len()..]` from index 0 of `line` instead of from after `command`. It cannot panic (`command.len() <= line.len()`), but detection misses `inactive: set system ...`.
  3. **`terminal.rs:76-78`**: When `SECT_THEME` is a very long invalid value (for example 50 KB), `sect` echoes all 50 KB to stderr in the warning message. Truncate echoed unknown values in diagnostics (for example to 128 bytes with `...`) to prevent stderr flooding.
  4. **New dependencies (`terminal-colorsaurus 1.0.3`, `terminal-trx 0.2.6`, `xterm-color 1.0.2`, `rustix 1.1.6`, `mio 1.2.5`, `libc 0.2.191`)**:
     - Start-up cost: none of these crates run constructors or I/O at process start-up; `terminal-colorsaurus` and `rustix` run only when highlighting is on, stdout is a terminal, `TERM != dumb`, and the theme is a family name or the default.
     - On Linux, `terminal-colorsaurus/src/io/poll/unix.rs:13-14` allocates a new `mio::Poll` epoll fd and 1024-entry `Events` buffer on every 32-byte `read()` during the OSC 11 query.
     - `terminal-colorsaurus`, `terminal-trx`, and `xterm-color` are maintained by one author (`tautropfli`), use `MIT OR Apache-2.0`, and contain `unsafe` blocks for `pselect`, `WaitForSingleObject`, `fcntl`, `fstat`, `ttyname_r`, `tcgetattr`/`tcsetattr`, `GetConsoleMode`/`SetConsoleMode`, `CompareObjectHandles`, and `GetFileInformationByHandleEx` (two of which have the bugs in H-2 and M-1). Replacing them with a ~80-line Unix query over `rustix` (plus the Windows console path) removes `terminal-colorsaurus`, `terminal-trx`, `xterm-color`, `mio`, and `wasi` from the dependency graph and fixes H-2, H-3, M-1, M-2, M-3, and M-4 at once.
- **Reproducer**:
  ```sh
  COLORTERM=truecolor TERM=dumb NO_COLOR=1 ./target/release/sect --highlight always --syntax vrp -e foo <<< "foo GigabitEthernet " | od -c
  ```
- **Evidence**:
  ```text
  0000000  033   [   1   ;   3   8   ;   2   ;   2   5   5   ;   2   5   5
  0000020    ;   2   5   5   ;   4   8   ;   2   ;   1   3   5   ;   3   7
  0000040    ;   5   4   m   f   o   o 033   [   0   m     033   [   3   8
  0000060    ;   2   ;   1   2   5   ;   2   0   7   ;   2   5   5   m   G
  0000100    i   g   a   b   i   t   E   t   h   e   r   n   e   t     033
  0000120    [   0   m  \n
  ```
  `GigabitEthernet ` (bytes `060`–`117`, including the trailing space) is wrapped in the `Interface` style.
- **Fix suggestion**:
  Require `!number.is_empty()` in `vrp.rs:449`, track the offset of `command` in `junos.rs:382-386`, cap echoed `SECT_THEME` length in warnings, and replace `terminal-colorsaurus` with an in-tree bounded OSC 11 + DA1 query.

---

## Checked, no finding

1. **No `unsafe` in `sect` highlighting code**:
   Inspected all 21 files under `src/highlight/` and the seam edits in `src/sink.rs`, `src/text.rs`, `src/structured.rs`, `src/emit.rs`, `src/cli.rs`, `src/lib.rs`. `src/lib.rs:8` keeps `#![forbid(unsafe_code)]`.

2. **No panics, UTF-8 boundary errors, span overlap, or context `skip` divergence across all 18 syntaxes**:
   - Read every scanner line by line: `ios` (`iosxe`, `nxos`, `iosxr`, `eos`), `vrp` (`comware`), `junos`, `routeros`, `fortios`, `sros`, `markdown` (plus `markdown/inline.rs`), `text`, `structured` (`json`, `jsonl`, `toml`, `xml`, `yaml`), `tokens.rs`, `render.rs`, `state.rs`, `registry.rs`, `theme.rs`, and `emit.rs` (`SourceStyles`, `Kept`).
   - Verified `cargo test --locked --offline -j 2 -- --test-threads=2`: all unit, integration, golden, and conformance tests passed (0 failed).
   - Ran a 2-thread mutation and property fuzzer (`.scratch/highlighting/reports/11-repro-neon/fuzz_highlight.rs`, built with `debug-assertions = true` and `overflow-checks = true`) for **5,102,035 executions in 45.01 s (113,366 exec/s)** plus 300 end-to-end CLI runs across all 18 syntaxes and 24 theme/depth pairs: **0 panics, 0 span invariant failures, 0 `skip`-vs-`line` context divergences, 0 strip mismatches, 0 missing line-end resets**.
   - Ran coverage-guided `cargo +nightly fuzz` (`libFuzzer` + AddressSanitizer + `--debug-assertions`, 2 workers, 60 s, max input 8192 bytes) across all 18 syntaxes, `detect()`, `write_escapes()`, `write_tags()`, and random-cut `skip()` equivalence: **253,601 executions** (7,952 edges, 41,779 features, 7,480 corpus units), **0 crashes, 0 failures**.

3. **Strip property, per-line reset before LF/CRLF, closed pipe, errors, fence info strings, file headers, and structured-mode projection**:
   - Checked `write_escapes` (`src/highlight/render.rs:25-77`) and `Converted` (`src/highlight/state.rs:110-179`): every line writes `\x1b[0m` directly before its original line ending (LF, CRLF, or EOF), and every emitted style escape is a fixed SGR sequence `\x1b[...m` built from compile-time `Rgb` tables (`src/highlight/theme.rs`). No style leaks across lines, across files, on error exits (stderr diagnostics have no open SGR), or on a closed pipe.
   - Verified Markdown fence info strings containing ESC, CSI, OSC, C1, and DEL bytes: `extract_language()` (`src/highlight/registry/markdown.rs:682-702`) looks up a static syntax table only and never copies info-string bytes into escape sequences.
   - Verified closed-pipe handling (`sect --highlight always --syntax ios .` with first line read and stdout closed): exited 0 with empty stderr and `\x1b[0m\n` at line end.
   - Verified multi-file headers (`==> FILE <==`) and `-o yaml` headers (`# ==> FILE <==`) with hostile filenames containing `\x1b[31m`, `\u{9b}`, `\x7f`, and `\n`: `label()` (`src/lib.rs:530-544`) escapes every control character (including LF -> `\x0a`) before writing inside `file_header()` style.
   - Verified 15 structured-mode combinations (`-f json|jsonl|yaml|toml|xml`, `-v`, `-n`, `-w`, `--exclude`, `-o json|yaml|toml`, CRLF, bare CR inside XML text, malformed JSONL records): exit codes, stripped bytes (`--highlight always` vs `--color never`), and pre-ending `\x1b[0m` matched on all 15 cases.

4. **Linear time and bounded memory for all other scanners and context skip**:
   Measured `./target/release/sect` at 50 KB, 100 KB, and 200 KB across 64 hostile cases (unclosed quotes, unclosed banners/headers/comments/fences/multiline strings, deep `/*` nesting, deep JSON/YAML/TOML nesting, nested ` ```markdown ` fences capped at `MAX_DEPTH = 2`, CommonMark `*`/`_` emphasis delimiter runs, odd-sum `***` runs, nested `[a](b)` links, increasing/long backtick runs, repeated `http://`, `<a:b`, `<a@b`, list dashes capped at `MAX_ITEMS = 8`, `>` quote markers, form feeds `\x0c`, spaces before `:`, long single-line JSON/XML selections and `-v` inversions, and context skip):
   - Every case except H-1 (`vrp`/`comware` adjacent quotes) scaled linearly (**0.97x–1.74x** per 2x size increase; 3.2 ms to 13.2 ms at 200 KB).
   - Verified state memory: `ios`, `vrp`, `junos`, `routeros`, `fortios`, `sros`, `text`, and `xml` keep `O(1)` cross-line state; `json`, `toml`, `yaml`, and `markdown` keep stacks bounded linearly by input size (`O(N)`).

5. **No OSC 11 query in a pipe, background job, non-controlling TTY, variant theme, or `TERM=dumb`**:
   - Verified by PTY tests (`tests/highlight_themes.rs` and custom PTY scripts): no query when stdout is a pipe, when running as a job-control background job (`set -m; ... &`), when stdout is a non-controlling PTY (`setsid` without `TIOCSCTTY`), when `--theme` or `SECT_THEME` names a variant, when `TERM=dumb`, or when highlighting is off (`--color never`, `--highlight never`, `-c`, `-l`).
   - Verified silent/partial OSC 11 replies time out cleanly in ~109 ms (`QUERY_BUDGET = 100ms`) and fall back to `COLORFGBG` or dark.
   - Verified Windows `legacy_console()` (`src/highlight/terminal.rs:175-179`) against `anstream-1.0.0/src/auto.rs:110-126, 187-194`: `current_choice()` returns `ColorChoice::Always` only for `StreamInner::Wincon` and `AlwaysAnsi` for VT pass-through.

6. **Hostile values in `COLORTERM`, `TERM`, `COLORFGBG`, `NO_COLOR`, and long `SECT_THEME`/`WT_SESSION`**:
   Tested 100 KB values, invalid UTF-8 (`\xff`), control bytes, and empty values for `COLORTERM`, `TERM`, `COLORFGBG`, `WT_SESSION`, `NO_COLOR`, and `SECT_THEME`: no panics, no hangs, and linear time. (`SECT_THEME` non-UTF-8/LF and empty `WT_SESSION` are recorded in L-1 and L-2.)

7. **Dependencies, licenses, build scripts, and third-party notices**:
   - `cargo audit --deny warnings` (RustSec DB, 1,596 advisories, 65 locked crates): **0 vulnerabilities, 0 warnings**.
   - `cargo deny --offline --locked check`: **0 errors** across advisories, bans, licenses, and sources (all crates from `crates.io-index`, all under `MIT`, `Apache-2.0`, `BSD-3-Clause`, `Unicode-3.0`, or `Apache-2.0 WITH LLVM-exception`).
   - `python3 scripts/generate-third-party-notices.py --check`: **up to date**.
   - Inspected all 11 files in `third-party/*.txt` and every source citation in `src/highlight/`: all sources are permissive (`MIT`, `Apache-2.0`, `ISC`, `BSD-3-Clause`), none are GPL/AGPL/LGPL, and every cited palette and keyword source has a matching notice file included in `THIRD-PARTY-NOTICES`.
   - Inspected `rustix-1.1.6/build.rs` and `libc-0.2.191/build.rs`: standard target/compiler feature probes only, no network access.
   - Checked release binary size: `target/release/sect` is 3.1 MB (within the +600 KB budget of spec 11 over 2.9 MB).
