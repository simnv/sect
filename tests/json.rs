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
            Scope::Parent(1),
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
fn selects_at_the_requested_parent_depth_and_clamps_to_top() {
    let input = br#"[{"group":[{"leaf":"hit"}]},"hit"]"#;
    for (depth, first) in [
        (0, br#""leaf":"hit""#.as_slice()),
        (2, br#""group":[{"leaf":"hit"}]"#.as_slice()),
        (u32::MAX, br#"{"group":[{"leaf":"hit"}]}"#.as_slice()),
    ] {
        let result = matching(input, Scope::Parent(depth));
        assert_eq!(result.error, None);
        assert_spans(
            input,
            &result,
            &[first, br#""hit""#],
            &[br#""hit""#.as_slice(); 2],
        );
    }
}

#[test]
fn accepts_a_bom_and_replaces_lone_surrogate_escapes_for_matching() {
    let input = b"\xef\xbb\xbf {\"\\uD800\": [\"\\uDc00\", \"\\uD800\\uD834\\uDD1E\\uDC00\"]}";
    let result = checked(
        input,
        &Query {
            is_match: &|text| text == "�".as_bytes() || text == "�𝄞�".as_bytes(),
            keys: true,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error, None);
    assert_eq!(result.members, std::slice::from_ref(&(5..input.len() - 1)));
    assert_spans(
        input,
        &result,
        &[br#""\uD800": ["\uDc00", "\uD800\uD834\uDD1E\uDC00"]"#],
        &[
            br#""\uD800""#,
            br#""\uDc00""#,
            br#""\uD800\uD834\uDD1E\uDC00""#,
        ],
    );

    for input in [b"\xef\xbb\xbf\xef\xbb\xbf{}".as_slice(), b" \xef\xbb\xbf{}"] {
        let result = matching(input, Scope::Own);
        let unexpected_bom = if input[0] == b' ' { 1 } else { 3 };
        assert_eq!(result.error.unwrap().offset, unexpected_bom);
    }
}

#[test]
fn an_unterminated_container_does_not_complete_a_number_at_eof() {
    let match_all = Query {
        is_match: &|_| true,
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    for input in [b"[null,12".as_slice(), br#"[null,{"hit":12"#] {
        let result = checked(input, &match_all);
        assert_eq!(result.error.as_ref().unwrap().offset, input.len());
        assert_spans(input, &result, &[b"null"], &[b"null"]);
    }
    for input in [b"12".as_slice(), b"[12 ", b"[12?"] {
        let result = checked(input, &match_all);
        assert_eq!(result.error.is_none(), input == b"12");
        assert_spans(input, &result, &[b"12"], &[b"12"]);
    }
}

#[test]
fn keeps_closed_members_and_discards_hits_for_unclosed_selections() {
    let input = br#"{"hit":0,"hit":{"ok":"hit","open":["hit",?]}}"#;
    let offset = input.iter().position(|&b| b == b'?').unwrap();
    for scope in [Scope::Own, Scope::Parent(1), Scope::Top] {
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
        (Scope::Parent(1), 45_000 - 8, 45_006),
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
