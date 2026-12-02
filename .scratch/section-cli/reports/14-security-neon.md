# Security Review of `sect` (`main` at `9697211`)

Reviewed repository: `github.com/simnv/sect` (crate `sect-cli`, binaries `sect` and `section`)  
Reviewed commit: `9697211` (plus published release `v0.1.0`, `simnv/homebrew-tap`, and `simnv/scoop-bucket`)  
Date: 2026-12-02

---

## Summary

- **Verdict**: **`fix before next release`**
- **Counts by severity**:
  - **Critical**: 0
  - **High**: 5
  - **Medium**: 5
  - **Low**: 3
  - **Informational**: 3

### Overall Assessment

`sect` has a strong core safety posture in Rust: `#![forbid(unsafe_code)]` is enabled crate-wide, no memory-mapped I/O is used, every parser and serializer is iterative rather than recursive, dependencies are clean (`cargo audit` and `cargo deny` pass with 0 advisories), git history has 0 leaked secrets, and 8.41 million coverage-guided libFuzzer executions across 6 targets (with debug assertions enabled) found 0 panics, 0 out-of-bounds slices, and 0 prefilter soundness violations.

However, manual code review and targeted testing uncovered three concrete denial-of-service flaws in the YAML engine and converter (memory/output amplification bypassing `MAX_COPIED_BYTES`/`MAX_COPIED_NODES` and two `O(N²)` CPU paths), one `O(N · D)` CPU slowdown in TOML array-of-tables tracking, terminal escape sequence injection vectors, and several CI/release supply-chain hardening gaps that should be addressed before the next release.

---

## Findings

### High

#### H-1: YAML alias expansion bypasses `MAX_COPIED_BYTES` and `MAX_COPIED_NODES` via `Number::Yaml` and `Key::Alias`

- **Location**:
  - `src/convert/yaml.rs:677-682` (`Converter::copy`, `Value::Number(Number::Yaml(t))`)
  - `src/convert/yaml.rs:529-541` (`Converter::key_text`, `Key::Alias`)
- **Impact**:
  `src/convert/yaml.rs` caps alias expansion at `MAX_COPIED_NODES = 1_000_000` and `MAX_COPIED_BYTES = 64 << 20` (64 MiB) to stop "billion laughs" expansion during `-o` conversion. Two paths bypass these caps:
  1. `Converter::copy` adds `s.len()` to `self.copied.1` for `Value::String(s)` (`src/convert/yaml.rs:674`), and `k.len()` for object keys (`src/convert/yaml.rs:661`), but does **not** add `t.len()` for `Value::Number(Number::Yaml(t))` (`src/convert/yaml.rs:679`). When the anchored number is `Cow::Owned` (for example `+999...9`, where stripping `+` forces `Cow::Owned`), nested aliases allocate up to 1,000,000 full heap clones of an arbitrarily large digit string — turning ~50 KB of YAML into gigabytes of RAM (OOM crash) and gigabytes of output. Even `Cow::Borrowed` numbers bypass `MAX_COPIED_BYTES` for output size.
  2. `Converter::key_text` resolves `Key::Alias(id, at)` (`src/convert/yaml.rs:529-532`) by calling `text.to_string()` without incrementing either `self.copied.0` or `self.copied.1` and without checking `MAX_COPIED_NODES` or `MAX_COPIED_BYTES`. Repeating `*a : 1` for a large anchored string amplifies both heap memory and JSON output quadratically (`O(N²)`) with `self.copied` remaining `(0, 0)`.
- **Reproducer**:
  ```sh
  # 1) Number::Yaml nested alias amplification (~50 KB -> 735 MB RSS, 500 MB output)
  python3 -c '
  p = (b"a: &a +" + b"9"*50000
       + b"\nb: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a,*a]"
       + b"\nc: &c [*b,*b,*b,*b,*b,*b,*b,*b,*b,*b]"
       + b"\nd: &d [*c,*c,*c,*c,*c,*c,*c,*c,*c,*c]"
       + b"\ne: [*d,*d,*d,*d,*d,*d,*d,*d,*d,*d]\n")
  open("/tmp/sect-sec-neon/repro_yaml_num.yaml", "wb").write(p)
  '
  /usr/bin/time -l ./target/release/sect -f yaml -o json e /tmp/sect-sec-neon/repro_yaml_num.yaml | wc -c

  # 2) Key::Alias flat amplification (~95 KB -> 333 MB RSS, 250 MB output)
  python3 -c '
  p = b"a: &a \"" + b"A"*50000 + b"\"\nb:\n" + b"  *a : 1\n"*5000
  open("/tmp/sect-sec-neon/repro_yaml_key.yaml", "wb").write(p)
  '
  /usr/bin/time -l ./target/release/sect -f yaml -o json b /tmp/sect-sec-neon/repro_yaml_key.yaml | wc -c
  ```
  Real observed output on `target/release/sect`:
  ```text
  # Number::Yaml:
  input=50157B, rc=0, stdout=500012228B (9969x), time=0.52s
    735199232  maximum resident set size
    733873088  peak memory footprint

  # Key::Alias:
  input=95012B, rc=0, stdout=250025008B (2632x), time=0.25s
    333103104  maximum resident set size
    331580064  peak memory footprint
  ```
- **Recommended fix**:
  1. In `Converter::copy`, account for `t.len()` (via saturating addition) in `self.copied.1` and check `self.copied.1 > MAX_COPIED_BYTES` **before** cloning `t` in `Value::Number(Number::Yaml(t))` (and likewise before cloning `s` in `Value::String(s)` and `k` in `Value::Object`, so a single large clone cannot overshoot the limit).
  2. In `Converter::key_text`, increment `self.copied.0` by 1 and `self.copied.1` by `text.len()` on `Key::Alias`, and fail with `TOO_LARGE` before calling `text.to_string()` if either limit is exceeded.

---

#### H-2: Quadratic `O(N²)` CPU denial of service in YAML scanner on nested flow-mapping keys

