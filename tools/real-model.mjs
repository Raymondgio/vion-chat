// Asks the real model in LM Studio, on a second server with empty temporary data: does it pick the right skill, and how fast?
// Windows: node tools\real-model.mjs   (skills are read from data\skills; needs the GPU)
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path'; import { spawn } from 'node:child_process'; import crypto from 'node:crypto';
const PORT = 18800, BASE = `http://localhost:${PORT}`, data = fs.mkdtempSync(path.join(os.tmpdir(), 'vion-test-'));
const child = spawn(process.env.EXE || 'C:\\vion-chat\\bin\\vion-chat.exe', [], { cwd: process.env.ROOT || 'C:\\vion-chat', env: { ...process.env, PORT, VION_CHAT_DATA: data, VION_CHAT_BACKUP: path.join(data, 'b') }, stdio: 'ignore' });
let token = '';
const api = async (m, u, b) => { const r = await fetch(BASE + u, { method: m, headers: { authorization: `Bearer ${token}` }, body: b && JSON.stringify(b) }); const j = await r.json(); if (!r.ok) throw new Error(`${m} ${u} ${r.status} ${JSON.stringify(j)}`); return j; };
try {
  await new Promise((r) => setTimeout(r, 1500));
  token = (await api('POST', '/api/setup', { username: 'test', password: crypto.randomUUID() })).token;
  const dir = process.env.SKILLS || 'C:\\vion-chat\\data\\skills';
  for (const f of fs.readdirSync(dir).filter((f) => f.endsWith('.md'))) await api('POST', '/api/skills', { file: fs.readFileSync(path.join(dir, f), 'utf8'), filename: f });
  const ask = async (id, body) => {
    await api('POST', `/api/chats/${id}/send`, body);
    await (await fetch(`${BASE}/api/chats/${id}/stream`, { headers: { authorization: `Bearer ${token}` } })).text();
    return (await api('GET', `/api/chats/${id}`)).messages.at(-1);
  };
  const chat = async (extra = {}) => (await api('POST', '/api/chats', { title: 't', ...extra })).id;
  const show = (label, want, a, full) => console.log(`${(a.skill?.name ?? '-') === want ? 'OK   ' : 'WRONG'} ${label} | want ${want} | got ${a.skill?.name ?? '-'} | total ${a.totalMs} write ${a.writeMs} wait ${a.totalMs - a.writeMs} | ${a.tokens} tok ${(a.tokens * 1000 / a.writeMs).toFixed(0)}/s ${a.error}${full ? '\n-----\n' + a.content + '\n-----' : ' | ' + a.content.slice(0, 110).replace(/\n/g, ' ')}`);
  const prd = 'PRD: One-Click Checkout. Latar belakang: 38% user batal di halaman pembayaran. Goal: checkout lebih cepat. Target user: semua user. Scope: simpan kartu, tombol Beli Sekarang. User story: Sebagai user saya ingin bayar cepat. Acceptance criteria: proses harus cepat dan mudah. Timeline: Q2. Dependency: payment gateway.';
  const one = await chat();
  show('warm up', '-', await ask(one, { content: 'halo, apa kabar?' }));
  const p = await chat();
  show('PRD without the word', 'Review PRD', await ask(p, { content: 'Tolong lihat dokumen fitur ini, apa yang kurang?', files: [{ name: 'checkout-prd.txt', text: prd }] }), true);
  const next = await ask(p, { content: 'Tambahkan risiko yang belum disebut.' }); show('follow-up (any)', next.skill?.name ?? '-', next);
  show('switch topic', '-', await ask(p, { content: 'Oke makasih. Btw, resep nasi goreng yang simple apa?' }));
  const cases = [
    ['general', '-', 'Apa bedanya OKR dan KPI?'], ['email help', '-', 'Buatkan email singkat ke vendor untuk minta jadwal meeting minggu depan.'],
    ['anti ai', 'anti-ai', 'Bikin tulisan ini tidak kaku kayak AI: "Di era yang serba cepat ini, inovasi menjadi sangat krusial untuk membuka potensi tim."'],
    ['jobs', 'job-scanner', 'Ini hasil copy dari career page: Product Manager, Jakarta, hybrid, 5 tahun, payments. Project Manager, Singapore, onsite, PMP. Data Analyst, Bangkok, SQL. Mana yang cocok?'],
    ['crypto', 'crypto-chart', 'BTC harga 96500, saya mau long entry 95000 SL 93500 TP 99000 leverage 10x. Gimana?'],
    ['cv', 'Review CV', 'Kasih masukan buat resume saya: "Project Coordinator 2019-2023. Mengurus proyek IT, membuat report, koordinasi dengan vendor."'],
    ['prompt', 'dump-to-prompt', 'Aku punya ide berantakan: AI yang bantu rangkum meeting, output tabel action item, bahasa Indonesia. Jadikan instruksi rapi buat ChatGPT.'],
    ['voice', 'personal-voice', 'Tulis ulang pesan LinkedIn ini supaya terdengar seperti saya: "I am thrilled to announce my new PMP certification!"'],
    ['brd', 'Review BRD', 'Ini business case otomasi KYC: tujuan mengurangi biaya, stakeholder ops dan compliance, timeline 6 bulan. Sudah cukup kuat belum?'],
    ['full mode', 'full-mode', 'Full mode: sebaiknya saya ambil sertifikasi PMP atau PSPO dulu?'], ['summary', '-', 'Ringkas dalam 3 poin: rapat hari ini membahas timeline Q2, budget naik 10 persen, dan vendor baru untuk payment gateway.'],
    ['short fact', '-', 'Ibu kota Australia apa? Jawab singkat.'], ['code', '-', 'Buat fungsi JavaScript untuk format angka jadi rupiah.'],
  ];
  for (const [label, want, content] of cases) show(label, want, await ask(await chat(), { content }));
  const folder = (await api('POST', '/api/folders', { name: 'F', instructions: '', files: [{ name: 'acuan.txt', text: 'Kode internal proyek ini ZEBRA-4417. Sponsor proyek adalah Divisi Klaim.' }] })).id;
  const f = await ask(await chat({ folderId: folder }), { content: 'Apa kode internal proyek dan siapa sponsornya?' });
  console.log(f.content.includes('ZEBRA-4417') && f.content.includes('Klaim') ? 'OK    folder file' : 'WRONG folder file', f.content.slice(0, 200));
  const big = await chat(); const long = Array.from({ length: 700 }, (_, i) => `Bagian ${i}. Requirement nomor ${i} menjelaskan proses verifikasi data nasabah tahap ${i % 9}.`).join('\n');
  show('long doc', '-', await ask(big, { content: 'Requirement nomor 512 tahap berapa? Jawab singkat.', files: [{ name: 'panjang.txt', text: long }] }));
  show('long doc, second question', '-', await ask(big, { content: 'Kalau nomor 100? Jawab singkat.' }));
  const c = (await api('GET', `/api/chats/${big}`)).context; console.log('context', JSON.stringify(c));
  // A workbook as the app sends it, near the reader's limit: does it fit, and is the token estimate high enough?
  const table = await chat(); const lines = Array.from({ length: 1300 }, (_, i) => `${i + 2}\tTRX-${String(i).padStart(5, '0')}\t2026-0${i % 9 + 1}-1${i % 10}\t${(1000 * i + 7) * 3}`).join('\n');
  show('big sheet', '-', await ask(table, { content: 'Berapa Nilai TRX-00777, dan di baris berapa? Jawab singkat.', files: [{ name: 'data.xlsx', text: `# Sheet: Transaksi\nRow\tA\tB\tC\n1\tID\tTanggal\tNilai\n${lines}` }] }), true);
  console.log('expected 2331021 in row 779; context', JSON.stringify((await api('GET', `/api/chats/${table}`)).context));
} catch (e) { console.log('FAILED', e.message); } finally { child.kill(); await new Promise((r) => setTimeout(r, 800)); fs.rmSync(data, { recursive: true, force: true }); }
