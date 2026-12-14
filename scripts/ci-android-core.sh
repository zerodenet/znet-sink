#!/usr/bin/env bash
# Build the same embedded runtime as the single-target Debug host.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/android-plugin-toolchain.sh
cc_var="CC_${RUST_TARGET//-/_}"
linker_var="CARGO_TARGET_${RUST_TARGET^^}_LINKER"
export "${linker_var//-/_}=${!cc_var}"
cargo rustc --lib --locked --release \
  --manifest-path src-tauri/crates/mobile-runtime/Cargo.toml \
  --target "$RUST_TARGET" --target-dir "$CARGO_TARGET_DIR" \
  --features "$ZNET_MOBILE_RUNTIME_FEATURES" \
  -- -C link-arg=-Wl,--build-id=sha1 -C link-arg=-Wl,-z,max-page-size=16384
runtime="$CARGO_TARGET_DIR/$RUST_TARGET/release/libznet_mobile_runtime.so"
test -s "$runtime"
echo "ZNET_ANDROID_DEBUG_PREBUILT_MOBILE_RUNTIME_SO=$runtime" >> "$GITHUB_ENV"
