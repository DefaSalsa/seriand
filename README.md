# Seriand

Desktop Rust untuk Debian 12 (bookworm) – 14 (forky): **DSWM**, **DSDE**, **DSDM**. Tema GTK. Dipasang lewat Zip installer.

## Build
    ./build.sh test       # uji unit Rust saja
    ./build.sh            # Zip installer di out/
Jalankan di Debian 12–14 amd64. Cara memasang: `installer/README.txt`.

## Cara kerjanya sekarang
1. **DSDM** — layar login berbasis terminal di VT1 (tanpa kompositor, aman di semua GPU): pilih user/sesi, sandi via **PAM**,
   sesi didaftarkan ke **logind**, penguncian bertahap, autologin lewat `/etc/seriand/dsdm.conf` (dihapus otomatis oleh installer).
2. **DSWM (sesi Wayland)** — mengubah `~/.config/seriand/config` menjadi `wayfire.ini` + `wf-shell.ini`, menjalankan **Wayfire**
   (+XWayland untuk aplikasi X11). Tangga fallback otomatis bila kompositor gagal cepat: penuh -> GPU tanpa blur -> renderer software.
3. **DSWM (sesi X11)** — `dswm --x11` = **KWin X11** (wobbly, blur, translucency, genie "magic lamp" ala macOS, tombol jendela di kiri
   untuk tampilan macOS) + tint2. Cadangan bila KWin tak terpasang: Openbox + picom (tanpa wobbly).
4. **DSDE** — Pengaturan (GTK4): tampilan Windows 10 / Windows 11 / **macOS** (bar atas + dock, tombol kiri, genie) / Samsung DeX / **Tablet**, tema
   terang/gelap/auto, aksen, animasi, wobbly, translucency. Perubahan langsung menulis ulang semua konfigurasi.
5. **Kompositor native Rust + backend DRM/libinput (TAHAP 2, DRAF)**: lihat bagian *Backend DRM/libinput* di bawah. Pratinjau bersarang:
   **Kompositor native Rust** (`crates/dswm/src/native.rs`, fitur `native`, TAHAP 1 — DRAF): protokol Wayland dengan klien sungguhan
   di jendela bersarang, digerakkan penuh oleh `WindowManager` (wm.rs: pindah/resize/snap/maximize/workspace/animasi/wobbly).
   Coba: `cargo run -p dswm --features native -- --native-nested` di dalam desktop yang sudah ada.

## Backend DRM/libinput (kompositor native di TTY, TAHAP 2 — DRAF)
`crates/dswm/src/drm_backend.rs` (fitur `drm`) menjalankan kompositor native langsung di TTY, tanpa Wayfire dan tanpa host Wayland/X11:
- **libseat** membuka perangkat `/dev/dri/*` dan input tanpa root (logind dari sesi DSDM, atau `seatd`); **Ctrl+Alt+F1..F12** pindah VT (DRM + libinput dijeda lalu dipulihkan), **Ctrl+Alt+Backspace** keluar.
- **DRM/KMS + GBM + EGL** (`DrmCompositor`, plane kursor/overlay otomatis); irama gambar mengikuti **VBlank**. Menggambar hanya saat ada perubahan atau animasi (`WindowManager::is_animating`), jadi saat diam tidak ada render.
- **libinput** (via udev): mouse/touchpad relatif dibatasi ke layar, tap-to-click dinyalakan, keyboard dan scroll memakai jalur yang sama dengan backend winit (`State::on_input`, generik atas `InputBackend`).
- **Pemilihan GPU**: `DSWM_DRM_DEVICES`/`WLR_DRM_DEVICES` (diisi rencana GPU DSWM) -> GPU primer seat -> sisanya; dipakai GPU pertama yang punya monitor terhubung, lalu render + scanout di GPU itu. Resolusi: `DSWM_MODE=1920x1080`, bawaan mode "preferred" EDID.
- **Kursor**: panah piksel bawaan; kursor dari klien (permukaan kursor) didukung. Tema xcursor belum.
- **Autostart** klien layer-shell (`wf-background,wf-panel,wf-dock`, ubah lewat `DSWM_AUTOSTART`).
- **Cara memakai**: pilih sesi *Seriand (DSWM native, eksperimental)*, atau `seriand.native` di baris boot, atau `DSWM_NATIVE=1`. Bila kompositor native keluar dalam < 20 dtk, DSWM otomatis turun ke tangga Wayfire. Uji manual dari TTY: `dswm --native-drm`.
- **Renderer software (Part 2)**: lihat bagian *Renderer software* di bawah; dipilih otomatis bila GL gagal dibuka.
- **Build**: `cargo build -p dswm --features drm` (butuh `libseat-dev libinput-dev libgbm-dev libdrm-dev libudev-dev libxkbcommon-dev libwayland-dev`); `build.sh` menyalakannya otomatis bila pustaka itu ada.

**Status jujur backend ini**: ditulis tanpa kompiler Rust dan tanpa akses crates.io, jadi **belum pernah dikompilasi, apalagi dijalankan di GPU/monitor nyata**. Hanya `vt_from_evdev` dan `is_animating` yang punya tes unit (logika murni). Perkirakan beberapa error API smithay 0.7 saat build pertama (`GbmFramebufferExporter::new`, `DrmCompositor::new`, `reset_state`, `EGLDisplay::new`): jalankan Actions -> CI dan kirim `backend-log`.
**Multi-monitor (draf)**: semua konektor terhubung di GPU terpilih dipakai, disusun kiri ke kanan; monitor pertama = utama (area kerja WM, panel/dock, snap; snap tidak aktif di luar area kerja). Hotplug lewat udev menambah/membuang monitor dan menyusun ulang. Jendela bisa diseret antar monitor. Layer-shell dipetakan per monitor sesuai permintaan klien (`wl_output` pada layer surface), jadi wf-panel/wf-dock/wf-background bisa tampil di tiap monitor (klien yang membuatnya per output; belum teruji). Monitor yang dicabut: layer surface-nya ditutup dan klien melepas panelnya sendiri. **(Part 1 — selesai di kode)** area kerja per monitor: lihat bagian *Area kerja per monitor*. Belum ada: monitor di beberapa GPU, tata letak/rotasi/skala per monitor, panel per monitor.
**XWayland (draf)**: `native.rs` menjalankan XWayland + WM X11 smithay (`DISPLAY` diisi otomatis; matikan dengan `DSWM_XWAYLAND=0`). Jendela X11 dikelola WM yang sama (pindah/resize/snap/wobbly/workspace); menu dan tooltip override-redirect digambar di atas di posisi minta klien. Klik menu X11 dan clipboard dua arah: lihat *Klik menu X11 & clipboard* (Part 3). Belum ada: drag-and-drop X11<->Wayland dan resize/move atas permintaan klien. Juga belum dikompilasi.
**Belum ada**: blur, dekorasi sisi-server, wobbly mesh sejati, DPMS, pengaturan libinput dari konfigurasi. "Stabil di semua Nvidia" tetap tidak bisa dijanjikan: Nvidia proprietary butuh `nvidia-drm.modeset=1` + `libnvidia-egl-gbm`, dan kegagalan EGL/GBM hanya ditangani dengan jatuh ke Wayfire.

