//! Check the syntax registry and the two renderers against the same spans.

use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use sect_cli::highlight::{self, Class, Span, Syntax, Theme};

const DESCRIBE_POD: &str = include_str!("../docs/demo/data/kubectl/describe.txt");

fn strip_sgr(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if let Some(after) = bytes[at..].strip_prefix(b"\x1b[") {
            let end = after
                .iter()
                .take_while(|b| b.is_ascii_digit() || **b == b';')
                .count();
            if after.get(end) == Some(&b'm') {
                at += 3 + end;
                continue;
            }
        }
        result.push(bytes[at]);
        at += 1;
    }
    result
}

fn assert_strip(syntax: Syntax, bytes: &[u8]) {
    let mut scanner = syntax.highlighter();
    let mut spans = Vec::new();
    let mut escapes = Vec::new();
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        spans.clear();
        escapes.clear();
        scanner.line(line, &mut spans);
        highlight::write_escapes(&mut escapes, line, &spans, &[], &Theme::DARK).unwrap();
        let mut rest = escapes.as_slice();
        let mut take = |part: &[u8]| {
            rest = rest
                .strip_prefix(part)
                .unwrap_or_else(|| panic!("{}: expected {part:?} at {rest:?}", syntax.name()));
        };
        let mut at = 0;
        let mut style = None;
        for span in &spans {
            if span.range.start > at {
                if style.take().is_some() {
                    take(b"\x1b[0m");
                }
                take(&line[at..span.range.start]);
            }
            let next = Theme::DARK.style(span.class);
            if style != Some(next) {
                if style.replace(next).is_some() {
                    take(b"\x1b[0m");
                }
                take(next);
            }
            take(&line[span.range.clone()]);
            at = span.range.end;
        }
        let end = sect_cli::lines::content(line).len();
        if at < end {
            if style.is_some() {
                take(b"\x1b[0m");
            }
            take(&line[at..end]);
        }
        take(b"\x1b[0m");
        take(&line[end..]);
        assert!(rest.is_empty(), "{}: {rest:?}", syntax.name());
    }
}

fn assert_only_sgr_insertions(syntax: Syntax, bytes: &[u8]) {
    let mut scanner = syntax.highlighter();
    let mut spans = Vec::new();
    let mut styled = Vec::new();
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        spans.clear();
        styled.clear();
        scanner.line(line, &mut spans);
        highlight::write_escapes(&mut styled, line, &spans, &[], &Theme::DARK).unwrap();
        assert!(
            only_sgr_insertions(line, &styled),
            "{}: {line:?} => {styled:?}",
            syntax.name()
        );
    }
}

fn only_sgr_insertions(source: &[u8], styled: &[u8]) -> bool {
    let mut pending = vec![(0, 0)];
    let mut seen = HashSet::new();
    while let Some((mut plain, mut rendered)) = pending.pop() {
        while let Some(&b) = styled.get(rendered) {
            if b == 0x1b
                && let Some(sgr) = styled[rendered..].strip_prefix(b"\x1b[")
            {
                let end = sgr
                    .iter()
                    .take_while(|b| b.is_ascii_digit() || **b == b';')
                    .count();
                if sgr.get(end) == Some(&b'm') {
                    let next = (plain, rendered + 3 + end);
                    if seen.insert(next) {
                        pending.push(next);
                    }
                }
            }
            if source.get(plain) != Some(&b) {
                break;
            }
            plain += 1;
            rendered += 1;
        }
        if plain == source.len() && rendered == styled.len() {
            return true;
        }
    }
    false
}

fn syntax_names() -> Vec<Syntax> {
    let mut names = Vec::new();
    highlight::list_syntaxes(&mut names).unwrap();
    std::str::from_utf8(&names)
        .unwrap()
        .lines()
        .map(|line| Syntax::parse(line.split('\t').next().unwrap()).unwrap())
        .collect()
}

fn check_skip_splits(syntax: Syntax, sample: &[u8]) {
    let lines: Vec<_> = sample.split_inclusive(|&byte| byte == b'\n').collect();
    let mut reference = syntax.highlighter();
    let full: Vec<_> = lines
        .iter()
        .map(|line| {
            let mut spans = Vec::new();
            reference.line(line, &mut spans);
            spans
        })
        .collect();
    let mut offset = 0;
    let mut previous = 0;
    for (split, skipped) in lines.iter().enumerate() {
        for boundary in [0, previous] {
            let mut test = syntax.highlighter();
            test.skip(&sample[..boundary]);
            test.skip(&sample[boundary..offset]);
            let mut spans = Vec::new();
            for (relative, (line, expected)) in
                lines[split..].iter().zip(&full[split..]).enumerate()
            {
                spans.clear();
                test.line(line, &mut spans);
                assert_eq!(
                    spans,
                    *expected,
                    "{} boundary {boundary}, split {split}, line {}",
                    syntax.name(),
                    split + relative
                );
            }
        }
        previous = offset;
        offset += skipped.len();
    }
}

