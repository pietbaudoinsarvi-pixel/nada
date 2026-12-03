#!/usr/bin/env bash
set -euo pipefail

rm -f "${HOME}/.local/bin/nada-shesha" \
      "${HOME}/.local/bin/nada" \
      "${HOME}/.local/share/icons/hicolor/256x256/apps/nada-shesha.png" \
      "${HOME}/.local/share/applications/nada-shesha.desktop" \
      "${HOME}/Desktop/Nada Shesha.desktop" \
      "${HOME}/Bureaublad/Nada Shesha.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${HOME}/.local/share/applications" 2>/dev/null || true
fi

echo "Nada Shesha is verwijderd. Je eigen muziekprojecten zijn niet aangeraakt."
