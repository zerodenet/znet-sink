#!/usr/bin/env bash
# Installable development host only. Never retain a development signing key.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
root="$PWD"
target="${ZNET_ANDROID_DEBUG_TARGET:-aarch64}"
target_spec=$(node scripts/android-build-target.mjs "$target")
read -r rust_target expected_abi gradle_arch <<< "$target_spec"
if test -e android-debug-host-evidence; then
  echo 'Move the previous android-debug-host-evidence directory before a new run; stale success evidence must not be reused.' >&2
  exit 1
fi
state=$(mktemp -d "${ZNET_DEBUG_STATE_PARENT:-${RUNNER_TEMP:-/tmp}}/znet-debug.XXXXXXXX")
trap 'rm -rf -- "$state"' EXIT
export ANDROID_USER_HOME="$state/android-user"
# AGP rejects multiple preference-location variables pointing at different paths.
# The explicit Debug storeFile and this one current SDK location own all state.
unset ANDROID_SDK_HOME ANDROID_PREFS_ROOT
export GRADLE_USER_HOME="$state/gradle"
mkdir -p "$ANDROID_USER_HOME" "$GRADLE_USER_HOME" android-debug-host-evidence
printf '%s\n' 'org.gradle.daemon=false' > "$GRADLE_USER_HOME/gradle.properties"
# A fresh private Gradle home must not silently reuse any user's signing state.
export CARGO_INCREMENTAL=0
export PYTHONDONTWRITEBYTECODE=1
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export CARGO_PROFILE_DEV_DEBUG=0
export ZNET_PRODUCT_FEATURES="${ZNET_PRODUCT_FEATURES:-tool-dns,tool-route,tool-node-probe}"
: "${ANDROID_HOME:?Android SDK required}"
: "${ANDROID_NDK_HOME:?Pinned Android NDK required}"
source scripts/android-plugin-toolchain.sh
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CARGO_TARGET_I686_LINUX_ANDROID_LINKER="$CC_i686_linux_android"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$CC_armv7_linux_androideabi"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$CC_x86_64_linux_android"
# Global Rust flags override both Tauri's target flags and the GUI Build ID flag.
if test "${RUSTFLAGS+set}" = set || test "${CARGO_ENCODED_RUSTFLAGS+set}" = set; then
  echo 'Unset RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS; they override Android target linker flags' >&2
  exit 1
fi
build_id_link_arg='link-arg=-Wl,--build-id=sha1'
page_size_link_arg='link-arg=-Wl,-z,max-page-size=16384'
: "${JAVA_HOME:?JDK required}"
test -x "$JAVA_HOME/bin/java"
test -x "$JAVA_HOME/bin/javac"
test -x "$JAVA_HOME/bin/keytool"
"$JAVA_HOME/bin/java" -version
grep -Eq '^Pkg.Revision[[:space:]]*=[[:space:]]*27\.3\.13750724[[:space:]]*$' "$ANDROID_NDK_HOME/source.properties"
tools="$ANDROID_HOME/build-tools/35.0.0"
test -x "$tools/apksigner"
test -x "$tools/aapt"
test -d "$ANDROID_HOME/platforms/android-36"
if test ! -f "$root/../core/Cargo.toml"; then
  echo 'Missing sibling Zero Core checkout at ../core/Cargo.toml; check out Zero Core beside znet-sink before building the Android Debug host.' >&2
  exit 1
fi
MOBILE_RUNTIME_FEATURES="${ZNET_MOBILE_RUNTIME_FEATURES:-socks5,http,mixed,vless,hysteria2,shadowsocks,trojan,vmess,mieru,dns,wireguard}"
python3 scripts/test-debug-android-apk.py 2>&1 | tee android-debug-host-evidence/verifier-tests.log
pnpm test:licenses 2>&1 | tee android-debug-host-evidence/license-tests.log
ZNET_MOBILE_ONLY=1 pnpm build 2>&1 | tee android-debug-host-evidence/frontend-build.log
node scripts/license-rust.mjs \
  --target "$rust_target" \
  --profile debug \
  --features "$ZNET_PRODUCT_FEATURES" \
  --extra-manifest src-tauri/crates/mobile-runtime/Cargo.toml \
  --extra-features "$MOBILE_RUNTIME_FEATURES" \
  --output "$state/rust-license.json"
