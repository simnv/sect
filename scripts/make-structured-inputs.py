"""Writes the inputs of scripts/structured-bench.py.

Usage: python3 scripts/make-structured-inputs.py DIR [--mb N]

Files (about N MB each, default 250): records.jsonl (one record on each
line), records.json (the same records as one pretty-printed array),
records.toml (one [[record]] table for each record), records.xml (one
<record> element for each record), records.yaml (one block sequence item
for each record; no escapes, because one backslash makes the prefilter run
the engine on the whole stream). One record in 10 000 holds the word
"needle" in its "note" value; the others never hold it, not even as an
escape. One record in 20 has a non-ASCII character; in one record in 40 it is a
\\u escape (JSON) or a character reference (XML).
"""

import argparse
import json
import os
import random

ap = argparse.ArgumentParser()
ap.add_argument("dir")
ap.add_argument("--mb", type=int, default=250)
ap.add_argument("--only", default="", help="write only the files whose name holds this text")
args = ap.parse_args()
os.makedirs(args.dir, exist_ok=True)
rng = random.Random(7)
TARGET = args.mb * 1_000_000
WORDS = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india"]


def record(i):
    note = " ".join(rng.choice(WORDS) for _ in range(4))
    if i % 10_000 == 5_000:
        note += " needle"
    if i % 20 == 3:
        note += " café"
    return {
        "id": i,
        "name": f"user{i:07d}",
        "active": i % 3 == 0,
        "score": round(rng.random() * 1000, 3),
        "tags": [rng.choice(WORDS) for _ in range(3)],
        "address": {"city": rng.choice(WORDS).title(), "zip": f"{rng.randrange(100000):05d}"},
        "note": note,
    }


def write(name, head, body, tail):
    if args.only not in name:
        return
    path = os.path.join(args.dir, name)
    rng.seed(7)
    size = 0
    with open(path, "w", encoding="utf-8") as f:
        f.write(head)
        i = 0
        while size < TARGET:
            chunk = body(record(i), i)
            f.write(chunk)
            size += len(chunk.encode())
            i += 1
        f.write(tail)
    print(f"{path}: {os.path.getsize(path) / 1e6:.0f} MB, {i} records")


write("records.jsonl", "", lambda r, i: json.dumps(r, separators=(",", ":"), ensure_ascii=i % 40 == 3) + "\n", "")
write(
    "records.json",
    "[\n",
    lambda r, i: ("" if i == 0 else ",\n") + "\n".join("  " + line for line in json.dumps(r, indent=2, ensure_ascii=i % 40 == 3).splitlines()),
    "\n]\n",
)


def toml_record(r, i):
    tags = ", ".join(f'"{t}"' for t in r["tags"])
    return (
        f"[[record]]\nid = {r['id']}\nname = \"{r['name']}\"\nactive = {str(r['active']).lower()}\n"
        f"score = {r['score']}\ntags = [{tags}]\naddress = {{ city = \"{r['address']['city']}\", "
        f"zip = \"{r['address']['zip']}\" }}\nnote = \"{r['note']}\"\n\n"
    )


write("records.toml", "", toml_record, "")


def xml_record(r, i):
    note = r["note"].replace("café", "caf&#233;" if i % 40 == 3 else "café")
    tags = "".join(f"<tag>{t}</tag>" for t in r["tags"])
    return (
        f'  <record id="{r["id"]}" active="{str(r["active"]).lower()}">\n'
        f"    <name>{r['name']}</name>\n    <score>{r['score']}</score>\n"
        f"    <tags>{tags}</tags>\n"
        f'    <address city="{r["address"]["city"]}" zip="{r["address"]["zip"]}"/>\n'
        f"    <note>{note}</note>\n  </record>\n"
    )


write("records.xml", '<?xml version="1.0" encoding="UTF-8"?>\n<records>\n', xml_record, "</records>\n")


def yaml_record(r, i):
    tags = ", ".join(r["tags"])
    return (
        f"- id: {r['id']}\n  name: {r['name']}\n  active: {str(r['active']).lower()}\n"
        f"  score: {r['score']}\n  tags: [{tags}]\n  address:\n    city: {r['address']['city']}\n"
        f"    zip: \"{r['address']['zip']}\"\n  # The note.\n  note: {r['note']}\n"
    )


write("records.yaml", "", yaml_record, "")
