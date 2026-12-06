#!/usr/bin/env bash
set -euo pipefail

# ZNet Sink macOS zero-quarantine installer.
# Downloads the official GitHub Release DMG directly via curl (bypassing browser
# quarantine marks) and installs ZNet Sink.app into /Applications (or --dest).

REPO="${ZNET_SINK_REPO:-zerodenet/znet-sink}"
DEST_DIR="/Applications"
REQUESTED_VERSION=""
PREFER_PRERELEASE=0
LOCAL_DMG=""
DRY_RUN=0
ARCH_OVERRIDE=""
RELEASE_JSON_FILE="${ZNET_SINK_RELEASE_JSON_FILE:-}"
APP_NAME="ZNet Sink.app"

usage() {
  cat <<'EOF'
Usage: install-macos.sh [options]

Download and install ZNet Sink on macOS without browser quarantine prompts.

Options:
  --version <tag>   Install a specific release tag (for example: v0.0.2-rc.202611170914)
  --prerelease      Prefer the newest published prerelease/RC over stable
  --dest <dir>      Target Applications directory (default: /Applications)
  --arch <arch>     Override architecture: aarch64 or x64 (default: auto-detect)
  --dmg <path>      Install from a local DMG file instead of downloading
  --repo <o/r>      Override GitHub repository (default: zerodenet/znet-sink)
  --dry-run         Print resolved release/asset details without installing
  -h, --help        Show this help message

Examples:
  curl -fsSL https://raw.githubusercontent.com/zerodenet/znet-sink/main/scripts/install-macos.sh | bash
  curl -fsSL https://raw.githubusercontent.com/zerodenet/znet-sink/main/scripts/install-macos.sh | bash -s -- --prerelease
EOF
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

info() {
  printf '==> %s\n' "$*"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      [ $# -ge 2 ] || die "--version requires a tag argument"
      REQUESTED_VERSION="$2"
      shift 2
      ;;
    --prerelease)
      PREFER_PRERELEASE=1
      shift
      ;;
    --dest)
      [ $# -ge 2 ] || die "--dest requires a directory path"
      DEST_DIR="$2"
      shift 2
      ;;
    --arch)
      [ $# -ge 2 ] || die "--arch requires aarch64 or x64"
      ARCH_OVERRIDE="$2"
      shift 2
      ;;
    --dmg)
      [ $# -ge 2 ] || die "--dmg requires a file path"
      LOCAL_DMG="$2"
      shift 2
      ;;
    --repo)
      [ $# -ge 2 ] || die "--repo requires owner/repo"
      REPO="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1 (run with --help for usage)"
      ;;
  esac
done

detect_arch() {
  if [ -n "$ARCH_OVERRIDE" ]; then
    case "$ARCH_OVERRIDE" in
      aarch64|arm64) printf 'aarch64\n' ;;
      x64|x86_64|amd64) printf 'x64\n' ;;
      *) die "unsupported --arch value: $ARCH_OVERRIDE (expected aarch64 or x64)" ;;
    esac
    return
  fi

  local machine
  machine="$(uname -m)"
  if [ "$machine" = "arm64" ] || [ "$machine" = "aarch64" ]; then
    printf 'aarch64\n'
    return
  fi

  # Detect Apple Silicon running inside a Rosetta x86_64 shell.
  if [ "$(uname -s)" = "Darwin" ] && [ "$(sysctl -in hw.optional.arm64 2>/dev/null || echo 0)" = "1" ]; then
    printf 'aarch64\n'
    return
  fi

  if [ "$machine" = "x86_64" ]; then
    printf 'x64\n'
    return
  fi

  die "unsupported macOS architecture: $machine"
}

