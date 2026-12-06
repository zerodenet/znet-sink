#!/usr/bin/env bash
set -euo pipefail

# macOS signing verification and DMG post-processing helper used by local builds
# and .github/workflows/release.yml.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MACOS_ASSETS_DIR="${SCRIPT_DIR}/../src-tauri/macos"
DEFAULT_FIX_SCRIPT="${MACOS_ASSETS_DIR}/fix-damaged.command"
DEFAULT_HELP_WEBLOC="${MACOS_ASSETS_DIR}/help.webloc"
DEFAULT_BG_1X="${MACOS_ASSETS_DIR}/dmg-background.png"
DEFAULT_BG_2X="${MACOS_ASSETS_DIR}/dmg-background@2x.png"
DEFAULT_FIX_ICON="${MACOS_ASSETS_DIR}/fix-icon.png"
DEFAULT_HELP_ICON="${MACOS_ASSETS_DIR}/help-icon.png"
DEFAULT_VOLUME_ICON="${SCRIPT_DIR}/../src-tauri/icons/icon.icns"

DMG_FIX_NAME="已损坏修复.command"
DMG_HELP_NAME="使用帮助.webloc"
HELPER_TMP_DIR=""
HELPER_MOUNT_DIR=""

cleanup_helper() {
  if [ -n "$HELPER_MOUNT_DIR" ] && [ -d "$HELPER_MOUNT_DIR" ]; then
    hdiutil detach "$HELPER_MOUNT_DIR" -quiet 2>/dev/null || hdiutil detach "$HELPER_MOUNT_DIR" -force -quiet 2>/dev/null || true
  fi
  if [ -n "$HELPER_TMP_DIR" ] && [ -d "$HELPER_TMP_DIR" ]; then
    rm -rf "$HELPER_TMP_DIR"
  fi
}

detach_dmg_mount() {
  local mount_point="$1"
  local attempt
  for attempt in 1 2 3 4 5; do
    if hdiutil detach "$mount_point" -quiet 2>/dev/null; then
      return 0
    fi
    sleep 1
  done
  hdiutil detach "$mount_point" -force -quiet
}

