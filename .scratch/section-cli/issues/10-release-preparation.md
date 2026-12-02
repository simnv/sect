# 10: Release preparation

Status: ready-for-agent
Milestone: M4
Owner: agy neon high

## Goal

Make the repository ready for publication, with no publication. The repository is local and private: no remote, no push, no `cargo publish`, no account action. The user publishes later.

## Scope

- `README.md`: what the tool is (one paragraph), install (placeholders for the release URL), a short tour with real examples, the option table, format detection, encodings, exit codes, speed notes without absolute numbers that were measured in low power mode (say how to run `scripts/gates.py`), prior art (`auerswal/section`, named and credited), licence. Each example in the README must be run against `target/release/sect` and its output copied exactly; add a test or a script that checks the README examples so that they cannot go stale.
- `LICENSE-MIT` and `LICENSE-APACHE` (standard texts; copyright holder: Valeriy Simonov, year 2026). `Cargo.toml`: `license = "MIT OR Apache-2.0"` is set; add `repository`, `readme`, `keywords`, `categories`, `rust-version` (the lowest version that builds: find it), `include` (so that `.scratch/`, `scripts/`, large test data are not in the crate package). Leave `publish = false`; the user removes it at publication. Use the placeholder `https://github.com/OWNER/sect` for the repository URL and list each placeholder in the report.
- Check the third-party notices: the vendored `tests/data/yaml-test-suite.txt` has its licence file; list the licences of all dependencies (`cargo tree` and the crate metadata) and say if one is not compatible with `MIT OR Apache-2.0`.
- `cargo-dist`: add the configuration for Linux musl (x86_64, aarch64), macOS (arm64, x86_64) and Windows MSVC (x86_64), with shell and PowerShell installers, a Homebrew formula (tap placeholder `OWNER/homebrew-tap`), and the generated GitHub release workflow file. If `cargo-dist` is not installed, install it with `cargo install` or `cargo binstall` in your user cargo directory. The package must install both binaries, `sect` and `section`. Do not run a release.
- A Scoop manifest template under `packaging/scoop/sect.json` with placeholders for the version, URL and hash, and a note in the README.
- A CI workflow file `.github/workflows/ci.yml`: build, test, clippy with warnings denied, fmt check on Linux, macOS and Windows. It cannot run now; make it correct by reading, and keep test threads small.
- `--help` text: read it as a user. Report unclear or wrong lines; fix only wording, not behavior. Check that each option of spec section 3 is in the help and in the README.
- `CHANGELOG.md` with one entry `0.1.0 (unreleased)`.
- Cross-compile checks that can run here: `cargo check --target x86_64-pc-windows-msvc --all-targets`, and `cargo check` for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` after `rustup target add`. Report the results. A C dependency that breaks a musl or MSVC build is a finding to report.

## Constraints

- Do not change behavior, and do not edit files under `src/` except help text wording. Other workers are changing `src/` now.
- Do not edit `.scratch/section-cli/spec.md`.
- No network publication of any kind. No git remote. No push.

## Done when

`cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` and `cargo package --list` (with `publish` set to true only for that check, then set back) are clean; the README example check passes; the work is committed on the worktree branch. The report lists: files added, placeholders, dependency licences, cross-compile results, help text findings, and each step the user must do to publish (GitHub repository, secrets, tap repository, crates.io, winget).

## Comments
