# Syntax highlighting for `sect` output: research

Date: 2026-12-02. Method: crates.io API, GitHub API (`gh`), web search, and two small test builds in /tmp (`/tmp/hl`, `/tmp/ts`). Test machine: this Mac (Apple Silicon, macOS). Release profile: LTO fat, panic=abort, codegen-units=1, strip. Rust baseline "hello" binary: 0.30 MB.

## 1. Rust highlighting engines

| Crate | Version / date | Licence | Notes |
|---|---|---|---|
| syntect | 5.3.0, 2025-09-27 (repo pushed 2026-10-31) | MIT | Sublime syntaxes + TextMate themes. 45.8M downloads. Regex backend: `regex-onig` (C lib, default) or `regex-fancy` (pure Rust). |
| two-face | 0.5.3+bat-0.27.0, 2026-11-28 | MIT OR Apache-2.0 | Bat's extra syntaxes and themes as a crate. Repo moved to codeberg.org/CosmicHarper/two-face. Tracks bat releases. Has TOML, Nginx, INI, log, syslog, CSV, Apache, Dockerfile, Terraform and more. No Cisco/Junos. |
| fancy-regex | 0.20.2, 2026-11-11 | MIT | Pure Rust. Used by syntect `fancy`. |
| onig | 6.5.3, 2026-04-27 | MIT | Needs a C compiler. Hurts cross-compile and musl/Windows builds. |
| tree-sitter-highlight | 0.27.2, 2026-11-07 | MIT | Official. Needs one grammar crate per language (C code). |
| inkjet | 0.11.1, 2024-09-15 | MIT OR Apache-2.0 | Repo **archived** (GitHub). Bundles many tree-sitter grammars. Stale. |
| arborium | 2.18.2, 2026-08-28 | not checked | tree-sitter bundle (bearcove). Not evaluated. |
| autumnus | 0.9.0, 2026-01-23 | not checked | tree-sitter + themes. Not evaluated. |
| synoptic | 2.2.9, 2024-11-30 | MIT | Small, regex-based, pure Rust, in-code rule definitions. Last release 2024. |
| syntect-assets | 0.23.6, 2023-08-22 | n/a | Dead. Use two-face. |

### Measured binary size (my test, `/tmp/hl`, includes only syntect + dumps, no `sect` code)
Baseline 0.30 MB. Added cost:

| Variant | Binary | Added |
|---|---|---|
| syntect `default-fancy` (default syntaxes + themes dump) | 2.06 MB | +1.75 MB |
| syntect `default-onig` | 1.31 MB | +1.0 MB (+ needs C toolchain) |
| two-face extra syntaxes (fancy) | 2.73 MB | +2.4 MB |
| tree-sitter-highlight + json + yaml + toml-ng grammars (`/tmp/ts`) | 1.74 MB | +1.44 MB for 3 grammars |

`sect` is 2.9 MB now. Any engine with bundled grammars roughly doubles it (to 4.6-5.6 MB). Onig is smaller but C. Fancy pulls in regex-heavy code. Tip not tested: `default-features=false` plus a hand-built dump with only 6-10 syntaxes should cut the dump part a lot. Not measured.

### Measured throughput (my test, line by line, includes 24-bit escape string building; load time excluded)
Inputs: 33 MB IOS-like config (proxy syntax: bash), 13 MB JSON Lines, 10 MB Markdown, 12 MB YAML.

| Engine | bash | JSON | Markdown | YAML |
|---|---|---|---|---|
| syntect fancy | 1.2 MB/s | 3.9 | 0.7 | 1.5 |
| syntect onig | 2.2 MB/s | 3.3 | 1.5 | 1.5 |
| two-face (fancy) | 1.3 MB/s | 3.3 | 0.8 | 1.7 |
| tree-sitter-highlight (events only, no output) | n/a | 10.1 MB/s | n/a | 25.4 MB/s (YAML query likely sparse) |

Result: all engines run at 1-25 MB/s, i.e. 500-10000x slower than sect's 13 GB/s text path. Syntect loads its dump in tens of ms at startup (not measured). Windows: syntect fancy is pure Rust, fine. Onig and tree-sitter need a C compiler (cc crate), works on MSVC but adds CI cost. Stateful engines (syntect, tree-sitter) also need all lines in order, so a "section" that skips lines breaks parser state (a block that starts before the match). Plan for this: highlight each emitted block from its start, or accept a stateless line scheme.

Maintenance: syntect active but slow (one release/year). tree-sitter very active. synoptic and inkjet stale.

## 2. Grammars for network configs

