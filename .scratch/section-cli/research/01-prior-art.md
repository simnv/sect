# Prior art for `section` CLI

Date of research: 2026-12-01. Marks: **[V]** = verified (I opened the source or ran the API/tool). **[U]** = unverified (from search snippet, memory, or a page that did not state it).

## 1. Direct answer

A tool with the same name and the same core function already exists: `auerswal/section` (Go). Its binary is `section`. It is a deliberate port of Cisco `| section`. A new tool must not be a plain "indent-block grep". See the verdict at the end.

## 2. Tools found

### 2a. Cisco-`section` equivalents and indent-aware grep

| Name | URL | Lang | Last release / push | Stars / downloads | What it does | Gap vs planned tool |
|---|---|---|---|---|---|---|
| **section** (Auerswal) | https://github.com/auerswal/section , https://www.unix-ag.uni-kl.de/~auerswal/section/ | Go (also AWK, Perl, Python ports) | v0.10.0; pushed 2026-11-05 **[V]** | 1 star **[V]**; no registry package found | Direct Cisco `section` clone. Prints matching line + indented children. Flags: `--top-level`, `--enclosing`, `--headers`, `--omit`, `--begin`, `--ignore-blank`, `-i`, `--yaml-seq-indent`. Maps IOS/NX-OS/EOS/Junos-style modifiers. GPL-3.0 **[V]** | No format detection. No JSON/YAML structure mode (YAML only via indentation hack). No speed focus (page does not discuss performance). Not packaged (tarball + `make`). GPL-3 limits reuse. Almost unknown (1 star) |
| awk gist "cisco-section.awk" (RavuAlHemio) | https://gist.github.com/RavuAlHemio/e219d84e23a20a426d75b11c131806aa | awk | 2021-04-06 **[V]** | gist | Awk one-liner: print flag set on match, cleared at next non-indented line | Top-level only, no nesting depth, no flags |
| awk gist "extract" (kousu) | https://gist.github.com/kousu/d6a945cfc6ffa9f93e82a630098acc90 | gawk | n/a **[U]** | gist | Extract block under a header by comparing indent levels | Script, not a tool; regex injection note by author |
| **ogrep-rs** (kriomant) | https://github.com/kriomant/ogrep-rs | Rust | pushed 2022-01-29 **[V]** | 36 stars **[V]**; crates.io crate `ogrep` v0.4.0, 6,458 downloads, updated 2019-09 **[V]** | "Outline grep": prints the **parents** (lower-indent lines above) of a match, not the children. Default is fixed text; `-e` for regex; git-grep integration; C preprocessor handling **[V]** | Opposite direction (parents, not children). Stale. No structured formats |
| outline-grep (mbrubeck) | https://github.com/mbrubeck/outline-grep | Haskell | pushed 2022-03-15 **[V]** | 25 stars **[V]** | Original outline grep (2010 blog post). Same parent-context idea | Same as ogrep-rs. Haskell, stale |
| ogrep (kriomant, Python) | https://github.com/kriomant/ogrep | Python | 2018-03-12 **[V]** | 6 stars **[V]** | Python version of the same | Stale |
| **ciscoconfparse** (original, archived) | https://github.com/mpenning/ciscoconfparse | Python | 1.9.52, 2024-11-22; repo archived **[V]** | 845 stars **[V]** | Library. Parent/child queries: `find_objects`, `find_children`, `find_parents_w_child` | Python library, not a stdin filter. Needs a script. Slow startup. Archived |
| **ciscoconfparse2** | https://github.com/mpenning/ciscoconfparse2 | Python | 0.9.18, 2026-05-17 **[V]** | 119 stars **[V]** | Successor. Cisco/Arista/Juniper/Palo Alto/F5 parse, audit, modify. Ships a CLI? **[U]** | Library-first. Network configs only. No JSON/YAML |
| **hier_config** | https://github.com/netdevops/hier_config | Rust (v4.0.0, 2026-11-25; older versions Python) **[V]** | 2026-11-25 **[V]** | 159 stars **[V]** | Hierarchical config diff/remediation between running and intended config | Different goal (diff/remediate), not a filter |
| **netutils** | https://github.com/networktocode/netutils | Python | 1.19.3, 2026-11-30 **[V]** | 258 stars **[V]** | Network helper library; includes config parsers/compliance helpers | Library. Not a CLI filter |
| Batfish | https://github.com/batfish/batfish | Java | pushed 2026-12-01 **[V]** | 1,546 stars **[V]** | Full network-config analysis and modelling | Heavy (JVM). Different purpose |
| netcfg-grep | https://github.com/jeremyschulman/netcfg-grep | Python | 2020-10-09 **[V]** | 8 stars **[V]** | YAML-driven wrapper over ciscoconfparse. `include-block` | Stale, small |
| netcop | https://github.com/andriyanov/netcop | Python | 1.1.0 (2023-08), pushed 2026-05 **[V]** | 9 stars **[V]** | Parses hierarchical text configs by indentation | Library |
| `grep -A N` / `-C` | man7 grep(1) | C | n/a | n/a | Fixed number of lines after match | Wrong block size: over- or under-prints **[V]** (confirmed in Cisco Community answer) |
| ripgrep | https://github.com/BurntSushi/ripgrep | Rust | 16.0.0, 2026-11-22 **[V]** | 70,614 stars; 1.7M crates.io downloads **[V]** | `rg -U` multiline regex can print a block if you write the regex. Maintainer declined an indent/bracket-aware mode (issue #1382, closed 2019-09-18, "more like a specialized tool ... build using ripgrep's libraries") **[V]** | No block-by-indent mode. Good reuse base: `grep-*` crates |
| ugrep | https://github.com/Genivia/ugrep | C++ | v7.8.5, 2026-09-15 **[V]** | 3,343 stars **[V]** | Fast grep, many context options, fuzzy match | No indent-block mode **[U]** (not checked in docs) |
| ast-grep | https://github.com/ast-grep/ast-grep | Rust | 0.51.3, 2026-11-16 **[V]** | 16,804 stars **[V]** | Tree-sitter AST search for source code; prints whole matching node | Needs language grammar + pattern, not a regex line filter |
| comby | https://github.com/comby-tools/comby | OCaml | 1.8.1, 2022-06-28 **[V]** | 2,695 stars **[V]** | Structural search/replace with balanced delimiters | Stale. Pattern language, not regex-on-line |
| pcregrep | PCRE project | C | n/a | n/a | Multiline `-M` | Same as `rg -U`: you write the block regex yourself **[U]** |
| sgrep | (structured grep, region algebra) | C | n/a | n/a | Region-algebra query language | Old, obscure, not checked **[U]** |
| Arista EOS / Junos / FRR vtysh | vendor docs | n/a | n/a | n/a | Device-side filters: EOS `section`, Junos `| match`/`| display set`, vtysh `show run` per-block | Only on device. Auerswal's page maps EOS `section` to `--top-level` **[V]** (from his page) |

