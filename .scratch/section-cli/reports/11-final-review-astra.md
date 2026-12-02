# Final acceptance review of sect at ca1536f

**Verdict: reject. 2 blockers, 13 major defects, 10 minor defects.** YAML conversion silently drops nested data when it copies an alias. The binary archives also lack a required dependency notice. The release suite passed on macOS, but the same conformance runner failed 99 of 413 cases with Windows-style checkout line endings.

Commands below use the reviewed release binary. Run `export PATH="$PWD/target/release:/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"` from the checkout first. In tables, `\n` and `\r` denote LF and CR. Unqualified examples read stdin. The two workflow security findings use static inspection. No release or publication was run.

## Blockers

**B1. Copying a YAML anchor drops its nested collections.** `src/convert/yaml.rs:720` takes the recorded collection even when that collection has no anchor of its own. Its parent then receives no recorded child.

```sh
printf 'a: &a {inside: [1, 2], after: 3}\nb: *a\n' | sect -f yaml -o json '^b$'
```

Actual stdout is `{"b":{"after":3}}` and exit 0. Expected `{"b":{"inside":[1,2],"after":3}}` and exit 0. With `a: &a [[1, 2], 3]` the copy becomes `[3]`. Preserve the recorded child when attaching it to its parent.

**B2. Binary archives omit third-party redistribution notices.** The locked `encoding_rs 0.8.44` includes WHATWG data. Its `LICENSE-WHATWG` requires binary distributions to reproduce the copyright notice, conditions and disclaimer in accompanying materials. The release report lists the licence name. The packaged documentation omits the required text.

```sh
dist plan --output-format=json > /tmp/sect-plan.json
dist build --artifacts=lies
unzip -Z1 target/distrib/sect-cli-x86_64-pc-windows-msvc.zip
jq -r '.artifacts[] | select(.kind=="executable-zip") | [.name, ([.assets[].path]|join(" "))] | @tsv' /tmp/sect-plan.json
```

