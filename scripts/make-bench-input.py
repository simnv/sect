"""Writes a Cisco-like configuration of about SIZE_MB megabytes to PATH.

Usage: python3 scripts/make-bench-input.py PATH [SIZE_MB]
85 % interface blocks, 10 % policy-map blocks, 5 % router bgp blocks.
"""

import random
import sys

path = sys.argv[1]
limit = int(sys.argv[2] if len(sys.argv) > 2 else 250) * 1_000_000
random.seed(1)
size = 0
i = 0
with open(path, "w") as out:
    parts = []
    while size < limit:
        i += 1
        r = random.random()
        if r < 0.85:
            b = (
                f"interface GigabitEthernet{i % 48}/{i}\n description link to switch {i} port {i % 97}\n"
                f" ip address 10.{i % 256}.{(i // 256) % 256}.1 255.255.255.0\n no shutdown\n"
                f" service-policy output QOS-{i % 9}\n!\n"
            )
        elif r < 0.95:
            b = (
                f"policy-map QOS-{i}\n class VOICE\n  priority percent 10\n class class-default\n"
                f"  fair-queue\n  random-detect dscp-based\n!\n"
            )
        else:
            b = (
                f"router bgp {65000 + i % 1000}\n neighbor 10.0.{i % 256}.1 remote-as {64000 + i % 500}\n"
                f" address-family ipv4\n  neighbor 10.0.{i % 256}.1 activate\n exit-address-family\n!\n"
            )
        parts.append(b)
        size += len(b)
        if len(parts) > 10000:
            out.write("".join(parts))
            parts = []
    out.write("".join(parts))
