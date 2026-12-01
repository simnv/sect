# Verified `| section` semantics

Research date 2026-12-01. The verdicts apply to the cited documentation, source code, and published CLI captures. No devices were queried for this report. For hypotheses with multiple claims, UNKNOWN means a material part remains open. REFUTED means at least one stated claim has a counterexample.

## H1 — CONFIRMED — IOS and IOS-XE follow indentation for ordinary lines

For `section include` and its default shorthand, a match can start at any indentation level. The output includes the match and its immediately following deeper lines. An ordinary line at the same or shallower indentation ends that span. Later matches can start other spans. Cisco's IOS reference calls the retained lines associated entries, and documents a one-line result when there are none. [Cisco IOS command reference](https://www.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s1.html#:~:text=If%20there%20are%20no%20associated%20entries).

Joseph Doherty's IOS capture in Cisco Modeling Labs shows two policies with two indented levels. A search for `map` returns both policy headings and their contents. A search for `default` returns the class blocks without their policy headings. A search for `queue` returns one leaf and omits the equal-indent `random-detect` below it. A search for `x` retains `policy-map x` and the separate matching `service-policy x` under `policy-map y`, while omitting that second policy heading and its unmatched class heading. This directly supports the equal- and shallower-indent boundaries on ordinary lines. [IOS lab transcript](https://community.cisco.com/t5/switching/how-many-sections-in-running-config-command/td-p/5211530#:~:text=From%20a%20couple%20of%20recent%20replies).

Cisco's IOS-XE lab uses `section bgp` on nested address-family configuration. The output retains the address-family blocks and their deeper commands. It shows a single copy of lines containing `bgp` within the already selected block. This provides one overlap example for XE. Tab width, empty lines, and the behavior of `section exclude` with child matches remain open. See H8 for separator and banner behavior. [Cisco IOS-XE SDA lab](https://www.cisco.com/c/en/us/support/docs/cloud-systems-management/dna-center/213525-sda-steps-to-configure-fusion-router.html#:~:text=SDA%2DBorder2%23show%20run%20%7C%20section%20bgp).

## H2 — CONFIRMED — IOS child matches omit their parent

