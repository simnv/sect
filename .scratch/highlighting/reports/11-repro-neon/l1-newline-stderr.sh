#!/bin/sh
# L-1 reproducer: unescaped LF in SECT_THEME and highlighting CLI options splits stderr diagnostics.
BIN="${1:-./target/release/sect}"

printf '=== SECT_THEME with LF and controls ===\n'
SECT_THEME="$(printf 'bad\033[31m\nsect: forged')" \
  "$BIN" --highlight always needle <<'EOF' >/dev/null 2>&1
INFO needle
EOF
SECT_THEME="$(printf 'bad\033[31m\nsect: forged')" \
  "$BIN" --highlight always needle </dev/null 2>&1 >/dev/null | od -c

printf '=== --syntax with LF ===\n'
"$BIN" --syntax "$(printf 'bad\nsect: forged')" needle </dev/null 2>&1 >/dev/null | od -c

printf '=== --theme with LF ===\n'
"$BIN" --theme "$(printf 'bad\nsect: forged')" needle </dev/null 2>&1 >/dev/null | od -c
