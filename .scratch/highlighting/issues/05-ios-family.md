# 05: IOS-like family (ios, iosxe, nxos, iosxr, eos)

Status: ready-for-agent
Blocked by: 01, 03

## Scope

Spec 7.1 for the IOS-like family. Classes: section keywords at the top level, first word, `no`, `shutdown`/`no shutdown`, interfaces (full and short names of all five variants: `GigabitEthernet0/0/1`, `Gi0/1`, `Te1/1/1`, `Ethernet1/1`, `HundredGigE0/0/0/0`, `Port-channel10`, `Vlan10`, `Loopback0`, `Tunnel1`, `mgmt0`, `Management1`, `Bundle-Ether1`), addresses, masks and wildcards, MACs, numbers, VLAN lists, `description`/`remark` text, secrets (`password 7 …`, `secret 5 …`, `key 7 …`, `snmp-server community …`), `!` comments, IOS-XR `!!` and `#` comments, prompts, `banner` bodies and certificate blocks (context across lines). Variant keyword sets for NX-OS (`feature`), IOS-XR (`router bgp` blocks with `!` ends, `RP/0/` prompts, `commit`), EOS (`! device:` header, `management api`).

Detection markers for the family and each variant (spec 5.2).

Keyword sources: spec 7.1 (MIT, Apache-2.0, ISC only); record sources and `THIRD-PARTY-NOTICES`.

## Done when

Golden files for each variant (running config and pasted `show run` with prompt), detection tests, 100 MB/s, linear-time tests (a banner without its end delimiter).
