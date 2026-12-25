import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';

const PORT = 18787;
const LM_PORT = 18788;
const BASE = `http://127.0.0.1:${PORT}`;
const seen = []; // requests the fake LM Studio received
let slow = false;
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
  res.writeHead(200, { 'content-type': 'text/event-stream' });
  const say = (delta) => res.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
  say({ reasoning_content: 'hmm' });
  say({ content: 'Halo ' });
  if (slow) await new Promise((r) => setTimeout(r, 700));
  say({ content: 'Ray' });
  res.write(`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: finish }] })}\n\n`);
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
let child;
test.before(async () => {
  await new Promise((r) => lm.listen(LM_PORT, '127.0.0.1', r));
  child = spawn(process.execPath, ['server/server.mjs'], {
    env: { ...process.env, PORT, LM_URL: `http://127.0.0.1:${LM_PORT}/v1`, VION_CHAT_DATA: data }, stdio: ['ignore', 'pipe', 'inherit'],
  });
  await new Promise((r) => child.stdout.once('data', r));
});
test.after(() => { child.kill(); lm.close(); lm.closeAllConnections(); });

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

test('logout of all devices ends every session', async () => {
  await api('POST', '/api/logout', { all: true });
  assert.equal((await api('GET', '/api/library')).status, 401);
});
