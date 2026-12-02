#!/bin/sh
# L-3 reproducer: raw escape bytes in content across text, vrp, junos, json, and markdown.
BIN="${1:-./target/release/sect}"
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
IN="$DIR/l3-escape-bytes.in"

for syn in text vrp junos json markdown; do
  printf '=== syntax=%s ===\n' "$syn"
  COLORTERM=truecolor TERM=dumb NO_COLOR=1 "$BIN" --highlight always --syntax "$syn" ERROR < "$IN" | od -c
done
