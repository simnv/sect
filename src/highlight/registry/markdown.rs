use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "Markdown",
    variants: &[Variant::new("markdown", &["md"])],
    markers: &[
        Marker::new(|line| {
            let count = line.iter().take_while(|&&b| b == b'#').count();
            (1..=6).contains(&count) && matches!(line.get(count), Some(b' ' | b'\t'))
        }, 3),
        Marker::new(|line| line.starts_with(b"```") || line.starts_with(b"~~~"), 3),
        Marker::new(|line| {
            let digits = line.iter().take_while(|b| b.is_ascii_digit()).count();
            line.starts_with(b"- ") || line.starts_with(b"* ") || line.starts_with(b"+ ")
                || (1..=9).contains(&digits)
                    && line.get(digits..).is_some_and(|tail| tail.starts_with(b". ") || tail.starts_with(b") "))
        }, 2),
    ],
    make: stub,
};
