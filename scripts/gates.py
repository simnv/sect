"""Measures the M1 performance gates (performance review of issue 01,
section 9) and prints the table with pass or fail.

Usage: python3 scripts/gates.py DIR [--sect PATH] [--runs N] [--only TEXT]

DIR holds the inputs of scripts/make-gate-inputs.py. Throughput is the
median of N timed runs (default 7) after 2 warm-up runs, in decimal GB/s
(1 GB = 10^9 bytes) of the input file size, output to /dev/null unless the
gate says "piped to wc". Start-up is the median of 30 runs. Peak RSS comes
from /usr/bin/time (-l on macOS, -v on Linux), median of 3 runs. Run nothing
else at the same time.

Each run checks the exit status of each command, pipeline members included;
an unexpected status makes the gate fail. A gate with a ratio against rg is
"Indeterminate" if rg is not available. The absolute floors are valid only
in normal power mode: in low power mode only the rg ratios decide, and if
the power mode is unknown (no pmset data; on Linux no ACPI platform profile)
the floors are indeterminate. --power-mode sets the mode by hand.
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
ap.add_argument("--power-mode", choices=["auto", "normal", "low"], default="auto",
                help="the power mode, if the detection cannot find it (auto: detect)")
args = ap.parse_args()
SECT = os.path.abspath(args.sect)
D = args.dir
MAC = platform.system() == "Darwin"


def power_settings(out):
    """`powermode` and `lowpowermode` values in `pmset` output lines."""
    found = {}
    for line in out.splitlines():
        words = line.split()
        if len(words) >= 2 and words[0] in ("powermode", "lowpowermode"):
            found[words[0]] = words[1]
    return found


def active_profile_settings():
    """The settings of the active profile in `pmset -g custom` (the power
    source from `pmset -g batt`, for example "AC Power")."""
    batt = pmset("batt")
    source = None
    for line in batt.splitlines():
        if "drawing from '" in line:
            source = line.split("'")[1]
    if source is None:
        return {}
    section, lines = None, []
    for line in pmset("custom").splitlines():
        if line and not line[0].isspace() and line.rstrip().endswith(":"):
            section = line.rstrip()[:-1]
        elif section == source:
            lines.append(line)
    return power_settings("\n".join(lines))


def pmset(arg):
    try:
        r = subprocess.run(["pmset", "-g", arg], capture_output=True, text=True, check=False)
    except OSError:
        return ""
    return r.stdout if r.returncode == 0 else ""


def classify(settings):
    """"low power", "normal" or None (the settings do not tell)."""
    values = [settings.get("lowpowermode"), settings.get("powermode")]
    if "1" in values:
        return "low power"
    # powermode: 0 automatic, 2 high power; lowpowermode 0: off.
    if settings.get("lowpowermode") == "0" or settings.get("powermode") in ("0", "2"):
        return "normal"
    return None


def power_mode():
    """"low power", "normal" or "unknown". Unknown is never taken as normal:
    the absolute floors are then indeterminate."""
    if args.power_mode != "auto":
        return args.power_mode.replace("low", "low power")
    if MAC:
        # "Currently in use" settings, then the active profile of the custom
        # settings (some macOS versions show only the latter).
        return classify(power_settings(pmset("live"))) or classify(active_profile_settings()) or "unknown"
    try:
        with open("/sys/firmware/acpi/platform_profile") as f:
            profile = f.read().strip()
    except OSError:
        return "unknown"
    return "low power" if profile in ("low-power", "quiet", "cool") else "normal"


POWER = power_mode()


def path(name):
    return os.path.join(D, name)


def have_rg():
    try:
        subprocess.run([args.rg, "--version"], capture_output=True, check=True)
        return True
    except (OSError, subprocess.CalledProcessError):
        return False


RG = have_rg()


class CommandFailed(Exception):
    pass


def run_pipeline(cmds, expect, stderr_to=None, timed_member=None):
    """Runs the commands of a pipeline (lists of arguments; the last one
    writes to /dev/null) and checks the exit status of each member: `expect`
    gives one status per member. With `timed_member`, that member runs under
    /usr/bin/time and its stderr goes to the file `stderr_to`."""
    procs = []
    stdin = subprocess.DEVNULL
    err = open(stderr_to, "wb") if stderr_to else None
    try:
        for i, cmd in enumerate(cmds):
            if i == timed_member:
                cmd = ["/usr/bin/time", "-l" if MAC else "-v", *cmd]
            last = i == len(cmds) - 1
            try:
                p = subprocess.Popen(
                    cmd,
                    stdin=stdin,
                    stdout=subprocess.DEVNULL if last else subprocess.PIPE,
                    stderr=err if i == timed_member else None,
                )
            except OSError as e:
                for q in procs:
                    q.kill()
                    q.wait()
                raise CommandFailed(f"cannot run {shlex.join(cmd)}: {e}") from e
            if stdin is not subprocess.DEVNULL:
                stdin.close()
            stdin = p.stdout
            procs.append(p)
        codes = [p.wait() for p in procs]
    finally:
        if err:
            err.close()
    for cmd, code, want in zip(cmds, codes, expect):
        if code != want:
            raise CommandFailed(f"exit status {code} (expected {want}) of {shlex.join(cmd)}")


def timed(cmds, runs, expect, warm=2):
    """Median wall time in seconds of the pipeline `cmds`, output to
    /dev/null. Raises CommandFailed if an exit status is not as expected."""
    times = []
    for i in range(warm + runs):
        start = time.perf_counter()
        run_pipeline(cmds, expect)
        if i >= warm:
            times.append(time.perf_counter() - start)
    return statistics.median(times)


def gbps(cmds, size, expect):
    return size / timed(cmds, args.runs, expect) / 1e9


def rss_mib(cmds, timed_member, expect):
    """Median peak RSS (MiB) of one member of a pipeline, by /usr/bin/time."""
    values = []
    for _ in range(3):
        run_pipeline(cmds, expect, stderr_to="/tmp/sect-gates-time.txt", timed_member=timed_member)
        with open("/tmp/sect-gates-time.txt") as f:
            text = f.read()
        for line in text.splitlines():
            if MAC and "maximum resident set size" in line:
                values.append(int(line.split()[0]) / 2**20)
            if not MAC and "Maximum resident set size" in line:
                values.append(int(line.split()[-1]) / 2**10)
    if len(values) != 3:
        raise CommandFailed("no peak RSS in the output of /usr/bin/time")
    return statistics.median(values)


rows = []


def status(ok, absolute, rg_needed, rg_ok):
    """The status of a gate. `ok`: the floor (or limit) holds. `absolute`:
    the floor is valid only at full power. `rg_needed`: the gate also has a
    ratio against rg; `rg_ok` is its result, None if rg is unavailable."""
    checked, missing = [], []
    floor_valid = not absolute or POWER == "normal"
    if floor_valid:
        checked.append(ok)
    elif POWER == "low power":
        missing.append("floor not valid in low power mode")
    else:
        missing.append("floor indeterminate: power mode unknown")
    if rg_needed:
        if rg_ok is None:
            missing.append("rg ratio unavailable")
        else:
            checked.append(rg_ok)
    note = f" ({'; '.join(missing)})" if missing else ""
    if False in checked:
        return "**Fail**" + note
    if not missing:
        return "Pass"
    if missing == ["floor not valid in low power mode"]:
        # The coordinator's rule: in low power mode only the rg ratio decides.
        return "Pass (rg ratio only; floor not valid in low power mode)" if checked else "not valid in low power mode"
    return "Indeterminate" + note


def row(name, inp, target, measured, ok, absolute=True, rg_needed=False, rg_ok=None):
    rows.append((name, inp, target, measured, status(ok, absolute, rg_needed, rg_ok)))
    print(f"{rows[-1][4]}  {name}: {measured}", file=sys.stderr)


def failed_row(name, inp, target, error):
    rows.append((name, inp, target, f"command failed: {error}", "**Fail**"))
    print(f"**Fail**  {name}: {error}", file=sys.stderr)


def want(name):
    return args.only.lower() in name.lower()


def throughput_gate(name, file, sect_args, floor, rg_ratio=None, rg_args=None, expect=0):
    """`expect`: the exit status of sect (and rg) on the full-size input."""
    if not want(name):
        return
    target = f">= {floor} GB/s" + (f" and >= {rg_ratio}x rg" if rg_ratio is not None else "")
    size = os.path.getsize(path(file))
    try:
        s = gbps([[SECT, *sect_args, path(file)]], size, [expect])
        text = f"{s:.2f} GB/s"
        rg_ok = None
        if rg_ratio is not None:
            if RG:
                r = gbps([[args.rg, *(rg_args or sect_args), path(file)]], size, [expect])
                rg_ok = s >= rg_ratio * r
                text += f" ({s / r:.2f}x rg {r:.2f})"
            else:
                text += " (rg unavailable)"
    except CommandFailed as e:
        failed_row(name, file, target, e)
        return
    row(name, file, target, text, s >= floor, rg_needed=rg_ratio is not None, rg_ok=rg_ok)


A = "cisco_1gb.cfg"
E = "huge_block_500mb.cfg"

if want("start-up"):
    name, target = "Start-up (`--version`)", "<= 5.0 ms and <= rg"
    try:
        t = timed([[SECT, "--version"]], 30, [0], warm=5) * 1e3
        text, rg_ok = f"{t:.2f} ms", None
        if RG:
            r = timed([[args.rg, "--version"]], 30, [0], warm=5) * 1e3
            text += f" (rg {r:.2f} ms)"
            rg_ok = t <= r
        else:
            text += " (rg unavailable)"
        row(name, "none", target, text, t <= 5.0, rg_needed=True, rg_ok=rg_ok)
    except CommandFailed as e:
        failed_row(name, "none", target, e)
    name, target = "Start-up (empty stdin, regex)", "<= 6.0 ms"
    try:
        # No input: exit status 1 (no selection).
        t = timed([[SECT, r"[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ 255"]], 30, [1], warm=5) * 1e3
        row(name, "/dev/null", target, f"{t:.2f} ms", t <= 6.0)
    except CommandFailed as e:
        failed_row(name, "/dev/null", target, e)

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
        try:
            s = gbps([[SECT, mode, "NEEDLE_AT_END", path(E)], ["wc", "-c"]], os.path.getsize(path(E)), [0, 0])
            row(name, E, ">= 1.2 GB/s", f"{s:.2f} GB/s", s >= 1.2)
        except CommandFailed as e:
            failed_row(name, E, ">= 1.2 GB/s", e)
throughput_gate("`-t` 500 MB single block", E, ["-t", "NEEDLE_AT_END"], 1.2)
throughput_gate("`--include` only", A, ["--include", "remote-as"], 8.0)
throughput_gate("Range `--begin` + `--until`", A, ["--begin", "BEGIN_MARKER", "--until", "UNTIL_MARKER"], 10.0)
throughput_gate("CRLF sparse regex", "cisco_250mb_crlf.cfg", ["^router bgp 65042$"], 6.0, 0.85,
                ["--crlf", "^router bgp 65042$"])
# No line matches: exit status 1 (also for rg).
throughput_gate("Cross-line regex `interface[^Z]*65042`", "cross_line_5mb.cfg", ["interface[^Z]*65042"], 0.5,
                expect=1)

for mode, extra in [("default", []), ("-v", ["-v"])]:
    name = f"Streaming RSS ({mode}, stdin)"
    target = "<= 5.0 MiB, growth <= 0.5 MiB (50 MB to 1 GB)"
    if want(name):
        def run(n, extra=extra):
            head = ["head", "-c", str(n), path(A)] if n else ["cat", path(A)]
            return rss_mib([head, [SECT, *extra, "^router bgp"]], 1, [0, 0])
        try:
            small, full = run(50_000_000), run(0)
            ok = full <= 5.0 and full - small <= 0.5
            row(name, f"{A} via stdin", target, f"{full:.2f} MiB (50 MB: {small:.2f})", ok, absolute=False)
        except CommandFailed as e:
            failed_row(name, f"{A} via stdin", target, e)


def worst_case_limit():
    """1.05 B + 24 L in MiB for the single-block input (B bytes, L lines)."""
    size = os.path.getsize(path(E))
    with open(path(E), "rb") as f:
        lines = sum(chunk.count(b"\n") for chunk in iter(lambda: f.read(1 << 24), b""))
    return (1.05 * size + 24 * lines) / 2**20


for name, cmds, expect in [
    ("Worst-case `-t` RSS (single block piped to wc)", [[SECT, "-t", "NEEDLE_AT_END", path(E)], ["wc", "-c"]],
     [0, 0]),
    ("Worst-case `-p -c` RSS (single block)", [[SECT, "-p", "-c", "NEEDLE_AT_END", path(E)]], [0]),
]:
    if want(name):
        limit = worst_case_limit()
        target = f"<= 1.05 B + 24 L = {limit:.0f} MiB"
        try:
            m = rss_mib(cmds, 0, expect)
            row(name, E, target, f"{m:.0f} MiB", m <= limit, absolute=False)
        except CommandFailed as e:
            failed_row(name, E, target, e)

print(f"Power mode: {POWER}\n")
print("| Gate | Input | Target | Measured | Status |")
print("|---|---|---|---|---|")
for r in rows:
    print("| " + " | ".join(r) + " |")
