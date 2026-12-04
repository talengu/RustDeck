#!/usr/bin/env bash
# 将已打包的 RustDeck.app 制作为 DMG（内含应用、Applications 快捷方式与安装说明）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

APP_NAME="RustDeck"
VERSION="$(awk -F' = ' '/^version = /{gsub(/"/,"",$2); print $2; exit}' Cargo.toml)"
VERSION="${VERSION:-0.1.0}"

APP="dist/${APP_NAME}.app"
if [ ! -d "$APP" ]; then
  echo "==> 未找到 $APP，先执行 macOS 打包"
  ./scripts/package_macos.sh
fi

STAGE="dist/dmg-stage"
DMG="dist/${APP_NAME}-${VERSION}.dmg"

echo "==> 准备 DMG 内容"
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp "assets/安装说明.txt" "$STAGE/安装说明.txt"

echo "==> 生成 DMG"
rm -f "$DMG"
hdiutil create \
  -volname "$APP_NAME" \
  -srcfolder "$STAGE" \
  -ov \
  -format UDZO \
  "$DMG" >/dev/null

rm -rf "$STAGE"

# 稳定文件名，便于 README 使用 releases/latest/download/RustDeck.dmg 固定直链
STABLE="dist/${APP_NAME}.dmg"
cp "$DMG" "$STABLE"

echo
echo "完成：$ROOT/$DMG"
echo "稳定：$ROOT/$STABLE"
echo "挂载预览：open \"$ROOT/$DMG\""
