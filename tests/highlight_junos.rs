use std::{
    hint::black_box,
    io::Write,
    process::{Command, Stdio},
    time::Instant,
};

use sect_cli::highlight::{self, Class, Span, Syntax, Theme};

fn scanner() -> Box<dyn highlight::Highlighter> {
    Syntax::parse("juniper").unwrap().highlighter()
}

#[test]
fn detects_both_junos_styles() {
    for sample in [
        &b"system {\n    host-name example;\n}\n"[..],
        b"set interfaces xe-0/0/0 mtu 1500\nset system host-name example\n",
        b"delete interfaces ae0 unit 0\ndeactivate interfaces ae0\n",
        b"[edit interfaces]\noperator@example# show\nge-0/0/0 {\n}\n",
    ] {
        assert_eq!(
            highlight::detect(None, sample).name(),
            "junos",
            "{sample:?}"
        );
    }
}

#[test]
fn mixed_and_short_samples_do_not_win_as_junos() {
    let samples: &[&[u8]] = &[
        b"{\n \"system\": {\n  \"interfaces\": [\n   {\"name\": \"ge-0/0/0{\"}\n  ]\n }\n}\n",
        b"set system host-name example\n/ip address\n",
        b"set system host-name example\n",
    ];
    for sample in samples {
        assert_ne!(
            highlight::detect(None, sample).name(),
            "junos",
            "{sample:?}"
        );
    }
}

#[test]
fn skipped_lines_keep_comment_and_quote_state() {
    for (skipped, printed, end, class) in [
        (
            &b"/* outer\n/* inner */\n"[..],
            &b"still comment */ mtu 1500;\r\n"[..],
            16,
            Class::Comment,
        ),
        (
            b"description \"first\r\ninside # /*\r\n",
            b"after \\\"escaped\\\" end\";\n",
            22,
            Class::String,
        ),
        (
            b"encrypted-password \"$9$EXAMPLE\n",
            b"FAKE\"; ## SECRET-DATA\n",
            5,
            Class::Secret,
        ),
    ] {
        let mut full = scanner();
        let mut sparse = scanner();
        let mut spans = Vec::new();
        for line in skipped.split_inclusive(|&byte| byte == b'\n') {
            spans.clear();
            full.line(line, &mut spans);
        }
        spans.clear();
        full.line(printed, &mut spans);
        assert_eq!(spans.first(), Some(&Span::new(0, end, class)));

        sparse.skip(skipped);
        let mut after_skip = Vec::new();
        sparse.line(printed, &mut after_skip);
        assert_eq!(after_skip, spans);
    }
}

#[test]
fn comment_state_does_not_leak_after_line_comments() {
    let mut scan = scanner();
    scan.skip(b"# \" /*\n");
    let mut spans = Vec::new();
    scan.line(b"system {\n", &mut spans);
    assert_eq!(spans.first(), Some(&Span::new(0, 6, Class::Section)));
}

#[test]
fn cli_keeps_comment_state_after_an_unprinted_line() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args([
            "-f",
            "text",
            "--highlight",
            "always",
            "--syntax",
            "junos",
            "--theme",
            "sect-dark",
            "--color-depth",
            "24",
            "needle",
        ])
        .env("COLORTERM", "truecolor")
        .env_remove("COLORFGBG")
        .env_remove("SECT_THEME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"/* Comment not selected\ninside needle */\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.starts_with(Theme::DARK.style(Class::Comment)));
    assert!(!output.stdout.windows(9).any(|bytes| bytes == b"/* Commen"));
}

#[test]
fn an_unclosed_comment_scales_with_input_bytes() {
    fn time(input: &[u8]) -> f64 {
        let mut scan = scanner();
        let mut spans = Vec::new();
        let mut best = f64::INFINITY;
        // Use the fastest trial to reduce the effect of other jobs.
        for _ in 0..3 {
            let start = Instant::now();
            for _ in 0..4 {
                spans.clear();
                scan.line(black_box(input), &mut spans);
                assert_eq!(
                    spans.as_slice(),
                    &[Span::new(0, input.len(), Class::Comment)]
                );
            }
            best = best.min(start.elapsed().as_secs_f64());
        }
        best
    }

    let small = b"/*/x*y\"".repeat(128 * 1024);
    let large = small.repeat(4);
    let small_time = time(&small);
    let large_time = time(&large);
    let ratio = large_time / small_time;
    eprintln!(
        "Junos unclosed comment: {} bytes in {:.2} ms, {} bytes in {:.2} ms, ratio {:.2}x",
        small.len(),
        small_time * 1000.0,
        large.len(),
        large_time * 1000.0,
        ratio
    );
    assert!(
        large_time < small_time * 12.0 + 0.250,
        "4x input took {ratio:.2}x the time"
    );
}
