#!/usr/bin/env python3
"""Check release artifacts without publishing (requires the pinned dist)."""

import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
NOTICE = 'THIRD-PARTY-NOTICES'


def run(*args):
    return subprocess.check_output(args, cwd=ROOT)


def main():
    failures = []

    def check(condition, message):
        if not condition:
            failures.append(message)

    for path in run('git', 'ls-files', 'tests/cases', 'tests/data',
                    'src/encoding/labels.txt').decode().splitlines():
        checkout = run('git', '-c', 'core.autocrlf=true', 'cat-file', '--filters', f':{path}')
        check(b'\r\n' not in checkout, f'CRLF in checkout fixture {path}')

    ci = (ROOT / '.github/workflows/ci.yml').read_text()
    fmt = ci.split('\n  fmt:\n', 1)[1].split('\n  clippy:', 1)[0]
    check(all(os in fmt for os in ('ubuntu-latest', 'macos-latest', 'windows-latest'))
          and re.search(r'^    runs-on: .*matrix\.os', fmt, re.M),
          'rustfmt must run on all three platforms')
    release = (ROOT / '.github/workflows/release.yml').read_text()
    check(not re.search(r'^  pull_request:', release, re.M),
          'the write-enabled release workflow must not run on pull requests')
    check(re.search(r'^  contents: read$', ci, re.M) and 'dist plan' in ci,
          'pull request release planning should run in the read-only workflow')

    run('dist', 'generate', '--check')
    plan = json.loads(run('dist', 'plan', '--output-format=json'))
    archives = [a for a in plan['artifacts'].values() if a['kind'] == 'executable-zip']
    check(len(archives) == 5, 'expected five binary archives')
    for archive in archives:
        check(NOTICE in [asset.get('path') for asset in archive['assets']],
              f"{archive['name']} lacks the notice in its plan")
    check(NOTICE in run('cargo', 'package', '--list', '--offline', '--allow-dirty').decode().splitlines(),
          'the crate archive lacks the notice')

    run('dist', 'build', '--artifacts=lies')
    manifest = json.loads((ROOT / 'packaging/scoop/sect.json').read_text())
    layout = manifest['architecture']['64bit']
    update = manifest['autoupdate']['architecture']['64bit']
    check('extract_dir' not in layout and 'extract_dir' not in update,
          'Scoop must install from the Windows ZIP root, including after updates')
    check({'sect.exe', 'section.exe'} == set(manifest['bin']),
          'Scoop must install both binaries')
    expected_notice = (ROOT / NOTICE).read_bytes() if (ROOT / NOTICE).exists() else None
    for archive in archives:
        path = ROOT / 'target/distrib' / archive['name']
        if path.suffix == '.zip':
            with zipfile.ZipFile(path) as z:
                check(all(bin_name in z.namelist() for bin_name in manifest['bin']),
                      'Windows ZIP lacks root executables')
                actual = z.read(NOTICE) if NOTICE in z.namelist() else None
        else:
            with tarfile.open(path) as t:
                notice = next((name for name in t.getnames()
                               if PurePosixPath(name).name == NOTICE), None)
                actual = t.extractfile(notice).read() if notice else None
        check(expected_notice is not None and actual == expected_notice,
              f"{archive['name']} does not contain the exact notice")

    if failures:
        raise SystemExit('\n'.join(failures))
    print(f'{len(archives)} binary archives, Scoop, crate asset, CI, and fixture line endings passed')


if __name__ == '__main__':
    main()
