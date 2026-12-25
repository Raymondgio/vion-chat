// VION Chat UI. The same files run on GitHub Pages (phone) and on http://localhost (laptop).
import { docx } from './export.js';

const $ = (id) => document.getElementById(id);
const local = ['localhost', '127.0.0.1'].includes(location.hostname);
const API = local ? '' : (window.VION_API || '').replace(/\/$/, '');
const TOKEN = 'vion-chat-token';
const OPEN = 'vion-chat-open-folders';
const THINK = 'vion-chat-think';

let library = { folders: [], chats: [] };
let chat = blank();
let files = [];       // files waiting to be sent: { name, text } or { name, image, thumb }
let reading = 0;      // files still being read
let editing = null;   // id of the message being edited
let answer = null;    // live answer: { text, think }
let view = 0;         // changes whenever another chat is shown, so late replies are ignored
let streaming = null; // AbortController of the open stream
let openFolders = new Set(JSON.parse(localStorage.getItem(OPEN) || '[]'));

function blank(folderId = null) { return { id: null, folderId, title: 'New chat', messages: [], running: false }; }

// ---------- server ----------
class Offline extends Error {}
async function request(method, path, body, signal) {
  let res;
  try {
    res = await fetch(API + path, {
      method, signal,
      headers: {
        authorization: `Bearer ${localStorage.getItem(TOKEN) || ''}`,
        ...(body && { 'content-type': 'application/json' }),
      },
      body: body && JSON.stringify(body),
    });
  } catch (err) {
    if (err.name === 'AbortError') throw err;
    throw new Offline('Laptop tidak bisa dihubungi. Pastikan laptop menyala dan online.');
  }
  if (res.ok) return res;
  // Without a JSON answer the reply came from the tunnel, not from our server.
  const data = await res.json().catch(() => null);
  if (!data) throw new Offline('Server VION Chat di laptop belum jalan.');
  if (res.status === 401 && path !== '/api/login') { localStorage.removeItem(TOKEN); showLogin(); }
  throw new Error(data.error);
}
const call = async (...args) => (await request(...args)).json();
const attempt = (fn) => async (...args) => {
  try { $('notice').textContent = ''; return await fn(...args); } catch (err) {
    if (err.name !== 'AbortError') $('notice').textContent = err.message;
    if (err instanceof Offline) setStatus('bad', 'Laptop offline');
  }
};

// ---------- small helpers ----------
function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c !== null && c !== undefined));
  return node;
}
function icon(id, className = '') {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', className);
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `#i-${id}`);
  svg.append(use);
  return svg;
}
function setStatus(kind, label) { $('status').className = kind; $('status').textContent = label; }

// Resolves with the clicked button's value, or null when closed.
function dialog(...content) {
  const box = $('dialog');
  box.firstElementChild.replaceChildren(...content);
  box.returnValue = '';
  box.showModal();
  return new Promise((resolve) => box.addEventListener('close', () => resolve(box.returnValue || null), { once: true }));
}
const heading = (textContent) => el('h3', { textContent });
function actions(label, danger = false) {
  return el('div', { className: 'act' },
    el('button', { type: 'button', textContent: 'Cancel', onclick: () => $('dialog').close() }),
    el('button', { value: 'ok', textContent: label, className: `primary${danger ? ' danger' : ''}` }));
}
const menu = (title, items) => dialog(heading(title), el('div', { className: 'menu' },
  ...items.map(([value, textContent, danger]) => el('button', { value, textContent, className: danger ? 'danger' : '' }))));
const confirmDelete = (title, detail) => dialog(heading(title), el('p', { textContent: detail }), actions('Delete', true));

