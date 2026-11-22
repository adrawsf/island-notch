<div align="center">

<img src="docs/icon.png" width="96" alt="Island Notch" />

# Island Notch

**Dynamic Island untuk Windows.**
Lagu dan liriknya, notifikasi, volume tiap aplikasi, dan catatan, semuanya di bagian atas layar.

[**Unduh untuk Windows**](https://github.com/adrawsf/island-notch/releases/latest) · [Situs](https://adrawsf.github.io/island-notch/) · [Semua rilis](https://github.com/adrawsf/island-notch/releases)

<img src="docs/shots/tab-media-lyrics.webp" width="640" alt="Notch terbuka di tab Media dengan lirik" />

</div>

## Kenapa Island Notch

- **Kecil saat diam.** Notch jadi pil mungil yang tembus klik. Isinya lirik yang sedang dinyanyikan, notifikasi, atau widget jam, CPU, dan baterai.
- **Terbuka saat dibutuhkan.** Arahkan kursor ke atas layar (atau tekan <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd>), dan semua tab ada di sana.
- **Tahu diri.** Mengecil jadi garis tipis saat browser ada di bawahnya, dan menyingkir saat game atau video layar penuh.
- **Ringan dan privat.** Installer 17 MB, ±125 MB RAM saat diam. Tanpa akun, iklan, atau pelacakan.

<p align="center">
  <img src="docs/shots/pill-lyrics.webp" height="46" alt="Pill lirik" />&nbsp;
  <img src="docs/shots/pill-widgets.webp" height="46" alt="Pill widget" />&nbsp;
  <img src="docs/shots/toast.webp" height="46" alt="Notifikasi di notch" />
</p>

## Fitur

| | |
|---|---|
| **Media** | Lagu dari Spotify, YouTube Music, Apple Music, atau pemutar lain. Lirik sinkron (LRCLIB, NetEase, Kugou, QQ Music, Genius), romanisasi Jepang/Korea/Mandarin, scroll untuk volume, mini player. |
| **Notifikasi** | Notifikasi Windows dikelompokkan per aplikasi, bisukan aplikasi, Jangan ganggu, tetap muncul di atas layar penuh. |
| **Suara** | Volume tiap aplikasi, ganti perangkat output, mute mikrofon. |
| **Sistem** | CPU, memori, GPU, jaringan dengan grafik 60 detik, aplikasi terberat, penyimpanan, baterai, peringatan. |
| **Clipboard & OCR** | Riwayat teks dan gambar, klik untuk menempel. Ambil teks dari layar dengan <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>T</kbd>. |
| **Shelf** | Seret file, teks, atau link ke notch, lalu seret keluar lagi. |
| **Catatan & Pomodoro** | Catatan dan checklist, timer fokus dengan suara hujan, ombak, api, dan angin. |
| **Teleprompter** | Naskah di notch atau jendela tembus pandang yang tidak ikut terekam. |
| **Beranda** | Jam, jam dunia, gambar atau GIF, dan kucing piksel. |

<p align="center">
  <img src="docs/shots/tab-system.webp" width="420" alt="Tab Sistem" />
  <img src="docs/shots/tab-notifications.webp" width="370" alt="Tab Notifikasi" />
</p>

## Pasang

1. Unduh **`Island-Notch.exe`** dari [rilis terbaru](https://github.com/adrawsf/island-notch/releases/latest).
2. Jalankan. Kalau SmartScreen muncul, klik **More info** lalu **Run anyway** (installer-nya belum memakai sertifikat berbayar).
3. Arahkan kursor ke atas layar. Island Notch otomatis nyala setiap login, dan update berikutnya dipasang dari dalam aplikasi.

Butuh Windows 10 atau 11 (64-bit) dan WebView2, yang sudah ada di Windows 11.

---

## Pengembangan

Dibangun dengan Tauri v2 (Rust), React 19, TypeScript, Vite, dan Tailwind.

```powershell
npm install
$env:CARGO_BUILD_JOBS=4; npm run tauri dev
```

- `npm run dev` menjalankan frontend saja di browser (http://localhost:1431) dengan data contoh.
- `npm run typecheck` dan `cargo check` (di `src-tauri/`) untuk pengecekan.

<details>
<summary><b>Struktur</b></summary>

```
src/
  app/                 Shell notch: buka/tutup, animasi, tab bar
    idle/              Widget idle (isi pill saat tidak ada aktivitas)
    tabs/registry.ts   Daftar tab (satu-satunya tempat menambah tab)
  core/                Infrastruktur bersama: settings, notch, shell, toast, storage, update
  features/<fitur>/    Satu folder per fitur: panel, hook, service
  miniplayer/ teleprompter/ snip/ settings/   Entry tiap window
  shared/              Utilitas kecil
src-tauri/src/
  lib.rs               Merangkai plugin, setup, dan daftar command
  window.rs            Posisi window utama, browser args WebView2, hemat memori
  hit_test.rs          Polling kursor untuk click-through dan klik di luar
  foreground.rs        Deteksi browser di atas (notch jadi garis) dan layar penuh
  media.rs             Now playing via SMTC
  mixer.rs / volume.rs Volume mixer dan volume app musik
  notifications.rs     Notifikasi Windows (UserNotificationListener)
  shelf.rs             Drop Shelf (OLE drop target, drag keluar)
  sysmon.rs            Monitor sistem (PDH, ToolHelp)
  clipboard.rs / ocr.rs  Riwayat clipboard dan OCR layar
  lyrics.rs            HTTP penyedia lirik (allowlist endpoint)
  ...                  tray, shortcut, settings_window, miniplayer, teleprompter, imaging, process
```
</details>

<details>
<summary><b>Konvensi</b></summary>

- **Menambah tab:** buat panel di `src/features/<fitur>/` (default export, menerima `TabPanelProps`), lalu daftarkan di `src/app/tabs/registry.ts`. Tinggi notch mengikuti isi panel (jangan pakai `h-full`).
- **Widget idle:** tambahkan di `IDLE_WIDGETS` (`src/app/idle/idleWidgets.tsx`).
- **Tampilan:** kelas `glass`, `glass-button`, dan `glass-well` di `src/styles/index.css`, dengan token warna per tema.
- **Setting baru:** tambahkan ke `SCHEMA` di `src/core/settings/settings.ts` (default + validator), dan kontrolnya di `src/settings/sections.tsx`.
- **Data fitur** (catatan, naskah, dll.): pakai `persistedValue(key, fallback, validate)` dari `src/core/storage/`.
- **Modul Rust:** satu file per domain, command didaftarkan di `lib.rs`.
- **Window baru:** wajib memakai `WEBVIEW_BROWSER_ARGS` dari `window.rs` (args berbeda membuat WebView2 gagal dengan `0x8007139F`), dibuat di thread terpisah, punya HTML sendiri di `vite.config.ts`, dan label-nya di `capabilities/default.json`.
- **Sumber lirik baru:** provider di `src/features/lyrics/providers/`, daftarkan di `sources.ts`, endpoint-nya di allowlist `lyrics.rs`.
- **Notifikasi notch:** `showToast({ title, body })` dari `src/core/toast/toastQueue.ts`.
- **Rahasia** (file OAuth client, `.env`, kunci updater) tidak boleh di-commit.
</details>

<details>
<summary><b>Rilis</b></summary>

1. Naikkan versi di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan `package.json` (harus sama).
2. Commit, lalu push tag versinya: `git tag v0.2.0` dan `git push origin v0.2.0`.
3. GitHub Actions (`.github/workflows/release.yml`) mem-build installer `Island-Notch.exe`, menandatangani file update, dan membuat **draft** beserta `latest.json`.
4. Periksa draft-nya lalu klik **Publish**. Jangan membuat rilis manual dari tag yang sama.

Secret yang dibutuhkan: `TAURI_SIGNING_PRIVATE_KEY` (isi `~/.tauri/island-notch.key`, tanpa password). Kunci publiknya ada di `tauri.conf.json`.
</details>

<details>
<summary><b>Situs</b></summary>

Landing page ada di `docs/` (GitHub Pages: `main` / `/docs`). Screenshot fiturnya dibuat dari mode browser: jalankan `npx vite --port 1499 --strictPort`, lalu `node scripts/screenshots.mjs` dan `node scripts/to-webp.mjs`.
</details>

<details>
<summary><b>Pemakaian memori</b></summary>

- Saat notch mengecil lebih dari 10 detik, WebView2 diminta memakai memori serendah mungkin.
- Window pengaturan, mini player, teleprompter, dan overlay OCR dihancurkan 45 detik setelah ditutup.
- WebView2 menggambar dengan CPU (`--disable-gpu-rasterization`) dan memori GPU dibatasi 64 MB.
- Thread hit-test membaca kursor lewat Win32 langsung dan melambat saat kursor jauh dari notch.
</details>