usage() {
  cat <<'EOF'
Usage:
  macos-package-helper.sh verify-sign [--ensure-adhoc] <app-bundle-path>
  macos-package-helper.sh enrich-dmg <dmg-path>

Commands:
  verify-sign  Verify Mach-O/bundle code signature with `codesign --verify --deep --strict`.
               With --ensure-adhoc, applies a clean ad-hoc deep signature (`codesign --sign -`)
               only when the bundle is currently unsigned.
  enrich-dmg   Build the 2x2 macOS DMG layout (`ZNet Sink.app` -> `Applications`,
               `已损坏修复.command`, `使用帮助.webloc`) with Retina background and custom
               icons, then repack as UDZO and verify with `hdiutil verify`.
EOF
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

apply_custom_icon() {
  local icon_png="$1"
  local target_file="$2"
  [ -f "$icon_png" ] || return 0
  command -v osascript >/dev/null 2>&1 || return 0

  osascript -l JavaScript - "$icon_png" "$target_file" <<'JXA' >/dev/null 2>&1 || true
ObjC.import('AppKit');
function run(argv) {
  const icon = $.NSImage.alloc.initWithContentsOfFile(argv[0]);
  if (!icon) return;
  $.NSWorkspace.sharedWorkspace.setIconForFileOptions(icon, argv[1], 0);
}
JXA
}

hide_extension() {
  local target_file="$1"
  if command -v SetFile >/dev/null 2>&1; then
    SetFile -a E "$target_file" 2>/dev/null || true
  fi
}

apply_finder_layout() {
  local mount_dir="$1"
  local bg_file="$2"
  if [ "${ZNET_DMG_SKIP_FINDER_LAYOUT:-0}" = "1" ]; then
    return 0
  fi
  command -v osascript >/dev/null 2>&1 || return 0

  # Apply 560x520 (content area) 2x2 Finder icon view layout and flush .DS_Store.
  # Never fail packaging on headless sessions without a Finder GUI session.
  osascript - "$mount_dir" "$bg_file" "$DMG_FIX_NAME" "$DMG_HELP_NAME" <<'OSA' >/dev/null 2>&1 || \
    printf '==> Notice: Finder layout step skipped (no interactive Finder session available).\n'
on run argv
  set mountPath to item 1 of argv
  set bgPath to item 2 of argv
  set fixName to item 3 of argv
  set helpName to item 4 of argv

  set dmgFolder to (POSIX file mountPath) as alias
  set bgAlias to (POSIX file bgPath) as alias

  tell application "Finder"
    open dmgFolder
    delay 1
    set w to container window of dmgFolder
    set current view of w to icon view
    set toolbar visible of w to false
    set statusbar visible of w to false
    try
      set pathbar visible of w to false
    end try
    try
      set sidebar width of w to 0
    end try
    -- Content area 560x520 plus ~28pt titlebar -> 560x548 outer window bounds.
    set bounds of w to {160, 120, 720, 668}

    set viewOptions to the icon view options of w
    set arrangement of viewOptions to not arranged
    set icon size of viewOptions to 96
    set text size of viewOptions to 13
    set background picture of viewOptions to bgAlias

    try
      set position of item "ZNet Sink.app" of w to {160, 192}
    end try
    try
      set position of item "Applications" of w to {400, 192}
    end try
    try
      set position of item fixName of w to {160, 366}
      set extension hidden of item fixName of w to true
    end try
    try
      set position of item helpName of w to {400, 366}
      set extension hidden of item helpName of w to true
    end try

    update dmgFolder without registering applications
    delay 1
    close w
    open dmgFolder
    delay 1
    close container window of dmgFolder
  end tell
end run
OSA
}

cmd_verify_sign() {
  local ensure_adhoc=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --ensure-adhoc)
        ensure_adhoc=1
        shift
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        break
        ;;
    esac
  done

  [ $# -eq 1 ] || die "verify-sign expects exactly one .app path"
  local app_path="$1"
  [ -d "$app_path" ] || die "app bundle not found: $app_path"

  if ! codesign --verify --deep --strict "$app_path" >/dev/null 2>&1; then
    if [ "$ensure_adhoc" -eq 1 ]; then
      printf '==> Applying ad-hoc deep code signature to %s\n' "$app_path"
      codesign --force --deep --sign - --timestamp=none "$app_path"
    else
      codesign --verify --deep --strict --verbose=2 "$app_path"
      exit 1
    fi
  fi

  printf '==> Verifying code signature on %s\n' "$app_path"
  codesign --verify --deep --strict --verbose=2 "$app_path"
  codesign -dv --verbose=2 "$app_path" 2>&1 | grep -E '^(Identifier|Signature|Authority|TeamIdentifier|Format)=' || true
}

cmd_enrich_dmg() {
  [ $# -eq 1 ] || die "enrich-dmg expects exactly one <dmg-path>"
  local dmg_path="$1"

  [ -f "$dmg_path" ] || die "DMG file not found: $dmg_path"
  [ -f "$DEFAULT_FIX_SCRIPT" ] || die "repair script not found: $DEFAULT_FIX_SCRIPT"
  [ -f "$DEFAULT_HELP_WEBLOC" ] || die "help shortcut not found: $DEFAULT_HELP_WEBLOC"
  [ -f "$DEFAULT_BG_1X" ] || die "DMG background not found: $DEFAULT_BG_1X"

  local rw_dmg out_dmg attach_out bg_dest
  HELPER_TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/znet-sink-dmg.XXXXXX")"
  rw_dmg="${HELPER_TMP_DIR}/rw.dmg"
  out_dmg="${HELPER_TMP_DIR}/enriched.dmg"
  trap cleanup_helper EXIT

  printf '==> Converting %s to read-write image...\n' "$(basename "$dmg_path")"
  hdiutil convert "$dmg_path" -format UDRW -o "$rw_dmg" -quiet

  # Leave headroom so adding Retina background, custom icon resource forks,
  # and helper files never runs out of space on tightly sized Tauri UDZO images.
  local current_mb target_mb
  current_mb="$(du -sm "$rw_dmg" | awk '{print $1}')"
  target_mb=$((current_mb + 16))
  hdiutil resize -size "${target_mb}m" "$rw_dmg" -quiet

  printf '==> Mounting image and populating 2x2 DMG layout...\n'
  if [ "${ZNET_DMG_SKIP_FINDER_LAYOUT:-0}" = "1" ]; then
    HELPER_MOUNT_DIR="${HELPER_TMP_DIR}/mnt"
    mkdir -p "$HELPER_MOUNT_DIR"
    hdiutil attach -nobrowse -readwrite -noverify -mountpoint "$HELPER_MOUNT_DIR" "$rw_dmg" >/dev/null
  else
    attach_out="$(hdiutil attach -readwrite -noverify -noautoopen "$rw_dmg")"
    HELPER_MOUNT_DIR="$(printf '%s\n' "$attach_out" | awk -F'\t' 'NF >= 3 && $NF ~ /^\/Volumes\// { print $NF; exit }')"
    [ -n "$HELPER_MOUNT_DIR" ] && [ -d "$HELPER_MOUNT_DIR" ] || die "failed to detect mounted DMG volume"
  fi

  cp "$DEFAULT_FIX_SCRIPT" "${HELPER_MOUNT_DIR}/${DMG_FIX_NAME}"
  chmod 755 "${HELPER_MOUNT_DIR}/${DMG_FIX_NAME}"
  apply_custom_icon "$DEFAULT_FIX_ICON" "${HELPER_MOUNT_DIR}/${DMG_FIX_NAME}"
  hide_extension "${HELPER_MOUNT_DIR}/${DMG_FIX_NAME}"

  cp "$DEFAULT_HELP_WEBLOC" "${HELPER_MOUNT_DIR}/${DMG_HELP_NAME}"
  chmod 644 "${HELPER_MOUNT_DIR}/${DMG_HELP_NAME}"
  apply_custom_icon "$DEFAULT_HELP_ICON" "${HELPER_MOUNT_DIR}/${DMG_HELP_NAME}"
  hide_extension "${HELPER_MOUNT_DIR}/${DMG_HELP_NAME}"

  mkdir -p "${HELPER_MOUNT_DIR}/.background"
  if [ -f "$DEFAULT_BG_2X" ] && command -v tiffutil >/dev/null 2>&1; then
    bg_dest="${HELPER_MOUNT_DIR}/.background/background.tiff"
    tiffutil -cathidpicheck "$DEFAULT_BG_1X" "$DEFAULT_BG_2X" -out "$bg_dest" >/dev/null 2>&1
  else
    bg_dest="${HELPER_MOUNT_DIR}/.background/background.png"
    cp "$DEFAULT_BG_1X" "$bg_dest"
  fi
  if command -v SetFile >/dev/null 2>&1; then
    SetFile -a V "${HELPER_MOUNT_DIR}/.background" 2>/dev/null || true
  fi

  if [ -f "$DEFAULT_VOLUME_ICON" ]; then
    cp -f "$DEFAULT_VOLUME_ICON" "${HELPER_MOUNT_DIR}/.VolumeIcon.icns"
    if command -v SetFile >/dev/null 2>&1; then
      SetFile -a V "${HELPER_MOUNT_DIR}/.VolumeIcon.icns" 2>/dev/null || true
      SetFile -a C "${HELPER_MOUNT_DIR}" 2>/dev/null || true
    fi
  fi

  # Remove stale .DS_Store from Tauri's 660x400 template before writing our 2x2 layout.
  rm -f "${HELPER_MOUNT_DIR}/.DS_Store"
  apply_finder_layout "$HELPER_MOUNT_DIR" "$bg_dest"

  # Prevent Spotlight from leaving index artifacts inside the final DMG.
  rm -rf "${HELPER_MOUNT_DIR}/.fseventsd" "${HELPER_MOUNT_DIR}/.Trashes" 2>/dev/null || true
  sync

  detach_dmg_mount "$HELPER_MOUNT_DIR"
  HELPER_MOUNT_DIR=""

  printf '==> Repacking compressed UDZO DMG and verifying integrity...\n'
  hdiutil convert "$rw_dmg" -format UDZO -imagekey zlib-level=9 -o "$out_dmg" -quiet
  hdiutil verify "$out_dmg" -quiet

  mv -f "$out_dmg" "$dmg_path"
  printf '==> Enriched DMG verified: %s\n' "$dmg_path"
}

[ $# -ge 1 ] || {
  usage
  exit 1
}

COMMAND="$1"
shift

case "$COMMAND" in
  verify-sign)
    cmd_verify_sign "$@"
    ;;
  enrich-dmg)
    cmd_enrich_dmg "$@"
    ;;
  -h|--help)
    usage
    ;;
  *)
    die "unknown command: $COMMAND"
    ;;
esac