export ZNET_LICENSE_INVENTORY="$state/rust-license.json"
export ZNET_REQUIRE_LICENSE_INVENTORY=1
export TAURI_ZNET_LICENSE_INVENTORY="$ZNET_LICENSE_INVENTORY"
export TAURI_ZNET_REQUIRE_LICENSE_INVENTORY="$ZNET_REQUIRE_LICENSE_INVENTORY"
export ZNET_LICENSE_FRONTEND="$root/build/license-inventory.frontend.json"
export ORG_GRADLE_PROJECT_znetLicenseMergeScript="$root/scripts/license-native-merge.mjs"
export ORG_GRADLE_PROJECT_znetLicenseCargoInventory="$ZNET_LICENSE_INVENTORY"
export ORG_GRADLE_PROJECT_znetLicenseFrontendInventory="$ZNET_LICENSE_FRONTEND"
export ORG_GRADLE_PROJECT_znetLicenseMaterialsCache="$root/resources/licenses/authoritative-materials.json"
export ORG_GRADLE_PROJECT_znetLicenseConfiguration=universalDebugRuntimeClasspath
export ORG_GRADLE_PROJECT_znetLicenseTarget="$rust_target"
# Retain the same explicit selection for the subsequent standalone unit-test
# Gradle invocation, after the Tauri build process has exited.
export ORG_GRADLE_PROJECT_abiList="$expected_abi"
export ORG_GRADLE_PROJECT_archList="$gradle_arch"
export ORG_GRADLE_PROJECT_targetList="$target"
node scripts/install-license-android-hook.mjs
test ! -e "$ANDROID_USER_HOME/debug.keystore"
# Build the isolated embedded Zero Core mobile runtime (.so) for the target ABI
# without touching desktop src-tauri/Cargo.lock.
if test -n "${ZNET_ANDROID_DEBUG_PREBUILT_MOBILE_RUNTIME_SO:-}"; then
  mobile_runtime_so="$ZNET_ANDROID_DEBUG_PREBUILT_MOBILE_RUNTIME_SO"
  printf 'Using prebuilt mobile runtime: %s\n' "$mobile_runtime_so" | tee android-debug-host-evidence/mobile-runtime-build.log
else
  mobile_runtime_target_dir="${CARGO_TARGET_DIR:-$root/src-tauri/crates/mobile-runtime/target}"
  cargo rustc --lib \
    --manifest-path src-tauri/crates/mobile-runtime/Cargo.toml \
    --locked \
    --release \
    --target "$rust_target" \
    --target-dir "$mobile_runtime_target_dir" \
    --features "$MOBILE_RUNTIME_FEATURES" \
    -- -C "$build_id_link_arg" -C "$page_size_link_arg" \
    2>&1 | tee android-debug-host-evidence/mobile-runtime-build.log
  mobile_runtime_so="$mobile_runtime_target_dir/$rust_target/release/libznet_mobile_runtime.so"
