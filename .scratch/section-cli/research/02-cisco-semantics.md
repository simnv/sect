# Section output semantics: evidence and open questions

Status: partial research, 2026-12-01. VERIFIED means the cited source was opened and supports the stated claim; UNVERIFIED identifies a hypothesis or an unanswered question. No device was tested. Do not treat this report as a complete compatibility specification.

## IOS and IOS-XE

- VERIFIED: Cisco IOS syntax is `show command | section [include | exclude] regular-expression`; `include` is the default. The documentation says matching lines and associated entries are shown; if no entries are associated, only the matching line is shown. It does not define association algorithmically. [Cisco IOS command reference](https://spg.xgslb-v3.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s1.pdf#page=11).
- VERIFIED: An independently published explanation describes a section as a line and the indented lines following it. [N-Study](https://www.n-study.com/en/cisco-basic/show-filter/). Cisco's interface example shows consecutive headings and children without separator lines in the result. [Cisco training material](https://elhacker.info/manuales/Redes/Cisco/Routing/BGP/Building%20Core%20Networks%20with%20OSPF%2C%20IS-IS%2C%20BGP%2C%20and%20MPLS.pdf#page=34).
- UNVERIFIED: The precise termination rule at equal versus lesser indentation, tab expansion, blank lines, `!` lines, and three or more nesting levels has not been established. Nor has behavior for a matching child, overlap and deduplication, or `section exclude` when only a child matches. The documentation's phrase “associated entries” does not establish whether parents are included. Device captures are needed before implementing these as exact semantics.
- UNVERIFIED: Exact regex dialect, `section` case sensitivity, and whether multiple independent pattern arguments are accepted have not been established. Cisco's XE documentation describes case-sensitive regular expressions for ordinary output modifiers, but does not prove every `section` variant. [Cisco XE guide](https://www.cisco.com/c/en/us/td/docs/ios/ios_xe/fundamentals/configuration/guide/2_xe/cf_xe_book.pdf#page=25).

## Other systems

| Platform | Evidence and limits |
|---|---|
| IOS XR | VERIFIED: XR 3.7 documents `begin`, `include`, `exclude`, and `file` for show output, with no `section` in that documented syntax; this is not proof about every newer release. [Cisco XR reference](https://www.cisco.com/en/US/docs/ios_xr_sw/iosxr_r3.7/system_management/command/reference/yr37conf.html). |
| NX-OS | UNVERIFIED: exact syntax and hierarchy, regex and version differences need device documentation or captures. |
| ASA | UNVERIFIED: section behavior and version support not established. |
| Arista EOS | VERIFIED: Arista documents `show active` inside configuration mode to display settings for that mode; this is a mode-scoped alternative, not proof of pipe semantics. [EOS manual](https://www.arista.com/en/support/advisories-notices/end-of-support/77-support/quick-start-guide/um-eos?start=160). UNVERIFIED: `| section` details. |
| Junos | UNVERIFIED: Juniper's search result describes `find`, `match`, `count`, and `no-more`, but the source redirected and could not be opened; verify [Juniper guide](https://www.juniper.net/documentation/us/en/software/junos/cli/topics/topic-map/filtering-operational-command.html). Hierarchical behavior and `display set` remain open. |
| FRRouting vtysh | UNVERIFIED: section filter availability and semantics. |
| VyOS | UNVERIFIED: section filter availability and semantics. |
| Huawei VRP | UNVERIFIED: section include/exclude/begin syntax and semantics. |
| MikroTik | UNVERIFIED: closest equivalent and semantics. |

## Sibling modifiers

VERIFIED for IOS in Cisco's training CLI help: `include` selects matching lines; `exclude` removes matching lines; `begin` starts at a matching line; `redirect` writes to URL; `append` adds redirected output to a supporting URL; `tee` copies output to URL. The help does not specify whether tee also displays on screen. [Cisco training material](https://elhacker.info/manuales/Redes/Cisco/Routing/BGP/Building%20Core%20Networks%20with%20OSPF%2C%20IS-IS%2C%20BGP%2C%20and%20MPLS.pdf#page=34). VERIFIED: XR 3.7 has begin/include/exclude and file as above. UNVERIFIED: `count`, `until`, `no-more`, cross-vendor availability, and tee's screen behavior.

## Surprises and test evidence

VERIFIED: A search with no associated entries can print only the matching line, rather than a whole configuration stanza. [Cisco IOS reference](https://spg.xgslb-v3.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s1.pdf#page=11). UNVERIFIED: Banner, route-map, comment and child-line edge cases require actual captures; no trustworthy exact outputs were established.

The following are documented output examples, not full input/output fixtures: their sources do not show the complete unfiltered input. They therefore cannot alone serve as byte-exact conformance tests.

VERIFIED: Cisco's `section include interface` example prints four interface headings, each followed by ` shutdown` and ` no cdp enable`, without intervening separator lines. [Reference](https://spg.xgslb-v3.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s1.pdf#page=11).

VERIFIED: Another Cisco example prints Ethernet0/0, Serial0/0 and Ethernet0/1 blocks and their indented settings for `section interface`. [Training material](https://elhacker.info/manuales/Redes/Cisco/Routing/BGP/Building%20Core%20Networks%20with%20OSPF%2C%20IS-IS%2C%20BGP%2C%20and%20MPLS.pdf#page=34).

VERIFIED: An educational example prints an EIGRP heading and four indented settings for `section router eigrp`. [Vermont State University slides](https://www.pchapin.org/VTSU/cis-3210/Slides/Static-Routing.pdf#page=27).

Remaining work: collect complete raw input and output captures across real device versions, especially child-only matches, nested blocks, blank and separator lines, banner bodies, exclude and overlapping matches; investigate each missing platform and regex dialect before declaring conformance.
