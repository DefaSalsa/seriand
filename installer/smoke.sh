#!/usr/bin/env bash
# Uji pemasangan nyata di container Debian (dipanggil CI): install -> cek berkas, pustaka, default -> uninstall -> cek bersih.
# Pemakaian: installer/smoke.sh <direktori seriand-installer hasil stage.sh>
set -euo pipefail
S="$(cd "${1:?direktori seriand-installer}" && pwd)"
BINS="dswm dsde dsde-panel dsde-settings ds-files ds-termul ds-text ds-media ds-document ds-emoji"
export HOME=/root
"$S/install.sh" --yes --user root
fail=0
for b in $BINS; do [ -x "/usr/bin/$b" ] || { echo "HILANG: /usr/bin/$b"; fail=1; }; done
for f in /usr/share/wayland-sessions/dswm.desktop /usr/share/xsessions/dswm-x11.desktop /usr/share/applications/ds-files.desktop \
         /usr/share/applications/ds-emoji.desktop /etc/skel/.config/fcitx5/conf/quickphrase.conf /var/lib/seriand/files; do
  [ -f "$f" ] || { echo "HILANG: $f"; fail=1; }
done
# Semua pustaka bersama biner harus ada di suite ini (menguji daftar paket REQUIRED).
for b in $BINS; do
  if ldd "/usr/bin/$b" 2>&1 | grep -q "not found"; then echo "PUSTAKA HILANG untuk $b:"; ldd "/usr/bin/$b" | grep "not found"; fail=1; fi
done
want() { [ "$(xdg-mime query default "$1")" = "$2" ] || { echo "DEFAULT SALAH: $1 -> $(xdg-mime query default "$1") (harusnya $2)"; fail=1; }; }
want inode/directory ds-files.desktop; want text/plain ds-text.desktop; want application/pdf ds-document.desktop
want image/png ds-media.desktop; want video/mp4 ds-media.desktop
[ "$fail" = 0 ] || { echo "SMOKE GAGAL (pemasangan)"; exit 1; }
"$S/install.sh" --yes --user root --no-deps   # idempoten: kedua kali tak boleh gagal
"$S/uninstall.sh" --user root
for b in $BINS; do [ ! -e "/usr/bin/$b" ] || { echo "MASIH ADA: /usr/bin/$b"; fail=1; }; done
[ ! -e /var/lib/seriand ] || { echo "MASIH ADA: /var/lib/seriand"; fail=1; }
[ "$(xdg-mime query default inode/directory)" != ds-files.desktop ] || { echo "default DS Files masih terpasang"; fail=1; }
[ "$fail" = 0 ] || { echo "SMOKE GAGAL (uninstall)"; exit 1; }
echo "SMOKE LOLOS"
