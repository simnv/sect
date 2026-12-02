"""A/B throughput of two sect binaries on one case, in the same power state.

Usage: python3 scripts/ab.py BEFORE AFTER FILE [SECT ARGS...]

Runs the two binaries in turn (A, B, A, B, ...), 2 warm-up rounds and 9
timed rounds, output to /dev/null, and prints the median GB/s of each
(decimal, of the input file size) and the ratio after/before.

Every run must exit with status 0 or 1 (selection or no selection), and all
runs of both binaries with the same status; else the script stops with
status 2 and prints no numbers.
"""

import os
import statistics
import subprocess
import sys
import time

before, after, file, *sect_args = sys.argv[1:]
size = os.path.getsize(file)
times = {before: [], after: []}
first_status = None
for i in range(11):
    for binary in (before, after):
        cmd = [binary, *sect_args, file]
        start = time.perf_counter()
        code = subprocess.run(cmd, stdout=subprocess.DEVNULL, check=False).returncode
        elapsed = time.perf_counter() - start
        if first_status is None:
            first_status = code
        if code not in (0, 1) or code != first_status:
            expected = first_status if code in (0, 1) else "0 or 1"
            print(f"ab.py: exit status {code} (expected {expected}) of {' '.join(cmd)}", file=sys.stderr)
            sys.exit(2)
        if i >= 2:
            times[binary].append(elapsed)
a = size / statistics.median(times[before]) / 1e9
b = size / statistics.median(times[after]) / 1e9
print(f"| `{' '.join(sect_args)}` | {os.path.basename(file)} | {a:.2f} | {b:.2f} | {b / a:.2f}x |")
