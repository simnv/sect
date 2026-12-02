# Security review of sect 0.1.0

## Summary

**Fix before next release.** The YAML converter’s 64 MiB alias budget misses allocations, and the published Windows installer extracts an archive without checking its digest. Both affect ordinary product entry points. The downloaded archives matched the published hashes. The evidence gives no indication that a release was altered or a credential was disclosed.

| Critical | High | Medium | Low | Informational |
|---:|---:|---:|---:|---:|
| 0 | 0 | 8 | 5 | 1 |

Reviewed on 2026-12-02 at `969721152c9266fbf192ad6e053a60fb51433f7e`. The diff from the v0.1.0 tag (`a6f196c`) changes only `docs/releasing.md`. Runtime checks used a local Apple Silicon release build. Findings below give commands and observed output for checking the evidence. Resource costs and race consequences are source findings. No exhaustion run, filesystem race, credential disclosure or replacement of a release asset was attempted.

## Medium

### M1. YAML alias copies can exceed the configured byte budget

`src/convert/yaml.rs:529`, `:645`, `:674`, `:679`, `:986`. Conversion turns numeric scalars into owned decimal strings. Copying a YAML number clones that string without charging its length. A scalar alias used as a mapping key also allocates the stored text outside the budget. The string-value path charges bytes **after** checking the limit, then clones the value immediately. A final copy can exceed the limit without another check. Memory use and emitted data can therefore exceed the intended bound well before the independent node counter stops conversion.

Evidence: `rg -n -A1 'text: Some\(text\)|copied\.1 \+=|Number::Yaml\(t\) => Number::Yaml' src/convert/yaml.rs` shows `text.to_string()` at 532, the charge followed by `s.clone()` at 674–675, and `Number::Yaml(t.clone())` at 679. An ordinary numeric alias converted to `{"copy":17}` with exit 0.

Charge every alias-derived key, value and number with checked arithmetic before allocating or cloning. Define whether the cap covers copied scalar bytes or serialized size. Test all three paths with a small injected budget and a final copy exactly at and just beyond it.

### M2. YAML nondecimal integer conversion takes quadratic time

`src/convert/yaml.rs:962` and `:991`. For each hexadecimal or octal digit the converter walks every accumulated decimal digit. For significant digits the length of that vector grows with the input. A single valid scalar can dominate the runtime of an otherwise small conversion. There is no digit or work limit here. Selection without conversion avoids this base conversion.

Evidence: `rg -n 'for c in digits.chars|for d in out.iter_mut' src/convert/yaml.rs` returns lines 995 and 997. `printf 'code: 0x11\n' | sect -f yaml -o json code` printed `{"code":17}`. The complexity follows from the nested loops. No slow-input timing is claimed.

Set a documented limit before conversion, with a located error, or use a scalable arbitrary-precision conversion with a work budget. Preserve exact values for accepted inputs.

### M3. YAML stream errors repeatedly scan bytes already examined

`src/structured.rs:594`, `:606`, `:947`, and `src/yaml.rs:281`. After a recoverable YAML syntax error, conversion selects again over the remaining stream. Constructing that parser validates UTF-8 and searches for prohibited characters over its entire input. Repeated syntax errors can therefore rescan successive suffixes. Independently, repeated located conversion errors call `position`, which counts line breaks from the beginning of the current slice for every diagnostic. Many short documents can incur quadratic work even when their output is only a list of diagnostics.

Evidence: `rg -n 'doc = &doc\[next|self.select\(kind, doc, true' src/structured.rs` returns lines 606–607. `rg -n 'from_utf8\(input\)|first_prohibited\(&input' src/yaml.rs` returns lines 281 and 285. With an ordinary mistyped integer followed by a valid document the CLI reported `(standard input):2:7: cannot convert YAML input: the node does not fit its tag !!int`, printed `{"keep":17}`, and exited 2.

Keep a forward parser and a line-position cursor across recovery, or validate and locate each document once. Include a regression that counts visited bytes as the number of documents increases.

### M4. File data and labels reach the terminal as control bytes

`src/lib.rs:77`, `src/color.rs:84`, `src/sink.rs:138` and its line writer at `:552`. Normal output preserves input bytes. Headers, counts, file listings and stderr diagnostics also write caller- or filesystem-controlled bytes. A filename can split a diagnostic into apparently separate messages. A terminal may interpret controls from the document or label and change what the reader sees. This depends on the terminal. The review established byte passage, not command execution.