### 2b. Structure-aware selectors (JSON, YAML, TOML, HTML, ...)

Test I ran: `jq '.a'` on `{"a":   {"x":1,\n   "y":[1,2]},"b":2}` returned a pretty-printed, re-serialized object. Original spacing and the line break were lost **[V]**. No `jq` mode keeps source bytes.

| Name | URL | Lang | Last release | Stars | Print a matched subtree in ORIGINAL formatting? | Match by regex on keys/values without a known path? |
|---|---|---|---|---|---|---|
| jq | https://github.com/jqlang/jq | C | jq-1.8.2, 2026-06-20 **[V]** | 36,513 **[V]** | No. Re-serializes **[V]** (tested) | Yes, but you write a filter: `.. \| select(type=="object") \| with_entries(select(.key\|test("re")))` **[U]** |
| yq (mikefarah) | https://github.com/mikefarah/yq | Go | v4.54.3, 2026-11-09 **[V]** | 16,412 **[V]** | Partly. README: "attempts to preserve comment positions and whitespace as much as possible, but it does not handle all scenarios" **[V]**. It is a re-serializer, so not byte-exact | Via jq-like expressions (`.. \| select(...)`, `test()`) **[U]**. README does not mention regex **[V]** |
| yq (kislyuk) | https://github.com/kislyuk/yq | Python | pushed 2026-10-11 **[V]** | 3,009 **[V]** | No. Wraps jq, so re-serializes **[U]** | Same as jq |
| xq / tomlq | part of kislyuk/yq | Python | same | same | No **[U]** | Same as jq |
| dasel | https://github.com/TomWright/dasel | Go | v3.11.2, 2026-06-27 **[V]** | 8,156 **[V]** | README says nothing on preserving formatting/comments **[V]**. Read-write model, so likely re-serializes **[U]** | Selector syntax (`..bar`, `search(bar == "baz")`). README does not mention regex **[V]**. Formats: JSON, YAML, TOML, XML, CSV, HCL, INI, KDL **[V]** |
| gron | https://github.com/tomnomnom/gron | Go | v0.7.1, 2022-04-13 **[V]** | 14,540 **[V]** | No. Flattens to `json.a.b = 1` lines; `--ungron` rebuilds JSON | Yes, by piping to grep. Output is paths, not the block. Idle since 2022 |
| fx | https://github.com/antonmedv/fx | Go | 40.0.2, 2026-11-20 **[V]** | 20,726 **[V]** | No. JS-expression processor / viewer, re-serializes **[U]** | You write JS |
| jless | https://github.com/PaulJuliusMartinez/jless | Rust | v0.9.0, 2023-07-17 **[V]** | 5,531 **[V]** | Viewer only. No filter output | Interactive search `/regex` over keys and values **[U]** |
| jc | https://github.com/kellyjonbrazil/jc | Python | v1.26.3, 2026-11-29 **[V]** | 8,711 **[V]** | No. Converts command output to JSON | Not a selector. Feeds jq |
| htmlq | https://github.com/mgdm/htmlq | Rust | 0.4.0, 2022-01-03 **[V]** | 7,591 **[V]** | Close. Prints the matched HTML element (CSS selector) | CSS selector, not regex. Idle since 2022 |
| yamlpath | PyPI `yamlpath` | Python | n/a | n/a | Preserves comments (ruamel) on edit **[U]** | Path language. Not checked |
| qq, faq | not examined | | | | | **[U]** not examined |
| JSONPath tools | various | | | | Re-serialize **[U]** | Path language, filter expressions |