fi
test -f "$mobile_runtime_so"
# Archive unstripped runtime symbols outside the APK keyed by ELF Build ID,
# then strip non-LOAD .symtab/.strtab from the staged .so while preserving
# .dynsym, DT_NEEDED, .eh_frame, and Build ID.
ndk_llvm_bin="$(dirname "$CC_aarch64_linux_android")"
llvm_objcopy="$ndk_llvm_bin/llvm-objcopy"
llvm_strip="$ndk_llvm_bin/llvm-strip"
llvm_readelf="$ndk_llvm_bin/llvm-readelf"
test -x "$llvm_objcopy"
test -x "$llvm_strip"
test -x "$llvm_readelf"
require_elf_build_id() {
  local id
  id="$("$llvm_readelf" --notes "$1" | awk '/Build ID:/ && !seen {print $3; seen=1}')" || return 1
  case "$id" in
    ''|*[!0-9a-f]*)
      printf 'Missing GNU Build ID in %s; relink with -C %s\n' "$1" "$build_id_link_arg" >&2
      return 1
      ;;
  esac
  printf '%s\n' "$id"
}
archive_elf_symbols() {
  local source="$1" name="$2" id directory archive
  id="$(require_elf_build_id "$source")" || return 1
  directory="android-debug-host-evidence/debug-symbols/$expected_abi/$id"
  archive="$directory/$name.debug"
  mkdir -p "$directory" || return 1
  "$llvm_objcopy" --only-keep-debug "$source" "$archive" || return 1
  if test "$(require_elf_build_id "$archive")" != "$id"; then
    printf 'Symbol archive Build ID does not match %s\n' "$source" >&2
    return 1
  fi
  printf '%s\n' "$id"
}
runtime_build_id="$(archive_elf_symbols "$mobile_runtime_so" libznet_mobile_runtime.so)"
jni_libs_dir="src-tauri/gen/android/app/src/main/jniLibs"
mkdir -p "$jni_libs_dir/$expected_abi"
# Remove only this script's stale libznet_mobile_runtime.so from non-target ABI
# directories (never recursively delete whole sibling ABI directories), and
# prune a non-target directory only if it becomes empty.
for existing_abi_dir in "$jni_libs_dir"/*; do
  if test -d "$existing_abi_dir" && test "$(basename "$existing_abi_dir")" != "$expected_abi"; then
    rm -f -- "$existing_abi_dir/libznet_mobile_runtime.so"
    rmdir -- "$existing_abi_dir" 2>/dev/null || true
  fi
done
staged_runtime="$jni_libs_dir/$expected_abi/libznet_mobile_runtime.so"
cp -f "$mobile_runtime_so" "$staged_runtime"
"$llvm_strip" --strip-unneeded --keep-section=.note.gnu.build-id "$staged_runtime"
if test "$(require_elf_build_id "$staged_runtime")" != "$runtime_build_id"; then
  echo 'Runtime Build ID changed during stripping' >&2
  exit 1
fi
# Build the packaged frontend, not a dev-server client. Keep the base Tauri/JNI
# namespace; Gradle supplies the separate Android .debug application identity.
# Apply the size optimization to the GUI subprocess only. Keep the dev
# profile's debug assertions, overflow checks, and panic/unwind semantics.
gui_opt_level="${ZNET_ANDROID_DEBUG_GUI_OPT_LEVEL:-z}"
case "$gui_opt_level" in 0|1|2|s|z) ;; *) echo 'Unsupported GUI opt level (use 0, 1, 2, s or z)' >&2; exit 1 ;; esac
gui_lto="${ZNET_ANDROID_DEBUG_GUI_LTO:-fat}"
case "$gui_lto" in off|false|thin|fat) ;; *) echo 'Unsupported GUI LTO mode (use off, false, thin or fat)' >&2; exit 1 ;; esac
gui_cgu="${ZNET_ANDROID_DEBUG_GUI_CODEGEN_UNITS:-1}"
case "$gui_cgu" in ''|*[!0-9]*|0) echo 'Unsupported GUI codegen-units (positive integer required)' >&2; exit 1 ;; esac
printf 'GUI dev opt-level=%s lto=%s codegen-units=%s debug-assertions=true overflow-checks=true\n' "$gui_opt_level" "$gui_lto" "$gui_cgu" | tee android-debug-host-evidence/debug-build.log
# Cargo keeps the symbols in its original ELF; AGP strips the copy it packages.
# Tauri sets per-triple rustflags. A matching Cargo cfg entry joins its flags.
gui_link_config="target.\"cfg(target_os = \\\"android\\\")\".rustflags=[\"-C$build_id_link_arg\",\"-C$page_size_link_arg\"]"
gui_target_dir=$(cargo metadata --manifest-path src-tauri/Cargo.toml --locked --no-deps --format-version 1 \
  | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
build_gui() {
  CARGO_PROFILE_DEV_OPT_LEVEL="$gui_opt_level" \
  CARGO_PROFILE_DEV_LTO="$gui_lto" \
  CARGO_PROFILE_DEV_CODEGEN_UNITS="$gui_cgu" \
  CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=true \
  CARGO_PROFILE_DEV_OVERFLOW_CHECKS=true \
  CARGO_PROFILE_DEV_STRIP=none \
  pnpm tauri android build --debug --apk --target "$target" --ci --config '{"build":{"beforeBuildCommand":"","devUrl":null}}' -- --locked --config "$gui_link_config"
}

# Maven Central can return HTTP 429 to shared CI runners. Retry only rate-limit
# failures with exponential backoff plus jitter; compile and test failures stop.
retry_gradle_rate_limit() {
  local log="$1"
  local evidence_log="$2"
  shift 2
  local max_attempts="${ZNET_GRADLE_RETRY_ATTEMPTS:-8}"
  local attempt=1
  local wait_seconds base_seconds
  while true; do
    if "$@" 2>&1 | tee "$log" | tee -a "$evidence_log"; then
      return 0
    fi
    if (( attempt >= max_attempts )) || ! grep -Eq 'Received status code 429 from server|status code 429|Too Many Requests' "$log"; then
      return 1
    fi
    base_seconds=$((30 * (1 << (attempt - 1))))
    if (( base_seconds > 180 )); then base_seconds=180; fi
    wait_seconds=$((base_seconds + RANDOM % 20))
    if (( wait_seconds > 180 )); then wait_seconds=180; fi
    echo "Gradle dependency download rate limited (attempt ${attempt}/${max_attempts}). Retrying in ${wait_seconds}s." >&2
    sleep "$wait_seconds"
    attempt=$((attempt + 1))
  done
}

retry_gradle_rate_limit "$state/gui-attempt.log" android-debug-host-evidence/debug-build.log build_gui
gui_build_id="$(archive_elf_symbols "$gui_target_dir/$rust_target/debug/libgui_lib.so" libgui_lib.so)"
"$llvm_readelf" --sections --wide "android-debug-host-evidence/debug-symbols/$expected_abi/$gui_build_id/libgui_lib.so.debug" \
  | awk '/[[:space:]]\.symtab[[:space:]]/ {found=1} END {exit !found}' \
  || { echo 'GUI debug archive does not contain a symbol table' >&2; exit 1; }
test -f "$ANDROID_USER_HOME/debug.keystore"
# The app Gradle file owns the authorized packaging switch; it may be edited.
git diff --exit-code -- src-tauri/Cargo.lock src-tauri/tauri.android.conf.json
kernel_version=$(awk '/^\[workspace.package\]/{found=1} found && /^version = "/ {print $3; exit}' ../core/Cargo.toml | tr -d '"')
test -n "$kernel_version"
kernel_code=$(git -C ../core log -1 --format=%ct)
kernel_built_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
kernel_dir="src-tauri/gen/android/kernel/src/main/jniLibs/$expected_abi"
mkdir -p "$kernel_dir"
cp "$staged_runtime" "$kernel_dir/libznet_mobile_runtime.so"
run_host_tests() {
  (
    cd src-tauri/gen/android
    ./gradlew :kernel:assembleDebug -PkernelAbi="$expected_abi" -PkernelVersion="$kernel_version" \
      -PkernelCode="$kernel_code" -PkernelBuiltAt="$kernel_built_at" -PkernelBuild="plugin-$runtime_build_id" \
      :app:testUniversalDebugUnitTest :znet-native-io:testDebugUnitTest --no-daemon
  )
}
retry_gradle_rate_limit "$state/host-tests-attempt.log" android-debug-host-evidence/host-tests.log run_host_tests
cp -R src-tauri/gen/android/app/build/test-results android-debug-host-evidence/host-test-results
apk=src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
for library in libznet_mobile_runtime.so libgui_lib.so; do
  unzip -p "$apk" "lib/$expected_abi/$library" > "$state/$library"
  packaged_build_id="$(require_elf_build_id "$state/$library")"
  case "$library" in
    libznet_mobile_runtime.so) expected_build_id="$runtime_build_id" ;;
    libgui_lib.so) expected_build_id="$gui_build_id" ;;
  esac
  if test "$packaged_build_id" != "$expected_build_id"; then
    printf 'Packaged %s Build ID does not match its symbol archive\n' "$library" >&2
    exit 1
  fi
  if test "$library" = libgui_lib.so && "$llvm_readelf" --sections --wide "$state/$library" \
    | awk '/[[:space:]]\.symtab[[:space:]]/ {found=1} END {exit !found}'; then
    echo 'Gradle packaged an unstripped GUI library instead of the stripped copy' >&2
    exit 1
  fi
  printf '%s %s\n' "$library" "$packaged_build_id"
done | tee android-debug-host-evidence/elf-build-ids.txt
python3 scripts/verify-debug-android-apk.py "$apk" --build-tools "$tools" --expected-commit "$(git rev-parse HEAD)" --expected-abi "$expected_abi" --receipt android-debug-host-evidence/debug-verification.json
keytool -exportcert -alias androiddebugkey -storepass android -keystore "$ANDROID_USER_HOME/debug.keystore" -file "$state/development-certificate.der" > /dev/null
python3 - "$state/development-certificate.der" android-debug-host-evidence/debug-verification.json <<'PY'
import hashlib, json, pathlib, sys
certificate = hashlib.sha256(pathlib.Path(sys.argv[1]).read_bytes()).hexdigest()
receipt = json.loads(pathlib.Path(sys.argv[2]).read_text())
assert certificate == receipt['signature']['certificateSha256'], 'APK signer differs from this build development key'
pathlib.Path('android-debug-host-evidence/development-certificate.sha256').write_text(certificate + '\n')
PY
node scripts/license-artifact.mjs --apk "$apk" --profile debug --frontend build/license-inventory.frontend.json --output android-debug-host-evidence/license-inventory.actual.json --receipt android-debug-host-evidence/license-artifact-receipt.json
"$tools/aapt" dump badging "$apk" > android-debug-host-evidence/package-badging.txt
cp "$apk" android-debug-host-evidence/
plugin=src-tauri/gen/android/kernel/build/outputs/apk/debug/kernel-debug.apk
"$tools/apksigner" verify --verbose --print-certs "$plugin" > android-debug-host-evidence/plugin-signer.txt
grep -Fx "Signer #1 certificate SHA-256 digest: $(cat android-debug-host-evidence/development-certificate.sha256)" android-debug-host-evidence/plugin-signer.txt
"$tools/aapt" dump badging "$plugin" > android-debug-host-evidence/plugin-badging.txt
grep -F "package: name='org.zerodenet.znetsink.kernel.debug'" android-debug-host-evidence/plugin-badging.txt
grep -Fx "targetSdkVersion:'36'" android-debug-host-evidence/plugin-badging.txt
"$tools/zipalign" -c -P 16 4 "$plugin"
unzip -p "$plugin" "lib/$expected_abi/libznet_mobile_runtime.so" | cmp - "$staged_runtime"
cp "$plugin" android-debug-host-evidence/znet-kernel-plugin-debug.apk
(cd android-debug-host-evidence && sha256sum app-universal-debug.apk znet-kernel-plugin-debug.apk > SHA256SUMS)
# EXIT trap removes the only development keystore, even if any check failed.
