# Spec: syntax highlighting (release 0.2.0)

Status: decided by grilling, 2026-12-02. Research: `research/engines-and-grammars.md`.
The product spec is `../section-cli/spec.md`. This spec changes its color rules in sections 5 and 8 (see section 10 here).

## 1. Purpose

When the output goes to a terminal, `sect` colors the printed text by its syntax: network device configurations, Markdown, plain text, and the structured formats. The hits stay easy to see. A pipe gets the same bytes as today.

## 2. When highlighting is on

- `--highlight auto` (default): highlighting is on when stdout is a terminal and color is on (`--color auto` on a terminal, or `--color always`).
- `--highlight always`: highlighting is on also in a pipe (for example `| less -R`). It turns color on as `--color always` does, also when `NO_COLOR` is set.
- `--highlight never`: the 0.1 style (hits and file headers only).
- `--color never` always wins: no escape sequence at all.
- Output encodings that cannot carry ASCII escape sequences as plain bytes disable all color. These include UTF-16, UTF-32, and stateful encodings such as ISO-2022-JP. With an ASCII-compatible encoding, the program writes the escape sequences without conversion.
- In a pipe, `--color always` without `--highlight always` colors only the hits and the file headers, as in 0.1.
- `-c` and `-l` output is never highlighted (only file names and counts are printed).
- When highlighting is off, the program does not enter the highlighting code, and the speed gates of 0.1 do not change.

## 3. Byte rules

- Highlighting adds escape sequences only. Remove only the style sequences that the program added. The remaining bytes are the same as the output of `--color never`. This is a property test for each syntax.
- Each line ends with a reset before its line ending (LF or CRLF), unless the line ends inside an input escape sequence. The next line opens its styles again outside the sequence.
- Control characters in the content stay byte-exact (spec 9.1 of the product spec). A highlighter never reads an escape in the input as its own.
- The renderer does not style an input escape sequence or C1 control. It ends the current style before ESC or C1. It can start a style again only after the CSI, OSC, DCS or other ESC sequence ends.
- This rule also applies to hit styles. Only the UTF-8 form (bytes `C2 80` through `C2 9F`) is a C1 control. A raw byte from `80` through `9F` is data.
- A control string can continue on a later output line of the same input. The renderer resets its input escape state before each input. It does not change or remove input bytes.

## 4. Hits

- The theme has a hit style that no syntax class uses (for example bold with a strong background). On the bytes of a hit, the hit style replaces the syntax style.
- A hit on part of a character colors the full character. The byte match and the selection do not change.
- File headers and line numbers (`-n`) have their own theme styles.

## 5. Syntaxes

### 5.1 Names

`--syntax NAME` sets the syntax. `--list-syntaxes` prints the names, their aliases and their families.

| Family | Names (aliases) |
|---|---|
| IOS-like | `ios` (`cisco`), `iosxe`, `nxos`, `iosxr`, `eos` (`arista`) |
| VRP-like | `vrp` (`huawei`), `comware` (`h3c`) |
| Junos | `junos` (`juniper`): curly hierarchy and `set` lines |
| RouterOS | `routeros` (`mikrotik`) |
| FortiOS | `fortios` (`fortinet`) |
| SR OS | `sros` (`nokia`) |
| Markdown | `markdown` (`md`) |
| Plain text | `text` |
| Structured | `json`, `jsonl`, `yaml`, `toml`, `xml` |

- One scanner for each family. A variant changes only its keyword sets and small markers (for example `undo` in place of `no`).
- `--syntax` changes only the colors. It never changes the mode, the format or what is matched. `-f FMT` sets the syntax of a structured format.

### 5.2 Detection

For each input, in this order:

1. `--syntax NAME`.
2. Structured mode: the syntax of the detected or given format.
3. The extension: `.md`, `.markdown` give Markdown. Other extensions go to step 4.
4. Score the first 64 KiB. Count each marker at most twice. The sample must have at least two non-blank lines. The highest family score wins if it has at least four points and no other family has that score. Variant markers then select a variant. If none wins, use the family default (for example `ios` or `vrp`).
5. Else plain text.

Markdown, YAML, and TOML compete with the network syntaxes in step 4:

- Markdown gives four points each for an ATX heading with text, a code fence, or a line with an inline link or emphasis. List marks alone give no points.
- YAML gives two points for a mapping line, including a key after a sequence mark. Add two points for a sequence mapping line and two for an empty, comment-only, or block-scalar value. An aligned value gives no points. The format sniff and the syntax score both treat a value after two or more blanks or an initial tab as aligned. Two aligned values or a tab in the indentation cancel the YAML score.
- A plain row that is the first indented content under an empty or comment-only key also cancels the YAML score. Skip comments and blank lines before that content. Mapping lines, sequence items, and lines that start with YAML node indicators are not plain rows. Do not score the contents of a block scalar.
- TOML gives one point for a `[table]` or `[[array]]` header with a bare key path. An array header adds one point. A bare key assignment gives three points if the key is dotted or the value starts with a quote or `[`. Plain INI assignments give no points. INI with TOML-like syntax can get TOML colors. Syntax detection does not select TOML mode.

