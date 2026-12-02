#!/usr/bin/env python3
"""Generate notices from Cargo.lock and third-party/*.txt. Run `cargo fetch --locked` first."""

import argparse
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
NAME = re.compile(r'^(?:licen[cs]e|unlicense|copying|copyright|notice)(?:[^a-z]|$)', re.I)
DIRECTORIES = {'license', 'licenses', 'licence', 'licences'}


def notice_paths(package):
    root = Path(package['manifest_path']).parent
    paths = {path.relative_to(root) for path in root.rglob('*') if path.is_file() and (
        NAME.match(path.name) or any(part.lower().lstrip('.') in DIRECTORIES
                                     for part in path.relative_to(root).parts[:-1])
    )}
    if package['license_file']:
        paths.add(Path(package['license_file']))
    if not paths:
        raise SystemExit(f"No license files found for {package['name']} {package['version']}")
    for path in sorted(paths):
        yield path.as_posix(), (root / path).read_text(encoding='utf-8-sig')


def generate():
    packages = json.loads(subprocess.check_output(
        ['cargo', 'metadata', '--format-version', '1', '--offline', '--locked'], cwd=ROOT,
    ))['packages']
    notices = {}
    for package in sorted(packages, key=lambda p: (p['name'], p['version'])):
        if package['source'] is None:
            continue
        for path, text in notice_paths(package):
            # Keep each distinct text and all of its source references.
            text = '\n'.join(line.rstrip() for line in text.split('\n')).strip('\n')
            title = f"{package['name']} {package['version']} / {path}"
            notices.setdefault(text, []).append(title)
    # Sources that are not crates (for example theme palettes): the first
    # line of each file is the title, the other lines are the text.
    for path in sorted((ROOT / 'third-party').glob('*.txt')):
        title, _, text = path.read_text(encoding='utf-8-sig').partition('\n')
        text = '\n'.join(line.rstrip() for line in text.split('\n')).strip('\n')
        notices.setdefault(text, []).append(title.strip())
    sections = [
        'Third-party notices for sect',
        'License, copyright, and notice text from the locked dependency sources.\n'
        'This includes dependencies for other platforms, builds, and tests.\n'
        'Regenerate with python3 scripts/generate-third-party-notices.py.',
    ]
    sections.extend('\n'.join(titles) + '\n' + '=' * 72 + '\n' + text
                    for text, titles in notices.items())
    return '\n\n'.join(sections) + '\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='fail if the file is stale')
    args = parser.parse_args()
    target = ROOT / 'THIRD-PARTY-NOTICES'
    expected = generate().encode('utf-8')
    if args.check:
        if not target.exists() or target.read_bytes() != expected:
            raise SystemExit(f'{target.name} is stale; run {Path(__file__).name}')
    else:
        target.write_bytes(expected)


if __name__ == '__main__':
    main()
