use std::{
    hint::black_box,
    io::Write,
    process::{Command, Stdio},
    time::Instant,
};

use sect_cli::highlight::{self, Highlighter, Syntax};

fn tags(scanner: &mut dyn Highlighter, bytes: &[u8]) -> Vec<u8> {
    let mut spans = Vec::new();
    let mut out = Vec::new();
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        spans.clear();
        scanner.line(line, &mut spans);
        highlight::write_tags(&mut out, line, &spans).unwrap();
    }
    out
}

#[test]
fn command_and_value_classes() {
    let mut scanner = Syntax::parse("ios").unwrap().highlighter();
    let input = b"interface Gi0/1\r\n description 192.0.2.1 password example\n shutdown\n no shutdown\n ip address 192.0.2.1 255.255.255.0\n ipv6 address 2001:db8::1/64\n mac-address 0200.0000.0001\n switchport trunk allowed vlan 10,20-30,40\naccess-list 42 remark Example's list\nusername example password 7 01112233\nsecret 5 example-secret\nkey 7 example-key\nsnmp-server community EXAMPLE RO 42\n";
    let expected = b"[section]interface[/] [interface]Gi0/1[/]\r\n [keyword]description[/] [string]192.0.2.1 password example[/]\n [state-down]shutdown[/]\n [negation]no[/] [state-up]shutdown[/]\n [keyword]ip[/] address [address]192.0.2.1[/] [address]255.255.255.0[/]\n [keyword]ipv6[/] address [address]2001:db8::1/64[/]\n [keyword]mac-address[/] [mac]0200.0000.0001[/]\n [keyword]switchport[/] trunk allowed vlan [number]10,20-30,40[/]\n[keyword]access-list[/] [number]42[/] remark [string]Example's list[/]\n[keyword]username[/] example password [number]7[/] [secret]01112233[/]\n[keyword]secret[/] [number]5[/] [secret]example-secret[/]\n[keyword]key[/] [number]7[/] [secret]example-key[/]\n[keyword]snmp-server[/] community [secret]EXAMPLE[/] RO [number]42[/]\n";
    assert_eq!(tags(&mut *scanner, input), expected);
}

#[test]
fn skip_keeps_banner_certificate_and_quote_state() {
    let mut scanner = Syntax::parse("ios").unwrap().highlighter();
    for (skipped, printed, expected) in [
        (
            &b"banner motd ^C\r\n! not a comment here\n"[..],
            &b"interface Gi0/1\r\n^C\r\n! after banner\n"[..],
            &b"[string]interface Gi0/1[/]\r\n[string]^C[/]\r\n[comment]! after banner[/]\n"[..],
        ),
        (
            b"crypto pki certificate chain EXAMPLE\n certificate self-signed 01\n",
            b"  02010203\n  quit\n! after certificate\n",
            b"  [string]02010203[/]\n  [keyword]quit[/]\n[comment]! after certificate[/]\n",
        ),
        (
            b"username example secret \"first \\\"quoted\\\" part\n",
            b" continuation\"\ninterface Te1/1/1\n",
            b"[secret] continuation\"[/]\n[section]interface[/] [interface]Te1/1/1[/]\n",
        ),
        (
            b"banner exec %\n! inside\n%\n",
            b"hostname Example\n",
            b"[keyword]hostname[/] Example\n",
        ),
        (
            b"certificate ca 02\n  02010203\n quit\n",
            b"hostname Example\n",
            b"[keyword]hostname[/] Example\n",
        ),
        (
            b"logging \"open\nclosed\"\n",
            b"hostname Example\n",
            b"[keyword]hostname[/] Example\n",
        ),
    ] {
        scanner.skip(skipped);
        assert_eq!(tags(&mut *scanner, printed), expected);
    }
}

