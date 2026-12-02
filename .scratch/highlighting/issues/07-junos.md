# 07: Junos (curly and set)

Status: ready-for-agent
Blocked by: 01, 03

## Scope

Spec 7.1 for Junos: the curly hierarchy (`{`, `}`, `;`, `/* */` comments across lines, `#` comments, `inactive:` and `protect:` prefixes, `## SECRET-DATA` and `$9$…` secrets, `description "…"`) and `set`/`delete`/`deactivate` lines (`set` as keyword, `delete`/`deactivate` as negation). Interfaces (`ge-0/0/0`, `xe-0/0/0.0`, `et-0/0/0`, `ae0`, `lo0`, `irb.10`, `fxp0`, `em0`), addresses, prefixes, `user@host>` and `user@host#` prompts, `[edit …]` lines.

Keyword source: vincentbernat/pygments-junos (ISC) allowed; record it.

## Done when

Golden files for both styles, detection tests (curly vs set vs JSON with braces: a JSON file must not score as Junos), 100 MB/s, linear-time tests (an unclosed `/*`).