## Panel DSDE sendiri (Part 4b)
`dsde-panel` (`crates/dsde/src/shell/`, fitur `panel`) adalah klien **layer-shell** Rust yang menggantikan `wf-panel` dan `wf-dock`: protokol Wayland ditulis sendiri (tanpa crate luar), gambar di CPU lewat cairo. `wf-background` masih dipakai untuk latar.
- **5 tampilan**: bilah penuh (Win10, DeX), bilah melayang (Win11), bilah atas + dock (macOS, Tablet). Susunan item, tinggi, melayang, translucency, tema, dan aksen mengikuti Pengaturan; perubahan dibaca ulang tiap detik.
- **Menu aplikasi**: bentuk per tampilan (daftar, grid, laci layar penuh di Tablet), gulir dengan roda mouse, klik di luar menutup.
- **Animasi**: buka/tutup menu berbeda per tampilan dan ikut saklar/durasi *Buka/tutup jendela*; pembesaran ikon dock macOS ikut saklar *Animasi*.
- **Aplikasi tersemat**: `~/.config/seriand/pinned`, satu nama berkas .desktop (tanpa akhiran) per baris.
- **Cadangan**: bila `/usr/bin/dsde-panel` tak ada, sesi memakai wf-shell seperti sebelumnya. Untuk memaksa di kompositor native: `DSWM_AUTOSTART=wf-background,wf-panel,wf-dock`.
- **Sudah diuji**: kompilasi, tes unit, dan biner nyata terhadap **kompositor tiruan** (5 tampilan tergambar, menu buka/tutup lewat klik; RSS sekitar 11 MB pada 1280x720). **Belum diuji** terhadap Wayfire atau DSWM sungguhan, layar sentuh, HiDPI, dan multi-monitor.
- **Belum ada**: ketik untuk mencari di menu, tray aplikasi (StatusNotifier), kontrol volume/jaringan (status hanya Online/Offline dan baterai), ikon SVG (ikon tanpa PNG jadi petak berhuruf), menu klik kanan, seret-dan-lepas di panel.
- **Daftar jendela** memakai `wlr-foreign-toplevel-management`; di kompositor native disediakan sejak Part 4c (lihat bawah).
- Menyeret item panel tetap dilakukan di aplikasi Pengaturan.

## Pencocokan dengan source smithay 0.7.0
Pemanggilan API utama di `native.rs`, `foreign.rs`, `drm_backend.rs`, dan `drm_soft.rs` dibaca silang dengan source smithay tag `v0.7.0` (**bukan** dikompilasi). Diperbaiki:
- `DumbFramebufferExporter` tidak ada: eksportirnya `DrmDeviceFd` (renderer software pasti gagal dikompilasi).
- `client_compositor_state` memanggil `unwrap()` pada klien XWayland: kompositor akan panik saat XWayland tersambung.
- Configure pertama layer-shell tak pernah dikirim: panel dan latar tak akan tampil.
- Layer surface yang ditutup tidak dilepas dari peta.

Masih mungkin ada error tipe/borrow yang hanya terlihat saat kompilasi.

## Daftar jendela & klik panel di kompositor native (Part 4c)
- `crates/dswm/src/foreign.rs`: server `wlr-foreign-toplevel-management` v3. Panel mendapat judul, app_id, dan status (maximized/minimized/aktif) jendela Wayland dan X11 di **semua workspace**; klik mengaktifkan (pindah workspace bila perlu), me-minimize, atau memulihkan.
- **Perbaikan penting**: sebelumnya penunjuk tidak pernah diteruskan ke permukaan **layer-shell**, sehingga panel/dock/menu tampil tetapi tidak bisa diklik di sesi native. Kini diteruskan (Overlay/Top di atas jendela, Bottom/Background di bawah), menghormati input region, tanpa memicu fokus/drag WM.
- **Diuji**: logika perubahan daftar (`taskbar.rs`) dan `task_list`/`activate` di `wm.rs`. **Belum dikompilasi**: `foreign.rs` dan perubahan `native.rs` (smithay tak tersedia; hanya lolos cek sintaks). Titik rawan saat build pertama: reexport `smithay::reexports::wayland_protocols_wlr`, `map.layers_on`, `surface_under`.
- **Sentuh (Part 4e)**: ketuk dan geser diteruskan ke klien dan panel (`wl_touch`, multi-jari); satu jari di bilah judul memindah jendela (termasuk snap di tepi, ketuk ganda = maximize), di tepi jendela me-resize. Layar sentuh dipetakan ke monitor utama. Logika pembagian jari diuji unit (`TouchRouter`); sambungan ke smithay **belum dikompilasi**, dan belum diuji di layar sentuh. Belum ada gestur (geser dari tepi, cubit, tiga jari) dan keyboard layar.
- Belum ada: popup milik layer-shell, `output_enter` per jendela, fullscreen.

## Tampilan Tablet (preset ke-5)
`Look::Tablet` (id `tablet`, Pengaturan -> Tampilan -> Tablet) melengkapi Windows 10, Windows 11, macOS, dan Samsung DeX. Seperti preset lain, semua nilainya bisa ditimpa di Kustomisasi tampilan, disimpan per tampilan (`tablet.<kunci>=<nilai>`).
- **Tata letak**: bilah status tipis di atas (36 px: menu aplikasi, jam, tray), dock melayang di bawah setinggi 88 px dengan ikon 64 px (tombol *drawer* aplikasi di kiri + aplikasi tersemat + jendela berjalan, rata tengah),
  sudut jendela 20 px, tanpa tepi, bilah judul 44 px (setinggi target sentuh), tombol jendela di kanan.
- **Mode tablet**: jendela baru langsung maximize (`Layout::auto_maximize`, hanya tampilan ini); tetap bisa di-restore atau di-snap seperti biasa.
- **Animasi** (profil sendiri, tiap item tetap bisa diatur/dimatikan): buka muncul dari tengah 280 ms, tutup 200 ms, minimize 320 ms, pindah workspace 320 ms (geser panjang dan lembut), kurva halus, wobbly pegas lembut,
  blur 28, translucency bilah/panel 0.78.
- **Tes unit baru**: `tablet_look_is_touch_sized_and_distinct`, `tablet_overrides_are_separate_and_roundtrip` (core), `tablet_opens_windows_maximized_and_restores` (wm), `tablet_dock_with_drawer_button_and_status_bar` (panel).
- **Jujur**: ini preset visual + animasi + perilaku jendela. **Belum ada**: gestur sentuh (geser dari tepi, cubit, tiga jari), keyboard layar, rotasi layar otomatis, dan drawer aplikasi layar penuh
  (tombol drawer sementara membuka menu Start biasa). Belum dikompilasi/dijalankan (sandbox tanpa Rust); `./build.sh test` dulu.

