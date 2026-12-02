use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "SR OS",
    variants: &[Variant::new("sros", &["nokia"])],
    markers: &[
        Marker::new(|line| line == b"configure" || line.starts_with(b"configure "), 3),
        Marker::new(|line| line == b"exit all", 3),
    ],
    make: stub,
};
