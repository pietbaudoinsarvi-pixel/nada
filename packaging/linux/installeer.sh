#!/usr/bin/env bash
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
ICON_DIR="${HOME}/.local/share/icons/hicolor/256x256/apps"
APP_DIR="${HOME}/.local/share/applications"

mkdir -p "$BIN_DIR" "$ICON_DIR" "$APP_DIR"

install -m 755 "$HERE/nada-shesha" "$BIN_DIR/nada-shesha"
install -m 755 "$HERE/nada" "$BIN_DIR/nada"
if [ -f "$HERE/nada-shesha.png" ]; then
    install -m 644 "$HERE/nada-shesha.png" "$ICON_DIR/nada-shesha.png"
fi

DESKTOP_CONTENT="[Desktop Entry]
Type=Application
Name=Nada Shesha
GenericName=Experimentele muziekstudio
Comment=Klanken uit een ander heelal
Exec=$BIN_DIR/nada-shesha
Icon=$ICON_DIR/nada-shesha.png
Terminal=false
Categories=AudioVideo;Audio;Music;
StartupNotify=true
"

printf '%s' "$DESKTOP_CONTENT" > "$APP_DIR/nada-shesha.desktop"
chmod +x "$APP_DIR/nada-shesha.desktop"

for desktop_candidate in "${HOME}/Desktop" "${HOME}/Bureaublad"; do
    if [ -d "$desktop_candidate" ]; then
        printf '%s' "$DESKTOP_CONTENT" > "$desktop_candidate/Nada Shesha.desktop"
        chmod +x "$desktop_candidate/Nada Shesha.desktop"
        if command -v gio >/dev/null 2>&1; then
            gio set "$desktop_candidate/Nada Shesha.desktop" metadata::trusted true 2>/dev/null || true
        fi
    fi
done

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" 2>/dev/null || true
fi

echo ""
echo "Nada Shesha is geinstalleerd!"
echo "- Open Nada Shesha via je applicatiemenu of de snelkoppeling op je bureaublad."
echo "- Of start direct met: $BIN_DIR/nada-shesha"
echo ""
