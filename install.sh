#!/bin/sh
# Builds Brusso and adds it to your applications menu. Everything goes under
# your home folder; no root is needed.
#
#   ./install.sh             install or update
#   ./install.sh uninstall   remove (your collections and settings stay)
set -eu

cd "$(dirname "$0")"
bin="$HOME/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
entry="$data/applications/brusso.desktop"
icon="$data/icons/hicolor/scalable/apps/brusso.svg"

if [ "${1:-}" = "uninstall" ]; then
    rm -f "$bin/brusso" "$entry" "$icon"
    echo "Brusso removed."
    exit 0
fi

cargo build --release -p brusso-ui
target="${CARGO_TARGET_DIR:-target}"

install -Dm755 "$target/release/brusso" "$bin/brusso"
install -Dm644 packaging/brusso.svg "$icon"
mkdir -p "$data/applications"
cat > "$entry" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Brusso
Comment=API client for Bruno collections
Exec="$bin/brusso" %f
Icon=brusso
Terminal=false
Categories=Development;
Keywords=API;HTTP;REST;GraphQL;Bruno;
StartupWMClass=brusso
DESKTOP

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data/applications" >/dev/null 2>&1 || true
fi
echo "Installed. Open Brusso from your applications menu, or run: $bin/brusso"