Evidence: `printf 'oak\trow\n' | sect --color never oak | od -An -tx1` produced `6f 61 6b 09 72 6f 77 0a`. `rg -n 'write_all\(label\)|err.write_all|write_all\(&o.label\)' src/{color,lib,sink}.rs` shows direct writes at color 88/94, lib 84 and sink 138. `--color never` controls highlighting. Converted YAML filename comments already replace control characters at `src/structured.rs:571`.

Escape untrusted labels and diagnostics for human display. Render document controls visibly on a terminal, with an explicit raw option for callers who need it. Keep the existing pipe byte contract and write sect’s own color sequences separately. Test stdout and stderr independently with captured bytes.

### M5. Recursive traversal reopens a pathname after checking its type

`src/walk.rs:121` and `src/lib.rs:350`. The walker selects an entry reported as a regular file and returns its pathname. The caller opens the name later, following the filesystem state at that moment. In a tree another user or process can change, sect can read outside the intended tree under the invoking user’s permissions or block opening a special file. A static symlink loop or FIFO did not cause an issue in the normal walk. The risk requires a changing tree.

Evidence: `rg -n 'ft.is_file\(\)|File::open\(&path\)' src/{walk,lib}.rs` returns `walk.rs:121` for the type check and `lib.rs:350` for the independent open. The ordinary recursive fixture with a FIFO, symlink loop, ignore file and glob listed only `show.txt`.

On Unix, open relative to trusted directory handles with no-follow semantics for each component, avoid blocking at open, and validate the opened handle as regular before reading. Apply equivalent handle and reparse-point checks on Windows. Keep explicitly named operands’ stream semantics separate.

### M6. Published installers do not consistently require a matching archive hash

v0.1.0 `sect-cli-installer.ps1:296` and `:307`, `sect-cli-installer.sh:1772`. PowerShell downloads and extracts the ZIP without comparing a digest. The shell installer embeds the correct hashes and checks a mismatch when its verifier is available, but returns success when `sha256sum` is missing. This matters when an otherwise trusted installer receives a corrupt archive or an archive from an untrusted mirror. The default download URLs use HTTPS.

