use super::{Family, Marker, Variant, stub};

pub(super) const FAMILY: Family = Family {
    name: "IOS-like",
    variants: &[
        Variant::new("ios", &["cisco"]),
        Variant::new("iosxe", &[]),
        Variant::new("nxos", &[]),
        Variant::new("iosxr", &[]),
        Variant::new("eos", &["arista"]),
    ],
    markers: &[
        Marker::new(|line| line == b"!", 1),
        Marker::new(|line| line.starts_with(b"hostname "), 2),
        Marker::new(|line| line.starts_with(b"interface GigabitEthernet"), 3),
        Marker::new(router_prompt, 4),
        Marker::variant(|line| line.starts_with(b"feature "), 4, "nxos"),
        Marker::variant(|line| line.starts_with(b"RP/0/"), 4, "iosxr"),
        Marker::variant(|line| line.starts_with(b"! device:"), 4, "eos"),
        Marker::variant(|line| line.starts_with(b"Cisco IOS XE Software") || line.starts_with(b"! IOS XE"), 4, "iosxe"),
    ],
    make: stub,
};

fn router_prompt(line: &[u8]) -> bool {
    line.strip_prefix(b"Router").is_some_and(|tail| {
        let n = tail.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'-').count();
        tail.get(n) == Some(&b'#')
    })
}
