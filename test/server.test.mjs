import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';

const PORT = 18787;
const LM_PORT = 18788;
const BASE = `http://127.0.0.1:${PORT}`;
const seen = []; // requests the fake LM Studio received
let slow = false;
let picked = '0';
let finish = 'stop';
let token = '';

const lm = http.createServer(async (req, res) => {
  if (req.url === '/v1/models') return res.end('{}');
  if (req.url === '/api/v0/models') {
    return res.end(JSON.stringify({ data: [
      { id: 'kecil', type: 'llm', max_context_length: 8192 }, { id: 'nomic', type: 'embeddings' }] }));
  }
  let body = '';
  for await (const part of req) body += part;
  seen.push(JSON.parse(body));
  if (!seen.at(-1).stream) return res.end(JSON.stringify({ choices: [{ message: { content: picked } }] })); // choosing a skill
  res.writeHead(200, { 'content-type': 'text/event-stream' });
  const say = (delta) => res.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
  say({ reasoning_content: 'hmm' });
  say({ content: 'Halo ' });
  if (slow) await new Promise((r) => setTimeout(r, 700));
  say({ content: 'Ray' });
  res.write(`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: finish }] })}\n\n`);
  res.write(`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 1200, completion_tokens: 34 } })}\n\n`);
  res.end('data: [DONE]\n\n');
});

const api = async (method, url, body, headers = {}) => {
  const res = await fetch(BASE + url, {
    method, headers: { authorization: `Bearer ${token}`, ...headers }, body: body && JSON.stringify(body),
  });
  return { status: res.status, body: await res.json(), headers: res.headers };
};
const answered = async (id) => { await (await fetch(`${BASE}/api/chats/${id}/stream`, { headers: { authorization: `Bearer ${token}` } })).text(); };
const newChat = async (extra = {}) => (await api('POST', '/api/chats', { title: 'Tes', ...extra })).body.id;

const data = fs.mkdtempSync(path.join(os.tmpdir(), 'vion-chat-'));
const backups = path.join(data, 'backup');
// The local date some days ago, as in the names of the copies.
const day = (ago) => { const d = new Date(); d.setDate(d.getDate() - ago); return [d.getFullYear(), String(d.getMonth() + 1).padStart(2, '0'), String(d.getDate()).padStart(2, '0')].join('-'); };
let child;
test.before(async () => {
  fs.mkdirSync(backups);
  for (const name of [`vion-chat-${day(6)}.db`, `vion-chat-${day(7)}.db`, `vion-chat-${day(30)}-before-update-0900.db`, 'catatan.db']) fs.writeFileSync(path.join(backups, name), '');
  await new Promise((r) => lm.listen(LM_PORT, '127.0.0.1', r));
  const built = path.resolve('server-rs/target/release', process.platform === 'win32' ? 'vion-chat.exe' : 'vion-chat');
  child = spawn(process.env.SERVER_BIN || built, [], {
    env: { ...process.env, PORT, LM_URL: `http://127.0.0.1:${LM_PORT}/v1`, VION_CHAT_DATA: data, VION_CHAT_BACKUP: backups }, stdio: ['ignore', 'pipe', 'inherit'],
  });
  await new Promise((r) => child.stdout.once('data', r));
});
test.after(() => { child.kill(); lm.close(); lm.closeAllConnections(); });
const addUser = (name, password) => {
  const built = path.resolve('server-rs/target/release', process.platform === 'win32' ? 'vion-chat.exe' : 'vion-chat');
  return spawnSync(process.env.SERVER_BIN || built, ['add-user', name], { env: { ...process.env, VION_CHAT_DATA: data }, input: `${password}\r\n`, encoding: 'utf8' });
};

test('setup works only from the laptop, and only once', async () => {
  const password = 'kata-sandi-panjang';
  assert.equal((await api('POST', '/api/setup', { username: 'Budi', password }, { 'x-forwarded-for': '8.8.8.8' })).status, 403);
  assert.equal((await api('POST', '/api/setup', { username: 'Budi', password: 'pendek' })).status, 400);
  token = (await api('POST', '/api/setup', { username: 'Budi', password })).body.token;
  assert.ok(token);
  assert.equal((await api('POST', '/api/setup', { username: 'Budi', password })).status, 403);
});