- **Location**: `src/yaml/scanner.rs:221-226` (`Scanner::insert`) and `src/yaml/scanner.rs:341-348` (`Scanner::key_fits`)
- **Impact**:
  `src/format.rs:56` states that engines are linear in input size. In `src/yaml/scanner.rs:344`, `key_fits` exempts flow-mapping keys (`i > 0 && !self.flow_seq[i - 1]`) from the 1024-character `KEY_LIMIT`. While a flow-mapping simple key remains open, `fetch_more_tokens` keeps buffering all subsequent tokens in `self.tokens` (`VecDeque<Token>`). When each nested flow mapping closes and sees `:`, `Scanner::insert` (`src/yaml/scanner.rs:224`) calls `self.tokens.insert(i, t)` in the middle of the growing `VecDeque`, shifting `O(N)` queued tokens `O(N)` times. This yields true `O(N²)` CPU time on plain selection (no `-o` or `--strict` required): ~1.39 s for 256 KB, ~22 s for 1 MB, and minutes for a few megabytes of untrusted YAML.
- **Reproducer**:
  ```sh
  python3 -c '
  import subprocess, time
  for n in (16000, 32000, 64000):
      data = b"{"*(n+1) + b"a" + b"}:1"*n + b"}\n"
      t0 = time.perf_counter()
      p = subprocess.run(["./target/release/sect", "-f", "yaml", "a"], input=data, stdout=subprocess.DEVNULL)
      print(f"n={n}, bytes={len(data)}, rc={p.returncode}, time={time.perf_counter()-t0:.3f}s")
  '
  ```
  Real observed output:
  ```text
  n=16000, bytes=64004, rc=0, time=0.094s
  n=32000, bytes=128004, rc=0, time=0.347s
  n=64000, bytes=256004, rc=0, time=1.387s
  ```
  Doubling input size increases runtime by ~4.0x (`O(N²)`).
- **Recommended fix**:
  Avoid mid-queue `VecDeque::insert` by recording deferred `Key` / `BlockMapStart` insertions in an `O(1)` side map or slot table indexed by `token_number` and emitting them when `pop_front` reaches that token number (or reserve a placeholder slot in `self.tokens` when `save_simple_key` runs and fill it in place in `O(1)` when `:` arrives, skipping unfilled slots on `skip()`).

---

#### H-3: Quadratic `O(N²)` CPU denial of service in YAML hex/octal big-integer conversion

- **Location**: `src/convert/yaml.rs:992-1011` (`fn radix`)
- **Impact**:
  When converting YAML (`-o json`, `-o yaml`, `-o toml`), plain scalars matching `0x[0-9a-fA-F]+` or `0o[0-7]+` are converted to decimal by `radix()` using schoolbook base conversion one digit at a time across a `Vec<u8>` of base-10 digits, with no length bound. This runs in `O(N²)` time in the number of digits: a 40 KB hex scalar takes 1.34 s, an 80 KB scalar takes 5.73 s, and an 800 KB scalar takes ~10 minutes of CPU time.
- **Reproducer**:
  ```sh
  python3 -c '
  import subprocess, time
  for n in (10000, 20000, 40000):
      data = b"a: 0x" + b"f"*n + b"\n"
      t0 = time.perf_counter()
      p = subprocess.run(["./target/release/sect", "-f", "yaml", "-o", "json", "a"], input=data, stdout=subprocess.DEVNULL)
      print(f"hex_digits={n}, bytes={len(data)}, rc={p.returncode}, time={time.perf_counter()-t0:.3f}s")
  '
  ```
  Real observed output (plus earlier 80,000-digit run):
  ```text
  hex_digits=10000, bytes=10006, rc=0, time=0.099s
  hex_digits=20000, bytes=20006, rc=0, time=0.355s
  hex_digits=40000, bytes=40006, rc=0, time=1.338s
  hex_digits=80000, bytes=80006, rc=0, time=5.732s
  ```
  Doubling digit length increases runtime by ~4.0x (`O(N²)`).
- **Recommended fix**:
  Enforce a reasonable maximum digit length for `0x`/`0o` conversion (for example, reject or treat huge non-64-bit radix integers with a clear conversion error above a safe digit cap such as 1024 digits), or convert using base-`10^9` limbs (`u32`/`u64`) and divide-and-conquer if arbitrary-precision radix integers must be supported.

---

#### H-4: Unverified remote script execution (`curl | sh` / `irm | iex`) for `cargo-dist` and `rustup` and indirect matrix command interpolation in CI/release workflows

- **Location**:
  - `.github/workflows/ci.yml:69` (`release-plan` job, triggered on `pull_request` including forks)
  - `.github/workflows/release.yml:69` (`plan` job)
  - `.github/workflows/release.yml:131, 135, 145, 152` (`build-local-artifacts` job)
- **Impact**:
  1. Both `ci.yml:69` and `release.yml:69` execute `curl --proto '=https' --tlsv1.2 -LsSf https://github.com/axodotdev/cargo-dist/releases/download/v0.34.0/cargo-dist-installer.sh | sh` with **no SHA-256 verification** of either the installer script or the downloaded `dist` binary (in contrast to `publish-winget` at `release.yml:386, 396`, which pins and verifies `KOMAC_SHA256`). Inside `build-local-artifacts`, `release.yml:135` executes `${{ matrix.install_dist.run }}` (which runs the same unverified `curl | sh` on macOS/Linux and `irm ... | iex` on Windows), and `release.yml:131` runs unverified `curl ... https://sh.rustup.rs | sh` if a container lacks `cargo`. If `axodotdev/cargo-dist`'s `v0.34.0` tag or release assets were replaced/compromised, arbitrary code would run directly inside release build runners and tamper with the published binaries.
  2. `release.yml:135, 145, 152` interpolate `${{ matrix.install_dist.run }}`, `${{ matrix.packages_install }}`, and `${{ matrix.dist_args }}` directly into shell `run:` blocks (flagged by `zizmor` as `template-injection`), increasing blast radius if `plan` output or `dist` is ever compromised.
