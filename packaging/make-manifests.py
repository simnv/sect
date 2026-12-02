"""Writes the Scoop manifest and the winget manifests for one release.

usage: python3 packaging/make-manifests.py VERSION SHA256 DATE OUTDIR

VERSION  release version without "v", for example 0.1.0
SHA256   SHA-256 of sect-cli-x86_64-pc-windows-msvc.zip of that release
DATE     release date, YYYY-MM-DD
OUTDIR   output directory; the script writes OUTDIR/scoop/sect.json and
         OUTDIR/winget/manifests/s/simnv/sect/VERSION/*.yaml

The winget manifests are written here and not by "komac update", because
komac 2.17 drops PortableCommandAlias, and sect.exe and section.exe need it.
"""

import json
import re
import sys
from pathlib import Path

REPO = "https://github.com/simnv/sect"
ZIP = "sect-cli-x86_64-pc-windows-msvc.zip"
IDENTIFIER = "simnv.sect"
SCHEMA = "1.28.0"
DESCRIPTION = "Cisco-style section filter for text, JSON, YAML, TOML and XML"
LONG_DESCRIPTION = (
    "sect (also installed as section) works like the Cisco IOS | section filter. "
    "It prints each line that matches a pattern with the deeper-indented lines "
    "below it. For JSON, JSON Lines, YAML, TOML and XML it prints the matched "
    "member with its subtree as the original bytes, or converts the selection "
    "to JSON, YAML or TOML."
)
TAGS = ["cli", "cisco", "section", "grep", "json", "yaml", "toml", "xml", "filter", "rust"]


def scoop(version: str, sha256: str) -> str:
    manifest = {
        "version": version,
        "description": DESCRIPTION,
        "homepage": REPO,
        "license": "MIT|Apache-2.0",
        "architecture": {
            "64bit": {
                "url": f"{REPO}/releases/download/v{version}/{ZIP}",
                "hash": sha256.lower(),
            }
        },
        "bin": ["sect.exe", "section.exe"],
        "checkver": {"github": REPO},
        "autoupdate": {
            "architecture": {
                "64bit": {
                    "url": f"{REPO}/releases/download/v$version/{ZIP}",
                    "hash": {"url": "$url.sha256"},
                }
            }
        },
    }
    return json.dumps(manifest, indent=4) + "\n"


def winget(version: str, sha256: str, date: str) -> dict[str, str]:
    head = "# yaml-language-server: $schema=https://aka.ms/winget-manifest.{kind}." + SCHEMA + ".schema.json\n\n"
    common = f"PackageIdentifier: {IDENTIFIER}\nPackageVersion: {version}\n"
    tags = "".join(f"- {t}\n" for t in TAGS)
    return {
        f"{IDENTIFIER}.yaml": head.format(kind="version")
        + common
        + f"DefaultLocale: en-US\nManifestType: version\nManifestVersion: {SCHEMA}\n",
        f"{IDENTIFIER}.installer.yaml": head.format(kind="installer")
        + common
        + "InstallerType: zip\n"
        + "NestedInstallerType: portable\n"
        + f"ReleaseDate: {date}\n"
        + "Installers:\n"
        + "- Architecture: x64\n"
        + "  NestedInstallerFiles:\n"
        + "  - RelativeFilePath: sect.exe\n"
        + "    PortableCommandAlias: sect\n"
        + "  - RelativeFilePath: section.exe\n"
        + "    PortableCommandAlias: section\n"
        + f"  InstallerUrl: {REPO}/releases/download/v{version}/{ZIP}\n"
        + f"  InstallerSha256: {sha256.upper()}\n"
        + f"ManifestType: installer\nManifestVersion: {SCHEMA}\n",
        f"{IDENTIFIER}.locale.en-US.yaml": head.format(kind="defaultLocale")
        + common
        + "PackageLocale: en-US\n"
        + "Publisher: simnv\n"
        + "PublisherUrl: https://github.com/simnv\n"
        + f"PublisherSupportUrl: {REPO}/issues\n"
        + "PackageName: sect\n"
        + f"PackageUrl: {REPO}\n"
        + "License: MIT OR Apache-2.0\n"
        + f"LicenseUrl: {REPO}/blob/main/LICENSE-MIT\n"
        + f"ShortDescription: {DESCRIPTION}\n"
        + f"Description: {LONG_DESCRIPTION}\n"
        + "Moniker: sect\n"
        + "Tags:\n"
        + tags
        + f"ReleaseNotesUrl: {REPO}/releases/tag/v{version}\n"
        + f"ManifestType: defaultLocale\nManifestVersion: {SCHEMA}\n",
    }


def main() -> None:
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    version, sha256, date, outdir = sys.argv[1:]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?", version):
        sys.exit(f"bad version: {version}")
    if not re.fullmatch(r"[0-9A-Fa-f]{64}", sha256):
        sys.exit(f"bad SHA-256: {sha256}")
    if not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", date):
        sys.exit(f"bad date: {date}")
    out = Path(outdir)
    (out / "scoop").mkdir(parents=True, exist_ok=True)
    (out / "scoop" / "sect.json").write_text(scoop(version, sha256))
    wdir = out / "winget" / "manifests" / "s" / "simnv" / "sect" / version
    wdir.mkdir(parents=True, exist_ok=True)
    for name, text in winget(version, sha256, date).items():
        (wdir / name).write_text(text)
    print(out / "scoop" / "sect.json")
    print(wdir)


if __name__ == "__main__":
    main()