// ---------- login ----------
let setup = false;
async function showLogin() {
  view++;
  streaming?.abort();
  library = { folders: [], chats: [] };
  chat = blank();
  answer = null;
  if ($('dialog').open) $('dialog').close();
  $('app').hidden = true;
  $('login').hidden = false;
  $('login-error').textContent = '';
  try {
    setup = (await call('GET', '/api/health')).setup;
    if (setup) {
      $('login-hint').textContent = 'Buat username dan password. Password minimal 12 karakter.';
      $('password').autocomplete = 'new-password';
      $('login-form').querySelector('button').textContent = 'Simpan';
    }
  } catch (err) { $('login-error').textContent = err.message; }
}
$('login-form').onsubmit = async (event) => {
  event.preventDefault();
  const button = event.target.querySelector('button');
  button.disabled = true;
  $('login-error').textContent = '';
  try {
    const { token } = await call('POST', setup ? '/api/setup' : '/api/login', { username: $('username').value, password: $('password').value });
    localStorage.setItem(TOKEN, token);
    $('password').value = '';
    await start();
  } catch (err) { $('login-error').textContent = err.message; }
  button.disabled = false;
};

// ---------- sidebar ----------
const loadLibrary = async () => { library = await call('GET', '/api/library'); drawLibrary(); };

function chatRow(item) {
  return el('div', { className: `row${item.id === chat.id ? ' on' : ''}` },
    el('button', { className: 'open', onclick: () => openChat(item.id) }, el('span', { className: 'label', textContent: item.title })),
    el('button', { className: 'icon', ariaLabel: `Menu ${item.title}`, onclick: () => chatMenu(item) }, icon('more')));
}
function folderBlock(folder, chats, forceOpen) {
  const open = forceOpen || openFolders.has(folder.id);
  const toggle = el('button', { className: 'open folder', ariaExpanded: String(open), onclick: () => {
    if (openFolders.has(folder.id)) openFolders.delete(folder.id); else openFolders.add(folder.id);
    localStorage.setItem(OPEN, JSON.stringify([...openFolders]));
    drawLibrary();
  } }, icon('chevron', 'chev'), icon('folder'), el('span', { className: 'label', textContent: folder.name }));
  const row = el('div', { className: 'row' }, toggle,
    el('button', { className: 'icon', ariaLabel: `Chat baru di ${folder.name}`, onclick: () => newChat(folder.id) }, icon('plus')),
    el('button', { className: 'icon', ariaLabel: `Menu folder ${folder.name}`, onclick: () => folderMenu(folder) }, icon('more')));
  if (!open) return [row];
  return [row, el('div', { className: 'inside' }, ...(chats.length ? chats.map(chatRow)
    : [el('p', { className: 'hint', textContent: 'Belum ada chat.' })]))];
}
function drawLibrary() {
  const query = $('search').value.trim().toLowerCase();
  const match = (s) => s.toLowerCase().includes(query);
  const nodes = [el('div', { className: 'group' }, 'Folders',
    el('button', { className: 'icon', ariaLabel: 'Folder baru', onclick: attempt(() => editFolder()) }, icon('plus')))];
  for (const folder of library.folders) {
    const inside = library.chats.filter((c) => c.folderId === folder.id);
    const hits = !query || match(folder.name) ? inside : inside.filter((c) => match(c.title));
    if (!query || match(folder.name) || hits.length) nodes.push(...folderBlock(folder, hits, Boolean(query)));
  }
  if (!library.folders.length) nodes.push(el('p', { className: 'hint', textContent: 'Buat folder untuk mengelompokkan chat.' }));
  const loose = library.chats.filter((c) => !c.folderId && match(c.title));
  nodes.push(el('div', { className: 'group' }, 'Recents'), ...loose.map(chatRow));
  if (!loose.length) nodes.push(el('p', { className: 'hint', textContent: query ? 'Tidak ada yang cocok.' : 'Chat tanpa folder muncul di sini.' }));
  $('library').replaceChildren(...nodes);
}
$('search').oninput = drawLibrary;

