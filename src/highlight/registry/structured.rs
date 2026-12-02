use super::{Family, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "Structured",
    variants: &[
        Variant::new("json", &[]), Variant::new("jsonl", &[]), Variant::new("yaml", &[]),
        Variant::new("toml", &[]), Variant::new("xml", &[]),
    ],
    markers: &[],
    make: stub,
};
