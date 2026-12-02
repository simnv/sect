//! Tests of the Neon candidate of issue 06 (`i06-yaml-neon`, 3994188),
//! taken for the selected engine. Changes for the decided rules (spec
//! section 7): scalars in a complex key are items of their own collection;
//! this engine has no flow depth limit, so 10 000 flow levels give a result.
//! The throughput test is not taken (`examples/yaml_bench.rs`).

use std::ops::Range;

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::matcher::{MatchOptions, Matcher};
use sect_cli::yaml;

fn run_regex(input: &[u8], pattern: &str, keys: bool, values: bool, scope: Scope) -> Selection {
    let matcher = Matcher::new(&[pattern.to_string()], MatchOptions::default()).unwrap();
    let is_match = |bytes: &[u8]| matcher.is_match(bytes);
    let query = Query {
        is_match: &is_match,
        keys,
        values,
        scope,
    };
    let sel = yaml::select(input, &query);
    assert_eq!(
        sel.check(input.len()),
        Ok(()),
        "Selection::check failed on pattern {pattern:?}: {sel:?}"
    );
    sel
}

fn slices<'a>(input: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
    ranges.iter().map(|r| &input[r.clone()]).collect()
}

// ============================================================================
// Real-world corpora
// ============================================================================

#[test]
fn kubernetes_multi_document_manifest() {
    let k8s = "\
# Cluster configuration
apiVersion: v1
kind: ConfigMap
metadata:
  name: app-config
  namespace: prod
data:
  config.toml: |
    [server]
    port = 8080

---
# Main application deployment
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web-frontend
  labels:
    app: web
spec:
  replicas: 3
  template:
    spec:
      containers:
        # Primary HTTP container
        - name: nginx
          image: nginx:1.27
          ports:
            - containerPort: 80
        - name: sidecar
          image: envoyproxy/envoy:v1.31
          ports:
            - containerPort: 9901
...
---
apiVersion: v1
kind: Service
metadata:
  name: web-svc
spec:
  ports:
    - port: 80
      targetPort: 80
";

    // Own match inside a sequence of mappings.
    let s = run_regex(k8s.as_bytes(), "nginx:1\\.27", false, true, Scope::Own);
    assert!(s.error.is_none());
    assert_eq!(slices(k8s, &s.members), vec!["image: nginx:1.27"]);
    assert_eq!(slices(k8s, &s.hits), vec!["nginx:1.27"]);

    // Parent(1) selects the container sequence item with its leading comment and `- `.
    let p = run_regex(
        k8s.as_bytes(),
        "nginx:1\\.27",
        false,
        true,
        Scope::Parent(1),
    );
    assert_eq!(
        slices(k8s, &p.members),
        vec![
            "# Primary HTTP container\n        - name: nginx\n          image: nginx:1.27\n          ports:\n            - containerPort: 80"
        ]
    );

    // Parent(2) selects `containers:` containing both container items.
    let p2 = run_regex(
        k8s.as_bytes(),
        "nginx:1\\.27",
        false,
        true,
        Scope::Parent(2),
    );
    assert_eq!(p2.members.len(), 1);
    let p2_slice = &k8s[p2.members[0].clone()];
    assert!(p2_slice.starts_with("containers:\n        # Primary HTTP container"));
    assert!(p2_slice.ends_with("containerPort: 9901"));

    // Top selects only `spec:` of doc 2 (the top-level member of that document).
    let t = run_regex(k8s.as_bytes(), "nginx:1\\.27", false, true, Scope::Top);
    assert_eq!(t.members.len(), 1);
    let top_slice = &k8s[t.members[0].clone()];
    assert!(top_slice.starts_with("spec:\n  replicas: 3"));
    assert!(top_slice.ends_with("containerPort: 9901"));

    // Block scalar value match in doc 1 (trailing blank line before `---` excluded).
    let b = run_regex(k8s.as_bytes(), "port = 8080", false, true, Scope::Own);
    assert_eq!(
        slices(k8s, &b.members),
        vec!["config.toml: |\n    [server]\n    port = 8080"]
    );

    // Matching across all three documents (`kind` key).
    let k = run_regex(k8s.as_bytes(), "^kind$", true, false, Scope::Own);
    assert_eq!(
        slices(k8s, &k.members),
        vec!["kind: ConfigMap", "kind: Deployment", "kind: Service"]
    );
}

