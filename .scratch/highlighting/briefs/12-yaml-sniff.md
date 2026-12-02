Make piped YAML without a `---` document mark (for example `kubectl get deploy web -o yaml | sect ...`) select YAML mode in `sect` (Rust CLI, repo root = your worktree, branched from current main), and fix the highlighting detection that now colors it as Markdown.

Problem (reproduce first): `cat docs/demo/data/kubectl/deploy.yaml | COLORTERM=truecolor target/release/sect -p -V statsd --highlight always | cat -v`. The format is text (product spec 6 accepts YAML only after a `---` mark), and the highlighting detection picks `markdown` because `- name:` lines score as list markers, so every line gets one code color. The same file as an argument (`.yaml` extension) gives YAML mode and correct colors.

Read first: `.scratch/section-cli/spec.md` section 6 (format detection) and 7 (YAML), `src/detect.rs` (the sniff), `src/yaml.rs` and `src/yaml/`, `.scratch/highlighting/spec.md` 5.2 (syntax detection), `src/highlight/registry.rs` and `registry/markdown.rs` (Markdown score).

User decision (2026-12-02): detect YAML for the format. Deliver:

1. Sniff rule for YAML without a document mark. Design a rule with strong evidence, for example: the window (up to 16 KiB, complete lines only; an unfinished structure at the window end is not an error) parses with the existing YAML engine without error as one block mapping at the root, with at least 3 keys at column 0, no tab indentation, and no sign of aligned "key:   value" text (several keys whose value starts after 2 or more spaces, as in `kubectl describe` output). You may change the details, but the rule must pass both corpora below. Update product spec 6 with the exact rule.
2. Corpora as tests (synthetic, written by you, no real names or addresses):
   - Must detect YAML: `kubectl get <kind> -o yaml` (one object, and a `List` with `items:`), `helm get values`, `docker compose config`, a GitHub Actions workflow, an Ansible playbook (starts with `- name:`, a sequence root: decide and document whether a sequence root qualifies), a Kubernetes manifest with comments at the top.
   - Must stay text: `kubectl describe pod` and `describe node` output, Cisco IOS and Junos and VRP configs, `show` command output, syslog and app logs with `key: value`, INI files, Markdown with front matter? (decide: a Markdown file with `---` front matter is already YAML today? check and document), HTTP headers, `.env` files, Java properties, email headers.
3. Highlighting detection (spec 5.2): text that is YAML-shaped but stays text (for example with `--begin`, or a window that fails the sniff) must get the YAML syntax by score, and Markdown must need real Markdown evidence (headings, fences, links, emphasis), not only `- ` list lines. Add detection tests for both directions.
4. After the change, `kubectl get deploy web -o yaml | sect -p -V statsd` must give the same output (bytes and colors) as the same file with a `.yaml` name. Add this as a CLI test.
5. Update the README where it describes format detection and the kubectl pipe example (the example output stays valid; check it), and CHANGELOG (an `## Unreleased` entry).

Constraints: no `unsafe`, no new dependency. The sniff must stay cheap: it runs only on input without an extension decision and reads at most 16 KiB; measure start-up and the M1/M2 gates (no change allowed with `--highlight never`). Linear time on hostile input in the window. At most 4 heavy jobs (`cargo test -j 4`). `cargo test` (PTY tests included), clippy -D warnings, fmt --check, notices --check clean. ASD-STE100 for docs and comments. Commit on your branch with clear messages, no Co-Authored-By lines. Push your branch to origin (`git push -u origin <branch>`) and watch its CI with `gh run watch --repo simnv/sect`; all three OS must pass. Do not merge to main.

Report (in worker_done): commits, the final sniff rule, the corpus results, decisions (sequence root, front matter), the gate numbers, the CI run URL.
Placement: this machine (local), the user named it.
