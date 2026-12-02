One change before merge: do not start an external program in `foreground()` (src/highlight/terminal.rs). It runs a program found through PATH on each terminal start (PATH hijack, a 2.4 ms fork, and the output format of that tool differs between systems, for example BusyBox and macOS).

Use the `rustix` crate (MIT OR Apache-2.0) in place of it, with only the features you need (for example `termios` and `process`), as a Unix-only dependency: `rustix::process::getpgrp()` and `rustix::termios::tcgetpgrp()` on the terminal file descriptor that the query uses (open `/dev/tty` if needed). The crate has safe APIs, so `#![forbid(unsafe_code)]` stays. Keep the rule: on any error, do not query.

Keep the PTY background-job test, and show that it still hangs when the guard is removed. Update THIRD-PARTY-NOTICES with the generator, report the new binary size delta, and run cargo test -j 4, clippy -D warnings and fmt --check. Commit on your branch and report with worker_done.
