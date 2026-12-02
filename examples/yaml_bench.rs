//! Throughput of `sect_cli::yaml::select` alone, without output.
//!
//! ```text
//! cargo run --release --example yaml_bench [FILE | MB] [json]
//! ```
//!
//! Without FILE, a stream of Kubernetes-like documents of MB megabytes
//! (default 100) is made in memory; with `json`, one JSON array on one line.
//! For comparison, the time of the event loop of `saphyr-parser` on the same
//! input is shown (events only: no byte offsets, no selection). The peak heap
//! of `select` (in addition to the input) is measured with a counting
//! allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use sect_cli::format::{Query, Scope};
use sect_cli::yaml::select;

/// Counts the bytes in use and their peak.
struct Counting;

static IN_USE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = IN_USE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "json");
    let data = match args.first() {
        Some(path) if path.parse::<usize>().is_err() && path != "json" => {
            std::fs::read(path).expect("read the file")
        }
        _ => {
            let mb = args.iter().find_map(|a| a.parse().ok()).unwrap_or(100);
            if json {
                make_json(mb * 1_000_000)
            } else {
                make(mb * 1_000_000)
            }
        }
    };
    let mb = data.len() as f64 / 1e6;
    println!("input: {mb:.1} MB");

    let never = |_: &[u8]| false;
    let some = |b: &[u8]| b == b"web-7";
    for (name, is_match, keys, values, scope) in [
        (
            "keys and values, no match",
            &never as &dyn Fn(&[u8]) -> bool,
            true,
            true,
            Scope::Own,
        ),
        ("keys only, no match", &never, true, false, Scope::Own),
        ("nothing tested", &never, false, false, Scope::Own),
        ("values `web-7`, own", &some, true, true, Scope::Own),
        ("values `web-7`, top", &some, true, true, Scope::Top),
    ] {
        let q = Query {
            is_match,
            keys,
            values,
            scope,
        };
        let mut best = f64::MAX;
        let mut found = 0;
        let mut heap = 0;
        for _ in 0..5 {
            let base = IN_USE.load(Ordering::Relaxed);
            PEAK.store(base, Ordering::Relaxed);
            let t = Instant::now();
            let s = select(&data, &q);
            best = best.min(t.elapsed().as_secs_f64());
            heap = PEAK.load(Ordering::Relaxed) - base;
            assert!(s.error.is_none(), "{:?}", s.error);
            found = s.members.len();
        }
        println!(
            "select, {name:28} {:7.0} MB/s  ({found} members, peak heap {} KiB)",
            mb / best,
            heap / 1024
        );
    }

    if let Ok(text) = std::str::from_utf8(&data) {
        let t = Instant::now();
        let mut events = 0usize;
        for ev in saphyr_parser::Parser::new_from_str(text) {
            ev.expect("saphyr-parser accepts the input");
            events += 1;
        }
        let dt = t.elapsed().as_secs_f64();
        println!(
            "saphyr-parser events only            {:7.0} MB/s  ({events} events)",
            mb / dt
        );
    }
}

/// One JSON array on one line.
fn make_json(size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size + 200);
    out.push(b'[');
    let mut i = 0usize;
    while out.len() < size {
        if i > 0 {
            out.extend_from_slice(b", ");
        }
        out.extend_from_slice(
            format!(
                r#"{{"id": {i}, "name": "item-{i}", "tags": ["a", "b\u00e9"], "ok": true, "n": null}}"#
            )
            .as_bytes(),
        );
        i += 1;
    }
    out.push(b']');
    out
}

/// A stream of Kubernetes-like documents with comments, flow collections,
/// quoted and block scalars, anchors and non-ASCII text.
fn make(size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size + 2000);
    let mut i = 0usize;
    while out.len() < size {
        out.extend_from_slice(
            format!(
                r#"---
# Deployment number {i}
apiVersion: apps/v1
kind: Deployment
metadata:
  name: service-{i}
  namespace: "prod-ns"
  labels: {{app: web-{i}, tier: frontend, version: "1.2.{i}"}}
  annotations:
    description: >
      Сервис номер {i} with a folded
      description that spans lines.
spec:
  replicas: {r}
  selector:
    matchLabels:
      app: web-{i}
  template:
    metadata:
      labels:
        app: web-{i}
    spec:
      containers:
        - name: app
          image: 'registry.example.com/app:{i}'
          ports:
            - containerPort: 8080
              protocol: TCP
          env:
            - name: GREETING
              value: "héllo\tworld {i}"
            - {{name: MODE, value: production}}
          args: [--verbose, --port, "8080"]
          command:
            - /bin/sh
            - -c
            - |
              echo starting {i}
              exec /app/server --config /etc/app.yaml
      volumes: &vols
        - name: config
          configMap:
            name: cfg-{i}
"#,
                r = i % 7
            )
            .as_bytes(),
        );
        i += 1;
    }
    out
}
