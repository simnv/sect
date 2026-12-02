//! Theme selection: the color depth and the light or dark variant
//! (spec 9.2 and 9.3).
//!
//! `sect` does not send terminal queries or read terminal input (spec 9.3).
//! The flags and environment select the theme. The Windows output adapter
//! limits the color depth on a console without virtual terminal support.
//!
//! The functions with an `env` argument do not read the process
//! environment, so that the tests can give each case its own values.

use std::ffi::OsString;

use super::theme::{self, Depth, Theme};

/// An environment: the value of a variable, or None if it is not set.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// The background color of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Background {
    Dark,
    Light,
}

/// True if the variable is set and is not empty.
fn set(env: Env, key: &str) -> bool {
    env(key).is_some_and(|value| !value.is_empty())
}

/// The color depth from `--color-depth`, else from the environment.
/// An empty `WT_SESSION` does not count.
pub(crate) fn depth(flag: Option<u16>, env: Env) -> Depth {
    if let Some(depth) = flag.and_then(Depth::from_bits) {
        return depth;
    }
    let colorterm = env("COLORTERM");
    let truecolor = matches!(
        colorterm.as_deref().and_then(|v| v.to_str()),
        Some("truecolor" | "24bit")
    );
    let term = env("TERM");
    if truecolor || set(env, "WT_SESSION") {
        Depth::True
    } else if term
        .as_deref()
        .and_then(|v| v.to_str())
        .is_some_and(|term| term.contains("256color"))
    {
        Depth::Ansi256
    } else {
        Depth::Ansi16
    }
}

/// The background from `COLORFGBG`: `fg;bg` or `fg;default;bg`, where `bg`
/// is a color number. The colors 7 and 9 to 15 are light; the other colors
/// are dark. Return None for a value that has a different form.
pub(crate) fn colorfgbg(value: &str) -> Option<Background> {
    let fields: Vec<&str> = value.split(';').collect();
    if !(2..=3).contains(&fields.len()) {
        return None;
    }
    let bg = fields[fields.len() - 1];
    if bg.is_empty() || !bg.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match bg.parse::<u8>().ok()? {
        7 | 9..=15 => Some(Background::Light),
        0..=6 | 8 => Some(Background::Dark),
        _ => None,
    }
}

/// The result of [select].
pub(crate) struct Selection {
    pub theme: &'static Theme,
    /// A message for stderr: `SECT_THEME` has a value that is not a theme.
    pub warning: Option<String>,
}

/// Select the theme. `flag` is the value of `--theme`; the parser makes sure
/// that it is a known name. Without the flag, a `SECT_THEME` that is not
/// empty names the theme. A family name and the default select the light
/// variant only when `COLORFGBG` names a light background.
pub(crate) fn select(flag: Option<&str>, depth_flag: Option<u16>, env: Env) -> Selection {
    let mut warning = None;
    let named = match flag {
        Some(name) => theme::resolve(name),
        None => env("SECT_THEME")
            .filter(|value| !value.is_empty())
            .and_then(|value| {
                let pair = value.to_str().and_then(theme::resolve);
                if pair.is_none() {
                    let name = crate::escape_diagnostic_bytes(value.as_encoded_bytes());
                    warning = Some(format!(
                        "unknown theme '{name}' in SECT_THEME: use --list-themes to see the names"
                    ));
                }
                pair
            }),
    };
    let (dark, light) = named.unwrap_or_else(|| theme::resolve("sect").expect("default family"));
    let mut variant = dark;
    if dark != light {
        let background = env("COLORFGBG")
            .as_deref()
            .and_then(|v| v.to_str())
            .and_then(colorfgbg);
        if background == Some(Background::Light) {
            variant = light;
        }
    }
    Selection {
        theme: theme::cached(variant, depth(depth_flag, env)),
        warning,
    }
}

/// Select the theme for this run. Call it only when highlighting is on.
/// Write a warning to stderr if `SECT_THEME` is not a theme name.
pub(crate) fn theme_for_run(flag: Option<&str>, depth_flag: Option<u16>) -> &'static Theme {
    let env = |key: &str| std::env::var_os(key);
    let depth_flag = console_depth(depth_flag, legacy_console());
    let selection = select(flag, depth_flag, &env);
    if let Some(warning) = selection.warning {
        crate::report(&[warning.as_bytes()]);
    }
    selection.theme
}

fn console_depth(flag: Option<u16>, legacy: bool) -> Option<u16> {
    if legacy { Some(16) } else { flag }
}

