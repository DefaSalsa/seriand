#!/usr/bin/env bash
# Lepas Seriand yang dipasang install.sh: hapus berkas, bersihkan default aplikasi DS. Paket apt dibiarkan.
# Pemakaian: sudo ./uninstall.sh [--user NAMA]... [--all-users]
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
. "$HERE/lib.sh"
ALL_USERS=0; USERS_ARG=""; DESTDIR="${DESTDIR:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --all-users) ALL_USERS=1 ;;
    --user) shift; [ $# -gt 0 ] || die "--user butuh nama"; USERS_ARG="$USERS_ARG $1" ;;
    -h|--help) sed -n '2,3p' "$0"; exit 0 ;;
    *) die "Opsi tidak dikenal: $1" ;;
  esac; shift
done
[ -n "$DESTDIR" ] || [ "$(id -u)" -eq 0 ] || die "Jalankan sebagai root: sudo ./uninstall.sh"
R="$DESTDIR"; STATE="$R/var/lib/seriand"
[ -f "$STATE/files" ] || die "Tidak ada catatan pemasangan ($STATE/files)."
if [ -z "$DESTDIR" ]; then update-alternatives --remove x-terminal-emulator /usr/bin/ds-termul 2>/dev/null || true; fi
say "Menghapus berkas terpasang"
while read -r f; do [ -n "$f" ] && rm -f -- "$R$f"; done < "$STATE/files"
# Hapus direktori kosong yang tersisa dari pohon yang kita buat.
for d in /usr/share/seriand /etc/seriand; do rmdir "$R$d" 2>/dev/null || true; done
# Default: buang baris yang menunjuk ke aplikasi DS; pulihkan /etc/xdg bila ada cadangan.
strip_ds() {
  [ -f "$1" ] || return 0
  sed -i -E '/=ds-(files|text|document|media)\.desktop;?$/d' "$1"
  # Berkas yang tinggal kepala bagian saja (dibuat oleh kita) dihapus.
  grep -qE '^[^#\[[:space:]]' "$1" || rm -f "$1"
}
if [ -f "$R/etc/xdg/mimeapps.list.seriand-bak" ]; then mv -f "$R/etc/xdg/mimeapps.list.seriand-bak" "$R/etc/xdg/mimeapps.list"
elif cmp -s "$R/etc/xdg/mimeapps.list" "$STATE/mimeapps.list" 2>/dev/null; then rm -f "$R/etc/xdg/mimeapps.list"; fi
strip_ds "$R/etc/skel/.config/mimeapps.list"
if [ -z "$DESTDIR" ]; then
  while IFS=: read -r u h; do [ -n "$u" ] && { say "  bersihkan default $u"; strip_ds "$h/.config/mimeapps.list"; }; done <<< "$(target_users)"
  update-desktop-database /usr/share/applications 2>/dev/null || true
fi
rm -rf "$STATE"
say "Selesai. Paket apt (wayfire, fcitx5, dll.) tidak dihapus: pakai 'apt autoremove' bila perlu."
