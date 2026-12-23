Seriand installer (Debian 12 bookworm / 13 trixie / 14 forky, amd64)
====================================================================
Memasang DSWM (window manager), DSDE (panel + Pengaturan), dan aplikasi DS (Files, Termul, Text, Media, Document, Emoji)
ke Debian yang sudah terpasang, lalu menjadikan aplikasi DS sebagai aplikasi default.

  unzip Seriand-installer-*.zip && cd seriand-installer
  sudo ./install.sh            # tambahkan --yes agar tanpa tanya; --all-users / --user NAMA untuk akun lain
  sudo ./uninstall.sh          # lepas (paket apt dibiarkan)

Yang dilakukan: pasang paket pendukung (apt), salin biner ke /usr/bin, tambah sesi "Seriand" (Wayland, native eksperimental, X11),
entri aplikasi, pemilih emoji (fcitx5, Super+;), dan atur default: folder -> DS Files, teks/markdown -> DS Text,
PDF -> DS Document, gambar/audio/video -> DS Media, terminal -> DS Termul (per pengguna lewat xdg-mime + /etc/xdg + /etc/skel).
Yang TIDAK dilakukan: mengganti display manager, sysctl/zram.
Cadangan berkas yang ditimpa: *.seriand-bak. Daftar berkas terpasang: /var/lib/seriand/files.
Status: belum diuji di mesin nyata; kompositor native masih draf (bila gagal dibangun, install.sh memakai Wayfire/X11).
