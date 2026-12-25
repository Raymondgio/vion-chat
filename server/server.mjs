// VION Chat server: login, folders, chats, and streaming from LM Studio.
// No npm dependencies. Listens on 127.0.0.1 only; Tailscale Funnel publishes it.
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { DatabaseSync } from 'node:sqlite';

const scrypt = promisify(crypto.scrypt);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DATA = process.env.VION_CHAT_DATA || path.join(ROOT, 'data');
const DOCS = path.join(ROOT, 'docs');
fs.mkdirSync(DATA, { recursive: true });

const CONFIG = {
  port: 8787,
  uiOrigin: 'https://raymondgio.github.io',
  lmUrl: 'http://127.0.0.1:1234/v1',
  lmToken: '',
  model: 'qwen3.8-9b-distill-uncensored-heretic-i1', // used until another one is picked in the app
  contextTokens: 65536, // upper limit; a model with less room uses its own
  answerTokens: 8192,
  thinkTokens: 16384, // answer limit when Think is on: reasoning counts too
  backupDir: path.join(os.homedir(), 'vion-chat-backup'), // one copy of the database per day
  ...readJson(path.join(DATA, 'config.json')),
};
if (process.env.PORT) CONFIG.port = Number(process.env.PORT);
if (process.env.LM_URL) CONFIG.lmUrl = process.env.LM_URL;
if (process.env.VION_CHAT_BACKUP) CONFIG.backupDir = process.env.VION_CHAT_BACKUP;

function readJson(file) {
  if (!fs.existsSync(file)) return {};
  return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
}

const ORIGINS = new Set([
  CONFIG.uiOrigin,
  `http://localhost:${CONFIG.port}`,
  `http://127.0.0.1:${CONFIG.port}`,
]);
const LOCAL_HOSTS = new Set([`localhost:${CONFIG.port}`, `127.0.0.1:${CONFIG.port}`]);

const db = new DatabaseSync(path.join(DATA, 'vion-chat.db'));
db.exec(`
  PRAGMA journal_mode = WAL;
  PRAGMA foreign_keys = ON;
  CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
  CREATE TABLE IF NOT EXISTS sessions (hash TEXT PRIMARY KEY, last_used INTEGER NOT NULL);
  CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, instructions TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL);
  CREATE TABLE IF NOT EXISTS chats (
    id TEXT PRIMARY KEY, folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL,
    title TEXT NOT NULL, updated INTEGER NOT NULL);
  CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    role TEXT NOT NULL, content TEXT NOT NULL, think TEXT NOT NULL DEFAULT '',
    files TEXT NOT NULL DEFAULT '[]', error TEXT NOT NULL DEFAULT '');
  CREATE INDEX IF NOT EXISTS messages_chat ON messages(chat_id, id);
`);
const one = (sql, ...args) => db.prepare(sql).get(...args);
const all = (sql, ...args) => db.prepare(sql).all(...args);
const run = (sql, ...args) => db.prepare(sql).run(...args);

// ---------- daily backup ----------
const BACKUPS = 7;
function backup() {
  try {
    const day = new Date().toLocaleDateString('sv'); // YYYY-MM-DD, local time
    const file = path.join(CONFIG.backupDir, `vion-chat-${day}.db`);
    if (fs.existsSync(file)) return;
    fs.mkdirSync(CONFIG.backupDir, { recursive: true });
    fs.rmSync(`${file}.tmp`, { force: true });
    run('VACUUM INTO ?', `${file}.tmp`);
    fs.renameSync(`${file}.tmp`, file); // a half-written copy never counts as today's backup
    const copies = fs.readdirSync(CONFIG.backupDir).filter((f) => /^vion-chat-\d{4}-\d\d-\d\d\.db$/.test(f)).sort();
    for (const old of copies.slice(0, -BACKUPS)) fs.rmSync(path.join(CONFIG.backupDir, old));
  } catch (err) {
    console.error(new Date().toISOString(), 'backup failed:', err.message);
  }
}

class HttpError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}

// ---------- login ----------
const SESSION_DAYS = 90;
const sha = (s) => crypto.createHash('sha256').update(s).digest('hex');
const hasPassword = () => Boolean(one("SELECT 1 FROM settings WHERE key = 'password'"));

function checkNewPassword(password) {
  if (typeof password !== 'string' || password.length < 12 || password.length > 200) {
    throw new HttpError(400, 'Password minimal 12 karakter.');
  }
}

