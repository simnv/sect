"""Writes the inputs of the M1 performance gates (performance review of
issue 01, section 2) to DIR.

Usage: python3 scripts/make-gate-inputs.py DIR [SCALE]

Files (sizes at SCALE 1.0):
  cisco_1gb.cfg         990 MB  Cisco-like mix: 82 % interface, 10 % policy-map,
                                5 % router bgp, 2 % ip access-list, 1 % router ospf,
                                a blank line after each 17 stanzas, 'router bgp 65042'
                                in about 1 of 667 bgp stanzas, BEGIN_MARKER at 30 %
                                and UNTIL_MARKER at 70 %.
  all_match.cfg         250 MB  5-line stanzas that all match '^interface'.
  huge_block_500mb.cfg  500 MB  one column-0 header and indented lines;
                                NEEDLE_AT_START at line 3, NEEDLE_AT_END last.
  cisco_250mb_crlf.cfg  250 MB  the stanza mix with CRLF line ends.
  cross_line_5mb.cfg      5 MB  the start of cisco_1gb.cfg.
Existing files are kept.
"""

import os
import random
import sys

out_dir = sys.argv[1]
scale = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
os.makedirs(out_dir, exist_ok=True)


def stanza(rng, i):
    r = rng.random()
    if r < 0.82:
        a, b, c = rng.randrange(4), rng.randrange(8), rng.randrange(48)
        mask = "255.255.254.0" if rng.random() < 0.0015 else "255.255.255.0"
        address = (
            f" ip address 10.{rng.randrange(256)}.{rng.randrange(256)}.{rng.randrange(1, 255)} {mask}\n"
            if rng.random() < 0.66
            else " no ip address\n"
        )
        return (
            f"interface GigabitEthernet{a}/{b}/{c}\n"
            f" description uplink to sw{rng.randrange(10000)} port {rng.randrange(97)}\n"
            f"{address}"
            f" no shutdown\n"
            f" service-policy output QOS-{rng.randrange(9)}\n"
            "!\n"
        )
    if r < 0.92:
        return (
            f"policy-map QOS-{i}\n class VOICE\n  priority percent 10\n"
            " class class-default\n  fair-queue\n  random-detect dscp-based\n!\n"
        )
    if r < 0.97:
        asn = 64512 + rng.randrange(667)
        x, y = rng.randrange(256), rng.randrange(1, 255)
        return (
            f"router bgp {asn}\n bgp log-neighbor-changes\n"
            f" neighbor 10.0.{x}.{y} remote-as {64512 + rng.randrange(667)}\n"
            f" neighbor 10.0.{x}.{y} description peer {rng.randrange(100000)}\n"
            " address-family ipv4\n"
            f"  neighbor 10.0.{x}.{y} activate\n"
            " exit-address-family\n!\n"
        )
    if r < 0.99:
        return (
            f"ip access-list extended ACL-{i}\n permit tcp any any eq 443\n"
            " deny ip any any log\n!\n"
        )
    return (
        f"router ospf {rng.randrange(1, 100)}\n router-id 10.255.{rng.randrange(256)}.1\n"
        " network 10.0.0.0 0.255.255.255 area 0\n!\n"
    )


def write_mix(path, size, crlf=False, markers=False):
    if os.path.exists(path):
        return
    rng = random.Random(42)
    total = 0
    i = 0
    begin_at, until_at = int(size * 0.3), int(size * 0.7)
    with open(path, "w", newline="") as f:
        parts = []
        while total < size:
            i += 1
            s = stanza(rng, i)
            if i % 17 == 0:
                s += "\n"
            if markers and begin_at is not None and total >= begin_at:
                s = "BEGIN_MARKER\n" + s
                begin_at = None
            if markers and until_at is not None and total >= until_at:
                s = "UNTIL_MARKER\n" + s
                until_at = None
            if crlf:
                s = s.replace("\n", "\r\n")
            parts.append(s)
            total += len(s)
            if len(parts) >= 20000:
                f.write("".join(parts))
                parts = []
        f.write("".join(parts))


def write_all_match(path, size):
    if os.path.exists(path):
        return
    total = 0
    i = 0
    with open(path, "w") as f:
        parts = []
        while total < size:
            i += 1
            s = (
                f"interface GigabitEthernet0/{i}\n description link to core {i}\n"
                f" ip address 10.{i % 256}.{(i // 256) % 256}.1 255.255.255.0\n"
                " no shutdown\n service-policy output QOS-1\n"
            )
            parts.append(s)
            total += len(s)
            if len(parts) >= 20000:
                f.write("".join(parts))
                parts = []
        f.write("".join(parts))


def write_huge_block(path, size):
    if os.path.exists(path):
        return
    total = 0
    i = 0
    with open(path, "w") as f:
        parts = ["router bgp 1\n bgp log-neighbor-changes\n neighbor NEEDLE_AT_START\n"]
        while total < size:
            i += 1
            s = f" neighbor 10.{i % 256}.{(i // 256) % 256}.1 up\n"
            parts.append(s)
            total += len(s)
            if len(parts) >= 20000:
                f.write("".join(parts))
                parts = []
        parts.append(" neighbor NEEDLE_AT_END\n")
        f.write("".join(parts))


big = os.path.join(out_dir, "cisco_1gb.cfg")
write_mix(big, int(990e6 * scale), markers=True)
write_all_match(os.path.join(out_dir, "all_match.cfg"), int(250e6 * scale))
write_huge_block(os.path.join(out_dir, "huge_block_500mb.cfg"), int(500e6 * scale))
write_mix(os.path.join(out_dir, "cisco_250mb_crlf.cfg"), int(250e6 * scale), crlf=True)
cross = os.path.join(out_dir, "cross_line_5mb.cfg")
if not os.path.exists(cross):
    with open(big, "rb") as src, open(cross, "wb") as dst:
        dst.write(src.read(5_000_000))