The IOS CML `section default` output starts at the indented `class class-default` line and retains the deeper queue commands. Neither `policy-map` heading appears. The same capture shows a leaf-only result for `section queue`. An IOS interface `description` with no deeper lines follows the leaf rule. [IOS lab transcript](https://community.cisco.com/t5/switching/how-many-sections-in-running-config-command/td-p/5211530#:~:text=sh%20run%20%7C%20section%20default).

## H3 — UNKNOWN — EOS returns the enclosing block, multiple patterns unverified

The enclosing-block behavior is confirmed for `show running-config`. Arista publishes a `section access-group` output that includes `interface Ethernet1` above the matching child `ip access-group testIpAcl out`. Gary Donahue reports that EOS prints the entire matching section in his Arista 7280 lab. In the transcript, `section bgp` finds `description BGP uplink` and includes its `interface Ethernet1` heading. The output also includes unmatched neighbor commands in a BGP block and illustrates case-insensitive matching by default on that device. The interface example has a single visible child, so the inclusion of unmatched interface siblings in a child-only match relies on the author's stated rule. [Arista advisory transcript, page 3](https://www.arista.com/ko/support/advisories-notices/security-advisory/19908-security-advisory-0102?format=pdf&tmpl=component#page=3), [Arista Warrior, 2nd edition, chapter 8](https://www.oreilly.com/library/view/arista-warrior-2nd/9781491953037/ch08.html), [readable copy of the lab transcript](https://dokumen.pub/arista-warrior-2nbsped-9781491953044.html#:~:text=With%20this%20powerful%20command).

Donahue describes one regular expression argument. I found no Arista syntax reference or capture establishing whether `| section a b` accepts two independent patterns, treats `a b` as one expression, or rejects that form. Arista's manual shows `show running-config section TEST` without a pipe and documents `show active` to display the active configuration for the current mode. [Arista session management manual](https://www.arista.com/en/um-eos/eos-session-management-commands#:~:text=show%20running%2Dconfig%20section%20TEST), [Arista CLI manual](https://www.arista.com/en/um-eos/eos-command-line-interface-cli#:~:text=Type%20show%20active).

## H4 — CONFIRMED — NX-OS section uses the matched line and deeper lines

Cisco's `show running-config | ?` transcript for Nexus 3600 NX-OS 10.6(x) describes `section` as retaining matching lines and the more-indented lines that follow. This gives the IOS-style rule for ordinary lines, including a child match starting at that child. A Nexus field transcript shows `section "router bgp"` returning the heading, neighbor blocks, and their deeper address-family commands. The author reports quoting patterns with spaces on NX-OS. [Cisco NX-OS CLI guide](https://www.cisco.com/c/en/us/td/docs/dcn/nx-os/nexus3600/106x/configuration/fundamentals/cisco-nexus-3600-nx-os-fundamentals-configuration-guide-release-106x/unnderstanding-cli.html#:~:text=Searching%20and%20Filtering%20show%20Command%20Output), [Nexus lab transcript](https://www.it-enjoy.com/entry/2020/08/11/124220#section).

The same built-in help lists `begin`, `count`, `egrep`, `grep`, `head`, `last`, `xml`, `no-more`, `sed`, `sort`, `uniq`, and `wc`. Cisco's Nexus 9000 10.4(x) reference independently documents `| json` and `| json-pretty` as output-format selectors, plus `| xml`. The evidence for JSON is from a different platform and release than the 3600 help, which omits it from `show running-config | ?`. [Nexus 3600 CLI help](https://www.cisco.com/c/en/us/td/docs/dcn/nx-os/nexus3600/106x/configuration/fundamentals/cisco-nexus-3600-nx-os-fundamentals-configuration-guide-release-106x/unnderstanding-cli.html#:~:text=Count%20words%2C%20lines%2C%20characters), [Nexus 9000 XML and JSON reference](https://www.cisco.com/c/en/us/td/docs/dcn/nx-os/nexus9000/104x/command-reference/show/b_n9k_show_commands_104x/m_show_xml.html).

## H5 — CONFIRMED — IOS regex syntax, case, and the single expression

The IOS command grammar has one `regular-expression` argument. Cisco's IOS reference uses `show running | section exclude ip access | access list`, which demonstrates spaces and alternation within that argument. The CCIE Pursuit lab shows empty output for `section serial` and results for `section Serial` on the same router. [Cisco IOS section syntax](https://www.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s1.html#:~:text=show%20command%20%7C%20section), [Cisco IOS alternation example](https://www.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s4.html#:~:text=To%20exclude%20ACL%20information), [IOS case-sensitivity transcript](https://cciepursuit.wordpress.com/2007/07/17/must-use-command-filtering-output-with-the-section-command/#:~:text=case%2Dsensitive).

Cisco documents case-sensitive CLI output search with ERE-like constructs such as `+`, `?`, `|`, character classes, anchors, and parentheses. The Cisco `_` metacharacter matches string boundaries and selected separators. The guide's anchoring prose lists space, comma, braces, parentheses, and underscore. The same guide specifies `\_` for a literal underscore. This substantiates the Cisco dialect at the CLI output-search level. A `section`-specific `_` capture and full POSIX equivalence remain unverified. [Cisco IOS-XE CLI output search regex reference](https://www.cisco.com/c/en/us/td/docs/routers/ios-xe/system-management/system-management/m_cf-cli-search.html#:~:text=Contrast%20these%20anchoring%20characters).

## H6 — REFUTED — ASA also supports a count pipe

The ASA 9.23 guide lists the regex filters `begin`, `include`, `exclude`, and `grep` including `grep -v`. It also shows `show running-config | count` and `grep -c`, which refutes the exhaustive ASA list in H6. `section` is absent from the documented filter syntax. ASA accepts `show running-config [all] [command]` to select related configuration directly. [Cisco ASA 9.23 CLI guide](https://www.cisco.com/c/en/us/td/docs/security/asa/asa923/configuration/general/asa-923-general-config/ref-cli.html#:~:text=show%20running%2Dconfig%20%7C%20count).

Cisco's IOS XR CLI help transcript omits `section` and lists `begin`, `include`, `exclude`, and `utility`, among other options. Cisco documents `show version | utility egrep expr uptime linenum` and gives `show running-config router bgp 1` as a hierarchy example in its 26.x BGP guide. The absence claim applies to the documented XR CLI and the published help transcript. [Cisco XR pipe help transcript](https://community.cisco.com/t5/tkb-%E3%82%B5%E3%83%BC%E3%83%93%E3%82%B9%E3%83%97%E3%83%AD%E3%83%90%E3%82%A4%E3%83%80-%E3%83%89%E3%82%AD%E3%83%A5%E3%83%A1%E3%83%B3%E3%83%88/ios-xr-show-command-%E3%81%A7%E4%BD%BF%E3%81%88%E3%82%8B-pipe-%E3%81%AE%E6%A7%98%E3%80%85%E3%81%AA%E6%B4%BB%E7%94%A8%E6%96%B9%E6%B3%95/ta-p/5312646), [Cisco XR `utility egrep`](https://www.cisco.com/c/en/us/td/docs/iosxr/cisco8000/system-management/b-system-management/m-utility-commands.html#:~:text=utility%20egrep%20expr%20uptime%20linenum), [Cisco XR 26.x hierarchy example](https://www.cisco.com/c/en/us/td/docs/iosxr/ncs5500/bgp/26xx/configuration/guide/b-bgp-cg-ncs5500-26xx/implementing-bgp.html#:~:text=show%20running%2Dconfig%20router%20bgp%201).

## H7 — CONFIRMED — Junos and the closest commands on other platforms

- **Junos.** The pipe reference lists `find` to start at a matching line, `match` to retain matches, and `except` to remove them. Its list omits `section`. `display set` renders configuration as commands, which can then be filtered with `match`. Select a configuration subtree by path, for example `show configuration system syslog`. [Junos pipe reference](https://www.juniper.net/documentation/us/en/software/junos/cli-reference/topics/ref/command/pipe.html), [Junos display set example](https://www.juniper.net/documentation/us/en/software/junos/cli/topics/topic-map/junos-configuration-viewing.html), [Junos hierarchy example](https://www.juniper.net/documentation/us/en/software/junos/cli/topics/topic-map/junos-configuration-managing.html).
- **FRRouting `vtysh`.** `| include REGEX` returns matching lines using POSIX ERE. In the shared CLI parser, `handle_pipe_action` recognizes `include` and rejects unknown actions, including `section`. The output path splits on newlines and filters by regex without checking indentation. [FRR pipe actions](https://docs.frrouting.org/en/latest/basic.html#pipe-actions), [FRR pipe parser](https://github.com/FRRouting/frr/blob/master/lib/command.c#L1082-L1128), [FRR output filter](https://github.com/FRRouting/frr/blob/master/lib/vty.c#L167-L258).
- **VyOS.** The project documents `match` and `no-match` as line filters using POSIX ERE, along with `count`, `more`, and `no-more`. The published pipe list has no `section`. Configuration mode supports scoped commands such as `show protocols bgp` and the `| commands` renderer. Operational mode offers `show configuration commands` for the whole configuration as `set` statements. [VyOS pipe examples](https://blog.vyos.io/vyos-cli-pipes), [VyOS CLI guide](https://docs.vyos.io/en/rolling/cli.html#show-configuration-commands).
- **Huawei VRP.** Huawei's S9300 command table gives `display current-configuration | { begin | exclude | include } regular-expression` and supports direct selection by configuration type or interface. Huawei publishes examples of `display current-configuration configuration user-interface`, `display current-configuration | include http`, and `display this` in a specific view. I found no evidence for `| section include` on the documented family. [Huawei S9300 manual, mirrored](https://www.manualslib.com/manual/1306819/Huawei-S9300.html?page=18), [Huawei configuration-type capture](https://info.support.huawei.com/network/ptmngsys/Web/tsrev_ce/en/content/ce/03_edesk_dc_telnet_login_failure/edesk_dc_telnet_login_failure_edesk003.html), [Huawei include capture](https://info.support.huawei.com/network/ptmngsys/Web/tsrev_s/en/content/s/04_edesk_web_system_cannot_login/edesk_web_system_cannot_login_edesk002.html), [Huawei current-view capture](https://info.support.huawei.com/network/ptmngsys/Web/tsrev_ce/en/content/ce/05_edesk_dc_snmp_cannot_get_infromation_from_NMS/edesk_dc_snmp_cannot_get_infromation_from_NMS_edesk001.html).
- **MikroTik RouterOS.** The console scopes commands by menu. `print where` filters objects by properties and `<menu> export` exports configuration from that menu. `export terse` gives full command paths on individual lines. The documented console and export commands have no `| section` counterpart. [RouterOS `print where` capture](https://help.mikrotik.com/docs/spaces/ROS/pages/74678285/Route%20Selection%20and%20Filters), [RouterOS console](https://help.mikrotik.com/docs/spaces/ROS/pages/8978498/Console), [RouterOS configuration export](https://help.mikrotik.com/docs/spaces/ROS/pages/328155/Configuration%20Management).

## H8 — UNKNOWN — Indented separators survive, banner boundary details remain open

- **Indented `!` is confirmed.** Cisco's IOS-XE SDA lab shows `section vrf definition Campus` retaining the one-space ` !` after `rd` and continuing to the address-family. The same lab shows several indented ` !` lines inside `section bgp`. These are consistent with H1. [Cisco IOS-XE SDA lab](https://www.cisco.com/c/en/us/support/docs/cloud-systems-management/dna-center/213525-sda-steps-to-configure-fusion-router.html#:~:text=show%20run%20%7C%20section%20vrf%20definition%20Campus).
- **Column-zero `!` has inconsistent published evidence.** The IOS reference's filtered interface output has no separator lines. Cisco's IOS-XE BGP aggregation guide prints a column-zero `!` immediately after one `section router bgp` result and shows a later example with the same pattern and no trailing separator. The first example lacks a trailing prompt before `!`, but the guide does not establish whether the author inserted it or the router emitted it. Whether a pattern such as `^!$` selects plain separators as its own matches remains open. [IOS interface example](https://www.cisco.com/c/en/us/td/docs/ios/fundamentals/command/reference/cf_book/cf_s1.html#:~:text=Router%23%20show%20running%2Dconfig%20%7C%20section%20include%20interface), [IOS-XE BGP aggregation transcripts](https://www.cisco.com/c/en/us/support/docs/ip/border-gateway-protocol-bgp/226073-configure-bgp-route-aggregation-on-ios.html).
- **Banner body lines can match independently.** The IOS CML `section x` transcript prints a `banner exec` header and three column-zero body lines containing `x` in words such as `expressly`. The transcript shows no complete body or closing delimiter. Cisco separately documents delimiter-based multiline banner configuration. H1 predicts that a deliberate header-only match stops at a column-zero body line. I found no paired raw and filtered banner capture that confirms the exact output for `^banner`, blank or indented body lines, or the delimiter line. [IOS CML banner excerpt](https://community.cisco.com/t5/switching/how-many-sections-in-running-config-command/td-p/5211530#:~:text=sh%20run%20%7C%20section%20x), [Cisco IOS banner grammar](https://www.cisco.com/c/en/us/td/docs/ios-xml/ios/fundamentals/command/cf_command_ref/A_through_B.html#:~:text=Follow%20the%20banner%20login%20command).

## Vendor differences

| Platform | Section behavior in the cited evidence | Other relevant CLI forms |
| --- | --- | --- |
| Cisco IOS / IOS-XE | `section [include \| exclude] REGEX`. Default include starts at the matching line and retains deeper lines. Child matches omit parents. See H1, H2, H5, H8. | `begin`, `include`, `exclude` |
| Arista EOS | Child match returns the enclosing running-config block. The published examples show case-insensitive matching and leave multiple independent arguments open. See H3. | `show active` in config mode, `show running-config section …` |
| Cisco NX-OS | CLI help documents the match and following deeper lines. See H4. | `begin`, `count`, `egrep`, `grep`, `head`, `last`, `no-more`, `sed`, `sort`, `uniq`, `wc`. `xml` and `json` where supported. |
| Cisco ASA | `section` absent from documented ASA 9.23 filter syntax. See H6. | `begin`, `include`, `exclude`, `grep`, `count`, `show running-config [all] [command]` |
| Cisco IOS XR | `section` absent from cited CLI help. See H6. | `begin`, `include`, `exclude`, `utility egrep`, `show running-config <hierarchy>` |
| Junos | `section` absent from the pipe reference. See H7. | `find`, `match`, `except`, `display set`, `show configuration <hierarchy>` |
| FRRouting `vtysh` | Pipe parser recognizes `include`, with no `section` branch. See H7. | `include REGEX` |
| VyOS | `section` absent from the published pipe list. See H7. | `match`, `no-match`, `commands`, scoped `show` |
| Huawei VRP | Cited S9300 syntax has no `section include`. See H7. | `begin`, `exclude`, `include`, `display current-configuration configuration <type>`, `display this` |
| MikroTik RouterOS | Menu-scoped configuration export and object filters. See H7. | `print where`, `<menu> export`, `export terse` |

## Test fixtures

Each input block is the complete text passed to the filter. Each output block is the expected text, with LF line endings and a final LF. Preserve the leading spaces. Prompts and command echoes sit outside the fixture. The input and output pairs are synthetic, derived from the cited rules and transcripts.

### Fixture 1 — IOS top-level match with two indentation levels

Derived from rule H1. Pattern `^policy-map BLUE$`.

Input

```text
hostname r1
policy-map BLUE
 class VOICE
  priority percent 10
 class class-default
  fair-queue
policy-map GREEN
 class class-default
  bandwidth percent 25
end
```

Expected output

```text
policy-map BLUE
 class VOICE
  priority percent 10
 class class-default
  fair-queue
```

### Fixture 2 — IOS child block ends at a same-indent sibling

Derived from rule H1 and H2. Pattern `^ class VOICE$`.

Input

```text
policy-map BLUE
 class VOICE
  priority percent 10
 class class-default
  fair-queue
policy-map GREEN
 class VOICE
  bandwidth percent 25
end
```

Expected output

```text
 class VOICE
  priority percent 10
 class VOICE
  bandwidth percent 25
```

### Fixture 3 — IOS description match at a leaf

Derived from rule H2. Pattern `^ description uplink$`.

Input

```text
interface GigabitEthernet0/0
 description uplink
 ip address 192.0.2.1 255.255.255.0
interface GigabitEthernet0/1
 description access
 shutdown
end
```

Expected output

```text
 description uplink
```

### Fixture 4 — IOS alternation, literal spaces, and case

Derived from rule H1 and H5. Pattern `^ description uplink$|^router ospf 20$`.

Input

```text
interface Loopback10
 description UPLINK
 ip address 192.0.2.10 255.255.255.255
interface Loopback20
 description uplink
 ip address 192.0.2.20 255.255.255.255
router ospf 20
 router-id 192.0.2.20
router ospf 30
 router-id 192.0.2.30
end
```

Expected output

```text
 description uplink
router ospf 20
 router-id 192.0.2.20
```

### Fixture 5 — NX-OS match starts at a neighbor

Derived from rule H4. Pattern `^  neighbor 192[.]0[.]2[.]2$`. Quote the pattern when entering it on the Nexus CLI.

Input

```text
router bgp 64512
  router-id 192.0.2.1
  neighbor 192.0.2.2
    remote-as 64513
    address-family ipv4 unicast
      send-community
  neighbor 192.0.2.3
    remote-as 64514
interface loopback0
  ip address 192.0.2.1/32
```

Expected output

```text
  neighbor 192.0.2.2
    remote-as 64513
    address-family ipv4 unicast
      send-community
```

### Fixture 6 — IOS-XE retains an indented `!`

Derived from rule H8 for indented separators. Pattern `^vrf definition BLUE$`.

Input

```text
vrf definition BLUE
 rd 64512:10
 !
 address-family ipv4
  route-target export 64512:10
 exit-address-family
vrf definition GREEN
 rd 64512:20
end
```

Expected output

```text
vrf definition BLUE
 rd 64512:10
 !
 address-family ipv4
  route-target export 64512:10
 exit-address-family
```

### Fixture 7 — EOS retains the parent of a matching child

Derived from rule H3 for the confirmed parent case. Pattern `access-group`.

Input

```text
hostname leaf1
!
interface Ethernet1
   ip access-group EDGE-IN in
!
interface Ethernet2
   description storage
!
```

Expected output

```text
interface Ethernet1
   ip access-group EDGE-IN in
```