const editFolder = async (folder) => {
  const nameInput = el('input', { value: folder?.name || '', required: true, maxLength: 120 });
  const instructions = el('textarea', { value: folder?.instructions || '', maxLength: 20000,
    placeholder: 'Contoh: Jawab singkat, pakai tabel untuk perbandingan.' });
  const done = await dialog(heading(folder ? 'Edit folder' : 'Folder baru'),
    el('label', {}, 'Nama', nameInput),
    el('label', {}, 'Instructions untuk semua chat di folder ini', instructions), actions('Save'));
  if (!done) return;
  const body = { name: nameInput.value, instructions: instructions.value };
  if (folder) await call('PATCH', `/api/folders/${folder.id}`, body);
  else {
    openFolders.add((await call('POST', '/api/folders', body)).id);
    localStorage.setItem(OPEN, JSON.stringify([...openFolders]));
  }
  await loadLibrary();
  drawHeader();
};
const folderMenu = attempt(async (folder) => {
  const choice = await menu(folder.name, [['edit', 'Edit nama dan instructions'], ['delete', 'Delete folder', true]]);
  if (choice === 'edit') await editFolder(folder);
  if (choice === 'delete' && await confirmDelete(`Delete folder "${folder.name}"?`, 'Chat di dalamnya tidak ikut deleted, tapi pindah ke Recents.')) {
    await call('DELETE', `/api/folders/${folder.id}`);
    if (chat.folderId === folder.id) chat.folderId = null;
    await loadLibrary();
    drawHeader();
  }
});
const chatMenu = attempt(async (item) => {
  const choice = await menu(item.title, [['rename', 'Rename'], ['move', 'Pindah ke folder'], ['delete', 'Delete chat', true]]);
  let change = null;
  if (choice === 'rename') {
    const input = el('input', { value: item.title, required: true, maxLength: 120 });
    if (await dialog(heading('Rename chat'), el('label', {}, 'Judul', input), actions('Save'))) change = { title: input.value };
  }
  if (choice === 'move') {
    const select = el('select', {}, el('option', { value: '', textContent: 'Tanpa folder' }),
      ...library.folders.map((f) => el('option', { value: f.id, textContent: f.name })));
    select.value = item.folderId || '';
    if (await dialog(heading('Pindah ke folder'), el('label', {}, 'Folder', select), actions('Pindah'))) change = { folderId: select.value || null };
  }
  if (change) {
    await call('PATCH', `/api/chats/${item.id}`, change);
    if (item.id === chat.id) Object.assign(chat, change);
  }
  if (choice === 'delete' && await confirmDelete(`Delete "${item.title}"?`, 'Chat ini hilang permanen.')) {
    await call('DELETE', `/api/chats/${item.id}`);
    if (item.id === chat.id) newChat();
  }
  await loadLibrary();
  drawHeader();
});
$('chat-menu').onclick = () => { const item = library.chats.find((c) => c.id === chat.id); if (item) chatMenu(item); };
$('model').onclick = attempt(async () => {
  const { current, models } = await call('GET', '/api/models');
  const id = await menu('Pilih model', models.map((m) => [m.id, `${m.id === current ? '✓ ' : ''}${m.id}${m.images ? '' : ' (tanpa gambar)'}`]));
  if (!id || id === current) return;
  await call('POST', '/api/model', { id });
  await checkStatus();
});
async function changePassword() {
  const field = (autocomplete) => el('input', { type: 'password', autocomplete, required: true, maxLength: 200 });
  const current = field('current-password');
  const next = field('new-password');
  const again = field('new-password');
  const error = el('p', { className: 'error', role: 'alert' });
  // The dialog opens again with the reason until it works or is cancelled.
  while (await dialog(heading('Ganti password'),
    el('label', {}, 'Password lama', current), el('label', {}, 'Password baru (minimal 12 karakter)', next),
    el('label', {}, 'Ulangi password baru', again), error, actions('Simpan'))) {
    try {
      if (next.value !== again.value) throw new Error('Password baru tidak sama.');
      const { token } = await call('POST', '/api/password', { current: current.value, password: next.value });
      localStorage.setItem(TOKEN, token);
      await dialog(heading('Password sudah diganti'),
        el('p', { textContent: 'Device lain sudah logout. Login lagi di sana dengan password baru.' }),
        el('div', { className: 'act' }, el('button', { value: 'ok', textContent: 'OK', className: 'primary' })));
      return;
    } catch (err) {
      if (!localStorage.getItem(TOKEN)) return;
      error.textContent = err.message;
    }
  }
}
$('account').onclick = attempt(async () => {
  const choice = await menu('Account', [['password', 'Ganti password'], ['one', 'Logout di device ini'], ['all', 'Logout semua device', true]]);
  if (!choice) return;
  if (choice === 'password') return changePassword();
  await call('POST', '/api/logout', { all: choice === 'all' });
  localStorage.removeItem(TOKEN);
  showLogin();
});
const drawer = (open) => document.body.classList.toggle('drawer', open);
$('open-menu').onclick = () => drawer(true);
$('scrim').onclick = () => drawer(false);
addEventListener('keydown', (e) => { if (e.key === 'Escape' && !$('dialog').open) drawer(false); });

