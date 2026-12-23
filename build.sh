#!/usr/bin/env bash
# Seriand: bangun Zip installer untuk Debian yang sedang dipakai (12-14, amd64).
# Pemakaian: ./build.sh          (hasil: out/Seriand-installer-<suite>.zip)
#            ./build.sh test     (hanya uji unit Rust)
set -euo pipefail
cd "$(dirname "$0")"
die() { echo "ERROR: $*" >&2; exit 1; }
if [ "$(id -u)" -eq 0 ]; then SUDO=""; else SUDO="sudo"; fi

$SUDO apt-get update
$SUDO apt-get install -y --no-install-recommends build-essential pkg-config curl ca-certificates zip \
  libpam0g-dev libseat-dev libinput-dev libgbm-dev libdrm-dev libudev-dev libxkbcommon-dev \
  libwayland-dev libpixman-1-dev libegl-dev libgtk-4-dev libcairo2-dev

export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v rustup >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
rustup default stable

if [ "${1:-}" = test ]; then cargo test --workspace; exit 0; fi

SUITE="$(. /etc/os-release; echo "${VERSION_CODENAME:-}")"
case "$SUITE" in bookworm|trixie|forky) ;; *) die "Jalankan di Debian 12, 13, atau 14 (terdeteksi: ${SUITE:-tidak diketahui})";; esac

rm -rf dist out; mkdir -p dist out
cargo test --workspace
installer/build-release.sh "$SUITE"
installer/stage.sh "$SUITE" dist/bin out
(cd out && zip -qr "Seriand-installer-$SUITE.zip" seriand-installer)
echo "Selesai: out/Seriand-installer-$SUITE.zip"