- Detection never waits for more input only to pick a syntax. It uses the bytes that are already read when the first line must be printed (a stdin stream does not stall).
- Detection runs only when highlighting is on.

## 6. Token classes

The theme gives one style to each class. A syntax uses only these classes.

| Class | Used for |
|---|---|
| `comment` | `!`, `#`, `/* */`, `//` comments; Markdown HTML comments |
| `keyword` | first word of a command; Markdown heading marker |
| `section` | command that opens a section (top level in IOS-like and VRP-like, a block in Junos, `config` in FortiOS) |
| `negation` | `no`, `undo`, `delete`, `deactivate`, `disable` |
| `state-down` | `shutdown`, `down`, `disabled`, `inactive`, failure words |
| `state-up` | `up`, `enabled`, `active`, `ok` |
| `interface` | interface names (`GigabitEthernet0/0/1`, `Gi0/1`, `xe-0/0/0.0`, `ether1`, `port1`, `1/1/c1/1`) |
| `address` | IPv4, IPv6, prefix (`10.0.0.0/8`), dotted mask, wildcard |
| `mac` | MAC address in all common forms |
| `number` | numbers, VLAN lists and ranges, units (`10G`, `1500`) |
| `string` | quoted strings; `description`, `remark`, `alias` text |
| `secret` | the value after `password`, `secret`, `key`, `community` and similar (dim; the bytes still print) |
| `prompt` | device prompt lines (`Router#show run`) |
| `url` | URLs |
| `key` | key of JSON, YAML, TOML, XML attribute name; `key` of `key=value` |
| `literal` | `true`, `false`, `null`, YAML `~` |
| `tag` | XML tag names, YAML tags and anchors |
| `punctuation` | brackets, `:`, `=`, `,` of structured formats |
| `heading` | Markdown heading text |
| `emphasis`, `strong` | Markdown |
| `code` | Markdown code spans and code blocks in an unknown language |
| `link` | Markdown link text and targets |
| `list-marker` | Markdown list and quote markers |
| `log-error`, `log-warn`, `log-info`, `log-debug` | log levels, Cisco `%FAC-SEV-MNEM` by severity |
| `time` | dates and times (ISO 8601, syslog, Cisco `*Mar  1 00:00:01.123`) |

## 7. Languages

### 7.1 Network families

Highlight by token class (section 6). No command grammar: the scanner does not know which commands exist and never shows an error. Section keywords are bold, comments dim, `no`/`undo` and `shutdown` distinct, secrets dim.

Context that crosses lines: IOS-like `banner` bodies (until the delimiter), certificate blocks (until `quit`), Junos `/* */` comments, quoted strings that span lines.

Keyword lists may come from grammars with a permissive licence: mburknoe/CiscoSyntax-Badwifi-Sublime-syntax (MIT), heyglen/network_tech (Apache-2.0), vincentbernat/pygments-ios and pygments-junos (ISC), highlight.js `routeros.js` (BSD-3). Record the source of each list in the code, and add each source to `THIRD-PARTY-NOTICES`. Do not copy from sources without a licence or with a GPL or AGPL licence (see the research).

### 7.2 Markdown

Highlight the source; never render. Headings, emphasis, strong, code spans, fenced and indented code, links, list and quote markers, tables, rules, HTML comments. A fenced block with a language that `sect` knows (fence names map to section 5.1 names and aliases, plus `sh`-style names map to `text`) uses that highlighter. Other languages get the `code` class.

The scanner never reads ahead, so that output streams line by line. A setext heading colors only its underline; the text line before it keeps the paragraph colors.

### 7.3 Plain text

Color tokens: IPv4, IPv6, prefixes, MACs, numbers with units, dates and times, URLs, quoted strings, log levels (`ERROR`, `WARN`, `WARNING`, `INFO`, `DEBUG`, `TRACE`, `FATAL`, `CRIT`, …), Cisco `%FAC-SEV-MNEM`, the key of `key=value`, up/down words. The words `true` and `false` get the up and down states, with no case distinction.

### 7.4 Structured formats

JSON, JSON Lines, YAML, TOML and XML: keys, strings, numbers, literals, comments, tags, anchors, attributes, punctuation. Use the parser token positions where an engine can give them at low cost, else a lexer that agrees with the parser on valid input (a test compares both on the conformance inputs).

### 7.5 Converted output

