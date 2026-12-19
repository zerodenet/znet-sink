# Android application host

This is the generated Tauri Android application, retained as reviewable source.
It includes the actual native document plugin through Cargo/Tauri mobile plugin
metadata. Generated plugin bindings, private machine paths and build products
remain ignored. Android minimum SDK is 24; the arm64 build covers the Galaxy S8
CPU architecture, while Galaxy S8 operation still requires device acceptance.

The activity applies native system-bar/cutout/keyboard insets and dispatches
cancelable `mobile:back` to the host shell before exiting a root page. A visible
keyboard is hidden before navigating. Closing the UI does not issue a VPN stop
command or own any future native runtime service. Device
behavior, including Samsung keyboard/gesture combinations, remains unvalidated.

Gradle leaves Release APKs unsigned. See the [Release signing contract](#release-signing-contract)
for the separate signing step. The Debug helper builds the host and kernel plugin
with the same temporary development key and the `.debug` application ID suffix.
It deletes the key on exit. A subsequent build may require reinstalling both
packages. A successful build alone does not establish VPN forwarding on a device.

Use a JDK (17 or 21), SDK platform 36, build tools 35.0.0, NDK 27.3.13750724,
aarch64-linux-android Rust target and the repository's locked pnpm dependencies:

```sh
pnpm tauri android build --apk --target aarch64 --ci
python3 scripts/verify-unsigned-android-apk.py \
  src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk
```

The CLI builds frontend assets and the actual Rust mobile entry point, supplies
its plugin projects, then invokes the Gradle Release variant. Avoid re-running
`android init` over reviewed host changes: it regenerates project files. The
Gradle wrapper has the official 8.14.3 distribution SHA-256 pinned. Private
profiles are excluded from Android backup. The generic file-opening provider
is confined to native document staging; the document plugin's own provider
adds byte budgets, read-only grants, expiry checks and native cleanup.

Debug and Release sideload APKs compress JNI libraries by default. Android
extracts these libraries at install time, trading disk space for smaller APKs.
For Play AAB builds, pass `-PznetUncompressedJni=true` to Gradle or set
`ORG_GRADLE_PROJECT_znetUncompressedJni=true` for the Tauri CLI. Both channels
still require 16 KiB-aligned ELF LOAD segments in both Rust libraries; use the
linker flags in `scripts/build-android-debug.sh` or `android-unsigned-host.yml`.

`android-unsigned-host.yml` rebuilds this actual host and verifies package
contents, minimum SDK and absence of v1/v2/v3 signing entries. It neither
installs the APK nor creates signing credentials, runs a device/emulator, or
claims VPN/data-plane validation.

The frontend currently targets Chromium 111 or newer. API 24 alone does not
prove WebView compatibility. Before Wry loads the application URL, the host
checks the active WebView UA; old or unidentified engines have JavaScript
disabled and show a native, scrollable explanation. It offers the actual
WebViewCompat-discovered provider's application details, an explicit recheck and
UI close. It does not guess a package name or grant permissions. Provider
updates may require the OS to restart the app. Original Galaxy S8 firmware and
actual provider-update behavior remain unvalidated.

For the installable development host and USB/Chrome inspection procedure, see
[the Debug guide](../../../../docs/gui/android-debug-usb-v0.0.3.md).

## Release signing contract

The following is the contract for a protected Release job. The unsigned host
workflow and temporary Debug packaging jobs do not perform these steps.

1. Build the host (`:app`, `org.zerodenet.znetsink`) at the approved client
   tag. For the plugin (`:kernel`, `org.zerodenet.znetsink.kernel`), record the
   packaging commit and the exact Core tag and SHA. Stage that Core build's
   `libznet_mobile_runtime.so` in `kernel/src/main/jniLibs/arm64-v8a/` relative
   to this directory. Build from a clean staging directory with the Android
   toolchain and Tauri plugin bindings prepared as above.
2. From this directory run the command below with the Core version **without**
   the leading `v`, a monotonically increasing integer version code, UTC build
   time and the library's ELF Build ID. The manifest must declare
   `znet.contract=1`, the target ABI and a nonempty build identifier.
   Check the archive contains `lib/arm64-v8a/libznet_mobile_runtime.so` and
   that its runtime version matches the plugin version.

   ```sh
   ./gradlew :kernel:assembleRelease -PkernelAbi=arm64-v8a \
     -PkernelVersion="${CORE_VERSION:?}" -PkernelCode="${KERNEL_VERSION_CODE:?}" \
     -PkernelBuiltAt="${BUILD_UTC:?}" -PkernelBuild="plugin-${ELF_BUILD_ID:?}"
   ```

3. Sign **both** aligned unsigned APKs with the same Android application signing
   key, including independent plugin updates. Mount the private keystore outside
   the checkout at `ANDROID_KEYSTORE_PATH`. Inject `ANDROID_KEY_ALIAS`,
   `ANDROID_KEYSTORE_PASSWORD` and `ANDROID_KEY_PASSWORD` through the protected
   signing environment. Pin `ANDROID_SIGNER_SHA256` to the approved host
   certificate's lowercase 64-digit hex digest. Never log or upload credentials,
   enable shell tracing, or fall back to temporary keys. Remove temporary
   signing material on exit. Example for each input/output pair in Bash with
   Android Build Tools on PATH and a fresh output directory:

   ```bash
   set -euo pipefail
   apksigner sign --ks "${ANDROID_KEYSTORE_PATH:?}" --ks-key-alias "${ANDROID_KEY_ALIAS:?}" \
     --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
     --v4-signing-enabled false --out "${SIGNED_APK:?}" "${UNSIGNED_APK:?}"
   zipalign -c -P 16 4 "$SIGNED_APK"
   certs=$(apksigner verify --verbose --print-certs "$SIGNED_APK")
   signer=$(printf '%s\n' "$certs" | sed -n 's/^Signer #[0-9]* certificate SHA-256 digest: //p')
   [[ ${ANDROID_SIGNER_SHA256:?} =~ ^[0-9a-f]{64}$ && "$signer" == "$ANDROID_SIGNER_SHA256" ]]
   sha256sum "$SIGNED_APK"
   ```

4. Publish the signed host on `zerodenet/znet-sink` and the signed plugin on
   **`zerodenet/core`**, on the matching Core GitHub Release as exactly
   **`znet-kernel-plugin-arm64-v8a.apk`**. Other supported ABIs replace only
   `arm64-v8a`. The tag carries the version. Debug catalog assets use
   `znet-kernel-plugin-<abi>-debug.apk`. Local transfer names are not catalog
   asset names. Confirm the uploaded asset's size and GitHub `sha256:` digest
   against the final signed bytes, then check discovery on the intended channel,
   installation, switching and rollback on a device before promotion.

Keep a failed release in draft. The host checks package identity, contract,
ABI, version and current signing certificate set before accepting a plugin.
A matching download checksum alone cannot authorize a different signer.
