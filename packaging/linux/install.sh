#!/bin/sh
# Installs Fleet-51 from this folder. Default: just for you (~/.local), no root needed.
#   ./install.sh               install to ~/.local
#   sudo PREFIX=/usr/local ./install.sh
#   ./install.sh uninstall
set -eu
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"
if [ "${1:-}" = uninstall ]; then
  rm -f "$PREFIX/bin/fleet51" "$PREFIX/share/applications/fleet51.desktop" \
    "$PREFIX/share/icons/hicolor/scalable/apps/fleet51.svg" "$PREFIX/lib/systemd/user/fleet51.service"
  echo "Fleet-51 removed (your bots and chats in ~/.fleet51 are untouched)."; exit 0
fi
install -Dm755 fleet51 "$PREFIX/bin/fleet51"
install -Dm644 fleet51.svg "$PREFIX/share/icons/hicolor/scalable/apps/fleet51.svg"
install -Dm644 fleet51.service "$PREFIX/lib/systemd/user/fleet51.service"
sed "s|^Exec=.*|Exec=$PREFIX/bin/fleet51 open|" fleet51.desktop > fleet51.desktop.tmp
install -Dm644 fleet51.desktop.tmp "$PREFIX/share/applications/fleet51.desktop"
rm -f fleet51.desktop.tmp
sed -i "s|^ExecStart=.*|ExecStart=$PREFIX/bin/fleet51 daemon|" "$PREFIX/lib/systemd/user/fleet51.service"
echo "Installed. Start it from your app menu (Fleet-51) or run: $PREFIX/bin/fleet51 open"
command -v ollama >/dev/null || echo "Note: Ollama isn't installed (Arch: sudo pacman -S ollama; others: https://ollama.com)."
