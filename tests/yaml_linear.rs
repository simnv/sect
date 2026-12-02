//! The YAML engine stays linear on hostile input (spec section 9.1): each
//! case measures the time at two input sizes, 4 times apart. Linear work
//! gives a ratio near 4, quadratic work near 16.

use std::time::Instant;

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::yaml;

/// The ratio of the time for `large` to the time for `small` (the fastest of
/// 3 runs each, so that a busy machine does not change the result much).
fn ratio(inputs: (&[u8], &[u8]), f: impl Fn(&[u8])) -> f64 {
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
    large.as_secs_f64() / small.as_secs_f64().max(1e-6)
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
    let r = ratio((&small, &large), |i| {
        select(i);
    });
    assert!(r < 8.0, "time ratio {r:.1} for 4 times the input");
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
    let r = ratio((&small, &large), |i| {
        select(i);
    });
    assert!(r < 8.0, "time ratio {r:.1} for 4 times the input");
}
