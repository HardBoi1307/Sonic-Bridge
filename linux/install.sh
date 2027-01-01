#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
cp -f "$SCRIPT_DIR/SonicBridge" "$HOME/.local/bin/SonicBridge"
chmod +x "$HOME/.local/bin/SonicBridge"

for sz in 48 64 128 256; do
  mkdir -p "$HOME/.local/share/icons/hicolor/${sz}x${sz}/apps"
  cp -f "$SCRIPT_DIR/icons/sonicbridge-${sz}.png" "$HOME/.local/share/icons/hicolor/${sz}x${sz}/apps/sonicbridge.png"
done
mkdir -p "$HOME/.local/share/icons/hicolor/scalable/apps"
cp -f "$SCRIPT_DIR/icons/sonicbridge.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/sonicbridge.svg"

sed "s|Exec=SonicBridge|Exec=$HOME/.local/bin/SonicBridge|g" "$SCRIPT_DIR/sonicbridge.desktop" > "$HOME/.local/share/applications/sonicbridge.desktop"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$HOME/.local/share/applications" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" || true
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true

echo "SonicBridge v9.3 installed successfully! Launch it from your application menu or run: ~/.local/bin/SonicBridge"
