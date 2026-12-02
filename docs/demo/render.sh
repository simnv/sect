# Renders the README demo GIFs with vhs (https://github.com/charmbracelet/vhs).
# Run from the repository root: sh docs/demo/render.sh [TAPE...]
# speed.tape needs normal power mode, rg, jq and the benchmark inputs.
set -eu
cargo build --release -q
if [ ! -e /tmp/sect-demo/big.cfg ]; then
  [ -e /tmp/sect-gates/cisco_1gb.cfg ] || python3 scripts/make-gate-inputs.py /tmp/sect-gates
  [ -e /tmp/sect-structured/records.json ] || python3 scripts/make-structured-inputs.py /tmp/sect-structured --only records.json
  mkdir -p /tmp/sect-demo
  ln -sf /tmp/sect-gates/cisco_1gb.cfg /tmp/sect-demo/big.cfg
  ln -sf /tmp/sect-structured/records.json /tmp/sect-demo/big.json
fi
[ $# -gt 0 ] || set -- docs/demo/network.tape docs/demo/kubernetes.tape docs/demo/json.tape docs/demo/speed.tape
for t in "$@"; do vhs "$t"; done