#[test]
fn skip_matches_line_at_every_context_split() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/highlight");
    let ios = b"r# banner motd ^Copen\r\ninside\nend^C ignored\nbanner motd ^C\n^C\n  certificate self-signed 42\nABCD\n quit \nkey \"open\nsecret body\nclose\" 'next\nend'\nno banner motd +\ndescription ignored quote \"\ninterface Ethernet1";
    for syntax in syntax_names() {
        let mut count = 0;
        for entry in root.join(syntax.name()).read_dir().unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "in") {
                check_skip_splits(syntax, &fs::read(path).unwrap());
                count += 1;
            }
        }
        assert!(count > 0, "{}", syntax.name());
        match syntax.name() {
            "ios" | "iosxe" | "nxos" | "iosxr" | "eos" => check_skip_splits(syntax, ios),
            "vrp" | "comware" => check_skip_splits(syntax, b"# header public-key-code begin\npublic-key-code begin\r\nbody\n public-key-code not-end\n public-key-code end\ninterface GigabitEthernet1/1"),
            "junos" => check_skip_splits(syntax, b"description \"/* false */\";\n# /* false\n/* open\r\n/* nested */\nclose */ description \"open\nclose\";\nsystem {"),
            "routeros" => check_skip_splits(syntax, b"add comment=\"false \\\" marker\" # \\\r\nadd address= \\\t\n192.0.2.1/24\nadd comment=\"open\nclose\" disabled=yes\nadd address=192.0.2.2/24"),
            "fortios" => check_skip_splits(syntax, b"set x foo\"literal \"\ninside\nend\"\n# \"false\nset description 'open\r\nclose'\nset status enable"),
            "sros" => check_skip_splits(syntax, b"# \"false\nconfigure\n description \"open\nclose\"; description 'open\r\nclose'\nexit all"),
            "markdown" => check_skip_splits(syntax, b"Alpha | beta\n--- | ---\n\n> - a\n>   b\n\n<!-- comment\r\nordinary -->\n~~~ios\nbanner motd ^C\n banner close ^C\nnot ~~~ close\n~~~\n# Later"),
            "json" | "jsonl" => check_skip_splits(syntax, b"{\"a\":\"} { [ \\\"\", \"b\":\r\n{\"next\": [0,\n1]}}\n{\"broken\n{\"key\":9}\n{\"last\":1}"),
            "yaml" => check_skip_splits(
                syntax,
                b"key: value\naddress:\n  city: a\n  map: |\n    block\nnew: 2",
            ),
            "toml" => check_skip_splits(syntax, b"# [[not a header]] \"\"\"\n[a]\nvalue = \"\"\"open\r\n\" false\nclose\"\"\"\narray = [\n1, # ] false\n2]\nnext = 'last'"),
            "xml" => check_skip_splits(syntax, b"<!-- <false\r\n<!-- false -->\n<root title=\"unfinished\nclose\">\n<![CDATA[<fake\n]]><item/>\n</root>"),
            _ => {}
        }
    }
}

#[test]
fn input_escapes_have_no_style_in_any_syntax() {
    let repro = include_bytes!("../.scratch/highlighting/reports/11-repro-neon/l3-escape-bytes.in");
    let items: &[(&[u8], bool)] = &[
        (&repro[..5], false),
        (b"ERROR", true),
        (&repro[10..14], false),
        (b" ", true),
        (&repro[15..21], false),
        (b" ", true),
        (b"\x1bPq42\x1b\\", false),
        (b" ", true),
        (b"\x1b(0", false),
        (b" ", true),
        (b"\xc2\x9b31m", false),
        (b" ", true),
        (b"\xc2\x9dtitle\xc2\x9c", false),
        (b" ", true),
        (b"\xc2\x84", false),
        (b" ERROR \xe2\x80\x9b \x84", true),
    ];
    let mut line = Vec::new();
    let mut expected = Vec::new();
    for (bytes, styled) in items {
        line.extend_from_slice(bytes);
        if *styled {
            expected.extend_from_slice(Theme::DARK.hit());
        }
        expected.extend_from_slice(bytes);
        if *styled {
            expected.extend_from_slice(b"\x1b[0m");
        }
    }
    line.extend_from_slice(b"\r\n");
    expected.extend_from_slice(b"\r\n");
    for syntax in syntax_names() {
        let mut spans = Vec::new();
        syntax.highlighter().line(&line, &mut spans);
        let mut out = Vec::new();
        let hit = 0..line.len() - 2;
        highlight::write_escapes(
            &mut out,
            &line,
            &spans,
            std::slice::from_ref(&hit),
            &Theme::DARK,
        )
        .unwrap();
        assert_eq!(out, expected, "{}", syntax.name());

        let mut out = Vec::new();
        highlight::write_escapes(&mut out, &line, &spans, &[], &Theme::DARK).unwrap();
        for (control, styled) in items {
            if !styled {
                assert!(
                    out.windows(control.len()).any(|bytes| bytes == *control),
                    "{} splits {control:?}",
                    syntax.name()
                );
            }
        }
    }
}

