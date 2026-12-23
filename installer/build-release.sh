#!/usr/bin/env bash
# Bangun biner untuk satu suite Debian (jalankan di dalam container debian:<suite>, supaya cocok dengan glibc/pustaka target).
# Pemakaian: installer/build-release.sh <bookworm|trixie|forky> [direktori-keluaran]   (bawaan: dist/bin/<suite>)
set -euo pipefail
cd "$(dirname "$0")/.."
SUITE="${1:?suite diperlukan}"; OUT="${2:-dist/bin/$SUITE}"
BINS="dswm dsde dsde-panel dsde-settings ds-files ds-termul ds-text ds-media ds-document ds-emoji"
PKGS="-p dswm -p dsde -p dsapps"
UI="dsde/ui,dsde/panel,dsapps/ui"
mkdir -p "$OUT"; : > "$OUT/BUILD-NOTES"
# Kompositor native (smithay) belum pernah terverifikasi: coba dengan fitur drm+soft, bila gagal bangun tanpa itu.
if cargo build --release $PKGS --features "$UI,dswm/drm,dswm/soft" 2>&1 | tee "$OUT/../build-$SUITE.log"; then
  echo "dswm: kompositor native (DRM/libinput + renderer software) ikut terbangun." >> "$OUT/BUILD-NOTES"
else
  echo "::warning::kompositor native gagal dibangun di $SUITE; membangun tanpa fitur drm/soft"
  cargo build --release $PKGS --features "$UI" 2>&1 | tee -a "$OUT/../build-$SUITE.log"
  echo "dswm: kompositor native (draf) TIDAK terbangun; sesi memakai Wayfire/X11." >> "$OUT/BUILD-NOTES"
fi
for b in $BINS; do
  [ -x "target/release/$b" ] || { echo "biner $b tidak terbangun" >&2; exit 1; }
  install -m755 "target/release/$b" "$OUT/$b"
done
echo "Selesai: $OUT ($(cat "$OUT/BUILD-NOTES"))"
