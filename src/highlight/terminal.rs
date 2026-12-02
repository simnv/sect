//! Theme selection: the color depth and the terminal background
//! (spec 9.2 and 9.3).
//!
//! The functions with an `env` argument do not read the process
//! environment, so that the tests can give each case its own values.

use std::time::{Duration, Instant};

use super::theme::{self, Depth, Theme};

/// The longest time that the background query can take (spec 9.3).
const QUERY_BUDGET: Duration = Duration::from_millis(100);

/// The background color of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Background {
    Dark,
    Light,
}

/// The color depth from `--color-depth`, else from the environment.
pub(crate) fn depth(flag: Option<u16>, env: &dyn Fn(&str) -> Option<String>) -> Depth {
    if let Some(depth) = flag.and_then(Depth::from_bits) {
        return depth;
    }
    let colorterm = env("COLORTERM");
    if matches!(colorterm.as_deref(), Some("truecolor" | "24bit")) || env("WT_SESSION").is_some() {
        Depth::True
    } else if env("TERM").is_some_and(|term| term.contains("256color")) {
        Depth::Ansi256
    } else {
        Depth::Ansi16
    }
}

/// The background from `COLORFGBG` (`fg;bg` or `fg;default;bg`).
/// The colors 7 and 9 to 15 are light; the other colors are dark.
pub(crate) fn colorfgbg(value: &str) -> Option<Background> {
    let bg = value.rsplit(';').next()?.trim();
    match bg.parse::<u8>().ok()? {
        7 | 9..=15 => Some(Background::Light),
        0..=6 | 8 => Some(Background::Dark),
        _ => None,
    }
}

/// True if the program can ask the terminal for its background color:
/// stdout is a terminal and `TERM` is not `dumb`. The caller also makes
/// sure that the theme name is a family name or no name.
fn may_query(stdout_terminal: bool, term: Option<&str>) -> bool {
    stdout_terminal && term != Some("dumb")
}

/// The result of [select].
pub(crate) struct Selection {
    pub theme: &'static Theme,
    /// A message for stderr: `SECT_THEME` has an unknown name.
    pub warning: Option<String>,
}

/// Select the theme. `flag` is the value of `--theme`; the parser makes sure
/// that it is a known name. `query` asks the terminal for its background.
pub(crate) fn select(
    flag: Option<&str>,
    depth_flag: Option<u16>,
    stdout_terminal: bool,
    env: &dyn Fn(&str) -> Option<String>,
    query: &mut dyn FnMut() -> Option<Background>,
) -> Selection {
    let mut warning = None;
    let from_env = env("SECT_THEME");
    let name = flag.or(from_env.as_deref().filter(|name| !name.is_empty()));
    let (dark, light) = match name.map(|name| (name, theme::resolve(name))) {
        Some((_, Some(pair))) => pair,
        Some((name, None)) => {
            warning = Some(format!(
                "unknown theme '{name}' in SECT_THEME: use --list-themes to see the names"
            ));
            theme::resolve("sect").expect("default family")
        }
        None => theme::resolve("sect").expect("default family"),
    };
    let depth = depth(depth_flag, env);
    let mut variant = dark;
    if dark != light {
        let term = env("TERM");
        let asked = may_query(stdout_terminal, term.as_deref())
            .then(&mut *query)
            .flatten();
        let background = asked.or_else(|| env("COLORFGBG").as_deref().and_then(colorfgbg));
        if background == Some(Background::Light) {
            variant = light;
        }
    }
    Selection {
        theme: theme::cached(variant, depth),
        warning,
    }
}

/// Ask the terminal for its background color (OSC 11). The DA1 query after
/// it gives a fast answer when the terminal does not know OSC 11.
/// Return None on error, on timeout, or when the job is in the background.
pub(crate) fn query_background() -> Option<Background> {
    let start = Instant::now();
    if !foreground() {
        return None;
    }
    let mut options = terminal_colorsaurus::QueryOptions::default();
    options.timeout = QUERY_BUDGET.checked_sub(start.elapsed())?;
    let color = terminal_colorsaurus::background_color(options).ok()?;
    Some(if color.perceived_lightness() > 0.5 {
        Background::Light
    } else {
        Background::Dark
    })
}

