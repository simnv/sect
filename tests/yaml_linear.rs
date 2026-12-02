//! The YAML engine stays linear on hostile input (spec section 9.1): each
//! case measures the time at two input sizes, 4 times apart. Linear work
//! gives a ratio near 4, quadratic work near 16.

use std::time::Instant;

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::yaml;

/// Use the fastest of three runs. Allow extra time for the CI runner.
fn assert_scales(inputs: (&[u8], &[u8]), f: impl Fn(&[u8])) {
    let time = |input: &[u8]| {
        (0..3)
            .map(|_| {
                let start = Instant::now();
                f(input);
                start.elapsed()
            })
            .min()
            .expect("3 runs")
    };
    let (small, large) = (time(inputs.0), time(inputs.1));
    assert!(
        large < small * 12 + std::time::Duration::from_millis(250),
        "4 times the input: {small:?} to {large:?}"
    );
}

fn select(input: &[u8]) -> Selection {
    let is_match = |b: &[u8]| b == b"a";
    let query = Query {
        is_match: &is_match,
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    yaml::select(input, &query)
}

/// Neon H-2: nested flow mapping keys. Each key is found after its whole
/// content is queued; the Key token goes in the middle of the queue.
#[test]
fn nested_flow_keys_are_linear() {
    let input = |n: usize| {
        let mut s = "{".repeat(n + 1);
        s.push('a');
        s.push_str(&"}:1".repeat(n));
        s.push_str("}\n");
        s.into_bytes()
    };
    let (small, large) = (input(4000), input(16000));
    // The result is correct: the scalar `a` is selected.
    let sel = select(&large);
    assert_eq!(sel.error, None);
    assert!(!sel.hits.is_empty());
    assert_scales((&small, &large), |i| {
        select(i);
    });
}

/// Astra L2: many `%TAG` handles in one document, and a tag for each.
#[test]
fn many_tag_handles_are_linear() {
    let input = |n: usize| {
        let mut s = String::new();
        for i in 0..n {
            s.push_str(&format!("%TAG !h{i}! tag:example.com,2026:{i}:\n"));
        }
        s.push_str("---\n");
        for i in 0..n {
            s.push_str(&format!("- !h{i}!x a\n"));
        }
        s.into_bytes()
    };
    let (small, large) = (input(5000), input(20000));
    let sel = select(&large);
    assert_eq!(sel.error, None);
    assert_eq!(sel.hits.len(), 20000);
    assert_scales((&small, &large), |i| {
        select(i);
    });
}
