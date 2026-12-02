"""Run from the repo root after cargo build --release. Requires Python 3.9+."""

import argparse
from pathlib import Path
import random
import re
import statistics
import subprocess
import tempfile
import time


BIN = Path("target/release/sect").resolve()
RESET = b"\x1b[0m"
SGR = re.compile(rb"\x1b\[(?:[0-4]|[349][0-7]|10[0-7])(?:;(?:[1-4]|[349][0-7]|10[0-7]))*m")
BASE = [str(BIN), "-f", "text", "--exclude", "UNUSED_FILTER", "--theme", "sect-dark",
        "--color-depth", "16"]


def check_line(plain, styled):
    # Keep both interpretations when literal input looks like a renderer SGR.
    # Each state is (plain offset, output offset). Only SGR insertions are legal.
    pending = [(0, 0)]
    seen = set()
    while pending:
        p, s = pending.pop()
        if (p, s) in seen:
            continue
        seen.add((p, s))
        if s == len(styled) and p == len(plain):
            return
        if s < len(styled) and styled[s] == 27:
            sgr = SGR.match(styled, s)
            if sgr:
                pending.append((p, sgr.end()))
        if p < len(plain) and s < len(styled) and plain[p] == styled[s]:
            pending.append((p + 1, s + 1))
    raise AssertionError("output contains a change other than an allowed SGR insertion")


def check_output(plain, styled):
    a, b = plain.split(b"\n"), styled.split(b"\n")
    assert len(a) == len(b)
    if plain.endswith(b"\n"):
        assert b.pop() == a.pop() == b""
    for i, (left, right) in enumerate(zip(a, b)):
        if left.endswith(b"\r") and (i < len(a) - 1 or plain.endswith(b"\n")):
            assert right.endswith(b"\r")
            left, right = left[:-1], right[:-1]
        assert right.endswith(RESET), f"missing reset on line {i + 1}"
        check_line(left, right[:-len(RESET)])


def mutate(syntax, sample):
    rng = random.Random("sect-11-astra-" + syntax)
    lines = sample.split(b"\n")
    body = bytearray(b"start\n")
    for _ in range(600):
        record = bytearray(rng.choice(lines))
        offset = rng.randrange(len(record) + 1)
        length = rng.randrange(1, 21)
        patch = bytes(rng.randrange(256) for _ in range(length))
        record[offset:offset + rng.randrange(length)] = patch
        body.extend(record + rng.choice((b"\n", b"\r\n")))
    body.extend(b"raw \x1b[0m and \x1b[7m followed by DEL \x7f and C1 \xc2\x9b")
    return bytes(body)


def run_props(syntax, sample):
    body = mutate(syntax, sample)
    args = [*BASE, "--syntax", syntax]
    outputs = []
    for flags in (["--color", "never"], ["--highlight", "always"]):
        result = subprocess.run(args + flags, input=body, capture_output=True,
                                check=True, timeout=4)
        assert not result.stderr
        outputs.append(result.stdout)
    assert outputs[0] == body
    check_output(*outputs)
    return len(body)


def measure(syntax, sample, path):
    block = sample.rstrip(b"\n") + b"\n"
    copies = max(1, 1024 * 1024 // len(block))
    args = [*BASE, "--syntax", syntax, "--highlight", "always", str(path)]
    durations = []
    for multiple in (1, 4):
        path.write_bytes(block * (copies * multiple))
        runs = []
        for _ in range(3):
            start = time.monotonic()
            subprocess.run(args, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                           check=True, timeout=5)
            runs.append(time.monotonic() - start)
        durations.append(statistics.median(runs))
    # Capture once to count output bytes. Exclude capture from the timings.
    with tempfile.TemporaryFile() as output:
        subprocess.run(args, stdout=output, check=True, timeout=5)
        count = output.tell()
    small, large = durations
    print(f"{syntax:9} {small*1000:7.2f} {large*1000:7.2f} {large/small:5.2f} "
          f"{count/large/1e6:7.1f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scale", action="store_true")
    args = parser.parse_args()
    syntaxes = subprocess.check_output([BIN, "--list-syntaxes"]).decode().splitlines()
    total = 0
    start = time.monotonic()
    with tempfile.TemporaryDirectory() as work:
        if args.scale:
            print("syntax    1x-ms    4x-ms  ratio  MB/s-output")
        for row in syntaxes:
            syntax = row.split("\t")[0]
            files = sorted((Path("tests/highlight") / syntax).glob("*.in"))
            assert files
            sample = b"\n".join(f.read_bytes() for f in files)
            if args.scale:
                measure(syntax, sample, Path(work) / "fixture")
            else:
                total += run_props(syntax, sample)
            assert time.monotonic() - start < 570
    if not args.scale:
        print(f"{len(syntaxes)} syntaxes, {total} source bytes, "
              f"{600 * len(syntaxes)} mutations passed")


if __name__ == "__main__":
    main()