#[test]
fn input_control_string_across_output_lines_has_no_style() {
    let input = b"ERROR \x1b]title\r\nINFO \x9c 42\x07 ERROR\n";
    let out = ok(
        &[
            "-f",
            "text",
            "--syntax",
            "text",
            "--highlight",
            "always",
            "--theme",
            "sect-dark",
            "--exclude",
            "absent",
        ],
        input,
    );
    let control = b"\x1b]title\r\nINFO \x9c 42\x07";
    assert!(out.windows(control.len()).any(|bytes| bytes == control));
    assert!(out.ends_with(&[Theme::DARK.style(Class::LogError), b"ERROR\x1b[0m\n"].concat()));
}

#[test]
fn legacy_bytes_do_not_hide_styles_on_later_lines_or_files() {
    for (encoding, word) in [
        ("Shift_JIS", &b"\x93\x8c\x8b\x9e\x96{\x8e\xd0"[..]),
        ("Windows-1252", &b"caf\x9e"[..]),
        ("CP866", &b"\x90\x93\x91\x91\x8a\x88\x89"[..]),
    ] {
        let line = [&b"ERROR "[..], word, b" needle\nINFO needle\n"].concat();
        assert_input_styles(encoding, &line, Some(word));
    }
}

#[test]
fn unterminated_osc_does_not_hide_styles_in_next_file() {
    assert_input_styles("OSC", b"INFO needle \x1b]title\nERROR needle\n", None);
}

fn assert_input_styles(case: &str, first_bytes: &[u8], legacy_word: Option<&[u8]>) {
    let dir = std::env::temp_dir().join(format!("sect-highlighting-{}-{case}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let first = dir.join("first.txt");
    let second = dir.join("second.txt");
    fs::write(&first, first_bytes).unwrap();
    fs::write(&second, b"ERROR needle\n").unwrap();
    let run = |color| {
        Command::new(env!("CARGO_BIN_EXE_sect"))
            .args(["-f", "text", "--syntax", "text", "--highlight", "always"])
            .args([
                "--theme",
                "sect-dark",
                "--color-depth",
                "24",
                "--color",
                color,
            ])
            .args(["-n", "-e", "needle", "--include", ".*"])
            .args([&first, &second])
            .output()
            .unwrap()
    };
    let styled = run("always");
    let plain = run("never");
    fs::remove_dir_all(dir).unwrap();
    assert!(styled.status.success(), "{case}: {:?}", styled.stderr);
    assert_eq!(styled.status, plain.status);
    assert_eq!(strip_sgr(&styled.stdout), plain.stdout, "{case}");
    let theme = &Theme::DARK;
    let header = [
        theme.file_header(),
        b"==> ",
        second.as_os_str().as_encoded_bytes(),
        b" <==\x1b[0m\n",
    ]
    .concat();
    let line = [
        theme.line_number(),
        b"1:\x1b[0m",
        theme.style(Class::LogError),
        b"ERROR\x1b[0m ",
        theme.hit(),
        b"needle\x1b[0m\n",
    ]
    .concat();
    let hit = [theme.hit(), b"needle\x1b[0m"].concat();
    let hits = styled
        .stdout
        .windows(hit.len())
        .filter(|w| *w == hit)
        .count();
    assert_eq!(hits, if legacy_word.is_some() { 3 } else { 2 }, "{case}");
    assert!(styled.stdout.ends_with(&[header, line].concat()), "{case}");
    if let Some(word) = legacy_word {
        assert!(
            styled.stdout.windows(word.len()).any(|w| w == word),
            "{case}"
        );
        let later = [theme.style(Class::LogInfo), b"INFO\x1b[0m ", &hit].concat();
        assert!(
            styled.stdout.windows(later.len()).any(|w| w == later),
            "{case}"
        );
    }
}

#[test]
fn goldens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/highlight");
    let regenerate = std::env::var_os("SECT_REGENERATE_TAGS").is_some_and(|v| v == "1");
    let mut count = 0;
    for dir in root.read_dir().unwrap() {
        let dir = dir.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        let name = dir.file_name().unwrap().to_str().unwrap();
        let syntax = Syntax::parse(name).unwrap_or_else(|| panic!("unknown syntax {name}"));
        for file in dir.read_dir().unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|x| x != "in") {
                continue;
            }
            count += 1;
            let bytes = fs::read(&path).unwrap();
            let tags = path.with_extension("tags");
            let mut scanner = syntax.highlighter();
            let mut spans = Vec::new();
            let mut out = Vec::new();
            for line in bytes.split_inclusive(|&byte| byte == b'\n') {
                spans.clear();
                scanner.line(line, &mut spans);
                highlight::write_tags(&mut out, line, &spans).unwrap();
            }
            if regenerate {
                fs::write(&tags, &out).unwrap();
            }
            assert_eq!(out, fs::read(&tags).unwrap(), "{}", tags.display());
            assert_strip(syntax, &bytes);
        }
    }
    assert!(count > 0);
}