parse_release_asset() {
  local json_path="$1"
  local arch_suffix="$2"

  if command -v node >/dev/null 2>&1; then
    node - "$json_path" "$arch_suffix" <<'NODE'
const fs = require('node:fs');
const data = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const suffix = `_${process.argv[3]}.dmg`;
const releases = Array.isArray(data) ? data : [data];
for (const rel of releases) {
  if (!rel || rel.draft) continue;
  const asset = (rel.assets || []).find(
    (item) => typeof item.name === 'string' && item.name.endsWith(suffix)
  );
  if (asset && asset.browser_download_url) {
    process.stdout.write(`${rel.tag_name || ''}\t${asset.name}\t${asset.browser_download_url}\n`);
    process.exit(0);
  }
}
process.exit(1);
NODE
    return $?
  fi

  if command -v osascript >/dev/null 2>&1; then
    osascript -l JavaScript - "$json_path" "$arch_suffix" <<'JXA'
ObjC.import('Foundation');
function run(argv) {
  const path = argv[0];
  const suffix = '_' + argv[1] + '.dmg';
  const raw = $.NSString.stringWithContentsOfFileEncodingError(path, $.NSUTF8StringEncoding, null);
  if (!raw) return '';
  const data = JSON.parse(ObjC.unwrap(raw));
  const releases = Array.isArray(data) ? data : [data];
  for (let i = 0; i < releases.length; i++) {
    const rel = releases[i];
    if (!rel || rel.draft) continue;
    const assets = rel.assets || [];
    for (let j = 0; j < assets.length; j++) {
      const a = assets[j];
      if (a && typeof a.name === 'string' && a.name.endsWith(suffix) && a.browser_download_url) {
        return (rel.tag_name || '') + '\t' + a.name + '\t' + a.browser_download_url;
      }
    }
  }
  return '';
}
JXA
    return $?
  fi

  if command -v python3 >/dev/null 2>&1; then
    python3 - "$json_path" "$arch_suffix" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], "r", encoding="utf-8"))
suffix = f"_{sys.argv[2]}.dmg"
releases = data if isinstance(data, list) else [data]
for rel in releases:
    if not rel or rel.get("draft"):
        continue
    for asset in rel.get("assets") or []:
        name = asset.get("name") or ""
        url = asset.get("browser_download_url") or ""
        if name.endswith(suffix) and url:
            print(f"{rel.get('tag_name', '')}\t{name}\t{url}")
            sys.exit(0)
sys.exit(1)
PY
    return $?
  fi

  die "no JSON parser available (expected osascript, node, or python3)"
}

fetch_release_json() {
  local url="$1"
  local out_file="$2"
  local curl_args=(-fsSL -H "Accept: application/vnd.github+json" -H "User-Agent: znet-sink-macos-installer")
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    curl_args+=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
  fi
  curl "${curl_args[@]}" "$url" -o "$out_file"
}

resolve_download() {
  local arch="$1"
  local tmp_json="$2"
  local resolved=""

  if [ -n "$RELEASE_JSON_FILE" ]; then
    resolved="$(parse_release_asset "$RELEASE_JSON_FILE" "$arch" || true)"
    [ -n "$resolved" ] || die "no _${arch}.dmg asset found in ${RELEASE_JSON_FILE}"
    printf '%s\n' "$resolved"
    return
  fi

  if [ -n "$REQUESTED_VERSION" ]; then
    local tag="$REQUESTED_VERSION"
    case "$tag" in
      v*) ;;
      *) tag="v${tag}" ;;
    esac
    fetch_release_json "https://api.github.com/repos/${REPO}/releases/tags/${tag}" "$tmp_json" \
      || die "failed to query release tag ${tag} from ${REPO}"
    resolved="$(parse_release_asset "$tmp_json" "$arch" || true)"
    [ -n "$resolved" ] || die "release ${tag} has no macOS _${arch}.dmg asset"
    printf '%s\n' "$resolved"
    return
  fi

  if [ "$PREFER_PRERELEASE" -eq 0 ]; then
    if fetch_release_json "https://api.github.com/repos/${REPO}/releases/latest" "$tmp_json" 2>/dev/null; then
      resolved="$(parse_release_asset "$tmp_json" "$arch" || true)"
      if [ -n "$resolved" ]; then
        printf '%s\n' "$resolved"
        return
      fi
    fi
  fi

  # Fallback to the most recent published non-draft release (includes RC builds
  # when no stable release is published yet or --prerelease was requested).
  fetch_release_json "https://api.github.com/repos/${REPO}/releases?per_page=10" "$tmp_json" \
    || die "failed to query releases from ${REPO}"
  resolved="$(parse_release_asset "$tmp_json" "$arch" || true)"
  [ -n "$resolved" ] || die "no published macOS _${arch}.dmg asset found in ${REPO}"
  printf '%s\n' "$resolved"
}

TMP_DIR=""
MOUNT_DIR=""

