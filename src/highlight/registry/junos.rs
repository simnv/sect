use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "Junos",
    variants: &[Variant::new("junos", &["juniper"])],
    markers: &[
        Marker::new(|line| line.ends_with(b" {"), 2),
        Marker::new(|line| line == b"}", 1),
        Marker::new(|line| line.starts_with(b"set "), 2),
    ],
    make: stub,
};