- **Reproducer**:
  ```sh
  uvx --from zizmor zizmor --persona=pedantic .github/workflows/ci.yml .github/workflows/release.yml
  ```
  Real observed output (excerpt):
  ```text
  warning[template-injection]: code injection via template expansion
    --> .github/workflows/release.yml:135:18
  135 |         run: ${{ matrix.install_dist.run }}
      |                  ^^^^^^^^^^^^^^^^^^^^^^^ matrix.install_dist.run may expand into attacker-controllable code
    --> .github/workflows/release.yml:145:15
  145 |           ${{ matrix.packages_install }}
    --> .github/workflows/release.yml:152:77
  152 |           dist build --tag "$RELEASE_TAG" --print=linkage --output-format=json ${{ matrix.dist_args }} > dist-manifest.json
  ```
  And direct inspection of `.github/workflows/ci.yml:69` and `.github/workflows/release.yml:69` confirms `curl ... cargo-dist-installer.sh | sh` with no checksum check.
- **Recommended fix**:
  Download the platform-specific `cargo-dist` release tarball/zip directly from `github.com/axodotdev/cargo-dist/releases/download/v0.34.0/...`, verify its pinned SHA-256 checksum (just like `Install Komac` at `release.yml:391-398`), and extract the `dist` binary instead of piping `cargo-dist-installer.sh` to `sh` or `irm | iex`. Replace `${{ matrix.install_dist.run }}` with that pinned download step (and reuse the verified `cargo-dist-cache` artifact where runners match architecture).

---

#### H-5: Unpinned GitHub Actions (mutable tags and `@stable` branch) across CI and release workflows

- **Location**:
  - `.github/workflows/ci.yml:23, 24, 37, 38, 41, 52, 53, 54, 63` (`actions/checkout@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`)
  - `.github/workflows/release.yml:61, 71, 89, 123, 138, 170, 187, 192, 199, 221, 243, 248, 255, 270, 277, 316, 323, 365, 388` (`actions/checkout@v6`, `actions/upload-artifact@v7`, `actions/download-artifact@v8`)
- **Impact**:
  Every third-party and first-party action in `ci.yml` and `release.yml` is referenced by a mutable major version tag (`@v2`, `@v4`, `@v6`, `@v7`, `@v8`) or a mutable branch (`dtolnay/rust-toolchain@stable`), rather than an immutable 40-character commit SHA. By contrast, `simnv/scoop-bucket/.github/workflows/*.yml` already pins actions to full commit SHAs. A tag re-point or upstream account compromise (as in the 2025 `tj-actions/changed-files` incident) would inject arbitrary code directly into release jobs with `contents: write`, `HOMEBREW_TAP_TOKEN`, and `WINGET_TOKEN`.
- **Reproducer**:
  ```sh
  uvx --from zizmor zizmor --persona=pedantic .github/workflows/ci.yml .github/workflows/release.yml
  ```
  Real observed output (summary):
  ```text
  52 findings (3 suppressed): 9 informational, 4 low, 6 medium, 30 high
  ```
  28 of the 30 high findings are `unpinned-uses` across `ci.yml` and `release.yml` (the remaining 2 are `unpinned-images` / `template-injection` contexts).
- **Recommended fix**:
  Pin every `uses:` reference in `.github/workflows/ci.yml` and `.github/workflows/release.yml` to a full 40-character commit SHA with the version tag in a trailing comment (for example `actions/checkout@<sha> # v4`). Note that `dependabot.yml` already monitors `github-actions`, though see I-2 regarding `open-pull-requests-limit: 0`.

---

### Medium

#### M-1: Super-linear `O(N · D)` CPU slowdown in TOML `ArrayIndex::epoch`

- **Location**: `src/toml.rs:737-765` (`ArrayIndex::epoch` and `ArrayIndex::open`)
- **Impact**:
  When `TableGroups::open_array` processes a TOML `[[...]]` array-of-tables header, `ArrayIndex::open` (`src/toml.rs:750`) calls `self.epoch(&path[..path.len() - 1])` on every header **before** checking if `path` is already present in `self.paths`. `ArrayIndex::epoch` hashes and looks up every prefix slice `&path[..depth]` for `depth = 1..=D-1` (`O(D²)` segment hashes per header). Because repeating an identical header with `D = 2500` single-character segments (`[[a.a...a]]`, ~5 KB) stays below the 64 KiB `path_bytes` cap (`2500 * (24 + 1) = 62,500 <= 65,536`), `self.paths.get_mut(path)` updates in place and `arrays_full` **never** triggers. Every 5 KB repetition therefore executes ~3.1 million hash operations, dropping throughput to ~0.4 MB/s (~500x slower than normal TOML parsing) even without `--strict` whenever any pattern matches.
- **Reproducer**:
  ```sh
  python3 -c '
  import subprocess, time
  hdr = b"[[" + b".".join([b"a"]*2500) + b"]]\nx = 1\n"
  for reps in (50, 100, 200):
      data = hdr * reps
      t0 = time.perf_counter()
      p = subprocess.run(["./target/release/sect", "-f", "toml", "x"], input=data, stdout=subprocess.DEVNULL)
      dt = time.perf_counter() - t0
      print(f"reps={reps}, bytes={len(data)}, rc={p.returncode}, time={dt:.3f}s, throughput={len(data)/dt/1e6:.2f} MB/s")
  '
  ```
  Real observed output:
  ```text
  reps=50, bytes=250500, rc=0, time=0.596s, throughput=0.42 MB/s
  reps=100, bytes=501000, rc=0, time=1.334s, throughput=0.38 MB/s
  reps=200, bytes=1002000, rc=0, time=2.432s, throughput=0.41 MB/s
  ```
- **Recommended fix**:
  Replace `HashMap<Vec<Cow<'i, str>>, ArrayEntry>` with a trie indexed by `(parent_node_id, segment)` (matching the trie `TableGroups::edges` already uses at `src/toml.rs:772`) so opening and computing `epoch` walk the path in `O(D)` instead of `O(D²)`.

---

#### M-2: Terminal escape and control sequence injection via XML errors, filenames/headers, input content, and C1 control codes in `-o json` / `-o toml`

- **Location**:
  - `src/structured.rs:1045-1048` (`xml_declared` error formatting)
  - `src/color.rs:84-97` (`write_header`), `src/sink.rs:138, 497` (`FILE:COUNT`, `-l`), `src/lib.rs:77-85` (`report`)
  - `src/sink.rs:519, 567-568`, `src/color.rs:80, 102-188` (stdout content emission to TTYs)
  - `src/convert/serialize.rs:56, 373` (`-o json` and `-o toml` serialization of C1 control characters)