## Klik menu X11 & clipboard (Part 3)
**Klik pada jendela override-redirect** (menu klik-kanan, dropdown, tooltip aplikasi X11 via XWayland): sebelumnya hanya digambar, klik jatuh ke jendela di bawahnya karena bukan bagian `WindowManager`.
Kini `State::or_target` mencari menu teratas di bawah kursor (`input::topmost_hit`, murni dan diuji unit: yang terakhir = teratas, tepi kanan/bawah eksklusif) dan `pointer_target` memilihnya lebih dulu.
Tekan tombol pada menu langsung diteruskan ke klien tanpa mengubah fokus, tanpa drag, dan tanpa memicu bilah judul WM; gerak kursor di atas menu juga diteruskan (hover item), kecuali saat drag/resize jendela sedang berjalan.
**Clipboard dua arah X11 <-> Wayland** (clipboard biasa **dan** seleksi primer/klik tengah), memakai jembatan XWM smithay:
- Wayland -> X11: `SelectionHandler::new_selection` mengumumkan ke XWM (`xwm.new_selection`), data diminta aplikasi X11 lewat `send_selection` dengan pipa yang disalurkan event loop (`State::loop_handle`).
- X11 -> Wayland: `XwmHandler::new_selection` memasang seleksi di data device / primary selection Wayland; `send_selection` membaca isi dari klien Wayland pemilik; `cleared_selection` hanya membersihkan bila seleksi aktif memang berasal dari X11.
- **Perbaikan Part 1**: `SeatHandler::focus_changed` dulu kosong, sehingga klien Wayland tidak pernah mendapat fokus clipboard (Ctrl+V tak jalan, bahkan antar klien Wayland). Kini fokus data device + primary selection mengikuti fokus keyboard. `PrimarySelectionState` ditambahkan.
- **Kebijakan akses**: aplikasi X11 hanya boleh membaca/menulis clipboard saat jendela X11 yang fokus (atau ada menu override-redirect terbuka), supaya aplikasi X11 di latar tak mengintip clipboard aplikasi Wayland. Ini kebijakan sederhana, bukan sandbox.
- Konversi tipe (mis. `UTF8_STRING` <-> `text/plain;charset=utf-8`) dikerjakan smithay/XWM; gambar dan jenis lain tergantung daftar MIME yang diumumkan pemiliknya.
- Belum ada: drag-and-drop X11<->Wayland, manajer clipboard lewat `wlr-data-control`, riwayat clipboard, dan menutup menu X11 saat klik di luar (bergantung perilaku grab pointer XWayland).
- **Status jujur**: belum dikompilasi/dijalankan (sandbox tanpa Rust). Tebakan API smithay 0.7 yang paling mungkin meleset: tanda tangan `xwm.send_selection(.., loop_handle)`, bentuk galat `request_*_client_selection`, dan apakah `allow_selection_access` wajib diimplementasi.
  Tes unit baru: `topmost_hit_picks_last_and_respects_edges`.

## Renderer software (Part 2 — CPU, tanpa EGL/GBM/OpenGL)
Untuk VM tanpa 3D, GPU yang EGL/GBM-nya bermasalah, dan Nvidia yang jalur GL-nya tak bisa dibuka. `crates/dswm/src/drm_soft.rs` (fitur `soft`) menggambar adegan DSWM di **CPU lewat pixman**
dan menampilkannya lewat **dumb buffer DRM/KMS** (`DumbAllocator` + `DumbFramebufferExporter`, XRGB/ARGB8888 linear). Yang dibutuhkan hanya KMS (`/dev/dri/card*`) dan memori biasa.
- **Satu adegan, dua renderer**: `scene_elements` / `cursor_elements` / `layer_elems` di `native.rs` kini generik atas renderer, jadi jendela, layer-shell, popup, XWayland,
  animasi buka/tutup/minimize/workspace, translucency, dan multi-monitor memakai kode yang sama persis dengan jalur GL. Loop sesi, libinput, VT-switch, hotplug disalin dari `drm_backend.rs`.
- **Pemilihan renderer** (`seriand_core::gpu::parse_renderer`, diuji unit): `DSWM_RENDERER` atau `seriand.renderer=` di baris boot: `gl` (GL saja), `soft` (CPU saja), `auto` (bawaan).
  `auto` = coba GL; bila **GPU gagal dibuka** (GBM/EGL/renderer error; terjadi sebelum soket Wayland dibuat, jadi aman diulang) langsung turun ke CPU di proses yang sama.
  Bila rencana GPU sudah bilang GL tak layak (`seriand.safe`, `seriand.gpu=software`, VM bochs/vbox, simpledrm), DSWM langsung memakai CPU tanpa mencoba EGL.
  `dswm --native-soft` memaksa CPU; `dswm --gpu-info` mencetak renderer yang akan dipakai.
- **Pengaman layar hitam**: render/queue_frame gagal 30 kali beruntun (`FailCounter`, diuji unit; mis. driver menolak dumb buffer) -> `run` keluar dengan galat; karena itu cepat, tangga fallback
  turun ke Wayfire (pixman) lalu sesi X11.
- **Hemat CPU/RAM**: menggambar hanya saat ada perubahan/animasi dan hanya area rusak; kursor memakai plane kursor bila driver punya; dua dumb buffer per monitor (~16 MB di 1080p), tanpa tekstur GPU.
  **Wobbly dimatikan** di mode ini (menskalakan jendela tiap frame mahal di CPU) kecuali `DSWM_SOFT_FX=1`; animasi lain dan translucency tetap jalan. Klien shell (wf-panel/dock) dijalankan dengan `GSK_RENDERER=cairo` dan `LIBGL_ALWAYS_SOFTWARE=1`.
- **Nvidia**: bila EGL/GBM Nvidia gagal (mis. `libnvidia-egl-gbm` hilang), DSWM jatuh ke jalur ini asalkan `nvidia-drm.modeset=1` (tanpa modeset tidak ada KMS sama sekali, sehingga tetap jatuh ke sesi X11).
  Apakah driver proprietary Nvidia menerima dumb buffer di semua generasi GPU **belum diverifikasi**; "stabil di semua Nvidia" tetap berarti: GL bila bisa, CPU bila tidak, X11 bila KMS pun tak ada.
- **Build**: `cargo build -p dswm --features soft` (butuh `libpixman-1-dev` selain dependensi `drm`); `build.sh` menyalakannya otomatis bila `pixman-1` ada. CI job `backend` kini membangun dan menguji fitur `soft`.
- **Status jujur**: ditulis tanpa kompiler Rust dan tanpa akses crates.io; **belum dikompilasi, belum dijalankan**. Tes unit baru (`renderer_choice`, `soft_config_drops_wobbly_only`,
  `fail_counter_gives_up_and_resets`, `formats_are_linear_32bit`) belum pernah dijalankan. Tebakan API smithay 0.7 yang paling mungkin meleset saat build pertama:
  `DumbAllocator::new`, `PixmanRenderer::new()` (tipe galatnya), argumen `DrmCompositor::new` tanpa GBM,
  dan batas `Bind<DumbBuffer>` untuk `render_frame`. Jalankan Actions -> CI dan kirim `backend-log`.
