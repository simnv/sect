//! Built-in themes and color depth (spec 9.1 and 9.2).
//!
//! A variant has an RGB palette. All variants use the same
//! map from token class to role, so that a class looks the same in each
//! theme family. `Theme::build` makes the escape bytes of a variant for one
//! color depth. The program makes each theme one time and keeps it.
//!
//! Palette sources (see `THIRD-PARTY-NOTICES` and `third-party/`):
//! - `sect-dark`, `sect-light`: Tokyo Night and Tokyo Night Day of
//!   tokyonight.nvim by Folke Lemaitre, Apache-2.0
//!   (<https://github.com/folke/tokyonight.nvim>). The hit colors are our own.
//! - `solarized-*`: Solarized by Ethan Schoonover, MIT
//!   (<https://github.com/altercation/solarized>).
//! - `gruvbox-*`: gruvbox by Pavel Pertsev, MIT (<https://github.com/morhetz/gruvbox>).
//! - `nord`: Nord by Sven Greb, MIT (<https://github.com/nordtheme/nord>). The
//!   comment color is from Nord Vim, MIT (<https://github.com/nordtheme/vim>).
//! - `dracula`: Dracula Theme, MIT (<https://github.com/dracula/dracula-theme>).
//!
//! The search colors of each theme give the hit style.

use std::{
    fmt,
    io::{self, Write},
    sync::OnceLock,
};

use super::Class;

/// An sRGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rgb(pub u8, pub u8, pub u8);

const fn hex(value: u32) -> Rgb {
    Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

/// The number of colors that the terminal can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// 24-bit color.
    True,
    /// The xterm palette of 256 colors.
    Ansi256,
    /// The 16 ANSI colors.
    Ansi16,
}

impl Depth {
    pub const ALL: [Self; 3] = [Self::True, Self::Ansi256, Self::Ansi16];

    /// The value of `--color-depth`: 24, 256 or 16.
    pub const fn from_bits(bits: u16) -> Option<Self> {
        match bits {
            24 => Some(Self::True),
            256 => Some(Self::Ansi256),
            16 => Some(Self::Ansi16),
            _ => None,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::True => 0,
            Self::Ansi256 => 1,
            Self::Ansi16 => 2,
        }
    }
}

/// The color roles of one variant.
struct Roles {
    /// Punctuation of structured formats.
    subtle: Rgb,
    comment: Rgb,
    red: Rgb,
    orange: Rgb,
    yellow: Rgb,
    green: Rgb,
    cyan: Rgb,
    blue: Rgb,
    purple: Rgb,
    magenta: Rgb,
    hit_fg: Rgb,
    hit_bg: Rgb,
}

/// A theme that `--theme` can name.
pub(crate) struct Variant {
    pub name: &'static str,
    pub family: &'static str,
    pub light: bool,
    roles: Roles,
}

const SECT_DARK: Variant = Variant {
    name: "sect-dark",
    family: "sect",
    light: false,
    roles: Roles {
        subtle: hex(0xa9b1d6),
        comment: hex(0x737aa2),
        red: hex(0xf7768e),
        orange: hex(0xff9e64),
        yellow: hex(0xe0af68),
        green: hex(0x9ece6a),
        cyan: hex(0x7dcfff),
        blue: hex(0x7aa2f7),
        purple: hex(0x9d7cd8),
        magenta: hex(0xbb9af7),
        hit_fg: hex(0xffffff),
        hit_bg: hex(0x872536),
    },
};

const SECT_LIGHT: Variant = Variant {
    name: "sect-light",
    family: "sect",
    light: true,
    roles: Roles {
        subtle: hex(0x6172b0),
        comment: hex(0x848cb5),
        red: hex(0xf52a65),
        orange: hex(0xb15c00),
        yellow: hex(0x8c6c3e),
        green: hex(0x587539),
        cyan: hex(0x007197),
        blue: hex(0x2e7de9),
        purple: hex(0x7847bd),
        magenta: hex(0x9854f1),
        hit_fg: hex(0x1a1b26),
        hit_bg: hex(0xffd75f),
    },
};