- **Impact**:
  When a user runs `sect` interactively in a terminal over untrusted files or repositories, raw ANSI/VT100/OSC/C1 escape sequences can spoof terminal output, overwrite lines, change window titles, write to clipboards (OSC 52 in supporting terminals), or abuse terminal emulator bugs:
  1. **Untrusted XML content written raw to stderr**: `xml_declared` (`src/structured.rs:1045-1048`) echoes the raw `encoding="..."` attribute from untrusted XML directly to stderr before XML character validation.
  2. **Unsanitized filenames in headers, `-l`/`-c`, and errors**: `write_header`, `-l`/`-c`, and `report` emit raw filename bytes, whereas `-o yaml` at `src/structured.rs:571-577` already strips `ch.is_control()` from `# ==> FILE <==` headers.
  3. **Raw escape sequences from file content on TTYs**: matched lines containing ESC (`0x1b`), OSC (`\x1b]...`), CSI (`\x1b[...`), or C1 (`U+009B`) pass verbatim to real PTYs (both with and without `--color`).
  4. **Inconsistent C1 escaping in `-o` conversion**: `-o yaml` (`src/convert/serialize/yaml.rs:152-158`) escapes both C0 (`0x00..=0x1f`) and C1 (`0x7f..=0x9f`) control characters, while `-o json` (`serde_json`) and `-o toml` (`TomlStringBuilder`) emit raw UTF-8 C1 controls (`U+009B` CSI, `U+009D` OSC), which UTF-8 terminals interpret as 8-bit escape introducers.
- **Reproducer**:
  ```sh
  # 1) Raw ESC/OSC from untrusted XML encoding attribute printed to stderr
  python3 -c '
  import subprocess
  xml = b"<?xml version=\"1.0\" encoding=\"\x1b]0;PWNED\x07\x1b[31mRED\"?>\n<a/>\n"
  p = subprocess.run(["./target/release/sect", "-f", "xml", "a"], input=xml, capture_output=True)
  print("rc=", p.returncode, "stderr_repr=", repr(p.stderr))
  '

  # 2) Raw ESC in filename header vs sanitized YAML header
  mkdir -p /tmp/sect-sec-neon/term_test
  python3 -c '
  import subprocess
  fn1 = "/tmp/sect-sec-neon/term_test/a\x1b[31mRED\x1b[0m.txt"
  fn2 = "/tmp/sect-sec-neon/term_test/b.txt"
  open(fn1, "wb").write(b"match\n"); open(fn2, "wb").write(b"match\n")
  print("text header:", repr(subprocess.run(["./target/release/sect", "match", fn1, fn2], capture_output=True).stdout))
  print("yaml header:", repr(subprocess.run(["./target/release/sect", "-f", "yaml", "-o", "yaml", "match", fn1, fn2], capture_output=True).stdout))
  '

  # 3) Raw C1 CSI (U+009B) in -o json and -o toml vs escaped in -o yaml
  python3 -c '
  import subprocess
  j = b"{\"a\": \"hi\\u009b31mRED\"}\n"
  for fmt in ("json", "toml", "yaml"):
      out = subprocess.run(["./target/release/sect", "-f", "json", "-o", fmt, "a"], input=j, capture_output=True).stdout
      print(fmt, repr(out))
  '
  ```
  Real observed output (plus PTY test confirming raw `\x1b]0;TITLE\x07\x1b[31mRED\x1b[0m` on a real TTY):
  ```text
  rc= 2 stderr_repr= b"sect: (standard input): unknown encoding '\x1b]0;PWNED\x07\x1b[31mRED' in the XML declaration (use --encoding)\n"

  text header: b'==> /tmp/sect-sec-neon/term_test/a\x1b[31mRED\x1b[0m.txt <==\nmatch\n\n==> /tmp/sect-sec-neon/term_test/b.txt <==\nmatch\n'
  yaml header: b'# ==> /tmp/sect-sec-neon/term_test/a [31mRED [0m.txt <==\n---\nmatch\n# ==> /tmp/sect-sec-neon/term_test/b.txt <==\n---\nmatch\n'

  pty rc= 0 pty_out_repr= b'match \x1b]0;TITLE\x07\x1b[31mRED\x1b[0m\r\n'

  -o json: rc=0 stdout_repr=b'{"a":"hi\xc2\x9b31mRED"}\n'
  -o toml: rc=0 stdout_repr=b'a = "hi\xc2\x9b31mRED"\n'
  -o yaml: rc=0 stdout_repr=b'a: "hi\\u009b31mRED"\n'
  ```
- **Recommended fix**:
  1. Escape or sanitize control characters (`0x00..=0x1f`, `0x7f`, and C1 `U+0080..=U+009F`) in `xml_declared`'s unknown-encoding error message (`src/structured.rs:1045-1048`) and in all stderr `report()` diagnostics when stderr is a terminal.
  2. When stdout is a terminal, sanitize control characters in file headers (`write_header`) and file-name lists (`-l`, `-c`), matching the existing sanitization at `src/structured.rs:571-577`.
  3. Consider escaping C1 control codes (`\u{007f}..=\u{009f}`) in `-o json` / `-o toml` (consistent with `-o yaml`), and optionally offering terminal-safe escaping (or documenting byte-exact pass-through behavior for stdout when piped vs TTY, as `rg`/`grep` do).

---

#### M-3: Generated release installers skip or fail open on SHA-256 verification

- **Location**:
  - Release `v0.1.0` asset `sect-cli-installer.ps1:288-308` (generated by `cargo-dist 0.34.0`)
  - Release `v0.1.0` asset `sect-cli-installer.sh:1748-1751, 1772-1776` (generated by `cargo-dist 0.34.0`)
- **Impact**:
  1. `sect-cli-installer.ps1` (recommended in `README.md` for Windows via `irm ... | iex`) contains **zero** SHA-256 or checksum verification (`Get-FileHash` is never called). It downloads `sect-cli-x86_64-pc-windows-msvc.zip` with `Net.Webclient.DownloadFile` and immediately unpacks and installs `sect.exe` and `section.exe` via `Expand-Archive`.
  2. `sect-cli-installer.sh` embeds the SHA-256 digests, but `verify_checksum()` (`lines 1772-1776`) checks only `sha256sum` and **fails open** (`return 0`) if `sha256sum` is absent (for example on older macOS without GNU coreutils or minimal BSD/Linux images where `shasum -a 256` or `openssl` is installed instead). In addition, its internal `downloader()` (`lines 1748-1751`) invokes `curl -sSfL` without `--proto '=https' --tlsv1.2`, allowing HTTPS-to-HTTP downgrade redirects if `SECT_CLI_DOWNLOAD_URL` or a redirect target downgrades transport.