| Project | Format | Licence | Last push | Coverage / note |
|---|---|---|---|---|
| mburknoe/CiscoSyntax-Badwifi-Sublime-syntax | .sublime-syntax (ST3+4), one 10 KB file | MIT | 2025-12-26 | IOS, IOS-XE, NX-OS. Interfaces, IPv4/6, CIDR, MAC, ACL, BGP, VRF, QoS, comments, descriptions, `no`/`default`. Best licence-safe candidate for syntect. 4 commits only. |
| heyglen/network_tech | .sublime-syntax (separate files) | Apache-2.0 | 2024-06-22 | IOS, IOS-XR, NX-OS, ASA, ACE. Most vendors in one repo. Has tests. Includes Python plugin code (not needed). |
| tunnelsup/sublime-cisco-syntax | .tmLanguage | none stated (no licence) | 2018-07-31 | Widely forked. Cannot redistribute without a licence. |
| illotum/IOS-Syntax | .tmLanguage | none | 2011 | Old. |
| DiogoAndre/language-cisco | Atom CSON (TextMate-like) | MIT | 2020-12-29 | IOS. Convertible but needs work. |
| nprintz/junos-sublime-pkg | Sublime | none | 2016-08-04 | Junos. No licence. |
| with-tyler/junos-syntax | Obsidian (CodeMirror/Prism style) | MIT | 2025-11-24 | Junos. Different engine. |
| stelucz/language-juniper-junos | Atom | MIT | 2017 | Junos curly. |
| vincentbernat/pygments-ios, pygments-junos | Pygments lexers | ISC | 2023-03 / 2022-11 | Good, tiny, permissive. Python regex: needs manual port. |
| nemith/pygments-routerlexers | Pygments | none | 2016 | Cisco IOS. |
| rouge-ruby/rouge `cisco_ios.rb` | Rouge lexer | MIT (repo shows NOASSERTION in API; verify) | 2026-10-29 | In upstream Rouge, actively kept. |
| highlight.js `routeros.js` | hljs | BSD-3-Clause | 2026-11-11 | MikroTik only. |
| ReK42/sublime-mikrotik-routeros | Sublime | AGPL-3.0 | 2025-09 | Do NOT use (AGPL). |
| Azagtot/zed-mikrotik-routeros, olonezets/rsc | Zed / Pulsar | MIT | 2026-09 | RouterOS. Other engines. |
| decastromonteiro/vscode-nokia-sros-syntax | VS Code TextMate | GPL-3.0 | 2023-02 | Do NOT use (GPL). |
| dgethings/tree-sitter-cisco-ios-jinja2 | tree-sitter | MIT | 2026-09-13 | Full parser for IOS. Larger than needed. |
| scotho3/tree-sitter-junos | tree-sitter (from YANG) | Apache-2.0 | 2026-11-02 | Junos curly. 0 stars, young. Unverified quality. |
| txj/tree-sitter-junos | tree-sitter | none | 2026-11-21 | No licence. |
| danielmacuare/netcli-highlight | Python script | GPL-3.0 | 2025-11-11 | Cisco/Juniper/Arista CLI. GPL, prior art only. |
| click0/npp-udl | Notepad++ UDL | Unlicense | 2019 | IOS, Junos, RouterOS, AlliedTelesis. Keyword lists reusable. |

Not found at all (searched GitHub): dedicated grammars for Arista EOS, Huawei VRP, FortiOS. Arista EOS is IOS-like, so an IOS grammar works. VRP is IOS-like too (`interface`, `undo`, `#` as separator). FortiOS (`config`/`edit`/`set`/`next`/`end`) and Junos `set` style are line-oriented: one small custom rule set each. Bat/two-face ship none of Cisco, Junos, RouterOS. No Cisco in default syntect either.

Engine tie-in: `.sublime-syntax` and `.tmLanguage` load in syntect only. Tree-sitter grammars need tree-sitter. Pygments, Rouge, hljs lexers are regex tables; port by hand.

## 3. How other tools do it

