"""Issue 10 gates: highlighting speed per syntax and start-up in a PTY.

Usage:
  python3 10-gates.py speed CANDIDATE STRUCTURED_DIR [--mb 64] [--runs 5]
  python3 10-gates.py startup BASE CANDIDATE FILE [--runs 40]

Run one command at a time, with nothing else on the machine.

speed: each text syntax reads its golden inputs (tests/highlight/<syntax>/*.in)
repeated to about --mb MB and prints all lines (`--begin '^'`). Each
structured syntax reads the 250 MB file of scripts/make-structured-inputs.py
in structured mode and prints all of it (`-v` with a pattern that does not
match). The rate is the printed text bytes (the size of the output with
`--color never`) divided by the median wall time of the `--highlight always`
run, in decimal MB/s. Output goes to /dev/null.

startup: runs each binary in a new PTY (the PTY is the controlling terminal
and stdout), so highlighting is on with its default (`auto`). It times the
run from fork to exit, and reads all output. The runs alternate between
the binaries after 5 warm-up rounds. It prints the medians in ms.
"""

import argparse
import os
import pty
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
TEXT = ["ios", "iosxe", "nxos", "iosxr", "eos", "vrp", "comware", "junos",
        "routeros", "fortios", "sros", "markdown", "text"]
STRUCTURED = ["json", "jsonl", "yaml", "toml", "xml"]
NO_MATCH = "ZZZ_NO_MATCH_ZZZ"


def timed(cmd, runs):
    samples = []
    with open(os.devnull, "wb") as out:
        for i in range(runs + 1):
            start = time.perf_counter()
            subprocess.run(cmd, stdout=out, check=True)
            if i:
                samples.append(time.perf_counter() - start)
    return statistics.median(samples)


def printed(cmd):
    out = subprocess.run(cmd, stdout=subprocess.PIPE, check=True).stdout
    return len(out)


def speed(args):
    sect = os.path.abspath(args.candidate)
    style = ["--highlight", "always", "--theme", "sect-dark", "--color-depth", "24"]
    with tempfile.TemporaryDirectory(prefix="sect-hl10-speed-") as tmp:
        for syntax in TEXT:
            sample = b"".join(p.read_bytes() for p in sorted((REPO / "tests/highlight" / syntax).glob("*.in")))
            if not sample.endswith(b"\n"):
                sample += b"\n"
            path = Path(tmp) / f"{syntax}.in"
            path.write_bytes(sample * (args.mb * 1_000_000 // len(sample) + 1))
            base = ["--syntax", syntax, "--begin", "^", str(path)]
            report(syntax, sect, style, base, args.runs)
            path.unlink()
    for syntax in STRUCTURED:
        path = Path(args.structured) / f"records.{syntax}"
        base = ["--syntax", syntax, "-v", NO_MATCH, str(path)]
        report(syntax, sect, style, base, args.runs)


def report(syntax, sect, style, base, runs):
    size = printed([sect, "--color", "never", *base])
    t = timed([sect, *style, *base], runs)
    rate = size / t / 1e6
    verdict = "pass" if rate >= 100 else "FAIL"
    print(f"| {syntax} | {size / 1e6:.1f} | {t * 1e3:.1f} | {rate:,.0f} | {verdict} |", flush=True)


def run_in_pty(cmd):
    start = time.perf_counter()
    pid, fd = pty.fork()
    if pid == 0:
        os.execv(cmd[0], cmd)
    while True:
        try:
            if not os.read(fd, 65536):
                break
        except OSError:
            break
    _, status = os.waitpid(pid, 0)
    elapsed = time.perf_counter() - start
    os.close(fd)
    code = os.waitstatus_to_exitcode(status)
    if code not in (0, 1):
        raise SystemExit(f"{cmd}: exit {code}")
    return elapsed


def startup(args):
    cases = [
        ("`--version`", ["--version"], ["--version"]),
        ("highlighted file", ["interface", args.file], ["interface", args.file]),
        ("highlighted file, explicit theme", ["interface", args.file],
         ["--theme", "sect-dark", "interface", args.file]),
    ]
    for label, base_args, cand_args in cases:
        cmds = [[os.path.abspath(args.base), *base_args], [os.path.abspath(args.candidate), *cand_args]]
        samples = [[], []]
        for i in range(args.runs + 5):
            for j in (i % 2, 1 - i % 2):
                t = run_in_pty(cmds[j])
                if i >= 5:
                    samples[j].append(t)
        b, c = (statistics.median(s) * 1e3 for s in samples)
        print(f"| {label} | {b:.2f} | {c:.2f} | {c - b:+.2f} |", flush=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("speed")
    s.add_argument("candidate")
    s.add_argument("structured")
    s.add_argument("--mb", type=int, default=64)
    s.add_argument("--runs", type=int, default=5)
    p = sub.add_parser("startup")
    p.add_argument("base")
    p.add_argument("candidate")
    p.add_argument("file")
    p.add_argument("--runs", type=int, default=40)
    args = ap.parse_args()
    speed(args) if args.cmd == "speed" else startup(args)


if __name__ == "__main__":
    main()