- **Reproducer**:
  ```sh
  gh release download v0.1.0 --repo simnv/sect --pattern 'sect-cli-installer.*' --dir /tmp/sect-sec-neon/v0.1.0
  grep -inE 'sha256|checksum|hash' /tmp/sect-sec-neon/v0.1.0/sect-cli-installer.ps1 || echo "NO MATCHES"
  sed -n '1762,1778p' /tmp/sect-sec-neon/v0.1.0/sect-cli-installer.sh
  ```
  Real observed output:
  ```text
  NO MATCHES
  verify_checksum() {
      ...
      case "$_checksum_style" in
          sha256)
              if ! check_cmd sha256sum; then
                  say "skipping sha256 checksum verification (it requires the 'sha256sum' command)"
                  return 0
              fi
              _calculated_checksum="$(sha256sum -b "$_file" | awk '{printf $1}')"
              ;;
  ```
- **Recommended fix**:
  Track upstream `cargo-dist` fixes for PowerShell checksum verification and shell `shasum -a 256` fallback / fail-closed verification. In the meantime, recommend Homebrew, Scoop, winget, or manual archive download with `sha256.sum` verification ahead of `curl | sh` / `irm | iex` in `README.md`.

---

#### M-4: Broad classic `WINGET_TOKEN` (`public_repo`) without GitHub Environment approval and persisted `HOMEBREW_TAP_TOKEN` during live `brew update` / `brew style`

- **Location**:
  - `.github/workflows/release.yml:374-412` (`publish-winget` job) and `docs/releasing.md:76`
  - `.github/workflows/release.yml:316-348` (`publish-homebrew-formula` job)
- **Impact**:
  1. `WINGET_TOKEN` is documented as a classic GitHub PAT with `public_repo` scope (`release.yml:373`, `docs/releasing.md:76`). While it is well-scoped to only the `komac submit` step (`release.yml:411`), a classic `public_repo` PAT grants full write access to **every public repository** under `simnv` (including `simnv/sect`, `simnv/homebrew-tap`, and `simnv/scoop-bucket`), and `publish-winget` is not protected by a GitHub Environment with required reviewers or tag-only deployment branch rules. Any compromise of the `publish-winget` job (e.g., via unpinned actions or a compromised runner tool) exposes write access to all public repositories of the account.
  2. In `publish-homebrew-formula` (`release.yml:316-348`), `actions/checkout@v6` sets `persist-credentials: true` with `secrets.HOMEBREW_TAP_TOKEN`, storing the PAT in `.git/config` on disk **before** running live `brew update` (pulling latest Homebrew code from GitHub) and `brew style` (executing Ruby RuboCop code) at lines 341-343. Any compromise in Homebrew/Ruby execution during those steps can read `.git/config` and exfiltrate `HOMEBREW_TAP_TOKEN`.
- **Reproducer**:
  Inspection of `.github/workflows/release.yml:316-348` and `374-412` (confirmed by `zizmor` `artipacked` finding on line 316):
  ```text
  warning[artipacked]: credential persistence through GitHub Actions artifacts
    --> .github/workflows/release.yml:316:9
  316 |       - uses: actions/checkout@v6
      |         ^^^^^^^^^^^^^^^^^^^^^^^^^ does not set persist-credentials: false
  ```
- **Recommended fix**:
  1. Place `publish-winget` (and `publish-homebrew-formula`) in dedicated GitHub Environments restricted to release tag patterns (`v*.*.*`) and optionally requiring manual approval, and isolate `WINGET_TOKEN` to a dedicated machine/bot GitHub account that owns only the `winget-pkgs` fork (so `public_repo` cannot write to `simnv/sect`, `simnv/homebrew-tap`, or `simnv/scoop-bucket`).
  2. In `publish-homebrew-formula`, check out `simnv/homebrew-tap` with `persist-credentials: false`, run `brew update` and `brew style` without any PAT on disk, and pass `HOMEBREW_TAP_TOKEN` only to the final `git push` step via an ephemeral `http.extraHeader` (or `GIT_ASKPASS`).

---

#### M-5: Missing build provenance attestations / signatures and CI/release workflow least-privilege gaps

- **Location**:
  - `.github/workflows/release.yml:286-303` (`host` job — release creation without attestations/signatures)
  - `.github/workflows/release.yml:350-369` (`announce` job)
  - `.github/workflows/ci.yml:23, 37, 52` (`fmt`, `clippy`, `test` jobs)
  - `simnv/scoop-bucket/.github/workflows/issues.yml:7-22`
- **Impact**:
  1. **No build provenance attestations or cryptographic signatures**: Release `v0.1.0` publishes `sha256.sum` and `*.sha256`, which protect against accidental corruption but do not prove that artifacts were built from commit `9697211` by GitHub Actions (no `actions/attest-build-provenance` SLSA attestations, Sigstore cosign, or minisign/GPG signatures).
  2. **Empty `announce` job with `contents: write`**: `.github/workflows/release.yml:350-369` requests `permissions: contents: write`, exports `GH_TOKEN`, and runs `actions/checkout@v6` with `submodules: recursive` — and has no other steps. Granting unnecessary `contents: write` widens the attack surface of an unused job.
  3. **Persisted `GITHUB_TOKEN` in PR-triggered `ci.yml` jobs**: `ci.yml:23, 37, 52` omit `persist-credentials: false` on `actions/checkout@v4` while running `cargo clippy` and `cargo test` (which compile and run build scripts / tests on PR code; while read-only on fork PRs, it leaves credentials in `.git/config` on same-repo PRs and `main` pushes).
  4. **Missing `concurrency` limits** on `ci.yml` and `release.yml` (allowing overlapping runs on rapid pushes).
  5. **Broad `contents: write` on public `issues` trigger in `simnv/scoop-bucket`**: `simnv/scoop-bucket/.github/workflows/issues.yml` (inherited from `ScoopInstaller/BucketTemplate`) runs on `issues: [opened, labeled]` with `permissions: contents: write` — any GitHub user opening an issue on the public Scoop bucket triggers a privileged workflow executing `ScoopInstaller/GithubActions` against untrusted issue input.
