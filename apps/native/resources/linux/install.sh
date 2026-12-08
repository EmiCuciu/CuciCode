#!/bin/sh
set -eu
here=$(dirname "$0")
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/256x256/apps"
install -m 755 "$here/cucicode-native" "$bin/cucicode-native"
install -m 644 "$here/icon.png" "$data/icons/hicolor/256x256/apps/cucicode-native.png"
install -m 644 "$here/cucicode-native.desktop" "$data/applications/cucicode-native.desktop"
echo "Installed to $bin/cucicode-native. Make sure $bin is on your PATH."