/// Solarized accents. Only the base tones change between dark and light.
const fn solarized(name: &'static str, light: bool) -> Variant {
    let (subtle, comment) = if light {
        (hex(0x586e75), hex(0x93a1a1))
    } else {
        (hex(0x93a1a1), hex(0x586e75))
    };
    Variant {
        name,
        family: "solarized",
        light,
        roles: Roles {
            subtle,
            comment,
            red: hex(0xdc322f),
            orange: hex(0xcb4b16),
            yellow: hex(0xb58900),
            green: hex(0x859900),
            cyan: hex(0x2aa198),
            blue: hex(0x268bd2),
            purple: hex(0x6c71c4),
            magenta: hex(0xd33682),
            hit_fg: if light { hex(0xfdf6e3) } else { hex(0x002b36) },
            hit_bg: hex(0xb58900),
        },
    }
}

const GRUVBOX_DARK: Variant = Variant {
    name: "gruvbox-dark",
    family: "gruvbox",
    light: false,
    roles: Roles {
        subtle: hex(0xd5c4a1),
        comment: hex(0x928374),
        red: hex(0xfb4934),
        orange: hex(0xfe8019),
        yellow: hex(0xfabd2f),
        green: hex(0xb8bb26),
        cyan: hex(0x8ec07c),
        blue: hex(0x83a598),
        purple: hex(0xd3869b),
        magenta: hex(0xd3869b),
        hit_fg: hex(0x282828),
        hit_bg: hex(0xfabd2f),
    },
};

const GRUVBOX_LIGHT: Variant = Variant {
    name: "gruvbox-light",
    family: "gruvbox",
    light: true,
    roles: Roles {
        subtle: hex(0x504945),
        comment: hex(0x928374),
        red: hex(0x9d0006),
        orange: hex(0xaf3a03),
        yellow: hex(0xb57614),
        green: hex(0x79740e),
        cyan: hex(0x427b58),
        blue: hex(0x076678),
        purple: hex(0x8f3f71),
        magenta: hex(0x8f3f71),
        hit_fg: hex(0xfbf1c7),
        hit_bg: hex(0xb57614),
    },
};

const NORD: Variant = Variant {
    name: "nord",
    family: "nord",
    light: false,
    roles: Roles {
        subtle: hex(0xeceff4),
        comment: hex(0x616e88),
        red: hex(0xbf616a),
        orange: hex(0xd08770),
        yellow: hex(0xebcb8b),
        green: hex(0xa3be8c),
        cyan: hex(0x88c0d0),
        blue: hex(0x81a1c1),
        purple: hex(0xb48ead),
        magenta: hex(0xb48ead),
        hit_fg: hex(0x2e3440),
        hit_bg: hex(0x88c0d0),
    },
};

const DRACULA: Variant = Variant {
    name: "dracula",
    family: "dracula",
    light: false,
    roles: Roles {
        subtle: hex(0xf8f8f2),
        comment: hex(0x6272a4),
        red: hex(0xff5555),
        orange: hex(0xffb86c),
        yellow: hex(0xf1fa8c),
        green: hex(0x50fa7b),
        cyan: hex(0x8be9fd),
        blue: hex(0xff79c6),
        purple: hex(0xbd93f9),
        magenta: hex(0xbd93f9),
        hit_fg: hex(0x282a36),
        hit_bg: hex(0xffb86c),
    },
};

/// All variants. The first one is the default for a dark background.
pub(crate) const VARIANTS: [Variant; 8] = [
    SECT_DARK,
    SECT_LIGHT,
    solarized("solarized-dark", false),
    solarized("solarized-light", true),
    GRUVBOX_DARK,
    GRUVBOX_LIGHT,
    NORD,
    DRACULA,
];

const BOLD: u8 = 1;
const DIM: u8 = 2;
const ITALIC: u8 = 4;
const UNDERLINE: u8 = 8;

/// The role of each color in a style.
#[derive(Clone, Copy)]
enum Role {
    Subtle,
    Comment,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Magenta,
    HitFg,
    HitBg,
    StateDown,
    StateUp,
    LogError,
    LogDebug,
}

impl Role {
    const fn rgb(self, r: &Roles) -> Rgb {
        match self {
            Self::Subtle => r.subtle,
            Self::Comment | Self::LogDebug => r.comment,
            Self::Red | Self::StateDown | Self::LogError => r.red,
            Self::Orange => r.orange,
            Self::Yellow => r.yellow,
            Self::Green | Self::StateUp => r.green,
            Self::Cyan => r.cyan,
            Self::Blue => r.blue,
            Self::Purple => r.purple,
            Self::Magenta => r.magenta,
            Self::HitFg => r.hit_fg,
            Self::HitBg => r.hit_bg,
        }
    }