test('everything except health and login needs a session', async () => {
  const none = { authorization: '' };
  for (const [method, url] of [['GET', '/api/library'], ['GET', '/api/status'], ['POST', '/api/chats'], ['DELETE', '/api/folders/x'], ['GET', '/api/chats/x/stream']]) {
    assert.equal((await api(method, url, undefined, none)).status, 401, `${method} ${url}`);
  }
  assert.equal((await api('GET', '/api/health', undefined, none)).status, 200);
});

test('only the known site may call the server, and files stay inside docs', async () => {
  assert.equal((await api('GET', '/api/library', undefined, { origin: 'https://evil.example' })).status, 403);
  const good = await api('GET', '/api/library', undefined, { origin: 'https://raymondgio.github.io' });
  assert.equal(good.headers.get('access-control-allow-origin'), 'https://raymondgio.github.io');
  for (const url of ['/..%2fpackage.json', '/%2e%2e/server/server.mjs', '/..%2fdata%2fvion-chat.db']) {
    assert.equal((await api('GET', url)).status, 404, url);
  }
});

test('a chat in a folder uses its instructions, streams, and is saved', async () => {
  const folder = (await api('POST', '/api/folders', { name: 'Kerja', instructions: 'Jawab singkat' })).body.id;
  const id = await newChat({ folderId: folder });
  assert.equal((await api('POST', `/api/chats/${id}/send`, { content: 'hai', files: [{ name: 'a.pdf', text: 'isi dokumen' }] })).status, 200);
  await answered(id);
  const sent = seen.at(-1).messages;
  assert.match(sent[0].content, /Jawab singkat/);
  assert.match(sent[1].content, /isi dokumen[\s\S]*hai/);
  const { messages } = (await api('GET', `/api/chats/${id}`)).body;
  assert.deepEqual(messages.map((m) => [m.role, m.content, m.think]), [['user', 'hai', ''], ['assistant', 'Halo Ray', 'hmm']]);

  await api('POST', `/api/chats/${id}/send`, { from: messages[0].id, content: 'edit' });
  await answered(id);
  assert.match(seen.at(-1).messages[1].content, /isi dokumen[\s\S]*edit/, 'an edit keeps its document');
  assert.equal((await api('GET', `/api/chats/${id}`)).body.messages.length, 2);

  await api('DELETE', `/api/folders/${folder}`);
  assert.equal((await api('GET', `/api/chats/${id}`)).body.folderId, null, 'the chat survives its folder');
});

test('images reach the model as images', async () => {
  const id = await newChat();
  const image = 'data:image/jpeg;base64,AAAA';
  await api('POST', `/api/chats/${id}/send`, { content: 'apa ini', files: [{ name: 'x.jpg', image, thumb: image }] });
  await answered(id);
  assert.equal(seen.at(-1).messages[1].content[0].image_url.url, image);
  const scanned = await newChat();
  await api('POST', `/api/chats/${scanned}/send`, { content: 'review', files: [{ name: 's.pdf', pages: [image, image], thumb: image }] });
  await answered(scanned);
  const parts = seen.at(-1).messages[1].content;
  assert.deepEqual(parts.map((p) => p.type), ['image_url', 'image_url', 'text']);
  assert.match(parts[2].text, /2 pages are attached as images/);
  assert.equal((await api('POST', `/api/chats/${id}/send`, { content: 'x', files: [{ name: 'x', image: 'https://evil.example/a.jpg', thumb: image }] })).status, 400);
});

