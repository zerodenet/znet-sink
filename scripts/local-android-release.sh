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
"${entry[@]}" sources | tee "$out/inputs.json"
sha256sum pnpm-lock.yaml src-tauri/{Cargo.lock,tauri.android.conf.json,gen/android/app/build.gradle.kts,crates/mobile-runtime/Cargo.lock} >"$out/locks"
node -v; pnpm -v; cargo -V; rustc -vV; java -version; llvm-strip --version
printf 'features: %s / %s\n' "$ZNET_PRODUCT_FEATURES" "$ZNET_MOBILE_RUNTIME_FEATURES"

# S2's reviewed helper is optional. No flags are enabled implicitly.
args() {
  local -a options
  read -r -a options <<<"$2"
  if [[ -f scripts/android-release-args.sh ]]; then
    source scripts/android-release-args.sh
    android_release_args "$1" "$triple" release "${options[@]}"
  elif [[ -n $2 ]]; then
    echo 'Experiments require android-release-args.sh' >&2
    exit 2
  elif [[ $1 == mr ]]; then
    android_cargo_args=(--locked)
    android_rustc_args=(-C link-arg=-Wl,--build-id=sha1 -C link-arg=-Wl,-z,max-page-size=16384)
  else
    android_cargo_args=(--locked --config 'target."cfg(target_os = \"android\")".rustflags=["-Clink-arg=-Wl,--build-id=sha1","-Clink-arg=-Wl,-z,max-page-size=16384"]')
  fi
}
args mr "${ZNET_MR_ARGS:-}"
mr=(cargo rustc --lib --manifest-path src-tauri/crates/mobile-runtime/Cargo.toml
    --release --target "$triple" --target-dir "$CARGO_TARGET_DIR" --features "$ZNET_MOBILE_RUNTIME_FEATURES"
    "${android_cargo_args[@]}" -- "${android_rustc_args[@]}")
args gui "${ZNET_GUI_ARGS:-}"
gui=("${entry[@]}" tauri "${android_cargo_args[@]}")
declare -p mr gui

# Cargo freshness can depend on mtimes. Never reuse a populated native
# target across source/feature/experiment/toolchain changes, even when a
# restored checkout has older timestamps. A retry keeps the same binding.
mkdir -p "$CARGO_TARGET_DIR"
binding="$CARGO_TARGET_DIR/.local-release-inputs"
{
  cat "$out/inputs.json"
  declare -p mr gui
  printf '%s\n' "$ZNET_PRODUCT_FEATURES" "${ZNET_PRODUCT:-}" "$PWD" "$ANDROID_NDK_HOME"
  rustc -vV; cargo -V; java -version 2>&1; llvm-strip --version
  sha256sum "$ANDROID_NDK_HOME/source.properties" "$(command -v node)" "$(command -v pnpm)"
} >"$out/native-inputs"
if [[ -f $binding ]]; then
  cmp "$binding" "$out/native-inputs" || { echo 'Use a fresh target for changed inputs' >&2; exit 2; }
else
  test -z "$(ls -A "$CARGO_TARGET_DIR")" || { echo 'Unidentified Cargo target' >&2; exit 2; }
  cp "$out/native-inputs" "$binding"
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
export ZNET_LICENSE_INVENTORY="$out/rust-license.json" ZNET_REQUIRE_LICENSE_INVENTORY=1
export TAURI_ZNET_LICENSE_INVENTORY="$ZNET_LICENSE_INVENTORY" TAURI_ZNET_REQUIRE_LICENSE_INVENTORY=1
export ZNET_LICENSE_FRONTEND="$PWD/build/license-inventory.frontend.json"
export ORG_GRADLE_PROJECT_znetLicenseMergeScript="$PWD/scripts/license-native-merge.mjs"
export ORG_GRADLE_PROJECT_znetLicenseCargoInventory="$ZNET_LICENSE_INVENTORY"
export ORG_GRADLE_PROJECT_znetLicenseFrontendInventory="$ZNET_LICENSE_FRONTEND"
export ORG_GRADLE_PROJECT_znetLicenseMaterialsCache="$PWD/resources/licenses/authoritative-materials.json"
mark rust-license

"${mr[@]}" 2>&1 | tee "$out/mobile-runtime-build.log"
runtime=libznet_mobile_runtime.so
jni="$app/src/main/jniLibs/$abi"
mkdir -p "$jni"
cp --remove-destination "$CARGO_TARGET_DIR/$triple/release/$runtime" "$jni/$runtime"
mark runtime
apk="$app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk"
rm -f "$apk"
"${gui[@]}" 2>&1 | tee "$out/unsigned-build.log"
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
test ! -e "$ANDROID_USER_HOME/debug.keystore"
"${entry[@]}" sources >"$out/final-inputs.json"
cmp "$out/inputs.json" "$out/final-inputs.json"
cp "$apk" "$out/"
sha256sum "$out/${apk##*/}"
mark complete
