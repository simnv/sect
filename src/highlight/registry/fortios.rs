use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "FortiOS",
    variants: &[Variant::new("fortios", &["fortinet"])],
    markers: &[
        Marker::new(|line| line.starts_with(b"config "), 3),
        Marker::new(|line| line.starts_with(b"edit "), 2),
        Marker::new(|line| matches!(line, b"next" | b"end"), 1),
    ],
    make: stub,
};
