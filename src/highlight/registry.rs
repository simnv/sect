//! Syntax names and the rules to select a syntax.

use std::{
    io::{self, Write},
    path::Path,
};

use super::{Highlighter, Span};

pub(super) const SAMPLE_LEN: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syntax(&'static str);

impl Syntax {
    pub const TEXT: Self = Self("text");
    pub const MARKDOWN: Self = Self("markdown");

    /// Find a name or an alias. Return the canonical name.
    pub fn parse(name: &str) -> Option<Self> {
        FAMILIES
            .iter()
            .flat_map(|f| f.variants)
            .find_map(|v| (v.name == name || v.aliases.contains(&name)).then_some(Self(v.name)))
    }

    pub const fn name(self) -> &'static str {
        self.0
    }

    /// Make a scanner with no state from an earlier input.
    pub fn highlighter(self) -> Box<dyn Highlighter> {
        let family = FAMILIES
            .iter()
            .find(|f| f.variants.iter().any(|v| v.name == self.0));
        (family.expect("registered syntax").make)(self)
    }

    pub(crate) fn for_format(kind: crate::detect::Kind) -> Self {
        use crate::detect::Kind::*;
        Self(match kind {
            Json => "json",
            Jsonl => "jsonl",
            Yaml => "yaml",
            Toml => "toml",
            Xml => "xml",
        })
    }

    pub(crate) fn for_output(format: crate::cli::OutputFormat) -> Self {
        use crate::cli::OutputFormat::*;
        Self(match format {
            Json => "json",
            Yaml => "yaml",
            Toml => "toml",
        })
    }
}

/// A name and its aliases. The first variant is the family default.
pub(super) struct Variant {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
}

impl Variant {
    pub const fn new(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self { name, aliases }
    }
}

pub(super) struct Family {
    pub name: &'static str,
    pub variants: &'static [Variant],
    pub markers: &'static [Marker],
    pub make: fn(Syntax) -> Box<dyn Highlighter>,
}

/// The score of a marker on one line. The line has no outer ASCII white space.
/// Each marker contributes at most twice. A marker can also score a variant.
pub(super) struct Marker {
    test: fn(&[u8]) -> bool,
    weight: u8,
    variant: Option<&'static str>,
}

impl Marker {
    pub const fn new(test: fn(&[u8]) -> bool, weight: u8) -> Self {
        Self {
            test,
            weight,
            variant: None,
        }
    }

    pub const fn variant(test: fn(&[u8]) -> bool, weight: u8, name: &'static str) -> Self {
        Self {
            test,
            weight,
            variant: Some(name),
        }
    }
}

struct Stub;

impl Highlighter for Stub {
    fn line(&mut self, _: &[u8], _: &mut Vec<Span>) {}
    fn skip(&mut self, _: &[u8]) {}
}

fn stub(_: Syntax) -> Box<dyn Highlighter> {
    Box::new(Stub)
}

macro_rules! registry {
    ($($family:ident),+ $(,)?) => {
        $(mod $family;)+
        const FAMILIES: &[&Family] = &[$(&$family::FAMILY),+];
    };
}

registry! {
    ios,
    vrp,
    junos,
    routeros,
    fortios,
    sros,
    markdown,
    text,
    structured,
}

/// Print one row for each canonical syntax name.
pub fn list_syntaxes(out: &mut impl Write) -> io::Result<()> {
    for f in FAMILIES {
        for v in f.variants {
            write!(out, "{}\t{}", v.name, f.name)?;
            if !v.aliases.is_empty() {
                write!(out, "\t{}", v.aliases.join(", "))?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

pub(super) fn by_extension(path: &Path) -> Option<Syntax> {
    let ext = path.extension()?.to_str()?;
    (ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
        .then_some(Syntax::MARKDOWN)
}

/// Choose a syntax from the path and the bytes that the caller has read.
/// The caller handles an explicit syntax or a structured format first.
pub fn detect(path: Option<&Path>, bytes: &[u8]) -> Syntax {
    path.and_then(by_extension).unwrap_or_else(|| score(bytes))
}

/// Require at least two non-blank lines and four points.
/// A tie between families gives plain text.
pub(super) fn score(bytes: &[u8]) -> Syntax {
    let truncated = bytes.len() >= SAMPLE_LEN;
    let bytes = &bytes[..bytes.len().min(SAMPLE_LEN)];
    let lines = || {
        bytes
            .split_inclusive(|&b| b == b'\n')
            .filter(|line| !truncated || line.ends_with(b"\n"))
            .map(<[u8]>::trim_ascii)
            .filter(|line| !line.is_empty())
    };
    if lines().nth(1).is_none() {
        return Syntax::TEXT;
    }
    let mut best = 0;
    let mut winner = Syntax::TEXT;
    let mut counts = Vec::new();
    let mut variants = Vec::new();
    for family in FAMILIES.iter().filter(|f| !f.markers.is_empty()) {
        counts.clear();
        counts.resize(family.markers.len(), 0u8);
        for line in lines() {
            for (count, marker) in counts.iter_mut().zip(family.markers) {
                if *count < 2 && (marker.test)(line) {
                    *count += 1;
                }
            }
        }
        let total: u16 = counts
            .iter()
            .zip(family.markers)
            .map(|(&n, m)| u16::from(n) * u16::from(m.weight))
            .sum();
        if total < 4 || total < best {
            continue;
        }
        if total == best {
            winner = Syntax::TEXT;
            continue;
        }
        best = total;
        variants.clear();
        variants.resize(family.variants.len(), 0u16);
        for (&n, m) in counts.iter().zip(family.markers) {
            if let Some(name) = m.variant {
                let i = family
                    .variants
                    .iter()
                    .position(|v| v.name == name)
                    .expect("registered variant marker");
                variants[i] += u16::from(n) * u16::from(m.weight);
            }
        }
        let high = *variants.iter().max().expect("a family has a default");
        let mut tied = variants.iter().enumerate().filter(|&(_, &n)| n == high);
        let selected = tied.next().map(|(i, _)| i).unwrap_or_default();
        let i = if high == 0 || tied.next().is_some() {
            0
        } else {
            selected
        };
        winner = Syntax(family.variants[i].name);
    }
    winner
}
