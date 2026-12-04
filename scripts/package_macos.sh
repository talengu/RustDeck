#!/usr/bin/env bash
# 将 RustDeck 打包为 macOS .app（ad-hoc 签名，可直接运行）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

APP_NAME="RustDeck"
BUNDLE_ID="com.rustdeck.app"
VERSION="$(awk -F' = ' '/^version = /{gsub(/"/,"",$2); print $2; exit}' Cargo.toml)"
VERSION="${VERSION:-0.1.1}"

CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
if [ ! -x "$CARGO" ]; then
  CARGO="cargo"
fi

echo "==> 构建 release 二进制"
"$CARGO" build --release

ICON="assets/AppIcon.icns"
if [ ! -f "$ICON" ]; then
  echo "==> 由 assets/icon.svg 生成图标"
  TMP="$(mktemp -d)"
  qlmanage -t -s 1024 -o "$TMP" assets/icon.svg >/dev/null 2>&1
  BASE="$TMP/icon.svg.png"
  rm -rf assets/AppIcon.iconset
  mkdir -p assets/AppIcon.iconset
  for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$BASE" --out "assets/AppIcon.iconset/icon_${sz}x${sz}.png" >/dev/null
    sips -z "$((sz * 2))" "$((sz * 2))" "$BASE" --out "assets/AppIcon.iconset/icon_${sz}x${sz}@2x.png" >/dev/null
  done
  iconutil -c icns assets/AppIcon.iconset -o "$ICON"
  rm -rf assets/AppIcon.iconset "$TMP"
fi

APP="dist/${APP_NAME}.app"
echo "==> 组装 $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp target/release/rustdeck "$APP/Contents/MacOS/${APP_NAME}"
chmod +x "$APP/Contents/MacOS/${APP_NAME}"
cp "$ICON" "$APP/Contents/Resources/AppIcon.icns"
cp -R plugins "$APP/Contents/Resources/plugins"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>${APP_NAME}</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSUIElement</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
</dict>
</plist>
PLIST

plutil -lint "$APP/Contents/Info.plist" >/dev/null

echo "==> 签名"
KEYCHAIN="${RUSTDECK_SIGN_KEYCHAIN:-$HOME/Library/Keychains/rustdeck-signing.keychain-db}"
IDENTITY="${RUSTDECK_SIGN_IDENTITY:-RustDeck Local Signing}"
KEYCHAIN_PASS="${RUSTDECK_SIGN_KEYCHAIN_PASS:-rustdeck}"

if [ -f "$KEYCHAIN" ]; then
  security unlock-keychain -p "$KEYCHAIN_PASS" "$KEYCHAIN" >/dev/null 2>&1 || true
fi

if [ -f "$KEYCHAIN" ] && security find-identity -v -p codesigning "$KEYCHAIN" 2>/dev/null | grep -q "$IDENTITY"; then
  echo "==> 使用稳定身份签名：$IDENTITY"
  codesign --force --keychain "$KEYCHAIN" --sign "$IDENTITY" "$APP/Contents/MacOS/${APP_NAME}"
  codesign --force --deep --keychain "$KEYCHAIN" --sign "$IDENTITY" "$APP"
else
  echo "==> 未找到稳定身份，回退 ad-hoc 签名（重打包会丢失辅助功能授权）"
  codesign --force --sign - "$APP/Contents/MacOS/${APP_NAME}"
  codesign --force --sign - "$APP"
fi

echo
echo "完成：$ROOT/$APP"
echo "打开：open \"$ROOT/$APP\""
echo "停止：pkill -f \"${APP_NAME}.app/Contents/MacOS/${APP_NAME}\""
echo "配置与插件目录：~/Library/Application Support/RustDeck"
