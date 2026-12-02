# 10: Integration, gates, docs, release 0.2.0

Status: resolved
Blocked by: 02, 03, 04, 05, 06, 07, 08, 09, 11

## Scope

- Run all gates of spec 11 (speed, context cost, size, start-up) in normal power; write `reports/` with the numbers.
- Cross-model final review. The security audit is issue 11 (it must be done first).
- README: a highlighting section, flags, themes, the pipe rules; demo GIF with highlighted output (k8s YAML, Cisco, Junos, a log). GLOSSARY terms. `--help`. CHANGELOG `0.2.0` (with the security fixes already on main).
- Release 0.2.0 (needs the user's go): version, tag, release run, Homebrew, Scoop, winget.

## Progress

- 2026-12-02: docs, `--help`, CHANGELOG `0.2.0 (unreleased)`, demo GIF with highlighting, and all gates of spec 11 (pass) on `simnv/hl10-docs`. Report: `reports/10-gates.md`. Left: the cross-model final review and the release (needs the user's go).

## Comments

2026-12-02: Released v0.2.0 (tag on ea5ad04). Release run 46925097110 green: 5 targets, attestations, GitHub release, Homebrew formula. Scoop bucket updated to 0.2.0 by the excavator. winget skipped: the 0.1.0 PR microsoft/winget-pkgs#494975 still waits for a moderator.