- **Reproducer**:
  ```sh
  # Verify no GitHub artifact attestations exist for v0.1.0 macOS arm64 archive
  gh api repos/simnv/sect/attestations/sha256:033028da65457fab4ad0c0820021615806495eb0e71bf013272043154ebd7c40
  # Inspect announce job and Scoop issues workflow
  sed -n '350,369p' .github/workflows/release.yml
  gh api repos/simnv/scoop-bucket/contents/.github/workflows/issues.yml --jq '.content' | base64 -d
  ```
  Real observed output:
  ```text
  {"message": "Not Found", "documentation_url": "https://docs.github.com/rest/repos/attestations#list-attestations", "status": "404"}
  gh: Not Found (HTTP 404)
  ```
  - `release.yml:350-369` declares `permissions: contents: write` and only runs `actions/checkout@v6`.
  - `zizmor` reports `artipacked` on `ci.yml:23, 37, 52` and `concurrency-limits` on `ci.yml` and `release.yml`.
  - `simnv/scoop-bucket/.github/workflows/issues.yml` grants `contents: write` on `issues: [opened, labeled]`.
- **Recommended fix**:
  1. Add `actions/attest-build-provenance` (pinned by SHA, with `id-token: write` and `attestations: write` scoped solely to an attestation step/job) on `artifacts/*.tar.xz` and `artifacts/*.zip` in `release.yml`.
  2. Remove the empty `announce` job (point `publish-winget` directly at `needs: [plan, host, publish-homebrew-formula]`), or drop `permissions: contents: write` and its checkout step.
  3. Add `persist-credentials: false` to all `actions/checkout` steps in `ci.yml`, and add `concurrency:` groups to `ci.yml` and `release.yml`.
  4. Disable or remove `issues.yml` in `simnv/scoop-bucket` if issue-driven auto-commits are not needed (since `excavator.yml` already handles scheduled updates).

---

### Low

#### L-1: XML declaration accepts WHATWG `replacement` encodings

- **Location**: `src/structured.rs:1042` (`xml_declared`)
- **Impact**:
  `src/encoding.rs:66` uses `Encoding::for_label_no_replacement` so WHATWG `replacement` encodings (`replacement`, `iso-2022-kr`, `hz-gb-2312`, `csiso2022kr`, etc.) are rejected cleanly as unknown encodings. `xml_declared` at `src/structured.rs:1042` instead calls `Encoding::for_label(value)`, which returns `Some(encoding_rs::REPLACEMENT)`. As a result:
  1. An untrusted XML file declaring `encoding="iso-2022-kr"` decodes its entire body to `U+FFFD` without reporting an unknown encoding error (silently returning exit code 1 if the prefilter misses, or a misleading `invalid XML: text outside the root element` error).
  2. When combined with `--output-encoding same -o json` across multiple files, the first XML file poisons `self.conversion_encoding` to `Some(REPLACEMENT)`, causing subsequent valid UTF-8 XML files to ASCII-escape non-ASCII characters (such as `é` -> `\u00e9`) because `round_trips` fails against `REPLACEMENT`.
- **Reproducer**:
  ```sh
  printf '<?xml version="1.0" encoding="iso-2022-kr"?><a/>\n' > /tmp/sect-sec-neon/repl1.xml
  printf '<?xml version="1.0" encoding="utf-8"?><a>café</a>\n' > /tmp/sect-sec-neon/repl2.xml
  ./target/release/sect -f xml a /tmp/sect-sec-neon/repl1.xml; echo "rc=$?"
  ./target/release/sect -f xml --output-encoding same -o json a /tmp/sect-sec-neon/repl1.xml /tmp/sect-sec-neon/repl2.xml
  ./target/release/sect -f xml --output-encoding same -o json a /tmp/sect-sec-neon/repl2.xml
  ```
  Real observed output:
  ```text
  # Single file: silent miss instead of unknown-encoding error
  rc=1

  # Pair with --output-encoding same: poisons second file's output encoding
  sect: /tmp/sect-sec-neon/repl1.xml:1:1: invalid XML: text outside the root element (use -f text to read it as text)
  {"a":"caf\u00e9"}

  # Second file alone: preserves UTF-8 properly
  {"a":"café"}
  ```
- **Recommended fix**:
  Change `Encoding::for_label(value)` to `Encoding::for_label_no_replacement(value)` at `src/structured.rs:1042`.

---

#### L-2: Implicit literal-length invariant in `Prefilter::decoded_has_literal` slice drain

- **Location**: `src/prefilter.rs:253`
- **Impact**:
  `out.drain(..out.len() - keep);` relies implicitly on `keep < FLUSH` (`65536`), which holds today only because `regex_syntax::hir::literal::Extractor::new()` defaults `limit_literal_len` to `100`. Unlike `yaml_folded_has_literal` (`src/prefilter.rs:203`), which defensively writes `out.drain(..out.len() - keep.min(out.len()))`, `decoded_has_literal` would panic (and abort under `panic = "abort"`) if `Extractor`'s literal length limit were ever raised above `FLUSH`.
- **Reproducer**:
  Code inspection of `src/prefilter.rs:203` vs `src/prefilter.rs:253`:
  ```rust
  // src/prefilter.rs:203 (defensive)
  out.drain(..out.len() - keep.min(out.len()));
  // src/prefilter.rs:253 (unchecked subtraction)
  out.drain(..out.len() - keep);
  ```
- **Recommended fix**:
  Change `src/prefilter.rs:253` to `out.drain(..out.len().saturating_sub(keep))` (or `keep.min(out.len())`).

---

#### L-3: Unflushed stdout before stderr error reporting and dropped secondary errors in `ignore::Error::Partial`

- **Location**:
  - `src/lib.rs:304-307, 392-395`
  - `src/walk.rs:162-168`