cleanup() {
  if [ -n "$MOUNT_DIR" ] && [ -d "$MOUNT_DIR" ]; then
    hdiutil detach "$MOUNT_DIR" -quiet 2>/dev/null || hdiutil detach "$MOUNT_DIR" -force -quiet 2>/dev/null || true
  fi
  if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

if [ "$DRY_RUN" -eq 0 ] && [ "$(uname -s)" != "Darwin" ]; then
  die "this installer only runs on macOS (use --dry-run to inspect release resolution)"
fi

ARCH="$(detect_arch)"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/znet-sink-install.XXXXXX")"

TAG="local"
ASSET_NAME=""
DOWNLOAD_URL=""
DMG_PATH=""

if [ -n "$LOCAL_DMG" ]; then
  [ -f "$LOCAL_DMG" ] || die "local DMG not found: $LOCAL_DMG"
  DMG_PATH="$LOCAL_DMG"
  ASSET_NAME="$(basename "$LOCAL_DMG")"
else
  RESOLVED="$(resolve_download "$ARCH" "${TMP_DIR}/release.json")"
  IFS=$'\t' read -r TAG ASSET_NAME DOWNLOAD_URL <<<"$RESOLVED"
fi

if [ "$DRY_RUN" -eq 1 ]; then
  printf 'repo=%s\n' "$REPO"
  printf 'arch=%s\n' "$ARCH"
  printf 'tag=%s\n' "$TAG"
  printf 'asset=%s\n' "$ASSET_NAME"
  printf 'url=%s\n' "${DOWNLOAD_URL:-$DMG_PATH}"
  printf 'dest=%s/%s\n' "${DEST_DIR%/}" "$APP_NAME"
  exit 0
fi

if [ -z "$DMG_PATH" ]; then
  DMG_PATH="${TMP_DIR}/${ASSET_NAME}"
  info "Downloading ${ASSET_NAME} (${TAG}, ${ARCH})..."
  curl -fL --progress-bar "$DOWNLOAD_URL" -o "$DMG_PATH"
fi

MOUNT_DIR="${TMP_DIR}/mnt"
mkdir -p "$MOUNT_DIR"

info "Mounting ${ASSET_NAME}..."
hdiutil attach -nobrowse -readonly -mountpoint "$MOUNT_DIR" "$DMG_PATH" >/dev/null

SOURCE_APP="${MOUNT_DIR}/${APP_NAME}"
[ -d "$SOURCE_APP" ] || die "${APP_NAME} was not found inside ${ASSET_NAME}"

codesign --verify --deep --strict "$SOURCE_APP" >/dev/null 2>&1 \
  || die "App bundle code signature verification failed. Download a fresh copy and retry."
info "Verified app bundle code signature."

TARGET_APP="${DEST_DIR%/}/${APP_NAME}"

mkdir -p "$DEST_DIR" 2>/dev/null || true
USE_SUDO=0
if [ ! -w "$DEST_DIR" ] || { [ -e "$TARGET_APP" ] && [ ! -w "$TARGET_APP" ]; }; then
  USE_SUDO=1
fi

find_running_target_pids() {
  local target_prefix="$1"
  ps -axo pid=,command= | while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    [ -n "$line" ] || continue
    local pid="${line%%[[:space:]]*}"
    local cmd="${line#"$pid"}"
    cmd="${cmd#"${cmd%%[![:space:]]*}"}"
    case "$cmd" in
      "${target_prefix}"*)
        printf '%s\n' "$pid"
        ;;
    esac
  done
}

stop_running_target_app() {
  local target_app="$1"
  local use_sudo="$2"
  [ -d "$target_app" ] || return 0

  local resolved_target
  resolved_target="$(cd "$target_app" 2>/dev/null && pwd -P)" || resolved_target="$target_app"

  local pids
  pids="$(find_running_target_pids "${resolved_target}/Contents/MacOS/" || true)"
  if [ -z "$pids" ] && [ "$resolved_target" != "$target_app" ]; then
    pids="$(find_running_target_pids "${target_app}/Contents/MacOS/" || true)"
  fi

  [ -n "$pids" ] || return 0

  info "ZNet Sink is currently running at ${target_app}; closing it before replacing..."
  local pid
  for pid in $pids; do
    if [ "$use_sudo" -eq 1 ]; then
      sudo kill "$pid" 2>/dev/null || true
    else
      kill "$pid" 2>/dev/null || true
    fi
  done
  sleep 1
}

stop_running_target_app "$TARGET_APP" "$USE_SUDO"

info "Installing ${APP_NAME} to ${TARGET_APP}..."
if [ "$USE_SUDO" -eq 1 ]; then
  sudo rm -rf "$TARGET_APP"
  sudo ditto "$SOURCE_APP" "$TARGET_APP"
  sudo xattr -dr com.apple.quarantine "$TARGET_APP" 2>/dev/null || true
else
  rm -rf "$TARGET_APP"
  ditto "$SOURCE_APP" "$TARGET_APP"
  xattr -dr com.apple.quarantine "$TARGET_APP" 2>/dev/null || true
fi

info "Installed ${APP_NAME} (${TAG}) to ${TARGET_APP}"
printf 'Launch with: open -a "%s"\n' "$TARGET_APP"
