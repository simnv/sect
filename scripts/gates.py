"""Measures the M1 performance gates (performance review of issue 01,
section 9) and prints the table with pass or fail.

Usage: python3 scripts/gates.py DIR [--sect PATH] [--runs N] [--only TEXT]

DIR holds the inputs of scripts/make-gate-inputs.py. Throughput is the
median of N timed runs (default 7) after 2 warm-up runs, in decimal GB/s
(1 GB = 10^9 bytes) of the input file size, output to /dev/null unless the
gate says "| wc -c". Start-up is the median of 30 runs. Peak RSS comes from
/usr/bin/time (-l on macOS, -v on Linux), median of 3 runs. Run nothing
else at the same time.
"""

import argparse
import os
import platform
import shlex
import statistics
import subprocess
import sys
import time

ap = argparse.ArgumentParser()
ap.add_argument("dir")
ap.add_argument("--sect", default="target/release/sect")
ap.add_argument("--rg", default="rg")
ap.add_argument("--runs", type=int, default=7)
ap.add_argument("--only", default="")
args = ap.parse_args()
SECT = os.path.abspath(args.sect)
D = args.dir
MAC = platform.system() == "Darwin"


def low_power():
    """True if macOS runs in low power mode (`pmset -g`: powermode 1)."""
    if not MAC:
        return False
    out = subprocess.run(["pmset", "-g"], capture_output=True, text=True, check=False).stdout
    return any(line.split()[:2] == ["powermode", "1"] for line in out.splitlines())


LOW_POWER = low_power()


def path(name):
    return os.path.join(D, name)


def have_rg():
    try:
        subprocess.run([args.rg, "--version"], capture_output=True, check=True)
        return True
    except (OSError, subprocess.CalledProcessError):
        return False


RG = have_rg()


