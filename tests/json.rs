use sect_cli::format::{Query, Scope, Selection};
use sect_cli::json::select;

fn checked(input: &[u8], query: &Query<'_>) -> Selection {
    let result = select(input, query);
    assert_eq!(result.check(input.len()), Ok(()), "input: {input:?}");
    result
}

fn matching(input: &[u8], scope: Scope) -> Selection {
    checked(
        input,
        &Query {
            is_match: &|text| text == b"hit",
            keys: true,
            values: true,
            scope,
        },
    )
}

fn assert_spans(input: &[u8], result: &Selection, members: &[&[u8]], hits: &[&[u8]]) {
    assert_eq!(
        result
            .members
            .iter()
            .map(|r| &input[r.clone()])
            .collect::<Vec<_>>(),
        members,
    );
    assert_eq!(
        result
            .hits
            .iter()
            .map(|r| &input[r.clone()])
            .collect::<Vec<_>>(),
        hits,
    );
}

#[test]
fn selects_source_spans_and_keeps_nested_hits() {
    let input = br#"{
  "h\u0069t"  : {"nested": ["hit"]},
  "other": "h\u0069t",
  "hit": "hit",
  "hit": []
}"#;
    let result = matching(input, Scope::Own);
    assert_eq!(result.error, None);
    assert_spans(
        input,
        &result,
        &[
            br#""h\u0069t"  : {"nested": ["hit"]}"#,
            br#""other": "h\u0069t""#,
            br#""hit": "hit""#,
            br#""hit": []"#,
        ],
        &[
            br#""h\u0069t""#,
            br#""hit""#,
            br#""h\u0069t""#,
            br#""hit""#,
            br#""hit""#,
            br#""hit""#,
        ],
    );
}