test('the answer is finished even when nobody is listening; stop keeps the part already written', async () => {
  slow = true;
  const id = await newChat();
  await api('POST', `/api/chats/${id}/send`, { content: 'hai' });
  assert.equal((await api('POST', `/api/chats/${id}/send`, { content: 'lagi' })).status, 409);
  await new Promise((r) => setTimeout(r, 1000));
  assert.equal((await api('GET', `/api/chats/${id}`)).body.messages[1].content, 'Halo Ray');
  await api('POST', `/api/chats/${id}/send`, { content: 'hai' });
  await new Promise((r) => setTimeout(r, 200));
  await api('POST', `/api/chats/${id}/stop`);
  await answered(id);
  const last = (await api('GET', `/api/chats/${id}`)).body.messages.at(-1);
  assert.deepEqual([last.content, last.error], ['Halo ', '']);
  slow = false;
});

test('Think is off unless asked for, and a cut answer says so', async () => {
  const id = await newChat();
  finish = 'length';
  await api('POST', `/api/chats/${id}/send`, { content: 'hai' });
  await answered(id);
  assert.equal(seen.at(-1).reasoning_effort, 'none');
  assert.equal(seen.at(-1).ttl, 1800);
  assert.match((await api('GET', `/api/chats/${id}`)).body.messages[1].error, /terpotong/);
  finish = 'stop';
  await api('POST', `/api/chats/${id}/send`, { content: 'hai', think: true });
  await answered(id);
  assert.equal('reasoning_effort' in seen.at(-1), false);
  assert.ok(seen.at(-1).max_tokens > 8192);
});

test('a message that is too long is refused and not saved', async () => {
  const id = await newChat();
  assert.equal((await api('POST', `/api/chats/${id}/send`, { content: 'x', files: [{ name: 'a', text: 'a'.repeat(400000) }] })).status, 413);
  assert.equal((await api('GET', `/api/chats/${id}`)).body.messages.length, 0);
});

test('another model can be picked, and its smaller context is respected', async () => {
  assert.deepEqual((await api('GET', '/api/models')).body.models.map((m) => m.id), ['kecil']);
  assert.equal((await api('POST', '/api/model', { id: 'nomic' })).status, 404);
  assert.equal((await api('POST', '/api/model', { id: 'kecil' })).status, 200);
  const id = await newChat();
  assert.equal((await api('POST', `/api/chats/${id}/send`, { content: 'a'.repeat(20000) })).status, 413);
  const image = 'data:image/jpeg;base64,AAAA';
  assert.equal((await api('POST', `/api/chats/${id}/send`, { content: 'x', files: [{ name: 'x', image, thumb: image }] })).status, 400);
  await api('POST', `/api/chats/${id}/send`, { content: 'hai' });
  await answered(id);
  assert.deepEqual([seen.at(-1).model, seen.at(-1).max_tokens], ['kecil', 4096]);
});

test('five wrong passwords lock that address only', async () => {
  const guess = (ip, password, username = 'budi') => api('POST', '/api/login', { username, password }, { 'x-forwarded-for': ip });
  const results = await Promise.all(Array.from({ length: 8 }, () => guess('1.1.1.1', 'salah')));
  assert.equal(results.filter((r) => r.status === 401).length, 5);
  assert.equal((await guess('1.1.1.1', 'kata-sandi-panjang')).status, 429);
  assert.equal((await guess('2.2.2.2', 'kata-sandi-panjang')).status, 200);
  assert.equal((await guess('4.4.4.4', 'kata-sandi-panjang', 'orang-lain')).status, 401);
  assert.equal((await guess('1.1.1.1, 3.3.3.3', 'kata-sandi-panjang')).status, 200, 'a forged first entry is ignored');
});

test('scanned pages reach the model as images, ten at most', async () => {
  await api('POST', '/api/model', { id: 'kecil' });
  const image = 'data:image/jpeg;base64,AAAA';
  const scan = (count) => ({ content: 'review', files: [{ name: 'scan.pdf', pages: Array(count).fill(image), thumb: image }] });
  const id = await newChat();
  assert.match((await api('POST', `/api/chats/${id}/send`, scan(2))).body.error, /tidak bisa membaca gambar/);
  assert.equal((await api('POST', `/api/chats/${id}/send`, scan(11))).status, 400);
});

