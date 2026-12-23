#!/usr/bin/env bash
# Seriand: pasang komponen Seriand (DSWM, DSDE, aplikasi DS) di Debian 12 / 13 / 14 yang sudah ada,
# lalu jadikan aplikasi DS sebagai aplikasi default (berkas, teks, PDF, media).
# Pemakaian: sudo ./install.sh [--yes] [--no-deps] [--no-defaults] [--user NAMA]... [--all-users]
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
. "$HERE/lib.sh"

ASSUME_YES=0; DO_DEPS=1; SET_DEFAULTS=1; ALL_USERS=0; USERS_ARG=""
DESTDIR="${DESTDIR:-}"   # untuk uji: pasang ke direktori tiruan (tanpa apt, tanpa pengaturan pengguna)
while [ $# -gt 0 ]; do
  case "$1" in
    -y|--yes) ASSUME_YES=1 ;;
    --no-deps) DO_DEPS=0 ;;
    --no-defaults) SET_DEFAULTS=0 ;;
    --all-users) ALL_USERS=1 ;;
    --user) shift; [ $# -gt 0 ] || die "--user butuh nama"; USERS_ARG="$USERS_ARG $1" ;;
    -h|--help) sed -n '2,5p' "$0"; exit 0 ;;
    *) die "Opsi tidak dikenal: $1 (coba --help)" ;;
  esac; shift
done

[ -n "$DESTDIR" ] || [ "$(id -u)" -eq 0 ] || die "Jalankan sebagai root: sudo ./install.sh"
SUITE="$(detect_suite)"
BIN="$HERE/bin/$SUITE"
[ -d "$BIN" ] || die "Zip ini tidak memuat biner untuk $SUITE (ada: $(ls "$HERE/bin" 2>/dev/null | tr '\n' ' '))."
if [ -z "$DESTDIR" ]; then
  [ "$(dpkg --print-architecture)" = amd64 ] || die "Baru mendukung amd64."
fi
say "Debian $SUITE terdeteksi; memasang Seriand $(cat "$HERE/VERSION" 2>/dev/null || echo '?')"
[ -f "$BIN/BUILD-NOTES" ] && sed 's/^/    /' "$BIN/BUILD-NOTES"

if [ "$ASSUME_YES" != 1 ] && [ -t 0 ]; then
  echo "Akan: memasang paket pendukung (apt), menyalin biner ke /usr/bin, menambah sesi 'Seriand' ke layar login,"
  echo "dan menjadikan DS Files/Text/Document/Media/Termul aplikasi default. Pengaturan sistem lain (display manager, sysctl, zram) TIDAK diubah."
  read -r -p "Lanjut? [y/N] " a; case "$a" in y|Y|yes) ;; *) die "Dibatalkan." ;; esac
fi

# ---- 1. Paket pendukung ----
REQUIRED="libgtk-4-1 libcairo2 libpam0g libudev1 libgbm1 libdrm2 libxkbcommon0 libegl1 libpixman-1-0 libinput10 libseat1 libwayland-server0
  wayfire xwayland xdg-utils desktop-file-utils fontconfig adwaita-icon-theme fonts-noto-core fonts-dejavu-core fonts-noto-color-emoji
  fcitx5 fcitx5-modules fcitx5-frontend-gtk3 fcitx5-frontend-gtk4 poppler-utils librsvg2-common
  libgtk-4-media-gstreamer gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav
  zip unzip zstd xz-utils bzip2 gzip tar ffmpeg tesseract-ocr tesseract-ocr-eng tesseract-ocr-ind"
# Dicoba satu per satu, tidak fatal (nama/ketersediaan beda antar suite).
OPTIONAL="p7zip-full 7zip wf-shell wayfire-plugins-extra kwin-x11 openbox picom tint2 xserver-xorg-core xserver-xorg-input-libinput xinit
  fcitx5-frontend-qt5 fcitx5-frontend-qt6 foot libegl-mesa0 libgl1-mesa-dri mesa-vulkan-drivers"
if [ "$DO_DEPS" = 1 ] && [ -z "$DESTDIR" ]; then
  say "Memasang paket pendukung (apt)"
  export DEBIAN_FRONTEND=noninteractive
  apt-get update
  # shellcheck disable=SC2086
  apt-get install -y --no-install-recommends $REQUIRED || die "Gagal memasang paket wajib. Periksa koneksi/sumber apt, atau pasang manual lalu jalankan dengan --no-deps."
  for p in $OPTIONAL; do apt-get install -y --no-install-recommends "$p" || warn "paket opsional $p tidak tersedia di $SUITE, dilewati"; done
else
  say "Melewati pemasangan paket (--no-deps/DESTDIR); pastikan dependensi sudah ada"
fi

