#!/usr/bin/env bash
# Build calibre (the Slint app in app/) and collect the binary in releases/<version>-<git hash>/.
set -euo pipefail
cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)"
hash="$(git rev-parse --short HEAD 2>/dev/null || echo nogit)"
git diff --quiet 2>/dev/null || hash="$hash-dirty"
out="releases/$version-$hash"

cargo build --release --manifest-path app/Cargo.toml

mkdir -p "$out"
bin="app/target/release/calibre"
[[ "$(uname -s)" == MINGW* || "$(uname -s)" == MSYS* ]] && bin="$bin.exe"
cp "$bin" "$out/"
echo
echo "Built: $out"
ls -1 "$out"