def timed(cmd, runs, warm=2, shell=False):
    """Median wall time in seconds of `cmd` (output to /dev/null)."""
    times = []
    for i in range(warm + runs):
        start = time.perf_counter()
        subprocess.run(cmd, check=False, shell=shell, stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
        if i >= warm:
            times.append(time.perf_counter() - start)
    return statistics.median(times)


def gbps(cmd, size, shell=False):
    return size / timed(cmd, args.runs, shell=shell) / 1e9


def rss_mib(shell_cmd):
    """Median peak RSS (MiB) of the process run by `/usr/bin/time` in a shell
    command that contains the marker TIME."""
    flag = "-l" if MAC else "-v"
    values = []
    for _ in range(3):
        cmd = shell_cmd.replace("TIME", f"/usr/bin/time {flag}")
        subprocess.run(["sh", "-c", f"( {cmd} ) 2>/tmp/sect-gates-time.txt"], check=False, stdout=subprocess.DEVNULL)
        with open("/tmp/sect-gates-time.txt") as f:
            text = f.read()
        for line in text.splitlines():
            if MAC and "maximum resident set size" in line:
                values.append(int(line.split()[0]) / 2**20)
            if not MAC and "Maximum resident set size" in line:
                values.append(int(line.split()[-1]) / 2**10)
    return statistics.median(values)


rows = []


def row(name, inp, target, measured, ok, absolute=True, rg_ok=None):
    """`absolute`: the gate has a floor that is valid only at full power.
    `rg_ok`: result of the ratio against rg (None: no ratio)."""
    if LOW_POWER and absolute:
        if rg_ok is None:
            status = "not valid in low power mode"
        else:
            status = ("Pass" if rg_ok else "**Fail**") + " (rg ratio only; floor not valid in low power mode)"
    else:
        status = "Pass" if ok else "**Fail**"
    rows.append((name, inp, target, measured, status))
    print(f"{status}  {name}: {measured}", file=sys.stderr)


def want(name):
    return args.only.lower() in name.lower()


def throughput_gate(name, file, sect_args, floor, rg_ratio=None, rg_args=None):
    if not want(name):
        return
    size = os.path.getsize(path(file))
    s = gbps([SECT, *sect_args, path(file)], size)
    text = f"{s:.2f} GB/s"
    ok = s >= floor
    rg_ok = None
    target = f">= {floor} GB/s"
    if rg_ratio is not None and RG:
        r = gbps([args.rg, *(rg_args or sect_args), path(file)], size)
        rg_ok = s >= rg_ratio * r
        ok = ok and rg_ok
        text += f" ({s / r:.2f}x rg {r:.2f})"
        target += f" and >= {rg_ratio}x rg"
    row(name, file, target, text, ok, rg_ok=rg_ok)


A = "cisco_1gb.cfg"
E = "huge_block_500mb.cfg"

if want("start-up"):
    t = timed([SECT, "--version"], 30, warm=5) * 1e3
    text, ok, rg_ok = f"{t:.2f} ms", t <= 5.0, None
    if RG:
        r = timed([args.rg, "--version"], 30, warm=5) * 1e3
        text += f" (rg {r:.2f} ms)"
        rg_ok = t <= r
        ok = ok and rg_ok
    row("Start-up (`--version`)", "none", "<= 5.0 ms and <= rg", text, ok, rg_ok=rg_ok)
    t = timed([SECT, r"[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ 255"], 30, warm=5) * 1e3
    row("Start-up (empty stdin, regex)", "/dev/null", "<= 6.0 ms", f"{t:.2f} ms", t <= 6.0)

throughput_gate("Sparse literal `router bgp 65042`", A, ["router bgp 65042"], 8.0, 1.0)
throughput_gate("Anchored sparse `^router bgp 65042$`", A, ["^router bgp 65042$"], 8.0, 1.0)
throughput_gate("Dense `^interface` (Cisco)", A, ["^interface"], 1.8)
throughput_gate("Dense `^interface` (all-match)", "all_match.cfg", ["^interface"], 1.5)
throughput_gate("No-literal regex", A, [r"[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ 255"], 2.2, 0.9)
throughput_gate("Zero-literal anchored regex", A, [r"^[a-z]{6} [a-z]{3} [0-9]{5}$"], 1.8, 0.9)
throughput_gate("`-i` sparse", A, ["-i", "ROUTER BGP 65042"], 4.5, 1.0)
throughput_gate("`-p` sparse multi-block", A, ["-p", r"255\.255\.254"], 6.0)
throughput_gate("`-t` sparse multi-block", A, ["-t", r"255\.255\.254"], 6.0)
throughput_gate("`-p` 5 % multi-block (`activate`)", A, ["-p", "activate"], 2.0)
throughput_gate("`-t` 5 % multi-block (`activate`)", A, ["-t", "activate"], 2.0)
for mode in ["-p", "-t"]:
    name = f"`{mode}` 500 MB single block piped to wc"
    if want(name):
        size = os.path.getsize(path(E))
        cmd = f"{shlex.quote(SECT)} {mode} NEEDLE_AT_END {shlex.quote(path(E))} | wc -c"
        s = gbps(cmd, size, shell=True)
        row(name, E, ">= 1.2 GB/s", f"{s:.2f} GB/s", s >= 1.2)
throughput_gate("`-t` 500 MB single block", E, ["-t", "NEEDLE_AT_END"], 1.2)
throughput_gate("`--include` only", A, ["--include", "remote-as"], 8.0)
throughput_gate("Range `--begin` + `--until`", A, ["--begin", "BEGIN_MARKER", "--until", "UNTIL_MARKER"], 10.0)
throughput_gate("CRLF sparse regex", "cisco_250mb_crlf.cfg", ["^router bgp 65042$"], 6.0, 0.85,
                ["--crlf", "^router bgp 65042$"])
throughput_gate("Cross-line regex `interface[^Z]*65042`", "cross_line_5mb.cfg", ["interface[^Z]*65042"], 0.5)

for mode, extra in [("default", ""), ("-v", "-v ")]:
    name = f"Streaming RSS ({mode}, stdin)"
    if want(name):
        def run(n, extra=extra):
            head = f"head -c {n} {shlex.quote(path(A))}" if n else f"cat {shlex.quote(path(A))}"
            return rss_mib(f"{head} | TIME {shlex.quote(SECT)} {extra}'^router bgp' > /dev/null")
        small, full = run(50_000_000), run(0)
        ok = full <= 5.0 and full - small <= 0.5
        row(name, f"{A} via stdin", "<= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB)",
            f"{full:.2f} MiB (50 MB: {small:.2f})", ok, absolute=False)

name = "Worst-case `-t` RSS (single block piped to wc)"
if want(name):
    size = os.path.getsize(path(E))
    with open(path(E), "rb") as f:
        lines = sum(chunk.count(b"\n") for chunk in iter(lambda: f.read(1 << 24), b""))
    limit = (1.05 * size + 24 * lines) / 2**20
    m = rss_mib(f"TIME {shlex.quote(SECT)} -t NEEDLE_AT_END {shlex.quote(path(E))} | wc -c")
    row(name, E, f"<= 1.05 B + 24 L = {limit:.0f} MiB", f"{m:.0f} MiB", m <= limit, absolute=False)
    m = rss_mib(f"TIME {shlex.quote(SECT)} -p -c NEEDLE_AT_END {shlex.quote(path(E))}")
    row("Worst-case `-p -c` RSS (single block)", E, f"<= {limit:.0f} MiB", f"{m:.0f} MiB", m <= limit,
        absolute=False)

print(f"Power mode: {'low power' if LOW_POWER else 'normal'}\n")
print("| Gate | Input | Target | Measured | Status |")
print("|---|---|---|---|---|")
for r in rows:
    print("| " + " | ".join(r) + " |")
