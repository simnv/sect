//! Verifies that every runnable example in `README.md` matches the actual
//! output of `sect`.
//!
//! Directives in `README.md` (HTML comments, invisible when rendered):
//! - `<!-- example-file: NAME -->` before a fenced code block writes `NAME`
//!   into the temporary working directory.
//! - `<!-- example-run -->` (or `<!-- example-run: exit=N -->`) before two
//!   consecutive fenced code blocks runs the first block (`sect ...`) and
//!   asserts that stdout equals the second block byte-for-byte.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let id = N.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("sect-readme-examples-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct ExampleRun {
    line: usize,
    command: String,
    expected: String,
    exit_code: i32,
}

fn parse_fence(lines: &[&str], mut i: usize, context: &str) -> (String, usize) {
    while i < lines.len() && lines[i].trim().is_empty() {
        i += 1;
    }
    assert!(
        i < lines.len() && lines[i].starts_with("```"),
        "expected opening code fence after {context}"
    );
    i += 1;
    let mut body = String::new();
    while i < lines.len() && !lines[i].starts_with("```") {
        body.push_str(lines[i]);
        body.push('\n');
        i += 1;
    }
    assert!(i < lines.len(), "unterminated code fence after {context}");
    (body, i + 1)
}

fn split_args(cmd: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_arg = false;
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '\\' {
                    if let Some(&next) = chars.peek()
                        && matches!(next, '"' | '\\')
                    {
                        cur.push(chars.next().unwrap());
                    } else {
                        cur.push('\\');
                    }
                } else {
                    cur.push(c);
                }
            }
            Some(_) => unreachable!(),
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_arg = true;
                }
                c if c.is_ascii_whitespace() => {
                    if in_arg {
                        args.push(std::mem::take(&mut cur));
                        in_arg = false;
                    }
                }
                _ => {
                    cur.push(c);
                    in_arg = true;
                }
            },
        }
    }
    assert!(
        quote.is_none(),
        "unterminated quote in README command: {cmd}"
    );
    if in_arg {
        args.push(cur);
    }
    args
}

fn parse_readme(text: &str) -> (Vec<(String, String)>, Vec<ExampleRun>) {
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut files = Vec::new();
    let mut runs = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        let line_no = i + 1;
        if let Some(rest) = trimmed
            .strip_prefix("<!-- example-file:")
            .and_then(|s| s.strip_suffix("-->"))
        {
            let name = rest.trim().to_string();
            assert!(
                !name.is_empty(),
                "empty example-file name at line {line_no}"
            );
            let (content, next) =
                parse_fence(&lines, i + 1, &format!("example-file at line {line_no}"));
            files.push((name, content));
            i = next;
        } else if let Some(rest) = trimmed
            .strip_prefix("<!-- example-run")
            .and_then(|s| s.strip_suffix("-->"))
        {
            let rest = rest.trim();
            let exit_code = if rest.is_empty() {
                0
            } else if let Some(code) = rest
                .strip_prefix(':')
                .and_then(|s| s.trim().strip_prefix("exit="))
            {
                code.parse::<i32>()
                    .unwrap_or_else(|_| panic!("invalid exit code at line {line_no}: {rest}"))
            } else {
                panic!("invalid example-run directive at line {line_no}: {trimmed}");
            };
            let (cmd_block, after_cmd) = parse_fence(
                &lines,
                i + 1,
                &format!("example-run command at line {line_no}"),
            );
            let (out_block, after_out) = parse_fence(
                &lines,
                after_cmd,
                &format!("example-run output at line {line_no}"),
            );
            let command = cmd_block.trim().to_string();
            assert!(
                !command.contains('\n'),
                "README example command at line {line_no} must be a single line"
            );
            runs.push(ExampleRun {
                line: line_no,
                command,
                expected: out_block,
                exit_code,
            });
            i = after_out;
        } else {
            i += 1;
        }
    }
    (files, runs)
}

#[test]
fn readme_examples_match_sect_output() {
    let readme_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let readme = fs::read_to_string(&readme_path).expect("read README.md");
    let (files, runs) = parse_readme(&readme);

    assert!(
        !files.is_empty(),
        "expected at least one <!-- example-file: ... --> block in README.md"
    );
    assert!(
        runs.len() >= 8,
        "expected at least 8 <!-- example-run --> blocks in README.md, found {}",
        runs.len()
    );

    let dir = TempDir::new();
    for (name, content) in &files {
        let path = dir.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent dir");
        }
        fs::write(&path, content).expect("write fixture file");
    }

    let resolve_bin = |var: &str, default: &str| -> PathBuf {
        let p = env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(default));
        if p.is_relative() {
            env::current_dir().expect("current_dir").join(p)
        } else {
            p
        }
    };
    let sect_bin = resolve_bin("SECT_BIN", env!("CARGO_BIN_EXE_sect"));
    let section_bin = resolve_bin("SECTION_BIN", env!("CARGO_BIN_EXE_section"));

    for run in &runs {
        let args = split_args(&run.command);
        assert!(
            !args.is_empty(),
            "empty command at README.md line {}",
            run.line
        );
        let bin = match args[0].as_str() {
            "sect" => &sect_bin,
            "section" => &section_bin,
            other => panic!(
                "README.md line {}: command must start with 'sect' or 'section', got '{other}'",
                run.line
            ),
        };
        let output = Command::new(bin)
            .args(&args[1..])
            .current_dir(&dir.0)
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("failed to run `{}`: {e}", run.command));

        let actual_code = output.status.code().unwrap_or(-1);
        let actual_stdout = String::from_utf8(output.stdout)
            .unwrap_or_else(|_| panic!("non-UTF-8 stdout for `{}`", run.command));
        let actual_stderr = String::from_utf8_lossy(&output.stderr);

        assert_eq!(
            actual_code, run.exit_code,
            "README.md line {} (`{}`): wrong exit code\nstderr:\n{actual_stderr}",
            run.line, run.command
        );
        assert!(
            actual_stderr.is_empty(),
            "README.md line {} (`{}`): unexpected stderr:\n{actual_stderr}",
            run.line,
            run.command
        );
        assert_eq!(
            actual_stdout, run.expected,
            "README.md line {} (`{}`): output does not match README",
            run.line, run.command
        );
    }
}
