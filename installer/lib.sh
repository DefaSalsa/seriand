# Fungsi bersama install.sh / uninstall.sh (di-source, bukan dijalankan langsung).
say()  { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mPERINGATAN:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31mGALAT:\033[0m %s\n' "$*" >&2; exit 1; }

# Suite Debian: 12 -> bookworm, 13 -> trixie, 14 -> forky (testing/sid ikut forky). SERIAND_SUITE menimpa.
detect_suite() {
  if [ -n "${SERIAND_SUITE:-}" ]; then echo "$SERIAND_SUITE"; return; fi
  [ -r /etc/os-release ] || die "/etc/os-release tidak ada: bukan Debian?"
  # shellcheck disable=SC1091
  . /etc/os-release
  [ "${ID:-}" = debian ] || die "Hanya Debian 12-14 yang didukung (terdeteksi: ${PRETTY_NAME:-$ID}). Paksa dengan SERIAND_SUITE=trixie bila yakin."
  case "${VERSION_ID:-}" in
    12) echo bookworm ;; 13) echo trixie ;; 14) echo forky ;;
    "") case "${VERSION_CODENAME:-}" in forky|sid|testing) echo forky ;; *) die "Versi Debian tidak dikenal (testing/sid? coba SERIAND_SUITE=forky)." ;; esac ;;
    *) die "Debian ${VERSION_ID} tidak didukung (hanya 12, 13, 14)." ;;
  esac
}

# Pengguna sasaran pengaturan aplikasi default, satu "nama:home" per baris.
# --all-users: semua akun biasa (UID 1000-59999); --user NAME (berulang); selain itu SUDO_USER bila ada.
target_users() {
  local n h
  if [ "${ALL_USERS:-0}" = 1 ]; then
    getent passwd | awk -F: '$3>=1000 && $3<60000 && $6!="" && $7!~/(nologin|false)$/ {print $1":"$6}'
  fi
  for n in ${USERS_ARG:-}; do h="$(getent passwd "$n" | cut -d: -f6)"; [ -n "$h" ] && echo "$n:$h" || warn "pengguna '$n' tidak ada"; done
  if [ "${ALL_USERS:-0}" != 1 ] && [ -z "${USERS_ARG:-}" ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != root ]; then
    h="$(getent passwd "$SUDO_USER" | cut -d: -f6)"; [ -n "$h" ] && echo "$SUDO_USER:$h"
  fi
  return 0
}
