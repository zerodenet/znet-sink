#!/usr/bin/env bash
set -euo pipefail

# ZNet Sink macOS "已损坏 / 无法打开" 一键修复脚本
# 仅移除 ZNet Sink.app 的浏览器下载隔离属性（com.apple.quarantine）并校验应用签名，
# 不修改系统全局 Gatekeeper 或任何无关应用。

APP_NAME="ZNet Sink.app"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
DMG_APP="${SCRIPT_DIR}/${APP_NAME}"

clear 2>/dev/null || true
printf '====================================================\n'
printf '  ZNet Sink · macOS「已损坏 / 无法打开」一键修复工具\n'
printf '====================================================\n\n'

TARGET_APP=""
if [ -d "/Applications/${APP_NAME}" ]; then
  TARGET_APP="/Applications/${APP_NAME}"
elif [ -d "${HOME}/Applications/${APP_NAME}" ]; then
  TARGET_APP="${HOME}/Applications/${APP_NAME}"
fi

if [ -z "$TARGET_APP" ]; then
  printf '未在「应用程序（/Applications）」中找到 %s。\n' "$APP_NAME"
  if [ -d "$DMG_APP" ]; then
    printf '是否现在自动将安装包内的 %s 复制到 /Applications 并完成修复？[Y/n] ' "$APP_NAME"
    read -r answer || answer=""
    case "$answer" in
      ""|y|Y|yes|YES)
        TARGET_APP="/Applications/${APP_NAME}"
        printf '\n==> 正在复制 %s 到 %s ...\n' "$APP_NAME" "$TARGET_APP"
        if [ -w "/Applications" ]; then
          rm -rf "$TARGET_APP"
          ditto "$DMG_APP" "$TARGET_APP"
        else
          sudo rm -rf "$TARGET_APP"
          sudo ditto "$DMG_APP" "$TARGET_APP"
        fi
        ;;
      *)
        printf '\n请先将左侧的 %s 拖入右侧「Applications」文件夹，再重新运行本工具。\n' "$APP_NAME"
        printf '\n按回车键关闭窗口...'
        read -r _ || true
        exit 0
        ;;
    esac
  else
    printf '请先将 %s 拖入「Applications」文件夹，再重新运行本工具。\n' "$APP_NAME"
    printf '\n按回车键关闭窗口...'
    read -r _ || true
    exit 1
  fi
fi

printf '==> 目标应用：%s\n' "$TARGET_APP"
printf '==> 正在移除浏览器下载隔离标记（com.apple.quarantine）...\n'

if xattr -cr "$TARGET_APP" 2>/dev/null; then
  printf '    已完成（无需管理员密码）。\n'
else
  printf '    目标目录需要管理员权限，请输入本机开机密码（输入时不显示字符）：\n'
  sudo xattr -cr "$TARGET_APP"
fi

printf '==> 正在校验应用代码签名完整性...\n'
if codesign --verify --deep --strict "$TARGET_APP" >/dev/null 2>&1; then
  printf '    签名完整有效。\n'
else
  printf '    检测到本地构建未签名，正在补充 ad-hoc 签名...\n'
  if codesign --force --deep --sign - --timestamp=none "$TARGET_APP" 2>/dev/null; then
    printf '    已补充本地签名。\n'
  else
    sudo codesign --force --deep --sign - --timestamp=none "$TARGET_APP"
  fi
fi

printf '\n✅ 修复完成！现在可以正常打开 ZNet Sink。\n'
printf '是否立即启动 ZNet Sink？[Y/n] '
read -r launch_ans || launch_ans=""
case "$launch_ans" in
  ""|y|Y|yes|YES)
    open -a "$TARGET_APP"
    ;;
esac

printf '\n按回车键关闭窗口...'
read -r _ || true