#[test]
fn strip_random_inputs_for_all_syntaxes() {
    let mut seed = 0x1234_5678u32;
    let mut byte = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    };
    let syntaxes = syntax_names();
    for _ in 0..250 {
        let size = usize::from(byte()) * 4;
        let mut bytes: Vec<_> = (0..size).map(|_| byte()).collect();
        if size > 0 {
            bytes.splice(size / 2..size / 2, b"\x1b[0m".iter().copied());
        }
        for &syntax in &syntaxes {
            assert_only_sgr_insertions(syntax, &bytes);
        }
    }
}

#[test]
fn render_hit_over_syntax_and_keep_control_bytes() {
    let line = b"ERROR\x1b[31m\x00\xff\r\n";
    let span = Span::new(0, 5, Class::LogError);
    let mut out = Vec::new();
    let hit = 1..4;
    highlight::write_escapes(
        &mut out,
        line,
        &[span],
        std::slice::from_ref(&hit),
        &Theme::DARK,
    )
    .unwrap();
    let reset = b"\x1b[0m";
    assert_eq!(
        out,
        [
            Theme::DARK.style(Class::LogError),
            b"E",
            reset,
            Theme::DARK.hit(),
            b"RRO",
            reset,
            Theme::DARK.style(Class::LogError),
            b"R",
            reset,
            b"\x1b[31m\x00\xff",
            reset,
            b"\r\n",
        ]
        .concat()
    );
}

#[test]
fn detection() {
    let samples: &[(&str, &[u8])] = &[
        ("ios", b"!\nhostname Router\ninterface GigabitEthernet0/0\n"),
        (
            "iosxe",
            b"Cisco IOS XE Software, Version 17.12\nhostname Router\n",
        ),
        ("nxos", b"feature ospf\ninterface ethernet1/1\n"),
        ("iosxr", b"RP/0/RP0/CPU0:Router#show run\n!\n"),
        ("eos", b"! device: Router\nhostname Router\n"),
        ("vrp", b"#\nsysname Example\nundo shutdown\n"),
        ("comware", b"version 7.1.070\nsysname Example\n"),
        (
            "junos",
            b"system {\n host-name Example;\n}\ninterfaces {\n}\n",
        ),
        (
            "junos",
            b"set system host-name Example\nset system time-zone UTC\n",
        ),
        (
            "routeros",
            b"/ip address\nadd address=192.0.2.1/24 interface=ether1\n",
        ),
        (
            "fortios",
            b"config system interface\n edit port1\n next\nend\n",
        ),
        ("sros", b"configure\n    port 1/1/c1/1\nexit all\n"),
        ("markdown", b"# Heading\n\n- One\n- Two\n"),
        ("markdown", b"Intro\n\n```sh\ncommand\n```\n"),
        (
            "markdown",
            b"Intro\nSee [example](https://example.invalid).\n",
        ),
        ("markdown", b"Intro\nAn **important** point.\n"),
        ("text", b"- One\n- Two\n"),
        ("yaml", b"containers:\n- name: web\n  image: example\n"),
        ("yaml", b"- name: One\n- name: Two\n"),
        ("text", b"INFO wait\nERROR retry\n"),
        ("text", b"# Short\n"),
        ("text", b"feature ospf\n/ip address\n"),
    ];
    for &(expected, sample) in samples {
        assert_eq!(
            highlight::detect(None, sample).name(),
            expected,
            "{sample:?}"
        );
    }
    assert_eq!(
        highlight::detect(Some(Path::new("x.MARKDOWN")), b"/ip address\nadd\n"),
        Syntax::MARKDOWN
    );
    let mut too_late = b"\n".repeat(64 * 1024);
    too_late.extend_from_slice(samples[0].1);
    assert_eq!(highlight::detect(None, &too_late), Syntax::TEXT);
}

#[test]
fn command_tables_do_not_score_as_yaml() {
    let samples: &[(&str, &[u8])] = &[
        ("describe pod", DESCRIBE_POD.as_bytes()),
        (
            "describe node with aligned values but no table",
            b"Name:               node-a\nRoles:\tworker\nLabels:\n  role: sample\nAnnotations:\n  zone: example\n",
        ),
        (
            "indented table after an empty key",
            b"Conditions: # status\n  #table starts below\n\n  Type  Status\n  Ready False\nEvents:\n  Normal Started\n",
        ),
        (
            "get pods",
            b"NAME      READY   STATUS    RESTARTS   AGE\nexample   1/1     Running   0          2m\n",
        ),
        (
            "show interfaces",
            b"Interface status:\n  Port   Status  Protocol\n  Gi0/1  up      up\nCounters:\n  Port   Input  Output\n  Gi0/1  100    42\n",
        ),
    ];
    for (name, sample) in samples {
        assert_eq!(highlight::detect(None, sample), Syntax::TEXT, "{name}");
    }
}

