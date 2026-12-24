#!/usr/bin/env bash
# Builds the Rust core for iPhone and simulator, with its Swift bindings, into app/Generated.
# A static library needs no Apple linker, so this runs on Linux as well as on a Mac.
set -euo pipefail
cd "$(dirname "$0")/.."

out=app/Generated
rm -rf "$out"

for pair in aarch64-apple-ios:iphoneos aarch64-apple-ios-sim:iphonesimulator \
  x86_64-apple-ios:iphonesimulator-intel; do
  target=${pair%%:*}
  mkdir -p "$out/${pair##*:}"
  cargo rustc --locked -p mapache-ffi --lib --release --target "$target" --crate-type staticlib
  cp "target/$target/release/libmapache_ffi.a" "$out/${pair##*:}/"
done

cargo build --locked -p mapache-ffi --features bindgen
library=target/debug/libmapache_ffi.so
[ -f "$library" ] || library=${library%.so}.dylib
bindgen=target/debug/uniffi-bindgen
"$bindgen" --swift-sources "$library" "$out"
"$bindgen" --headers "$library" "$out"
"$bindgen" --modulemap --module-name mapache_ffiFFI --modulemap-filename module.modulemap "$library" "$out"