test('the chat says from where the model still remembers', async () => {
  const id = await newChat();
  const ask = async (content) => { await api('POST', `/api/chats/${id}/send`, { content }); await answered(id); };
  await ask('a'.repeat(7000));
  assert.equal((await api('GET', `/api/chats/${id}`)).body.remembersFrom, null);
  await ask('b'.repeat(7000));
  const { messages, remembersFrom } = (await api('GET', `/api/chats/${id}`)).body;
  assert.equal(remembersFrom, messages[2].id);
});

test('a copy of the database is saved every day, and older than 7 days is deleted', () => {
  const copies = fs.readdirSync(backups);
  assert.deepEqual(copies.sort(), [`vion-chat-${day(6)}.db`, 'catatan.db', `vion-chat-${day(0)}.db`].sort());
  const built = path.resolve('server-rs/target/release', process.platform === 'win32' ? 'vion-chat.exe' : 'vion-chat');
  const made = spawnSync(process.env.SERVER_BIN || built, ['backup'], { env: { ...process.env, VION_CHAT_DATA: data, VION_CHAT_BACKUP: backups }, encoding: 'utf8' });
  assert.equal(made.status, 0, made.stderr);
  assert.ok(fs.readdirSync(backups).some((c) => /-before-update-\d{4}\.db$/.test(c)));
});

test('the password can be changed; old sessions and the old password stop working', async () => {
  const change = (current, password) => api('POST', '/api/password', { current, password }, { 'x-forwarded-for': '5.5.5.5' });
  const before = token;
  assert.equal((await change('salah', 'sandi-baru-panjang')).status, 400);
  assert.equal((await change('kata-sandi-panjang', 'pendek')).status, 400);
  token = (await change('kata-sandi-panjang', 'sandi-baru-panjang')).body.token;
  assert.equal((await api('GET', '/api/library')).status, 200);
  assert.equal((await api('GET', '/api/library', undefined, { authorization: `Bearer ${before}` })).status, 401);
  const login = (password, ip) => api('POST', '/api/login', { username: 'budi', password }, { 'x-forwarded-for': ip });
  assert.equal((await login('kata-sandi-panjang', '6.6.6.6')).status, 401);
  assert.equal((await login('sandi-baru-panjang', '6.6.6.6')).status, 200);
  const results = await Promise.all(Array.from({ length: 7 }, () => change('salah', 'sandi-lain-panjang')));
  assert.ok(results.some((r) => r.status === 429), 'guessing the current password is limited too');
});

test('files of a folder are sent with every chat in it', async () => {
  const files = [{ name: 'brd.docx', text: 'isi BRD rahasia' }];
  const folder = (await api('POST', '/api/folders', { name: 'Proyek', files })).body.id;
  assert.deepEqual((await api('GET', `/api/folders/${folder}`)).body.files, files);
  await api('PATCH', `/api/folders/${folder}`, { name: 'Proyek 2' });
  const id = await newChat({ folderId: folder });
  await api('POST', `/api/chats/${id}/send`, { content: 'ringkas' });
  await answered(id);
  assert.match(seen.at(-1).messages[0].content, /brd\.docx[\s\S]*isi BRD rahasia/);
  assert.equal((await api('GET', '/api/library')).body.folders.find((f) => f.id === folder).fileCount, 1);
  const image = 'data:image/jpeg;base64,AAAA';
  assert.equal((await api('PATCH', `/api/folders/${folder}`, { name: 'x', files: [{ name: 'a.jpg', image, thumb: image }] })).status, 400);
  assert.equal((await api('PATCH', `/api/folders/${folder}`, { name: 'x', files: [{ name: 'a', text: 'a'.repeat(100001) }] })).status, 413);
});

test('the prompt library starts with defaults and can be changed', async () => {
  assert.ok((await api('GET', '/api/library')).body.prompts.some((p) => p.title === 'Review PRD'));
  const prompts = [{ title: 'Punyaku', text: 'Tolong cek:\n\n', pick: false }];
  assert.equal((await api('POST', '/api/prompts', { prompts })).status, 200);
  assert.deepEqual((await api('GET', '/api/library')).body.prompts, prompts);
  assert.equal((await api('POST', '/api/prompts', { prompts: [{ title: '', text: 'x' }] })).status, 400);
});

