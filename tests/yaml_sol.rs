//! Tests of the Sol candidate of issue 06 (`i06-yaml-sol`, 0611448), taken
//! for the selected engine. Changes for the decided rules (spec section 7):
//! a member with leading comments starts at the `#`; this engine has no flow
//! depth limit. The throughput test is not taken (`examples/yaml_bench.rs`).

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::yaml::select;

fn checked(input: &[u8], query: &Query<'_>) -> Selection {
    let result = select(input, query);
    result.check(input.len()).unwrap_or_else(|error| {
        panic!(
            "{error} on {:?}: {result:?}",
            String::from_utf8_lossy(input)
        )
    });
    result
}

fn expect(input: &str, pattern: &str, mode: (bool, bool, Scope), members: &[&str], hits: &[&str]) {
    let result = checked(
        input.as_bytes(),
        &Query {
            is_match: &|text| text == pattern.as_bytes(),
            keys: mode.0,
            values: mode.1,
            scope: mode.2,
        },
    );
    assert_eq!(result.error, None, "{input:?}");
    let parts = |ranges: Vec<std::ops::Range<usize>>| {
        ranges
            .into_iter()
            .map(|range| &input[range])
            .collect::<Vec<_>>()
    };
    assert_eq!(parts(result.members), members);
    assert_eq!(parts(result.hits), hits);
}

const OWN: (bool, bool, Scope) = (true, true, Scope::Own);
const PARENT: (bool, bool, Scope) = (true, true, Scope::Parent(1));
const TOP: (bool, bool, Scope) = (true, true, Scope::Top);

#[test]
fn kubernetes_scopes_and_comment_ownership() {
    let input = concat!(
        "kind: Deployment\n",
        "# pod labels\n",
        "# copied from the chart\n",
        "metadata:\n",
        "  name: api\n",
        "  labels:\n",
        "    # used by the service\n",
        "    app: api # inline\n",
        "    # inside labels\n",
        "  # inside metadata\n",
        "\n",
        "# for rolling deploys\n",
        "spec: {replicas: 2}\n",
    );
    expect(
        input,
        "app",
        OWN,
        &["# used by the service\n    app: api"],
        &["app"],
    );
    expect(
        input,
        "app",
        PARENT,
        &["labels:\n    # used by the service\n    app: api # inline\n    # inside labels"],
        &["app"],
    );
    expect(
        input,
        "app",
        TOP,
        &[
            "# pod labels\n# copied from the chart\nmetadata:\n  name: api\n  labels:\n    # used by the service\n    app: api # inline\n    # inside labels\n  # inside metadata",
        ],
        &["app"],
    );
    expect(
        input,
        "spec",
        OWN,
        &["# for rolling deploys\nspec: {replicas: 2}"],
        &["spec"],
    );
}

#[test]
fn ansible_sequence_items_use_the_dash() {
    let input = "- hosts: all\n  tasks:\n    - name: restart\n      service: nginx\n- hosts: web\n";
    expect(input, "restart", OWN, &["name: restart"], &["restart"]);
    expect(
        input,
        "restart",
        PARENT,
        &["- name: restart\n      service: nginx"],
        &["restart"],
    );
    expect(
        input,
        "restart",
        TOP,
        &["- hosts: all\n  tasks:\n    - name: restart\n      service: nginx"],
        &["restart"],
    );
    let input = "tasks:\n- - restart\n  - stop\n- # empty\n-\n  restart\n";
    expect(
        input,
        "restart",
        OWN,
        &["- restart", "-\n  restart"],
        &["restart", "restart"],
    );
    expect(
        input,
        "restart",
        PARENT,
        &[input.trim_end()],
        &["restart", "restart"],
    );
}

#[test]
fn parent_counts_member_levels_and_stops_at_the_outermost_member() {
    let input = "services:\n- env:\n    name: api\n- name: web\nother: done\n";
    expect(input, "api", PARENT, &["env:\n    name: api"], &["api"]);
    expect(
        input,
        "api",
        (true, true, Scope::Parent(2)),
        &["- env:\n    name: api"],
        &["api"],
    );
    let beyond_depth = (true, true, Scope::Parent(u32::MAX));
    expect(
        input,
        "api",
        beyond_depth,
        &["services:\n- env:\n    name: api\n- name: web"],
        &["api"],
    );
    expect("'api'\n", "api", beyond_depth, &["'api'"], &["'api'"]);
}