    const fn ansi256(self, variant: &Variant) -> u8 {
        match self {
            Self::StateUp => {
                if variant.light {
                    28
                } else {
                    34
                }
            }
            Self::LogError => {
                if variant.light {
                    161
                } else {
                    196
                }
            }
            Self::LogDebug => {
                if variant.light {
                    239
                } else {
                    250
                }
            }
            Self::StateDown => {
                let red = nearest_256(variant.roles.red);
                // Solarized red and orange both map to 166.
                if red == nearest_256(variant.roles.orange) {
                    160
                } else {
                    red
                }
            }
            _ => nearest_256(self.rgb(&variant.roles)),
        }
    }

    /// ANSI indices for dark and light backgrounds.
    const fn ansi16(self, light: bool) -> u8 {
        let (dark, day) = match self {
            Self::Subtle => (7, 8),
            Self::Comment => (8, 8),
            Self::Red | Self::StateDown => (1, 1),
            Self::Orange => (3, 12),
            Self::Yellow => (11, 3),
            Self::Green => (2, 2),
            Self::Cyan => (14, 4),
            Self::Blue => (12, 4),
            Self::Purple => (5, 5),
            Self::Magenta => (13, 5),
            Self::HitFg => (15, 0),
            Self::HitBg => (4, 11),
            Self::StateUp => (10, 6),
            Self::LogError => (9, 9),
            Self::LogDebug => (7, 13),
        };
        if light { day } else { dark }
    }
}

/// The attributes and color roles of one style.
#[derive(Clone, Copy)]
struct Paint {
    attrs: u8,
    fg: Option<Role>,
    bg: Option<Role>,
}

const fn fg(attrs: u8, color: Role) -> Paint {
    Paint {
        attrs,
        fg: Some(color),
        bg: None,
    }
}

const fn attrs(attrs: u8) -> Paint {
    Paint {
        attrs,
        fg: None,
        bg: None,
    }
}

/// The map from token class to role. No class has a background, so the hit
/// style always differs from a class style.
const fn paint(class: Class) -> Paint {
    use Class::*;
    match class {
        Comment => fg(0, Role::Comment),
        LogDebug => fg(0, Role::LogDebug),
        Keyword | Key => fg(0, Role::Blue),
        Section | Heading => fg(BOLD, Role::Blue),
        Negation | Literal | Time => fg(0, Role::Magenta),
        StateDown => fg(0, Role::StateDown),
        Tag => fg(0, Role::Red),
        LogError => fg(BOLD, Role::LogError),
        StateUp => fg(0, Role::StateUp),
        String | Code => fg(0, Role::Green),
        Interface | LogInfo => fg(0, Role::Cyan),
        Url => fg(UNDERLINE, Role::Cyan),
        Link => fg(UNDERLINE, Role::Blue),
        Address => fg(0, Role::Purple),
        Prompt => fg(BOLD, Role::Purple),
        Mac | Number => fg(0, Role::Orange),
        Secret => fg(DIM, Role::Comment),
        ListMarker | LogWarn => fg(0, Role::Yellow),
        Punctuation => fg(0, Role::Subtle),
        Emphasis => attrs(ITALIC),
        Strong => attrs(BOLD),
    }
}

/// All classes in declaration order: `CLASSES[c as usize] == c`.
const CLASSES: [Class; 29] = {
    use Class::*;
    [
        Comment,
        Keyword,
        Section,
        Negation,
        StateDown,
        StateUp,
        Interface,
        Address,
        Mac,
        Number,
        String,
        Secret,
        Prompt,
        Url,
        Key,
        Literal,
        Tag,
        Punctuation,
        Heading,
        Emphasis,
        Strong,
        Code,
        Link,
        ListMarker,
        LogError,
        LogWarn,
        LogInfo,
        LogDebug,
        Time,
    ]
};

const _: () = assert!(Class::Time as usize + 1 == CLASSES.len());

/// The longest style: `ESC [ 1;2;3;4;38;2;255;255;255;48;2;255;255;255 m`.
const STYLE_CAP: usize = 44;

/// The escape bytes of one style.
#[derive(Clone, Copy)]
struct Style {
    len: u8,
    bytes: [u8; STYLE_CAP],
}

impl Style {
    const fn push(mut self, byte: u8) -> Self {
        self.bytes[self.len as usize] = byte;
        self.len += 1;
        self
    }

    /// Add `;` before each parameter except the first.
    const fn param(self, n: u8) -> Self {
        let mut s = if self.len > 2 { self.push(b';') } else { self };
        if n >= 100 {
            s = s.push(b'0' + n / 100);
        }
        if n >= 10 {
            s = s.push(b'0' + n / 10 % 10);
        }
        s.push(b'0' + n % 10)
    }