/// True on a Windows console without virtual terminal support. There,
/// `anstream` shows only the 16 ANSI colors.
fn legacy_console() -> bool {
    cfg!(windows)
        && anstream::AutoStream::always(std::io::stdout()).current_choice()
            == anstream::ColorChoice::Always
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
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
    fn legacy_console_caps_the_depth_even_with_a_flag() {
        let env = env_of(&[("COLORTERM", "truecolor")]);
        for flag in [None, Some(16), Some(256), Some(24)] {
            assert_eq!(depth(console_depth(flag, true), &env), Depth::Ansi16);
            assert_eq!(depth(console_depth(flag, false), &env), depth(flag, &env));
        }
    }

    #[test]
    fn empty_wt_session_does_not_count() {
        let d = |pairs: &[(&str, &str)]| depth(None, &env_of(pairs));
        assert_eq!(d(&[("WT_SESSION", ""), ("TERM", "xterm")]), Depth::Ansi16);
        assert_eq!(
            d(&[("WT_SESSION", ""), ("TERM", "xterm-256color")]),
            Depth::Ansi256
        );
    }

    #[test]
    fn colorfgbg_values() {
        assert_eq!(colorfgbg("15;0"), Some(Background::Dark));
        assert_eq!(colorfgbg("0;15"), Some(Background::Light));
        assert_eq!(colorfgbg("0;7"), Some(Background::Light));
        assert_eq!(colorfgbg("0;default;7"), Some(Background::Light));
        assert_eq!(colorfgbg("15;default;0"), Some(Background::Dark));
        assert_eq!(colorfgbg("15;8"), Some(Background::Dark));
        assert_eq!(colorfgbg("0;9"), Some(Background::Light));
        // Values that cannot be parsed.
        for value in [
            "15;default",
            "",
            "15",
            "0;99",
            "0;256",
            "0;+15",
            "0; 15",
            "0;15;",
            "0;1;2;15",
            "light",
            "0;١٥",
        ] {
            assert_eq!(colorfgbg(value), None, "{value:?}");
        }
    }

    /// Run [select] and record the variables that it reads.
    fn run(flag: Option<&str>, pairs: &[(&str, &str)]) -> (Selection, Vec<String>) {
        let read = RefCell::new(Vec::new());
        let env = |key: &str| {
            read.borrow_mut().push(key.to_string());
            env_of(pairs)(key)
        };
        let selection = select(flag, Some(24), &env);
        (selection, read.into_inner())
    }

    fn name(flag: Option<&str>, pairs: &[(&str, &str)]) -> &'static str {
        run(flag, pairs).0.theme.name()
    }

    const LIGHT: (&str, &str) = ("COLORFGBG", "0;15");
    const DARK: (&str, &str) = ("COLORFGBG", "15;0");

    #[test]
    fn colorfgbg_selects_the_variant_of_a_family() {
        assert_eq!(name(None, &[LIGHT]), "sect-light");
        assert_eq!(name(None, &[DARK]), "sect-dark");
        assert_eq!(name(None, &[]), "sect-dark");
        assert_eq!(name(None, &[("COLORFGBG", "garbage")]), "sect-dark");
        assert_eq!(name(None, &[("COLORFGBG", "0;default")]), "sect-dark");
        assert_eq!(name(Some("gruvbox"), &[LIGHT]), "gruvbox-light");
        assert_eq!(name(Some("gruvbox"), &[DARK]), "gruvbox-dark");
        assert_eq!(name(Some("sect"), &[LIGHT]), "sect-light");
        let env = [LIGHT, ("SECT_THEME", "solarized")];
        assert_eq!(name(None, &env), "solarized-light");
        let env = [("COLORFGBG", "0;99"), ("SECT_THEME", "solarized")];
        assert_eq!(name(None, &env), "solarized-dark");
    }

    #[test]
    fn a_variant_ignores_colorfgbg() {
        assert_eq!(name(Some("sect-dark"), &[LIGHT]), "sect-dark");
        assert_eq!(name(Some("solarized-light"), &[DARK]), "solarized-light");
        assert_eq!(name(Some("nord"), &[LIGHT]), "nord");
        let env = [DARK, ("SECT_THEME", "gruvbox-light")];
        assert_eq!(name(None, &env), "gruvbox-light");
        let (_, read) = run(Some("nord"), &[LIGHT]);
        assert!(!read.iter().any(|key| key == "COLORFGBG"), "{read:?}");
    }

    #[test]
    fn flag_wins_and_bad_env_warns() {
        let (s, _) = run(Some("dracula"), &[("SECT_THEME", "nord")]);
        assert_eq!(s.theme.name(), "dracula");
        assert!(s.warning.is_none());
        let env = [LIGHT, ("SECT_THEME", "no-such-theme")];
        let (s, _) = run(None, &env);
        assert_eq!(s.theme.name(), "sect-light");
        let warning = s.warning.unwrap();
        assert!(
            warning.contains("'no-such-theme' in SECT_THEME"),
            "{warning}"
        );
        // The flag hides a bad SECT_THEME.
        let (s, _) = run(Some("nord"), &env);
        assert!(s.warning.is_none());
        // An empty SECT_THEME is the same as no SECT_THEME.
        let (s, _) = run(None, &[("SECT_THEME", "")]);
        assert!(s.warning.is_none());
        assert_eq!(s.theme.name(), "sect-dark");
        let (s, _) = run(None, &[LIGHT, ("SECT_THEME", "")]);
        assert_eq!(s.theme.name(), "sect-light");
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_sect_theme_warns_one_time() {
        use std::os::unix::ffi::OsStringExt;

        let env = |key: &str| match key {
            "SECT_THEME" => Some(OsString::from_vec(b"sect\xff\x1b[31m".to_vec())),
            "COLORFGBG" => Some(OsString::from("0;15")),
            _ => None,
        };
        let s = select(None, Some(24), &env);
        assert_eq!(s.theme.name(), "sect-light");
        assert_eq!(
            s.warning.as_deref(),
            Some(
                r"unknown theme 'sect\xff\x1b[31m' in SECT_THEME: use --list-themes to see the names"
            )
        );
    }

    #[test]
    fn explicit_theme_does_not_read_sect_theme() {
        let (s, read) = run(Some("nord"), &[("SECT_THEME", "bad")]);
        assert!(s.warning.is_none());
        assert!(!read.iter().any(|key| key == "SECT_THEME"), "{read:?}");
    }
}