#[test]
fn compose_flow_delimiters_and_scope() {
    let input = "services: {proxy: {ports: [80, '443',],}, worker: {image: example}} # comment\n";
    expect(input, "443", OWN, &["'443'"], &["'443'"]);
    expect(input, "443", PARENT, &["ports: [80, '443',]"], &["'443'"]);
    expect(
        input,
        "443",
        TOP,
        &[input.split_once(" #").unwrap().0],
        &["'443'"],
    );
    expect(
        input,
        "proxy",
        OWN,
        &["proxy: {ports: [80, '443',],}"],
        &["proxy"],
    );
    expect(
        "{labels: [app: api, ? other : x]}",
        "api",
        PARENT,
        &["app: api"],
        &["api"],
    );
    expect(
        "{labels: [app: api, ? other : x]}",
        "other",
        OWN,
        &["? other : x"],
        &["other"],
    );
    expect(
        "flow: { # header\n  a: [ 1 , 2 ], # note\n}\n",
        "a",
        OWN,
        &["a: [ 1 , 2 ]"],
        &["a"],
    );
    expect(
        "flow: { # header\n  a: [ 1 , 2 ], # note\n}\n",
        "flow",
        OWN,
        &["flow: { # header\n  a: [ 1 , 2 ], # note\n}"],
        &["flow"],
    );
}

#[test]
fn home_assistant_tags_aliases_and_merge_keys() {
    let input = concat!(
        "defaults: &模板 {mode: single}\n",
        "automation:\n",
        "- alias: !secret 'door_name'\n",
        "  <<: *模板\n",
        "  action: &step !include actions.yaml\n",
    );
    expect(input, "*模板", OWN, &["<<: *模板"], &["*模板"]);
    expect(input, "<<", OWN, &["<<: *模板"], &["<<"]);
    expect(
        input,
        "door_name",
        OWN,
        &["alias: !secret 'door_name'"],
        &["'door_name'"],
    );
    expect(
        input,
        "actions.yaml",
        OWN,
        &["action: &step !include actions.yaml"],
        &["actions.yaml"],
    );
    expect(input, "single", OWN, &["mode: single"], &["single"]);
    expect(
        "!local &id 'tagged key': !!str value\n",
        "tagged key",
        OWN,
        &["!local &id 'tagged key': !!str value"],
        &["'tagged key'"],
    );
}

#[test]
fn block_scalars_match_decoded_content_and_end_on_last_content_line() {
    let input = concat!(
        "literal: |+ # header\r\n",
        "  # literal data\r\n",
        "  中文  \r\n",
        "\r\n",
        "folded: >-\r\n",
        "  some\r\n",
        "  words\r\n",
        "empty: |-  # trailing\r\n",
    );
    let literal = "|+ # header\r\n  # literal data\r\n  中文  ";
    expect(
        input,
        "# literal data\n中文  \n\n",
        OWN,
        &["literal: |+ # header\r\n  # literal data\r\n  中文  "],
        &[literal],
    );
    expect(
        input,
        "some words",
        OWN,
        &["folded: >-\r\n  some\r\n  words"],
        &[">-\r\n  some\r\n  words"],
    );
    expect(input, "", OWN, &["empty: |-"], &["|-"]);
}

#[test]
fn utf8_bom_crlf_and_multiple_documents() {
    let input = "\u{feff}# наставление\r\n'clé': \"\\u00e9\"\r\n...\r\n\u{feff}---\r\n- é\r\n--- \"\\u00e9\"";
    expect(
        input,
        "é",
        OWN,
        &["# наставление\r\n'clé': \"\\u00e9\"", "- é", "\"\\u00e9\""],
        &["\"\\u00e9\"", "é", "\"\\u00e9\""],
    );
    expect(
        input,
        "clé",
        (true, false, Scope::Own),
        &["# наставление\r\n'clé': \"\\u00e9\""],
        &["'clé'"],
    );
    expect(
        "a: 'one ''two'''\nz: 0x10\nn: ~\nb: FALSE\n",
        "one 'two'",
        OWN,
        &["a: 'one ''two'''"],
        &["'one ''two'''"],
    );
    expect(
        "a: 0x10\nn: ~\nb: FALSE\n",
        "0x10",
        OWN,
        &["a: 0x10"],
        &["0x10"],
    );
    expect("%reserved 雪\n---\nx: é\n", "é", OWN, &["x: é"], &["é"]);
}