`-o json|yaml|toml` output is highlighted in its output format when highlighting is on. The serializer applies the hit style to the output tokens that came from matched keys or values.

## 8. Context

The style of each printed line must be the same as when the highlighter scans the full input from its start. A section that starts in the middle of a code fence, a banner, a multi-line string or a comment gets the colors of that context.

- The producers (text mode, structured mode) give the sink the bytes that they do not print, in input order, only when highlighting is on.
- A highlighter may skip those bytes fast with a prefilter (for example `memchr` for the bytes that can change its state).

## 9. Themes and terminal

### 9.1 Themes

Built-in themes only (no theme files in 0.2.0):

| Name | Variants |
|---|---|
| `sect` | `sect-dark`, `sect-light` (defaults, tuned for configs and hits) |
| `solarized` | `solarized-dark`, `solarized-light` |
| `gruvbox` | `gruvbox-dark`, `gruvbox-light` |
| `nord` | dark only |
| `dracula` | dark only |

- `--theme NAME` or `SECT_THEME=NAME` (the flag wins). A family name (`sect`, `solarized`, `gruvbox`) picks its dark or light variant by the terminal background. A variant name is used as given.
- `--list-themes` prints the names.
- Colors come from the published palettes (MIT or similar licence), mapped to the classes of section 6. Record each source in `THIRD-PARTY-NOTICES`.

### 9.2 Color depth

- Themes are 24-bit. The depth is 24 when `COLORTERM` is `truecolor` or `24bit` (or Windows Terminal, `WT_SESSION`), 256 when `TERM` contains `256color`, else 16.
- At depth 256 most colors map to the nearest xterm color. Some roles use fixed colors to keep them distinct.
- At depth 16 the renderer uses one fixed ANSI role map for dark themes and one for light themes.
- `--color-depth 24|256|16` overrides the detection.
- On a Windows console without virtual terminal support, the renderer uses depth 16 even if the flag requests a higher depth.

### 9.3 Light or dark

Ruling after the security audit (`reports/11-security-*.md`, user decision 2026-12-02): `sect` never queries the terminal. No OSC 11, no raw mode, no terminal input.

- A family name (`sect`, `solarized`, `gruvbox`, and the default) picks its light variant when `COLORFGBG` names a light background, else its dark variant.
- `--theme` and `SECT_THEME` name a variant directly (for example `SECT_THEME=sect-light` in the shell profile of a light terminal).
- A value of `COLORFGBG` that cannot be parsed means dark. A `SECT_THEME` value that is not valid UTF-8 or not a theme name gives one warning (control characters escaped) and the default.

## 10. Changes to the product spec

- Section 5, color: replace "Color never goes into a pipe" with the rules of section 2 here.
- Section 8: "Converted data contains no color" becomes "Converted data contains no color unless highlighting is on (highlighting spec 7.5)."

## 11. Performance and size

- Highlighting speed: at least 100 MB/s of printed output for each syntax (all lines printed, `--highlight always`, output to `/dev/null`).
- Context cost (user decision 2026-12-02, after two optimisation rounds; `reports/11-scanners-fixes.md`): a separate context pass cannot keep 80% of a `memchr`-speed search. The approved gate is the measured result: on the sparse gate inputs, a run with `--highlight always` (output to `/dev/null`) stays at or above 2 GB/s for every text syntax on the reference Mac and keeps at least 30% of the throughput of `--highlight never --color always`; JSON, JSON Lines, YAML, TOML and XML keep at least 75%. A later release can fuse the context markers into the search pass.
- Off: no change to the 0.1 gates.
- Start-up: no measurable added cost.
- Binary size: at most 600 KB more than 0.1.0 (2.9 MB).
- Every scanner is linear in time on hostile input (long lines, many quotes, deep nesting, a missing banner delimiter).
- JSON, JSON Lines, YAML and TOML store at most 1,024 container frames. Above that depth, they omit syntax styles until the excess containers close.
- A new JSON Lines record or a YAML document marker outside a quoted scalar can also end this fallback.
- Markdown stores at most 1,024 open list items. It omits deep list styles until a line returns to a known indentation or leaves the quote container.

## 12. Tests

- Golden files for each syntax under `tests/highlight/<syntax>/`: an input file and its expected output, in which the classes are shown as readable tags (`[comment]! text[/]`), not as escapes. The tag renderer uses the same spans as the escape renderer.
- Fixtures are synthetic: written by us, with documentation addresses (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24, 2001:db8::/32), example names, and no real secrets.
- The strip property of section 3 runs on all golden inputs and on random input.
- Detection tests: each family and variant from realistic samples; mixed and short inputs fall back to plain text.
- CLI tests for each flag and for the pipe rules of section 2.
- Linear-time tests as in product spec 9.1.
