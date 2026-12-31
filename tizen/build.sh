#!/bin/bash
# Makes the app for Samsung TVs: IPanaTV-Samsung-<version>.wgt, without a signature. Whoever installs it signs it
# with a certificate of their own, which the phone app does. Needs the Rust target wasm32-wasip1 and Node.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-tizen/out}
mkdir -p "$out/app"
# The names of the folders of whoever builds it are not in the file.
export RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
cargo build --locked -p ipanatv-tizen --target wasm32-wasip1 --profile tizen
raw=target/wasm32-wasip1/tizen/ipanatv_tizen.wasm
# TVs from 2020 have an engine from 2018, which knows only the first form of WebAssembly.
tools=${BINARYEN:-$out/tools}
[ -d "$tools/node_modules/binaryen" ] || npm install --silent --no-save --prefix "$tools" binaryen@134.0.0
opt="node $tools/node_modules/binaryen/bin/wasm-opt"
$opt $raw -o "$out/first.wasm" --enable-bulk-memory --enable-bulk-memory-opt --enable-sign-ext --enable-nontrapping-float-to-int \
  --enable-mutable-globals --enable-multivalue --enable-reference-types --enable-call-indirect-overlong \
  --llvm-memory-copy-fill-lowering --signext-lowering --llvm-nontrapping-fptoint-lowering \
  -g --strip-producers --strip-target-features
# Old engines can't copy memory by themselves. What does it for them went byte by byte.
node tizen/copies.js "$tools" "$out/first.wasm"
$opt "$out/first.wasm" -o "$out/core.wasm" --strip-debug --mvp-features --enable-mutable-globals --legalize-js-interface ${FAST:-"-O2"}
version=$(sed -n '/^name = "ipanatv"/{n;s/version = "\(.*\)"/\1/p}' Cargo.toml)
rm -rf "$out/app"
cp -r tizen/app "$out/app"
cp "$out/core.wasm" "$out/app/"
cargo run -q --locked -p ipanatv-core --example licences -- wasm32-wasip1 ipanatv-tizen "$out/app/licences.txt"
sed -i "s/VERSION/$version/" "$out/app/config.xml"
echo "{\"version\": \"$version\"}" > "$out/app/version.json"
file=$PWD/$out/IPanaTV-Samsung-$version.wgt
[[ $out = /* ]] && file=$out/IPanaTV-Samsung-$version.wgt
rm -f "$file"
(cd "$out/app" && zip -qrX9 "$file" .)
ls -l "$file"