#[test]
fn chooses_parent_and_top_members_with_root_fallback() {
    let input = br#"[{"group":[{"leaf":"hit"},"hit"]},"hit"]"#;
    for (scope, first) in [
        (
            Scope::Parent,
            br#""group":[{"leaf":"hit"},"hit"]"#.as_slice(),
        ),
        (
            Scope::Top,
            br#"{"group":[{"leaf":"hit"},"hit"]}"#.as_slice(),
        ),
    ] {
        let result = matching(input, scope);
        assert_eq!(result.error, None);
        assert_spans(
            input,
            &result,
            &[first, br#""hit""#],
            &[br#""hit""#.as_slice(); 3],
        );

        let input = b" \t\"hit\"\r\n";
        let result = matching(input, scope);
        assert_eq!(result.error, None);
        assert_spans(input, &result, &[br#""hit""#], &[br#""hit""#]);
    }
}

#[test]
fn keeps_closed_members_and_discards_hits_for_unclosed_selections() {
    let input = br#"{"hit":0,"hit":{"ok":"hit","open":["hit",?]}}"#;
    let offset = input.iter().position(|&b| b == b'?').unwrap();
    for scope in [Scope::Own, Scope::Parent, Scope::Top] {
        let result = matching(input, scope);
        assert_eq!(
            result.error.as_ref().map(|error| error.offset),
            Some(offset)
        );
        if scope == Scope::Own {
            assert_spans(
                input,
                &result,
                &[br#""hit":0"#, br#""ok":"hit""#, br#""hit""#],
                &[br#""hit""#.as_slice(); 3],
            );
        } else {
            assert_spans(input, &result, &[br#""hit":0"#], &[br#""hit""#]);
        }
    }
}

#[test]
fn handles_ten_thousand_mixed_container_levels() {
    let mut input = Vec::new();
    for _ in 0..5_000 {
        input.extend_from_slice(br#"[{"node":"#);
    }
    input.extend_from_slice(br#""hit""#);
    for _ in 0..5_000 {
        input.extend_from_slice(b"}]");
    }
    for (scope, start, end) in [
        (Scope::Own, 45_000 - 7, 45_005),
        (Scope::Parent, 45_000 - 8, 45_006),
        (Scope::Top, 1, input.len() - 1),
    ] {
        let result = matching(&input, scope);
        assert_eq!(result.error, None);
        assert_eq!(
            result.members.as_slice(),
            std::slice::from_ref(&(start..end))
        );
        assert_eq!(
            result.hits.as_slice(),
            std::slice::from_ref(&(45_000..45_005))
        );
    }
    input.pop();
    let result = matching(&input, Scope::Top);
    assert_eq!(result.error.unwrap().offset, input.len());
    assert_eq!(
        result.members.as_slice(),
        std::slice::from_ref(&(1..input.len()))
    );
}

fn random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state as usize
}

fn document(state: &mut u64, depth: usize, input: &mut Vec<u8>) {
    let form = random(state) % if depth == 0 { 4 } else { 6 };
    match form {
        0 => input.extend_from_slice(br#""h\u0069t""#),
        1 => input.extend_from_slice("\"café\"".as_bytes()),
        2 => input.extend_from_slice(b"-7.92e+2"),
        3 => input.extend_from_slice(b"null"),
        _ => {
            let object = form == 4;
            input.push(if object { b'{' } else { b'[' });
            for index in 0..random(state) % 4 {
                if index > 0 {
                    input.extend_from_slice(b",\n");
                }
                if object {
                    let key = if random(state).is_multiple_of(2) {
                        br#""hit"  : "#.as_slice()
                    } else {
                        br#""a\"b":"#.as_slice()
                    };
                    input.extend_from_slice(key);
                }
                document(state, depth - 1, input);
            }
            input.push(if object { b'}' } else { b']' });
        }
    }
}

#[test]
fn generated_documents_and_damage_preserve_invariants() {
    let mut state = 0x9e3779b97f4a7c15;
    for _ in 0..1_000 {
        let mut valid = Vec::new();
        document(&mut state, 5, &mut valid);
        let truncated = &valid[..random(&mut state) % valid.len()];
        let mut flipped = valid.clone();
        let index = random(&mut state) % flipped.len();
        flipped[index] ^= 1 << (random(&mut state) % 8);
        for scope in [Scope::Own, Scope::Parent, Scope::Top] {
            assert_eq!(matching(&valid, scope).error, None, "{valid:?}");
            matching(truncated, scope);
            matching(&flipped, scope);
        }
    }
}

#[test]
#[ignore = "manual throughput check: cargo test --release --test json select_throughput -- --ignored --nocapture"]
fn select_throughput() {
    use sect_cli::matcher::{MatchOptions, Matcher};
    use std::{hint::black_box, time::Instant};

    const ROW: &[u8] = br#"{"id":7182323,"name":"Springfield","active":true,"metrics":[1.25,8,null],"note":"waiting\nready"}"#;
    const HIT_ROW: &[u8] = br#"{"id":7182323,"name":"Springfield","active":true,"metrics":[1.25,8,null],"note":"waiting\nneedle"}"#;
    const ROWS: usize = 2_250_000;
    const EVERY: usize = 10_000;

    let mut input = Vec::with_capacity(2 + ROWS * (ROW.len() + 1));
    input.push(b'[');
    for row in 0..ROWS {
        if row != 0 {
            input.push(b',');
        }
        input.extend_from_slice(if row.is_multiple_of(EVERY) {
            HIT_ROW
        } else {
            ROW
        });
    }
    input.push(b']');

    let matcher = Matcher::new(&["needle".into()], MatchOptions::default()).unwrap();
    let query = Query {
        is_match: &|text| matcher.is_match(text),
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    let mut elapsed = [0.0; 5];
    for seconds in &mut elapsed {
        let start = Instant::now();
        let result = black_box(select(black_box(&input), black_box(&query)));
        *seconds = start.elapsed().as_secs_f64();
        assert_eq!(result.error, None);
        assert_eq!(result.check(input.len()), Ok(()));
        assert_eq!(result.members.len(), ROWS / EVERY);
        assert_eq!(result.hits.len(), ROWS / EVERY);
    }
    elapsed.sort_by(f64::total_cmp);
    let mb = input.len() as f64 / 1_000_000.0;
    eprintln!(
        "{} bytes, {} hits, median {:.3} s ({:.1} MB/s), samples {elapsed:.3?} s",
        input.len(),
        ROWS / EVERY,
        elapsed[2],
        mb / elapsed[2],
    );
}