#[test]
fn cli_keeps_the_banner_class_for_a_selected_line() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args([
            "--highlight",
            "always",
            "--syntax",
            "ios",
            "--theme",
            "sect-dark",
            "--color-depth",
            "24",
            "needle",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"banner motd \x03\r\n! needle\r\n\x03\r\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let theme = highlight::Theme::DARK;
    assert_eq!(
        output.stdout,
        [
            theme.style(highlight::Class::String),
            b"! ",
            b"\x1b[0m",
            theme.hit(),
            b"needle",
            b"\x1b[0m\r\n"
        ]
        .concat()
    );
}

#[test]
fn detection_uses_running_configs_and_transcripts() {
    for (name, running, transcript) in [
        (
            "ios",
            include_bytes!("highlight/ios/running.in").as_slice(),
            include_bytes!("highlight/ios/show.in").as_slice(),
        ),
        (
            "iosxe",
            include_bytes!("highlight/iosxe/running.in").as_slice(),
            include_bytes!("highlight/iosxe/show.in").as_slice(),
        ),
        (
            "nxos",
            include_bytes!("highlight/nxos/running.in").as_slice(),
            include_bytes!("highlight/nxos/show.in").as_slice(),
        ),
        (
            "iosxr",
            include_bytes!("highlight/iosxr/running.in").as_slice(),
            include_bytes!("highlight/iosxr/show.in").as_slice(),
        ),
        (
            "eos",
            include_bytes!("highlight/eos/running.in").as_slice(),
            include_bytes!("highlight/eos/show.in").as_slice(),
        ),
    ] {
        assert_eq!(highlight::detect(None, running).name(), name, "running");
        assert_eq!(highlight::detect(None, transcript).name(), name, "show");
    }
}

#[test]
fn detection_does_not_choose_ios_for_other_families() {
    for sample in [
        &b"#\nsysname Example\n#\ninterface GigabitEthernet0/0/1\n undo shutdown\n#\n"[..],
        b"version 7.1.070\nsysname Example\n#\ninterface GigabitEthernet1/0/48\n undo shutdown\n#\n",
        b"system {\n host-name Example;\n}\ninterfaces {\n ge-0/0/1 {\n }\n}\n",
        b"example> show configuration | display set\nset system host-name example\nset interfaces ge-0/0/1 description Example\n",
        b"# dec/02/2026 by RouterOS 7.0\n/ip address\nadd address=192.0.2.1/24 interface=ether1\n",
        b"Example # show\nconfig system interface\n edit port1\n  set ip 192.0.2.1 255.255.255.0\n next\nend\n",
        b"A:Example# configure\nconfigure\n    port 1/1/c1/1\nexit all\n",
        b"# Change note\n\nExample configuration.\n\n- One\n- Two\n",
        b"INFO hostname updated\nERROR retry in 10ms\n",
        b"{\"hostname\":\"Example\",\n \"enabled\":true}\n",
        b"{\"hostname\":\"Example\"}\n{\"interface\":\"Ethernet1\"}\n",
        b"hostname: Example\ninterfaces:\n  - Ethernet1\n",
        b"[router]\nhostname = \"Example\"\ninterface = \"Gi0/1\"\nfeature = \"ospf\"\n",
        b"<router>\n  <hostname>Example</hostname>\n</router>\n",
        b"! An exclamation in prose\nA second line.\n",
    ] {
        let name = highlight::detect(None, sample).name();
        assert!(
            !matches!(name, "ios" | "iosxe" | "nxos" | "iosxr" | "eos"),
            "{name}: {sample:?}"
        );
    }
}

#[test]
fn unterminated_banner_scales_with_input() {
    let measure = |size| {
        let body = vec![b'x'; size];
        let mut scanner = Syntax::parse("ios").unwrap().highlighter();
        let mut spans = Vec::new();
        scanner.line(b"banner motd ^C\n", &mut spans);
        (0..5)
            .map(|_| {
                let start = Instant::now();
                for _ in 0..64 {
                    spans.clear();
                    scanner.line(black_box(&body), &mut spans);
                    assert_eq!(spans.len(), 1);
                    assert_eq!(spans[0].range, 0..size);
                    assert_eq!(spans[0].class, highlight::Class::String);
                }
                start.elapsed()
            })
            .min()
            .unwrap()
    };
    let small = measure(1 << 20);
    let large = measure(4 << 20);
    let ratio = large.as_secs_f64() / small.as_secs_f64();
    eprintln!("unterminated banner, 64 scans: {small:?}, {large:?}, {ratio:.2}x");
    assert!(
        large < small * 12 + std::time::Duration::from_millis(250),
        "4x bytes took {ratio:.2}x time"
    );
}
