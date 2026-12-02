# 08: RouterOS, FortiOS, SR OS

Status: ready-for-agent
Blocked by: 01, 03

## Scope

Spec 7.1 for three families:

- RouterOS: `/path` lines as section, `add`/`set`/`remove` (negation), `key=value` pairs, line continuation with `\`, `#` comments, interfaces (`ether1`, `sfp-sfpplus1`, `bridge`, `vlan10`, `wlan1`), `comment=` text, `password=`/`secret=` values, the `[admin@MikroTik] >` prompt. Source: highlight.js `routeros.js` (BSD-3) allowed. Do not use the AGPL MikroTik grammar.
- FortiOS: `config`/`edit`/`set`/`unset`/`next`/`end` nesting, `unset` as negation, quoted strings, `ENC …` secrets, interfaces (`port1`, `wan1`, `internal`), the `FGT #` prompt.
- SR OS: classic CLI (`configure`, `exit`, `exit all`, `no`, `shutdown`) and MD-CLI (`{ }` hierarchy, `admin-state enable|disable`, `[gl:/configure …]` lines), `#` comments, interfaces and ports (`1/1/1`, `1/1/c1/1`, `lag-1`, `system`), `A:node#` prompts. Do not use the GPL Nokia grammar.

## Done when

Golden files for each family (both SR OS CLIs), detection tests, 100 MB/s, linear-time tests.