// ---------- messages ----------
function splitThink(message) {
  // Some model builds write their reasoning inside the answer as <think>...</think>.
  let { text, think } = message;
  const end = text.indexOf('</think>');
  if (end >= 0) { think += text.slice(0, end).replace('<think>', ''); text = text.slice(end + 8); }
  else if (text.trimStart().startsWith('<think>')) { think += text.replace('<think>', ''); text = ''; }
  return { text: text.trim(), think: think.trim() };
}
function markdown(text) {
  const body = el('div', { className: 'body' });
  body.innerHTML = DOMPurify.sanitize(marked.parse(text, { breaks: true }), { FORBID_TAGS: ['style', 'form', 'input', 'img'], FORBID_ATTR: ['style'] });
  body.querySelectorAll('a').forEach((a) => { a.target = '_blank'; a.rel = 'noopener noreferrer'; });
  body.querySelectorAll('pre').forEach((pre) => {
    const code = pre.textContent;
    const box = el('div', { className: 'code' });
    pre.replaceWith(box);
    box.append(el('button', { type: 'button', textContent: 'Copy', ariaLabel: 'Copy kode', onclick: (e) => copy(code, e.target) }), pre);
  });
  return body;
}
async function copy(text, button) {
  await navigator.clipboard.writeText(text);
  button.textContent = 'Copied';
  setTimeout(() => { button.textContent = 'Copy'; }, 2000);
}

