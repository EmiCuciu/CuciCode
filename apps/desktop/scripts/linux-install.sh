#!/usr/bin/env bash
set -euo pipefail

repo="${CUCICODE_REPO:-EmiCuciu/CuciCode}"
package="cuci-code"
list_dir="/usr/local/share/cucicode"
list="$list_dir/files.txt"

usage() {
  cat <<USAGE
Usage: linux-install.sh install [version]   install or upgrade (newest release when no version is given)
       linux-install.sh uninstall [list]    remove CuciCode (list: a files.txt from an older manual install)
USAGE
}

need() {
  command -v "$1" >/dev/null 2>&1 || { echo "This needs '$1' (package: $2)." >&2; exit 1; }
}

deb_url() {
  if [ -n "${1:-}" ]; then
    echo "https://github.com/$repo/releases/download/v$1/CuciCode_${1}_amd64.deb"
    return
  fi
  curl -fsSL "https://api.github.com/repos/$repo/releases/latest" | grep -o '"browser_download_url": *"[^"]*_amd64\.deb"' | grep -o 'https://[^"]*' | head -n 1
}

uses_dpkg() {
  command -v apt-get >/dev/null 2>&1 && command -v dpkg >/dev/null 2>&1
}

absolute_paths() {
  sed -e 's|^\./||' -e 's|^/||' -e 's|/$||' -e '/^$/d' -e 's|^|/|'
}

remove_listed() {
  absolute_paths < "$1" | while IFS= read -r path; do
    [ -d "$path" ] || printf '%s\n' "$path"
  done | sudo xargs -r -d '\n' rm -f
}

uninstall() {
  if uses_dpkg && dpkg -s "$package" >/dev/null 2>&1; then
    sudo apt-get remove -y "$package"
  elif [ -f "${1:-$list}" ]; then
    remove_listed "${1:-$list}"
    sudo rm -rf "$list_dir"
  else
    echo "CuciCode was not installed by this script; pass the files.txt of a manual install." >&2
    exit 1
  fi
  echo "CuciCode removed. Settings and projects in ~/.config and ~/.claude are kept."
}

install() {
  need curl curl
  url=$(deb_url "${1:-}")
  [ -n "$url" ] || { echo "No .deb found in the newest release of $repo." >&2; exit 1; }
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  echo "Downloading $url"
  curl -fL "$url" -o "$work/cucicode.deb"
  if uses_dpkg; then
    sudo apt-get install -y "$work/cucicode.deb"
  else
    need ar binutils
    if command -v pacman >/dev/null 2>&1; then
      sudo pacman -S --needed --noconfirm webkit2gtk-4.1
    fi
    [ -f "$list" ] && remove_listed "$list"
    (cd "$work" && ar x cucicode.deb && tar -tf data.tar.* | absolute_paths > files.txt && sudo tar -xf data.tar.* -C /)
    sudo install -Dm644 "$work/files.txt" "$list"
  fi
  echo "CuciCode installed from $url"
}

case "${1:-}" in
  install) install "${2:-}" ;;
  uninstall) uninstall "${2:-}" ;;
  *) usage; exit 1 ;;
esac