/// True if the query cannot stop the process with `SIGTTOU`.
///
/// The query puts the terminal in raw mode. If the terminal is the
/// controlling terminal and the process group is not in the foreground,
/// the system stops the job. The standard library cannot read the process
/// groups without `unsafe` code, so ask `ps`. On an error, do not query.
#[cfg(unix)]
fn foreground() -> bool {
    let output = std::process::Command::new("ps")
        .args(["-o", "tpgid=,pgid=", "-p", &std::process::id().to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match output {
        Ok(output) if output.status.success() => {
            parse_ps(&String::from_utf8_lossy(&output.stdout)).unwrap_or(false)
        }
        _ => false,
    }
}

#[cfg(not(unix))]
fn foreground() -> bool {
    true
}

/// Parse `TPGID PGID`. A process without a controlling terminal has a
/// TPGID of 0 or -1: no signal can stop it.
#[cfg_attr(not(unix), allow(dead_code))]
fn parse_ps(text: &str) -> Option<bool> {
    let mut fields = text.split_ascii_whitespace();
    let tpgid: i64 = fields.next()?.parse().ok()?;
    let pgid: i64 = fields.next()?.parse().ok()?;
    Some(tpgid <= 0 || tpgid == pgid)
}

/// Select the theme for this run. Call it only when highlighting is on.
/// Write a warning to stderr if `SECT_THEME` has an unknown name.
pub(crate) fn theme_for_run(
    flag: Option<&str>,
    depth_flag: Option<u16>,
    stdout_terminal: bool,
) -> &'static Theme {
    let env = |key: &str| std::env::var(key).ok();
    let depth_flag = depth_flag.or_else(|| legacy_console().then_some(16));
    let selection = select(
        flag,
        depth_flag,
        stdout_terminal,
        &env,
        &mut query_background,
    );
    if let Some(warning) = selection.warning {
        crate::report(&[warning.as_bytes()]);
    }
    selection.theme
}

/// True on a Windows console without virtual terminal support. There,
/// `anstream` shows only the 16 ANSI colors.
pub(crate) fn legacy_console() -> bool {
    cfg!(windows)
        && anstream::AutoStream::always(std::io::stdout()).current_choice()
            == anstream::ColorChoice::Always
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_string())
        }
    }

    #[test]
    fn depth_detection() {
        let d = |flag, pairs: &[(&str, &str)]| depth(flag, &env_of(pairs));
        assert_eq!(d(None, &[("COLORTERM", "truecolor")]), Depth::True);
        assert_eq!(d(None, &[("COLORTERM", "24bit")]), Depth::True);
        assert_eq!(d(None, &[("WT_SESSION", "x")]), Depth::True);
        assert_eq!(d(None, &[("TERM", "xterm-256color")]), Depth::Ansi256);
        assert_eq!(
            d(None, &[("TERM", "screen-256color"), ("COLORTERM", "yes")]),
            Depth::Ansi256
        );
        assert_eq!(d(None, &[("TERM", "xterm")]), Depth::Ansi16);
        assert_eq!(d(None, &[]), Depth::Ansi16);
        assert_eq!(d(Some(16), &[("COLORTERM", "truecolor")]), Depth::Ansi16);
        assert_eq!(d(Some(256), &[]), Depth::Ansi256);
        assert_eq!(d(Some(24), &[]), Depth::True);
    }

    #[test]
    fn colorfgbg_values() {
        assert_eq!(colorfgbg("15;0"), Some(Background::Dark));
        assert_eq!(colorfgbg("0;15"), Some(Background::Light));
        assert_eq!(colorfgbg("0;default;7"), Some(Background::Light));
        assert_eq!(colorfgbg("15;8"), Some(Background::Dark));
        assert_eq!(colorfgbg("15;default"), None);
        assert_eq!(colorfgbg(""), None);
        assert_eq!(colorfgbg("0;99"), None);
    }

    #[test]
    fn ps_output() {
        assert_eq!(parse_ps("  4474  4474\n"), Some(true));
        assert_eq!(parse_ps("  4474  4480\n"), Some(false));
        assert_eq!(parse_ps("     0  4480\n"), Some(true));
        assert_eq!(parse_ps("    -1  4480\n"), Some(true));
        assert_eq!(parse_ps(""), None);
        assert_eq!(parse_ps("x y"), None);
    }

    /// Run [select] and count the queries.
    fn run(
        flag: Option<&str>,
        terminal: bool,
        pairs: &[(&str, &str)],
        answer: Option<Background>,
    ) -> (Selection, u32) {
        let calls = Cell::new(0);
        let mut query = || {
            calls.set(calls.get() + 1);
            answer
        };
        let selection = select(flag, Some(24), terminal, &env_of(pairs), &mut query);
        (selection, calls.get())
    }

    const XTERM: (&str, &str) = ("TERM", "xterm-256color");

    #[test]
    fn query_only_for_a_family_on_a_terminal() {
        let light = Some(Background::Light);
        // The default and family names ask the terminal.
        let (s, n) = run(None, true, &[XTERM], light);
        assert_eq!((s.theme.name(), n), ("sect-light", 1));
        let (s, n) = run(Some("gruvbox"), true, &[XTERM], light);
        assert_eq!((s.theme.name(), n), ("gruvbox-light", 1));
        let (s, n) = run(None, true, &[XTERM, ("SECT_THEME", "solarized")], light);
        assert_eq!((s.theme.name(), n), ("solarized-light", 1));
        // No query: stdout is not a terminal, a variant is named, TERM=dumb.
        let (s, n) = run(None, false, &[XTERM], light);
        assert_eq!((s.theme.name(), n), ("sect-dark", 0));
        let (s, n) = run(Some("sect-dark"), true, &[XTERM], light);
        assert_eq!((s.theme.name(), n), ("sect-dark", 0));
        let (s, n) = run(Some("nord"), true, &[XTERM], light);
        assert_eq!((s.theme.name(), n), ("nord", 0));
        let env = [XTERM, ("SECT_THEME", "gruvbox-light")];
        let (s, n) = run(None, true, &env, Some(Background::Dark));
        assert_eq!((s.theme.name(), n), ("gruvbox-light", 0));
        let (s, n) = run(None, true, &[("TERM", "dumb")], light);
        assert_eq!((s.theme.name(), n), ("sect-dark", 0));
    }

    #[test]
    fn colorfgbg_is_the_fallback() {
        let env = [XTERM, ("COLORFGBG", "0;15")];
        // The query fails (no answer, timeout or background job).
        let (s, n) = run(None, true, &env, None);
        assert_eq!((s.theme.name(), n), ("sect-light", 1));
        // The query wins over COLORFGBG.
        let (s, _) = run(None, true, &env, Some(Background::Dark));
        assert_eq!(s.theme.name(), "sect-dark");
        // No query in a pipe: use COLORFGBG.
        let (s, n) = run(Some("solarized"), false, &env, None);
        assert_eq!((s.theme.name(), n), ("solarized-light", 0));
        // No COLORFGBG: dark.
        let (s, _) = run(None, true, &[XTERM], None);
        assert_eq!(s.theme.name(), "sect-dark");
    }

    #[test]
    fn flag_wins_and_bad_env_warns() {
        let env = [XTERM, ("SECT_THEME", "nord")];
        let (s, _) = run(Some("dracula"), true, &env, None);
        assert_eq!(s.theme.name(), "dracula");
        assert!(s.warning.is_none());
        let env = [XTERM, ("SECT_THEME", "no-such-theme")];
        let (s, n) = run(None, true, &env, Some(Background::Light));
        assert_eq!((s.theme.name(), n), ("sect-light", 1));
        assert!(s.warning.unwrap().contains("'no-such-theme' in SECT_THEME"));
        // The flag hides a bad SECT_THEME.
        let (s, _) = run(Some("nord"), true, &env, None);
        assert!(s.warning.is_none());
        // An empty SECT_THEME is the same as no SECT_THEME.
        let (s, _) = run(None, false, &[("SECT_THEME", "")], None);
        assert!(s.warning.is_none());
    }
}