# ---- 2. Berkas ----
R="$DESTDIR"
STATE="$R/var/lib/seriand"; mkdir -p "$STATE"
NEW="$(mktemp)"
put() { # put SUMBER TUJUAN MODE [skip-if-exists]
  local src="$1" dst="$R$2" mode="$3"
  if [ "${4:-}" = skip-if-exists ] && [ -e "$dst" ]; then return 0; fi
  install -Dm"$mode" "$src" "$dst"; echo "$2" >> "$NEW"
}
say "Menyalin biner ke /usr/bin"
for f in "$BIN"/*; do
  case "$(basename "$f")" in BUILD-NOTES) continue ;; esac
  put "$f" "/usr/bin/$(basename "$f")" 755
done
say "Menyalin sesi, entri aplikasi, dan konfigurasi"
( cd "$HERE/share" && find . -type f ! -name mimeapps.list | sed 's|^\./||' ) | while read -r rel; do
  case "$rel" in
    etc/*) put "$HERE/share/$rel" "/$rel" 644 skip-if-exists ;;   # konfigurasi milik pengguna/sistem: jangan ditimpa
    *)     put "$HERE/share/$rel" "/$rel" 644 ;;
  esac
done
# Daftar berkas terpasang (gabung dengan pemasangan sebelumnya, untuk uninstall.sh).
{ cat "$STATE/files" 2>/dev/null || true; cat "$NEW"; } | sort -u > "$STATE/files.tmp" && mv "$STATE/files.tmp" "$STATE/files"; rm -f "$NEW"
install -Dm644 "$HERE/share/mimeapps.list" "$STATE/mimeapps.list"
echo "$SUITE" > "$STATE/suite"

# ---- 3. Aplikasi default ----
if [ -z "$DESTDIR" ]; then
  update-desktop-database /usr/share/applications 2>/dev/null || true
  fc-cache -f 2>/dev/null || true
fi
if [ "$SET_DEFAULTS" = 1 ]; then
  say "Menjadikan aplikasi DS sebagai default"
  # Bawaan sistem untuk akun baru (/etc/skel) dan untuk akun tanpa berkas sendiri (/etc/xdg).
  install -Dm644 "$HERE/share/mimeapps.list" "$R/etc/skel/.config/mimeapps.list.seriand"
  [ -e "$R/etc/skel/.config/mimeapps.list" ] || cp "$R/etc/skel/.config/mimeapps.list.seriand" "$R/etc/skel/.config/mimeapps.list"
  rm -f "$R/etc/skel/.config/mimeapps.list.seriand"
  if [ -e "$R/etc/xdg/mimeapps.list" ] && ! cmp -s "$R/etc/xdg/mimeapps.list" "$HERE/share/mimeapps.list"; then
    cp -n "$R/etc/xdg/mimeapps.list" "$R/etc/xdg/mimeapps.list.seriand-bak"
  fi
  install -Dm644 "$HERE/share/mimeapps.list" "$R/etc/xdg/mimeapps.list"
  # Terminal default (x-terminal-emulator), karena DS Termul mendukung -e.
  if [ -z "$DESTDIR" ]; then
    update-alternatives --install /usr/bin/x-terminal-emulator x-terminal-emulator /usr/bin/ds-termul 60
    update-alternatives --set x-terminal-emulator /usr/bin/ds-termul
  fi
  # Per pengguna (menang atas /etc/xdg): xdg-mime default dijalankan sebagai pengguna itu.
  if [ -z "$DESTDIR" ]; then
    users="$(target_users)"
    [ -n "$users" ] || warn "Tidak ada pengguna biasa terdeteksi (dijalankan langsung sebagai root?). Default sistem sudah di /etc/xdg; untuk akun tertentu: --user NAMA atau --all-users."
    while IFS=: read -r u h; do
      [ -n "$u" ] || continue
      say "  default untuk $u"
      cp -n "$h/.config/mimeapps.list" "$h/.config/mimeapps.list.seriand-bak" 2>/dev/null || true
      runuser -u "$u" -- env HOME="$h" XDG_CONFIG_HOME="$h/.config" sh -c '
        mkdir -p "$HOME/.config"
        grep "^[a-z].*/.*=.*\.desktop" "$1" | while IFS== read -r mime app; do xdg-mime default "${app%;}" "$mime"; done' sh "$HERE/share/mimeapps.list" \
        || warn "gagal mengatur default untuk $u"
      # Konfigurasi fcitx5 (pintasan emoji) untuk pengguna yang belum punya.
      if [ -d "$R/etc/skel/.config/fcitx5" ] && [ ! -e "$h/.config/fcitx5" ]; then
        runuser -u "$u" -- sh -c 'mkdir -p "$1/.config" && cp -r /etc/skel/.config/fcitx5 "$1/.config/"' sh "$h" || true
      fi
    done <<< "$users"
  fi
fi

say "Selesai."
cat <<TXT
  - Pilih sesi "Seriand (DSWM Wayland)" / "Seriand (X11)" di layar login (GDM/LightDM/SDDM), atau dari TTY jalankan: dswm
  - Aplikasi default: DS Files (folder), DS Text (teks), DS Document (PDF), DS Media (gambar/audio/video).
    Terminal: DS Termul (x-terminal-emulator), kecuali dipasang dengan --no-defaults.
  - Pemilih emoji: Super+; (di sesi Seriand). Log keluar-masuk dulu agar pengaturan default terbaca.
  - Lepas: sudo $(basename "$HERE")/uninstall.sh   (paket apt dibiarkan)
TXT