    const fn color(self, base: u8, role: Role, variant: &Variant, depth: Depth) -> Self {
        match depth {
            Depth::True => {
                let Rgb(r, g, b) = role.rgb(&variant.roles);
                self.param(base).param(2).param(r).param(g).param(b)
            }
            Depth::Ansi256 => self.param(base).param(5).param(role.ansi256(variant)),
            Depth::Ansi16 => {
                let n = role.ansi16(variant.light);
                // 30-37 and 90-97 for a foreground; add 10 for a background.
                let offset = if base == 38 { 0 } else { 10 };
                let code = if n < 8 { 30 + n } else { 82 + n };
                self.param(code + offset)
            }
        }
    }

    const fn new(paint: Paint, variant: &Variant, depth: Depth) -> Self {
        let mut s = Style {
            len: 0,
            bytes: [0; STYLE_CAP],
        }
        .push(0x1b)
        .push(b'[');
        if paint.attrs & BOLD != 0 {
            s = s.param(1);
        }
        if paint.attrs & DIM != 0 {
            s = s.param(2);
        }
        if paint.attrs & ITALIC != 0 {
            s = s.param(3);
        }
        if paint.attrs & UNDERLINE != 0 {
            s = s.param(4);
        }
        if let Some(c) = paint.fg {
            s = s.color(38, c, variant, depth);
        }
        if let Some(c) = paint.bg {
            s = s.color(48, c, variant, depth);
        }
        s.push(b'm')
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// A weighted square distance that is close to the perceived difference.
const fn distance(a: Rgb, b: Rgb) -> u32 {
    const fn square(x: u8, y: u8) -> u32 {
        let d = x.abs_diff(y) as u32;
        d * d
    }
    2 * square(a.0, b.0) + 4 * square(a.1, b.1) + 3 * square(a.2, b.2)
}

/// The xterm palette from index 16: a 6x6x6 cube, then 24 grays.
/// The first 16 colors change with the terminal settings, so do not use them.
const fn xterm_256(index: u8) -> Rgb {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    if index >= 232 {
        let v = 8 + 10 * (index - 232);
        Rgb(v, v, v)
    } else {
        let n = index - 16;
        Rgb(
            LEVELS[(n / 36) as usize],
            LEVELS[(n / 6 % 6) as usize],
            LEVELS[(n % 6) as usize],
        )
    }
}

const fn nearest_256(color: Rgb) -> u8 {
    let mut best = 16;
    let mut best_distance = u32::MAX;
    let mut index = 16u8;
    loop {
        let d = distance(color, xterm_256(index));
        if d < best_distance {
            best = index;
            best_distance = d;
        }
        if index == 255 {
            return best;
        }
        index += 1;
    }
}

/// A built-in theme at one color depth: the escape bytes of each style.
pub struct Theme {
    name: &'static str,
    depth: Depth,
    styles: [Style; CLASSES.len()],
    hit: Style,
    header: Style,
    line_number: Style,
}

impl fmt::Debug for Theme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Theme")
            .field("name", &self.name)
            .field("depth", &self.depth)
            .finish_non_exhaustive()
    }
}

impl Theme {
    /// `sect-dark` with 24-bit color.
    pub const DARK: Self = Self::build(&VARIANTS[0], Depth::True);

    const fn build(variant: &Variant, depth: Depth) -> Self {
        let mut styles = [Style {
            len: 0,
            bytes: [0; STYLE_CAP],
        }; CLASSES.len()];
        let mut i = 0;
        while i < CLASSES.len() {
            styles[i] = Style::new(paint(CLASSES[i]), variant, depth);
            i += 1;
        }
        let hit = Paint {
            attrs: BOLD,
            fg: Some(Role::HitFg),
            bg: Some(Role::HitBg),
        };
        Self {
            name: variant.name,
            depth,
            styles,
            hit: Style::new(hit, variant, depth),
            header: Style::new(fg(BOLD, Role::Magenta), variant, depth),
            line_number: Style::new(fg(0, Role::Comment), variant, depth),
        }
    }

    /// The variant `name` at `depth`. A family name is not a variant.
    pub fn variant(name: &str, depth: Depth) -> Option<&'static Self> {
        VARIANTS
            .iter()
            .position(|v| v.name == name)
            .map(|i| cached(i, depth))
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn style(&self, class: Class) -> &[u8] {
        self.styles[class as usize].bytes()
    }

