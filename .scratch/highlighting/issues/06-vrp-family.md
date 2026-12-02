# 06: VRP-like family (vrp, comware)

Status: ready-for-agent
Blocked by: 01, 03

## Scope

Spec 7.1 for Huawei VRP and H3C Comware: `#` separators and comments, `sysname`, `undo` as negation, `shutdown`/`undo shutdown`, interfaces (`GigabitEthernet0/0/1`, `GE1/0/1`, `XGigabitEthernet`, `100GE1/0/1`, `Eth-Trunk1`, `Vlanif10`, `LoopBack0`, `Bridge-Aggregation1`, `Ten-GigabitEthernet1/0/1`), `description` text, secrets (`cipher`, `irreversible-cipher`, `simple`), `return` at the end, `<HUAWEI>` and `[HUAWEI]` prompts. Comware variant markers.

No dedicated grammar with a usable licence exists (see research). Write the keyword lists from vendor documentation knowledge; do not copy from unlicensed sources.

## Done when

Golden files for both variants, detection tests, 100 MB/s, linear-time tests.
