"""Measure sparse highlight context cost. Run one case at a time."""

import argparse
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


IOS = (
    "interface {port}\n"
    " description Backbone to distribution switch in rack 24\n"
    " ip address 192.0.2.1 255.255.255.0\n"
    " no shutdown\n"
    " service-policy output QOS-1\n!\n"
)

NETWORK = {
    "iosxe": IOS.format(port="TenGigabitEthernet1/0/1"),
    "nxos": IOS.format(port="Ethernet1/1"),
    "iosxr": IOS.format(port="Bundle-Ether1"),
    "eos": IOS.format(port="Ethernet1"),
    "vrp": "interface GigabitEthernet0/0/1\n description backbone up to distribution switch\n"
    " ip address 192.0.2.1 255.255.255.0\n undo shutdown\n#\n",
    "comware": "interface GigabitEthernet1/0/1\n description backbone up to distribution switch\n"
    " ip address 192.0.2.1 255.255.255.0\n undo shutdown\n#\n",
    "junos": "interfaces {\n    ge-0/0/1 {\n        description \"Backbone to distribution\";\n"
    "        unit 0 { family inet { address 192.0.2.1/24; } }\n    }\n}\n",
    "routeros": "/ip address\n"
    "add address=192.0.2.1/24 interface=ether1 comment=\"Backbone to distribution switch\"\n"
    "add address=198.51.100.1/24 interface=ether2 disabled=yes\n",
    "fortios": "config system interface\n    edit \"port1\"\n"
    "        set ip 192.0.2.1 255.255.255.0\n        set alias \"Backbone to distribution\"\n"
    "        set status up\n    next\nend\n",
    "sros": "configure\n    port 1/1/c1/1\n"
    "        description \"Backbone to distribution switch\"\n        no shutdown\n    exit\nexit all\n",
    "markdown": "## Backbone to the distribution switch\n\n"
    "The port in rack 24 carries traffic to the backbone network. Replace the cable if it fails.\n"
    "Use `show interface` to check the link state. Record any flaps in the incident log.\n\n",
    "text": "2026-12-02T18:24:11Z INFO interface=eth1 state=up device=distribution-switch\n"
    "2026-12-02T18:25:12Z DEBUG interface=eth1 rx=201847 tx=284979 drops=0\n",
}


def fixture(directory, syntax, mb):
    plain = NETWORK[syntax].encode()
    marked = plain.replace(b"distribution", b"SCANNER_GATE-distribution", 1)
    assert marked != plain
    block = plain * 9_999 + marked
    path = directory / f"{syntax}.cfg"
    with path.open("wb") as file:
        for _ in range((mb * 1_000_000 + len(block) - 1) // len(block)):
            file.write(block)
    return path


def medians(commands, runs):
    samples = [[], []]
    with open("/dev/null", "wb") as out:
        for i in range(runs + 2):
            for j in (i % 2, 1 - i % 2):
                start = time.perf_counter_ns()
                subprocess.run(commands[j], stdout=out, check=True)
                if i >= 2:
                    samples[j].append((time.perf_counter_ns() - start) / 1e6)
    return [statistics.median(s) for s in samples]


def gate(path, syntax, args, pattern):
    base = ["--syntax", syntax, pattern, str(path)]
    off, on = medians(
        [
            [args.after, "--highlight", "never", "--color", "always", *base],
            [args.after, "--highlight", "always", "--theme", "sect-dark", *base],
        ],
        args.runs,
    )
    print(f"| {syntax} | {off:.2f} | {on:.2f} | {off / on:.1%} |", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before")
    parser.add_argument("after")
    parser.add_argument("m1", type=Path)
    parser.add_argument("structured", type=Path)
    parser.add_argument("--runs", type=int, default=9)
    parser.add_argument("--mb", type=int, default=192)
    parser.add_argument("--only", nargs="+")
    args = parser.parse_args()
    json = args.structured / "records.json"
    cases = [("ios", args.m1, "^router bgp 65042$")]
    cases += [(name, None, "SCANNER_GATE") for name in NETWORK]
    cases += [
        (name, args.structured / f"records.{name}", "needle")
        for name in ("json", "jsonl", "yaml", "toml", "xml")
    ]
    with tempfile.TemporaryDirectory(prefix="sect-hl11-gate-") as directory:
        for name, path, pattern in cases:
            if args.only and name not in args.only:
                continue
            if path:
                gate(path, name, args, pattern)
            else:
                path = fixture(Path(directory), name, args.mb)
                gate(path, name, args, pattern)
                path.unlink()
    if args.only:
        return
    for label, path, pattern in (
        ("M1 literal", args.m1, "router bgp 65042"),
        ("M1 anchored", args.m1, "^router bgp 65042$"),
        ("M2 JSON", json, "needle"),
    ):
        base = ["--highlight", "never", pattern, str(path)]
        before, after = medians([[args.before, *base], [args.after, *base]], args.runs)
        print(f"| {label} | {before:.2f} | {after:.2f} | {before / after:.1%} |")


if __name__ == "__main__":
    main()