#[test]
fn describe_pod_sections_match_plain_text_tags_and_colors() {
    let input = DESCRIBE_POD.replace("\r\n", "\n");
    let (prefix, sections) = input.split_at(input.find("\nConditions:").unwrap() + 1);
    let mut scanner = highlight::detect(None, input.as_bytes()).highlighter();
    scanner.skip(prefix.as_bytes());
    let mut tagged = Vec::new();
    let mut spans = Vec::new();
    for line in sections.as_bytes().split_inclusive(|&byte| byte == b'\n') {
        spans.clear();
        scanner.line(line, &mut spans);
        highlight::write_tags(&mut tagged, line, &spans).unwrap();
    }
    let golden = include_str!("highlight/text/describe.tags").replace("\r\n", "\n");
    assert_eq!(String::from_utf8(tagged).unwrap(), golden);

    let args = [
        "--highlight",
        "always",
        "-e",
        "^Conditions",
        "-e",
        "^Events",
    ];
    let automatic = ok(&args, input.as_bytes());
    let mut explicit = args.to_vec();
    explicit.extend(["--syntax", "text"]);
    assert_eq!(automatic, ok(&explicit, input.as_bytes()));
    assert_eq!(strip_sgr(&automatic), sections.as_bytes());
}

#[test]
fn yaml_values_do_not_look_like_command_tables() {
    for sample in [
        &b"labels:    # comment\n  role:  # comment\n    - worker\n  mode: test\n"[..],
        b"config:\n  [one, two]\nmode: test\n",
        b"name:  example\nnotes: |\n  Name:    demo\n  Status:  ready\n",
        b"name: example\nnotes:  |\n  Name:    demo\n  Status:  ready\nmode: test\n",
        b"- notes: |\n    Unstructured input here\n  name: example\n  mode: test\n",
        b"- name: example\n  notes:\n    - Some interleaved prose\n    - Additional prose\n",
    ] {
        assert_eq!(highlight::detect(None, sample).name(), "yaml", "{sample:?}");
    }
}

#[test]
fn yaml_syntax_scores_in_text_mode() {
    let input = b"containers:\n- name: example\n  image: example\n";
    let args = [
        "--begin",
        "^containers:",
        "--highlight",
        "always",
        "-v",
        "-e",
        "absent",
    ];
    let automatic = ok(&args, input);
    let mut explicit = args.to_vec();
    explicit.extend(["--syntax", "yaml"]);
    assert_eq!(automatic, ok(&explicit, input));
    assert_ne!(automatic, input);
}

#[test]
fn toml_syntax_scores_without_selecting_toml_format() {
    let cases: &[(&str, &[u8], &str, &[u8])] = &[
        ("Pipfile", b"[packages]\nexample = \"*\"\n[requires]\npython_version = \"3.12\"\n", "^example", b"example = \"*\"\n"),
        ("Cargo.toml", b"[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[[bin]]\npath = \"main.rs\"\n", "^name", b"name = \"demo\"\n"),
        ("pyproject.toml", b"[project]\nname = \"demo\"\ndependencies = [\"example\"]\n[tool.example]\nfiles.include = [\"src\"]\n", "^name", b"name = \"demo\"\n"),
    ];
    for (name, input, pattern, expected) in cases {
        assert_eq!(highlight::detect(None, input).name(), "toml", "{name}");
        let args = ["--highlight", "always", pattern];
        let automatic = ok(&args, input);
        assert_eq!(
            automatic,
            ok(
                &["--highlight", "always", "--syntax", "toml", pattern],
                input
            ),
            "{name}"
        );
        assert_ne!(
            automatic,
            ok(
                &["--highlight", "always", "--syntax", "text", pattern],
                input
            ),
            "{name}"
        );
        assert_eq!(&strip_sgr(&automatic), expected, "{name}");
    }
}

#[test]
fn plain_ini_dialects_do_not_score_as_toml() {
    for input in [
        &b"[general]\nname=demo\nmode=test\n"[..],
        b"[Unit]\nDescription=Example\n[Service]\nExecStart=/bin/true\n",
        b"[core]\n\trepositoryformatversion = 0\n[remote \"sample\"]\n\turl = https://example.invalid/repo\n",
    ] {
        assert_eq!(highlight::detect(None, input), Syntax::TEXT);
    }
}