- Belum ada: pengujian di VM/GPU nyata, pengukuran kecepatan/RAM, blur, damage tracking khusus CPU di luar bawaan `DrmCompositor`, pilihan `seriand.renderer` di menu boot ISO.

## Area kerja per monitor (Part 1)
`wm.rs`: tiap monitor punya `Monitor { full, work }` (`work` = layar dikurangi panel/dock monitor itu, dihitung dari `non_exclusive_zone` tiap output).
- **Maximize/snap berlaku di monitor mana pun**: jendela di-maximize/snap pada monitor tempat ia berada; snap dengan mouse memakai monitor di bawah kursor. Restore kembali ke ukuran asal.
- **Tepi antar-monitor tidak memicu snap** (kursor bisa menyeberang bebas); hanya tepi luar susunan monitor yang aktif. Di atas panel tidak ada snap.
- **Hotplug**: jendela ter-snap/maximize dihitung ulang pada area kerja baru (panel berubah ukuran juga memicu ini lewat commit layer-shell); jendela yang monitornya dicabut dipindah ke monitor terdekat.
- **Super+Shift+Kiri/Kanan** memindah jendela ke monitor sebelah dengan zona snap dipertahankan. Jendela baru muncul di monitor tempat kursor berada. Animasi minimize/genie/geser workspace memakai monitor jendela itu.
- Belum: workspace terpisah per monitor, tata letak non-horizontal/rotasi/skala, snap preview overlay. Kode belum dikompilasi (tak ada Rust di sandbox); 8 tes unit baru ada di `wm.rs` dan `input.rs`.

## Kustomisasi tampilan & animasi
Empat preset (Windows 10/11, macOS, DeX) hanyalah titik awal. Pengaturan -> **Kustomisasi tampilan** menimpa preset yang sedang aktif, dan **tiap tampilan menyimpan timpaannya sendiri**
(`<tampilan>.<kunci>=<nilai>` di `~/.config/seriand/config`, mis. `macos.corner_radius=14`). Tombol "Kembalikan tampilan ini ke preset" menghapus semuanya.
- **Tata letak**: panel di atas/bawah, panel melayang/penuh, tinggi panel, ikon tengah/kiri, menu Start, dock, bilah atas, tombol jendela kiri/kanan, sudut membulat, tinggi bilah judul, tebal tepi.
- **Gerak & efek**: kurva (linear / melambat / halus / pegas), efek buka-minimize (fade+zoom / muncul dari tengah / genie), wobbly aktif + kekakuan + redaman, kekuatan blur, opasitas bilah (translucency).
- **Animasi per jenis, terpisah per tampilan**: saklar dan durasi buka/tutup, minimize, workspace, dan snap (snap tanpa durasi) disimpan per tampilan
  (`win11.anim_minimize=false`, `macos.anim_workspace_ms=500`). Berkas lama dengan `anim_*` global tetap terbaca sebagai nilai awal. Semua nilai dijepit ke rentang aman saat dibaca.
- **Susunan panel bebas**: tiap item (Menu Start, aplikasi tersemat, jendela berjalan, tray & status, jam) bisa ditaruh di kiri/tengah/kanan, diurutkan, atau disembunyikan
  (`win11.panel=left:clock,start;center:;right:pinned`). Tanpa susunan kustom, perilaku bawaan tampilan tidak berubah. Di Wayfire diterjemahkan ke widget wf-panel
  (`menu`, `launchers`, `window-list`, `tray volume network battery`, `clock`); nama `launchers` belum diverifikasi terhadap wf-panel sungguhan, dan peletakan per-ikon di sini hanya model DSDE.
- Diterjemahkan ke Wayfire, KWin, picom, wf-shell, dan CSS GTK. Dikover tes unit baru (`overrides_apply_and_roundtrip`, `custom_overrides_per_look_and_reset`), **belum dikompilasi di sandbox** (tak ada Rust); UI GTK4-nya juga belum diuji.
- **Seret-dan-lepas**: di Pengaturan, item panel diseret dengan kursor antar Kiri/Tengah/Kanan/Disembunyikan; posisi lepas menentukan urutan, dan hasilnya langsung disimpan dan diterapkan. Itu terjadi pada bilah pratinjau di jendela Pengaturan, **bukan** menyeret langsung di panel Wayfire (wf-panel pihak ketiga tak mendukungnya; baru mungkin bila panel DSDE sendiri sudah dipakai). Kode GTK4-nya belum pernah dikompilasi.
- Belum ada: item panel selain lima di atas (mis. widget pihak ketiga), dan menyeret langsung di panel sungguhan.

## DSWM: perilaku jendela (wm.rs / input.rs)
Inti WM floating ini murni Rust tanpa dependensi (diuji unit), dipakai kompositor native; sesi Wayfire/KWin memakai pengaturan setara lewat konfigurasi.
- **Minimize/restore beranimasi**: jendela menyusut ke panel/dock sambil memudar (atas bila panel di atas tanpa dock), dan sebaliknya saat dipulihkan. Mengikuti saklar dan durasi Minimize per tampilan; mati = langsung.
- **Pindah workspace beranimasi**: isi workspace bergeser horizontal (saklar/durasi Workspace per tampilan). Jendela bisa dikirim ke workspace lain.
- **Snap**: tepi atas = maximize, kiri/kanan = setengah, **sudut = seperempat**; juga lewat pintasan. Wobbly saat snap hanya bila animasi Snap aktif.
- **Pintasan**: `Super+Q`/`Alt+F4` tutup, `Super+Up/Down` maximize/restore, `Super+Left/Right` snap setengah, `Super+M` minimize, `Super+Shift+M` pulihkan terakhir,
  `Super+1..9` pindah workspace, `Super+Shift+1..9` kirim jendela ke workspace, `Alt+Tab` / `Alt+Shift+Tab` ganti fokus, `Alt/Super`+seret = pindah, `Alt/Super`+klik kanan = resize.
- **Klik ganda bilah judul**: maximize/restore (kompositor native).
- Belum ada: fullscreen, always-on-top, multi-monitor, aturan jendela per aplikasi, pintasan yang bisa diatur, fokus mengikuti kursor, titik minimize yang tepat di tombol panel (sekarang tengah bawah/atas layar).
- Semua kode ini **belum dikompilasi/diuji** di sandbox (tak ada Rust): tes unitnya baru ditulis, jalankan `./build.sh test`.

## Animasi per tampilan
Tiap tampilan punya profil gerak sendiri (`Look::animations()` di seriand-core), yang diterjemahkan ke Wayfire (Wayland), KWin (X11), dan picom (cadangan X11):