Summary of the structured group: no popular tool prints a matched node as the **original source bytes**. None does "regex on a key, print the whole subtree as written, auto-detect format" with a single argument. All need a path or a filter language **[V for jq; U for others]**.

## 3. Name collisions for `section`

| Registry | Result |
|---|---|
| crates.io | Free. API: "crate `section` does not exist" **[V]**. Crate `ogrep` exists (different name) |
| npm | **Taken.** `section` 0.4.2, "static site generator for Node.js built on Grunt", published 2013-08, last modified 2022-06. It declares `bin: section` **[V]**. Collides if you ever ship an npm wrapper; global `npm i -g section` would clash |
| PyPI | **Taken.** `section` 2.0, summary "hottopic knowledge section", uploaded 2019-12-30, no console script **[V]** |
| Homebrew core formula / cask | Free. No formula or cask named `section`; only `swift-section` contains the word **[V]** |
| Debian | Free. Sources API exact match: none **[V]**. `libdata-section-perl` and similar do not use the name |
| Ubuntu | Not confirmed (packages.ubuntu.com query did not return usable output) **[U]**. Ubuntu mostly mirrors Debian names |
| Fedora | Not confirmed (mdapi returned 400) **[U]** |
| Arch repos | Free. `archlinux.org` search: 0 results **[V]** |
| AUR | Free. No package named `section` (8 partial matches, e.g. `bisection`, `mkdocs-section-index`) **[V]** |
| Scoop (main, extras) | Free. `bucket/section.json` returns 404 in both **[V]** |
| Chocolatey | Free. OData query `Id eq 'section'` returned 0 entries **[V]** |
| winget | Not confirmed. Manifests are keyed by publisher, so I could not query by name **[U]** |
| Local macOS `command -v section` | Not found **[V]**. |
| Shell built-ins / system commands | None known on Linux, macOS, Windows **[U]** (macOS check only). "section" is not a POSIX utility, not a bash/zsh/PowerShell builtin to my knowledge **[U]** |
| Same-purpose GitHub project | `auerswal/section`, binary `section` **[V]**. Not in any registry. Users who install it by hand would collide on `PATH` |

Practical consequence: `section` is free on crates.io and the main OS packagers. The only name risk is Auerswal's tool (same binary name, same function) and an npm global of an old static-site tool.

## 4. Demand evidence

Honest summary: demand is real but small and scattered. I found **no** Stack Overflow, Server Fault, Reddit or Hacker News thread asking for "cisco section on Linux". The Stack Exchange API searches I ran (4 queries) returned no relevant question. Reddit was not searchable with my tools.