#[test]
fn ansible_playbook() {
    let playbook = "\
---
- name: Configure web servers
  hosts: webservers
  become: true
  vars:
    http_port: 80
    # TLS port for HTTPS
    https_port: 443
  tasks:
    - name: Install nginx
      ansible.builtin.apt:
        name: nginx
        state: present
    - name: Deploy config
      ansible.builtin.template:
        src: nginx.conf.j2
        dest: \"/etc/nginx/nginx.conf\"
      notify:
        - Restart nginx
  handlers:
    - name: Restart nginx
      ansible.builtin.service:
        name: nginx
        state: restarted
";

    let s = run_regex(playbook.as_bytes(), "https_port", true, false, Scope::Own);
    assert_eq!(
        slices(playbook, &s.members),
        vec!["# TLS port for HTTPS\n    https_port: 443"]
    );

    let p = run_regex(
        playbook.as_bytes(),
        "nginx\\.conf\\.j2",
        false,
        true,
        Scope::Parent(1),
    );
    assert_eq!(
        slices(playbook, &p.members),
        vec![
            "ansible.builtin.template:\n        src: nginx.conf.j2\n        dest: \"/etc/nginx/nginx.conf\""
        ]
    );

    // Top-level of a root sequence is the play item (`- name: Configure web servers...`).
    let t = run_regex(playbook.as_bytes(), "restarted", false, true, Scope::Top);
    assert_eq!(t.members.len(), 1);
    assert!(playbook[t.members[0].clone()].starts_with("- name: Configure web servers"));
    assert!(playbook[t.members[0].clone()].ends_with("state: restarted"));
}

#[test]
fn home_assistant_configuration() {
    let ha = "\
homeassistant:
  name: Home
  latitude: !secret home_lat
  longitude: !secret home_lon
  packages: !include_dir_named packages/

automation:
  - alias: \"Motion light\"
    trigger:
      - platform: state
        entity_id: binary_sensor.hall_motion
        to: 'on'
    action:
      - service: light.turn_on
        data:
          message: >
            Hallway motion
            detected now
";

    let secret = run_regex(ha.as_bytes(), "home_lat", false, true, Scope::Own);
    assert_eq!(
        slices(ha, &secret.members),
        vec!["latitude: !secret home_lat"]
    );
    assert_eq!(slices(ha, &secret.hits), vec!["home_lat"]);

    // Folded block scalar decodes newline to space.
    let folded = run_regex(
        ha.as_bytes(),
        "Hallway motion detected now",
        false,
        true,
        Scope::Own,
    );
    assert_eq!(
        slices(ha, &folded.members),
        vec!["message: >\n            Hallway motion\n            detected now"]
    );

    // Single-quoted 'on' decodes without quotes.
    let q = run_regex(ha.as_bytes(), "^on$", false, true, Scope::Own);
    assert_eq!(slices(ha, &q.members), vec!["to: 'on'"]);
    assert_eq!(slices(ha, &q.hits), vec!["'on'"]);
}

