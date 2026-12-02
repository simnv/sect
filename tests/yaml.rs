//! Integration tests of the YAML engine: realistic documents with the exact
//! expected members, scopes, errors, deep nesting.

#![allow(clippy::single_range_in_vec_init)]

use sect_cli::format::{Query, Scope, Selection};
use sect_cli::yaml::select;

/// Runs a query that matches the exact text `pattern`.
fn run(input: &str, pattern: &str, keys: bool, values: bool, scope: Scope) -> Selection {
    let is_match = |b: &[u8]| b == pattern.as_bytes();
    let q = Query {
        is_match: &is_match,
        keys,
        values,
        scope,
    };
    let s = select(input.as_bytes(), &q);
    if let Err(e) = s.check(input.len()) {
        panic!("{e}: {s:?}");
    }
    s
}

/// The selected member texts, for a valid document.
fn members<'a>(input: &'a str, pattern: &str, scope: Scope) -> Vec<&'a str> {
    let s = run(input, pattern, true, true, scope);
    assert_eq!(s.error, None, "{input}");
    s.members.iter().map(|r| &input[r.clone()]).collect()
}

fn hits<'a>(input: &'a str, pattern: &str) -> Vec<&'a str> {
    let s = run(input, pattern, true, true, Scope::Own);
    s.hits.iter().map(|r| &input[r.clone()]).collect()
}

