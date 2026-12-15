# OBS Lite Presenter (Rust)

Aplikasi perekam layar & presentasi ringan berbasis Rust, terinspirasi dari [25Dark25/ObsLite](https://github.com/25Dark25/ObsLite).

## Fitur Utama
- **Berbagi Layar (Screen Capture):** Menangkap layar monitor secara real-time (`xcap`) dengan pemilihan monitor.
- **Wajah Pemateri (Presenter Overlay / PiP):** Menampilkan kamera webcam (`nokhwa`) di atas layar presentasi dengan bentuk **Lingkaran**, **Rounded**, atau **Kotak**, opsi **Mirror**, **Bingkai**, ukuran yang dapat diubah, dan **Drag & Drop langsung di area pratinjau**.
- **Audio Mixer:** Menangkap mikrofon (`cpal`) dengan level meter dB real-time, slider gain, dan tombol mute.
- **Perekaman Fleksibel:**
  - Otomatis menggunakan **FFmpeg** (jika tersedia di PATH) dengan dukungan GPU (`h264_nvenc`, `h264_qsv`, `h264_amf`) atau `libx264` menjadi file `.mp4` + audio AAC.
  - Fallback **Built-in Pure-Rust MJPEG (.avi) + (.wav)** jika FFmpeg belum terpasang, sehingga tetap bisa langsung merekam tanpa dependensi tambahan.
- **Mode Presentasi:** Menyembunyikan panel kontrol bawah agar jendela pratinjau bersih saat dibagikan.

## Cara Menjalankan
```powershell
cargo run --release
```
