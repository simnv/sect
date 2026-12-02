use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "VRP-like",
    variants: &[Variant::new("vrp", &["huawei"]), Variant::new("comware", &["h3c"])],
    markers: &[
        Marker::new(|line| line == b"#", 1),
        Marker::new(|line| line.starts_with(b"sysname "), 3),
        Marker::new(|line| line.starts_with(b"undo "), 2),
        Marker::variant(|line| line.starts_with(b"Comware Software") || line.starts_with(b"version 7.1.") || line.starts_with(b"version 5.20"), 4, "comware"),
    ],
    make: stub,
};