const K8S: &str = "\
# Service and deployment of the web app
apiVersion: v1
kind: Service
metadata:
  name: web
  labels: {app: web, tier: \"front end\"}
spec:
  ports:
    - port: 80   # http
      targetPort: 8080
  selector:
    app: web
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  replicas: 3
  template:
    spec:
      containers:
        # the main container
        - name: web
          image: nginx:1.27
          args: [\"--port\", '8080']
          env:
            - name: MODE
              value: production
";

#[test]
fn kubernetes_manifest() {
    assert_eq!(members(K8S, "Service", Scope::Own), ["kind: Service"]);
    assert_eq!(members(K8S, "tier", Scope::Own), ["tier: \"front end\""]);
    assert_eq!(
        members(K8S, "front end", Scope::Parent(1)),
        ["labels: {app: web, tier: \"front end\"}"]
    );
    assert_eq!(
        members(K8S, "8080", Scope::Own),
        ["targetPort: 8080", "'8080'"]
    );
    assert_eq!(
        members(K8S, "8080", Scope::Parent(1)),
        [
            "- port: 80   # http\n      targetPort: 8080",
            "args: [\"--port\", '8080']"
        ]
    );
    assert_eq!(
        members(K8S, "nginx:1.27", Scope::Parent(1)),
        [
            "# the main container\n        - name: web\n          image: nginx:1.27\n          args: [\"--port\", '8080']\n          env:\n            - name: MODE\n              value: production"
        ]
    );
    assert_eq!(
        members(K8S, "production", Scope::Parent(1)),
        ["- name: MODE\n              value: production"]
    );
    assert_eq!(
        members(K8S, "production", Scope::Parent(2)),
        ["env:\n            - name: MODE\n              value: production"]
    );
    assert_eq!(
        members(K8S, "production", Scope::Top),
        [
            "spec:\n  replicas: 3\n  template:\n    spec:\n      containers:\n        # the main container\n        - name: web\n          image: nginx:1.27\n          args: [\"--port\", '8080']\n          env:\n            - name: MODE\n              value: production"
        ]
    );
    assert_eq!(
        members(K8S, "production", Scope::Parent(100)),
        members(K8S, "production", Scope::Top)
    );
    // The first member of the stream owns the comment above it.
    assert_eq!(
        members(K8S, "apiVersion", Scope::Own),
        [
            "# Service and deployment of the web app\napiVersion: v1",
            "apiVersion: apps/v1"
        ]
    );
    assert_eq!(hits(K8S, "web").len(), 5);
}

const ANSIBLE: &str = "\
- name: Configure web servers
  hosts: webservers
  become: true
  vars:
    http_port: 80
  tasks:
    # Packages first
    - name: Install nginx
      ansible.builtin.apt:
        name: nginx
        state: present

    - name: Write the config
      ansible.builtin.template:
        src: nginx.conf.j2
        dest: /etc/nginx/nginx.conf
      notify:
        - Restart nginx
  handlers:
    - name: Restart nginx
      ansible.builtin.service: name=nginx state=restarted
";

#[test]
fn ansible_playbook() {
    assert_eq!(
        members(ANSIBLE, "present", Scope::Parent(2)),
        [
            "# Packages first\n    - name: Install nginx\n      ansible.builtin.apt:\n        name: nginx\n        state: present"
        ]
    );
    assert_eq!(
        members(ANSIBLE, "Restart nginx", Scope::Own),
        ["- Restart nginx", "name: Restart nginx"]
    );
    assert_eq!(
        members(ANSIBLE, "Restart nginx", Scope::Parent(1)),
        [
            "notify:\n        - Restart nginx",
            "- name: Restart nginx\n      ansible.builtin.service: name=nginx state=restarted"
        ]
    );
    // The play is the only top-level item.
    let all = members(ANSIBLE, "webservers", Scope::Top);
    assert_eq!(all, [ANSIBLE.trim_end()]);
    assert_eq!(
        members(ANSIBLE, "name=nginx state=restarted", Scope::Own),
        ["ansible.builtin.service: name=nginx state=restarted"]
    );
}

const HOME_ASSISTANT: &str = "\
homeassistant:
  name: Дом
  unit_system: metric
  customize: !include customize.yaml

automation: !include_dir_merge_list automations/
sensor:
  - platform: template
    sensors:
      living_room_temp:
        friendly_name: \"Температура в гостиной\"
        value_template: >-
          {{ states('sensor.living_room')
             | float(0) | round(1) }}
        unit_of_measurement: \"°C\"
";

#[test]
fn home_assistant_configuration() {
    assert_eq!(members(HOME_ASSISTANT, "Дом", Scope::Own), ["name: Дом"]);
    assert_eq!(
        members(HOME_ASSISTANT, "customize.yaml", Scope::Own),
        ["customize: !include customize.yaml"]
    );
    assert_eq!(
        members(HOME_ASSISTANT, "automations/", Scope::Own),
        ["automation: !include_dir_merge_list automations/"]
    );
    assert_eq!(
        members(HOME_ASSISTANT, "Температура в гостиной", Scope::Parent(1)),
        [
            "living_room_temp:\n        friendly_name: \"Температура в гостиной\"\n        value_template: >-\n          {{ states('sensor.living_room')\n             | float(0) | round(1) }}\n        unit_of_measurement: \"°C\""
        ]
    );
    // A folded scalar with a more indented line: the line break stays.
    assert_eq!(
        members(
            HOME_ASSISTANT,
            "{{ states('sensor.living_room')\n   | float(0) | round(1) }}",
            Scope::Own
        ),
        [
            "value_template: >-\n          {{ states('sensor.living_room')\n             | float(0) | round(1) }}"
        ]
    );
    assert_eq!(hits(HOME_ASSISTANT, "°C"), ["\"°C\""]);
}

const COMPOSE: &str = "\
services:
  db:
    image: postgres:16
    environment:
      POSTGRES_PASSWORD: example
    volumes:
      - db-data:/var/lib/postgresql/data
  web:
    build: .
    ports:
      - \"8000:8000\"
    depends_on: [db]
    command: >
      gunicorn app:app
      --bind 0.0.0.0:8000

volumes:
  db-data: {}
";

#[test]
fn docker_compose() {
    assert_eq!(
        members(COMPOSE, "db", Scope::Own),
        [
            "db:\n    image: postgres:16\n    environment:\n      POSTGRES_PASSWORD: example\n    volumes:\n      - db-data:/var/lib/postgresql/data",
            "db"
        ]
    );
    // The key `db` selects `services`, which holds `depends_on: [db]`.
    let services = &COMPOSE[..COMPOSE.find("\n\nvolumes").unwrap()];
    assert_eq!(members(COMPOSE, "db", Scope::Parent(1)), [services]);
    assert_eq!(members(COMPOSE, "db", Scope::Parent(2)), [services]);
    assert_eq!(
        run(COMPOSE, "db", false, true, Scope::Parent(1))
            .members
            .len(),
        1,
        "values only: `depends_on: [db]`"
    );
    assert_eq!(
        members(COMPOSE, "8000:8000", Scope::Own),
        ["- \"8000:8000\""]
    );
    assert_eq!(
        members(
            COMPOSE,
            "gunicorn app:app --bind 0.0.0.0:8000\n",
            Scope::Own
        ),
        ["command: >\n      gunicorn app:app\n      --bind 0.0.0.0:8000"]
    );
    assert_eq!(members(COMPOSE, "db-data", Scope::Own), ["db-data: {}"]);
    assert_eq!(members(COMPOSE, "volumes", Scope::Top).len(), 2);
}

#[test]
fn block_scalars_and_chomping() {
    let doc = "a: |\n  one\n\n  two\n\n\nb: |-\n  x\nc: |+\n  y\n\nd: >\n  p\n  q\n\n  r\ne: |2\n    indented\nf: |\n\ng: 1\n";
    assert_eq!(
        members(doc, "one\n\ntwo\n", Scope::Own),
        ["a: |\n  one\n\n  two"]
    );
    assert_eq!(members(doc, "x", Scope::Own), ["b: |-\n  x"]);
    assert_eq!(members(doc, "y\n\n", Scope::Own), ["c: |+\n  y"]);
    assert_eq!(
        members(doc, "p q\nr\n", Scope::Own),
        ["d: >\n  p\n  q\n\n  r"]
    );
    assert_eq!(
        members(doc, "  indented\n", Scope::Own),
        ["e: |2\n    indented"]
    );
    assert_eq!(members(doc, "", Scope::Own), ["f: |"]);
    assert_eq!(hits(doc, "x"), ["|-\n  x"]);
}

#[test]
fn comments() {
    let doc = "\
# about a
# second line
a: 1 # trailing

# separated by a blank line

b:
  # about c
  c: 2
  # orphan after the last entry
d:
  - x
  # about y
  - y
";
    assert_eq!(
        members(doc, "a", Scope::Own),
        ["# about a\n# second line\na: 1"]
    );
    // A deeper comment line after the last entry belongs to the member.
    assert_eq!(
        members(doc, "b", Scope::Own),
        ["b:\n  # about c\n  c: 2\n  # orphan after the last entry"]
    );
    assert_eq!(members(doc, "c", Scope::Own), ["# about c\n  c: 2"]);
    assert_eq!(members(doc, "y", Scope::Own), ["# about y\n  - y"]);
    assert_eq!(
        members(doc, "x", Scope::Parent(1)),
        ["d:\n  - x\n  # about y\n  - y"]
    );
    // A '#' inside a scalar is not a comment.
    let doc = "url: http://h/#frag\nq: \"# x\"\n";
    assert_eq!(
        members(doc, "http://h/#frag", Scope::Own),
        ["url: http://h/#frag"]
    );
    assert_eq!(members(doc, "# x", Scope::Own), ["q: \"# x\""]);
}

#[test]
fn non_ascii_crlf_and_bom() {
    let doc =
        "\u{feff}# заголовок\r\nключ: значение\r\nсписок:\r\n  - 日本語\r\n  - \"e\\u0301\"\r\n";
    assert_eq!(
        members(doc, "значение", Scope::Own),
        ["# заголовок\r\nключ: значение"]
    );
    assert_eq!(
        members(doc, "日本語", Scope::Parent(1)),
        ["список:\r\n  - 日本語\r\n  - \"e\\u0301\""]
    );
    assert_eq!(members(doc, "e\u{301}", Scope::Own), ["- \"e\\u0301\""]);
    // A lone CR is a line break too.
    let doc = "a: 1\rb:\r  c: 2\r";
    assert_eq!(members(doc, "c", Scope::Parent(1)), ["b:\r  c: 2"]);
}

#[test]
fn multi_document_streams() {
    let doc = "%YAML 1.2\n---\na: 1\n...\n---\na: 2\n--- plain root\n---\n- a\n";
    assert_eq!(members(doc, "a", Scope::Own), ["a: 1", "a: 2", "- a"]);
    assert_eq!(members(doc, "plain root", Scope::Top), ["plain root"]);
    assert_eq!(members(doc, "a", Scope::Top), ["a: 1", "a: 2", "- a"]);
}

#[test]
fn anchors_aliases_tags_and_merge_keys() {
    let doc = "\
defaults: &defaults
  adapter: postgres
  host: localhost
development:
  <<: *defaults
  database: dev
? [complex, key]
: value
!!str tagged: &anchor v
";
    assert_eq!(members(doc, "*defaults", Scope::Own), ["<<: *defaults"]);
    assert_eq!(
        members(doc, "<<", Scope::Parent(1)),
        ["development:\n  <<: *defaults\n  database: dev"]
    );
    assert_eq!(
        members(doc, "value", Scope::Own),
        ["? [complex, key]\n: value"]
    );
    assert_eq!(
        members(doc, "complex", Scope::Parent(1)),
        ["? [complex, key]\n: value"]
    );
    assert_eq!(
        members(doc, "tagged", Scope::Own),
        ["!!str tagged: &anchor v"]
    );
    assert_eq!(members(doc, "v", Scope::Own), ["!!str tagged: &anchor v"]);
    assert_eq!(hits(doc, "tagged"), ["tagged"]);
    // Anchor names are not values.
    assert!(
        members(doc, "defaults", Scope::Own)
            == ["defaults: &defaults\n  adapter: postgres\n  host: localhost"]
    );
}

#[test]
fn flow_collections() {
    let doc = "{a: 1, b: [2, {c: 3}], \"d\":4, e}\n";
    assert_eq!(members(doc, "1", Scope::Own), ["a: 1"]);
    assert_eq!(members(doc, "3", Scope::Own), ["c: 3"]);
    assert_eq!(members(doc, "3", Scope::Parent(1)), ["{c: 3}"]);
    assert_eq!(members(doc, "3", Scope::Parent(2)), ["b: [2, {c: 3}]"]);
    assert_eq!(members(doc, "4", Scope::Own), ["\"d\":4"]);
    assert_eq!(members(doc, "e", Scope::Own), ["e"]);
    // Multi-line flow collections in a block mapping.
    let doc = "k: [\n  one,\n  two,\n]\nm: {\n  x: 1,\n}\n";
    assert_eq!(
        members(doc, "two", Scope::Parent(1)),
        ["k: [\n  one,\n  two,\n]"]
    );
    assert_eq!(members(doc, "x", Scope::Parent(1)), ["m: {\n  x: 1,\n}"]);
    // JSON is YAML.
    let doc = "{\"a\": {\"b\": [1, 2, {\"c\": null}]}}";
    assert_eq!(members(doc, "null", Scope::Parent(1)), ["{\"c\": null}"]);
    assert_eq!(
        members(doc, "null", Scope::Parent(2)),
        ["\"b\": [1, 2, {\"c\": null}]"]
    );
}

#[test]
fn empty_values_and_documents() {
    let doc = "a:\nb: ~\nc: ''\n- \n";
    let s = run(doc, "a", true, true, Scope::Own);
    assert!(s.error.is_some(), "a sequence after a mapping is an error");
    assert_eq!(s.members, [0..2]);
    assert_eq!(members("a:\nb:\n", "a", Scope::Own), ["a:"]);
    assert_eq!(members("- \n- x\n", "x", Scope::Own), ["- x"]);
    assert_eq!(members("c: ''\n", "", Scope::Own), ["c: ''"]);
    for empty in ["", "\n", "# only a comment\n", "---\n", "--- \n...\n"] {
        let s = run(empty, "x", true, true, Scope::Own);
        assert_eq!(s, Selection::default(), "{empty:?}");
    }
}

#[test]
fn errors_return_the_members_before_the_error() {
    // Unclosed flow sequence.
    let s = run("a: 1\nb: [2, 3\n", "1", true, true, Scope::Own);
    assert_eq!(s.members, [0..4]);
    assert_eq!(s.error.as_ref().map(|e| e.offset), Some(14));
    // The item `2` is complete before the error; its container is not.
    let s = run("a: 1\nb: [2, 3\n", "2", true, true, Scope::Own);
    assert_eq!((s.members, s.hits), (vec![9..10], vec![9..10]));
    let s = run("a: 1\nb: [2, 3\n", "2", true, true, Scope::Parent(1));
    assert!(s.members.is_empty() && s.hits.is_empty());
    // Bad indentation.
    let s = run("a:\n  b: 1\n c: 2\n", "1", true, true, Scope::Own);
    assert_eq!(s.members, [5..9]);
    assert!(s.error.is_some());
    // Tabs as indentation, unknown escapes, unclosed quotes, a stray bracket.
    for bad in [
        "a:\n\tb: 1\n",
        "a: \"\\q\"\n",
        "a: 'x\n",
        "a: ]\n",
        "- a\nb: c\n",
        "a: b: c\n",
    ] {
        let s = run(bad, "zzz", true, true, Scope::Own);
        assert!(s.error.is_some(), "{bad:?}");
    }
}

#[test]
fn invalid_utf8_is_an_error_at_its_byte() {
    let doc = b"a: 1\nb: x\xffy\nc: 3\n";
    let is_match = |b: &[u8]| b == b"1" || b == b"3";
    let q = Query {
        is_match: &is_match,
        keys: true,
        values: true,
        scope: Scope::Own,
    };
    let s = select(doc, &q);
    s.check(doc.len()).unwrap();
    assert_eq!(s.members, [0..4]);
    assert_eq!(
        s.error.map(|e| (e.offset, e.message)),
        Some((9, "invalid UTF-8".into()))
    );
    // In a comment too, and in a scalar that is not tested.
    for doc in [&b"a: 1\n# \xc3\n"[..], b"k: [\"\xe2\x82\"]\n"] {
        let s = select(doc, &q);
        assert!(s.error.is_some_and(|e| e.message == "invalid UTF-8"));
    }
}

#[test]
fn keys_only_and_values_only() {
    let doc = "name: name\nlist: [name]\n";
    let keys = run(doc, "name", true, false, Scope::Own);
    assert_eq!(keys.hits, [0..4]);
    assert_eq!(keys.members, [0..10]);
    let values = run(doc, "name", false, true, Scope::Own);
    assert_eq!(values.hits, [6..10, 18..22]);
    assert_eq!(values.members, [0..10, 18..22]);
}

#[test]
fn deep_nesting() {
    const N: usize = 10_000;
    let flow = format!("{}x{}", "[".repeat(N), "]".repeat(N));
    let s = run(&flow, "x", true, true, Scope::Own);
    assert_eq!((s.members, s.error), (vec![N..N + 1], None));
    let s = run(&flow, "x", true, true, Scope::Parent(2));
    assert_eq!(s.members, [N - 2..N + 3]);
    let s = run(&flow, "x", true, true, Scope::Top);
    assert_eq!(s.members, [1..2 * N]);

    let maps = format!("{}x{}", "{a: ".repeat(N), "}".repeat(N));
    let s = run(&maps, "x", true, true, Scope::Parent(1));
    assert_eq!(s.error, None);
    assert_eq!(&maps[s.members[0].clone()], "a: {a: x}");

    let mut seq = String::new();
    for _ in 0..N {
        seq.push_str("- ");
    }
    seq.push_str("x\n");
    let s = run(&seq, "x", true, true, Scope::Own);
    assert_eq!((s.members, s.error), (vec![2 * N - 2..2 * N + 1], None));
    let s = run(&seq, "x", true, true, Scope::Top);
    assert_eq!(s.members, [0..2 * N + 1]);

    // Unclosed: a clean error; only the complete item is selected.
    let s = run(&flow[..N + 1], "x", true, true, Scope::Own);
    assert_eq!(s.members, [N..N + 1]);
    assert_eq!(s.error.map(|e| e.offset), Some(N + 1));
    let s = run(&flow[..N + 1], "x", true, true, Scope::Parent(1));
    assert!(s.members.is_empty());

    // A block mapping 2000 levels deep (one space of indentation each).
    let mut block = String::new();
    for i in 0..2000 {
        block.push_str(&" ".repeat(i));
        block.push_str("k:\n");
    }
    block.push_str(&" ".repeat(2000));
    block.push_str("v: x\n");
    let s = run(&block, "x", true, true, Scope::Parent(1));
    assert_eq!(s.error, None);
    assert_eq!(
        &block[s.members[0].clone()],
        format!("k:\n{}v: x", " ".repeat(2000))
    );
}

#[test]
fn long_lines_and_large_flow_documents() {
    // A one-line JSON document of 2 MB: the token queue stays small.
    let mut doc = String::from("[");
    for i in 0..100_000 {
        if i > 0 {
            doc.push_str(", ");
        }
        doc.push_str(&format!("{{\"id\": {i}, \"v\": \"x{i}\"}}"));
    }
    doc.push(']');
    let s = run(&doc, "x99999", true, true, Scope::Parent(1));
    assert_eq!(s.error, None);
    assert_eq!(
        &doc[s.members[0].clone()],
        "{\"id\": 99999, \"v\": \"x99999\"}"
    );
}

/// Each prefix and each one-bit change of the fixtures: no panic, and the
/// result invariants hold. A prefix that ends after a complete member keeps
/// that member.
#[test]
fn prefixes_and_bit_flips_of_the_fixtures() {
    let all = |_: &[u8]| true;
    for doc in [K8S, ANSIBLE, HOME_ASSISTANT, COMPOSE] {
        let doc = doc.as_bytes();
        for scope in [Scope::Own, Scope::Parent(2), Scope::Top] {
            let q = Query {
                is_match: &all,
                keys: true,
                values: true,
                scope,
            };
            for end in 0..=doc.len() {
                let s = select(&doc[..end], &q);
                s.check(end).unwrap();
            }
            let mut copy = doc.to_vec();
            for i in 0..copy.len() {
                copy[i] ^= 1;
                select(&copy, &q).check(copy.len()).unwrap();
                copy[i] ^= 1;
            }
        }
    }
    // The first top-level member of the manifest is complete after "v1".
    let cut = K8S.find("v1\n").unwrap() + 2;
    let s = run(&K8S[..cut + 1], "v1", true, true, Scope::Own);
    assert_eq!(
        &K8S[s.members[0].clone()],
        "# Service and deployment of the web app\napiVersion: v1"
    );
}
