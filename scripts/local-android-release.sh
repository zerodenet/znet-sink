#!/usr/bin/env bash
# Internal driver; the Python release entry owns the lock, concurrency and cache.
set -euo pipefail
out=${RUNNER_TEMP:?}
exec >"$out/run.log" 2>&1
trap 'echo $? >"$out/run.rc"' EXIT
mark() { echo "$SECONDS $1" | tee -a "$out/seconds"; }
entry=(python3 scripts/local-android-release.py)
export ZNET_RELEASE_SYMBOLS="$ZNET_RELEASE_CACHE/native-symbols"
app=src-tauri/gen/android/app
triple=aarch64-linux-android
abi=arm64-v8a
: "${ZNET_PRODUCT_FEATURES:?}" "${ZNET_MOBILE_RUNTIME_FEATURES:?}" "${CARGO_TARGET_DIR:?}"
unset ZNET_ANDROID_DEBUG_TARGET ZNET_DEBUG_STATE_PARENT CARGO_PROFILE_DEV_DEBUG
if [[ -n ${RUSTFLAGS:-}${CARGO_ENCODED_RUSTFLAGS:-}${!CARGO_PROFILE_RELEASE_@}${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:-} ]]; then
  echo 'Unexpected release overrides' >&2
  exit 2
fi
mkdir -p "$HOME" "$ANDROID_USER_HOME" "$GRADLE_USER_HOME/init.d"
test ! -e "$ANDROID_USER_HOME/debug.keystore"
export PATH="$ANDROID_HOME/build-tools/35.0.0:$PATH"
source scripts/android-plugin-toolchain.sh
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
mark start
df -h /
test "$(df -k / | tail -1 | awk '{print $4}')" -gt 8388608
sha256sum pnpm-lock.yaml src-tauri/{Cargo.lock,tauri.android.conf.json,gen/android/app/build.gradle.kts,crates/mobile-runtime/Cargo.lock} >"$out/locks"
node -v; pnpm -v; cargo -V; rustc -vV; java -version; llvm-strip --version
printf 'features: %s / %s\n' "$ZNET_PRODUCT_FEATURES" "$ZNET_MOBILE_RUNTIME_FEATURES"

# Explicit empty option lists select the baseline on a separate target.
source scripts/android-release-args.sh
args() {
  local -a options
  read -r -a options <<<"$2"
  # Bash 3 treats an empty array as unset under nounset.
  android_release_args "$1" "$triple" release ${options[@]+"${options[@]}"}
}
# Keep our binding outside Cargo's directory. Cargo must create its own
# child (and deletion protection tag), never adopt a pre-populated mount.
root=$CARGO_TARGET_DIR
export CARGO_TARGET_DIR="$root/cargo"
args mr "${ZNET_MR_ARGS-aps2}"
mr=(cargo rustc --lib --manifest-path src-tauri/crates/mobile-runtime/Cargo.toml
    --release --target "$triple" --target-dir "$CARGO_TARGET_DIR" --features "$ZNET_MOBILE_RUNTIME_FEATURES"
    "${android_cargo_args[@]}" -- "${android_rustc_args[@]}")
args gui "${ZNET_GUI_ARGS-one aps2}"
gui=("${entry[@]}" tauri "${android_cargo_args[@]}")
declare -p mr gui

# Keep full provenance separate from the narrower native compatibility key.
mkdir -p "$root"
binding="$root/.local-release-inputs"
snapshot() {
  "${entry[@]}" sources "$out/$1native-inputs" >"$out/$1inputs.json"
  {
    declare -p mr gui
    printf '%s\n' "$ZNET_PRODUCT_FEATURES" "${ZNET_PRODUCT:-}" "$PWD" "$ANDROID_NDK_HOME"
    rustc -vV; cargo -V; java -version 2>&1; llvm-strip --version
    sha256sum "$ANDROID_NDK_HOME/source.properties" "$(command -v node)" "$(command -v pnpm)" \
      "$(command -v cargo)" "$(command -v rustc)" "$(command -v java)" "$(command -v llvm-strip)" \
      "$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER" "$CXX_aarch64_linux_android" "$AR_aarch64_linux_android"
  } >>"$out/$1native-inputs"
}
snapshot ''
cat "$out/inputs.json"
receipt="$root/.local-release-gui"
lib="$CARGO_TARGET_DIR/$triple/release/libgui_lib.so"
fresh=0
test ! -L "$CARGO_TARGET_DIR"
if [[ -f $binding ]]; then
  cmp "$binding" "$out/native-inputs" || { echo 'Use a fresh target for changed inputs' >&2; exit 2; }
else
  test -z "$(ls -A "$root")" || { echo 'Unidentified Cargo target' >&2; exit 2; }
  cp "$out/native-inputs" "$binding"
  fresh=1
fi

pnpm install --offline --frozen-lockfile --store-dir "$npm_config_store_dir"
mark install
pnpm test:release-version
mark release-version
pnpm test:licenses
mark license-tests
"${entry[@]}" frontend
mark frontend
cp scripts/license-gradle.init.gradle "$GRADLE_USER_HOME/init.d/license-gradle.init.gradle"
# Tauri launches Gradle itself. Apply offline mode and the same job cap there.
cat >"$GRADLE_USER_HOME/init.d/local-release.gradle" <<'GRADLE'
gradle.startParameter.offline = true
gradle.startParameter.maxWorkerCount = System.getenv('CARGO_BUILD_JOBS').toInteger()
println "Local release offline workers: ${gradle.startParameter.maxWorkerCount}"
GRADLE
node scripts/license-rust.mjs --target "$triple" --profile release \
  --features "$ZNET_PRODUCT_FEATURES" --extra-manifest src-tauri/crates/mobile-runtime/Cargo.toml \
  --extra-features "$ZNET_MOBILE_RUNTIME_FEATURES" --output "$out/rust-license.json"
