# sect

`sect` (also installed as `section`) is a command-line filter modeled on the Cisco IOS `| section` output modifier for Linux, macOS, and Windows. It reads files or standard input and matches lines or structured keys and values against a regular expression. For plain text, `sect` prints the matching line and the deeper-indented lines below it. Use `-p` to include the parent section. For JSON, JSON Lines, YAML, TOML, and XML, `sect` prints the matched member and its entire subtree as the original source bytes, or converts the pruned selection to JSON, YAML, or TOML with `-o`.

## Demo

![sect on a Kubernetes manifest, a Cisco configuration, JSON and JSON Lines, and a speed comparison with rg and jq](docs/demo/demo.gif)

The demo shows, in this order:

1. Kubernetes manifests: the container that runs nginx, only the replicas and images as JSON with their paths, then with `-r` each container with a `:latest` image in a directory.
2. A Cisco configuration: the interfaces that are shut down, and the complete BGP block of one neighbor.
3. JSON and JSON Lines: each stopped server as it is in the file and as YAML, then the complete log records with level `error`.
4. Speed: a 944 MB configuration against `rg`, and a 238 MB JSON file against `jq`. The `jq` command selects the same records.

The demo files are in `docs/demo/data`. To render the GIF again with [vhs](https://github.com/charmbracelet/vhs), run `sh docs/demo/render.sh`.

## Install

Every package installs two identical binaries: `sect` and `section`.

### Shell installer (Linux and macOS)

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/simnv/sect/releases/latest/download/sect-cli-installer.sh | sh
```

### PowerShell installer (Windows)

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/simnv/sect/releases/latest/download/sect-cli-installer.ps1 | iex"
```

### Homebrew (macOS and Linux)

Homebrew 6.0 and later runs the code of a third-party tap only after you trust it:

```sh
brew tap simnv/tap
brew trust --formula simnv/tap/sect
brew install simnv/tap/sect
```

### winget (Windows)

```powershell
winget install simnv.sect
```

### Scoop (Windows)

```powershell
scoop bucket add simnv https://github.com/simnv/scoop-bucket
scoop install simnv/sect
```

### Pre-built archives

Download release archives for Linux (`x86_64` and `aarch64` musl), macOS (`arm64` and `x86_64`), and Windows (`x86_64` MSVC) from `https://github.com/simnv/sect/releases`.

### Cargo

Requires Rust 1.88 or later:

```sh
cargo install sect-cli
```

## Tour

### YAML, TOML, and XML

Given `compose.yml`:

<!-- example-file: compose.yml -->
```yaml
services:
  # Web frontend
  web:
    image: nginx:1.27
    ports:
      - "8080:80"
  # Primary database
  db:
    image: postgres:17
    environment:
      POSTGRES_DB: app
```

Select the parent service block, keeping original indentation and leading comments:

<!-- example-run -->
```sh
sect -p postgres compose.yml
```

```yaml
  # Primary database
  db:
    image: postgres:17
    environment:
      POSTGRES_DB: app
```

Given `config.toml`:

<!-- example-file: config.toml -->
```toml
[server]
host = "0.0.0.0"
port = 8080

[server.tls]
cert = "/etc/ssl/app.pem"

[logging]
level = "info"
```

Selecting a TOML table includes its sub-tables:

<!-- example-run -->
```sh
sect -k server config.toml
```

```toml
[server]
host = "0.0.0.0"
port = 8080
[server.tls]
cert = "/etc/ssl/app.pem"
```

Given `app.xml`:

<!-- example-file: app.xml -->
```xml
<config>
  <cache name="redis" port="6379">
    <timeout>5s</timeout>
  </cache>
  <metrics enabled="false"/>
</config>
```

Match an attribute value and select its enclosing element (`-p`):

<!-- example-run -->
```sh
sect -p redis app.xml
```

```xml
  <cache name="redis" port="6379">
    <timeout>5s</timeout>
  </cache>
```

### Indented text

Given `router.cfg`:

<!-- example-file: router.cfg -->
```text
interface GigabitEthernet0/0
 description uplink
 ip address 192.0.2.1 255.255.255.0
!
interface GigabitEthernet0/1
 description mgmt
 ip address 198.51.100.1 255.255.255.0
!
router bgp 65001
 neighbor 192.0.2.2 remote-as 65002
 address-family ipv4 unicast
  neighbor 192.0.2.2 activate
 exit-address-family
```

Select every `interface` section:

<!-- example-run -->
```sh
sect '^interface' router.cfg
```

```text
interface GigabitEthernet0/0
 description uplink
 ip address 192.0.2.1 255.255.255.0
interface GigabitEthernet0/1
 description mgmt
 ip address 198.51.100.1 255.255.255.0
```

Select the parent section (`-p`) of a nested line:

<!-- example-run -->
```sh
sect -p mgmt router.cfg
```

```text
interface GigabitEthernet0/1
 description mgmt
 ip address 198.51.100.1 255.255.255.0
```

Select the top-level section (`-t`) with line numbers (`-n`; `:` marks matching lines, `-` marks context lines):

<!-- example-run -->
```sh
sect -tn activate router.cfg
```

```text
9-router bgp 65001
10- neighbor 192.0.2.2 remote-as 65002
11- address-family ipv4 unicast
12:  neighbor 192.0.2.2 activate
13- exit-address-family
```

Use Cisco regex boundary syntax (`--cisco`). An underscore matches line boundaries, spaces, commas, braces and parentheses, but not square brackets.

<!-- example-run -->
```sh
sect --cisco router_bgp_65001 router.cfg
```

```text
router bgp 65001
 neighbor 192.0.2.2 remote-as 65002
 address-family ipv4 unicast
  neighbor 192.0.2.2 activate
 exit-address-family
```

Filter lines inside selected sections with `--include` or `--exclude` (use `-e` for the section pattern when combining with line-filter options):

<!-- example-run -->
```sh
sect -e '^interface' --exclude description router.cfg
```

```text
interface GigabitEthernet0/0
 ip address 192.0.2.1 255.255.255.0
interface GigabitEthernet0/1
 ip address 198.51.100.1 255.255.255.0
```

### JSON and JSON Lines

Given `service.json`:

<!-- example-file: service.json -->
```json
{
  "http": {
    "port": 8080,
    "tls": {
      "enabled": true,
      "cert": "/etc/ssl/app.pem"
    }
  },
  "database": {
    "host": "db.internal",
    "port": 5432
  }
}
```

Match a key (`-k`) and print its original source lines:

<!-- example-run -->
```sh
sect -k tls service.json
```

```text
    "tls": {
      "enabled": true,
      "cert": "/etc/ssl/app.pem"
    }
```

Match a scalar value (`-V`) and select its parent member (`-p`):

<!-- example-run -->
```sh
sect -V -p 5432 service.json
```

```text
  "database": {
    "host": "db.internal",
    "port": 5432
  }
```

Given `events.jsonl`:

<!-- example-file: events.jsonl -->
```jsonl
{"level":"info","service":"api","msg":"started"}
{"level":"error","service":"worker","error":{"code":504,"msg":"timeout"}}
```

Select the top-level member matching `timeout` in each JSON Lines record:

<!-- example-run -->
```sh
sect -t timeout events.jsonl
```

```text
"error":{"code":504,"msg":"timeout"}
```

Print each complete record that holds a match with `-w` (`-v -w` prints the records without one):

<!-- example-run -->
```sh
sect -w worker events.jsonl
```

```text
{"level":"error","service":"worker","error":{"code":504,"msg":"timeout"}}
```

### Conversion with `-o`

Use `-o json`, `-o yaml`, or `-o toml` to emit a pruned document containing each selected member at its original path.

Convert a selected JSON member to YAML:

<!-- example-run -->
```sh
sect -k tls -o yaml service.json
```

```yaml
http:
  tls:
    enabled: true
    cert: "/etc/ssl/app.pem"
```

Convert a selected YAML block to pretty-printed JSON:

<!-- example-run -->
```sh
sect -p postgres -o json --pretty compose.yml
```

```json
{
  "services": {
    "db": {
      "image": "postgres:17",
      "environment": {
        "POSTGRES_DB": "app"
      }
    }
  }
}
```

Convert a selected JSON Lines record to pruned JSON:

<!-- example-run -->
```sh
sect -t timeout -o json events.jsonl
```

```json
{"error":{"code":504,"msg":"timeout"}}
```

Convert a selected JSON member to TOML:

<!-- example-run -->
```sh
sect -k http -o toml service.json
```

```toml
[http]
port = 8080
[http.tls]
enabled = true
cert = "/etc/ssl/app.pem"
```

## Usage and options

```text
sect [OPTIONS] PATTERN [FILE...]
sect [OPTIONS] (-e PATTERN | --begin RE | --until RE | --include RE | --exclude RE)... [FILE...]
```

With no `FILE`, or `FILE` `-`, `sect` reads stdin (with `-r` and no `FILE`, it walks `.`). When `-e` or any of `--begin`, `--until`, `--include`, or `--exclude` is present, all positional arguments are treated as `FILE` operands.

Patterns use Rust `regex` syntax over bytes (no backreferences or lookaround). `-i`, `-F`, and `--cisco` apply to every pattern in the run.

**Patterns**

- `-e, --regexp RE`: Section pattern. Repeatable; a line or member matches if any pattern matches.
- `-i, --ignore-case`: Match without case. Default is case-sensitive.
- `-F, --fixed-strings`: Treat patterns as literal strings. Cannot be combined with `--cisco`.
- `--cisco`: Cisco regex dialect: `_` matches start/end of line, space, comma, `{`, `}`, `(`, `)`. `\_` is literal `_`.

**Selection**

- `-p, --parent[=N]`: Select the ancestor section `N` levels up (1 to 255; default 1). Forms: `-p`, `-pp`, `-p2`, `--parent=2`.
- `-t, --top`: Select the top-level section containing each match. Overrides `-p`.
- `-v, --invert`: Print everything except the selected sections.
- `-c, --count`: Print only the count of selected sections (or output lines with `-v` or no section pattern).

**Range and line filters**

- `--begin RE`: Drop all lines before the first line matching `RE`.
- `--until RE`: Stop after the first line matching `RE` (that line is printed).
- `--include RE`: After section selection, keep only lines matching `RE`. Repeatable.
- `--exclude RE`: After section selection, drop lines matching `RE`. Repeatable.

**Text input and output**

- `-n, --line-number`: Prefix each line with its 1-based input line number (`N:` for matches, `N-` for other lines).
- `--tab-width N`: Tab width for indentation, 1 to 255 (default 4).
- `--line-buffered`: Flush stdout after each line.

**Structured formats**

- `-f, --format FMT`: Input format: `auto` (default), `text`, `json`, `jsonl`, `yaml`, `toml`, or `xml`.
- `-k, --key`: Structured formats: match only keys (element/attribute names in XML).
- `-V, --value`: Structured formats: match only scalar values. Cannot be combined with `-k`.
- `--strict`: Structured formats: validate every document and JSON Lines record without skipping non-matching ones.
- `-w, --whole`: JSON Lines: print the complete record (source line) that holds a selection, one time for each record. With `-v`, print the records with no selection; with `-c`, count records; with `-o`, convert the complete record. A blank line is not a record. With `-f auto`, one JSON value on one line is a stream of one record, and an empty input is a stream of no record. Other formats and text: an error.
- `-o, --output FMT`: Structured formats: convert the pruned selection to `json`, `yaml`, or `toml`.
- `--pretty`: With `-o json`: indent a single document by two spaces (default on a terminal). Streams always use compact JSON, one document per line.
- `--compact`: With `-o json`: compact single-line output (default when piped or streaming).

**Files**

- `-r, --recursive`: Walk directory operands in sorted path order. Obeys `.gitignore`; skips hidden and binary files, symbolic links, and special files. Each file opens without following a symbolic link and without blocking on a FIFO, and `sect` reads it only if the opened handle is a regular file. On Windows, a link (reparse point) is not followed; another reparse point (for example a cloud file) opens a second time by name.
- `-g, --glob GLOB`: With `-r`: include or exclude (`!GLOB`) paths. Repeatable.
- `-l, --files-with-matches`: Print only the names of files with a selection.
- `--no-filename`: Suppress `==> FILE <==` headers and `FILE:` count prefixes.

**Color and encoding**

- `--color WHEN`: Color output: `auto` (default), `always`, or `never`. Respects `NO_COLOR`.
- `--encoding ENC`: Input encoding: `auto` (default), `list`, or a WHATWG encoding name.
- `--output-encoding ENC`: Output encoding: a WHATWG encoding name, or `same` for the input encoding.

**Other**

- `-h, --help`: Print help and exit.
- `--version`: Print version and exit.
- `--third-party-notices`: Print third-party license texts and exit.

Stages run in fixed order: range (`--begin`/`--until`), section selection (`PATTERN`/`-e` with `-p`/`-t`/`-v`), line filters (`--include` then `--exclude`), and count (`-c`).

## Format detection

With `-f auto` (the default), `sect` determines the input format in three steps:

1. **Range options**: `--begin` or `--until` forces `text` (combining them with an explicit structured `-f` is a usage error).
2. **File extension**: `.json` (or JSON Lines if multiple complete values appear on separate lines), `.jsonl`/`.ndjson`, `.yaml`/`.yml`, `.toml`, and `.xml`. Files ending in `.md`, `.markdown`, `.mdx`, `.txt`, or `.log` are treated as text without sniffing.
3. **Content sniff**: stdin and files with no extension or an unrecognized extension are sniffed for up to 16 KiB. Only strong evidence selects a structured format, such as a complete JSON value or a recognizable XML declaration or start tag. YAML detection needs an opening `---` followed by a mapping line, which may be on a sequence item. After each `---`, the next line that is not blank or a comment must be a mapping line or a block sequence item. If the evidence is missing, `sect` treats the input as text from the first byte.

If a sniff picks JSON, YAML, or XML and parsing fails, byte-exact mode falls back to text from the first byte. JSON Lines does not fall back, nor does an explicitly named or extension-selected format. Conversion does not use this parse-error fallback. Without `--strict`, `sect` may skip parsing a document or record that cannot match, and a non-strict `-l` can leave errors after a qualifying match unreported. Reported syntax errors show `FILE:LINE:COL` and set exit code 2. Use `--strict` to validate all structured documents and records.

## Encodings

By default (`--encoding auto`), `sect` detects UTF-16 LE/BE byte-order marks and decodes them to UTF-8, skips a leading UTF-8 BOM, and leaves all other input on the raw byte path (copying original bytes and CRLF endings unchanged).

Pass `--encoding NAME` to decode legacy encodings using the WHATWG Encoding Standard (`encoding_rs`, compiled into the binary with no system `iconv` dependency). Run `sect --encoding list` to print all supported names and aliases (`utf-8`, `utf-16le`, `utf-16be`, `windows-1251`, `cp866`, `koi8-r`, `iso-8859-1`, `shift_jis`, `gbk`, and others). Invalid input byte sequences decode to `U+FFFD`, except for an incomplete UTF-16 code unit at EOF. That is an error with exit code 2, and any output from the valid prefix remains.

Pass `--output-encoding NAME` to encode stdout in `NAME`, or `same` to keep the input encoding (preserving BOM presence for round-trips). Unrepresentable characters become `?` in byte-exact output. When converting to JSON, YAML, or TOML, quoted keys and values use Unicode escapes for characters that would be lost or changed by the output encoding.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | At least one line, section, or converted document was selected (for `-c`, count > 0). |
| `1` | Nothing was selected. |
| `2` | Usage error, unreadable file, or parse error. |

With multiple files, exit code is `2` if any error occurred, otherwise `0` if any file had a selection, otherwise `1`. Closing stdout early (for example `sect pattern file | head -1`) exits quietly with code `0`.

## Terminal safety

File names in `==> FILE <==` headers, `FILE:COUNT` lines, and `-l` lists, and all messages on stderr, show control characters as escapes: C0 controls and DEL as `\x1b`, C1 controls as `\u{9b}`, and a byte from 0x80 to 0x9F that is not part of a UTF-8 character as `\x9b`. A file name with a line feed shows `\x0a`, so one name is always one line.

The selected content stays byte-exact, as in `grep` and `rg`: if a file holds terminal escape sequences, `sect` writes them to the terminal. To read untrusted input on a terminal, send the output through a filter that shows control characters, for example `sect PATTERN FILE | cat -v` or `less` (without `-R`).

## Speed notes

`sect` operates directly on byte slices, uses `memchr` for line boundaries, compiles one matcher per run, and writes through a large buffered locked stdout. Structured modes apply a sound literal prefilter that skips parsing documents or JSON Lines records that cannot match (`--strict` disables skipping).

Memory use has no fixed limit. `sect` reads in chunks of 256 KiB, and the worst case for each mode is:

- Text (default, `-v`, the range and line filters): one chunk, plus the longest line (the buffer grows until it holds a complete line), plus a run of blank lines inside an open section (they wait until the next line with text shows if the section continues).
- `-p` and `-t`: the same, plus the current top-level block.
- JSON Lines: one chunk, plus the longest record. A `.json` file that holds JSON Lines is read to the end first.
- JSON, YAML, TOML, and XML: the whole input. With `-o`, also the selection and the tree that is converted.
- Decoded input (UTF-16, `--encoding`): also a decoded copy of the data that is held.

For unattended use on input that you do not trust, set a memory limit outside `sect`, for example with `ulimit -v` or a container limit.

To measure throughput, start-up time, and peak RSS on your own hardware in normal power mode, build the release binary and run the benchmark gate scripts:

```sh
cargo build --release
python3 scripts/make-gate-inputs.py /tmp/sect-bench
python3 scripts/gates.py /tmp/sect-bench
```

To benchmark structured formats (JSON, JSON Lines, YAML, TOML, XML):

```sh
python3 scripts/make-structured-inputs.py /tmp/sect-structured
python3 scripts/structured-bench.py /tmp/sect-structured
```

## Licence

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

Dependency license texts are in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES), included in the release archives. After installing, run `sect --third-party-notices` to read the same notices from the binary.
