#!/usr/bin/env sh
# Installs dunce for the current user. No sudo needed.
#
#   ./install.sh            install under ~/.local
#   PREFIX=/some/dir ./install.sh   install elsewhere (bin/ and share/ below it)
#
# To remove: delete ~/.local/bin/dunce, ~/.local/bin/dunce-diff, ~/.local/bin/dunce-mcp,
# ~/.local/share/applications/dunce.desktop, the dunce.png files under
# ~/.local/share/icons/hicolor/*/apps/ and ~/.local/share/mime/packages/dunce.xml.
#
# DUNCE_RESOURCES_ONLY=1 skips the binaries: the in-app updater has already swapped them in
# (atomically, while dunce was running) and only needs the desktop entry, icons and file types refreshed.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
prefix=${PREFIX:-$HOME/.local}

install -d "$prefix/bin" "$prefix/share/applications" "$prefix/share/mime/packages"
if [ -z "${DUNCE_RESOURCES_ONLY:-}" ]; then
  install -m 755 "$here/dunce" "$prefix/bin/dunce"
  [ -f "$here/dunce-diff" ] && install -m 755 "$here/dunce-diff" "$prefix/bin/dunce-diff"
  [ -f "$here/dunce-mcp" ] && install -m 755 "$here/dunce-mcp" "$prefix/bin/dunce-mcp"
fi
# Point Exec at the installed binary so launchers work even when ~/.local/bin is not on their PATH.
sed "s|^Exec=dunce|Exec=$prefix/bin/dunce|" "$here/dunce.desktop" > "$prefix/share/applications/dunce.desktop"
chmod 644 "$prefix/share/applications/dunce.desktop"
[ -f "$here/dunce-mime.xml" ] && install -m 644 "$here/dunce-mime.xml" "$prefix/share/mime/packages/dunce.xml"

for png in "$here"/icons/*.png; do
  size=$(basename "$png" .png)   # 16, 32, ... 512
  d="$prefix/share/icons/hicolor/${size}x${size}/apps"
  install -d "$d"
  install -m 644 "$png" "$d/dunce.png"
done

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$prefix/share/applications" 2>/dev/null || true
command -v update-mime-database >/dev/null 2>&1 && update-mime-database "$prefix/share/mime" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" 2>/dev/null || true

echo "dunce installed to $prefix"
case ":$PATH:" in
  *":$prefix/bin:"*) ;;
  *) echo "note: $prefix/bin is not on your PATH; add it to run 'dunce' from a terminal." ;;
esac
