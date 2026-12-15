# OBS Lite Presenter (Rust)

Aplikasi perekam layar dan presentasi ringan bergaya OBS Studio yang dibangun menggunakan **Rust** + `eframe`/`egui`, terinspirasi dari [25Dark25/ObsLite](https://github.com/25Dark25/ObsLite).

Dirancang agar tetap ringan di komputer berspesifikasi rendah ("komputer kentang"), cepat dibuka, tanpa dependensi runtime berat seperti Electron/Chromium.

---

## Fitur Utama

- **Berbagi Layar (Screen Capture):** Menangkap layar monitor secara real-time (`xcap`) dengan pilihan monitor dan toggle cepat ON/OFF.
- **Wajah Pemateri (Picture-in-Picture):** Menampilkan kamera webcam (`nokhwa`) di atas layar presentasi dengan fitur:
  - **Drag & Drop langsung** di area pratinjau untuk memindahkan posisi wajah pemateri.
  - **3 Bentuk Frame:** `Lingkaran`, `Rounded`, dan `Kotak`.
  - **Mode Tanpa Latar Belakang (Chroma Key):** Hapus latar **Hijau (Green Screen)** atau **Biru (Blue Screen)** secara real-time dengan slider threshold.
  - Opsi **Mirror**, **Bingkai**, dan **Slider Ukuran**.
- **Audio Mixer:** Menangkap mikrofon (`cpal`) lengkap dengan *level meter* dB real-time (Hijau / Kuning / Merah), tombol **Bisukan Mic**, dan slider **Gain**.
- **Mode Presentasi:** Menyembunyikan panel kontrol bawah agar jendela pratinjau bersih saat ditampilkan.
- **Perekaman Fleksibel & Crash-Resilient:**
  - **Dengan FFmpeg (Otomatis):** Merekam H.264 `.mp4` + audio AAC dengan deteksi akselerasi GPU (**NVIDIA NVENC**, **Intel QuickSync**, **AMD AMF**) atau CPU (`libx264`), menggunakan *fragmented MP4* (`frag_keyframe+empty_moov`) agar rekaman tetap aman jika aplikasi tertutup mendadak.
  - **Tanpa FFmpeg (Built-in Pure Rust):** Merekam Motion-JPEG (`.avi`) + audio 32-bit Float (`.wav`) tanpa perlu menginstal program tambahan.
- **Preset Kualitas & Mode Hemat ("Kentang"):**
  - `Mode Hemat / Kentang (Max 720p)` (termasuk preset `ultrafast` bila memakai CPU `libx264`)
  - `Full HD (Max 1080p)`
  - `Resolusi Asli Layar (2K/4K)`
  - Pilihan FPS: **24 FPS**, **30 FPS**, atau **60 FPS**
- **Screenshot Sekali Klik:** Simpan tangkapan layar gabungan (layar + pemateri) ke format `.png`.

---

## Struktur Proyek

```text
obs-lite-presenter/
├── Cargo.toml
├── build_installer.ps1          # Skrip build release + pembuat installer .exe (IExpress)
├── installer/
│   ├── install.ps1              # Skrip instalasi Windows (shortcut + Add/Remove Programs)
│   └── obs-lite-presenter.iss   # Skrip Inno Setup (opsional)
└── src/
    ├── main.rs                  # Entry point aplikasi (eframe)
    ├── config.rs                # Konfigurasi persisten (JSON)
    ├── types.rs                 # Shared RgbaFrame
    ├── compositor.rs            # Compositor layar + pemateri + Chroma Key (zero-copy Arc)
    ├── capture/
    │   ├── screen.rs            # Tangkap layar (xcap)
    │   ├── webcam.rs            # Tangkap kamera pemateri (nokhwa)
    │   └── audio.rs             # Tangkap mikrofon & level meter (cpal + hound)
    ├── recorder/
    │   ├── mod.rs               # Engine perekaman FFmpeg MP4 + fallback AVI
    │   └── avi.rs               # Pure-Rust MJPEG AVI writer
    └── ui/
        └── mod.rs               # Antarmuka OBS-style (egui)
```

---

## Cara Build & Membuat Installer (Windows)

### 1. Jalankan dalam Mode Development
```powershell
cargo run
```

### 2. Build Release Binary
```powershell
cargo build --release
```
Hasil executable berada di `target\release\obs-lite-presenter.exe`.

### 3. Buat Installer Windows (`OBS-Lite-Presenter-Setup.exe`)
```powershell
powershell -ExecutionPolicy Bypass -File .\build_installer.ps1
```
Installer akan dibuat di `dist\OBS-Lite-Presenter-Setup.exe` (menginstal ke `%LocalAppData%\Programs\OBS-Lite-Presenter`, membuat shortcut Desktop & Start Menu, serta mendaftarkan uninstaller di Windows Settings).

---

## Catatan Penggunaan
- Jika ingin hasil rekaman `.mp4` berukuran kecil dengan akselerasi GPU, pastikan `ffmpeg` tersedia di `PATH` sistem Anda. Jika tidak ada, aplikasi tetap bisa merekam langsung menggunakan mode built-in `.avi` + `.wav`.
- Seret kotak kamera pemateri langsung di canvas pratinjau untuk mengubah posisinya kapan saja.