# build.rs watches both the path and mtime. Keep fresh evidence per run,
# but do not trigger a GUI relink for an identical license inventory.
export ZNET_LICENSE_INVENTORY="$ZNET_RELEASE_CACHE/rust-license.json" ZNET_REQUIRE_LICENSE_INVENTORY=1
if ! cmp -s "$out/rust-license.json" "$ZNET_LICENSE_INVENTORY"; then
  cp "$out/rust-license.json" "$ZNET_LICENSE_INVENTORY.tmp"
  mv "$ZNET_LICENSE_INVENTORY.tmp" "$ZNET_LICENSE_INVENTORY"
fi
cmp "$out/rust-license.json" "$ZNET_LICENSE_INVENTORY"
export TAURI_ZNET_LICENSE_INVENTORY="$ZNET_LICENSE_INVENTORY" TAURI_ZNET_REQUIRE_LICENSE_INVENTORY=1
export ZNET_LICENSE_FRONTEND="$PWD/build/license-inventory.frontend.json"
export ORG_GRADLE_PROJECT_znetLicenseMergeScript="$PWD/scripts/license-native-merge.mjs"
export ORG_GRADLE_PROJECT_znetLicenseCargoInventory="$ZNET_LICENSE_INVENTORY"
export ORG_GRADLE_PROJECT_znetLicenseFrontendInventory="$ZNET_LICENSE_FRONTEND"
export ORG_GRADLE_PROJECT_znetLicenseMaterialsCache="$PWD/resources/licenses/authoritative-materials.json"
mark rust-license

# A failed build can leave partial artifacts. Restore compatibility only
# after rechecking the inputs; a hard interruption leaves an unbound target.
restore_binding() {
  snapshot final-
  cmp "$out/inputs.json" "$out/final-inputs.json"
  cmp "$out/native-inputs" "$out/final-native-inputs"
  cmp "$binding.pending" "$out/native-inputs"
  mv "$binding.pending" "$binding"
}
snapshot pre-
cmp "$out/inputs.json" "$out/pre-inputs.json"
cmp "$out/native-inputs" "$out/pre-native-inputs"
mv "$binding" "$binding.pending"
trap 'rc=$?; echo "$rc" >"$out/run.rc"; restore_binding' EXIT
"${mr[@]}" 2>&1 | tee "$out/mobile-runtime-build.log"
runtime=libznet_mobile_runtime.so
jni="$app/src/main/jniLibs/$abi"
mkdir -p "$jni"
cp --remove-destination "$CARGO_TARGET_DIR/$triple/release/$runtime" "$jni/$runtime"
mark runtime
apk="$app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk"
rm -f "$apk"
gui_inputs() {
  local dist
  dist=$("${entry[@]}" dist)
  grep -Ex "[0-9a-f]{64}:$dist" "$ZNET_RELEASE_CACHE/frontend.sha256"
  cat "$out/inputs.json"
  sha256sum <"$ZNET_LICENSE_INVENTORY"
}
gui_inputs >"$out/gui-inputs"
gui_receipt() {
  cat "$out/gui-inputs"
  sha256sum "$lib"
}
if [[ $fresh == 0 ]] && ! { test -s "$lib" && gui_receipt | cmp -s "$receipt" -; }; then
  # Force both build.rs (Git identity) and generate_context! (dist bytes)
  # even on restored mtimes. Do not clean MR or dependency packages.
  rm -f "$receipt"
  cargo clean --frozen --manifest-path src-tauri/Cargo.toml -p gui --release \
    --target "$triple" --target-dir "$CARGO_TARGET_DIR"
  test ! -e "$lib"
fi
rm -f "$receipt"
"${gui[@]}" 2>&1 | tee "$out/unsigned-build.log"
test -s "$lib"
mark tauri
sha256sum -c "$out/locks"
python3 scripts/verify-unsigned-android-apk.py "$apk" --symbols "$ZNET_RELEASE_SYMBOLS/universalRelease" \
  | tee "$out/unsigned-verification.json"
node scripts/license-artifact.mjs --apk "$apk" --frontend "$ZNET_LICENSE_FRONTEND" \
  --output "$out/license-inventory.actual.json" --receipt "$out/license-artifact-receipt.json"
aapt dump badging "$apk" >"$out/package-badging.txt"
aapt dump xmltree "$apk" AndroidManifest.xml >"$out/package-manifest.txt"
mark unsigned-license
zipalign -c -P 16 4 "$apk"
if apksigner verify --verbose "$apk" >"$out/signature.log" 2>&1; then exit 80; else echo $? >"$out/signature.rc"; fi
grep -Ei 'missing META-INF/MANIFEST.MF|no signatures|not signed' "$out/signature.log"
(cd src-tauri/gen/android && ./gradlew --offline --no-daemon :app:testUniversalReleaseUnitTest :znet-native-io:testReleaseUnitTest)
mark unit
python3 scripts/audit-local-android-release.py "$apk"
mark audit
cmp "$out/rust-license.json" "$ZNET_LICENSE_INVENTORY"
test ! -e "$ANDROID_USER_HOME/debug.keystore"
gui_inputs >"$out/final-gui-inputs"
cmp "$out/gui-inputs" "$out/final-gui-inputs"
trap 'echo $? >"$out/run.rc"' EXIT
restore_binding
cp "$apk" "$out/"
sha256sum "$out/${apk##*/}"
gui_receipt >"$receipt"
mark complete