#[test]
fn docker_compose_anchors_and_merge_keys() {
    let dc = "\
x-logging: &default-logging
  driver: json-file
  options:
    max-size: \"10m\"

services:
  db:
    image: postgres:16
    logging: *default-logging
    ports: [\"5432:5432\"]
  api:
    image: myapp:latest
    <<: *default-logging
    environment: {NODE_ENV: production, PORT: \"3000\"}
";

    // Alias tested as literal `*default-logging` without expansion.
    let aliases = run_regex(
        dc.as_bytes(),
        r"^\*default-logging$",
        false,
        true,
        Scope::Own,
    );
    assert_eq!(
        slices(dc, &aliases.members),
        vec!["logging: *default-logging", "<<: *default-logging"]
    );
    assert_eq!(
        slices(dc, &aliases.hits),
        vec!["*default-logging", "*default-logging"]
    );

    // Merge key `<<` is not expanded; searching `json-file` only hits x-logging.
    let jf = run_regex(dc.as_bytes(), "json-file", false, true, Scope::Top);
    assert_eq!(
        slices(dc, &jf.members),
        vec!["x-logging: &default-logging\n  driver: json-file\n  options:\n    max-size: \"10m\""]
    );

    // Flow mapping inside block mapping.
    let env = run_regex(dc.as_bytes(), "production", false, true, Scope::Own);
    assert_eq!(slices(dc, &env.members), vec!["NODE_ENV: production"]);

    let env_p = run_regex(dc.as_bytes(), "production", false, true, Scope::Parent(1));
    assert_eq!(
        slices(dc, &env_p.members),
        vec!["environment: {NODE_ENV: production, PORT: \"3000\"}"]
    );
}

// ============================================================================
// Edge cases: scalars, comments, Unicode, BOM, CRLF, flow, complex keys
// ============================================================================

#[test]
fn unicode_bom_and_crlf() {
    let doc = "\u{FEFF}# коммент\r\nключ: \"привет\\nмир\"\r\nemoji: 🦀🚀\r\nblock: |\r\n  строка 1\r\n  строка 2\r\n\r\nnext: 日本語\r\n";

    // Test decoded `\n` directly (the text-mode `Matcher` strips LF by design).
    let exact_nl = |b: &[u8]| b == "привет\nмир".as_bytes();
    let s1 = yaml::select(
        doc.as_bytes(),
        &Query {
            is_match: &exact_nl,
            keys: false,
            values: true,
            scope: Scope::Own,
        },
    );
    assert_eq!(s1.check(doc.len()), Ok(()));
    assert_eq!(
        slices(doc, &s1.members),
        vec!["# коммент\r\nключ: \"привет\\nмир\""]
    );
    assert_eq!(slices(doc, &s1.hits), vec!["\"привет\\nмир\""]);

    let s2 = run_regex(doc.as_bytes(), "🦀", false, true, Scope::Own);
    assert_eq!(slices(doc, &s2.members), vec!["emoji: 🦀🚀"]);
    assert_eq!(slices(doc, &s2.hits), vec!["🦀🚀"]);

    let s3 = run_regex(doc.as_bytes(), "строка 2", false, true, Scope::Own);
    assert_eq!(
        slices(doc, &s3.members),
        vec!["block: |\r\n  строка 1\r\n  строка 2"]
    );

    let s4 = run_regex(doc.as_bytes(), "日本語", false, true, Scope::Own);
    assert_eq!(slices(doc, &s4.members), vec!["next: 日本語"]);
}

#[test]
fn double_quoted_escapes_and_multiline_strings() {
    let doc = "\
a: \"\\u00e9\\t\\x41\"
b: \"line1
  # looks like comment\"
c: 1
";
    let s1 = run_regex(doc.as_bytes(), "é\tA", false, true, Scope::Own);
    assert_eq!(slices(doc, &s1.members), vec!["a: \"\\u00e9\\t\\x41\""]);

    // `c: 1` must NOT steal `# looks like comment"` from inside `b`'s multiline string!
    let s2 = run_regex(doc.as_bytes(), "^c$", true, false, Scope::Own);
    assert_eq!(slices(doc, &s2.members), vec!["c: 1"]);
}

#[test]
fn block_scalar_variants_and_empty_blocks() {
    let doc = "\
keep: |+
  one


strip: |-
  two

empty: |

empty_hdr: |- # header comment

eof_no_nl: |
  last";

    let s_keep = run_regex(doc.as_bytes(), "one", false, true, Scope::Own);
    assert_eq!(slices(doc, &s_keep.members), vec!["keep: |+\n  one"]);

    let s_strip = run_regex(doc.as_bytes(), "^two$", false, true, Scope::Own);
    assert_eq!(slices(doc, &s_strip.members), vec!["strip: |-\n  two"]);

    let s_empty = run_regex(doc.as_bytes(), "^empty$", true, false, Scope::Own);
    assert_eq!(slices(doc, &s_empty.members), vec!["empty: |"]);

    let s_empty_hdr = run_regex(doc.as_bytes(), "^empty_hdr$", true, false, Scope::Own);
    assert_eq!(slices(doc, &s_empty_hdr.members), vec!["empty_hdr: |-"]);

    let s_eof = run_regex(doc.as_bytes(), "last", false, true, Scope::Own);
    assert_eq!(slices(doc, &s_eof.members), vec!["eof_no_nl: |\n  last"]);
}

#[test]
fn indentless_and_nested_sequences() {
    let doc = "\
items:
- alpha
- beta
matrix:
  - - x
    - y
  - - z
";
    let s1 = run_regex(doc.as_bytes(), "beta", false, true, Scope::Own);
    assert_eq!(slices(doc, &s1.members), vec!["- beta"]);

    let p1 = run_regex(doc.as_bytes(), "beta", false, true, Scope::Parent(1));
    assert_eq!(slices(doc, &p1.members), vec!["items:\n- alpha\n- beta"]);

    let s2 = run_regex(doc.as_bytes(), "^x$", false, true, Scope::Own);
    assert_eq!(slices(doc, &s2.members), vec!["- x"]);

    let p2 = run_regex(doc.as_bytes(), "^x$", false, true, Scope::Parent(1));
    assert_eq!(slices(doc, &p2.members), vec!["- - x\n    - y"]);

    let p2_up2 = run_regex(doc.as_bytes(), "^x$", false, true, Scope::Parent(2));
    assert_eq!(
        slices(doc, &p2_up2.members),
        vec!["matrix:\n  - - x\n    - y\n  - - z"]
    );

    let t2 = run_regex(doc.as_bytes(), "^x$", false, true, Scope::Top);
    assert_eq!(
        slices(doc, &t2.members),
        vec!["matrix:\n  - - x\n    - y\n  - - z"]
    );
}

#[test]
fn complex_keys_explicit_qmark_and_empty_values() {
    let doc = "\
? explicit_key
: explicit_val
? - k1
  - k2
: complex_val
empty_val:
flow_empty: {a:, b}
";
    let s1 = run_regex(doc.as_bytes(), "explicit_key", true, false, Scope::Own);
    assert_eq!(
        slices(doc, &s1.members),
        vec!["? explicit_key\n: explicit_val"]
    );

    // Complex keys have no special rule: `k2` is an item of the key
    // sequence, tested with values; the outer pair is its container.
    let s2 = run_regex(doc.as_bytes(), "k2", true, false, Scope::Own);
    assert!(s2.members.is_empty());
    let s2_val = run_regex(doc.as_bytes(), "k2", false, true, Scope::Own);
    assert_eq!(slices(doc, &s2_val.members), vec!["- k2"]);
    let s2_up = run_regex(doc.as_bytes(), "k2", false, true, Scope::Parent(1));
    assert_eq!(
        slices(doc, &s2_up.members),
        vec!["? - k1\n  - k2\n: complex_val"]
    );

    let s3 = run_regex(doc.as_bytes(), "^empty_val$", true, false, Scope::Own);
    assert_eq!(slices(doc, &s3.members), vec!["empty_val:"]);

    let s4 = run_regex(doc.as_bytes(), "^a$", true, false, Scope::Own);
    assert_eq!(slices(doc, &s4.members), vec!["a:"]);

    let s5 = run_regex(doc.as_bytes(), "^b$", true, false, Scope::Own);
    assert_eq!(slices(doc, &s5.members), vec!["b"]);

    // Trailing comma in flow mapping & flow sequence, flow mapping as block key,
    // and indentless block sequence starting with a flow sequence.
    let doc2 = "a: {x: 1,}\nb: [1, 2,]\n{k: v}: 9\nc:\n- []\n- m: hit\n";
    let t1 = run_regex(doc2.as_bytes(), "^a$", true, false, Scope::Own);
    assert_eq!(slices(doc2, &t1.members), vec!["a: {x: 1,}"]);
    let t2 = run_regex(doc2.as_bytes(), "^b$", true, false, Scope::Own);
    assert_eq!(slices(doc2, &t2.members), vec!["b: [1, 2,]"]);
    let t3 = run_regex(doc2.as_bytes(), "^k$", true, false, Scope::Own);
    assert_eq!(slices(doc2, &t3.members), vec!["k: v"]);
    let t3 = run_regex(doc2.as_bytes(), "^k$", true, false, Scope::Parent(1));
    assert_eq!(slices(doc2, &t3.members), vec!["{k: v}: 9"]);
    let t4 = run_regex(doc2.as_bytes(), "hit", false, true, Scope::Parent(1));
    assert_eq!(slices(doc2, &t4.members), vec!["- m: hit"]);
}

#[test]
fn root_scalar_and_empty_documents() {
    let s = run_regex(b"hello world\n", "world", true, true, Scope::Own);
    assert_eq!(slices("hello world\n", &s.members), vec!["hello world"]);
    assert_eq!(slices("hello world\n", &s.hits), vec!["hello world"]);

    // Parent(n)/Top on root scalar selects itself (even for large n).
    let p = run_regex(b"hello world\n", "world", true, true, Scope::Parent(1));
    assert_eq!(slices("hello world\n", &p.members), vec!["hello world"]);
    let p_big = run_regex(
        b"hello world\n",
        "world",
        true,
        true,
        Scope::Parent(u32::MAX),
    );
    assert_eq!(slices("hello world\n", &p_big.members), vec!["hello world"]);
    let t = run_regex(b"hello world\n", "world", true, true, Scope::Top);
    assert_eq!(slices("hello world\n", &t.members), vec!["hello world"]);

    // Empty / whitespace / comment-only / empty explicit document.
    for empty in ["", "   \n\n", "# only comments\n", "---\n", "---\n...\n"] {
        let sel = run_regex(empty.as_bytes(), "", true, true, Scope::Own);
        assert!(sel.members.is_empty(), "expected empty for {empty:?}");
        assert!(sel.hits.is_empty());
        assert!(sel.error.is_none());
    }
}

#[test]
fn nested_matches_drop_inner_member_and_keep_all_hits() {
    let doc = "foo:\n  foo: foo\nbar: 1\n";
    let s = run_regex(doc.as_bytes(), "foo", true, true, Scope::Own);
    assert_eq!(slices(doc, &s.members), vec!["foo:\n  foo: foo"]);
    assert_eq!(slices(doc, &s.hits), vec!["foo", "foo", "foo"]);
}

#[test]
fn anchored_and_tagged_nodes() {
    let doc = "\
&k1 key1: &v1 \"val1\" # \"comment\"
!!str key2: !!str 'val2'
items: &list
  # item comment
  - &i1
    inner: yes
";
    let s1 = run_regex(doc.as_bytes(), "val1", false, true, Scope::Own);
    assert_eq!(slices(doc, &s1.members), vec!["&k1 key1: &v1 \"val1\""]);
    assert_eq!(slices(doc, &s1.hits), vec!["\"val1\""]);

    let s2 = run_regex(doc.as_bytes(), "key2", true, false, Scope::Own);
    assert_eq!(slices(doc, &s2.members), vec!["!!str key2: !!str 'val2'"]);
    assert_eq!(slices(doc, &s2.hits), vec!["key2"]);

    let s3 = run_regex(doc.as_bytes(), "yes", false, true, Scope::Parent(1));
    assert_eq!(
        slices(doc, &s3.members),
        vec!["# item comment\n  - &i1\n    inner: yes"]
    );
    let s3_up2 = run_regex(doc.as_bytes(), "yes", false, true, Scope::Parent(2));
    assert_eq!(
        slices(doc, &s3_up2.members),
        vec!["items: &list\n  # item comment\n  - &i1\n    inner: yes"]
    );
    let s3_over = run_regex(doc.as_bytes(), "yes", false, true, Scope::Parent(10));
    assert_eq!(s3_over, s3_up2);
}

#[test]
fn parent_n_levels_and_overflow_beyond_depth() {
    // 4-level nested block YAML (exercises fast path) + anchored variant
    // (exercises saphyr-parser fallback path).
    let block_doc = "\
root:
  lvl1:
    lvl2:
      leaf: target
    sibling2: keep
  sibling1: keep
other: 1
";
    let anchored_doc = "\
root: &r
  lvl1:
    lvl2:
      leaf: target
    sibling2: keep
  sibling1: keep
other: 1
";

    for (label, doc) in [("fast", block_doc), ("saphyr", anchored_doc)] {
        let own = run_regex(doc.as_bytes(), "target", false, true, Scope::Own);
        assert_eq!(slices(doc, &own.members), vec!["leaf: target"], "{label}");

        let p1 = run_regex(doc.as_bytes(), "target", false, true, Scope::Parent(1));
        assert_eq!(
            slices(doc, &p1.members),
            vec!["lvl2:\n      leaf: target"],
            "{label}"
        );

        let p2 = run_regex(doc.as_bytes(), "target", false, true, Scope::Parent(2));
        assert_eq!(
            slices(doc, &p2.members),
            vec!["lvl1:\n    lvl2:\n      leaf: target\n    sibling2: keep"],
            "{label}"
        );

        let p3 = run_regex(doc.as_bytes(), "target", false, true, Scope::Parent(3));
        let top = run_regex(doc.as_bytes(), "target", false, true, Scope::Top);
        assert_eq!(p3, top, "{label} Parent(3) should equal Top");
        assert!(doc[p3.members[0].clone()].starts_with("root:"));
        assert!(doc[p3.members[0].clone()].ends_with("sibling1: keep"));

        // n larger than nesting depth clamps to outermost container (same as Top).
        for n in [4, 10, 1000, u32::MAX] {
            let p_over = run_regex(doc.as_bytes(), "target", false, true, Scope::Parent(n));
            assert_eq!(p_over, top, "{label} Parent({n}) should clamp to Top");
        }
    }

    // Flow nesting with Parent(1), Parent(2), Parent(larger than depth).
    let flow_doc = "outer: {mid: [a, {leaf: target}], tail: 1}\n";
    assert_eq!(
        slices(
            flow_doc,
            &run_regex(flow_doc.as_bytes(), "target", false, true, Scope::Parent(1)).members
        ),
        vec!["{leaf: target}"]
    );
    assert_eq!(
        slices(
            flow_doc,
            &run_regex(flow_doc.as_bytes(), "target", false, true, Scope::Parent(2)).members
        ),
        vec!["mid: [a, {leaf: target}]"]
    );
    assert_eq!(
        slices(
            flow_doc,
            &run_regex(flow_doc.as_bytes(), "target", false, true, Scope::Parent(3)).members
        ),
        vec!["outer: {mid: [a, {leaf: target}], tail: 1}"]
    );
    assert_eq!(
        run_regex(
            flow_doc.as_bytes(),
            "target",
            false,
            true,
            Scope::Parent(50)
        ),
        run_regex(flow_doc.as_bytes(), "target", false, true, Scope::Top)
    );
}

#[test]
fn syntax_errors_preserve_complete_preceding_members_and_drop_stray_hits() {
    // Error after a complete top-level member.
    let doc = "good: hit\nbad: [1, 2\n";
    let s = run_regex(doc.as_bytes(), "hit", true, true, Scope::Own);
    assert!(s.error.is_some());
    assert_eq!(slices(doc, &s.members), vec!["good: hit"]);
    assert_eq!(slices(doc, &s.hits), vec!["hit"]);

    // Top scope hit inside an unclosed container that errors: hit must be dropped!
    let doc2 = "outer:\n  inner: hit\n  broken: [\n";
    let s2 = run_regex(doc2.as_bytes(), "hit", true, true, Scope::Top);
    assert!(s2.error.is_some());
    assert!(s2.members.is_empty());
    assert!(s2.hits.is_empty());

    // Own scope: `inner: hit` completed before `broken: [` -> kept!
    // Even if `outer` ALSO matched, `outer` did not finish before the error,
    // so `inner: hit` survives while `outer`'s hit is dropped.
    let doc3 = "hit_outer:\n  inner: hit_inner\n  broken: [\n";
    let s3 = run_regex(doc3.as_bytes(), "hit", true, true, Scope::Own);
    assert!(s3.error.is_some());
    assert_eq!(slices(doc3, &s3.members), vec!["inner: hit_inner"]);
    assert_eq!(slices(doc3, &s3.hits), vec!["hit_inner"]);

    // Invalid UTF-8 after valid member.
    let mut bad_utf8 = b"ok: target\nnext: ".to_vec();
    bad_utf8.push(0xff);
    bad_utf8.extend_from_slice(b"\n");
    let s4 = run_regex(&bad_utf8, "target", false, true, Scope::Own);
    assert_eq!(s4.error.as_ref().map(|e| e.offset), Some(17));
    assert_eq!(s4.members, vec![0..10]);
    assert_eq!(s4.hits, vec![4..10]);

    // Invalid UTF-8 at byte 0.
    let s5 = run_regex(b"\xff\xfe", "x", true, true, Scope::Own);
    assert_eq!(s5.error.as_ref().map(|e| e.offset), Some(0));
    assert!(s5.members.is_empty());
}

// ============================================================================
// Deep nesting (10,000 levels)
// ============================================================================

#[test]
fn deep_nesting_10000_flow_sequences() {
    // 10 000 levels: no stack overflow and no panic. This engine has no
    // depth limit, so the leaf is found.
    let depth = 10_000;
    let mut doc = String::with_capacity(depth * 2 + 10);
    for _ in 0..depth {
        doc.push('[');
    }
    doc.push_str("leaf");
    for _ in 0..depth {
        doc.push(']');
    }
    let s = run_regex(doc.as_bytes(), "leaf", false, true, Scope::Own);
    assert_eq!(s.error, None);
    assert_eq!(slices(&doc, &s.members), vec!["leaf"]);

    // 250 levels: exact spans.
    let ok_depth = 250;
    let mut ok_doc = String::with_capacity(ok_depth * 2 + 10);
    for _ in 0..ok_depth {
        ok_doc.push('[');
    }
    ok_doc.push_str("leaf");
    for _ in 0..ok_depth {
        ok_doc.push(']');
    }
    let s_ok = run_regex(ok_doc.as_bytes(), "leaf", false, true, Scope::Own);
    assert!(s_ok.error.is_none());
    assert_eq!(slices(&ok_doc, &s_ok.members), vec!["leaf"]);
    let top_ok = run_regex(ok_doc.as_bytes(), "leaf", false, true, Scope::Top);
    assert!(top_ok.error.is_none());
    assert_eq!(top_ok.members, vec![1..ok_doc.len() - 1]);
}

#[test]
fn deep_nesting_10000_flow_mappings() {
    // 10 000 nested flow mappings: no stack overflow, and a result.
    let depth = 10_000;
    let mut doc = String::with_capacity(depth * 5 + 10);
    for _ in 0..depth {
        doc.push_str("{a: ");
    }
    doc.push_str("leaf");
    for _ in 0..depth {
        doc.push('}');
    }
    let s = run_regex(doc.as_bytes(), "leaf", false, true, Scope::Own);
    assert_eq!(s.error, None);
    assert_eq!(slices(&doc, &s.members), vec!["a: leaf"]);

    // 250 levels: exact spans.
    let ok_depth = 250;
    let mut ok_doc = String::with_capacity(ok_depth * 5 + 10);
    for _ in 0..ok_depth {
        ok_doc.push_str("{a: ");
    }
    ok_doc.push_str("leaf");
    for _ in 0..ok_depth {
        ok_doc.push('}');
    }
    let s_ok = run_regex(ok_doc.as_bytes(), "leaf", false, true, Scope::Own);
    assert!(s_ok.error.is_none());
    assert_eq!(slices(&ok_doc, &s_ok.members), vec!["a: leaf"]);
    let top_ok = run_regex(ok_doc.as_bytes(), "leaf", false, true, Scope::Top);
    assert!(top_ok.error.is_none());
    assert_eq!(top_ok.members, vec![1..ok_doc.len() - 1]);
}

#[test]
fn deep_nesting_10000_block_sequences() {
    let depth = 10_000;
    let mut doc = String::with_capacity(depth * 2 + 10);
    for _ in 0..depth {
        doc.push_str("- ");
    }
    doc.push_str("leaf\n");
    let s = run_regex(doc.as_bytes(), "leaf", false, true, Scope::Own);
    assert!(s.error.is_none());
    assert_eq!(slices(&doc, &s.members), vec!["- leaf"]);

    let top = run_regex(doc.as_bytes(), "leaf", false, true, Scope::Top);
    assert!(top.error.is_none());
    assert_eq!(top.members, vec![0..doc.len() - 1]);
}

// ============================================================================
// Property / fuzz-style tests: random valid YAML + random damage
// ============================================================================

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, pct: usize) -> bool {
        self.below(100) < pct
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

fn gen_yaml_doc(rng: &mut Rng) -> String {
    let mut out = String::new();
    let nl = if rng.chance(30) { "\r\n" } else { "\n" };
    if rng.chance(20) {
        out.push('\u{FEFF}');
    }
    let docs = 1 + rng.below(3);
    for d in 0..docs {
        if d > 0 || rng.chance(40) {
            out.push_str("---");
            out.push_str(nl);
        }
        gen_block_map(rng, &mut out, 0, 0, nl);
        if rng.chance(30) {
            out.push_str("...");
            out.push_str(nl);
        }
    }
    out
}

fn gen_scalar(rng: &mut Rng) -> &'static str {
    rng.pick(&[
        "alpha",
        "beta",
        "target",
        "42",
        "true",
        "null",
        "café",
        "日本語",
        "🦀",
        "\"quoted target\"",
        "\"esc\\nline\"",
        "'single''q'",
        "\"\"",
    ])
}

fn gen_block_map(rng: &mut Rng, out: &mut String, indent: usize, depth: usize, nl: &str) {
    let entries = 1 + rng.below(4);
    let keys = ["k1", "k2", "target_key", "ключ", "\"qkey\"", "'skey'"];
    for e in 0..entries {
        if rng.chance(25) {
            for _ in 0..indent {
                out.push(' ');
            }
            out.push_str("# comment line");
            out.push_str(nl);
        }
        for _ in 0..indent {
            out.push(' ');
        }
        out.push_str(keys[(e + rng.below(keys.len())) % keys.len()]);
        out.push(':');

        let kind = if depth >= 3 { 0 } else { rng.below(6) };
        match kind {
            0 => {
                // Scalar value (sometimes empty, sometimes with inline comment).
                if rng.chance(15) {
                    out.push_str(nl);
                } else {
                    out.push(' ');
                    out.push_str(gen_scalar(rng));
                    if rng.chance(25) {
                        out.push_str(" # \"inline\" 'comment'");
                    }
                    out.push_str(nl);
                }
            }
            1 => {
                // Nested block mapping.
                out.push_str(nl);
                gen_block_map(rng, out, indent + 2, depth + 1, nl);
            }
            2 => {
                // Block sequence.
                out.push_str(nl);
                let items = 1 + rng.below(3);
                for _ in 0..items {
                    if rng.chance(20) {
                        for _ in 0..indent + 2 {
                            out.push(' ');
                        }
                        out.push_str("# seq comment");
                        out.push_str(nl);
                    }
                    for _ in 0..indent + 2 {
                        out.push(' ');
                    }
                    out.push_str("- ");
                    if rng.chance(40) && depth < 2 {
                        out.push_str("item_k: ");
                        out.push_str(gen_scalar(rng));
                        out.push_str(nl);
                        for _ in 0..indent + 4 {
                            out.push(' ');
                        }
                        out.push_str("item_v: ");
                        out.push_str(gen_scalar(rng));
                        out.push_str(nl);
                    } else {
                        out.push_str(gen_scalar(rng));
                        out.push_str(nl);
                    }
                }
            }
            3 => {
                // Flow mapping.
                out.push_str(" {fk: ");
                out.push_str(gen_scalar(rng));
                out.push_str(", fl: [1, ");
                out.push_str(gen_scalar(rng));
                out.push_str("]}");
                out.push_str(nl);
            }
            4 => {
                // Block scalar.
                out.push_str(rng.pick(&[" |", " |-", " |+", " >", " >-"]));
                out.push_str(nl);
                let lines = 1 + rng.below(3);
                for _ in 0..lines {
                    for _ in 0..indent + 2 {
                        out.push(' ');
                    }
                    out.push_str(rng.pick(&["hello target", "line two", "привет 🦀"]));
                    out.push_str(nl);
                }
                if rng.chance(40) {
                    out.push_str(nl);
                }
            }
            _ => {
                // Tagged scalar.
                out.push_str(" !!str ");
                out.push_str(gen_scalar(rng));
                out.push_str(nl);
            }
        }
        if rng.chance(20) {
            out.push_str(nl);
        }
    }
}

#[test]
fn property_random_valid_and_damaged_documents() {
    let mut rng = Rng(0x5eed_cafe_1234_5679);
    let scopes = [
        Scope::Own,
        Scope::Parent(1),
        Scope::Parent(2),
        Scope::Parent(10),
        Scope::Top,
    ];
    let needles = ["target", "k1", "🦀", "café", "qkey", ""];

    for _ in 0..400 {
        let doc = gen_yaml_doc(&mut rng);
        let bytes = doc.as_bytes();
        let needle = rng.pick(&needles);
        let scope = scopes[rng.below(scopes.len())];
        let keys = rng.chance(70);
        let values = rng.chance(70);

        let matcher = |b: &[u8]| {
            if needle.is_empty() {
                true
            } else {
                b.windows(needle.len()).any(|w| w == needle.as_bytes())
            }
        };
        let q = Query {
            is_match: &matcher,
            keys,
            values,
            scope,
        };

        // 1. Valid document must parse without error and pass all invariants.
        let sel = yaml::select(bytes, &q);
        assert!(
            sel.error.is_none(),
            "unexpected error on valid doc:\n{doc}\nerr: {:?}",
            sel.error
        );
        assert_eq!(sel.check(bytes.len()), Ok(()));

        // 2. Random truncation (including mid-UTF-8 byte boundaries).
        if !bytes.is_empty() {
            let cut = rng.below(bytes.len());
            let sel_trunc = yaml::select(&bytes[..cut], &q);
            assert_eq!(sel_trunc.check(cut), Ok(()));
        }

        // 3. Random byte flips / insertions / deletions.
        let mut damaged = bytes.to_vec();
        let ops = 1 + rng.below(5);
        for _ in 0..ops {
            if damaged.is_empty() {
                break;
            }
            let pos = rng.below(damaged.len());
            match rng.below(3) {
                0 => damaged[pos] = (rng.next() & 0xff) as u8,
                1 => {
                    damaged.remove(pos);
                }
                _ => {
                    let b = *b":-[{]}\"'#&\n\r\t ?*!|\x00\xff"
                        .get(rng.below(20))
                        .unwrap();
                    damaged.insert(pos, b);
                }
            }
        }
        let sel_dmg = yaml::select(&damaged, &q);
        assert_eq!(sel_dmg.check(damaged.len()), Ok(()));
    }

    // 4. Completely arbitrary byte sequences.
    for _ in 0..300 {
        let len = rng.below(128);
        let mut buf = vec![0u8; len];
        for b in &mut buf {
            *b = if rng.chance(80) {
                // Printable YAML punctuation & letters.
                let alphabet = b"ab :,-[]{}'\"#&*!|>?%\n\r\t\\\x00";
                alphabet[rng.below(alphabet.len())]
            } else {
                (rng.next() & 0xff) as u8
            };
        }
        let matcher = |b: &[u8]| b.contains(&b'a');
        let q = Query {
            is_match: &matcher,
            keys: true,
            values: true,
            scope: scopes[rng.below(scopes.len())],
        };
        let sel = yaml::select(&buf, &q);
        assert_eq!(sel.check(buf.len()), Ok(()));
    }
}

#[test]
fn every_prefix_truncation_of_rich_document() {
    let doc = "\u{FEFF}# hdr\r\na: &anc \"val\\n🦀\"\r\nb:\r\n  - c: *anc\r\n    d: |\r\n      line1\r\n      line2\r\n  - {x: 1, y: [2, 3]}\r\n";
    let bytes = doc.as_bytes();
    let matcher = |b: &[u8]| b.windows(2).any(|w| w == b"va" || w == b"li");
    for scope in [
        Scope::Own,
        Scope::Parent(1),
        Scope::Parent(2),
        Scope::Parent(99),
        Scope::Top,
    ] {
        let q = Query {
            is_match: &matcher,
            keys: true,
            values: true,
            scope,
        };
        for cut in 0..=bytes.len() {
            let sel = yaml::select(&bytes[..cut], &q);
            assert_eq!(
                sel.check(cut),
                Ok(()),
                "failed at cut={cut} scope={scope:?}"
            );
        }
    }
}