- **Impact**:
  1. On input I/O errors from stdin (`src/lib.rs:304`) or recursive walks (`src/lib.rs:392`), `report(...)` writes to stderr without first calling `sink.flush()` (unlike positional files at `src/lib.rs:444`), which can interleave buffered stdout lines after stderr diagnostics when both share a terminal or redirected stream.
  2. In `src/walk.rs:162-168`, `extract_error_parts` on `ignore::Error::Partial(errs)` extracts only `errs.first()`, silently dropping any additional errors bundled in the same `Partial` variant (for example, a malformed `.gitignore` alongside an unreadable directory).
- **Reproducer**:
  Code inspection of `src/lib.rs:304, 392` vs `src/lib.rs:444`, and `src/walk.rs:162-168`.
- **Recommended fix**:
  Call `let _ = sink.flush();` before `report(...)` at `src/lib.rs:304` and `392` (matching line 444), and report or join all elements of `ignore::Error::Partial(errs)` in `src/walk.rs:162-168`.

---

### Informational

#### I-1: Platform edge notes (Windows paths, Windows console encoding, POSIX `-r` open TOCTOU)

- **Location**: `src/lib.rs:350, 472-486`, `src/encoding/output.rs`, `Cargo.toml`
- **Impact**:
  1. **Windows `MAX_PATH`**: No Windows application manifest enabling `longPathAware` is embedded in `sect.exe` / `section.exe`, so paths longer than 260 characters without the `\\?\` prefix fail with OS path errors even on Windows 10/11 systems with LongPathsEnabled.
  2. **Windows console with non-UTF-8 `--output-encoding`**: `src/encoding/output.rs` writes raw encoded bytes to `io::stdout()`, which on a Windows console (`WriteConsoleW`) returns `InvalidData` for non-UTF-8 output encodings unless redirected to a file/pipe; `sect` catches and reports this as a write error (exit 2) without panicking.
  3. **POSIX `-r` TOCTOU**: `walk_dir` (`src/walk.rs:121`) filters entries via `dent.file_type().is_file()` (so FIFOs, sockets, devices, and symlinks are skipped), and `src/lib.rs:350` subsequently calls `File::open(&path)` without `O_NOFOLLOW`. If a local attacker with write access to a directory being scanned swaps a regular file for a symlink or FIFO between `readdir` and `open`, `sect` follows the symlink or blocks on the FIFO (standard for CLI tools such as `grep`/`rg`, noted for completeness).
- **Recommended fix**:
  No urgent action required; optionally embed a `longPathAware` Windows manifest for Windows builds and consider `O_NOFOLLOW` on Unix recursive opens if scanning untrusted shared directories is a target threat model.

---

#### I-2: Dependabot suppresses version PRs and does not cover hardcoded CI tool pins

- **Location**: `.github/dependabot.yml:9, 14`, `.github/workflows/release.yml:69, 385`
- **Impact**:
  `.github/dependabot.yml` sets `open-pull-requests-limit: 0` for both `cargo` and `github-actions`, which opens PRs only for GitHub Security Advisories and suppresses routine dependency/action version updates. Additionally, `cargo-dist v0.34.0` (`ci.yml:69`, `release.yml:69`) and `Komac 2.17.2` (`release.yml:385`) are hardcoded shell URLs not tracked by Dependabot.
- **Recommended fix**:
  Consider allowing a small number of `github-actions` version PRs once actions are pinned by SHA (H-5) so SHA pins stay current, and periodically check `cargo-dist` and `Komac` releases for security fixes.

---

#### I-3: Repository hygiene (public internal `.scratch/` reports and git author email)

- **Location**: `.scratch/` (49 files, ~655 KB), `docs/agents/`, git commit headers
- **Impact**:
  No secrets, API keys, private keys, or `/Users/...` local paths exist anywhere in the working tree or full 109-commit git history. Note that `.scratch/` (including internal review notes and local benchmark hardware info such as `Apple M5 Pro ... Darwin 27.2.0` in `.scratch/section-cli/reports/01-review-perf-neon.md:28`) and `docs/agents/` are tracked publicly in the git repo and included in GitHub's `source.tar.gz` (though properly excluded from the `crates.io` tarball by `Cargo.toml`'s `include` list). Commit headers contain the author's personal email (`Valeriy Simonov <simonov@gmail.com>`), which is normal for public open-source repos but noted for completeness.
- **Recommended fix**:
  No security action needed unless the maintainer prefers moving internal `.scratch/` review notes out of the public repository before future releases.

---

## What Was Checked and Found Clean

### 1. Memory Safety, `unsafe`, and Fuzzing (`src/`)

- **Zero `unsafe` in `sect-cli`**: `src/lib.rs:8` declares `#![forbid(unsafe_code)]`. No `memmap2` or `mmap` is used anywhere; all files are read via `std::fs::File` (`Read`), eliminating SIGBUS hazards on concurrent file truncation/modification.
- **Transitive `unsafe`**: Audited runtime dependencies; `unsafe` is confined to standard, widely audited low-level crates (`memchr`, `aho-corasick`, `encoding_rs`, `simdutf8`, `windows-sys`, `regex-automata`, `anstream`).
- **Deep nesting / stack overflow**: Tested 20,000–50,000 levels of nesting across JSON (`[`, `{`), YAML (flow `[`, `{`, block mappings/sequences), TOML (arrays, inline tables, dotted keys), and XML (`<a>...</a>`) with and without `-v` and `-o json/yaml/toml`. All parsers, `Value` dropping, and serializers are iterative; `-o` enforces `MAX_DEPTH = 128` cleanly with zero stack overflows.
- **XML entities / Billion Laughs**: Tested nested `<!ENTITY>` expansion ("Billion Laughs") on `./target/release/sect -f xml -o json`. Custom `<!ENTITY>` definitions are never expanded (`{"root":"&lol3;"}` emitted in O(N) time); only the 5 predefined XML entities and numeric character references are decoded.
- **JSON Lines streaming**: Verified `src/structured.rs:207-209` streams `-f jsonl` line-by-line rather than buffering the whole file in memory.
- **Regex compilation (`-F`, `--cisco`, limits)**: Tested pathological patterns (`a{1000000}`, `(a{1000}){1000}`, 300 nested parentheses, `--cisco` with 5,000 `_` tokens). All are bounded by `regex-automata`'s 10 MiB NFA size limit and `regex-syntax`'s 250 nesting limit, returning clean exit code 2 errors without panics or ReDoS.
- **Coverage-guided fuzzing (`cargo-fuzz` + `libFuzzer`, Rust `1.102.0-nightly`, `-Cdebug-assertions`)**: Built 6 fuzz targets in `/tmp/sect-sec-neon/fuzz_crate` asserting zero panics/aborts, `Selection::check` range invariants, prefilter soundness (valid inputs never lose matches), emitter safety, and `-o` conversion safety:

