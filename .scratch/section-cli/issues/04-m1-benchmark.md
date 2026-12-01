# 04: M1 benchmark and performance review

Status: needs-triage
Milestone: M1
Blocked by: 01, 02, 03
Owner: agy neon xhigh (performance reviewer)

## Goal

Measure the text mode, find the largest costs, and propose targets. The user decision is "measure first": there is no fixed number before this task.

## Scope

- A repeatable benchmark script under `bench/` that makes its own inputs (not committed): a Cisco-like config of 200 MB and of 1 GB with realistic line lengths, a deep-indent file, and a file with long lines. Cases: literal pattern with few matches, literal with many matches, regex without a literal, `-p`, `-t`, `-v`, `-c`, file input against stdin pipe, output to `/dev/null` against a pipe.
- Compare with `rg` (same pattern, plain line match), `grep`, and an `awk` section one-liner. Report GB/s, peak memory and start-up time (`--version`, empty input). Use `hyperfine` when present.
- Profile the release binary and name the top costs.
- Review the hot path of the code for: allocation per line, double scans of the same bytes, regex use where a literal prefilter is possible, flush behavior, buffer sizes, read strategy for files (buffered read against memory map) and for pipes.
- Deliver a list of findings ordered by measured gain, each with the proposed change. Small, safe changes can be made directly, each in its own commit with before and after numbers. Larger changes are proposals.
- Propose the performance targets for M1 as numbers that a later check can pass or fail.

## Constraints

- Correctness first: all conformance cases stay green after each change.
- No `unsafe` and no threads without a measured gain that is in the report, and a written safety argument.

## Done when

The report with tables, findings and proposed targets is in `.scratch/section-cli/research/05-m1-performance.md`, and each code change is committed on the worktree branch with its numbers.

## Comments