test('a chat reports how much of the context it uses', async () => {
  const folder = (await api('POST', '/api/folders', { name: 'K', instructions: 'i'.repeat(300), files: [{ name: 'a', text: 'b'.repeat(600) }] })).body.id;
  const id = await newChat({ folderId: folder });
  await api('POST', `/api/chats/${id}/send`, { content: 'c'.repeat(90), files: [{ name: 'd', text: 'e'.repeat(900) }] });
  await answered(id);
  assert.equal(seen.at(-1).stream_options.include_usage, true);
  const { context } = (await api('GET', `/api/chats/${id}`)).body;
  assert.deepEqual(context.turns, [1234]);
  assert.equal(context.parts.instructions, 100);
  assert.ok(context.parts.folderFiles >= 200 && context.parts.documents >= 300 && context.parts.user >= 30 && context.parts.assistant > 0);
  assert.equal(context.estimate, Object.values(context.parts).reduce((a, b) => a + b));
  assert.ok(context.limit > 0);
});

test('an answer tells how long it took', async () => {
  const id = await newChat();
  slow = true;
  await api('POST', `/api/chats/${id}/send`, { content: 'hai' });
  await answered(id);
  slow = false;
  const [question, answer] = (await api('GET', `/api/chats/${id}`)).body.messages;
  assert.equal(question.totalMs, 0);
  assert.equal(answer.tokens, 34);
  assert.ok(answer.writeMs >= 650 && answer.totalMs >= answer.writeMs && answer.totalMs < 5000, JSON.stringify(answer));
});

test('logout of all devices ends every session', async () => {
  await api('POST', '/api/logout', { all: true });
  assert.equal((await api('GET', '/api/library')).status, 401);
});

test('the model picks a skill, a named one needs no question, and the choice can be changed', async () => {
  token = (await api('POST', '/api/login', { username: 'budi', password: 'sandi-baru-panjang' }, { 'x-forwarded-for': '9.9.9.9' })).body.token;
  const file = '---\r\nname: "Review PRD"\r\ndescription: "Saat minta \\"cek\\" PRD"\r\n---\r\n\r\nCek success metrics.';
  const prd = (await api('POST', '/api/skills', { file, filename: 'SKILL.md' })).body;
  assert.deepEqual([prd.name, prd.about, prd.body, prd.mode], ['Review PRD', 'Saat minta "cek" PRD', 'Cek success metrics.', 'auto']);
  const chart = (await api('POST', '/api/skills', { name: 'chart', about: 'Saat kirim chart', body: 'Baca trend.' })).body;
  const style = (await api('POST', '/api/skills', { name: 'gaya', body: 'Pakai kata account.', mode: 'always' })).body;
  assert.equal((await api('POST', '/api/skills', { name: 'x', body: 'y' })).status, 400, 'auto needs a description');
  const id = await newChat();
  const last = async () => (await api('GET', `/api/chats/${id}`)).body.messages.at(-1);
  const send = async (body) => { const n = seen.length; assert.equal((await api('POST', `/api/chats/${id}/send`, body)).status, 200); await answered(id); return seen.slice(n); };

  picked = '1'; // the list is sorted by name: 1 is "chart"
  let calls = await send({ content: 'gimana ini?', files: [{ name: 'a.txt', text: 'isi' }] });
  assert.equal(calls.length, 2);
  assert.ok(calls[0].messages[1].content.includes('1. chart: Saat kirim chart') && !calls[0].messages[1].content.includes('gaya'));
  assert.ok(calls[1].messages[0].content.includes('Pakai kata account.') && calls[1].messages.at(-1).content.includes('Baca trend.'));
  assert.deepEqual((await last()).skill, { id: chart.id, name: 'chart', manual: false });
  assert.ok((await api('GET', `/api/chats/${id}`)).body.context.parts.skills > 0);

  calls = await send({ content: 'Tolong review-PRD ini' });
  assert.equal(calls.length, 1, 'the name was in the message');
  assert.ok(calls[0].messages.at(-1).content.includes('Cek success metrics.') && !JSON.stringify(calls[0]).includes('Baca trend.'));

  calls = await send({ from: (await last()).id, skill: null });
  assert.ok(calls.length === 1 && !calls[0].messages.at(-1).content.includes('<skill'));
  assert.equal((await last()).skill.manual, true);
  calls = await send({ from: (await last()).id, skill: chart.id });
  assert.ok(calls[0].messages.at(-1).content.includes('Baca trend.'));
  picked = 'tidak tahu';
  await send({ content: 'halo' });
  assert.equal((await last()).skill, null);

  assert.equal((await api('PATCH', `/api/skills/${chart.id}`, { mode: 'off' })).body.body, 'Baca trend.');
  const again = (await api('POST', '/api/skills', { file: '---\nname: chart\ndescription: >\n  baris satu\n  baris dua\n---\nBaru.' })).body;
  assert.deepEqual([again.id, again.mode, again.about, again.body], [chart.id, 'off', 'baris satu baris dua', 'Baru.']);
  for (const skill of [prd, chart, style]) await api('DELETE', `/api/skills/${skill.id}`);
  assert.deepEqual((await api('GET', '/api/library')).body.skills, []);
});