    pub fn hit(&self) -> &[u8] {
        self.hit.bytes()
    }

    pub fn file_header(&self) -> &[u8] {
        self.header.bytes()
    }

    pub fn line_number(&self) -> &[u8] {
        self.line_number.bytes()
    }
}

/// Make each theme at most one time.
pub(crate) fn cached(variant: usize, depth: Depth) -> &'static Theme {
    static CACHE: [OnceLock<Theme>; VARIANTS.len() * 3] = [const { OnceLock::new() }; 24];
    CACHE[variant * 3 + depth.index()].get_or_init(|| Theme::build(&VARIANTS[variant], depth))
}

/// The variants that a theme name selects: `(dark, light)`. A variant
/// name gives the same variant two times. Return None for an unknown name.
pub(crate) fn resolve(name: &str) -> Option<(usize, usize)> {
    if let Some(i) = VARIANTS.iter().position(|v| v.name == name) {
        return Some((i, i));
    }
    let dark = VARIANTS.iter().position(|v| v.family == name && !v.light)?;
    let light = VARIANTS.iter().position(|v| v.family == name && v.light)?;
    Some((dark, light))
}

/// True if `name` is a variant or a family name.
pub fn is_theme(name: &str) -> bool {
    resolve(name).is_some()
}

/// Print one row for each variant: name, family and background.
pub fn list_themes(out: &mut impl Write) -> io::Result<()> {
    for v in &VARIANTS {
        let background = if v.light { "light" } else { "dark" };
        writeln!(out, "{}\t{}\t{background}", v.name, v.family)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_in_declaration_order() {
        for (i, class) in CLASSES.iter().enumerate() {
            assert_eq!(*class as usize, i, "{}", class.name());
        }
    }

    #[test]
    fn escape_forms_for_each_depth() {
        let variant = Variant {
            roles: Roles {
                red: hex(0xff0000),
                ..SECT_LIGHT.roles
            },
            ..SECT_LIGHT
        };
        let paint = Paint {
            attrs: BOLD | UNDERLINE,
            fg: Some(Role::Red),
            bg: Some(Role::HitFg),
        };
        let bytes = |depth| Style::new(paint, &variant, depth).bytes().to_vec();
        assert_eq!(bytes(Depth::True), b"\x1b[1;4;38;2;255;0;0;48;2;26;27;38m");
        assert_eq!(bytes(Depth::Ansi256), b"\x1b[1;4;38;5;196;48;5;234m");
        assert_eq!(bytes(Depth::Ansi16), b"\x1b[1;4;31;40m");
        let widest = Paint {
            attrs: BOLD | DIM | ITALIC | UNDERLINE,
            fg: Some(Role::HitFg),
            bg: Some(Role::HitFg),
        };
        assert_eq!(
            Style::new(widest, &SECT_DARK, Depth::True).len as usize,
            STYLE_CAP
        );
        assert_eq!(
            Style::new(attrs(ITALIC), &SECT_DARK, Depth::Ansi16).bytes(),
            b"\x1b[3m"
        );
    }

    #[test]
    fn nearest_colors() {
        assert_eq!(nearest_256(Rgb(0, 0, 0)), 16);
        assert_eq!(nearest_256(Rgb(255, 255, 255)), 231);
        assert_eq!(nearest_256(Rgb(128, 128, 128)), 244);
        assert_eq!(nearest_256(Rgb(0x87, 0x25, 0x36)), 89);
        assert_eq!(xterm_256(196), Rgb(255, 0, 0));
        assert_eq!(xterm_256(255), Rgb(238, 238, 238));
    }

    #[test]
    fn resolve_names() {
        assert_eq!(resolve("sect"), Some((0, 1)));
        assert_eq!(resolve("gruvbox"), Some((4, 5)));
        assert_eq!(resolve("solarized-light"), Some((3, 3)));
        assert_eq!(resolve("nord"), Some((6, 6)));
        assert_eq!(resolve("dracula"), Some((7, 7)));
        assert_eq!(resolve("Nord"), None);
        assert_eq!(resolve(""), None);
    }

    #[test]
    fn cache_returns_the_same_theme() {
        let a = cached(2, Depth::Ansi256);
        assert!(std::ptr::eq(a, cached(2, Depth::Ansi256)));
        assert_eq!(a.name(), "solarized-dark");
        assert_eq!(a.depth(), Depth::Ansi256);
    }
}