async function saveLogin(username, password) {
  username = name(username, 'Username');
  checkNewPassword(password);
  const salt = crypto.randomBytes(16);
  const key = await scrypt(password, salt, 32);
  run("INSERT OR REPLACE INTO settings VALUES ('password', ?)", `${salt.toString('hex')}:${key.toString('hex')}`);
  run("INSERT OR REPLACE INTO settings VALUES ('username', ?)", username);
  run('DELETE FROM sessions');
}

async function checkPassword(password) {
  const row = one("SELECT value FROM settings WHERE key = 'password'");
  if (!row || typeof password !== 'string' || password.length > 200) return false;
  const [salt, key] = row.value.split(':').map((h) => Buffer.from(h, 'hex'));
  return crypto.timingSafeEqual(await scrypt(password, salt, 32), key);
}
const username = () => one("SELECT value FROM settings WHERE key = 'username'")?.value;

async function checkLogin(user, password) {
  return await checkPassword(password) && String(user).trim().toLowerCase() === username().toLowerCase();
}

function newSession() {
  const token = crypto.randomBytes(32).toString('base64url');
  run('DELETE FROM sessions WHERE last_used < ?', Date.now() - SESSION_DAYS * 864e5);
  run('INSERT INTO sessions VALUES (?, ?)', sha(token), Date.now());
  return token;
}

function requireSession(req) {
  const token = /^Bearer (.+)$/.exec(req.headers.authorization || '')?.[1];
  const hash = token && sha(token);
  const row = hash && one('SELECT last_used FROM sessions WHERE hash = ?', hash);
  if (!row || row.last_used < Date.now() - SESSION_DAYS * 864e5) throw new HttpError(401, 'Silakan login dulu.');
  if (Date.now() - row.last_used > 36e5) run('UPDATE sessions SET last_used = ? WHERE hash = ?', Date.now(), hash);
  return hash;
}

// Failed logins: 5 per address, 100 in total, per 15 minutes.
const WINDOW = 15 * 60e3;
let failures = [];
function clientIp(req) {
  // Tailscale appends the real visitor address, so only the last entry is trusted.
  const forwarded = String(req.headers['x-forwarded-for'] || '').split(',').pop().trim();
  return forwarded || req.socket.remoteAddress;
}
function checkLoginLimit(ip) {
  failures = failures.filter((f) => f.at > Date.now() - WINDOW);
  if (failures.filter((f) => f.ip === ip).length >= 5 || failures.length >= 100) {
    throw new HttpError(429, 'Terlalu banyak percobaan. Coba lagi 15 menit lagi.');
  }
}
// Runs a password check as one counted attempt, before the slow hashing, so parallel guesses are limited too.
async function limited(req, check) {
  const ip = clientIp(req);
  checkLoginLimit(ip);
  const attempt = { ip, at: Date.now() };
  failures.push(attempt);
  if (!await check()) return false;
  failures = failures.filter((f) => f !== attempt);
  return true;
}
// First-time setup is only possible from a browser on the laptop itself.
const isLocal = (req) => !req.headers['x-forwarded-for'] && LOCAL_HOSTS.has(req.headers.host);

// ---------- model ----------
function currentModel() {
  const row = one("SELECT value FROM settings WHERE key = 'model'");
  return row ? JSON.parse(row.value) : { id: CONFIG.model, images: true, context: CONFIG.contextTokens };
}
async function chatModels() {
  const url = new URL('/api/v0/models', CONFIG.lmUrl);
  const res = await fetch(url, { headers: lmHeaders(), signal: AbortSignal.timeout(4000) }).catch(() => null);
  if (!res?.ok) throw new HttpError(503, 'LM Studio belum jalan di laptop.');
  return (await res.json()).data.filter((m) => m.type !== 'embeddings').map((m) => ({
    id: m.id, images: m.type === 'vlm', context: Math.min(CONFIG.contextTokens, m.max_context_length || CONFIG.contextTokens),
  }));
}

// ---------- generation ----------
const running = new Map(); // chat id -> { text, think, abort, listeners }

// Cautious estimate: Indonesian text uses about 3 characters per token.
const tokens = (text) => Math.ceil(text.length / 3);

const IMAGE_TOKENS = 2000;

const pictures = (file) => file.pages || (file.image ? [file.image] : []);

