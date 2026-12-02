use std::{hint::black_box, time::Instant};

use sect_cli::highlight::{self, Highlighter, Syntax};

fn tags(line: &[u8]) -> Vec<u8> {
    let mut spans = Vec::new();
    Syntax::TEXT.highlighter().line(line, &mut spans);
    let mut out = Vec::new();
    highlight::write_tags(&mut out, line, &spans).unwrap();
    out
}

#[test]
fn address_forms_and_limits() {
    for address in [
        "192.0.2.0/0",
        "203.0.113.1/32",
        "::",
        "::/0",
        "::1",
        "2001:db8::",
        "2001:db8::1",
        "12:30::1",
        "2001:DB8:0:1:2:3:4:5",
        "2001:db8:0:1:2:3:192.0.2.1",
        "::FFFF:192.0.2.1/128",
    ] {
        let line = format!("({address})\r\n");
        assert_eq!(
            tags(line.as_bytes()),
            format!("([address]{address}[/])\r\n").as_bytes()
        );
    }
    let bad = b"999.0.2.1 192.0.2.1/33 2001:db8::1/129 2001::db8::1 example::1 ::1suffix";
    assert_eq!(tags(bad), bad);
}

#[test]
fn time_is_not_an_address_or_a_mac() {
    for time in [
        "09:30",
        "12:30:45",
        "12:30:45.123",
        "2026-12-02",
        "2026-12-02T12:30:45Z",
        "2026-12-02 12:30:45.123-0530",
        "Dec  2 12:30:45",
        "*Mar  1 00:00:01.123",
    ] {
        let line = format!("[{time}]");
        assert_eq!(
            tags(line.as_bytes()),
            format!("[[time]{time}[/]]").as_bytes()
        );
    }
    let line = b"99:99:99 12:30:45:00:00:01";
    assert_eq!(tags(line), b"99:99:99 [mac]12:30:45:00:00:01[/]");
}

#[test]
fn cisco_severity_maps_all_eight_levels() {
    for (severity, class) in [
        (0, "log-error"),
        (1, "log-error"),
        (2, "log-error"),
        (3, "log-error"),
        (4, "log-warn"),
        (5, "log-info"),
        (6, "log-info"),
        (7, "log-debug"),
    ] {
        let line = format!("%FAC-{severity}-MNEM:");
        assert_eq!(
            tags(line.as_bytes()),
            format!("[{class}]%FAC-{severity}-MNEM[/]:").as_bytes()
        );
    }
    let bad = b"%FAC-8-MNEM %FAC-4- %FAC-X-MNEM";
    assert_eq!(tags(bad), bad);
}

#[test]
fn token_boundaries_resolve_overlap() {
    let input = br#"level="ERROR" dst=https://example.com/?n=23 note='it\'s up' -2.5ms +4e+2Hz 99% INFO: down, up. longwordINFO status=warn"#;
    let want = br#"[key]level[/]=[string]"ERROR"[/] [key]dst[/]=[url]https://example.com/?n=23[/] [key]note[/]=[string]'it\'s up'[/] [number]-2.5ms[/] [number]+4e+2Hz[/] [number]99%[/] [log-info]INFO[/]: [state-down]down[/], [state-up]up[/]. longwordINFO [key]status[/]=[log-warn]warn[/]"#;
    assert_eq!(tags(input), want);
    let controls = b"\x1b[31m\x00\xff INFO\r\n";
    assert_eq!(tags(controls), b"\x1b[31m\x00\xff [log-info]INFO[/]\r\n");
    assert_eq!(
        tags(b"unclosed \"quote up"),
        b"unclosed \"quote [state-up]up[/]"
    );
}

#[test]
fn skip_does_not_change_plain_text_tokens() {
    let mut lexer = Syntax::TEXT.highlighter();
    lexer.skip(b"unclosed \"quote\r\n%FAC-4-MNEM\n");
    let mut spans = Vec::new();
    let line = b"up 192.0.2.1\n";
    lexer.line(line, &mut spans);
    let mut out = Vec::new();
    highlight::write_tags(&mut out, line, &spans).unwrap();
    assert_eq!(out, tags(line));
    assert_eq!(out, b"[state-up]up[/] [address]192.0.2.1[/]\n");
}

#[test]
#[ignore = "manual timing check; CI counts quote search work"]
fn long_hostile_lines_scale_linearly() {
    fn measure(scanner: &mut dyn Highlighter, line: &[u8]) -> f64 {
        let mut spans = Vec::new();
        let mut measure = || {
            let start = Instant::now();
            for _ in 0..8 {
                spans.clear();
                scanner.line(black_box(line), &mut spans);
                black_box(&spans);
            }
            start.elapsed().as_secs_f64()
        };
        (0..3).map(|_| measure()).fold(f64::INFINITY, f64::min)
    }

    let mut scanner = Syntax::TEXT.highlighter();
    for hostile in [
        b"2001:::db8::: badkey-12. ".as_slice(),
        br#"https://( "" "\\" "#,
    ] {
        let short = hostile.repeat(8192);
        compare(&mut *scanner, &short, &short.repeat(2));
    }

    let long_line = |count| [b"\" ".as_slice(), &br#"\"  "#.repeat(count)].concat();
    compare(&mut *scanner, &long_line(32768), &long_line(65536));
    compare(
        &mut *scanner,
        &b"1-9.2-9.".repeat(8192),
        &b"1-9.2-9.".repeat(16384),
    );

    fn compare(scanner: &mut dyn Highlighter, short: &[u8], long: &[u8]) {
        let a = measure(scanner, short);
        let b = measure(scanner, long);
        let ratio = b / a;
        eprintln!(
            "{:?} {} to {} bytes: {a:.6}s to {b:.6}s ({ratio:.2}x)",
            String::from_utf8_lossy(&short[..20.min(short.len())]),
            short.len(),
            long.len()
        );
        assert!(ratio < 3.2);
    }
}
