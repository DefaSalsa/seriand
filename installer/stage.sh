#!/usr/bin/env bash
# Rakit isi Zip: install.sh + biner per suite + berkas pendukung.
# Pemakaian: installer/stage.sh <versi> <direktori-biner (berisi <suite>/...)> <direktori-keluaran>
# Hasil: <keluaran>/seriand-installer/ (siap di-zip oleh pemanggil).
set -euo pipefail
cd "$(dirname "$0")/.."
VER="${1:?versi}"; BINROOT="${2:?direktori biner}"; OUT="${3:?keluaran}"
S="$OUT/seriand-installer"; rm -rf "$S"; mkdir -p "$S/bin" "$S/share"
cp installer/install.sh installer/uninstall.sh installer/lib.sh installer/README.txt "$S/"
chmod +x "$S/install.sh" "$S/uninstall.sh"
for d in "$BINROOT"/*/; do [ -d "$d" ] && cp -r "$d" "$S/bin/$(basename "$d")"; done
[ -n "$(ls "$S/bin")" ] || { echo "tidak ada biner di $BINROOT" >&2; exit 1; }
I=distro/includes
mkdir -p "$S/share/usr/share" "$S/share/etc"
cp -r $I/usr/share/applications $I/usr/share/wayland-sessions $I/usr/share/xsessions $I/usr/share/seriand "$S/share/usr/share/"
mkdir -p "$S/share/etc/seriand" "$S/share/etc/skel/.config"
cp $I/etc/seriand/config "$S/share/etc/seriand/config"            # dsdm.conf (autologin) sengaja tidak ikut
cp -r $I/etc/skel/.config/fcitx5 "$S/share/etc/skel/.config/"
cp $I/etc/xdg/mimeapps.list "$S/share/mimeapps.list"
echo "$VER" > "$S/VERSION"
echo "Isi Zip: $S"; ( cd "$S" && find . -type f | sort | head -80 )