#[test]
fn quotes_exclude_trailing_spaces_and_comments() {
    let input = "a: 'one ''two'''   # 'comment'\n\"b\"   : \"x\\\"y\"  # \"comment\"\n";
    expect(
        input,
        "one 'two'",
        OWN,
        &["a: 'one ''two'''"],
        &["'one ''two'''"],
    );
    expect(
        input,
        "x\"y",
        OWN,
        &["\"b\"   : \"x\\\"y\""],
        &["\"x\\\"y\""],
    );
    expect(input, "b", OWN, &["\"b\"   : \"x\\\"y\""], &["\"b\""]);
}

#[test]
fn explicit_and_implicit_empty_nodes() {
    expect(
        "a: # trailing\nb: ''\nc: !!str\n",
        "",
        OWN,
        &["a:", "b: ''", "c: !!str"],
        &["", "''", ""],
    );
    expect(
        "-  # trailing\n- ''\n",
        "",
        OWN,
        &["-", "- ''"],
        &["", "''"],
    );
    expect(
        "{: null, empty, missing: , trailing: }",
        "",
        OWN,
        &[": null", "empty", "missing:", "trailing:"],
        &["", "", "", ""],
    );
    expect("---\n---\n", "", OWN, &[], &[]);
    let input = "? [1, path]\n: /mnt\n? bare\nnormal: x\n";
    expect(input, "path", OWN, &["path"], &["path"]);
    expect(input, "path", PARENT, &["? [1, path]\n: /mnt"], &["path"]);
    expect(input, "bare", OWN, &["? bare"], &["bare"]);
}

#[test]
fn overlaps_keep_all_hits_and_key_value_modes() {
    let input = "hit:\n  hit: hit\n  next: hit\nother: done\n";
    expect(
        input,
        "hit",
        OWN,
        &["hit:\n  hit: hit\n  next: hit"],
        &["hit", "hit", "hit", "hit"],
    );
    expect(
        input,
        "hit",
        (false, true, Scope::Own),
        &["hit: hit", "next: hit"],
        &["hit", "hit"],
    );
    expect(
        input,
        "hit",
        (true, false, Scope::Own),
        &["hit:\n  hit: hit\n  next: hit"],
        &["hit", "hit"],
    );
}