| | Win10 | Win11 | macOS | DeX |
|---|---|---|---|---|
| buka/tutup | fade 150 ms | zoom 220 ms | zoom 300 ms | zoom 240 ms |
| kurva | circle | circle | sigmoid | circle |
| minimize | zoom | zoom | genie (squeezimize / magic lamp) | zoom |
| pindah workspace | 200 ms | 280 ms | 350 ms | 260 ms |
| snap jendela | crossfade | wobbly | wobbly | wobbly |
| translucency bilah/panel | tidak | 0.82 | 0.70 | 0.86 |

- **Animasi per item** (Pengaturan -> "Animasi per item"): *Buka/tutup jendela*, *Minimize*, *Pindah workspace*, *Snap jendela* masing-masing punya saklar
  sendiri dan (kecuali Snap) kolom durasi ms sendiri (0 = bawaan tampilan; nilai buatan pengguna final, tidak ikut skala Cepat/Lambat). Disimpan sebagai
  `anim_<item>=true|false` dan `anim_<item>_ms=<ms>` di `~/.config/seriand/config`, lalu diterjemahkan ke Wayfire, KWin (`slideEnabled`, `magiclampEnabled`,
  `fadeEnabled`), dan picom (`fading`). Saklar "Animasi" global tetap mematikan semuanya. Mati = durasi `0ms` (bukan sekadar tidak ditulis), karena bawaan Wayfire beranimasi.
- **Tema "Otomatis"**: gelap pukul 18:00-05:59, terang selain itu (berdasarkan jam lokal). DSWM dan Pengaturan memakai aturan yang sama.
- **Kecepatan animasi** (Pengaturan: Cepat / Normal / Lambat = x0.65 / x1 / x1.5): menskalakan semua durasi dan mengencangkan/mengendurkan pegas wobbly.
  Di X11 diteruskan ke KWin lewat `kdeglobals` (`AnimationDurationFactor`).
- Wobbly Win10 sengaja mati (profilnya flat); tiga tampilan lain memakainya saat saklar Wobbly aktif dan GPU sehat.
- Mematikan "Animasi" membuat durasi 0 dan membuang efek minimize/snap.
- Keterbatasan Wayfire: durasi buka dan tutup satu nilai bersama (`close_ms` hanya dipakai kompositor native); opasitas jendela tak-fokus tidak tersedia
  (hanya di sesi X11 lewat KWin/picom).
- **Belum diverifikasi terhadap Wayfire sungguhan**: nama opsi `minimize_animation`, `minimize_duration`, `squeezimize_duration` (Wayfire >= 0.8; versi lama mengabaikannya),
  kurva `sigmoid`, serta `duration` pada `[vswitch]` dan `[expo]`. Yang sudah dicocokkan dengan konfigurasi Wayfire nyata: `duration`/`zoom_duration`/`fade_duration`
  dengan format `<ms>ms <kurva>`, kurva `linear`/`circle`, `[grid] type = wobbly|crossfade|none`, `[wobbly] friction/spring_k/grid_resolution`.

## Installer Zip untuk Debian 12-14 (GitHub Actions)
Zip berisi `install.sh` yang memasang Seriand di Debian yang sudah ada dan menjadikan aplikasi DS (Files, Text, Document, Media) sebagai default.
- **Bangun**: Actions -> *Installer Zip (Debian 12-14)* -> Run workflow (atau dorong tag `v*` untuk rilis otomatis). Tiap suite (bookworm/trixie/forky) dibangun di container `debian:<suite>`, dites (`cargo test --workspace`), lalu **diuji pemasangan nyata** (`installer/smoke.sh`: install -> cek berkas, `ldd` tanpa pustaka hilang, default xdg-mime -> uninstall -> bersih). Hasil: artifact `Seriand-installer` (`Seriand-installer-<versi>.zip` + `SHA256SUMS`).
- **Pakai**: `unzip Seriand-installer-*.zip && cd seriand-installer && sudo ./install.sh` (`--yes`, `--no-deps`, `--no-defaults`, `--user NAMA`, `--all-users`). Lepas: `sudo ./uninstall.sh`. Detail di `installer/README.txt`.
- **Tidak diubah**: display manager, sysctl/zram. Tanpa `--no-defaults`, `x-terminal-emulator` diarahkan ke DS Termul. Sesi "Seriand" ditambahkan ke layar login yang ada.
- **Status jujur**: skrip diuji lokal (DESTDIR dan akun uji, biner tiruan) tetapi **workflow belum pernah dijalankan**; kompilasi GTK4 di Debian 12 (GTK 4.8) dan kompositor native (bila gagal, dibangun tanpa `drm/soft` dan dicatat di `BUILD-NOTES`) baru terlihat di CI. Nama paket pendukung per suite belum diverifikasi di apt nyata; smoke test akan menunjukkan yang salah.

