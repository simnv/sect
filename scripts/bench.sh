#!/usr/bin/env bash
# Throughput of `sect` on a large text file, with grep and rg for reference.
#
# Usage: scripts/bench.sh FILE [SECT_BINARY]
# Make a test file with scripts/make-bench-input.py. Output goes to /dev/null;
# the file is read one time before the runs so that it is in the page cache.
set -euo pipefail

file=${1:?usage: bench.sh FILE [SECT_BINARY]}
sect=${2:-target/release/sect}
size_mb=$(($(wc -c <"$file") / 1000000))
cat "$file" >/dev/null

run() {
  local start end
  start=$(date +%s.%N 2>/dev/null || python3 -c 'import time; print(time.time())')
  "$@" >/dev/null || true
  end=$(date +%s.%N 2>/dev/null || python3 -c 'import time; print(time.time())')
  awk -v s="$start" -v e="$end" -v mb="$size_mb" -v cmd="$*" \
    'BEGIN { d = e - s; printf "%7.3f s %7.0f MB/s  %s\n", d, mb / d, cmd }'
}

echo "input: $file ($size_mb MB)"
run "$sect" '^router bgp' "$file"
run "$sect" 'router bgp' "$file"
run "$sect" -c '^router bgp' "$file"
run "$sect" -n '^router bgp' "$file"
run "$sect" '^interface' "$file"
run "$sect" -v '^interface' "$file"
run "$sect" -p 'activate' "$file"
run "$sect" -t 'activate' "$file"
run "$sect" --include 'remote-as' "$file"
run "$sect" -i 'ROUTER BGP 65001$' "$file"
run "$sect" '^ neighbor .* remote-as 64[0-9]{3}$' "$file"
run sh -c "cat '$file' | '$sect' '^router bgp'"
command -v rg >/dev/null && run rg '^router bgp' "$file"
run /usr/bin/grep '^router bgp' "$file"
command -v rg >/dev/null && run rg -v '^interface' "$file"
run /usr/bin/grep -v '^interface' "$file"