#[test]
fn syntax_errors_preserve_completed_members() {
    let input = "é: yes\r\nouter: {ready: yes, bad: *missing}\r\n";
    let run = |scope| {
        checked(
            input.as_bytes(),
            &Query {
                is_match: &|text| text == b"yes",
                keys: false,
                values: true,
                scope,
            },
        )
    };
    let own = run(Scope::Own);
    assert_eq!(own.error.unwrap().offset, input.find("*missing").unwrap());
    assert_eq!(
        own.members
            .into_iter()
            .map(|range| &input[range])
            .collect::<Vec<_>>(),
        ["é: yes", "ready: yes"]
    );
    let parent = run(Scope::Parent(1));
    assert_eq!(parent.members.len(), 1);
    assert_eq!(&input[parent.members[0].clone()], "é: yes");
    assert_eq!(parent.hits.len(), 1);
    let input = b"good: yes\nbad: \xff";
    let result = checked(
        input,
        &Query {
            is_match: &|text| text == b"yes",
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error.unwrap().offset, input.len() - 1);
    assert_eq!(result.members.len(), 1);
    assert_eq!(&input[result.members[0].clone()], b"good: yes");
}

#[test]
fn anchors_are_document_local() {
    let input = "a: &local present\n---\nb: *local\n";
    let result = checked(
        input.as_bytes(),
        &Query {
            is_match: &|_| true,
            keys: true,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error.unwrap().offset, input.find("*local").unwrap());
    assert_eq!(result.members.len(), 1);
    expect(
        "a: &local 雪\r\n... # end\r\n%TAG !local! tag:example.com,2000:\r\n---\r\n雪: !local!test &local 雪\r\nvalue: *local\r\n",
        "*local",
        OWN,
        &["value: *local"],
        &["*local"],
    );
}

#[test]
fn scanner_lookahead_recovery_retains_complete_flow_members() {
    let input = "{ok: yes, bad: [yes, @]}";
    let result = checked(
        input.as_bytes(),
        &Query {
            is_match: &|text| text == b"yes",
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error.unwrap().offset, input.find('@').unwrap());
    assert_eq!(
        result
            .members
            .into_iter()
            .map(|range| &input[range])
            .collect::<Vec<_>>(),
        ["ok: yes", "yes"]
    );
    assert_eq!(result.hits.len(), 2);

    let input = b"good: yes\nbad: yes\xff";
    let result = checked(
        input,
        &Query {
            is_match: &|text| text == b"yes",
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(result.error.unwrap().offset, input.len() - 1);
    assert_eq!(result.members.len(), 1);
    assert_eq!(&input[result.members[0].clone()], b"good: yes");
}

#[test]
fn handles_ten_thousand_levels() {
    let query = Query {
        is_match: &|text| text == b"deep",
        keys: false,
        values: true,
        scope: Scope::Top,
    };
    let block = format!("{}deep\n{}", "- ".repeat(10_000), "\r\n".repeat(10_000));
    let result = checked(block.as_bytes(), &query);
    assert_eq!(result.error, None);
    assert_eq!(result.members.len(), 1);
    assert_eq!(&block[result.members[0].clone()], block.trim_end());
    let flow = format!("{}deep{}", "[".repeat(10_000), "]".repeat(10_000));
    let result = checked(flow.as_bytes(), &query);
    assert_eq!(result.error, None);
    assert_eq!(result.members, vec![1..flow.len() - 1]);
}

#[test]
fn random_documents_and_damage_preserve_invariants() {
    fn random(seed: &mut u64, limit: usize) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed as usize) % limit
    }

    fn value(seed: &mut u64, out: &mut String, depth: usize) {
        let scalars = ["雪", "23", "false", "'it''s'", "\"${雪}\\n\"", "null", "''"];
        match random(seed, if depth == 0 { 2 } else { 6 }) {
            form @ (2..=5) => {
                let map = form < 4;
                let (open, close) = if map { ('{', '}') } else { ('[', ']') };
                out.push(open);
                for i in 0..random(seed, 5) {
                    if i != 0 {
                        out.push_str(", ");
                    }
                    if map {
                        out.push_str(["a: ", "'雪': ", "empty: ", "? [x] : "][i]);
                    }
                    value(seed, out, depth - 1);
                }
                out.push(close);
            }
            _ => out.push_str(scalars[random(seed, scalars.len())]),
        }
    }

    let mut seed = 0x3271_a630_292f_2a7b;
    for _ in 0..1200 {
        let key = ["a", "'☕'", "雪"][random(&mut seed, 3)];
        let mut input = format!("---\r\n# ☁\r\n{key}:\r\n");
        for _ in 0..1 + random(&mut seed, 6) {
            input.push_str("  - ");
            value(&mut seed, &mut input, 4);
            input.push_str(" # note\r\n");
        }
        let query = Query {
            is_match: &|value| value.len() % 3 != 1,
            keys: true,
            values: true,
            scope: [Scope::Own, Scope::Parent(1), Scope::Parent(2), Scope::Top]
                [random(&mut seed, 4)],
        };
        assert_eq!(checked(input.as_bytes(), &query).error, None, "{input}");

        let mut damage = input.into_bytes();
        let end = random(&mut seed, damage.len() + 1);
        checked(&damage[..end], &query);
        let position = random(&mut seed, damage.len());
        damage[position] ^= 1 << random(&mut seed, 8);
        checked(&damage, &query);
    }

    let query = Query {
        is_match: &|_| true,
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    let alphabet = b"abc-:?!&*|>'\"{}[]%,#0123\t\r\n     ";
    for _ in 0..8192 {
        let input = (0..random(&mut seed, 80))
            .map(|_| alphabet[random(&mut seed, alphabet.len())])
            .collect::<Vec<_>>();
        checked(&input, &query);
    }
}
