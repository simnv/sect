#!/bin/sh
# L-2 reproducer: non-UTF-8 SECT_THEME produces no warning; empty WT_SESSION enables 24-bit color depth.
BIN="${1:-./target/release/sect}"

printf '=== Non-UTF-8 SECT_THEME (silent ignore vs warning) ===\n'
python3 -c '
import os, subprocess, sys
bin_path = sys.argv[1]
env = {b"TERM": b"xterm", b"PATH": b"/usr/bin:/bin", b"SECT_THEME": b"bad\xfftheme"}
p = subprocess.run([bin_path, "--highlight", "always", "needle"], input=b"INFO needle\n", env=env, capture_output=True)
print("non-utf8 SECT_THEME: rc=", p.returncode, "stderr=", repr(p.stderr))
env2 = {b"TERM": b"xterm", b"PATH": b"/usr/bin:/bin", b"WT_SESSION": b""}
p2 = subprocess.run([bin_path, "--highlight", "always", "needle"], input=b"INFO needle\n", env=env2, capture_output=True)
print("empty WT_SESSION:    rc=", p2.returncode, "24bit_used=", b"38;2;" in p2.stdout, "stdout=", repr(p2.stdout))
' "$BIN"