- bat: syntect + bundled dump of ~200 syntaxes (via two-face for the 02_Extra set). Apache-2.0 / MIT. Themes are `.tmTheme`. Has `ansi` theme (3-bit, works on light and dark). Bat 0.26+ detects light/dark terminal background and uses `--theme-dark` / `--theme-light` (`BAT_THEME_DARK`, `BAT_THEME_LIGHT`). Defaults Monokai Extended / Monokai Extended Light. Detection waits for a terminal reply (issue #1746 says 1-100 ms). The `ansi` theme encodes palette numbers as `#NN0000` and maps back to ANSI codes.
- delta (MIT, v active): uses syntect via bat assets. Picks light/dark with `--light`/`--dark` flags or terminal query; `--syntax-theme`. Most users set it by hand.
- ripgrep: no highlighting, only match colours (like `sect` today).
- lnav (BSD-2-Clause): own log format engine, regex-based, colours by semantic type (IPs, numbers, log levels, hashes, URLs, quoted strings). Uses theme JSON, ANSI-aware.
- grc / grcat (garabik, GPL-2 per COPYING; GitHub API shows NOASSERTION): regex rules per command in `colourfiles/conf.*`. Has ping, traceroute, netstat, ip, ss, tcpdump, nmap, mtr, ifconfig, iptables. Not Cisco.
- ccze (GPL-2, C, old): log colouriser. Not verified here (no repo found).
- colout (nojhan, GPL-3.0, Python): regex to colour, `--theme`. Slow.
- hl (pamburus/hl, MIT, Rust): JSON/logfmt log viewer. Colours by field. Fast, not a general highlighter.
- netcli-highlight (GPL-3.0): Python wrapper for Cisco/Juniper/Arista over SSH.
- ciscoconfparse / netmiko / rich: ciscoconfparse parses, does no colour. Netmiko has none. Rich has a Pygments bridge only. (Not verified in depth.)

What good Cisco highlighting looks like (consolidated from the Sublime packages above):
1. Comment: lines starting `!` (dim / grey). Also `#` for VRP, banner blocks.
2. `no` / `undo` / `default` prefix: distinct (often red or magenta). `shutdown` red, `no shutdown` green.
3. Top-level keywords (`interface`, `router`, `ip route`, `vlan`, `line`, `access-list`, `class-map`, `policy-map`, `route-map`, `vrf`): bold.
4. Interface names (`GigabitEthernet1/0/1`, `Po10`, `Vlan20`, `Loopback0`, `Eth1/1`): cyan.
5. IPv4, IPv6, CIDR, wildcard masks, MAC: one colour (yellow or blue). Not numbers in general.
6. `description` text and `remark`: its own colour, rest of line (string-like).
7. VLAN lists/numbers, AS numbers, ACL numbers: number colour.
8. Quoted strings, passwords hashes (`secret 5 $1$...`): string colour / dim.
9. Indentation depth carries the section structure, so leave it plain.

All of this is regex-per-line and context-free except for "inside interface" which is optional. A hand-written scanner can do it in under 300 lines.

## 4. Markdown in terminal

- Syntax highlight (syntect Markdown, or tree-sitter-md 0.5.4, 2026-10-24): keeps text as-is, so `sect` output stays a faithful filter result. Syntect Markdown speed in my test: 0.7-1.5 MB/s.
- Rendering (changes layout, adds wrapping): glow (Go), mdcat (`pulldown-cmark-mdcat` 2.x, MPL-2.0 + Apache-2.0, file-level copyleft), termimad (MIT, own parser, not full CommonMark), streamdown-rs (MIT, streaming). All wrong for a filter: they reflow text, drop markup chars, and break the line mapping to the input. Recommend not rendering.
- Cheap path: line-based rules: `#` headings bold, fenced code ``` dim or code colour, `` `code` ``, `**bold**`, list markers, `>` quotes, links. Fenced state is one bit.

## 5. Plain text and logs

Prior art (grc, lnav, ccze, hl, colout) agrees on a short token set:
- IPv4/IPv6, CIDR, MAC, hex (`0x...`)
- numbers with units (`10Gb/s`, `45%`, `3ms`)
- timestamps/dates (ISO 8601, syslog `Mon DD HH:MM:SS`, uptime `1d02h`)
- URLs and e-mail
- log levels (ERROR/WARN/INFO/DEBUG, `%LINK-3-UPDOWN`, Cisco `%FACILITY-SEV-MNEMONIC`) with severity colour
- quoted strings, `key=value` keys
- up/down/enabled/disabled/err-disabled state words

Keep to about 6 colours. For network show output, state words and IP/MAC give most of the value.

## 6. Themes: ANSI 16 vs 256 / truecolor

- 16 ANSI colours inherit the user's terminal theme, so they work on light and dark without detection. bat's own `ansi` theme exists for this reason. Risk: bright colours and "yellow on white" look weak in some palettes; avoid bright white/black and avoid blue on dark (use cyan/magenta). Works in Windows Console via anstream (already used).
- 256 / truecolor: nice but needs background knowledge (light vs dark) and capability detection (`COLORTERM=truecolor`). Bat detects background via OSC 11 query (adds 1-100 ms and needs a tty, bad for a fast pipe tool). Delta needs a flag.
- No-detection option: use 16 colours + attributes (bold, dim, italic, underline), which also stay readable in `less -R`. Match highlight stays bold red; give syntax colours that do not clash: use dim for comments, cyan for interfaces/IPs, green/yellow for values, magenta for `no`.
- Do not use `Default` + reverse video.

## Summary for decision

- An engine (syntect, tree-sitter) costs +1.4 to +2.4 MB (50-80% of current binary) and runs at 1-25 MB/s, which kills the "13 GB/s" claim whenever colour is on, unless highlighting runs only on emitted lines (it does: only output is highlighted, which is usually a small share).
- The best-licensed Cisco source is mburknoe (MIT) and heyglen (Apache-2.0). No usable grammars found for Huawei VRP, Arista EOS, FortiOS, Junos `set`, Nokia (GPL).
- A small hand-written per-format scanner (no regex engine) gives the same quality for network configs, Markdown and plain text, with ~0 size cost. JSON/YAML/TOML/XML can use the same scanner style (sect already parses them).
- Unverified: syntect dump load time; trimmed-dump size; arborium and autumnus licence; Rouge licence flag; grc exact licence; ccze repo.