Actual ZIP contents were `LICENSE-APACHE CHANGELOG.md sect.exe README.md section.exe LICENSE-MIT`. Both licence files cover sect. The other four archive plans have the same documentation. Expected the applicable dependency notices, including the WHATWG BSD text, to accompany every binary distribution. Include them in the dist assets and check the installer packages. [Upstream notice](https://github.com/hsivonen/encoding_rs/blob/main/LICENSE-WHATWG)

## Major defects

**M1. Shift_JIS output can produce invalid YAML and JSON.** `src/convert/output.rs:55` checks whether the encoder accepts a character. The encoder also accepts U+00A5 and writes an ASCII backslash.

```sh
printf 'v: "¥"\n' | sect -f yaml -o yaml --output-encoding shift_jis v | od -An -tx1
printf 'v: "¥"\n' | sect -f yaml -o json --output-encoding shift_jis v | od -An -tx1
```

Actual bytes were `76 3a 20 22 5c 22 0a` and `7b 22 76 22 3a 22 5c 22 7d 0a`. Both converters exited 0. The emitted backslash escapes the closing quote. Expected `v: "\u00a5"` and `{"v":"\u00a5"}`, each followed by LF. U+203E also silently becomes an ASCII tilde. Escape characters that the destination cannot round-trip in quoted strings and keys.

**M2. One YAML conversion error suppresses later valid documents.** `src/convert/yaml.rs:637` keeps the first conversion failure across document boundaries.

```sh
printf 'a: yes\n---\nb: !!int nope\n---\nc: yes\n' | sect -f yaml -o json .
```

Actual stdout was `{"a":"yes"}\n`, stderr reported the bad tag at `3:4`, exit 2. Expected the same error and exit, with `{"c":"yes"}\n` following the first record on stdout. An independently malformed document containing `b: [@` in the same position correctly lets the third record through. Yield the conversion error for its own document and resume at the next document.

**M3. A selected mapping key bypasses core-tag validation.** `src/convert/yaml.rs:744` checks the typed key only when an alias needs its anchor.

```sh
printf '!!int abc: kept\n' | sect -f yaml -o json kept
```

Actual `{"abc":"kept"}\n`, exit 0. Expected empty stdout and exit 2 with a tag error at `1:1`. Section 7 requires a core tag to fit its content. Validate the selected key before converting it to text.

**M4. A custom tag on a collection preserves the collection type.** `src/convert/yaml.rs:675` drops the tag and builds an array or object. Section 7 says that dropping a non-core tag produces a string.

```sh
printf 'v: !local []\n' | sect -f yaml -o json v
```

Actual `{"v":[]}\n`, exit 0. Expected a string for `v`, for example `{"v":"[]"}\n`. The ruling specifies the string type and leaves the exact spelling for collections open.

**M5. Full YAML inversion exceeds the conversion memory limit.** The records fixture has 250,000,124 bytes. Measured release-child peak RSS on macOS with `os.wait4`, stdout sent to the null device.

```sh
python3 scripts/make-structured-inputs.py /tmp/sect-structured --only records.yaml
python3 - <<'PYRSS'
import os, subprocess
p = subprocess.Popen(["sect", "-o", "json", "-v", "zzneedle",
                      "/tmp/sect-structured/records.yaml"], stdout=subprocess.DEVNULL)
_, status, usage = os.wait4(p.pid, 0)
p.returncode = os.waitstatus_to_exitcode(status)
print(p.returncode, usage.ru_maxrss)
PYRSS
```

Actual 1,571,487,744 bytes, **6.29× input**. Section 8.4 sets a 3× target, 750,000,372 bytes for this file. The same fixture took 253,247,488 bytes for byte selection of `needle` and 253,362,176 bytes for JSON conversion of that small selection. The remaining excess is in retaining a dense output tree (`src/convert.rs:25`). The YAML stream also keeps finished trees in `docs` until the event pass returns (`src/convert/yaml.rs:659`). The RSS figures are from the same input and binary. The reproducer reports exit status and child RSS in bytes on macOS.

**M6. Structured file listing waits for EOF after a complete selected document.** `src/structured.rs:313` reads the whole input before listing it. This matters for an open pipe even when YAML has an explicit end marker.

```python
import select, subprocess
p = subprocess.Popen(["sect", "-f", "yaml", "-l", "Hit"],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE)
p.stdin.write(b"---\nv: Hit\n...\n")
p.stdin.flush()
print(bool(select.select([p.stdout], [], [], 1)[0]))
p.stdin.close()
print(p.stdout.read(), p.wait())
```

Actual `False`, then `b'(standard input)\n' 0`. Expected the label and exit 0 with stdin still open, per §7's non-strict `-l` ruling. The corresponding text probe delivered the label before EOF.

**M7. A filtered-out match hides a later parse error under `-l`.** `src/structured.rs:369` clears the error when the engine finds any member, before the line filters determine whether the file qualifies.

```sh
printf 'hit: 1\nbad: [@\n' | sect -f yaml -l -e hit --exclude hit
```

Actual empty stdout and stderr, exit 1. Expected empty stdout, a YAML error at `2:7`, exit 2. There was no qualifying selection where file listing could have stopped. The same issue occurred with `--include xyz` and on a JSON object with a selected first member and a malformed second member.

**M8. An include glob re-enables hidden and ignored files.** `src/walk.rs:98` supplies globs as ignore overrides. The §3 recursion exclusions and README do not grant an exception for a broad positive glob.

```sh
d=$(mktemp -d)
(cd "$d" && printf 'ignored.yml\n' > .gitignore && for f in a.yml .hidden.yml ignored.yml; do printf 'v: Hit\n' > "$f"; done && sect -r -l -g '*.yml' Hit)
```

Actual `.hidden.yml\na.yml\nignored.yml\n`, exit 0. Expected `a.yml\n`. Without the include glob, recursion respected both exclusions. The same difference occurred with explicit text and YAML formats.

**M9. A CRLF checkout breaks the Windows CI conformance gate.** `tests/conformance.rs:59` preserves the checkout line endings in expected output. Counts, file lists and converted documents use LF on every OS. No repository attributes pin the fixture bytes. The Windows runner installs Git with its usual line-ending default. [Runner installation script](https://github.com/actions/runner-images/blob/main/images/windows/scripts/build/Install-Git.ps1) · [Git for Windows defaults](https://gitforwindows.org/silent-or-unattended-installation.html)

```sh
d=$(mktemp -d)
mkdir -p "$d/tests/cases"
for f in tests/cases/*.case; do git -c core.autocrlf=true cat-file --filters "HEAD:$f" > "$d/$f"; done
env CARGO_MANIFEST_DIR="$d" CARGO_BIN_EXE_sect="$PWD/target/release/sect" rustc --edition 2024 --test tests/conformance.rs -o "$d/cases"
"$d/cases"
```

Actual `99 of 413 cases failed`. In `convert_pairs::json to json`, expected fixture bytes end in `7d 0d 0a`, actual JSON ends in `7d 0a`, exit 0. Expected all 413 fixture comparisons to pass on the Windows checkout. Pin the case files' checkout bytes with `.gitattributes`. This was a real run of the conformance test with Git-filtered bytes on macOS. A hosted Windows run was unavailable.

**M10. Scoop points inside a directory absent from the Windows ZIP.** `packaging/scoop/sect.json:10` and the autoupdate stanza both set `extract_dir`.

```sh
dist build --artifacts=lies
jq -r '.architecture["64bit"].extract_dir' packaging/scoop/sect.json
unzip -Z1 target/distrib/sect-cli-x86_64-pc-windows-msvc.zip
```

Actual directory setting `sect-cli-x86_64-pc-windows-msvc`. The generated ZIP has `sect.exe` and `section.exe` at its root. Expected Scoop to install both root entries. Remove both `extract_dir` settings. Replacing the version, URL and hash alone cannot fix this.

**M11. Release planning and build jobs inherit repository write access.** Run `rg -n 'permissions:|contents.*write|pull_request:|GH_TOKEN:' .github/workflows/release.yml`. Actual workflow-wide `contents: write` at line 18, a pull-request trigger at line 42, and the token available to the plan and build jobs. The PR plan only needs read access. Fork tokens normally get downgraded by GitHub. Same-repository PRs lack that protection. Expected read access by default and write access scoped to tagged-release jobs that create or upload the release. Split tag hosting from PR planning if necessary. Normal CI already uses `contents: read`. [GitHub workflow permissions](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax)

**M12. Release tags are interpolated into shell source.** Run `rg -n 'run:|github.ref_name|needs.plan.outputs.tag' .github/workflows/release.yml`. The generated plan command at line 80 substitutes `github.ref_name` into `run` before the shell parses the command. Lines 145, 198, 248 and 279 also embed the tag or derived flag directly. The trigger accepts more tag spellings than Cargo SemVer. Expected to pass the tag through an environment variable, validate the supported tag syntax and quote the variable at each invocation. This is a static finding from the generated workflow. No tag was pushed or executed. [GitHub guidance on script interpolation](https://docs.github.com/en/actions/concepts/security/script-injections)

**M13. An alias key in an omitted entry forces conversion of its unused anchor.** `src/convert/yaml.rs:226` marks every key alias as needed, including a key whose whole pair was pruned.

```sh
python3 -c 'print("base: &a "+"["*130+"x"+"]"*130+"\n? *a\n: unused\nwanted: yes")' | sect -f yaml -o json '^wanted$'
```

Actual empty stdout and `document is nested too deeply for output conversion`, exit 2. Expected `{"wanted":"yes"}\n`, exit 0. Byte selection prints `wanted: yes`. Removing only the unused alias pair makes conversion succeed with the same deeply nested anchor still in the input. Section 8.4 limits depth checking to retained output.

## Minor defects

| ID | Reproducer and location | Actual | Expected |
|---|---|---|---|
| m1 | `printf 'a: 1\rzzz: !!int nope\r' \| sect -f yaml -o json .` (`src/structured.rs:585`) | Empty stdout, tag error at `1:11`, exit 2. | `2:6` for the tag. YAML recognizes lone CR as a line break. The syntax-error path at line 620 also counts only LF. |
| m2 | `python3 -c 'print("k: "+"["*130+"x"+"]"*130)' \| sect -f yaml -o json x` (`src/convert/yaml.rs:465`) | `sect: (standard input): document is nested too deeply for output conversion`, exit 2. | Same refusal with the source line and column of the depth limit, as §7 requires for engine-accepted YAML. |
| m3 | `cargo package --offline --no-verify`, extract the resulting crate, then run `cargo test --lib --no-run --offline` in the extracted directory (`src/convert/yaml.rs:1222`). | `couldn't read src/convert/../../tests/data/yaml-test-suite.txt: No such file or directory`. Both packaged production binaries build. | Packaged library tests compile. Move the corpus-dependent test into repository-only integration tests or otherwise remove the dangling reference while keeping the corpus out of the crate. |
| m4 | `rg -n -e 'runs-on:' -e 'cargo fmt' .github/workflows/ci.yml` (line 17). | Format runs only on `ubuntu-latest`. | Issue 10 requests fmt, build, tests and clippy on all three platforms. Put fmt in the three-OS matrix or revise that requirement. |
| m5 | `printf '%s\n' '---' 'a: yes' > sample.cfg` then `sect -o json a sample.cfg` (`README.md:413`). | `{"a":"yes"}`, exit 0. The README describes sniffing stdin and extensionless files only. | Document sniffing unrecognized extensions and the explicit text-extension exceptions. Include YAML byte-mode fallback and the evidence required after each document marker. |
| m6 | `printf '{"x":@}\n' > bad.json` then `sect zzz bad.json` (`README.md:415`). | Empty stdout and stderr, exit 1. Adding `--strict` reports `bad.json:1:6: invalid JSON`, exit 2. | Qualify the claim that syntax errors always surface for named formats and extensions. A prefilter skip can avoid parsing, and non-strict listing can stop after a selection. |
| m7 | `printf '[hit]\n{hit}\n' \| sect -f text --cisco '_hit_'` (`README.md:110`). | Only `{hit}\n`. The tour calls the delimiters “brackets.” | Name braces and parentheses explicitly. Square brackets do not delimit a Cisco word. The option table already lists the right characters. |
| m8 | `printf '\377\376h\000i\000t\000\n\000\001' \| sect -f text --encoding utf-16le hit` (`README.md:421`). | `hit\n`, then `incomplete UTF-16 code unit at end of input`, exit 2. | Document the trailing incomplete UTF-16 unit exception to the replacement-character rule. |
| m9 | `printf 'parent\n child\n' \| sect child` (`README.md:3`). | Only ` child\n`, exit 0. | Describe the default as the matching line and its following descendants. “Enclosing block” implies the parent, which requires `-p`. |
| m10 | `printf 'a: 1\n---\nb: 2\n' \| sect -f yaml -o json --pretty .` (`README.md:393`, `src/cli.rs:156`). | `{"a":1}\n{"b":2}\n`, even with explicit `--pretty`. | Explain that `--pretty` indents a single document and that streams always use compact JSON. The observed output follows §8.1. |

## Retest of the two YAML reviews

Astra rows below follow the defect table in `09y-review-astra.md`. Fable IDs refer to `09y-review-fable.md`. Each result is from the release binary unless the item concerns test code.

| Previous finding | Status | Release observation |
|---|---|---|
| Astra blocker, Fable B2, valid L24T/01 and WZ62 | Fixed | L24T/01 emitted `{"foo":"x\n "}`. WZ62 emitted `{"foo":"","":"bar"}` under both strict selection and inversion. Both exited 0. |
| Fable B1, block scalar at EOF | Fixed | All six literal/folded and chomping combinations gave `{"k":"ab"}`. The sequence item gave `["ab"]`. No abort. |
| Astra major, second parser and NEL / Fable m1 | Fixed | 4MUZ/00 emitted `{"foo":"bar"}`. An actual U+0085 between `a` and `b` matched and survived JSON conversion byte-for-byte. The full suite results follow the table. |
| Astra major, anchor rebinding | Fixed | `a: &x [ &x inner ]` followed by `b: *x` emitted `{"b":"inner"}`. B1 of this review concerns nested collection contents and reproduces with a single unshadowed anchor. |
| Astra major, selection inside a collection key | Fixed | Both `^a$` and `val` on `? [a, b]\n: val` produced empty stdout and the collection-key error at `1:3`, exit 2. |
| Astra major, partial malformed document / Fable M6, explicit input | Fixed | Both `ok: yes\nbad: [@` and `a: 1\nb: [\n` produced empty stdout and a located syntax error. |
| Fable M6, former sniff of x.txt | Changed by a ruling | `.txt` now forces text. With `-o` it reports the structured-input diagnostic naming `-f FMT`. On the extensionless counterpart the parser reports `4:1: invalid YAML`. |
| Astra major, second TOML document | Fixed | Within a YAML stream and across two YAML operands, the first TOML document remains on stdout, then exit 2 names `-o json` and `-o yaml`. |
| Astra major, multi-file headers | Fixed | JSON emitted two clean records. YAML emitted a commented filename and `---` for each one. An uppercase `.YAML` operand worked. |
| Astra major and Fable m2, exponent | Fixed | Both `f: 1e3` and `m: 1e3` emitted `1.0e+3` as the YAML value. |
| Astra major, 100,000 omitted items | Fixed | For the original 800,020-byte fixture, RSS was 3,997,696 bytes without conversion and 4,063,232 with `-o json wanted`. The selected document was `{"wanted":true}`. |
| Fable M3, large sparse selection and full inversion | Fixed for sparse selection. Not fixed for inversion | The original 250 MB fixture used 1.01× input for `-o json needle` and 6.29× for `-o json -v zzneedle`. See M5. |
| Astra minor, bad sniff with conversion | Fixed | Extensionless `---\na: yes\nbad: [@` returned the YAML diagnostic at `3:7`, exit 2. |
| Astra minor, framing with one surviving document | Fixed | On `foo: x\n---\nbar: y`, YAML emitted `---\nfoo: x\n`, while pretty JSON emitted exactly `{"foo":"x"}\n`. |
| Astra minor, doubled quote and leading dash in sniffed keys | Fixed | The two stdin probes emitted `{"don't":"yes"}` and `{"-foo":"val"}`. |
| Astra minor, content on a marker line | Fixed | `--- {\na: v\n}` with `-o json '^a$'` gave the expected structured-input diagnostic and exit 2. |
| Fable M1 and m6, final LF | Changed by a ruling | A block scalar ending at its last content byte has no implicit LF. The ordinary, literal and forced-no-prefilter probes all printed `0\n` and exited 1 for the pattern `a\n`, including a folded sequence item. |
| Fable M2, Markdown front matter | Changed by a ruling | `Heading post.md` emitted just `# Heading\n`. The paragraph matched one line. `-c '^#'` printed 1. |
| Fable M4, tagged and anchored root scalars | Fixed | Three output records, `"d e"`, `"foo"`, `"plain"`, in order. |
| Fable M5, colon in anchor | Fixed | Y2GN emitted `{"key":"value"}`. |
| Fable M7, one-line YAML item padding | Changed by a ruling | The original Ansible file emitted `5:  name: Include cloud provisioning playbook` and `6:  import_playbook: cloud.yml`. The CRLF containerPort reproducer also retained its indentation and CRLF. |
| Fable m3, negative zero and invalid tags | Fixed | `{"o":-0}` preserves the sign. `!!int abc` and `!!bool yes` in scalar values each gave an empty document output and a located tag error. See M3 for the distinct key case. |
| Fable m4, trailing blank after dash | Changed by a ruling | Inversion emitted `ports:\n-\n  name: dns\n`. The dash line ends immediately. |
| Fable m5, regression coverage | Fixed for EOF generation and corpus conversion. Not fixed for a YAML RSS gate | Both generators truncate final line endings. The conversion tests execute the YAML corpus. I found no automated YAML conversion RSS assertion. The manual failing memory case is M5. |

I replayed both strict JSON conversion modes on all 402 vendored inputs. All 94 labelled invalid inputs exited 2 in each mode. Among 308 valid fixtures, ordinary `.*` produced 278 successes, 15 empty selections and 15 collection-key errors. Inversion with `zz` produced 280 successes, 13 empty selections and the same 15 collection-key errors. No process aborted. The 500-case seed-920 differential printed `500 differential passed`. Both prior alias-expansion stress fixtures produced located size errors with empty stdout.

For the new YAML writer I converted 500 generated JSON values in one array, including nested mappings and sequences, ambiguous strings, non-ASCII and 1,024/1,025-character keys. PyYAML 6.0.3 loaded the emitted UTF-8 YAML back to the original values. A second pass through sect also recovered all 500. The Shift_JIS failure in M1 requires a legacy output encoding.

## Release checks

- `cargo build --release` built both entry points. `cargo test --release -- --test-threads=4` passed **315**, with **6 ignored**. This includes all 15 marked README tour examples, compared byte-for-byte, and the 413 normal-checkout conformance cases. `cargo fmt --all -- --check` and native clippy with warnings denied passed.
- The package declares crate `sect-cli`, library `sect_cli`, both binaries, edition 2024, the repository, readme, keywords, categories and dual licence. `cargo +1.88.0 check --locked --all-targets --offline` passed. Locked `ignore` and `encoding_rs` each declare 1.88 as their minimum. `CHANGELOG.md` has the requested unreleased 0.1.0 entry. Both project licence files name Valeriy Simonov, 2026. The vendored YAML corpus has its MIT notice. The dependency list in the issue 10 report predates removal of `libyaml-safer`.
- `cargo package --list` and `cargo package --offline --no-verify` produced a 44-file crate containing the lockfile, both licence texts, README, changelog, manifests, sources for both binaries and `src/encoding/labels.txt`. The extracted crate built both binaries offline. Only its library test build failed, as described in m3. At publication, remove `publish = false` (or explicitly allow crates.io), then run `cargo publish --dry-run --allow-dirty` with that change before publishing. The manifest in this checkout retains the requested publication guard.
- `dist generate --check` and `dist plan` passed with dist 0.34.0. All five archive plans include both executable names. The generated mock ZIP verified the actual Windows entry paths. The PowerShell installer lists both executables. The generated Homebrew formula installs both on Intel and ARM macOS and Linux. The shell installer, PowerShell installer, formula and per-archive checksums were all present. The mock archives verify layout, not native execution.
- The plan assigned ARM macOS to `macos-15`, Intel macOS to `macos-15-intel`, ARM/x86 Linux musl to the matching Ubuntu 22.04 ARM/x86 runners with `musl-tools`, and x86 Windows MSVC to `windows-2022`. GitHub lists all five labels. The Ubuntu 22.04 labels are scheduled for retirement in April 2027. The three non-macOS targets passed local `cargo check --locked --target TARGET --all-targets`. Windows-target clippy also passed. Hosted jobs, platform installers and a live release were outside the local verification. [GitHub runner inventory](https://github.com/actions/runner-images/blob/main/README.md) · [Ubuntu retirement schedule](https://github.com/actions/runner-images/issues/14254)

## Section 3 option checks

I ran the following hand-written probes against the release program. The two main fixtures were five lines each. References to line numbers in the table refer to these fixtures.

```sh
printf 'root\n group\n  Hit.a\n  skip\nend\n' > sample.txt
printf 'root:\n group:\n  name: Hit.a\n  skip: no\nend: yes\n' > sample.yaml
```

| Option or interaction | Text observation | Structured observation |
|---|---|---|
| Positional pattern, stdin, `-`, `-e/--regexp` | `Hit` selected line 3 from stdin or a file. Repeated `-e Hit --regexp end` selected 3 and 5. With `--regexp` or `--include`, the positional file opened. Missing pattern gave 2. | Same line numbers, operands and exits on YAML. A non-UTF-8 pattern gave usage error 2 in both modes. |
| `-i/--ignore-case`, `-F/--fixed-strings`, `--cisco` | Lowercase `hit` under `-i` and literal `Hit.a` under `-F` selected 3. Cisco `_Hit.a_` selected 3. Braces delimited a word, square brackets did not, and `\_` matched a literal underscore. | Same on YAML scalar values. I also used the options with line filters in each mode. `-F --cisco` gave 2 in both. |
| `-p/--parent[=N]`, `-t/--top` | `-p Hit` selected 2–4. `-pp`, `-p2`, `--parent=2`, `--parent=255` and `-p --top` selected 1–4. In `-p 2 FILE`, 2 was a pattern, exit 1. | The corresponding YAML group or root member occupied the same lines. The separate `2` was also a pattern here. |
| `-v/--invert`, `-c/--count` | Inversion removed 3. `-c -e Hit --exclude Hit` printed 1. Inverted count with `--include skip` printed 1. | Same on YAML. With only `--include skip`, `-pv` still returned line 4 on both inputs. |
| `--begin`, `--until` | Beginning at group yielded 2–5. Ending at group yielded 1–2. Repeating both used their last values. When both patterns were `MARK`, the second marker ended the range. | Explicit YAML rejected each range flag with exit 2. Auto with a range treated a YAML-looking file as text. |
| `--include`, `--exclude` | `--include Hit --include skip --exclude skip` returned 3. | Same on YAML. Strict line-filter-only mode caught malformed YAML. See M7 for listing with filters. |
| `-n/--line-number` | `-n -p Hit` emitted `2-`, `3:`, `4-` with the original content. | Same prefixes, including indentation after the number. |
| `--tab-width` | After a three-space header, a tab-indented child was excluded at width 2 and included at 4 and 8. Widths 1 and 255 were accepted, 0 and 256 rejected. | Valid widths left member selection unchanged. Both out-of-range values gave exit 2. |
| `--line-buffered` | A `Hit\n` line reached the pipe reader with stdin still open. | Explicit JSON Lines emitted the selected member before EOF. A finite YAML input produced line 3. See M6 for non-strict whole-document listing. |
| `-f/--format` | Explicit text and auto selected the text fixture correctly. | Explicit `json`, `jsonl`, `yaml`, `toml` and `xml` selected the source member from a small document of each format. Auto used the YAML extension. See m5 and m6 for the detection documentation. |
| `-k/--key`, `-V/--value`, `--strict` | Separately, all three preserved the text result. `-k -V` gave 2. | On YAML, `-k Hit` gave 1, `-V Hit` and `-k name` selected line 3, and `-k -V` gave 2. Strict mode diagnosed malformed input without a literal hit. |
| `-o/--output`, `--pretty`, `--compact` | Explicit text with each output format gave 2. Pretty without JSON output gave 2. | `-o json Hit` gave `{"root":{"group":{"name":"Hit.a"}}}`. YAML used two-space nesting, TOML used `[root]` and `[root.group]`. Last formatting flag won on a single JSON output. With `-o json`, counting still printed 1 and listing printed the filename. Stream exception in m10. |
| `-r/--recursive`, `-g/--glob` | A no-operand recursive walk listed eligible files in order, skipped hidden, ignored and NUL-containing files. Repeated globs included the chosen extension and excluded `skip.*`. Positive glob exception in M8. | Repeated on YAML with the same result and exception. |
| `-l/--files-with-matches`, `--no-filename` | Two matching files yielded their names, one per line. Normal output had two headers with one blank line between files. `--no-filename` removed the headers and the prefixes of both counts. | Same outputs for YAML, plus the listing defects M6 and M7. Converted JSON and YAML framing was checked separately in the regression table. |
| `--color` and `NO_COLOR` | Piped auto/never produced no ANSI bytes. Always colored just `Hit` in `Hit.a` bold red. Explicit always overrode `NO_COLOR=1`. | Piped auto/never also stayed plain. Always colored the entire matching scalar `Hit.a`, following the source-token hit definition in `src/format.rs:46`. The README and help could clarify that `NO_COLOR` controls the default. [NO_COLOR precedence](https://no-color.org/) |
| `--encoding`, `--output-encoding` | Cyrillic matched in Windows-1251 and unmarked UTF-16LE. `same` preserved those encodings and BOM absence. Named UTF-16BE output began with `fe ff`. `list` succeeded and an unknown label gave 2 and listed the encodings. | The same tests succeeded on YAML, with the original indentation and key intact. See M1 for converted output in Shift_JIS and m8 for truncated UTF-16. |
| `-h/--help`, `--version` | Help listed the section 3 options, both usage forms and the additional structured flags. Version printed `sect 0.1.0\n`. Both value-bearing long forms gave 2. | Supplying an explicit YAML format gave the same help/version handling. The second binary also reported `sect 0.1.0`. |