| Target | Runs | Duration | Exec/s | New Corpus Units | Peak RSS | Crashes / Failures |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `fuzz_yaml` | 1,938,767 | 121 s | 16,022 | 20,591 | 48 MB | **0** |
| `fuzz_toml` | 2,515,119 | 121 s | 20,786 | 13,931 | 43 MB | **0** |
| `fuzz_json` | 1,975,535 | 91 s | 21,709 | 13,462 | 40 MB | **0** |
| `fuzz_xml` | 1,566,998 | 91 s | 17,219 | 9,742 | 40 MB | **0** |
| `fuzz_pipeline` | 263,050 | 121 s | 2,173 | 10,915 | 52 MB | **0** |
| `fuzz_regex_text` | 152,394 | 91 s | 1,674 | 5,824 | 56 MB | **0** |
| **Total** | **8,411,863** | **636 s** | — | **74,565** | — | **0** |

### 2. File System & Stdin Handling

- Tested `-r` walk in `/tmp/sect-sec-neon/fstest` with symlinks, symlink loops, broken symlinks, FIFOs, Unix domain sockets, `chmod 000` files and directories, 120-level directory nesting, non-UTF-8 filenames, `-g` globs (including pathological `**/**/**/**/**/**/**/**/**x` and `.gitignore`/hidden-file interactions), and stdin sniff fallback after >16 KiB of broken YAML/XML.
- `walk_dir` (`src/walk.rs:86-139`) does not follow symlinks (`follow_links(false)` default), skips FIFOs/sockets/devices via `FileType::is_file()`, respects `.gitignore` and hidden files even when `-g` is set (via `filter_entry` rather than walker overrides), handles permission errors cleanly with exit code 2 while continuing, handles non-UTF-8 paths without panicking, and replays stdin prefix + remainder accurately after failed sniffing.

### 3. Dependencies, Licenses, and Build Scripts

- **`cargo audit --deny warnings`** (`cargo-audit 0.23.0`, RustSec DB 1,596 advisories, 55 crates in `Cargo.lock`): **0 vulnerabilities, 0 warnings**.
- **`cargo deny --config /tmp/sect-sec-neon/deny.toml check --show-stats`** (`cargo-deny 0.22.2`):
  - `advisories ok` (0 errors)
  - `bans ok` (0 errors; only lockfile duplicate is `syn 2.0.118` runtime via `serde_derive` vs `syn 3.0.10` dev-only via `thiserror-impl` -> `saphyr-parser`)
  - `licenses ok` (0 errors; all crates under permissive MIT / Apache-2.0 / BSD-3-Clause / Unicode-3.0 / Zlib / ISC licenses)
  - `sources ok` (0 errors; all 54 third-party crates sourced from `crates.io-index`)
- **`scripts/generate-third-party-notices.py --check`**: `THIRD_PARTY_NOTICES.md is up to date`.
- **Vendored test data license**: `tests/data/yaml-test-suite.LICENSE` is MIT License (Ingy döt Net, 2016–2020), compatible with `MIT OR Apache-2.0`.
- **Dependency `build.rs` audit**: Inspected all 12 build scripts across Cargo dependencies (`crossbeam-utils`, `encoding_rs`, `proc-macro2`, `quote`, `rustversion`, `serde`, `serde_core`, `serde_json`, `thiserror`, `zmij`, etc.); all perform standard `rustc` version/target feature probes with no network access or unexpected side effects.

### 4. CI, Release Pipeline, and Package Managers

- **`actionlint -verbose .github/workflows/ci.yml .github/workflows/release.yml`**: **0 errors**.
- **Tag validation & PR isolation**: `release.yml:47-60` validates `RELEASE_TAG` against `^v?[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$` under `LC_ALL=C` before running `dist plan`, and `release.yml` only triggers on tag pushes (never on `pull_request_target`). `ci.yml` runs with top-level `permissions: contents: read` and exposes no secrets to PR jobs.
- **Komac download integrity**: Verified `KOMAC_SHA256` (`b03b020eec98acfb0b53e284a6e21815b884be33de6785b97e7a120f0e748966`) at `release.yml:386` matches the official `russellbanks/Komac` `v2.17.2` Linux tarball (`komac-2.17.2-x86_64-unknown-linux-gnu.tar.gz`) and is checked with `sha256sum -c -` before extraction.
- **Manifest generator (`packaging/make-manifests.py`)**: Strictly validates `version`, `sha256` (64 hex chars), and `date` (`YYYY-MM-DD`) via `re.fullmatch` before writing JSON/YAML manifests.
- **Published `v0.1.0` checksums & downstream manifests**: Verified all 4 SHA-256 digests in `simnv/homebrew-tap` (`Formula/sect.rb`) and the Windows ZIP digest in `simnv/scoop-bucket` (`bucket/sect.json`) match `v0.1.0/sha256.sum` byte-for-byte. Verified `simnv/scoop-bucket/.github/workflows/excavator.yml` pins both `actions/checkout` and `ScoopInstaller/GithubActions` to full commit SHAs. Verified `microsoft/winget-pkgs` does not yet contain `manifests/s/simnv/sect` (404, matching `WINGET_ENABLED` gate).

### 5. Repository Hygiene & Secret Scanning

- **`gitleaks git -v --redact .`** (109 commits, 2.52 MB scanned): **0 leaks found**.
- **`gitleaks dir -v --redact .`** (33.44 MB scanned): **0 leaks found**.
- **Custom regex scan** across all tracked files and full git history for GitHub PATs (`ghp_`/`github_pat_`), AWS/private keys, JWTs, bearer tokens, `.env` files, and local `/Users/` paths: **0 matches**.