Evidence: `rg -n 'Get-FileHash|Invoke-DownloadFile.*dir_path|Expand-Archive' sect-cli-installer.ps1` returned the download at 296 and expansion at 307, with no hash call. The expected Windows digest was absent from the script. `rg -n 'skipping sha256 checksum' sect-cli-installer.sh` returned line 1774. All five embedded shell archive hashes matched the published list. [PowerShell installer](https://github.com/simnv/sect/releases/download/v0.1.0/sect-cli-installer.ps1) · [Shell installer](https://github.com/simnv/sect/releases/download/v0.1.0/sect-cli-installer.sh)

Embed the expected SHA-256 per platform. Compare it before extraction with `Get-FileHash` on Windows and support both `sha256sum` and `shasum -a 256` on Unix. Stop when no verifier is available. Gate publication on the **generated** installer behavior.

### M7. The release host executes an independently unverified dist bootstrap

`.github/workflows/release.yml:69`, `:71`, `:135`, `:248`, `:265`; `.github/workflows/ci.yml:69`. The release plan executes a downloaded shell script, uploads the resulting dist binary as a same-run artifact, and the host job executes it with repository contents write permission. A versioned URL and TLS protect transport but the workflow has no independent expected digest for either executable. A compromised upstream release could affect this project’s archives and publisher. The PR plan is read-only and does not share this release artifact.

Evidence: `rg -n 'cargo-dist-installer.sh|name: cargo-dist-cache|dist host --tag' .github/workflows/release.yml` reports 69, 73, 194, 250 and 265. The container fallback at line 131 also executes a downloaded Rust bootstrap when Cargo is absent.

Use reviewed, platform-specific dist binary digests in the repository. Verify the executable at acquisition and again in write-capable consumers. Pin or preinstall the container toolchain and avoid executing a network response as the bootstrap.

### M8. Write-capable release jobs use mutable action references

`.github/workflows/release.yml:243`, `:248`, `:316`, `:323`, `:365`; `.github/workflows/ci.yml:23`. A moved upstream reference changes the code run on the next release without changing the sect repository. The host can write releases and the tap checkout receives a separate write credential. A fork PR does not acquire these permissions through the current workflow triggers.

Evidence: counting `uses:` in both workflows gave 28 uses, all symbolic references: checkout v4/v6 (4/7), upload-artifact v7 (5), download-artifact v8 (7), rust-toolchain stable (3), rust-cache v2 (2). The separately reviewed Scoop updater already pins both actions to full commit IDs. [GitHub's secure-use guidance](https://docs.github.com/en/actions/reference/security/secure-use)

Pin actions to reviewed full commit IDs or enforce a reviewed action dependency lock. Keep version comments and enable reviewed updates for pins.

## Low

### L1. Streaming memory depends on record length and pending blanks

`README.md:497`, `src/structured.rs:326` and `:725`, `src/text.rs:141`, `:393`, `:520`. JSON Lines and text grow buffers to fit an entire record or line. Default text selection can also retain an arbitrarily long run of separate blank lines until it knows whether the section continues. Whole structured inputs and the initial read of JSON Lines in a `.json` file are buffered through EOF. Memory pressure is relevant to unattended callers relying on the README’s constant-memory claim. Ordinary dense conversions additionally retain the selection and projected tree, a cost the spec acknowledges.

Evidence: `rg -n 'read_to_end\(doc\)|buf.resize\(buf.len\(\) \* 2' src/{structured,text}.rs` returns structured lines 326 and 725 and text line 141. The pending blank-line buffers append from each chunk at text lines 393 and 520.

Document worst-case memory per mode, including pending whitespace. Provide configurable byte limits with clear diagnostics for unattended pipelines. Apply limits before growing buffers.

### L2. YAML tag processing repeatedly searches a growing list

`src/yaml.rs:644`, `:785`, `src/convert/yaml.rs:491`. Every new tag handle scans the existing handles for duplicates. With many distinct handles the number of comparisons grows quadratically. Uses also look up handles linearly, and conversion copies the full directive prefix for each resolved tag. This affects parsing when the engine runs, including validation of otherwise valid documents.

Evidence: `rg -n 'handles.contains|handles.push' src/yaml.rs` returns 644, 647 and 785. A tagged scalar using an ordinary declared handle converted to `{"item":"oak"}`. Use a per-document hash map, borrow the resolved prefix and compare schema tags without materializing the full expanded URI on each use.

### L3. Release credentials remain accessible beyond the publishing operation

`.github/workflows/release.yml:318`, `:341`, `:350`. The tap checkout persists its write credential before artifact download, Homebrew update and style checks. Those steps share the job and can invoke authenticated Git. The announce job receives contents write permission and only checks out the source. These settings enlarge the effect of an action or tool compromise.

Evidence: `rg -n 'persist-credentials: true|brew update|^  announce:|contents: write' .github/workflows/release.yml` returns 230, 318, 341, 350 and 352. Preserve the tap token for the final push only, on a fresh publishing job if earlier steps execute external code. Remove the write grant and token environment from the checkout-only announce job.

### L4. Optional installer authentication is sent to a configured mirror

v0.1.0 shell lines 28–39, 66, 1747–1754 and PowerShell lines 38–52, 293–296. With both an authentication token and a download override configured, the installer attaches the token to the selected host without checking its identity. The shell also puts the expanded bearer header in the downloader’s process arguments. This can expose the token to that host or to an observer permitted to inspect process arguments. The public default does not require credentials.

Evidence: `rg -n 'GITHUB_TOKEN|Authorization' sect-cli-installer.sh sect-cli-installer.ps1` identifies shell lines 66, 1748, 1754 and PowerShell lines 52, 294. Remove authentication from public installers, or bind each credential to an explicitly trusted HTTPS origin and use a transport that keeps it out of process arguments.

### L5. A PowerShell proxy parse failure can write credentials to verbose logs

v0.1.0 `sect-cli-installer.ps1:227`, `:237`, `:243`. The installer accepts proxy URLs containing user information. Its exception handler interpolates the original URL and exception message into verbose output. A malformed credential-bearing URL in a verbose CI run can expose credentials in a retained log.

Evidence: `rg -n 'uri.UserInfo|Failed to parse proxy URL' sect-cli-installer.ps1` shows the user-information handling at 227–228 and the raw URL in the message at 237. Log a fixed diagnostic and the configuration variable name. Omit the URL, user information and exception text that may echo them.

## Informational

### I1. Archive hashes are published without independent release provenance

`README.md:25` and `:31`, release job `host`, v0.1.0 `sha256.sum`. The install examples execute the latest script directly. The checksum list covers five binary archives and the source archive, excluding the installer scripts. The source workflow has no attestation step and the dist manifest lists no signature. A matching checksum confirms consistency with the same release account’s manifest. It does not independently bind an archive to the reviewed commit.

Evidence: `shasum -a 256 -c sha256.sum` gave six `OK` results and a warning for the trailing blank line. `git cat-file -t v0.1.0` gave `commit` (a lightweight tag), and `git log -1 '--format=%G?' v0.1.0` gave `N`. No hosted attestation service or immutable-release setting was queried. Publish signed or attested hashes for archives **and** installers and document how to verify the identity and source revision before running them.

## Coverage and validation

### Parsers, matching and encodings

- Built with `cargo build --offline --locked --release --jobs 2 --bin sect`, Rust 1.100.1, then ran `cargo test --locked --offline --jobs 2` with two test threads. **339 passed, 0 failed, 6 ignored.** The release build emitted Xcode cache-permission warnings and produced a runnable binary.
- A separate release-binary harness used 72 seeded cases across JSON, JSON Lines, YAML, TOML and XML. It checked 360 ordinary vs strict matches, 360 absent literals and **720 selection/inversion conversions** against independently constructed JSON values. A second generator checked **2,000 projected records** from 500 nested values across JSON Lines and YAML streams in both directions. All matched. Ordinary syntax errors for all five structured modes exited 2. Bounded differential checks were used in place of a coverage-guided crash campaign.
- Traced both binaries through the library, selection, emitter, sink, and conversion routes. The library forbids unsafe code. `rg -n 'unsafe|mmap' src` found only `src/lib.rs:8:#![forbid(unsafe_code)]`. The CLI uses owned buffers and ordinary file reads. Truncation does not invalidate a mapping or introduce a mapped-file SIGBUS route. Concurrent changes may change the observed input. The first-party result does not cover unsafe internals of dependencies.
- JSON selection uses parser frames. YAML uses explicit parser states, TOML uses collection stacks and XML uses event frames. Converted output limits retained depth to 128 and checks it in the format-specific paths. JSON token replay relies on prior validation. Source offsets generally use `usize`. XML validates borrowed attribute offsets before slicing. Text stores large indentation in a side table and uses saturated tab arithmetic. CLI tab widths are 1–255. No additional CLI-reachable out-of-bounds access, integer wraparound or stack panic was established. This was a 64-bit run without a proof over all input sizes.
- YAML selection checks anchor membership without expanding aliases. Conversion scopes its anchor store and counters to the document and rejects self-reference. XML skips DTD declarations and does not resolve external entities. A valid XML conversion with a predefined reference, numeric reference and unknown name under a DOCTYPE produced `{"root":"&A&named;"}`. TOML selection bounds the initial array-table index at 64 KiB and replays when it fills. Prefix hashing in `src/toml.rs:739` can still revisit components of deep paths. TOML conversion checks duplicate definitions and projected tree height.
- The prefilter uses required literals and conservative fallbacks for escapes and folding. `--strict` alone is not an independent prefilter oracle because it can still select a matcher that never matches (`src/structured.rs:440`). The independent expected projections and the repository’s explicit prefilter-off tests supply the additional check. No false negative appeared in the inputs exercised.
- Regex compilation uses the locked regex-syntax nesting default of 250 and the regex-automata default 10 MiB Thompson NFA size limit per build. Several matchers may be built. Fixed strings are escaped before parsing. Cisco translation uses an AST visitor with an infallible visitor result. Independent fixed-string and Cisco boundary checks passed.
- Independent UTF-8 BOM, UTF-16LE and UTF-16BE `--output-encoding same` byte round trips passed, as did explicit Windows-1251 decoding and stdin sniff replay. Decoders carry partial units across reads, and an odd final UTF-16 byte has an explicit error path. Conversion tests cover escaped unrepresentable characters. Color auto mode checks TTY status, `NO_COLOR` and `TERM`. Raw metadata is covered by M4.

### Filesystem

The recursive walk is sorted, filters by entry type, and applies globs after hidden and ignore filtering. A normal static tree with a symlink loop, FIFO, hidden file, ignored file and `*.txt` glob listed only the visible matching regular file. Named operands use separate open semantics and can intentionally identify a device or FIFO. Sniffed bytes are replayed with `prefix.chain(source)`; stdin text replay with CRLF preserved the expected bytes.

An unreadable local file returned exit 2 with `Permission denied`. An overlong component returned exit 2 with `File name too long`. The Unix diagnostic preserved invalid filename bytes passed as an operand. This macOS volume rejected creation of such a filename with errno 92, so successful traversal of a real non-UTF-8 directory entry was not tested. Windows review was static. It uses native OS paths for opening, lossy Unicode conversion for displayed labels, and anstream for colored console output. Windows reparse points, device paths and long-path policy were not exercised.

### Dependencies

- `cargo audit` 0.23.0 against local RustSec revision `9f3c50ad6` dated 2026-12-02 loaded 1,596 advisories and reported zero vulnerabilities and no warnings, including unmaintained warnings. The offline result is limited to the local indexes. Absence of an advisory does not establish active maintenance.
- `cargo deny` 0.22.2, offline and locked, passed advisories, bans, licenses and sources using a scratch policy allowing MIT, Apache-2.0, BSD-3-Clause and Unicode-3.0. One unused Unicode allowance warning arose in its selected graph. The all-target lock metadata also contains a compound Unicode-3.0 expression. `cargo tree --target all -d` lists syn 2.0.118 and 3.0.10 on derive/test-related resolution paths. Restricting to normal and build edges gave `nothing to print`.
- Cargo metadata contains the local package plus 54 checksummed registry packages, with one crates.io registry source and no Git dependencies. Twelve packages declare custom build targets. Inspection found compiler/version feature probes and no explicit downloader in their build-script entry files. This is not a full audit of transitive crate implementations. Runtime uses quick-xml default features, serde_json raw values and TOML SIMD. The saphyr reference parser is a dev dependency.
- `python3 scripts/generate-third-party-notices.py --check` passed. The vendored YAML corpus names its upstream revision and carries its MIT license at `tests/data/yaml-test-suite.LICENSE`. All five released binary archives include the notices and both executables.

### CI and package channels

| Job or channel | Observed permissions, inputs and integrity |
|---|---|
| CI format, clippy, tests and PR release plan | Contents read. PR code can run in CI. The workflows use `pull_request`, with no `pull_request_target` or privileged `workflow_run` handoff. No publishing PAT appears here. Rust caches are used by CI. The release workflow never restores them. |
| Release plan and builds | Tag pushes only. Plan validates the tag from an environment variable before installing dist. The workflow itself tests neither ancestry on main nor a passing CI run for the tagged SHA. Those guarantees depend on repository rules and tagging practice. Plan/local/global use a read-scoped job token. Local build shell fragments come from the plan and tagged project configuration. Tag, title and release notes are passed as data. No direct fork-controlled script expression was identified. |
| Host and announce | Both grant contents write. Host uses the same run’s dist and build artifacts. The artifact called `cargo-dist-cache` is an uploaded workflow artifact, separate from the PR dependency cache. Announce only checks out code. |
| Homebrew | Repository token is read-scoped. The tap checkout receives a separate PAT, documented as fine-grained contents write for the tap only. Its actual scope was not queried. Both the released formula and the public tap formula include the same four Unix archive digests. Both install the two named commands. |
| Scoop | The public v0.1.0 manifest matched the local generator and the Windows ZIP digest. Autoupdate takes its digest from the release sidecar. The public Excavator workflow runs every four hours or on manual dispatch, has contents write for the bucket, and pins checkout and ScoopInstaller/GithubActions to full SHAs. |
| winget | The optional job uses a read-scoped repository token. Komac 2.17.2 is checked against a literal SHA-256 before extraction. Only the submission step receives the separate classic PAT, documented as `public_repo`. This scope can reach public repositories accessible to its owner. A dedicated publishing identity limits that exposure. The generator validates the version, digest and date, and emits both executable aliases and the matching uppercase ZIP digest. The expected public upstream v0.1.0 installer-manifest path returned HTTP 404. Generated content was verified locally. Upstream acceptance and live secret scopes remain unverified. |

`actionlint` 1.7.12 gave no diagnostics on either local workflow with its optional shell/Python linters disabled. Dependabot config sets the ordinary update-PR limit to zero for Cargo and Actions. The checkout alone cannot establish whether repository security updates, protected tags, environments or immutable releases are enabled. All remote evidence above was read-only. [Scoop updater](https://github.com/simnv/scoop-bucket/blob/master/.github/workflows/excavator.yml) · [Scoop manifest](https://github.com/simnv/scoop-bucket/blob/master/bucket/sect.json) · [Homebrew formula](https://github.com/simnv/homebrew-tap/blob/HEAD/Formula/sect.rb)

### Repository hygiene

`gitleaks git --log-opts='--all --full-history -m' --redact=100` scanned **153 commits including merges**, about 8.24 MB of diffs, and reported `no leaks found`. Separate scans of all commit messages (19.75 KB) and the checkout (2.01 MB) also reported no leaks. Inspected filename, home-directory, email and private-address indicators across 564 unique reachable blobs, including historical documentation and scratch reports. Hits included the Linuxbrew install path, bot and third-party notice text, and addresses in fixtures and demos. Git author metadata includes a personal email address. These checks cover local reachable history and tracked material. Deleted remote objects, service logs and credentials outside the scanners’ detection rules remain unverified.
