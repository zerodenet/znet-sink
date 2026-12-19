#!/usr/bin/env bash
# Source in Bash. Build arguments only; never export profile or rustflags.
# Release APKs: sign :app and :kernel with the same protected Android key.
# See src-tauri/gen/android/README.md#release-signing-contract for CI inputs
# and the zerodenet/core asset name (znet-kernel-plugin-arm64-v8a.apk).
# android_release_args gui|mr aarch64-linux-android release [experiment ...]
# Use android_cargo_args before Cargo's -- and android_rustc_args after it (MR).
android_release_args() {
  android_cargo_args=()
  android_rustc_args=()
  if [[ $# -lt 3 || ($1 != gui && $1 != mr) || $2 != aarch64-linux-android || $3 != release ]]; then
    echo 'Expected gui|mr aarch64-linux-android release' >&2
    return 2
  fi
  local library=$1 option seen=' ' flag
  shift 3
  local -a config=(--locked) links=(--build-id=sha1 -z,max-page-size=16384)
  for option in "$@"; do
    if [[ $seen == *" $option "* ]]; then
      echo 'Duplicate Android release experiment' >&2
      return 2
    fi
    seen+="$option "
    case "$library:$option" in
      gui:z) config+=(--config 'profile.release.opt-level="z"') ;;
      gui:fat) config+=(--config 'profile.release.lto="fat"') ;;
      gui:one) config+=(--config 'profile.release.codegen-units=1') ;;
      *:aps2) links+=(--pack-dyn-relocs=android) ;;
      mr:pki) config+=(--config 'profile.release.package.rustls-pki-types.opt-level="z"') ;;
      mr:verify) config+=(--config 'profile.release.package.rustls-webpki.opt-level="s"') ;;
      *:icf) links+=(--icf=safe) ;;
      *) echo 'Unsupported experiment for this library' >&2; return 2 ;;
    esac
  done

  if [[ $library == gui ]]; then
    # Preserve Tauri's target flags and append the Android linker arguments.
    local flags='target."cfg(target_os = \"android\")".rustflags=['
    for flag in "${links[@]}"; do
      flags+="\"-Clink-arg=-Wl,$flag\","
    done
    config+=(--config "${flags%,}]")
  else
    for flag in "${links[@]}"; do
      android_rustc_args+=(-C "link-arg=-Wl,$flag")
    done
  fi
  android_cargo_args=("${config[@]}")
}
