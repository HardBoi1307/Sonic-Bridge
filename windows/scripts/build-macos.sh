#!/usr/bin/env bash
set -euo pipefail

# Sonic Bridge v9.3 — Native macOS App (.app), Disk Image (.dmg), and Release Archive (.zip) Builder
# Usage:
#   ./scripts/build-macos.sh                  # Builds Universal (Apple Silicon + Intel) by default
#   ./scripts/build-macos.sh --arch arm64     # Builds Apple Silicon (M1/M2/M3/M4) only
#   ./scripts/build-macos.sh --arch x86_64    # Builds Intel Mac only
#   ./scripts/build-macos.sh --arch universal # Builds Universal binary via lipo

APP_NAME="Sonic Bridge"
BIN_NAME="SonicBridge"
BUNDLE_ID="com.sonicbridge.audio"
VERSION="9.3.0"
ARCH_MODE="universal"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      ARCH_MODE="${2:-universal}"
      shift 2
      ;;
    --version)
      VERSION="${2:-9.3.0}"
      shift 2
      ;;
    -h|--help)
      echo "Usage: $0 [--arch universal|arm64|x86_64] [--version 9.3.0]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1"
      exit 1
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT_DIR"

export MACOSX_DEPLOYMENT_TARGET="12.0"

OUT_DIR="$ROOT_DIR/dist/macos"
APP_DIR="$OUT_DIR/${APP_NAME}.app"
DMG_STAGE="$OUT_DIR/dmg-stage"
mkdir -p "$OUT_DIR"

echo "==> Building ${APP_NAME} v${VERSION} for macOS (${ARCH_MODE})..."

build_target() {
  local target="$1"
  echo "  -> Ensuring Rust target ${target}..."
  rustup target add "$target" >/dev/null 2>&1 || true
  echo "  -> Compiling ${BIN_NAME} (${target}) with release optimizations..."
  cargo build --release -p sonicbridge-gui --target "$target"
}

case "$ARCH_MODE" in
  arm64|aarch64)
    ARCH_TAG="AppleSilicon-arm64"
    build_target "aarch64-apple-darwin"
    FINAL_BIN="$ROOT_DIR/target/aarch64-apple-darwin/release/${BIN_NAME}"
    ;;
  x86_64|intel)
    ARCH_TAG="Intel-x86_64"
    build_target "x86_64-apple-darwin"
    FINAL_BIN="$ROOT_DIR/target/x86_64-apple-darwin/release/${BIN_NAME}"
    ;;
  universal)
    ARCH_TAG="Universal"
    build_target "aarch64-apple-darwin"
    build_target "x86_64-apple-darwin"
    FINAL_BIN="$OUT_DIR/${BIN_NAME}-universal"
    echo "  -> Merging arm64 + x86_64 into Universal binary via lipo..."
    lipo -create \
      "$ROOT_DIR/target/aarch64-apple-darwin/release/${BIN_NAME}" \
      "$ROOT_DIR/target/x86_64-apple-darwin/release/${BIN_NAME}" \
      -output "$FINAL_BIN"
    ;;
  *)
    echo "Unsupported --arch '${ARCH_MODE}'. Use universal, arm64, or x86_64."
    exit 1
    ;;
esac

echo "==> Assembling ${APP_DIR}..."
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$FINAL_BIN" "$APP_DIR/Contents/MacOS/${BIN_NAME}"
chmod +x "$APP_DIR/Contents/MacOS/${BIN_NAME}"
strip -x "$APP_DIR/Contents/MacOS/${BIN_NAME}" 2>/dev/null || true

# Generate native macOS .icns icon from assets/sonicbridge-icon-1024.png
ICON_SRC="$ROOT_DIR/assets/sonicbridge-icon-1024.png"
if [[ -f "$ICON_SRC" ]] && command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
  echo "  -> Generating AppIcon.icns..."
  ICONSET_DIR="$OUT_DIR/AppIcon.iconset"
  rm -rf "$ICONSET_DIR"
  mkdir -p "$ICONSET_DIR"
  for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$ICON_SRC" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    sips -z "$sz2" "$sz2" "$ICON_SRC" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET_DIR" -o "$APP_DIR/Contents/Resources/AppIcon.icns"
  rm -rf "$ICONSET_DIR"
fi

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleExecutable</key>
  <string>${BIN_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
  <key>NSHumanReadableCopyright</key>
  <string>Copyright © 2026 Sonic Bridge Contributors. MIT License.</string>
</dict>
</plist>
EOF

# Ad-hoc codesign (required for Apple Silicon execution without a paid Developer ID)
if command -v codesign >/dev/null 2>&1; then
  echo "  -> Applying ad-hoc codesign..."
  codesign --force --deep --sign - "$APP_DIR"
fi

DMG_OUT="$OUT_DIR/SonicBridge-v${VERSION}-macOS-${ARCH_TAG}.dmg"
ZIP_OUT="$OUT_DIR/SonicBridge-v${VERSION}-macOS-${ARCH_TAG}.zip"
rm -f "$DMG_OUT" "$ZIP_OUT"

echo "==> Packaging ${ZIP_OUT}..."
ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_OUT"

if command -v hdiutil >/dev/null 2>&1; then
  echo "==> Packaging ${DMG_OUT}..."
  rm -rf "$DMG_STAGE"
  mkdir -p "$DMG_STAGE"
  cp -R "$APP_DIR" "$DMG_STAGE/"
  ln -s /Applications "$DMG_STAGE/Applications"
  hdiutil create \
    -volname "${APP_NAME} v${VERSION}" \
    -srcfolder "$DMG_STAGE" \
    -ov \
    -format UDZO \
    "$DMG_OUT" >/dev/null
  rm -rf "$DMG_STAGE"
fi

echo ""
echo "Build complete!"
echo "  App bundle : ${APP_DIR}"
echo "  ZIP archive: ${ZIP_OUT}"
if [[ -f "$DMG_OUT" ]]; then
  echo "  DMG image  : ${DMG_OUT}"
fi
