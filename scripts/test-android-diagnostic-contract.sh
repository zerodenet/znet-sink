#!/usr/bin/env bash
# Keep the GUI and embedded Core vendor/lock graphs isolated.
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
scratch=$(mktemp -d)
trap 'rm -f "$scratch/requests.json" "$scratch/bridge.log"; rmdir "$scratch"' EXIT
export ZNET_TEST_ANDROID_REQUESTS="$scratch/requests.json"
cargo test --locked --offline -p gui --lib generated_android_diagnostic_requests -- --test-threads=1
test -s "$ZNET_TEST_ANDROID_REQUESTS"
cargo test --locked --offline --manifest-path crates/mobile-runtime/Cargo.toml \
  --lib --all-features android_diagnostic_bridge_contract -- --test-threads=1 --nocapture \
  | tee "$scratch/bridge.log"
grep -Fq 'verified 30 generated Android requests' "$scratch/bridge.log"