// Saves one answer as a file on this device.
async function download(text) {
  const kind = await menu('Download jawaban', [['docx', 'Word (.docx)'], ['md', 'Markdown (.md)']]);
  if (!kind) return;
  const body = el('div');
  body.innerHTML = DOMPurify.sanitize(marked.parse(text, { breaks: true }), { FORBID_TAGS: ['style', 'form', 'input', 'img'], FORBID_ATTR: ['style'] });
  const blob = kind === 'docx' ? docx(body) : new Blob([text], { type: 'text/markdown' });
  const fileName = chat.title.replace(/\.(pdf|docx|txt|md|csv|json|log|jpe?g|png)$/i, '').replace(/[\\/:*?"<>|\x00-\x1f]+/g, ' ').trim() || 'jawaban';
  const link = el('a', { href: URL.createObjectURL(blob), download: `${fileName}.${kind}` });
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}
const fileChip = (label, onRemove, thumb) => el('span', { className: 'chip' },
  thumb ? el('img', { src: thumb, alt: '' }) : icon('file'), el('span', { textContent: label }),
  onRemove && el('button', { type: 'button', ariaLabel: `Remove ${label}`, onclick: onRemove }, icon('x')));

function answerParts(message, live) {
  const { text, think } = splitThink(message);
  const parts = [];
  if (think) {
    parts.push(el('details', { className: 'think', open: Boolean(live?.thinkOpen), ontoggle: (e) => { if (live) live.thinkOpen = e.target.open; } },
      el('summary', { textContent: live && !text ? 'VION sedang berpikir...' : 'Proses berpikir' }), el('div', { textContent: think })));
  }
  if (text) parts.push(markdown(text));
  if (live && !text) parts.push(el('span', { className: 'wait', role: 'img', ariaLabel: 'VION sedang menjawab' }));
  if (message.error) parts.push(el('p', { className: 'error', textContent: message.error }));
  if (!live && !text && !message.error) parts.push(el('p', { className: 'hint', textContent: 'Jawaban dihentikan.' }));
  return parts;
}
function messageNode(message, last) {
  const tools = el('div', { className: 'tools' });
  const tool = (label, onclick) => tools.append(el('button', { type: 'button', textContent: label, onclick }));
  const { text } = splitThink({ text: message.content, think: '' });
  if (text) tool('Copy', (e) => copy(text, e.target));
  if (text && message.role === 'assistant') tool('Download', attempt(() => download(text)));
  if (message.role === 'user') {
    if (!chat.running) tool('Edit', () => {
      editing = message.id;
      $('input').value = message.content;
      drawFiles();
      grow();
      $('input').focus();
    });
    return el('article', { className: 'msg user' }, el('div', {}, ...message.files.map((f) => fileChip(f.name, null, f.thumb))),
      message.content ? el('div', { className: 'body', textContent: message.content }) : null, tools);
  }
  if (last && !chat.running) tool('Retry', () => send({ from: message.id }));
  return el('article', { className: 'msg assistant' }, ...answerParts({ text: message.content, think: message.think, error: message.error }), tools);
}
// Starting points for daily use. The first two also open the file picker.
const STARTERS = [
  ['Review dokumen', 'Tolong review dokumen ini. Sebutkan poin utama, yang kurang jelas, dan saran perbaikan.', true],
  ['Assess gambar', 'Tolong assess gambar ini. Jelaskan apa yang terlihat, masalahnya, dan saran kamu.', true],
  ['Rapikan tulisan', 'Tolong rapikan tulisan ini supaya jelas dan singkat:\n\n', false],
];
const starters = () => el('div', { className: 'starters' }, ...STARTERS.map(([textContent, prompt, pick]) => el('button', {
  type: 'button', textContent, onclick: () => {
    $('input').value = prompt;
    grow();
    if (pick) $('picker').click(); else $('input').focus();
  },
})));
function drawHeader() {
  const folder = library.folders.find((f) => f.id === chat.folderId);
  $('crumb').textContent = folder?.name || '';
  $('title').textContent = chat.title;
  $('chat-menu').hidden = !chat.id;
}
function draw() {
  drawHeader();
  const nodes = chat.messages.map((m, i) => messageNode(m, i === chat.messages.length - 1));
  const cut = chat.messages.findIndex((m) => m.id === chat.remembersFrom);
  if (cut > 0) {
    nodes.splice(cut, 0, el('p', { className: 'cut', role: 'note',
      textContent: 'Chat sudah panjang: pesan di atas garis ini tidak dibaca lagi oleh model. Ulangi poin penting, atau mulai chat baru.' }));
  }
  if (answer) nodes.push(el('article', { id: 'live', className: 'msg assistant' }, ...answerParts(answer, answer)));
  if (!nodes.length) {
    const folder = library.folders.find((f) => f.id === chat.folderId);
    nodes.push(el('div', { className: 'empty' },
      el('h3', { textContent: folder ? `Chat baru di ${folder.name}` : 'Mau bahas apa hari ini?' }),
      el('p', { textContent: 'Model AI di laptop rumah yang menjawab. Tombol + untuk upload gambar, PDF, Word atau teks.' }),
      starters()));
  }
  $('messages').replaceChildren(...nodes);
  drawButtons();
}
let frame = 0;
function drawLive() {
  frame ||= requestAnimationFrame(() => {
    frame = 0;
    const node = $('live');
    if (!answer || !node) return;
    const box = $('scroll');
    const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 80;
    node.replaceChildren(...answerParts(answer, answer));
    if (atEnd) toEnd();
  });
}
const toEnd = () => { $('scroll').scrollTop = $('scroll').scrollHeight; };

function newChat(folderId = null) {
  view++;
  streaming?.abort();
  chat = blank(folderId);
  answer = null;
  resetComposer();
  $('notice').textContent = '';
  draw();
  drawLibrary();
  drawer(false);
  if (matchMedia('(min-width: 801px)').matches) $('input').focus();
}
$('new-chat').onclick = () => newChat();

const openChat = attempt(async (id) => {
  const mine = ++view;
  streaming?.abort();
  const loaded = await call('GET', `/api/chats/${id}`);
  if (mine !== view) return;
  if (id !== chat.id) resetComposer();
  chat = loaded;
  answer = chat.running ? { text: '', think: '' } : null;
  draw();
  drawLibrary();
  drawer(false);
  toEnd();
  if (chat.running) follow(mine);
});

// Shows the answer live. If the phone loses signal, VION keeps writing and we reconnect.
async function follow(mine) {
  const id = chat.id;
  streaming = new AbortController();
  try {
    const res = await request('GET', `/api/chats/${id}/stream`, undefined, streaming.signal);
    const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
    answer = { text: '', think: '', thinkOpen: answer?.thinkOpen };
    let buffer = '';
    for (let done = false; !done;) {
      const part = await reader.read();
      if (part.done) throw new Offline('Koneksi terputus.');
      const events = (buffer + part.value).split('\n\n');
      buffer = events.pop();
      for (const event of events) {
        if (!event.startsWith('data: ')) continue;
        const data = JSON.parse(event.slice(6));
        if (data.done) { done = true; break; }
        answer.text += data.text;
        answer.think += data.think;
      }
      if (mine !== view) return;
      drawLive();
    }
    const box = $('scroll');
    const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 80;
    const loaded = await call('GET', `/api/chats/${id}`);
    if (mine !== view) return;
    chat = loaded;
    answer = null;
    draw();
    if (atEnd) toEnd();
    await loadLibrary();
  } catch (err) {
    if (mine !== view || err.name === 'AbortError') return;
    $('notice').textContent = 'Koneksi terputus. Mencoba lagi, VION tetap lanjut menjawab.';
    setTimeout(() => { if (mine === view) openChat(id); }, 3000);
  }
}

// ---------- composer ----------
function grow() {
  $('input').style.height = 'auto';
  $('input').style.height = `${Math.min($('input').scrollHeight, 200)}px`;
  drawButtons();
}
function drawButtons() {
  $('send').disabled = !chat.running && (reading > 0 || (!$('input').value.trim() && !files.length && !editing));
  $('send').ariaLabel = chat.running ? 'Stop' : 'Kirim';
  $('send').replaceChildren(icon(chat.running ? 'stop' : 'send'));
}
function drawFiles() {
  const chips = files.map((f) => fileChip(f.name, () => { files = files.filter((x) => x !== f); drawFiles(); }, f.thumb));
  if (reading) chips.unshift(fileChip('Membaca file...'));
  if (editing) chips.unshift(fileChip('Edit pesan', () => { resetComposer(); }));
  $('files').replaceChildren(...chips);
  drawButtons();
}
function resetComposer() { files = []; editing = null; $('input').value = ''; drawFiles(); grow(); }

const send = attempt(async (body) => {
  const mine = view;
  if (!chat.id) {
    const title = (body.content || body.files?.[0]?.name || 'New chat').replace(/\s+/g, ' ').slice(0, 60);
    const { id } = await call('POST', '/api/chats', { title, folderId: chat.folderId });
    if (mine !== view) return;
    chat.id = id;
    chat.title = title;
  }
  await call('POST', `/api/chats/${chat.id}/send`, { ...body, think: thinking() });
  if (mine !== view) return;
  if (body.content !== undefined) resetComposer();
  await openChat(chat.id);
  await loadLibrary();
});
let sending = false;
$('composer').onsubmit = async (event) => {
  event.preventDefault();
  if (chat.running) { await attempt(() => call('POST', `/api/chats/${chat.id}/stop`, {}))(); return; }
  if ($('send').disabled || sending) return;
  sending = true;
  await send({ content: $('input').value.trim(), files, ...(editing && { from: editing }) });
  sending = false;
};
const thinking = () => $('think').ariaPressed === 'true';
$('think').ariaPressed = String(localStorage.getItem(THINK) === 'true');
$('think').onclick = () => { $('think').ariaPressed = String(!thinking()); localStorage.setItem(THINK, thinking()); };
$('input').oninput = grow;
$('input').onkeydown = (event) => {
  // Enter sends on a keyboard; on a phone it makes a new line.
  if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && matchMedia('(pointer: fine)').matches) {
    event.preventDefault();
    if (!chat.running) $('composer').requestSubmit();
  }
};

// ---------- files: read on this device; only the text or a smaller image is sent ----------
const SCAN_PAGES = 10;
function shrink(source, width, height, longest, quality) {
  const scale = Math.min(1, longest / Math.max(width, height));
  const canvas = el('canvas', { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) });
  const context = canvas.getContext('2d');
  context.fillStyle = '#fff'; // transparent screenshots would turn black in JPEG
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.drawImage(source, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/jpeg', quality);
}
// A scanned PDF has no text inside, so its pages are sent as pictures.
async function scanPages(file, pdf) {
  const pages = [];
  let thumb = '';
  for (let n = 1; n <= Math.min(pdf.numPages, SCAN_PAGES); n++) {
    const page = await pdf.getPage(n);
    const size = page.getViewport({ scale: 1 });
    const viewport = page.getViewport({ scale: 1600 / Math.max(size.width, size.height) });
    const canvas = el('canvas', { width: Math.round(viewport.width), height: Math.round(viewport.height) });
    await page.render({ canvas, viewport }).promise;
    pages.push(shrink(canvas, canvas.width, canvas.height, 1600, 0.8));
    thumb ||= shrink(canvas, canvas.width, canvas.height, 320, 0.75);
    canvas.width = canvas.height = 0; // frees the memory on a phone right away
  }
  const count = pdf.numPages > SCAN_PAGES ? `halaman 1-${SCAN_PAGES} dari ${pdf.numPages}` : `${pdf.numPages} halaman`;
  if (pdf.numPages > SCAN_PAGES) $('notice').textContent = `PDF scan dibatasi ${SCAN_PAGES} halaman. Sisanya kirim sebagai file terpisah.`;
  return { name: `${file.name.slice(0, 80)} (scan, ${count})`, pages, thumb };
}
async function readPdf(file) {
  const pdfjs = await import('./vendor/pdf.min.mjs');
  pdfjs.GlobalWorkerOptions.workerSrc = new URL('./vendor/pdf.worker.min.mjs', import.meta.url).href;
  const task = pdfjs.getDocument({ data: await file.arrayBuffer(), wasmUrl: new URL('./vendor/wasm/', import.meta.url).href });
  try {
    const pdf = await task.promise;
    const pages = [];
    for (let n = 1; n <= pdf.numPages; n++) {
      const { items } = await (await pdf.getPage(n)).getTextContent();
      pages.push(`[Page ${n}]\n${items.map((i) => i.str + (i.hasEOL ? '\n' : '')).join('')}`);
    }
    // Scans can carry a few stray characters, so a handful per page does not count as text.
    const found = pages.join('').replace(/\[Page \d+\]|\s/g, '').length;
    if (found < 20 * pdf.numPages) return await scanPages(file, pdf);
    return { name: file.name.slice(0, 120), text: pages.join('\n\n') };
  } finally { await task.destroy(); }
}
async function readDocx(file) {
  if (!window.mammoth) {
    await new Promise((resolve, reject) => document.head.append(el('script', { src: 'vendor/mammoth.browser.min.js', onload: resolve, onerror: reject })));
  }
  return (await window.mammoth.extractRawText({ arrayBuffer: await file.arrayBuffer() })).value;
}
async function readImage(file) {
  const bitmap = await createImageBitmap(file);
  const scaled = (longest, quality) => shrink(bitmap, bitmap.width, bitmap.height, longest, quality);
  return { name: file.name.slice(0, 120), image: scaled(1600, 0.85), thumb: scaled(320, 0.75) };
}
async function readFile(file) {
  const kind = file.name.split('.').pop().toLowerCase();
  if (file.size > 30e6) throw new Error(`${file.name} terlalu besar (maksimal 30 MB).`);
  if (file.type.startsWith('image/') || kind === 'heic') {
    try { return await readImage(file); } catch { throw new Error(`${file.name}: gambar tidak bisa dibaca. Coba format JPG atau PNG.`); }
  }
  if (kind === 'doc') throw new Error(`${file.name}: simpan dulu sebagai .docx.`);
  if (!['pdf', 'docx', 'txt', 'md', 'csv', 'json', 'log'].includes(kind)) throw new Error(`${file.name}: format belum didukung.`);
  let text;
  try {
    if (kind === 'pdf') return await readPdf(file);
    text = kind === 'docx' ? await readDocx(file) : await file.text();
  } catch (err) { console.error(err); throw new Error(`${file.name} tidak bisa dibaca.`); }
  if (!text.trim()) throw new Error(`${file.name} tidak berisi teks.`);
  return { name: file.name.slice(0, 120), text };
}
async function addFiles(list) {
  $('notice').textContent = '';
  const mine = view;
  for (const file of list) {
    reading++;
    drawFiles();
    try {
      const result = await readFile(file);
      if (mine === view) files.push(result);
    } catch (err) { $('notice').textContent = err.message; }
    reading--;
    drawFiles();
  }
}
$('attach').onclick = () => $('picker').click();
$('picker').onchange = async () => { const list = [...$('picker').files]; $('picker').value = ''; await addFiles(list); };
$('input').onpaste = (e) => { if (e.clipboardData.files.length) { e.preventDefault(); addFiles([...e.clipboardData.files]); } };
$('chat').ondragover = (e) => e.preventDefault();
$('chat').ondrop = (e) => { e.preventDefault(); addFiles([...e.dataTransfer.files]); };

// ---------- start ----------
async function checkStatus() {
  if ($('app').hidden || document.hidden) return;
  try {
    const { online, model } = await call('GET', '/api/status');
    $('model').textContent = model;
    setStatus(online ? 'ok' : 'bad', online ? 'Laptop online' : 'LM Studio belum jalan');
  } catch (err) { if (err instanceof Offline) setStatus('bad', 'Laptop offline'); }
}
setInterval(checkStatus, 30000);
document.addEventListener('visibilitychange', checkStatus);

async function start() {
  await loadLibrary();
  $('login').hidden = true;
  $('app').hidden = false;
  newChat();
  checkStatus();
}
if (!local && 'serviceWorker' in navigator) navigator.serviceWorker.register('sw.js');
if (localStorage.getItem(TOKEN)) {
  start().catch((err) => {
    if (!localStorage.getItem(TOKEN)) return; // the login page is already showing
    $('app').hidden = false;
    draw();
    setStatus('bad', 'Laptop offline');
    $('notice').textContent = err.message;
    const retry = setInterval(() => start().then(() => clearInterval(retry), () => {}), 10000);
  });
} else showLogin();
