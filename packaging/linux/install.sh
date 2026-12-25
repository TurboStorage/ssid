#!/bin/sh
# Installs SSID for everyone on this computer, or takes it off again:
#   sudo ./install.sh
#   sudo ./install.sh --remove
# Files: /opt/ssid, a menu entry, and the text of the password window. Reports and settings in home folders are left alone.
set -eu
umask 022
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
to=/opt/ssid
menu=/usr/share/applications/dev.storage.ssid.desktop
policy=/usr/share/polkit-1/actions/dev.storage.ssid.policy

if [ "$(id -u)" -ne 0 ]; then
  echo "Start this with sudo: sudo ./install.sh" >&2
  exit 1
fi
if [ -L "$to" ]; then
  echo "$to is a link, so nothing was changed." >&2
  exit 1
fi

if [ "${1:-}" = "--remove" ]; then
  rm -f -- "$menu" "$policy" "$to/ssid" "$to/ssid.png" "$to/README.md" "$to/LICENSE" "$to/THIRD-PARTY.md" "$to/THIRD-PARTY-LICENSES.txt"
  rm -f -- "$to"/licenses/LICENSE-*.txt
  # Only empty folders go.
  rmdir -- "$to/licenses" "$to" 2>/dev/null || true
  echo "SSID was removed."
  exit 0
fi

for file in ssid ssid.png README.md LICENSE THIRD-PARTY.md THIRD-PARTY-LICENSES.txt dev.storage.ssid.desktop dev.storage.ssid.policy licenses/LICENSE-Barlow.txt licenses/LICENSE-JetBrains-Mono.txt licenses/LICENSE-Lucide.txt; do
  if [ ! -f "$here/$file" ]; then
    echo "$file is missing next to this script, so nothing was changed." >&2
    exit 1
  fi
done

install -d -o root -g root -m 755 "$to" "$to/licenses" "$(dirname "$menu")"
install -o root -g root -m 755 "$here/ssid" "$to/ssid.new"
mv -f -- "$to/ssid.new" "$to/ssid"
install -o root -g root -m 644 "$here/ssid.png" "$here/README.md" "$here/LICENSE" "$here/THIRD-PARTY.md" "$here/THIRD-PARTY-LICENSES.txt" "$to/"
install -o root -g root -m 644 "$here"/licenses/LICENSE-*.txt "$to/licenses/"
install -o root -g root -m 644 "$here/dev.storage.ssid.desktop" "$menu"
if [ -d "$(dirname "$policy")" ]; then
  install -o root -g root -m 644 "$here/dev.storage.ssid.policy" "$policy"
else
  echo "This system has no polkit, so SSID cannot ask for a password. Start it with sudo to read inside drives." >&2
fi
echo "SSID is in the menu now. Its program is $to/ssid."
