# VION Chat

Chat pribadi dari HP ke model AI yang jalan di laptop rumah lewat LM Studio (sekarang Qwen, bisa ganti di app).
Folder berisi chat, instructions dan file acuan per folder, prompt library yang bisa diedit, upload gambar, PDF, Word, Excel, PowerPoint dan teks.

```
HP -> GitHub Pages (UI) -> Tailscale Funnel (HTTPS) -> server di laptop -> LM Studio -> model
```

- `ui-rs/` UI dalam Rust (WebAssembly). Hasil build ada di `docs/pkg/`, dipublish oleh GitHub Pages bersama `docs/`.
- `server-rs/` server dalam Rust: login, folder, chat, streaming. GitHub Actions membuat `vion-chat.exe`.
- `server/` script Windows: install, start, stop, publish.
- `data/` database chat dan config. Hanya ada di laptop, tidak pernah masuk Git.

Update: `git pull`, lalu jalankan `server\install.ps1` lagi. Stop sementara: `server\stop.ps1`.

## Pasang di laptop (Windows)

Perlu LM Studio dengan minimal satu model, dan Tailscale.

1. `powershell -ExecutionPolicy Bypass -File server\install.ps1` (jalan otomatis setiap login Windows)
2. Buka http://localhost:8787 dan buat username dan password.
3. `powershell -ExecutionPolicy Bypass -File server\publish.ps1`, lalu commit dan push `docs/config.js`.
4. GitHub: Settings > Pages > Deploy from a branch > `main`, folder `/docs`.

Config opsional ada di `data/config.json`, misalnya `{ "model": "nama-model", "contextTokens": 65536 }`.
Default lengkap ada di `server-rs/src/main.rs`.

Model yang dimuat karena chat dari VION Chat keluar dari VRAM setelah 30 menit tanpa chat (`ttlSeconds`, default 1800).
Model yang dimuat manual di LM Studio tidak ikut diatur.

Ganti password: menu **⋮** di bawah sidebar (Account), lalu Ganti password.

Backup: setiap hari, dan sebelum setiap update, database chat dicopy ke folder `vion-chat-backup` di sebelah folder app
(misalnya `C:\vion-chat-backup`). Copy yang lebih tua dari 7 hari otomatis deleted. Folder lain, misalnya di disk kedua, bisa diisi di `data/config.json` sebagai `"backupDir"`. Restore: `server\stop.ps1`,
delete `vion-chat.db-wal` dan `vion-chat.db-shm` di `data/`, copy satu file backup menjadi `data/vion-chat.db`,
lalu `server\install.ps1`.

Skills: menu **⋮** di bawah sidebar, lalu Skills. Tulis sendiri atau upload file `SKILL.md`. Mode Otomatis: model memilih
maksimal satu skill per pesan (namanya muncul di atas jawaban dan bisa diganti). Mode Selalu: ikut di semua chat.
Skills disimpan di database laptop, bukan di repo ini. Import satu folder: `bin\vion-chat.exe import-skills <username> <folder>`.

Account kedua: tiap account punya chat, folder, dan prompt sendiri. Buat (atau ganti password-nya) dari laptop,
password diketik saat diminta supaya tidak tersimpan di history: `Read-Host 'Password' | bin\vion-chat.exe add-user <nama>`.
Pemilik laptop tetap bisa membuka database, jadi isinya tidak rahasia dari pemilik.

Lupa password: jalankan `server\stop.ps1`, lalu `bin\vion-chat.exe reset-password`, lalu `server\install.ps1`,
dan buka http://localhost:8787. Chat tidak ikut deleted.

## Ubah kode dan test

- UI: `sh build-ui.sh` (Git Bash), lalu commit `docs/pkg/` juga.
- Server: `cargo build --release --manifest-path server-rs/Cargo.toml`, lalu `npm test` (test memakai Node.js).

## Architecture

```mermaid
flowchart TD
  HP["HP: browser<br/>UI Rust (WebAssembly)"] -->|"HTTPS + login"| TS[Tailscale Funnel]
  GH["GitHub Pages: docs/"] -.->|"file tampilan"| HP
  TS --> S
  subgraph Laptop
    S["server Rust<br/>127.0.0.1:8787"] --> DB[("SQLite data/<br/>+ backup harian")]
    S --> LM["LM Studio 127.0.0.1:1234<br/>model di GPU"]
  end
```
