#!/usr/bin/env python3
"""H-1 reproducer: quadratic O(N^2) CPU time in VRP and Comware on adjacent quoted strings."""
import subprocess
import sys
import time

BIN = sys.argv[1] if len(sys.argv) > 1 else "./target/release/sect"
ENV = {"NO_COLOR": "1", "TERM": "dumb", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"}


def measure(args, data, runs=3):
    best = float("inf")
    rc = None
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.run(
            [BIN] + args,
            input=data,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            env=ENV,
        )
        dt = time.perf_counter() - t0
        rc = p.returncode
        if dt < best:
            best = dt
    return best, rc


CASES = [
    (
        "vrp explicit (\"\")",
        ["--highlight", "always", "--syntax", "vrp", "-e", "."],
        lambda n: b'""' * (n // 2) + b"\n",
    ),
    (
        "comware explicit (\"\")",
        ["--highlight", "always", "--syntax", "comware", "-e", "."],
        lambda n: b'""' * (n // 2) + b"\n",
    ),
    (
        "vrp auto-detected (\"\")",
        ["--highlight", "always", "-e", "."],
        lambda n: b"#\nsysname R1\nundo shutdown\n" + b'""' * (n // 2) + b"\n",
    ),
    (
        "vrp explicit (\"a\")",
        ["--highlight", "always", "--syntax", "vrp", "-e", "."],
        lambda n: b'"a"' * (n // 3) + b"\n",
    ),
]

SIZES = (50_000, 100_000, 200_000)
print(f"{'Case':24s} {'50KB':>8s} {'100KB':>8s} {'200KB':>8s} {'2N/N':>6s} {'4N/2N':>6s} {'rc':>3s}")
for name, args, build in CASES:
    times = []
    rc = 0
    for size in SIZES:
        dt, rc = measure(args, build(size))
        times.append(dt)
    r1 = times[1] / times[0]
    r2 = times[2] / times[1]
    print(f"{name:24s} {times[0]*1000:7.1f}ms {times[1]*1000:7.1f}ms {times[2]*1000:7.1f}ms {r1:5.2f}x {r2:5.2f}x {rc:3d}")
