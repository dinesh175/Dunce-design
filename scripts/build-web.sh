#!/usr/bin/env bash
# Builds the browser version: dist/web holds plain files for any static web server, and
# "dist/Dunce Design.html" is the same editor in one file that opens with a double click.
# Needs `rustup target add wasm32-unknown-unknown` and `wasm-bindgen` (cargo install wasm-bindgen-cli) in
# the version Cargo.lock names.
set -euo pipefail
cd "$(dirname "$0")/.."
out=dist/web
target=${CARGO_TARGET_DIR:-target}

want=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/[^0-9.]/, ""); print }' Cargo.lock)
have=$(wasm-bindgen --version 2>/dev/null | awk '{ print $2 }' || true)
if [ "$have" != "$want" ]; then
  echo "build-web.sh: needs wasm-bindgen $want (found: ${have:-none}): cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

cargo build --locked --profile web --target wasm32-unknown-unknown -p dunce-app --bin dunce
rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" "$target/wasm32-unknown-unknown/web/dunce.wasm"
cp web/index.html web/host.js web/start.js "$out/"
cp assets/icon/png/icon_256.png "$out/icon.png"
# servers that compress leave out the length, so the progress bar gets it from the page
size=$(wc -c < "$out/dunce_bg.wasm" | tr -d ' ')
sed -i.bak "s/<html lang=\"en\">/<html lang=\"en\" data-size=\"$size\">/" "$out/index.html"
rm "$out/index.html.bak"
du -h "$out"/* | cat
python3 scripts/single-page.py
