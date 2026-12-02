Do a maximum-depth defensive security audit of the syntax highlighting feature of `sect` (Rust CLI, MIT/Apache, published on GitHub, Homebrew, Scoop, winget). This is an authorized review of our own code, to find and report defects before release 0.2.0. Do not change product code. Write your report to `.scratch/highlighting/reports/11-security-MODEL.md` (MODEL = `neon`: your report is `11-security-neon.md`) and commit only that file and any reproducer files under `.scratch/highlighting/reports/11-repro-neon/`.

Read first: `.scratch/highlighting/issues/11-security-audit.md` (the checklist; cover every item), `.scratch/highlighting/spec.md` (the contract, especially sections 2, 3, 8, 9.3, 11), the earlier audits `.scratch/section-cli/reports/14-security-astra.md` and `14-security-neon.md` (their style and depth), and spec 9.1 of `.scratch/section-cli/spec.md`.

Code under review: the change from tag v0.1.0 to main HEAD in `src/highlight/` (core, registry/*, tokens, theme, terminal), `src/sink.rs`, `src/text.rs`, `src/structured.rs`, `src/emit.rs`, `src/cli.rs`, `src/lib.rs`, the new dependencies (`terminal-colorsaurus`, `rustix`) and `scripts/generate-third-party-notices.py` with `third-party/`.

Method:
- Read every scanner (ios, vrp, junos, routeros, fortios, sros, markdown, text, structured, tokens) for slicing and UTF-8 boundary panics, unbounded loops, quadratic work (rescans, nested loops over a line, backtracking over quotes or delimiters), and state that can grow without limit.
- Prove each finding with a reproducer: a command and an input file, with the measured time ratio, the panic message, or the raw output bytes (`od -c`). Measure linear time at two or more sizes.
- Fuzz: write a small fuzz or property program outside `src/` (for example under the reproducer folder or in `/tmp`) that feeds random and mutated inputs to every syntax through the CLI or the public API, with `--highlight always`, and checks: no panic, the strip property (output without escapes = `--color never` output), every line ends with a reset before its line ending, no escape byte from the renderer inside the content.
- Terminal query: check the OSC 11 / DA1 path for hangs (no answer, partial answer, a huge answer, garbage), terminal mode restore on every exit (closed pipe, SIGINT, SIGTERM, panic=abort, error exit), background jobs, a non-controlling tty, and input that the user typed during the query.
- Environment: hostile `COLORTERM`, `TERM`, `COLORFGBG`, `WT_SESSION`, `SECT_THEME`, `NO_COLOR` values (very long, control characters, invalid UTF-8).
- Dependencies: licences, `unsafe` in the new crates, maintenance, what they do at start-up.

Limits: other agents work on this machine. Use `cargo build --release -j 2` at most, keep fuzz runs to 2 threads, and stop each fuzz run after 10 minutes. Rust: `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`.

Report format: a summary table (ID, severity critical/high/medium/low/info, title, file:line), then one section per finding with impact, a reproducer, evidence, and a fix suggestion. Add a section "Checked, no finding" that lists each checklist item that you checked and found clean, with how you checked it. Write in ASD-STE100 Simplified Technical English.
Placement: this machine (local), the user named it.
