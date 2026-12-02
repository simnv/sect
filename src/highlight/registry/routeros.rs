use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "RouterOS",
    variants: &[Variant::new("routeros", &["mikrotik"])],
    markers: &[
        Marker::new(|line| line.starts_with(b"/ip ") || line.starts_with(b"/interface ") || line.starts_with(b"/system "), 4),
        Marker::new(|line| line.starts_with(b"# RouterOS") || line.windows(11).any(|p| p == b"by RouterOS") && line.starts_with(b"# "), 4),
    ],
    make: stub,
};