| Evidence | Link | Age / size |
|---|---|---|
| Auerswal wrote the Linux `section` tool because IOS has it; page maps Cisco, NX-OS, EOS, Huawei, FRR modifiers | https://www.unix-ag.uni-kl.de/~auerswal/section/ | v0.10.0; repo pushed Nov 2026; 1 star **[V]** |
| Cisco Community: "grep particular section in ASR" (answer: `egrep -A N`) | https://community.cisco.com/t5/routing/grep-particular-section-in-asr/td-p/3333249 | Date and votes not read **[U]** |
| Cisco Community: "egrep alternative for `section` on ASR 9000" | https://community.cisco.com/t5/xr-os-and-platforms/egrep-alternative-for-quot-section-quot-on-asr-9000/td-p/2321449 | Date and votes not read **[U]** |
| Cisco Community: "How many sections in running-config command" | https://community.cisco.com/t5/switching/how-many-sections-in-running-config-command/td-p/5211530 | Recent (2025 id range) **[U]** |
| Cisco Community: "how to show what I need to see from show running-config" | https://community.cisco.com/t5/network-management/how-to-show-what-i-need-to-see-from-show-running-config/td-p/4012270 | ~2020 **[U]** |
| awk gist cloning Cisco `section` | https://gist.github.com/RavuAlHemio/e219d84e23a20a426d75b11c131806aa | Created 2021-04-06 **[V]** |
| Blog: print all indented lines following a non-indented matching line (shell + Perl) | https://tk-sls.de/wp/6389 | Date not read **[U]** |
| ripgrep feature request for indent/bracket-aware grep | https://github.com/BurntSushi/ripgrep/issues/1382 | Opened 2019-09-18, closed same day as "specialized tool"; 1 thumbs-up, 2 comments; one more comment 2025-07-12 **[V]** |
| "Weekend hack: outline grep" on Hacker News | https://news.ycombinator.com/item?id=1049503 (blog: http://limpet.net/mbrubeck/2010/01/12/outline-grep.html) | 2010-01, 1 point, no comments **[V]** |
| Python libraries for the same job: ciscoconfparse (845 stars), netcop, shconfparser | see table 2a | Indirect demand **[V]** |

Reading: people who need it are mostly network engineers. They solve it with a Python library (ciscoconfparse), `grep -A`, or a private awk script. That the problem has been solved at least 5 times (awk gist, Auerswal in 4 languages, ogrep x3, ciscoconfparse, netcop) shows need. Star counts (1 to 36 for the CLI tools) show that none reached users.

## 5. Verdict

1. **Do not build "just `section`".** `auerswal/section` already does the Cisco semantics, with more flags than a v1 would have. It is GPL-3, unpackaged and almost unknown (1 star), so the gap is distribution and polish, not function.
2. **Building is justified only if** the unique value is the combination nobody has: one fast, single static binary with (a) Cisco-style indent blocks with `--top-level`, `--enclosing`, `--omit`, (b) auto-detect of format, (c) **source-preserving** output for JSON/YAML/TOML (print the original bytes of the matched node, with comments), and (d) regex on keys and values with no query path.
3. (c) and (d) are the real gap. jq, yq, dasel, gron and fx re-serialize or need a path/filter language **[V for jq, U for others]**. No tool found does byte-exact subtree output by regex.
4. "Speed" alone is a weak differentiator. Auerswal's tool is Go and the awk versions are already fast enough for config files. Speed matters only for large JSON/log files, so benchmark before you claim it.
5. Name: `section` is free on crates.io, Homebrew, Debian, Arch, AUR, Scoop, Chocolatey **[V]**. Ubuntu, Fedora and winget not confirmed. Expect a `PATH` clash with Auerswal's binary and an npm clash. Consider contacting the author or crediting the prior art, and use a MIT/Apache licence to stay clear of his GPL code.
6. Reuse: the ripgrep maintainer said a specialized indent tool should be built on ripgrep's `grep-*` libraries **[V]**.
7. Risk: the market is small (network engineers, ~1 to 36 stars for peers). Treat this as a niche tool, not a replacement for jq.

## 6. Not done / limits

No Reddit or Server Fault search succeeded. Cisco Community thread dates and vote counts were not opened. Ubuntu, Fedora, winget not queried successfully. ugrep, pcregrep, sgrep, qq, faq, yamlpath docs not opened. Behaviour of yq, dasel, fx on subtree output was taken from READMEs (which are silent) and memory, not run locally; only `jq` was run.
