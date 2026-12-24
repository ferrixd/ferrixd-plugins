#!/usr/bin/env bash
# Test and build all plugins in a Rust container, and put them with their
# manifests into $OUT (default: dist). Needs Docker and Python 3.11.
#
#   ./build.sh                               # into dist/
#   OUT=/etc/ferrixd/plugins ./build.sh      # into the server's [plugins] dir
#
# ferrixd loads plugins when it starts: restart it afterwards.
set -euo pipefail
cd "$(dirname "$0")"
OUT=${OUT:-dist}
RUST_IMAGE=rust:1.95-slim

docker run --rm -v "$PWD":/src -w /src -e CARGO_HOME=/src/.cargo-home "$RUST_IMAGE" sh -ec '
  rustup target add wasm32-unknown-unknown >/dev/null 2>&1
  cargo test --quiet --workspace --locked
  cargo build --release --quiet --locked --target wasm32-unknown-unknown --workspace
'
python3 scripts/package.py --out "$OUT"