// Last: it logs in as other accounts.
test('a second account sees nothing of the first, and cannot reach it by id', async () => {
  token = (await api('POST', '/api/login', { username: 'budi', password: 'sandi-baru-panjang' }, { 'x-forwarded-for': '7.7.7.7' })).body.token;
  const chat = await newChat();
  const folder = (await api('POST', '/api/folders', { name: 'Rahasia', instructions: '' })).body.id;
  await api('POST', '/api/prompts', { prompts: [{ title: 'Punyaku', text: 'x', pick: false }] });
  const skill = (await api('POST', '/api/skills', { name: 'punyaku', about: 'x', body: 'y' })).body.id;
  const owner = token;
  assert.ok(chat && folder);

  assert.notEqual(addUser('Sari', 'pendek').status, 0);
  assert.equal(addUser('Sari', 'password-kedua-panjang').status, 0);
  token = '';
  assert.equal((await api('POST', '/api/login', { username: 'sari', password: 'salah-sekali-ini' })).status, 401);
  const login = await api('POST', '/api/login', { username: 'sari', password: 'password-kedua-panjang' });
  assert.equal(login.status, 200);
  token = login.body.token;

  const library = (await api('GET', '/api/library')).body;
  assert.deepEqual([library.chats, library.folders, library.skills], [[], [], []]);
  assert.ok(!library.prompts.some((p) => p.title === 'Punyaku'));
  for (const [method, url, body] of [['GET', `/api/chats/${chat}`], ['PATCH', `/api/chats/${chat}`, { title: 'x' }], ['DELETE', `/api/chats/${chat}`],
    ['POST', `/api/chats/${chat}/send`, { content: 'hai' }], ['POST', `/api/chats/${chat}/stop`], ['GET', `/api/chats/${chat}/stream`],
    ['GET', `/api/skills/${skill}`], ['PATCH', `/api/skills/${skill}`, { mode: 'off' }],
    ['GET', `/api/folders/${folder}`], ['PATCH', `/api/folders/${folder}`, { name: 'x' }], ['POST', '/api/chats', { title: 'x', folderId: folder }]]) {
    assert.equal((await api(method, url, body)).status, 404, `${method} ${url}`);
  }
  await api('DELETE', `/api/folders/${folder}`);
  await api('POST', '/api/logout', { all: true });

  token = owner; // logging out everywhere only ends the other account's sessions
  const mine = (await api('GET', '/api/library')).body;
  assert.ok(mine.chats.some((c) => c.id === chat) && mine.folders.some((f) => f.id === folder));
});