// What the model receives for one message: documents and text together, images as separate parts.
function modelMessage(message, canSee) {
  const files = JSON.parse(message.files);
  const documents = files.filter((f) => f.text !== undefined).map((f) => `<document name="${f.name}">\n${f.text}\n</document>`);
  const scans = canSee ? files.filter((f) => f.pages).map((f) =>
    `<document name="${f.name}">\nScanned document: its ${f.pages.length} pages are attached as images, in order.\n</document>`) : [];
  const words = [...documents, ...scans, message.content].join('\n\n');
  const images = canSee ? files.flatMap(pictures) : [];
  return {
    size: tokens(words) + images.length * IMAGE_TOKENS + 8,
    message: {
      role: message.role,
      content: images.length
        ? [...images.map((url) => ({ type: 'image_url', image_url: { url } })), { type: 'text', text: words }]
        : words,
    },
  };
}

// The newest messages that fit in the model's context. `from` is the id of the oldest one that
// still fits, or null when the model sees the whole chat.
function history(chat, limit, model) {
  const folder = chat.folder_id && one('SELECT instructions FROM folders WHERE id = ?', chat.folder_id);
  const system = 'You are VION Chat, a helpful assistant. Reply in the language the user writes in.'
    + ' Format with Markdown. Write formulas as plain text (x² + 1/2), never as LaTeX.'
    + (folder?.instructions ? `\n\nInstructions for this folder:\n${folder.instructions}` : '');
  let room = model.context - limit - tokens(system);
  const picked = [];
  let dropped = false;
  const rows = all('SELECT * FROM messages WHERE chat_id = ? ORDER BY id DESC', chat.id);
  for (const row of rows) {
    if (row.role === 'assistant' && !row.content) continue;
    const part = modelMessage(row, model.images);
    room -= part.size;
    if (room < 0) { dropped = true; break; }
    picked.unshift({ id: row.id, message: part.message });
  }
  while (picked[0]?.message.role === 'assistant') picked.shift();
  return { system, messages: picked.map((p) => p.message), from: dropped ? picked[0]?.id ?? null : null };
}

const answerLimit = (think, model) => Math.min(think ? CONFIG.thinkTokens : CONFIG.answerTokens, Math.floor(model.context / 2));

function buildPrompt(chat, limit, model) {
  const { system, messages } = history(chat, limit, model);
  if (!messages.length) throw new HttpError(413, 'Pesan atau file terlalu panjang untuk model ini. Coba bagi menjadi beberapa bagian.');
  return [{ role: 'system', content: system }, ...messages];
}

function lmHeaders() {
  return { 'content-type': 'application/json', ...(CONFIG.lmToken && { authorization: `Bearer ${CONFIG.lmToken}` }) };
}

async function generate(chat, messages, model, think, limit) {
  const job = { text: '', think: '', abort: new AbortController(), listeners: new Set() };
  running.set(chat.id, job);
  const emit = (event) => job.listeners.forEach((send) => send(event));
  let error = '';
  let cut = false;
  try {
    const res = await fetch(`${CONFIG.lmUrl}/chat/completions`, {
      method: 'POST',
      headers: lmHeaders(),
      signal: job.abort.signal,
      // The default Qwen model ignores every other way of turning its reasoning off.
      body: JSON.stringify({
        model: model.id, messages, stream: true, max_tokens: limit, ...(!think && { reasoning_effort: 'none' }),
      }),
    });
    if (!res.ok) throw new Error(`LM Studio ${res.status}: ${(await res.text()).slice(0, 300)}`);
    let buffer = '';
    for await (const part of res.body.pipeThrough(new TextDecoderStream())) {
      buffer += part;
      const lines = buffer.split('\n');
      buffer = lines.pop();
      for (const line of lines) {
        if (!line.startsWith('data:') || line.includes('[DONE]')) continue;
        const data = JSON.parse(line.slice(5));
        if (data.error) throw new Error(`LM Studio: ${data.error.message || 'error'}`);
        const delta = data.choices?.[0]?.delta || {};
        if (data.choices?.[0]?.finish_reason === 'length') cut = true;
        const thought = delta.reasoning_content || delta.reasoning || '';
        const text = delta.content || '';
        job.think += thought;
        job.text += text;
        if (thought || text) emit({ think: thought, text });
      }
    }
    if (cut) {
      error = job.text
        ? 'Jawaban terpotong karena terlalu panjang. Ketik "lanjutkan".'
        : 'VION terlalu lama berpikir. Matikan Think, lalu Retry.';
    }
  } catch (err) {
    if (!job.abort.signal.aborted) {
      console.error(new Date().toISOString(), 'generation failed:', err.message, err.cause?.code || '');
      error = err.cause?.code === 'ECONNREFUSED'
        ? 'LM Studio belum jalan di laptop.'
        : /image|vision/i.test(err.message) ? 'Model ini belum bisa membaca gambar.'
        : 'VION gagal menjawab. Coba Retry.';
    }
  }
  // The chat may have been deleted while VION was answering.
  if (one('SELECT 1 FROM chats WHERE id = ?', chat.id)) {
    run('INSERT INTO messages (chat_id, role, content, think, error) VALUES (?, ?, ?, ?, ?)',
      chat.id, 'assistant', job.text, job.think, error);
    run('UPDATE chats SET updated = ? WHERE id = ?', Date.now(), chat.id);
  }
  running.delete(chat.id);
  emit({ done: true });
}

