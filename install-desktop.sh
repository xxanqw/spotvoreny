#!/bin/sh
# Install the selected build and its matching Wayland desktop entry for this user.
set -eu
cd "$(dirname "$0")"
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
bin="$HOME/.local/bin/spotvoreny"
build=${1:-target/release/spotvoreny}
if [ ! -x "$build" ]; then
    echo "Build Spotvoreny first with cargo build --release --locked" >&2
    exit 1
fi
theme="$data/icons/hicolor"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for size in 16 22 24 32 48 64 96 128 256 512; do
    rsvg-convert -w "$size" -h "$size" assets/Spotvoreny.svg -o "$tmp/$size.png"
    install -Dm644 "$tmp/$size.png" "$theme/${size}x$size/apps/spotvoreny.png"
done
install -Dm644 assets/Spotvoreny.svg "$theme/scalable/apps/spotvoreny.svg"
install -Dm755 "$build" "$bin"
desktop-file-install --dir="$data/applications" --set-key=Exec --set-value="\"$bin\"" assets/spotvoreny.desktop

# Invalidate cached lookups, including misses from starting an uninstalled build.
touch "$theme"
if command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -q -f -t "$theme"
fi
if command -v kbuildsycoca6 >/dev/null; then
    kbuildsycoca6
fi
if [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] && command -v dbus-send >/dev/null; then
    # KIconLoader::emitChange(KIconLoader::Desktop) for running Plasma clients.
    dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:0 || true
fi
