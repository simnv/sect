# Releasing

How to make the first public release, and what happens for each release after it.

## Channels

| Channel | Source | Update for a new release |
|---|---|---|
| GitHub Releases, shell and PowerShell installers | `release.yml` (dist) | Automatic |
| Homebrew | `simnv/homebrew-tap` | Automatic: the `publish-homebrew-formula` job pushes `Formula/sect.rb` |
| Scoop | `simnv/scoop-bucket` | Automatic: the excavator job of the bucket reads `checkver` and `autoupdate` every 4 hours |
| winget | `microsoft/winget-pkgs`, identifier `simnv.sect` | Automatic after the first version: the `publish-winget` job |
| crates.io | crate `sect-cli` | Manual: `cargo publish` |

`packaging/make-manifests.py VERSION SHA256 DATE OUTDIR` writes the Scoop manifest and the winget manifests for a release. `SHA256` is the hash of `sect-cli-x86_64-pc-windows-msvc.zip`. Do not use `komac update` for this package: Komac 2.17 drops `PortableCommandAlias`, and without it winget installs no `sect` and `section` commands.

## Release controls

Create a GitHub Environment named `release` before enabling the Homebrew and winget publishing jobs. Restrict its deployments to release tags and configure required reviewers if available. Store `HOMEBREW_TAP_TOKEN` and `WINGET_TOKEN` as secrets in that environment, not as repository secrets. The tap token is used only for the final push, after checkout, `brew update`, and `brew style`. The winget token is used only to submit the generated manifest.

Before publishing to GitHub Releases, the workflow attests the build archives, shell and PowerShell installers, Homebrew formula, and `sha256.sum`. To verify a downloaded asset, run `gh attestation verify PATH --repo simnv/sect`.

## Updating the workflow pins

The workflows install the pinned dist version from upstream release archives. When updating it, verify the upstream archive digests and update all five runner SHA-256 pins in `release.yml`, the Linux x64 pin in `ci.yml`, and `cargo-dist-version` in `dist-workspace.toml` together. The release host verifies its own download before executing it. GitHub Actions references are pinned by commit SHA with the source ref in a comment. Dependabot opens a small number of update PRs for those pins.

The checked-in release workflow is maintained by hand. To use a fresh generated workflow as a reference, work in a disposable checkout, remove `allow-dirty = ["ci"]` only there, and run `dist generate --mode ci`. Port the needed changes back without overwriting the validated tag handling, pinned downloads and actions, permissions, attestation step, concurrency limits, or publishing environment. Run `dist generate --check`, `dist plan`, `actionlint`, and `uvx --from zizmor zizmor --persona=pedantic .github/workflows` after updating it.

## First public release

Do the steps in this order. Steps 3 and 6 need tokens: create them yourself and give them to `gh secret set`, which reads the value without showing it.

1. Set the version and the date:
   - In `Cargo.toml`, set `version = "0.1.0"`.
   - In `CHANGELOG.md`, change `## 0.1.0 (unreleased)` to `## 0.1.0 (YYYY-MM-DD)`.
   - Commit and push.
2. Delete the test prerelease:

   ```sh
   gh release delete v0.1.0-rc.1 --repo simnv/sect --cleanup-tag --yes
   ```

3. Create the Homebrew tap and its token:

   ```sh
   gh repo create simnv/homebrew-tap --public --add-readme --description "Homebrew tap for sect"
   ```

   Create a fine-grained personal access token with access to `simnv/homebrew-tap` only, and the permission "Contents: Read and write". Then:

   ```sh
   gh secret set HOMEBREW_TAP_TOKEN --repo simnv/sect --env release
   ```

4. Make the repository public:

   ```sh
   gh repo edit simnv/sect --visibility public --accept-visibility-change-consequences
   ```

5. Tag and push the release, then watch the run:

   ```sh
   git tag v0.1.0 && git push origin v0.1.0
   gh run watch --repo simnv/sect
   ```

   Check that the release has five archives and that `simnv/homebrew-tap` has `Formula/sect.rb`.

6. Create the Scoop bucket from the official template:

   ```sh
   gh repo create simnv/scoop-bucket --public --template ScoopInstaller/BucketTemplate --clone
   ```

   - In `bin/auto-pr.ps1`, set the upstream to `simnv/scoop-bucket:master` (the template branch is `master`).
   - Write the first manifest and commit it as `bucket/sect.json`:

     ```sh
     gh release download v0.1.0 --repo simnv/sect --pattern '*windows-msvc.zip.sha256' --dir /tmp/sect-rel
     python3 packaging/make-manifests.py 0.1.0 "$(cut -d ' ' -f 1 /tmp/sect-rel/*.sha256)" YYYY-MM-DD /tmp/sect-manifests
     mkdir -p scoop-bucket/bucket
     cp /tmp/sect-manifests/scoop/sect.json scoop-bucket/bucket/sect.json
     ```

   - GitHub registers a workflow that has no push trigger only after a commit changes its file. Change `.github/workflows/excavator.yml` one time (for example, add a comment), then start it: `gh workflow run excavator.yml --repo simnv/scoop-bucket`.

7. Send the first winget version. Create a classic personal access token with the scope `public_repo` (Komac needs a classic token). Give it to the release job and to the local Komac (both read the value without showing it):

   ```sh
   gh secret set WINGET_TOKEN --repo simnv/sect --env release
   komac token update
   gh repo fork microsoft/winget-pkgs --clone=false --default-branch-only
   komac submit --yes /tmp/sect-manifests/winget/manifests/s/simnv/sect/0.1.0
   ```

   `komac submit` needs the fork `simnv/winget-pkgs` (only `komac new` and `komac update` make it). It opens a pull request from the fork. The validation pipeline installs the package on a Windows test machine (30 minutes to a few hours); then a moderator merges it. When the pull request is merged, turn on the release job:

   ```sh
   gh variable set WINGET_ENABLED --body true --repo simnv/sect
   ```

8. Publish the crate: remove `publish = false` from `Cargo.toml`, then run `cargo publish --dry-run` and `cargo publish`.
9. Test each channel on a clean machine: Homebrew on macOS and Linux; winget, Scoop and the PowerShell installer on Windows.

## After the repository is public

Dependabot opens security pull requests for all severities. To limit them to high and critical, add a custom auto-triage rule in the repository settings (Advanced Security, Dependabot rules). For a public repository this is free. A rule that opens pull requests works only when Dependabot security updates are off.
