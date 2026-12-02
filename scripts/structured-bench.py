"""Throughput of structured mode, with jq (and yq, xq if installed).

Usage: python3 scripts/structured-bench.py DIR [--sect PATH] [--runs N]

DIR holds the files of scripts/make-structured-inputs.py. Each row is the
median of N timed runs (default 5) after one warm-up run, output to
/dev/null, in decimal MB/s of the input file size. A run with an exit
status other than 0 stops the script (the "no match" rows use -c, which
exits 1: they accept 0 and 1).

sect rows:
- full engine: the pattern `.*needle.*` has no required literal, so the
  prefilter is off and the engine parses and tests all of the input;
- --strict: the prefilter skips the matching, but the engine still checks
  the syntax of each document and record;
- default: the prefilter skips the engine for the documents and records
  that cannot match. A JSON, TOML or XML file is one document: if the
  literal occurs in it, the engine parses all of it. The "no match" rows
  show the skip of a whole document.
"""

import argparse
import os
import shutil
import statistics
import subprocess
import sys
import time

ap = argparse.ArgumentParser()
ap.add_argument("dir")
ap.add_argument("--sect", default="target/release/sect")
ap.add_argument("--runs", type=int, default=5)
ap.add_argument("--only", default="", help="run only the rows whose label holds this text")
ap.add_argument("--format", default="", help="run only the rows of this format (JSON, TOML, ...)")
args = ap.parse_args()
SECT = os.path.abspath(args.sect)


def path(name):
    return os.path.join(args.dir, name)


def measure(cmd, size):
    times = []
    for i in range(args.runs + 1):
        start = time.perf_counter()
        code = subprocess.run(cmd, stdout=subprocess.DEVNULL, check=False).returncode
        elapsed = time.perf_counter() - start
        if code != 0 and not (code == 1 and "-c" in cmd):
            sys.exit(f"exit status {code}: {' '.join(cmd)}")
        if i > 0:
            times.append(elapsed)
    return size / statistics.median(times) / 1e6


ROWS = []
for fmt, name in [("JSON", "records.json"), ("JSON Lines", "records.jsonl"),
                  ("TOML", "records.toml"), ("XML", "records.xml"), ("YAML", "records.yaml")]:
    if args.format and args.format != fmt:
        continue
    f = path(name)
    ROWS += [
        (fmt, "sect, full engine", [SECT, ".*needle.*", f]),
        (fmt, "sect --strict", [SECT, "--strict", "needle", f]),
        (fmt, "sect (default)", [SECT, "needle", f]),
        (fmt, "sect --strict, no match", [SECT, "--strict", "-c", "zzneedle", f]),
        (fmt, "sect (default), no match", [SECT, "-c", "zzneedle", f]),
    ]
    if fmt == "JSON" and shutil.which("jq"):
        ROWS += [
            (fmt, "jq empty (parse only)", ["jq", "empty", f]),
            (fmt, "jq select", ["jq", "-c", '.[] | select(.note | test("needle"))', f]),
        ]
    if fmt == "JSON Lines" and shutil.which("jq"):
        ROWS += [
            (fmt, "jq empty (parse only)", ["jq", "empty", f]),
            (fmt, "jq select", ["jq", "-c", 'select(.note | test("needle"))', f]),
        ]
    if fmt in ("TOML", "XML", "YAML") and shutil.which("yq"):
        flag = {"TOML": "toml", "XML": "xml", "YAML": "yaml"}[fmt]
        ROWS.append((fmt, "yq", ["yq", "-p", flag, "..", f]))
    if fmt == "XML" and shutil.which("xq"):
        ROWS.append((fmt, "xq", ["xq", ".", f]))

print("| Format | Command | MB/s |")
print("|---|---|---:|")
for fmt, label, cmd in ROWS:
    if args.only not in label:
        continue
    size = os.path.getsize(cmd[-1])
    print(f"| {fmt} ({size / 1e6:.0f} MB) | {label} | {measure(cmd, size):.0f} |", flush=True)