## Font emoji & pemilih emoji (juga di aplikasi non-GTK)
- **Font**: `fonts-noto-color-emoji` (emoji berwarna, otomatis dipakai fontconfig) di `seriand.list.chroot`.
- **Pemilih lewat pintasan (fcitx5)**: GTK punya `Ctrl+.` sendiri, tetapi tidak ada di Qt, X11, SDL, atau terminal. ISO memasang **fcitx5** (+ modul emoji, frontend GTK3/GTK4; Qt5/Qt6 dicoba di hook karena nama paket beda antar suite).
  Tekan **Super+;**, **Super+\`** atau **Super+.**, ketik nama emoji (mis. `smile`), pilih dengan angka/panah, Enter. fcitx5 dijalankan otomatis oleh semua sesi (Wayfire `[autostart] ime`, autostart kompositor native, sesi X11); `XMODIFIERS`/`QT_IM_MODULE`/`GTK_IM_MODULE`/`SDL_IM_MODULE=fcitx` dari `seriand_core::runtime::IME_ENV`.
- **text-input-v3 + input-method-v2 di kompositor native** (`native.rs`): `TextInputManagerState` + `InputMethodManagerState` dipasang, `InputMethodHandler` melacak popup kandidat fcitx5 lewat `PopupManager` (digambar sebagai anak jendela yang sedang mengetik, ikut posisi/animasi jendela). Fokus text-input mengikuti fokus keyboard (diurus smithay di `KeyboardTarget for WlSurface`) dan papan ketik IME (grab) lewat `KeyboardHandle::input` yang sama. Global input-method terbuka untuk semua klien (`|_| true`, seperti anvil): klien lokal mana pun bisa mendaftar sebagai IME. Wayfire sudah punya protokol ini sendiri.
- **Tombol di panel**: item **Pemilih emoji** (`PanelItem::Emoji`, id `emoji`) tampil bawaan di sisi kanan sebelum tray (dan di bilah atas macOS/Tablet); bisa digeser/disembunyikan di Pengaturan -> susunan panel. Klik membuka **`ds-emoji`** (`crates/dsapps/src/bin/ds-emoji.rs`): pemilih emoji GTK4 yang **menyalin ke clipboard** (tempel dengan Ctrl+V). Proses tersembunyi tetap hidup sampai ada yang menyalin hal lain (maks 10 menit), karena clipboard hilang saat pemilik keluar. wf-panel tak punya padanan item ini (hanya dsde-panel).
- **Pengaturan**: bagian *Pemilih emoji* memilih pintasan aktif (minimal satu), disimpan ke `~/.config/fcitx5/conf/quickphrase.conf` (`seriand_core::ime`, diuji) lalu `fcitx5-remote -r`; ada tombol "Buka pemilih emoji".
- **Status jujur**: tes unit lolos (seriand-core 56, dsde 25) dan `dsde-panel` terkompilasi. **Belum dikompilasi**: `native.rs` (smithay tak tersedia di sandbox; API dibaca silang dengan source smithay v0.7.0 dan pola anvil), `ds-emoji` dan UI Pengaturan (GTK4). **Belum dicoba**: fcitx5 di sesi nyata, popup kandidat di kompositor native (posisi dari `text_input_rectangle`), glif emoji di panel (butuh font Noto Color Emoji), `misc.insert-emoji` pada `GtkText` di GTK 4.8-4.18. Belum ada: klik mouse pada popup kandidat, pintasan di Wayfire (memakai input-method bawaan Wayfire), memasukkan emoji langsung dari `ds-emoji` ke aplikasi yang fokus (butuh `virtual-keyboard`/`wtype`).

## Hemat RAM (target < 512 MB)
Target ini adalah **tumpukan desktop Seriand** (kompositor, panel/dock/wallpaper, DSDM, PipeWire, NetworkManager, dan layanan sistem pendukung),
bukan aplikasi pengguna. Firefox dan sejenisnya tidak dihitung; Calamares hanya memakai RAM saat memasang. Di ISO live, berkas yang ditulis
juga memakan RAM.
- **Ukur dulu**: `sudo dswm --ram-info` mencetak total/terpakai/tersedia dan PSS tiap proses tumpukan, lalu jumlahnya terhadap 512 MB.
  Tanpa sudo, proses milik root dibaca sebagai RSS yang menghitung ganda memori bersama (angka terlalu besar).
- **Penurunan otomatis** (sesi Wayland): tiap 30 dtk DSWM memeriksa RAM. Bila tersedia < 350 MB atau tumpukan > 80% anggaran, blur dimatikan;
  bila tersedia < 200 MB atau tumpukan > 512 MB, wobbly ikut dimatikan. Hanya turun, tidak naik lagi dalam satu sesi. Ini menghemat tenaga GPU/VRAM dan
  sedikit RAM, **bukan** penghemat utama; yang utama adalah daftar proses di bawah.
- **Sesi X11 dengan RAM sempit** (tersedia < 700 MB saat mulai, atau opsi boot `seriand.lowram`): KWin dilewati, dipakai Openbox + picom
  (tanpa wobbly) yang jauh lebih ringan.
- **Penghematan sistem**: swap zram zstd 50% (`/etc/default/zramswap`), `zswap` dimatikan, `vm.swappiness=150` + `page-cluster=0`,
  jurnal hanya di RAM maks 16 MB, `MALLOC_ARENA_MAX=2` untuk semua proses sesi, layanan Bluetooth/CUPS/ModemManager/timer apt dimatikan,
  tanpa paket rekomendasi.
- **Sumber RAM terbesar yang diketahui** (belum diukur di perangkat nyata): Wayfire beserta pustaka Mesa/Nvidia yang dipetakan, tiga proses GTK dari wf-shell
  (panel, dock, wallpaper; wallpaper didekode penuh sebesar layar), KWin di sesi X11, dan PipeWire + WirePlumber.

## GPU & fallback (Nvidia, hybrid, VM)
DSWM memilih perangkat dan mode render sendiri; semuanya bisa dilihat dengan `dswm --gpu-info` (lampirkan keluarannya bila melapor bug GPU).
- **Deteksi** (`crates/seriand-core/src/gpu.rs`): membaca kartu DRM + driver yang terikat. Nvidia proprietary dipakai di Wayland hanya bila
  `nvidia_drm.modeset=Y`; kartu tanpa driver / simpledrm -> software. Laptop hybrid (Intel/AMD + Nvidia): iGPU jadi primer, Nvidia sekunder
  (`WLR_DRM_DEVICES`), sehingga port HDMI yang tersambung ke Nvidia tetap bisa dipakai.
- **Nvidia tanpa driver proprietary** (GPU lama, modul DKMS gagal/ditolak Secure Boot, atau driver Debian terlalu baru/lama untuk GPU itu):
  `seriand-gpu.service` (sebelum DSDM) memuat **nouveau** dengan KMS, sehingga tetap dapat OpenGL berakselerasi, bukan software.
- **Tangga fallback** bila kompositor keluar dalam < 20 detik: `penuh` -> `GPU tanpa blur` -> `GPU utama saja` (hanya hybrid) -> `software` ->
  `software minimal` (tanpa animasi) -> **sesi X11** (`startx`, driver Nvidia jalan tanpa modeset di X11). Anak tangga yang terbukti stabil
  diingat di `~/.cache/seriand/gpu-state`; bila boot sebelumnya macet/mati sebelum stabil, boot berikutnya mulai satu anak tangga lebih rendah.
  Hapus ingatan: `dswm --gpu-reset` atau `seriand.gpu=reset`. (Di ISO live ingatan hilang saat reboot: pakai opsi boot di bawah.)
- **Opsi baris boot**: `seriand.gpu=igpu` (abaikan Nvidia proprietary, bagus untuk laptop hybrid), `seriand.gpu=software`, `seriand.safe` (= software),
  `seriand.gpu=reset`. Env setara: `DSWM_GPU=...`, `DSWM_FORCE_SOFTWARE=1`.
- Aplikasi Pengaturan memakai caps anak tangga yang sedang aktif, jadi tidak menyalakan blur/wobbly yang sengaja dimatikan fallback.

## Status jujur
- **Terverifikasi di sandbox (Part 4b)**: 138 tes unit lolos (seriand-core, dsdm, dsde termasuk panel; dswm tanpa smithay) dan `dsde-panel` dikompilasi, lalu dijalankan terhadap kompositor tiruan. Dua bug konfigurasi lama diperbaiki (nilai kustom tak valid menghapus timpaan; `anim_*_ms` global menjadi timpaan per tampilan saat dibaca ulang). **Tidak terverifikasi**: UI GTK4 (`dsde-settings`), fitur smithay (`native`/`drm`/`soft`), dan seluruh bagian ISO.
  bagian "Animasi per item" ditulis mengikuti pola kode yang sudah ada, kompilasi pertama bisa meminta perbaikan kecil), fitur `native`/smithay, dan seluruh bagian ISO.
- **Belum pernah di-boot atau dijalankan di mesin nyata.** Jalankan `./build.sh test` lebih dulu. Belum teruji: boot ISO,
  login PAM nyata, Wayfire/KWin dengan konfigurasi ini, Calamares, Nvidia, RAM.
- **Kompositor native belum selesai dan belum pernah dikompilasi** (sandbox pembuat tanpa akses crates.io; file hanya lolos cek sintaks).
  Perkirakan beberapa error API smithay saat build pertama: jalankan Actions -> CI dan kirim `backend-log`. Layer-shell (panel/dock/wallpaper) sudah ditambahkan sebagai draf (juga belum dikompilasi). Layer-shell (panel/dock/wallpaper) sudah ditambahkan sebagai draf, juga belum dikompilasi. Belum ada (TAHAP 2):
  backend DRM/GBM/libinput/libseat (tanpa ini tidak bisa jadi sesi TTY), XWayland, blur, dekorasi sisi-server,
  dan wobbly mesh sejati (tahap 1 meregangkan jendela ke kotak 4 sudut pegas). Karena itu sesi nyata tetap memakai Wayfire.
- **Wobbly di semua server grafis**: Wayland = Wayfire; X11 = KWin. Keduanya paket pihak ketiga, bukan Rust buatan sendiri.
- Sudut membulat dan tombol kiri ala macOS tidak bisa lewat dekorasi server Wayfire (bisa di KWin/X11 dan di aplikasi GTK).
- **RAM < 512 MB** belum diukur di perangkat nyata, jadi angka ini **belum bisa dijanjikan**. Alatnya sudah ada (`dswm --ram-info`); lihat bagian *Hemat RAM*. KWin di X11 dan Calamares saat memasang memakai RAM lebih besar.
- **Nvidia**: driver proprietary + `nvidia-drm modeset=1` + deteksi per-kartu + fallback nouveau + tangga fallback + sesi X11 cadangan (lihat *GPU & fallback*).
  "Stabil di semua Nvidia" tetap **tidak bisa dijamin tanpa uji per generasi GPU**. Belum teruji di perangkat keras sungguhan: logika keputusan hanya
  diuji sebagai unit test (data kartu buatan). Hal yang diketahui: driver Debian hanya mendukung Maxwell ke atas (Debian 14 mungkin memakai cabang
  driver yang menjatuhkan Maxwell/Pascal/Volta; kartu itu otomatis ke nouveau, yang berjalan tetapi lambat/tanpa reclocking penuh); Secure Boot menolak
  modul DKMS yang belum ditandatangani (jatuh ke nouveau/software); laptop hybrid dengan monitor eksternal di port Nvidia adalah kasus paling rawan.
  Deteksi "macet tanpa keluar" (layar hitam, kompositor tetap hidup) tidak bisa dikenali otomatis: hanya lewat ingatan boot-gagal atau opsi boot manual.
- Paket yang namanya tak sama di Debian 12/13/14 (firmware-intel-graphics, firmware-nvidia-graphics, libnvidia-egl-gbm1, libnvidia-egl-wayland1) dipasang satu-satu secara best-effort di hook, supaya satu yang hilang tidak menggagalkan `lb build`.
- Paket opsional (wf-shell, kwin-x11, polkit, wayfire-plugins-extra) dipasang best-effort di hook; bila suite tidak punya, fiturnya hilang tanpa menggagalkan build.

## Aplikasi DS (crate `dsapps`, GTK4)
Kelima aplikasi bawaan dibuat sendiri; `foot` tetap dipasang hanya sebagai terminal cadangan.
- **DS Files** (`ds-files`): jelajah, buka dengan aplikasi DS, salin/potong/tempel, ganti nama, Sampah, folder/berkas baru, tersembunyi, riwayat mundur/maju. **Menu klik kanan** (Part 5f): pada item = Buka, Salin, Potong, Tempel, Ganti nama, Pindahkan ke Sampah, Folder/Berkas baru, Muat ulang; di ruang kosong = Tempel, Folder/Berkas baru, Muat ulang. Klik kanan pada item yang belum terpilih memilihnya dulu; item yang tak berlaku (mis. Ganti nama untuk banyak item) tampil redup. **Seret-dan-lepas** (Part 5g): seret item terpilih ke folder lain di daftar (lepas di atas baris folder = masuk folder itu, di ruang kosong = folder yang sedang dibuka). Dari jendela ini = pindah, tahan Ctrl = salin; dari aplikasi lain ke DS Files = salin. Nama bentrok diberi nomor; folder tak bisa dilepas ke dalam dirinya sendiri. **Sorotan folder tujuan** saat menyeret (baris folder di daftar dan di panel Tempat diberi warna pilihan tema GTK), **seret ke panel Tempat** (Beranda, Desktop, Dokumen, Unduhan, ...), dan **seret keluar** ke aplikasi lain (daftar berkas GTK `FileList`) sudah ada di kode. **Kompres/Ekstrak** (menu klik kanan): zip, tar, tar.gz/bz2/xz/zst, 7z, serta gz/bz2/xz/zst untuk satu berkas. **Ekstrak format lain lewat `7z x`** (hanya ekstrak, `Format::Gen7`): iso, deb/udeb, rpm, cab, cpio, squashfs, lzma, arj, lzh/lha, dmg, zipx, wim, vhd/vhdx, Z; dokumen berbasis zip (docx, epub, ...) sengaja tidak dikenali sebagai arsip. **Teruji sungguhan** (kompres lalu ekstrak, isi dibandingkan): zip, tar, tar.gz, tar.xz, tar.bz2, gz, xz, bz2; **belum teruji sungguhan** (program tak ada di sandbox, hanya susunan perintah): zst, tar.zst, 7z, rar, dan format 7z lain. **RAR** hanya ekstrak (lewat `7z x`; `p7zip-full` sudah ada di daftar paket ISO; RAR5/berkunci tergantung versi 7z); pilih algoritma dan level (1-9, zstd 1-19) di dialog Kompres; berjalan di thread terpisah. Memakai program luar `zip unzip tar gzip bzip2 xz zstd 7z` (`archive.rs`, 7 tes termasuk uji bolak-balik tar.gz sungguhan). **Ikon** (tema GTK): panel Tempat, menu klik kanan, tombol alat, dan daftar berkas; folder Unduhan memakai `folder-download`, Dokumen `folder-documents`, dst., arsip `package-x-generic`. **Belum teruji di layar nyata**: seret keluar ke aplikasi lain, sorotan, dan ikon.
- **DS Termul** (`ds-termul`): PTY + parser `vt100` + gambar cairo; warna 256/truecolor, scrollback, seleksi & salin (Ctrl+Shift+C), tempel, zoom font. **Tab** (Ctrl+Shift+T/W, Ctrl+PgUp/PgDn, Alt+1..9; judul = folder kerja), **pencarian** di layar + scrollback (Ctrl+Shift+F; Enter/Shift+Enter, Aa = peka huruf), dan **balasan query terminal** (DA1/DA2, DSR status & posisi kursor, ukuran jendela). Logika murninya (`QueryScanner`, `find_matches`) diuji di `term.rs`.
- **DS Text** (`ds-text`), bergaya VS Code: **tab** (Ctrl+N baru, Ctrl+W tutup, Ctrl+Tab / Ctrl+PgUp/PgDn pindah, Alt+1..9; "•" = belum disimpan; saat jendela ditutup, tab yang belum disimpan ditanyakan satu per satu) dan **sidebar folder / Explorer** (Ctrl+Shift+O buka folder, Ctrl+B tampil/sembunyi; klik berkas = buka di tab, klik folder = lipat/buka dengan pemuatan malas; klik kanan = berkas baru, folder baru, ganti nama, hapus, muat ulang; `.git` disembunyikan; tab ikut berganti path saat berkas/folder diganti namanya). Argumen: `ds-text [folder] [berkas...]`. Juga: simpan (Ctrl+S / Ctrl+Shift+S), cari & ganti (pada tab aktif), bungkus baris, undo/redo. **Nomor baris** (gutter kiri, tombol "No.", baris aktif berwarna aksen, baris terbungkus tidak bernomor) dan **penyorot sintaks** otomatis menurut ekstensi: Rust, C/C++, Python, JS/TS, Java, Go, JSON, Shell, konfigurasi (toml/ini/yaml/.desktop/.service), Markdown, HTML/XML, CSS. Bahasa tampil di status bar; berkas > 400 ribu karakter tidak disorot. Penyorot ada di `highlight.rs` (murni, 12 tes termasuk uji acak anti-panik).
- **DS Media** (`ds-media`): musik/video (GtkVideo/GStreamer) + foto, daftar putar dari folder, putar otomatis berikutnya, layar penuh (F11).
  **Menu Edit** (foto, tombol "Edit" di bilah atas; tombol close/minimize/maksimalkan bawaan jendela tidak diubah): putar kiri/kanan 90° (pintasan `L`/`R`), putar 180°, balik horizontal/vertikal, setel ulang, **Simpan sebagai…** (Ctrl+Shift+S; png/jpeg/bmp/tiff/ico, format lain jadi png) dan **Simpan (timpa)…** dengan konfirmasi. Foto memakai orientasi EXIF. Suntingan non-destruktif sampai disimpan; status bar menampilkan mis. `3 / 10 · 90°`. Logika murni di `imgedit.rs` (6 tes, termasuk semua urutan operasi sampai kedalaman 5). **Rotasi video** (Part 5k): menu Edit juga aktif untuk video (putar 90°/180°, balik); video diputar lewat GtkPicture + transformasi GSK, jadi kontrol bawaan GtkVideo hilang selama diputar (spasi/F11/panah tetap bekerja; Setel ulang mengembalikannya); tampilan langsung; **Simpan sebagai…** menulis video baru lewat `ffmpeg` (dienkode ulang: x264, vp9 untuk .webm, theora untuk .ogv; audio disalin; thread terpisah; `videoedit.rs`, diuji termasuk putar 64x32 -> 32x64 sungguhan; paket `ffmpeg` ditambahkan ke daftar paket ISO); video tidak ditimpa. Kode GTK belum dikompilasi. **Potong** (Part 5k): menu Edit > **Potong dengan mouse** (seret di foto, area di luar seleksi diredupkan; Enter/tombol Potong = terapkan, Esc = batal; tampilan dipaksa pas layar; pemetaan koordinat `widget_to_image_rect` diuji unit) dan **Potong (angka)…** (dialog margin persen, `crop_rect`); Batalkan potong / Setel ulang memulihkan; tidak untuk GIF animasi dan video. **Kecerahan & kontras** (Part 5k; foto/GIF, -5..+5, tabel pencarian `adjust_rgb`, diuji unit, tampil di status bar mis. `cerah +2`; video tidak). **GIF animasi** (Part 5k): dimainkan lewat `PixbufAnimation` (frame diganti tiap 30 ms sesuai jeda GIF), putar/balik berlaku; Simpan sebagai… menyimpan frame yang sedang tampil, Simpan (timpa) tidak tersedia untuk GIF; belum dikompilasi/diuji. **SVG** (Part 5k) dimuat lewat librsvg sebagai gambar raster ukuran bawaan sehingga menu Edit aktif; Simpan sebagai menghasilkan png. **Belum ada**: gagang untuk menggeser/mengubah ukuran seleksi setelah digambar (seret ulang untuk mengganti).
- **DS Document** (`ds-document`): PDF lewat `pdftoppm`/`pdfinfo` (poppler-utils): halaman, zoom, pas lebar. **Pencarian teks** (Ctrl+F, Enter/F3 berikut, Shift+Enter/Shift+F3 sebelumnya, Esc tutup): teks diindeks sekali per berkas lewat `pdftotext -bbox`, hasil disorot di halaman; logika murni di `pdfsearch.rs` (5 tes). PDF hasil pindai (tanpa teks) tidak bisa dicari. **Daftar isi** (Part 5k): bookmark PDF dibaca sekali per berkas lewat `pdftohtml -xml` (poppler-utils, sudah ada), tampil di panel kiri bertingkat (tombol "Daftar isi" / F9, terbuka otomatis bila ada, klik = lompat ke halaman); logika murni di `pdfoutline.rs` (5 tes, diuji pada PDF bookmark sungguhan). PDF tanpa bookmark: panel tak muncul. **OCR PDF hasil pindai** (Part 5k): bila PDF tak punya teks, tombol **OCR** muncul di bilah cari; halaman dirender 200 dpi (`pdftoppm`) lalu dibaca `tesseract` (bahasa ind+eng bila terpasang) di thread terpisah dengan kemajuan `OCR n/N`, maksimal 150 halaman pertama; hasilnya masuk ke pencarian & sorotan yang sama (`pdfocr.rs`, diuji termasuk OCR sungguhan atas PDF pindai). Paket `tesseract-ocr`, `-eng`, `-ind` ditambahkan ke daftar paket ISO (menambah puluhan MB). Akurasi tergantung kualitas pindaian.
- **Status jujur**: ditulis tanpa kompiler Rust; bagian murni (`util`, `term`) punya tes unit, kode GTK **belum dikompilasi atau dijalankan**. Perkirakan beberapa error API gtk4-rs 0.9/cairo-rs 0.20 pada build pertama.

## Ikon aplikasi DS (Part 5j, tahap 1)
Ikon memakai tema GTK aktif (nama ikon simbolik), tanpa berkas ikon sendiri; tombol close/maximize/minimize tidak disentuh (tetap dari dekorasi jendela).
- **DS Media**: menu Edit (putar kiri/kanan, 180°, balik, setel ulang, simpan). **DS Text**: menu klik kanan sidebar + ikon di judul tab. **DS Termul**: ikon terminal di judul tab.
- **DS Document**: tombol Buka, Cari, Pas lebar, perbesar/perkecil berikon. **DS Files**: tombol operasi (Folder baru, Salin, Potong, Tempel, Ganti nama, Hapus) berikon.
- Belum dikompilasi (sandbox tanpa Rust): jalankan `./build.sh test` / CI dan kirim lognya bila ada error. Nama ikon yang tak ada di tema tampil sebagai ikon kosong.