// ---------- input checks ----------
function text(value, max, label) {
  if (typeof value !== 'string' || value.length > max) throw new HttpError(400, `${label} tidak valid.`);
  return value.trim();
}
function name(value, label) {
  const result = text(value, 120, label);
  if (!result) throw new HttpError(400, `${label} tidak boleh kosong.`);
  return result;
}
function folderId(value) {
  if (value === null || value === undefined) return null;
  if (!one('SELECT 1 FROM folders WHERE id = ?', String(value))) throw new HttpError(404, 'Folder tidak ditemukan.');
  return String(value);
}
function getChat(id) {
  const chat = one('SELECT * FROM chats WHERE id = ?', id);
  if (!chat) throw new HttpError(404, 'Chat tidak ditemukan.');
  return chat;
}
const SCAN_PAGES = 10;
function readFiles(value) {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.length > 10) throw new HttpError(400, 'Maksimal 10 file per pesan.');
  return value.map((f) => {
    const label = name(f?.name, 'Nama file').replace(/["<>\r\n]/g, '_');
    if (f.pages !== undefined) {
      if (!Array.isArray(f.pages) || !f.pages.length || f.pages.length > SCAN_PAGES) {
        throw new HttpError(400, `Maksimal ${SCAN_PAGES} halaman scan per file.`);
      }
      return { name: label, pages: f.pages.map((page) => jpeg(page, 2_000_000)), thumb: jpeg(f.thumb, 100_000) };
    }
    if (f.image === undefined) return { name: label, text: text(f.text, 1_000_000, 'Isi dokumen') };
    return { name: label, image: jpeg(f.image, 2_000_000), thumb: jpeg(f.thumb, 100_000) };
  });
}
function jpeg(value, max) {
  if (typeof value !== 'string' || value.length > max || !/^data:image\/jpeg;base64,[A-Za-z0-9+/]+=*$/.test(value)) {
    throw new HttpError(400, 'Gambar tidak valid.');
  }
  return value;
}

// ---------- routes ----------
const routes = {
  'GET /api/health': { open: true, handle: (req) => ({ ok: true, setup: !hasPassword() && isLocal(req) }) },

  'POST /api/setup': { open: true, async handle(req, body) {
    if (hasPassword() || !isLocal(req)) throw new HttpError(403, 'Password hanya bisa dibuat dari laptop.');
    await saveLogin(body.username, body.password);
    return { token: newSession() };
  } },

  'POST /api/login': { open: true, async handle(req, body) {
    if (!await limited(req, () => checkLogin(body.username, body.password))) {
      throw new HttpError(401, 'Username atau password salah.');
    }
    return { token: newSession() };
  } },

  'POST /api/logout': { handle(req, body, params, session) {
    if (body.all) run('DELETE FROM sessions');
    else run('DELETE FROM sessions WHERE hash = ?', session);
  } },

  // Changing the password logs out every device; this one gets a new session.
  'POST /api/password': { async handle(req, body) {
    checkNewPassword(body.password);
    // Not 401: that would log this device out for a typo.
    if (!await limited(req, () => checkPassword(body.current))) throw new HttpError(400, 'Password lama salah.');
    if (body.password === body.current) throw new HttpError(400, 'Password baru harus beda dari yang lama.');
    await saveLogin(username(), body.password);
    return { token: newSession() };
  } },

  'GET /api/status': { async handle() {
    const ok = await fetch(`${CONFIG.lmUrl}/models`, { headers: lmHeaders(), signal: AbortSignal.timeout(4000) })
      .then((r) => r.ok, () => false);
    return { online: ok, model: currentModel().id };
  } },

  'GET /api/models': { handle: async () => ({ current: currentModel().id, models: await chatModels() }) },

  'POST /api/model': { async handle(req, body) {
    const model = (await chatModels()).find((m) => m.id === body.id);
    if (!model) throw new HttpError(404, 'Model tidak ditemukan di LM Studio.');
    run("INSERT OR REPLACE INTO settings VALUES ('model', ?)", JSON.stringify(model));
  } },

  'GET /api/library': { handle: () => ({
    folders: all('SELECT id, name, instructions FROM folders ORDER BY name COLLATE NOCASE'),
    chats: all('SELECT id, folder_id AS folderId, title, updated FROM chats ORDER BY updated DESC'),
  }) },

  'POST /api/folders': { handle(req, body) {
    const id = crypto.randomUUID();
    run('INSERT INTO folders VALUES (?, ?, ?, ?)', id, name(body.name, 'Nama folder'),
      text(body.instructions ?? '', 20_000, 'Instructions'), Date.now());
    return { id };
  } },

  'PATCH /api/folders/:id': { handle(req, body, { id }) {
    folderId(id);
    run('UPDATE folders SET name = ?, instructions = ? WHERE id = ?', name(body.name, 'Nama folder'),
      text(body.instructions ?? '', 20_000, 'Instructions'), id);
  } },

  // Chats inside a deleted folder are kept and move to "no folder".
  'DELETE /api/folders/:id': { handle(req, body, { id }) { run('DELETE FROM folders WHERE id = ?', id); } },

  'POST /api/chats': { handle(req, body) {
    const id = crypto.randomUUID();
    run('INSERT INTO chats VALUES (?, ?, ?, ?)', id, folderId(body.folderId), name(body.title, 'Judul'), Date.now());
    return { id };
  } },

  'GET /api/chats/:id': { handle(req, body, { id }) {
    const chat = getChat(id);
    const messages = all('SELECT id, role, content, think, files, error FROM messages WHERE chat_id = ? ORDER BY id', id)
      .map((m) => ({ ...m, files: JSON.parse(m.files).map(({ name: label, thumb }) => ({ name: label, thumb })) }));
    const model = currentModel();
    const { from } = history(chat, answerLimit(false, model), model);
    return { id, title: chat.title, folderId: chat.folder_id, messages, running: running.has(id), remembersFrom: from };
  } },

  'PATCH /api/chats/:id': { handle(req, body, { id }) {
    const chat = getChat(id);
    run('UPDATE chats SET title = ?, folder_id = ? WHERE id = ?',
      body.title === undefined ? chat.title : name(body.title, 'Judul'),
      body.folderId === undefined ? chat.folder_id : folderId(body.folderId), id);
  } },

  'DELETE /api/chats/:id': { handle(req, body, { id }) {
    running.get(id)?.abort.abort();
    run('DELETE FROM chats WHERE id = ?', id);
  } },

  // Send a message. With `from`, that message and everything after it is replaced (Edit and Retry).
  'POST /api/chats/:id/send': { handle(req, body, { id }) {
    const chat = getChat(id);
    if (running.has(id)) throw new HttpError(409, 'VION masih menjawab di chat ini.');
    let files = readFiles(body.files);
    const content = body.content === undefined ? null : text(body.content, 500_000, 'Pesan');
    const think = body.think === true;
    const model = currentModel();
    // A small model keeps at least half of its room for the question.
    if (!model.images && files.some((f) => pictures(f).length)) {
      throw new HttpError(400, 'Model yang dipilih tidak bisa membaca gambar. Ganti model dulu.');
    }
    const limit = answerLimit(think, model);
    let prompt;
    db.exec('BEGIN');
    try {
      if (body.from !== undefined) {
        const old = one('SELECT * FROM messages WHERE id = ? AND chat_id = ?', Number(body.from), id);
        if (!old) throw new HttpError(404, 'Pesan tidak ditemukan.');
        if (old.role === 'user') files = [...JSON.parse(old.files), ...files]; // an edit keeps its documents
        run('DELETE FROM messages WHERE chat_id = ? AND id >= ?', id, old.id);
      }
      if (content !== null) {
        if (!content && !files.length) throw new HttpError(400, 'Pesan masih kosong.');
        run('INSERT INTO messages (chat_id, role, content, files) VALUES (?, ?, ?, ?)',
          id, 'user', content, JSON.stringify(files));
      }
      if (one('SELECT role FROM messages WHERE chat_id = ? ORDER BY id DESC LIMIT 1', id)?.role !== 'user') {
        throw new HttpError(400, 'Tidak ada pesan untuk dijawab.');
      }
      prompt = buildPrompt(chat, limit, model);
      run('UPDATE chats SET updated = ? WHERE id = ?', Date.now(), id);
      db.exec('COMMIT');
    } catch (err) {
      db.exec('ROLLBACK');
      throw err;
    }
    generate(chat, prompt, model, think, limit); // keeps going when the phone locks or loses signal
  } },

  'POST /api/chats/:id/stop': { handle(req, body, { id }) { running.get(id)?.abort.abort(); } },

  // First event is everything written so far, then the live pieces.
  'GET /api/chats/:id/stream': { handle(req, body, { id }, session, res) {
    getChat(id);
    const job = running.get(id);
    res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store' });
    const send = (event) => {
      res.write(`data: ${JSON.stringify(event)}\n\n`);
      if (event.done) res.end();
    };
    if (!job) { send({ done: true }); return res; }
    send({ think: job.think, text: job.text });
    const beat = setInterval(() => res.write(': keep\n\n'), 15000);
    job.listeners.add(send);
    res.on('close', () => { clearInterval(beat); job.listeners.delete(send); });
    return res;
  } },
};

const table = Object.entries(routes).map(([key, route]) => {
  const [method, pattern] = key.split(' ');
  return { method, regex: new RegExp(`^${pattern.replace(/:(\w+)/g, '(?<$1>[\\w-]+)')}$`), ...route };
});

async function readBody(req) {
  const parts = [];
  let size = 0;
  for await (const part of req) {
    size += part.length;
    if (size > 15e6) throw new HttpError(413, 'Ukuran pesan terlalu besar.');
    parts.push(part);
  }
  if (!size) return {};
  try {
    const body = JSON.parse(Buffer.concat(parts).toString('utf8'));
    if (body && typeof body === 'object') return body;
  } catch { /* reported below */ }
  throw new HttpError(400, 'Format tidak valid.');
}

// ---------- UI for the laptop itself (the phone loads the same files from GitHub Pages) ----------
const TYPES = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css',
  '.json': 'application/json', '.webmanifest': 'application/manifest+json', '.png': 'image/png', '.svg': 'image/svg+xml', '.woff2': 'font/woff2',
};
function serveFile(pathname, res) {
  const file = path.join(DOCS, pathname === '/' ? 'index.html' : decodeURIComponent(pathname));
  if (!file.startsWith(DOCS + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
    throw new HttpError(404, 'Tidak ditemukan.');
  }
  res.writeHead(200, {
    'content-type': TYPES[path.extname(file)] || 'application/octet-stream',
    'cache-control': 'no-cache', 'x-content-type-options': 'nosniff', 'x-frame-options': 'DENY',
  });
  fs.createReadStream(file).pipe(res);
}

function reply(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store', 'x-content-type-options': 'nosniff' });
  res.end(JSON.stringify(body ?? {}));
}

const server = http.createServer(async (req, res) => {
  try {
    const { pathname } = new URL(req.url, 'http://localhost');
    const origin = req.headers.origin;
    if (origin) {
      if (!ORIGINS.has(origin)) throw new HttpError(403, 'Origin tidak diizinkan.');
      res.setHeader('access-control-allow-origin', origin);
      res.setHeader('vary', 'origin');
    }
    if (req.method === 'OPTIONS') {
      res.writeHead(204, {
        'access-control-allow-methods': 'GET, POST, PATCH, DELETE',
        'access-control-allow-headers': 'authorization, content-type',
        'access-control-max-age': '600',
      });
      return res.end();
    }
    if (!pathname.startsWith('/api/')) {
      if (req.method !== 'GET') throw new HttpError(405, 'Method tidak didukung.');
      return serveFile(pathname, res);
    }
    for (const route of table) {
      const match = route.method === req.method && route.regex.exec(pathname);
      if (!match) continue;
      const session = route.open ? null : requireSession(req);
      const body = req.method === 'GET' ? {} : await readBody(req);
      const result = await route.handle(req, body, match.groups || {}, session, res);
      return result === res ? undefined : reply(res, 200, result);
    }
    throw new HttpError(404, 'Tidak ditemukan.');
  } catch (err) {
    if (!err.status) console.error(new Date().toISOString(), err);
    if (res.headersSent) return res.destroy();
    reply(res, err.status || 500, { error: err.status ? err.message : 'Ada error di server.' });
  }
});

server.listen(CONFIG.port, '127.0.0.1', () => {
  backup();
  setInterval(backup, 36e5).unref();
  console.log(`VION Chat: http://localhost:${CONFIG.port}${hasPassword() ? '' : ' (buka untuk membuat password)'}`);
});
