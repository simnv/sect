use std::{hint::black_box, time::Instant};

use sect_cli::format::{Query, Scope};
use sect_cli::json::select;
use sect_cli::matcher::{MatchOptions, Matcher};

#[test]
#[ignore = "manual throughput check: cargo test --release --test json_perf -- --ignored --nocapture"]
fn select_throughput() {
    const ROW: &[u8] = br#"{"id":7182323,"name":"Springfield","active":true,"metrics":[1.25,8,null],"note":"waiting\nready"}"#;
    const HIT_ROW: &[u8] = br#"{"id":7182323,"name":"Springfield","active":true,"metrics":[1.25,8,null],"note":"waiting\nneedle"}"#;
    const ROWS: usize = 2_250_000;

    let matcher = Matcher::new(&["needle".into()], MatchOptions::default()).unwrap();
    let query = Query {
        is_match: &|text| matcher.is_match(text),
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    for (name, every) in [("sparse", 10_000), ("dense", 1)] {
        let hits = ROWS / every;
        let mut input =
            Vec::with_capacity(1 + ROWS * (ROW.len() + 1) + hits * (HIT_ROW.len() - ROW.len()));
        input.push(b'[');
        for row in 0..ROWS {
            if row != 0 {
                input.push(b',');
            }
            input.extend_from_slice(if row.is_multiple_of(every) {
                HIT_ROW
            } else {
                ROW
            });
        }
        input.push(b']');

        let mut elapsed = [0.0; 5];
        for seconds in &mut elapsed {
            let start = Instant::now();
            let result = black_box(select(black_box(&input), black_box(&query)));
            *seconds = start.elapsed().as_secs_f64();
            assert_eq!(result.error, None);
            assert_eq!(result.members.len(), hits);
            assert_eq!(result.hits.len(), hits);
            // Check every hit in linear time, including on the dense fixture.
            let mut end = 0;
            for (member, hit) in result.members.iter().zip(&result.hits) {
                assert!(member.start >= end);
                assert_eq!(&input[member.clone()], br#""note":"waiting\nneedle""#);
                assert_eq!(&input[hit.clone()], br#""waiting\nneedle""#);
                assert_eq!(hit.start, member.start + b"\"note\":".len());
                assert_eq!(hit.end, member.end);
                end = member.end;
            }
        }
        elapsed.sort_by(f64::total_cmp);
        let mb = input.len() as f64 / 1_000_000.0;
        eprintln!(
            "{name}: {} bytes, {hits} hits, median {:.3} s ({:.1} MB/s), samples {elapsed:.3?} s",
            input.len(),
            elapsed[2],
            mb / elapsed[2],
        );
    }
}
