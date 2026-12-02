use std::{hint::black_box, time::Instant};

use sect_cli::highlight::{self, Class, Span, Syntax};

fn syntax(name: &str) -> Syntax {
    Syntax::parse(name).unwrap()
}

fn spans(name: &str, before: &[u8], line: &[u8]) -> Vec<Span> {
    let mut scanner = syntax(name).highlighter();
    scanner.skip(before);
    let mut spans = Vec::new();
    scanner.line(line, &mut spans);
    spans
}

#[test]
fn detect_network_exports_and_transcripts() {
    for (name, sample) in [
        (
            "routeros",
            &b"/ip address\nadd address=192.0.2.1/24 interface=ether1\n"[..],
        ),
        (
            "routeros",
            b"[example@MikroTik] > /ipv6 route print\nFlags: A - ACTIVE\n",
        ),
        (
            "fortios",
            b"config system interface\n edit port1\n  set ip 192.0.2.1 255.255.255.0\n next\nend\n",
        ),
        (
            "fortios",
            b"config vdom\n edit root\n  set nat enable\n  set status up\n next\nend\n",
        ),
        (
            "fortios",
            b"FGT # show system interface\nset description example\n",
        ),
        ("sros", b"configure\n    port 1/1/c1/1\nexit all\n"),
        ("sros", b"configure port 1/1/c1/1\nexit all\n"),
        (
            "sros",
            b"port {\n    1/1/c1/1 {\n        admin-state enable\n    }\n}\n",
        ),
        (
            "sros",
            b"[gl:/configure port 1/1/c1/1]\nA:example@node# info\n",
        ),
        ("text", b"configure\njust some text\n"),
        ("text", b"next\nend\n"),
        ("text", b"/ip address\nA:example#\n"),
    ] {
        assert_eq!(highlight::detect(None, sample).name(), name, "{sample:?}");
    }
}

#[test]
fn routeros_continuation_keeps_context_after_skip() {
    assert_eq!(
        spans(
            "routeros",
            b"add password=\\\r\n",
            b"    example-secret interface=ether1\r\n"
        ),
        [
            Span::new(4, 18, Class::Secret),
            Span::new(19, 28, Class::Key),
            Span::new(29, 35, Class::Interface),
        ],
    );
    assert_eq!(
        spans(
            "routeros",
            b"add comment=\"example\\\n",
            b"# value\" disabled=yes\n"
        ),
        [
            Span::new(0, 8, Class::String),
            Span::new(9, 17, Class::Key),
            Span::new(18, 21, Class::StateDown),
        ],
    );
    assert_eq!(
        spans("routeros", b"# not a continuation \\\n", b"/ip address\n"),
        [Span::new(0, 11, Class::Section)],
    );
}

#[test]
fn multiline_quotes_keep_their_class_after_skip() {
    for (name, before, line, end, class) in [
        (
            "fortios",
            &b"config system admin\nedit example\nset password \"ENC prefix\n"[..],
            &b"suffix\"\n"[..],
            7,
            Class::Secret,
        ),
        (
            "sros",
            &b"configure {\n  description \"a\\\"b\n"[..],
            &b" # still text\" }\n"[..],
            14,
            Class::String,
        ),
    ] {
        let actual = spans(name, before, line);
        assert_eq!(actual[0], Span::new(0, end, class), "{name}");
    }
}

#[test]
fn skip_and_line_keep_the_same_context() {
    let samples: &[(&str, &[u8])] = &[
        ("routeros", include_bytes!("highlight/routeros/export.in")),
        ("fortios", include_bytes!("highlight/fortios/config.in")),
        ("sros", include_bytes!("highlight/sros/classic.in")),
        ("sros", include_bytes!("highlight/sros/md-cli.in")),
    ];
    for &(name, sample) in samples {
        let mut scanner = syntax(name).highlighter();
        let mut offset = 0;
        let mut expected = Vec::new();
        for line in sample.split_inclusive(|&b| b == b'\n') {
            expected.clear();
            scanner.line(line, &mut expected);
            assert_eq!(spans(name, &sample[..offset], line), expected);
            offset += line.len();
        }
    }
}

#[test]
fn network_scanners_take_linear_time() {
    let cases = [
        (
            "routeros",
            &b"[broken@"[..],
            &b"add a=\"x\" weird=//// key=\\ "[..],
            &b"password=\"missing"[..],
        ),
        (
            "fortios",
            &b"FGT # set description "[..],
            &b"\"a\\\"b\" port1 xx:xx:xx:xx xx "[..],
            &b"\"missing"[..],
        ),
        (
            "sros",
            &b"[gl:/configure "[..],
            &b"port 1/1/c1/1 { description \"a\\\"b\" } "[..],
            &b"\"missing"[..],
        ),
    ];
    for (name, head, atom, tail) in cases {
        let make = |n| [head, &atom.repeat(n), tail].concat();
        let (small, big) = (make(8192), make(32768));
        let measure = |line: &[u8]| {
            let mut spans = Vec::new();
            let syntax = syntax(name);
            let mut run = || {
                let mut scan = syntax.highlighter();
                spans.clear();
                scan.line(black_box(line), &mut spans);
                black_box(&spans);
            };
            run();
            (0..5)
                .map(|_| {
                    let start = Instant::now();
                    for _ in 0..8 {
                        run();
                    }
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (a, b) = (measure(&small), measure(&big));
        let ratio = b.as_secs_f64() / a.as_secs_f64();
        eprintln!(
            "{name}: {} -> {} bytes, {a:?} -> {b:?}, {ratio:.2}x",
            small.len(),
            big.len()
        );
        assert!(
            b < a * 12 + std::time::Duration::from_millis(250),
            "{name}: {ratio:.2}x"
        );
    }
}
