"""A/B throughput of two sect binaries on one case, in the same power state.

Usage: python3 scripts/ab.py BEFORE AFTER FILE [SECT ARGS...]

Runs the two binaries in turn (A, B, A, B, ...), 2 warm-up rounds and 9
timed rounds, output to /dev/null, and prints the median GB/s of each
(decimal, of the input file size) and the ratio after/before.
"""

import os
import statistics
import subprocess
import sys
import time

before, after, file, *sect_args = sys.argv[1:]
size = os.path.getsize(file)
times = {before: [], after: []}
for i in range(11):
    for binary in (before, after):
        start = time.perf_counter()
        subprocess.run([binary, *sect_args, file], stdout=subprocess.DEVNULL, check=False)
        if i >= 2:
            times[binary].append(time.perf_counter() - start)
a = size / statistics.median(times[before]) / 1e9
b = size / statistics.median(times[after]) / 1e9
print(f"| `{' '.join(sect_args)}` | {os.path.basename(file)} | {a:.2f} | {b:.2f} | {b / a:.2f}x |")