fn run(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args(args)
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        // Theme::DARK: 24-bit sect-dark (spec 9.2 and 9.3).
        .env("COLORTERM", "truecolor")
        .env_remove("COLORFGBG")
        .env_remove("SECT_THEME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn ok(args: &[&str], input: &[u8]) -> Vec<u8> {
    let result = run(args, input);
    assert!(result.status.success(), "{args:?} {:?}", result.stderr);
    result.stdout
}

#[test]
fn cli_pipe_policy() {
    let input = b"INFO x\r\n ERROR next\r\n";
    let plain = ok(&["--color", "never", "x"], input);
    assert_eq!(plain, input);
    assert_eq!(ok(&["x"], input), plain);
    let legacy = ok(&["--color", "always", "x"], input);
    assert_eq!(
        legacy,
        b"INFO \x1b[1;31mx\x1b[0m\r\n ERROR ne\x1b[1;31mx\x1b[0mt\r\n"
    );
    assert_eq!(
        ok(&["--color", "always", "--highlight", "never", "x"], input),
        legacy
    );
    let themed = ok(&["--highlight", "always", "x"], input);
    assert_eq!(strip_sgr(&themed), plain);
    assert!(themed.starts_with(Theme::DARK.style(Class::LogInfo)));
    assert!(themed.windows(6).any(|w| w == b"\x1b[0m\r\n"));
    let hit_style = Theme::DARK.hit();
    assert!(themed.windows(hit_style.len()).any(|w| w == hit_style));
    assert_eq!(
        ok(&["--highlight", "always", "--color", "never", "x"], input),
        plain
    );
    assert_eq!(ok(&["--highlight", "always", "-c", "x"], input), b"1\n");
    assert_eq!(
        ok(&["--highlight", "always", "-l", "x"], input),
        b"(standard input)\n"
    );
}

#[test]
fn byte_hits_keep_complete_characters_with_output_encoding() {
    let input = "INFO é €\r\n".as_bytes();
    for (encoding, expected) in [
        ("", &b"\xc3\xa9"[..]),
        ("utf-8", &b"\xc3\xa9"[..]),
        ("windows-1252", &b"\xe9"[..]),
        ("same", &b"\xc3\xa9"[..]),
    ] {
        for flags in [
            &["--highlight", "always"][..],
            &["--highlight", "never", "--color", "always"][..],
        ] {
            let mut args = vec!["-f", "text", r"(?-u:\xA9)"];
            if !encoding.is_empty() {
                args.extend(["--output-encoding", encoding]);
            }
            let plain = ok(&[&["--color", "never"], &args[..]].concat(), input);
            let colored = ok(&[flags, &args].concat(), input);
            assert_ne!(colored, plain, "{encoding} {flags:?}");
            assert_eq!(strip_sgr(&colored), plain, "{encoding} {flags:?}");
            let style = if flags.len() == 2 {
                Theme::DARK.hit()
            } else {
                b"\x1b[1;31m"
            };
            let hit = [style, expected, b"\x1b[0m"].concat();
            assert!(colored.windows(hit.len()).any(|part| part == hit));
        }
    }
}

#[test]
fn non_ascii_compatible_output_disables_all_color() {
    let cases: &[(&str, &[&str], &[u8])] = &[
        ("utf-16le", &[], "INFO x é\n".as_bytes()),
        ("utf-16be", &[], "INFO x é\n".as_bytes()),
        ("iso-2022-jp", &[], "INFO x 日本\n".as_bytes()),
        ("same", &[], b"\xff\xfeI\x00N\x00F\x00O\x00 \x00x\x00\n\x00"),
        (
            "same",
            &["--encoding", "iso-2022-jp"],
            b"INFO x \x1b$BF|K\\\x1b(B\n",
        ),
    ];
    for &(encoding, input_flags, input) in cases {
        let args = ["-f", "text", "--output-encoding", encoding, "x"];
        let plain = ok(
            &[&["--color", "never"], input_flags, &args[..]].concat(),
            input,
        );
        for flags in [
            &["--highlight", "always"][..],
            &["--highlight", "never", "--color", "always"][..],
        ] {
            let colored = ok(&[flags, input_flags, &args].concat(), input);
            assert_eq!(colored, plain, "{encoding} {flags:?}");
        }
    }
}

#[test]
fn same_output_encoding_uses_the_first_input_for_color_policy() {
    let dir = std::env::temp_dir().join(format!("sect-hl-encoding-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    fs::write(&a, b"\xff\xfex\x00\n\x00").unwrap();
    fs::write(&b, b"x\n").unwrap();
    for (first, second, colored) in [(&a, &b, false), (&b, &a, true)] {
        let args = [
            "-n",
            "-f",
            "text",
            "--output-encoding",
            "same",
            "x",
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ];
        let plain = ok(&[&["--color", "never"], &args[..]].concat(), b"");
        let themed = ok(&[&["--highlight", "always"], &args[..]].concat(), b"");
        if colored {
            assert_ne!(themed, plain);
            assert_eq!(strip_sgr(&themed), plain);
        } else {
            assert_eq!(themed, plain);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn theme_header_separator_has_a_reset() {
    let dir = std::env::temp_dir().join(format!("sect-hl-separator-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    fs::write(&a, b"x").unwrap();
    fs::write(&b, b"x\r\n").unwrap();
    let out = run(
        &[
            "-n",
            "--highlight",
            "always",
            "x",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
        ],
        b"",
    );
    fs::remove_dir_all(dir).unwrap();
    assert!(out.status.success());
    let expected = [b"\x1b[0m\n\x1b[0m\n".as_slice(), Theme::DARK.file_header()].concat();
    assert!(
        out.stdout
            .windows(expected.len())
            .any(|part| part == expected)
    );
}

#[test]
fn strip_accepts_literal_sgr_in_source() {
    for syntax in syntax_names() {
        assert_only_sgr_insertions(syntax, b"INFO x\x1b[0m\x1b[31m\n");
    }
}

#[test]
fn converted_hits_follow_token_identity() {
    let input = br#"{"needle":"same","other":"same"}"#;
    for (args, input, expected) in [
        (
            &["-f", "json", "-o", "json", "-k", "needle"][..],
            &input[..],
            &["\"needle\""][..],
        ),
        (
            &["-f", "json", "-o", "json", "-V", "same"][..],
            &input[..],
            &["\"same\"", "\"same\""][..],
        ),
        (
            &["-f", "jsonl", "-o", "json", "-w", "-k", "needle"][..],
            &input[..],
            &["\"needle\""][..],
        ),
        (
            &["-f", "jsonl", "-o", "json", "-w", "-V", "needle"][..],
            &br#"{"needle":"needle","other":"same"}"#[..],
            &["\"needle\""][..],
        ),
        (
            &["-f", "jsonl", "-o", "yaml", "-w", "-k", "needle"][..],
            &input[..],
            &["needle"][..],
        ),
        (
            &["-f", "json", "-o", "toml", "-V", "same"][..],
            &input[..],
            &["\"same\"", "\"same\""][..],
        ),
        (
            &["-f", "yaml", "-o", "json", "-V", "^needle$"][..],
            &b"needle: needle\nother: other\n"[..],
            &["\"needle\""][..],
        ),
        (
            &["-f", "yaml", "-o", "json", "-V", r"^\*name$"][..],
            &b"source: &name needle\nhit: *name\n"[..],
            &["\"needle\""][..],
        ),
        (
            &["-f", "yaml", "-o", "json", "-V", r"^\*name$"][..],
            &b"source: &name {nested: value}\nhit: *name\n"[..],
            &["\"nested\"", "\"value\""][..],
        ),
        (
            &["-f", "toml", "-o", "yaml", "-k", "needle"][..],
            &b"[needle]\nname = 'needle'\n"[..],
            &["needle"][..],
        ),
        (
            &["-f", "xml", "-o", "json", "-k", "needle"][..],
            &br#"<root needle="same" other="same"/>"#[..],
            &["\"@needle\""][..],
        ),
        (
            &["-f", "xml", "-o", "json", "-V", "needle"][..],
            &br#"<root attr="other"> needle </root>"#[..],
            &["\"needle\""][..],
        ),
    ] {
        let plain = ok(&[&["--color", "never"], args].concat(), input);
        let themed = ok(&[&["--highlight", "always"], args].concat(), input);
        assert_eq!(strip_sgr(&themed), plain, "{args:?}");
        let mut hits = Vec::new();
        let mut rest = themed.as_slice();
        let style = Theme::DARK.hit();
        while let Some(at) = rest.windows(style.len()).position(|part| part == style) {
            if args.ends_with(&["-w", "-V", "needle"]) {
                assert_eq!(
                    strip_sgr(&rest[..at]),
                    br#"{"needle":"#,
                    "the value is a hit, not the identical key"
                );
            }
            rest = &rest[at + style.len()..];
            let end = rest.iter().position(|&b| b == 0x1b).unwrap();
            hits.push(std::str::from_utf8(&rest[..end]).unwrap());
            rest = &rest[end..];
        }
        assert_eq!(hits, expected, "{args:?}");
    }
}

#[test]
fn cli_flags_and_format_precedence() {
    let list = ok(&["--list-syntaxes"], b"");
    for (alias, canonical) in [
        ("cisco", "ios"),
        ("arista", "eos"),
        ("huawei", "vrp"),
        ("h3c", "comware"),
        ("juniper", "junos"),
        ("mikrotik", "routeros"),
        ("fortinet", "fortios"),
        ("nokia", "sros"),
        ("md", "markdown"),
    ] {
        assert_eq!(Syntax::parse(alias).unwrap().name(), canonical);
        assert!(list.windows(alias.len()).any(|w| w == alias.as_bytes()));
    }
    for args in [
        &["--list-syntaxes=x"][..],
        &["--list-themes=bad"],
        &["--syntax", "bad", "x"],
        &["--highlight", "bad", "x"],
        &["--color-depth", "8", "x"],
    ] {
        assert_eq!(run(args, b"").status.code(), Some(2), "{args:?}");
    }
    let input = b"{\"INFO\": \"needle\"}\n";
    let structured = ok(&["-f", "json", "--highlight", "always", "needle"], input);
    let forced = ok(
        &[
            "-f",
            "json",
            "--highlight",
            "always",
            "--syntax",
            "text",
            "needle",
        ],
        input,
    );
    assert_eq!(strip_sgr(&forced), strip_sgr(&structured));
    // The text scanner treats the quoted key as a string.
    let key_as_string = [Theme::DARK.style(Class::String), b"\"INFO\""].concat();
    assert!(
        !structured
            .windows(key_as_string.len())
            .any(|w| w == key_as_string)
    );
    assert!(
        forced
            .windows(key_as_string.len())
            .any(|w| w == key_as_string)
    );

    let themed = ok(
        &[
            "--highlight",
            "always",
            "--theme",
            "nord",
            "--color-depth",
            "16",
            "needle",
        ],
        input,
    );
    assert_ne!(themed, structured);
    assert_eq!(strip_sgr(&themed), strip_sgr(&structured));
    assert!(ok(&["--list-themes"], b"").starts_with(b"sect-dark\tsect\tdark\n"));
}

#[test]
fn cli_and_detect_choose_extension_before_content_score() {
    let dir = std::env::temp_dir().join(format!("sect-detect-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let sample = b"# Example\n!\nhostname Router\ninterface GigabitEthernet0/0\n";
    let run = |path: &Path, syntax: Option<Syntax>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sect"));
        cmd.args([
            "-f",
            "text",
            "--highlight",
            "always",
            "--theme",
            "sect-dark",
        ]);
        if let Some(syntax) = syntax {
            cmd.args(["--syntax", syntax.name()]);
        }
        let out = cmd.args(["-v", "^absent$"]).arg(path).output().unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        out.stdout
    };
    for (name, expected) in [("sample.MD", "markdown"), ("sample.txt", "ios")] {
        let path = dir.join(name);
        fs::write(&path, sample).unwrap();
        let detected = highlight::detect(Some(&path), sample);
        assert_eq!(detected.name(), expected);
        let auto = run(&path, None);
        assert_eq!(auto, run(&path, Some(detected)));
        let other = if detected == Syntax::MARKDOWN {
            "ios"
        } else {
            "markdown"
        };
        assert_ne!(auto, run(&path, Syntax::parse(other)));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn strip_cli_selection_and_conversion() {
    let text = b"head\n INFO needle\n WARN child\n\nDEBUG tail\n";
    let data = b"[{\"keep\":\"needle\",\"drop\":\"INFO\"},{\"gone\":true}]\n";
    let records = b"{\"miss\": true}\n\n{\"whole\": \"needle\"}\n{\"x\": 3}";
    for (args, input) in [
        (&["-n", "-p", "needle"][..], &text[..]),
        (&["-n", "-v", "--begin", "head", "-e", "needle"], &text[..]),
        (&["--exclude", "child", "-e", "needle"], &text[..]),
        (&["-f", "json", "-n", "-v", "needle"], &data[..]),
        (&["-f", "jsonl", "-n", "-w", "-v", "needle"], &records[..]),
        (&["-f", "json", "-o", "json", "needle"], &data[..]),
        (&["-f", "json", "-o", "yaml", "needle"], &data[..]),
    ] {
        let plain = ok(&[&["--color", "never"], args].concat(), input);
        let themed = ok(&[&["--highlight", "always"], args].concat(), input);
        assert!(themed.contains(&0x1b), "{args:?}");
        assert_eq!(strip_sgr(&themed), plain, "{args:?}");
    }
}

#[test]
fn syntax_detection_does_not_wait_for_stdin() {
    use std::{
        io::{BufRead, BufReader},
        sync::mpsc,
        thread,
        time::Duration,
    };

    let mut child = Command::new(env!("CARGO_BIN_EXE_sect"))
        .args([
            "--highlight",
            "always",
            "-f",
            "text",
            "--line-buffered",
            "needle",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut line = Vec::new();
        BufReader::new(stdout).read_until(b'\n', &mut line).unwrap();
        tx.send(line).unwrap();
    });
    input.write_all(b"INFO needle\n").unwrap();
    let first = rx.recv_timeout(Duration::from_secs(5));
    drop(input);
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
    assert_eq!(
        strip_sgr(&first.expect("the first line does not wait for EOF")),
        b"INFO needle\n"
    );
}
