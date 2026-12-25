# VION Chat

Chat pribadi dari HP ke model AI yang jalan di laptop rumah lewat LM Studio (sekarang Qwen, bisa ganti di app).
Folder berisi chat, instructions per folder, upload gambar, PDF, Word dan teks.

```
HP -> GitHub Pages (UI) -> Tailscale Funnel (HTTPS) -> server di laptop -> LM Studio -> model
```

- `docs/` UI, dipublish oleh GitHub Pages. Tidak ada build step.
- `server/` server Node.js tanpa dependency npm: login, folder, chat, streaming.
- `data/` database chat dan config. Hanya ada di laptop, tidak pernah masuk Git.

Update: `git pull`, lalu jalankan `server\install.ps1` lagi. Stop sementara: `server\stop.ps1`.

## Pasang di laptop (Windows)

Perlu Node.js 22.13+, LM Studio dengan minimal satu model, dan Tailscale.

1. `powershell -ExecutionPolicy Bypass -File server\install.ps1` (jalan otomatis setiap login Windows)
2. Buka http://localhost:8787 dan buat username dan password.
3. `powershell -ExecutionPolicy Bypass -File server\publish.ps1`, lalu commit dan push `docs/config.js`.
4. GitHub: Settings > Pages > Deploy from a branch > `main`, folder `/docs`.

Config opsional ada di `data/config.json`, misalnya `{ "model": "nama-model", "contextTokens": 65536 }`.
Default lengkap ada di bagian atas `server/server.mjs`.

Ganti password: menu **⋮** di bawah sidebar (Account), lalu Ganti password.

Backup: setiap hari database chat dicopy ke `%USERPROFILE%\vion-chat-backup` (7 copy terakhir). Folder lain,
misalnya di disk kedua, bisa diisi di `data/config.json` sebagai `"backupDir"`. Restore: `server\stop.ps1`,
delete `vion-chat.db-wal` dan `vion-chat.db-shm` di `data/`, copy satu file backup menjadi `data/vion-chat.db`,
lalu `server\install.ps1`.

Lupa password: jalankan `server\stop.ps1`, lalu jalankan
`node -e "new (require('node:sqlite').DatabaseSync)('data/vion-chat.db').exec('DELETE FROM settings; DELETE FROM sessions')"`
jalankan `server\install.ps1`, dan buka http://localhost:8787. Chat tidak ikut deleted.

## Test

`npm test`
