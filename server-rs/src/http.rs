// Requests: CORS, the API routes, and the UI files for the laptop itself.
use crate::{App, db, model, skills::{self, Choice}};
use axum::{body::Body, extract::{Request, State}, http::{HeaderMap, HeaderValue, Method, StatusCode, header}, response::{IntoResponse, Response}};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

pub struct Fail(pub u16, pub String);
pub type Result<T> = std::result::Result<T, Fail>;

pub fn fail<T>(status: u16, message: &str) -> Result<T> {
    Err(Fail(status, message.to_string()))
}
impl From<rusqlite::Error> for Fail {
    fn from(err: rusqlite::Error) -> Self {
        eprintln!("{} {err}", chrono::Utc::now().to_rfc3339());
        Fail(500, "Ada error di server.".into())
    }
}

fn reply(status: u16, body: &Value) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "application/json"),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), headers, body.to_string()).into_response()
}

// ---------- login ----------
const SESSION_MS: i64 = 90 * 24 * 3600 * 1000;
const WINDOW_MS: i64 = 15 * 60 * 1000;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).filter_map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()).collect()
}
fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("no random numbers");
    bytes
}
pub fn uuid() -> String {
    let mut b = random::<16>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

// The same scrypt settings as the Node version (N=16384, r=8, p=1), so old passwords keep working.
fn scrypt_key(password: &str, salt: &[u8]) -> Vec<u8> {
    let params = scrypt::Params::new(14, 8, 1, 32).expect("scrypt settings");
    let mut key = vec![0; 32];
    scrypt::scrypt(password.as_bytes(), salt, &params, &mut key).expect("scrypt");
    key
}
async fn derive(password: String, salt: Vec<u8>) -> Vec<u8> {
    tokio::task::spawn_blocking(move || scrypt_key(&password, &salt)).await.expect("scrypt task")
}

fn check_new_password(value: &Value) -> Result<&str> {
    match value.as_str() {
        Some(p) if (12..=200).contains(&p.encode_utf16().count()) => Ok(p),
        _ => fail(400, "Password minimal 12 karakter."),
    }
}

fn stored(salt: &[u8], key: &[u8]) -> String {
    format!("{}:{}", hex(salt), hex(key))
}

// First-time setup on the laptop: the owner's account.
async fn save_owner(app: &App, username: &Value, password: &Value) -> Result<()> {
    let username = name(username, "Username")?;
    let password = check_new_password(password)?.to_string();
    let salt = random::<16>().to_vec();
    let key = derive(password, salt.clone()).await;
    let db = app.db.lock().unwrap();
    db.execute("INSERT INTO users (id, username, password) VALUES (?, ?, ?)", params![db::OWNER, username, stored(&salt, &key)])?;
    db.execute("DELETE FROM sessions WHERE user_id = ?", [db::OWNER])?;
    Ok(())
}

// Changes one account's password and logs that account out everywhere.
async fn set_password(app: &App, user: i64, password: &Value) -> Result<()> {
    let password = check_new_password(password)?.to_string();
    let salt = random::<16>().to_vec();
    let key = derive(password, salt.clone()).await;
    let db = app.db.lock().unwrap();
    db.execute("UPDATE users SET password = ? WHERE id = ?", params![stored(&salt, &key), user])?;
    db.execute("DELETE FROM sessions WHERE user_id = ?", [user])?;
    Ok(())
}

// `vion-chat add-user <name>` on the laptop: a new account, or a new password for an existing one.
pub fn add_user(db: &Connection, username: &str, password: &str) -> std::result::Result<String, String> {
    let message = |f: Fail| f.1;
    let username = name(&Value::from(username), "Username").map_err(message)?;
    let password = Value::from(password);
    let password = check_new_password(&password).map_err(message)?;
    let salt = random::<16>();
    let row = stored(&salt, &scrypt_key(password, &salt));
    let failed = |e: rusqlite::Error| e.to_string();
    if !db::has_password(db) {
        return Err("Buat dulu login pemilik di http://localhost:8787.".into());
    }
    let existing: Option<i64> = db.query_row("SELECT id FROM users WHERE username = ?", [&username], |r| r.get(0)).optional().map_err(failed)?;
    match existing {
        Some(id) => {
            db.execute("UPDATE users SET password = ? WHERE id = ?", params![row, id]).map_err(failed)?;
            db.execute("DELETE FROM sessions WHERE user_id = ?", [id]).map_err(failed)?;
            Ok(format!("Password account {username} diganti."))
        }
        None => {
            db.execute("INSERT INTO users (username, password) VALUES (?, ?)", params![username, row]).map_err(failed)?;
            Ok(format!("Account {username} dibuat."))
        }
    }
}

// `row` is the stored "salt:key". Without one, the same work is done, so a wrong name is not faster.
async fn check_password(row: Option<String>, password: &Value) -> bool {
    let Some(password) = password.as_str().filter(|p| p.encode_utf16().count() <= 200) else { return false };
    let known = row.is_some();
    let row = row.unwrap_or_default();
    let (salt, key) = row.split_once(':').unwrap_or_default();
    let (salt, key) = (unhex(salt), unhex(key));
    let found = derive(password.to_string(), salt).await;
    known && found.len() == key.len() && found.iter().zip(&key).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
}

fn new_session(db: &Connection, user: i64) -> Result<String> {
    use std::fmt::Write;
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut token = String::new();
    for byte in random::<43>() {
        let _ = token.write_char(ALPHABET[(byte & 63) as usize] as char);
    }
    db.execute("DELETE FROM sessions WHERE last_used < ?", [db::now() - SESSION_MS])?;
    db.execute("INSERT INTO sessions (hash, last_used, user_id) VALUES (?, ?, ?)", params![hex(&Sha256::digest(&token)), db::now(), user])?;
    Ok(token)
}

fn require_session(app: &App, headers: &HeaderMap) -> Result<(String, i64)> {
    let token = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let db = app.db.lock().unwrap();
    if let Some(token) = token {
        let hash = hex(&Sha256::digest(token));
        // The join also ends the sessions of an account that no longer exists.
        let used: Option<(i64, i64)> = db.query_row("SELECT sessions.last_used, users.id FROM sessions JOIN users ON users.id = sessions.user_id WHERE hash = ?",
            [&hash], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((used, user)) = used.filter(|u| u.0 >= db::now() - SESSION_MS) {
            if db::now() - used > 3_600_000 {
                db.execute("UPDATE sessions SET last_used = ? WHERE hash = ?", params![db::now(), hash])?;
            }
            return Ok((hash, user));
        }
    }
    fail(401, "Silakan login dulu.")
}

// Runs a password check as one counted attempt, before the slow hashing, so parallel guesses are limited too.
// Failed logins: 5 per address, 100 in total, per 15 minutes.
async fn limited(app: &App, ip: &str, check: impl Future<Output = bool>) -> Result<bool> {
    let id = u64::from_le_bytes(random());
    {
        let mut failures = app.failures.lock().unwrap();
        failures.retain(|f| f.2 > db::now() - WINDOW_MS);
        if failures.iter().filter(|f| f.1 == ip).count() >= 5 || failures.len() >= 100 {
            return fail(429, "Terlalu banyak percobaan. Coba lagi 15 menit lagi.");
        }
        failures.push((id, ip.to_string(), db::now()));
    }
    let ok = check.await;
    if ok {
        app.failures.lock().unwrap().retain(|f| f.0 != id);
    }
    Ok(ok)
}

// ---------- input checks ----------
pub fn text(value: &Value, max: usize, label: &str) -> Result<String> {
    match value.as_str() {
        Some(t) if t.encode_utf16().count() <= max => Ok(t.trim().to_string()),
        _ => fail(400, &format!("{label} tidak valid.")),
    }
}
pub fn name(value: &Value, label: &str) -> Result<String> {
    let result = text(value, 120, label)?;
    if result.is_empty() {
        return fail(400, &format!("{label} tidak boleh kosong."));
    }
    Ok(result)
}
// Chats and folders of another account are "not found".
fn folder_id(db: &Connection, user: i64, value: &Value) -> Result<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    let id = value.as_str().unwrap_or_default();
    let found = db.query_row("SELECT 1 FROM folders WHERE id = ? AND user_id = ?", params![id, user], |_| Ok(())).optional()?;
    if found.is_none() {
        return fail(404, "Folder tidak ditemukan.");
    }
    Ok(Some(id.to_string()))
}
struct Chat {
    title: String,
    folder: Option<String>,
}
fn get_chat(db: &Connection, user: i64, id: &str) -> Result<Chat> {
    let chat = db.query_row("SELECT title, folder_id FROM chats WHERE id = ? AND user_id = ?", params![id, user], |r| Ok(Chat { title: r.get(0)?, folder: r.get(1)? })).optional()?;
    chat.ok_or_else(|| Fail(404, "Chat tidak ditemukan.".into()))
}
fn jpeg(value: &Value, max: usize) -> Result<String> {
    let valid = value.as_str().filter(|v| v.len() <= max).filter(|v| {
        v.strip_prefix("data:image/jpeg;base64,").is_some_and(|data| {
            let body = data.trim_end_matches('=');
            !body.is_empty() && body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
        })
    });
    match valid {
        Some(v) => Ok(v.to_string()),
        None => fail(400, "Gambar tidak valid."),
    }
}
const SCAN_PAGES: usize = 10;
fn read_files(value: &Value) -> Result<Vec<Value>> {
    let list = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(list) if list.len() <= 10 => list,
        _ => return fail(400, "Maksimal 10 file per pesan."),
    };
    list.iter().map(|f| {
        let label = name(&f["name"], "Nama file")?.replace(['"', '<', '>', '\r', '\n'], "_");
        if let Some(pages) = f.get("pages") {
            let pages = pages.as_array().filter(|p| !p.is_empty() && p.len() <= SCAN_PAGES)
                .ok_or_else(|| Fail(400, format!("Maksimal {SCAN_PAGES} halaman scan per file.")))?;
            let pages = pages.iter().map(|p| jpeg(p, 2_000_000)).collect::<Result<Vec<_>>>()?;
            return Ok(json!({ "name": label, "pages": pages, "thumb": jpeg(&f["thumb"], 100_000)? }));
        }
        if f.get("image").is_none() {
            return Ok(json!({ "name": label, "text": text(&f["text"], 1_000_000, "Isi dokumen")? }));
        }
        Ok(json!({ "name": label, "image": jpeg(&f["image"], 2_000_000)?, "thumb": jpeg(&f["thumb"], 100_000)? }))
    }).collect()
}

const FOLDER_TEXT: usize = 100_000; // about half of the model's context
// Reference documents of a folder: text only, sent along with every chat in it.
fn folder_files(value: &Value) -> Result<String> {
    let files = read_files(value)?;
    let mut total = 0;
    for file in &files {
        match file["text"].as_str() {
            Some(t) => total += t.encode_utf16().count(),
            None => return fail(400, "File folder harus berisi teks (PDF teks, Word, atau teks)."),
        }
    }
    if total > FOLDER_TEXT {
        return fail(413, "File di folder ini terlalu panjang. Kurangi file-nya.");
    }
    Ok(Value::Array(files).to_string())
}

// The prompt library: what the buttons on an empty chat put in the message box.
fn default_prompts() -> Value {
    let prompt = |title: &str, text: &str, pick: bool| json!({ "title": title, "text": text, "pick": pick });
    json!([
        prompt("Review BRD", "Tolong review BRD ini sebagai Product Manager senior. Cek: tujuan bisnis, scope, stakeholder, requirement yang ambigu atau belum terukur, risiko, dan asumsi. Akhiri dengan daftar pertanyaan dan saran perbaikan.", true),
        prompt("Review PRD", "Tolong review PRD ini sebagai Product Manager senior. Cek: problem statement, target user, success metrics, user story dan acceptance criteria, edge case, serta dependency. Beri saran perbaikan sesuai prioritas.", true),
        prompt("Review CV", "Tolong review CV ini untuk posisi Project atau Product Manager. Sebutkan kekuatan, yang lemah, achievement yang perlu angka, dan contoh kalimat yang lebih kuat.", true),
        prompt("Review dokumen", "Tolong review dokumen ini. Sebutkan poin utama, yang kurang jelas, dan saran perbaikan.", true),
        prompt("Assess gambar", "Tolong assess gambar ini. Jelaskan apa yang terlihat, masalahnya, dan saran kamu.", true),
        prompt("Rapikan tulisan", "Tolong rapikan tulisan ini supaya jelas dan singkat:\n\n", false),
    ])
}
// The owner keeps the key used before there were accounts.
fn prompts_key(user: i64) -> String {
    if user == db::OWNER { "prompts".into() } else { format!("prompts:{user}") }
}
fn prompts(db: &Connection, user: i64) -> Value {
    db::setting(db, &prompts_key(user)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_else(default_prompts)
}
fn read_prompts(value: &Value) -> Result<Value> {
    let Some(list) = value.as_array().filter(|l| l.len() <= 30) else { return fail(400, "Maksimal 30 prompt.") };
    let list = list.iter().map(|p| {
        let content = text(&p["text"], 4000, "Isi prompt")?;
        if content.is_empty() {
            return fail(400, "Isi prompt tidak boleh kosong.");
        }
        // Keep a trailing blank line: the user types after it.
        let content = p["text"].as_str().unwrap_or(&content);
        Ok(json!({ "title": name(&p["title"], "Judul prompt")?, "text": content, "pick": p["pick"] == true }))
    }).collect::<Result<Vec<_>>>()?;
    Ok(Value::Array(list))
}

// ---------- routes ----------
fn client_ip(headers: &HeaderMap) -> String {
    // Tailscale appends the real visitor address, so only the last entry is trusted.
    let forwarded: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).collect();
    let last = forwarded.join(",").rsplit(',').next().unwrap_or_default().trim().to_string();
    if last.is_empty() { "127.0.0.1".into() } else { last }
}
// First-time setup is only possible from a browser on the laptop itself.
fn is_local(app: &App, headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let port = app.config.port;
    !headers.contains_key("x-forwarded-for") && (host == format!("localhost:{port}") || host == format!("127.0.0.1:{port}"))
}

fn library(db: &Connection, user: i64) -> Result<Value> {
    let folders = db.prepare("SELECT id, name, instructions, json_array_length(files) FROM folders WHERE user_id = ? ORDER BY name COLLATE NOCASE")?
        .query_map([user], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "instructions": r.get::<_, String>(2)?, "fileCount": r.get::<_, i64>(3)? })))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let chats = db.prepare("SELECT id, folder_id, title, updated FROM chats WHERE user_id = ? ORDER BY updated DESC")?
        .query_map([user], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "folderId": r.get::<_, Option<String>>(1)?, "title": r.get::<_, String>(2)?, "updated": r.get::<_, i64>(3)? })))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({ "folders": folders, "chats": chats, "prompts": prompts(db, user), "skills": skills::list(db, user)?.iter().map(skills::Skill::to_json).collect::<Vec<_>>() }))
}

fn show_chat(app: &App, db: &Connection, user: i64, id: &str) -> Result<Value> {
    let chat = get_chat(db, user, id)?;
    let messages = db.prepare("SELECT id, role, content, think, files, error, skill, answer_tokens, total_ms, write_ms FROM messages WHERE chat_id = ? ORDER BY id")?
        .query_map([id], |r| {
            let files: Vec<Value> = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
            let files: Vec<Value> = files.iter().map(|f| {
                let mut out = Map::new();
                for key in ["name", "thumb"] {
                    if let Some(v) = f.get(key) {
                        out.insert(key.into(), v.clone());
                    }
                }
                Value::Object(out)
            }).collect();
            Ok(json!({ "id": r.get::<_, i64>(0)?, "role": r.get::<_, String>(1)?, "content": r.get::<_, String>(2)?,
                "think": r.get::<_, String>(3)?, "files": files, "error": r.get::<_, String>(5)?,
                "skill": serde_json::from_str::<Value>(&r.get::<_, String>(6)?).unwrap_or_default(),
                "tokens": r.get::<_, i64>(7)?, "totalMs": r.get::<_, i64>(8)?, "writeMs": r.get::<_, i64>(9)? }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let current = model::current(app, db);
    // Counts the skill of the last answer, if it still exists.
    let skill = messages.last().and_then(|m| m["skill"]["id"].as_str()).and_then(|s| skills::get(db, user, s).ok());
    let history = model::history(db, id, model::answer_limit(app, false, &current), &current, skill.as_ref())?;
    let from = history.from;
    // What LM Studio counted for each answer: the prompt plus the answer itself.
    let turns = db.prepare("SELECT prompt_tokens + answer_tokens FROM messages WHERE chat_id = ? AND prompt_tokens > 0 ORDER BY id")?
        .query_map([id], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let context = json!({ "limit": current.context, "estimate": history.parts.total(), "parts": history.parts.to_json(), "turns": turns });
    let running = app.running.lock().unwrap().contains_key(id);
    Ok(json!({ "id": id, "title": chat.title, "folderId": chat.folder, "messages": messages, "running": running, "remembersFrom": from, "context": context }))
}

// Send a message. With `from`, that message and everything after it is replaced (Edit and Retry).
fn send(app: &Arc<App>, user: i64, id: &str, body: &Value) -> Result<Value> {
    let db = app.db.lock().unwrap();
    get_chat(&db, user, id)?;
    if app.running.lock().unwrap().contains_key(id) {
        return fail(409, "VION masih menjawab di chat ini.");
    }
    let mut files = read_files(&body["files"])?;
    let content = match body.get("content") {
        None => None,
        Some(v) => Some(text(v, 500_000, "Pesan")?),
    };
    let think = body["think"] == true;
    // Without `skill` the model picks one; null means none.
    let choice = match body.get("skill") {
        None => Choice::Auto,
        Some(Value::Null) => Choice::None,
        Some(v) => Choice::This(Box::new(skills::get(&db, user, v.as_str().unwrap_or_default())?)),
    };
    let current = model::current(app, &db);
    if !current.images && files.iter().any(|f| !model::pictures(f).is_empty()) {
        return fail(400, "Model yang dipilih tidak bisa membaca gambar. Ganti model dulu.");
    }
    let limit = model::answer_limit(app, think, &current);
    // Rolled back when dropped without a commit.
    let change = db.unchecked_transaction()?;
    if let Some(from) = body.get("from") {
        let from = from.as_i64().or_else(|| from.as_str()?.parse().ok()).unwrap_or(-1);
        let old: Option<(i64, String, String)> = db.query_row("SELECT id, role, files FROM messages WHERE id = ? AND chat_id = ?",
            params![from, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let Some((old_id, role, old_files)) = old else { return fail(404, "Pesan tidak ditemukan.") };
        if role == "user" {
            let mut kept: Vec<Value> = serde_json::from_str(&old_files).unwrap_or_default(); // an edit keeps its documents
            kept.append(&mut files);
            files = kept;
        }
        db.execute("DELETE FROM messages WHERE chat_id = ? AND id >= ?", params![id, old_id])?;
    }
    if let Some(content) = content {
        if content.is_empty() && files.is_empty() {
            return fail(400, "Pesan masih kosong.");
        }
        db.execute("INSERT INTO messages (chat_id, role, content, files) VALUES (?, 'user', ?, ?)",
            params![id, content, Value::Array(files).to_string()])?;
    }
    let last: Option<String> = db.query_row("SELECT role FROM messages WHERE chat_id = ? ORDER BY id DESC LIMIT 1", [id], |r| r.get(0)).optional()?;
    if last.as_deref() != Some("user") {
        return fail(400, "Tidak ada pesan untuk dijawab.");
    }
    let history = model::history(&db, id, limit, &current, None)?;
    if history.messages.is_empty() {
        return fail(413, "Pesan atau file terlalu panjang untuk model ini. Coba bagi menjadi beberapa bagian.");
    }
    db.execute("UPDATE chats SET updated = ? WHERE id = ?", params![db::now(), id])?;
    change.commit()?;
    let job = Arc::new(model::Job::default());
    app.running.lock().unwrap().insert(id.to_string(), job.clone());
    // Keeps going when the phone locks or loses signal.
    let ask = model::Ask { chat: id.to_string(), user, model: current, think, limit, choice };
    tokio::spawn(model::generate(app.clone(), job, ask));
    Ok(json!({}))
}

// First event is everything written so far, then the live pieces.
fn follow(app: &App, user: i64, id: &str) -> Result<Response> {
    get_chat(&app.db.lock().unwrap(), user, id)?;
    let (sender, mut receiver) = mpsc::unbounded_channel::<Value>();
    match app.running.lock().unwrap().get(id) {
        Some(job) => {
            let mut live = job.live.lock().unwrap();
            let _ = sender.send(json!({ "think": live.think, "text": live.text, "skill": live.skill }));
            live.listeners.push(sender);
        }
        None => {
            let _ = sender.send(json!({ "done": true }));
        }
    }
    let events = async_stream(async move |out: mpsc::Sender<String>| {
        loop {
            let (line, done) = match tokio::time::timeout(Duration::from_secs(15), receiver.recv()).await {
                Ok(Some(event)) => (format!("data: {event}\n\n"), event["done"] == true),
                Ok(None) => break,
                Err(_) => (": keep\n\n".to_string(), false),
            };
            if out.send(line).await.is_err() || done {
                break;
            }
        }
    });
    Ok(([(header::CONTENT_TYPE, "text/event-stream"), (header::CACHE_CONTROL, "no-store")], events).into_response())
}

// A response body fed by a task through a channel.
fn async_stream<F: Future<Output = ()> + Send + 'static>(feed: impl FnOnce(mpsc::Sender<String>) -> F) -> Body {
    let (sender, receiver) = mpsc::channel::<String>(16);
    tokio::spawn(feed(sender));
    Body::from_stream(futures_util::stream::unfold(receiver, async |mut receiver| {
        receiver.recv().await.map(|line| (Ok::<_, std::convert::Infallible>(line), receiver))
    }))
}

const READ_LIMIT: usize = 15_000_000;
async fn read_body(body: Body) -> Result<Value> {
    let Ok(bytes) = axum::body::to_bytes(body, READ_LIMIT).await else { return fail(413, "Ukuran pesan terlalu besar.") };
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.is_object() || v.is_array() => Ok(v),
        _ => fail(400, "Format tidak valid."),
    }
}

async fn api(app: &Arc<App>, request: Request) -> Result<Response> {
    let (head, body) = request.into_parts();
    let path: Vec<&str> = head.uri.path().split('/').skip(2).collect();
    let id = path.get(1).copied().unwrap_or_default();
    if path.len() > 1 && !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') || path.len() > 1 && id.is_empty() {
        return fail(404, "Tidak ditemukan.");
    }
    // The route as written in the table below, with the id replaced by ":id".
    let mut shape = path.clone();
    if shape.len() > 1 {
        shape[1] = ":id";
    }
    let route = format!("{} {}", head.method, shape.join("/"));
    let open = matches!(route.as_str(), "GET health" | "POST setup" | "POST login");
    const ROUTES: &[&str] = &["POST logout", "POST password", "GET status", "GET models", "POST model", "GET library", "POST prompts", "POST folders", "GET folders/:id",
        "POST skills", "GET skills/:id", "PATCH skills/:id", "DELETE skills/:id",
        "PATCH folders/:id", "DELETE folders/:id", "POST chats", "GET chats/:id", "PATCH chats/:id", "DELETE chats/:id",
        "POST chats/:id/send", "POST chats/:id/stop", "GET chats/:id/stream"];
    if !open && !ROUTES.contains(&route.as_str()) {
        return fail(404, "Tidak ditemukan.");
    }
    let (session, user) = if open { Default::default() } else { require_session(app, &head.headers)? };
    let body = if head.method == Method::GET { json!({}) } else { read_body(body).await? };
    let done = json!({});
    let result = match route.as_str() {
        "GET health" => {
            let setup = !db::has_password(&app.db.lock().unwrap()) && is_local(app, &head.headers);
            json!({ "ok": true, "setup": setup })
        }
        "POST setup" => {
            if db::has_password(&app.db.lock().unwrap()) || !is_local(app, &head.headers) {
                return fail(403, "Password hanya bisa dibuat dari laptop.");
            }
            save_owner(app, &body["username"], &body["password"]).await?;
            json!({ "token": new_session(&app.db.lock().unwrap(), db::OWNER)? })
        }
        "POST login" => {
            let username = body["username"].as_str().unwrap_or_default().trim().to_lowercase();
            let found: Option<(i64, String)> = {
                let db = app.db.lock().unwrap();
                let mut query = db.prepare("SELECT id, username, password FROM users")?;
                let users = query.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                users.into_iter().find(|u| u.1.to_lowercase() == username).map(|u| (u.0, u.2))
            };
            let check = check_password(found.as_ref().map(|f| f.1.clone()), &body["password"]);
            let ok = limited(app, &client_ip(&head.headers), check).await?;
            let Some((id, _)) = found.filter(|_| ok) else { return fail(401, "Username atau password salah.") };
            json!({ "token": new_session(&app.db.lock().unwrap(), id)? })
        }
        "POST logout" => {
            let db = app.db.lock().unwrap();
            if body["all"] == true {
                db.execute("DELETE FROM sessions WHERE user_id = ?", [user])?;
            } else {
                db.execute("DELETE FROM sessions WHERE hash = ?", [&session])?;
            }
            done
        }
        // Changing the password logs out every device; this one gets a new session.
        "POST password" => {
            check_new_password(&body["password"])?;
            // Not 401: that would log this device out for a typo.
            let row: String = app.db.lock().unwrap().query_row("SELECT password FROM users WHERE id = ?", [user], |r| r.get(0))?;
            if !limited(app, &client_ip(&head.headers), check_password(Some(row), &body["current"])).await? {
                return fail(400, "Password lama salah.");
            }
            if body["password"] == body["current"] {
                return fail(400, "Password baru harus beda dari yang lama.");
            }
            set_password(app, user, &body["password"]).await?;
            json!({ "token": new_session(&app.db.lock().unwrap(), user)? })
        }
        "GET status" => {
            let online = model::online(app).await;
            json!({ "online": online, "model": model::current(app, &app.db.lock().unwrap()).id })
        }
        "GET models" | "POST model" => {
            let Some(models) = model::list(app).await else { return fail(503, "LM Studio belum jalan di laptop.") };
            let db = app.db.lock().unwrap();
            if head.method == Method::GET {
                json!({ "current": model::current(app, &db).id, "models": models.iter().map(model::Model::to_json).collect::<Vec<_>>() })
            } else {
                let Some(found) = models.iter().find(|m| body["id"] == m.id.as_str()) else { return fail(404, "Model tidak ditemukan di LM Studio.") };
                db::set_setting(&db, "model", &found.to_json().to_string())?;
                done
            }
        }
        "GET library" => library(&app.db.lock().unwrap(), user)?,
        "POST prompts" => {
            let list = read_prompts(&body["prompts"])?;
            db::set_setting(&app.db.lock().unwrap(), &prompts_key(user), &list.to_string())?;
            done
        }
        "POST skills" => skills::save(&app.db.lock().unwrap(), user, None, &body)?.full(),
        "GET skills/:id" => skills::get(&app.db.lock().unwrap(), user, id)?.full(),
        "PATCH skills/:id" => skills::save(&app.db.lock().unwrap(), user, Some(id), &body)?.full(),
        "DELETE skills/:id" => {
            app.db.lock().unwrap().execute("DELETE FROM skills WHERE id = ? AND user_id = ?", params![id, user])?;
            done
        }
        "GET folders/:id" => {
            let db = app.db.lock().unwrap();
            folder_id(&db, user, &json!(id))?;
            let files: String = db.query_row("SELECT files FROM folders WHERE id = ?", [id], |r| r.get(0))?;
            json!({ "files": serde_json::from_str::<Value>(&files).unwrap_or_else(|_| json!([])) })
        }
        "POST folders" => {
            let db = app.db.lock().unwrap();
            let new = uuid();
            db.execute("INSERT INTO folders (id, name, instructions, created, files, user_id) VALUES (?, ?, ?, ?, ?, ?)", params![new, name(&body["name"], "Nama folder")?,
                text(body.get("instructions").filter(|v| !v.is_null()).unwrap_or(&json!("")), 20_000, "Instructions")?, db::now(), folder_files(&body["files"])?, user])?;
            json!({ "id": new })
        }
        "PATCH folders/:id" => {
            let db = app.db.lock().unwrap();
            folder_id(&db, user, &json!(id))?;
            // Without `files` the folder keeps the ones it has.
            let files = body.get("files").map(folder_files).transpose()?;
            db.execute("UPDATE folders SET name = ?, instructions = ?, files = coalesce(?, files) WHERE id = ?", params![name(&body["name"], "Nama folder")?,
                text(body.get("instructions").filter(|v| !v.is_null()).unwrap_or(&json!("")), 20_000, "Instructions")?, files, id])?;
            done
        }
        // Chats inside a deleted folder are kept and move to "no folder".
        "DELETE folders/:id" => {
            app.db.lock().unwrap().execute("DELETE FROM folders WHERE id = ? AND user_id = ?", params![id, user])?;
            done
        }
        "POST chats" => {
            let db = app.db.lock().unwrap();
            let new = uuid();
            db.execute("INSERT INTO chats (id, folder_id, title, updated, user_id) VALUES (?, ?, ?, ?, ?)",
                params![new, folder_id(&db, user, &body["folderId"])?, name(&body["title"], "Judul")?, db::now(), user])?;
            json!({ "id": new })
        }
        "GET chats/:id" => show_chat(app, &app.db.lock().unwrap(), user, id)?,
        "PATCH chats/:id" => {
            let db = app.db.lock().unwrap();
            let chat = get_chat(&db, user, id)?;
            let title = match body.get("title") { None => chat.title, Some(v) => name(v, "Judul")? };
            let folder = match body.get("folderId") { None => chat.folder, Some(v) => folder_id(&db, user, v)? };
            db.execute("UPDATE chats SET title = ?, folder_id = ? WHERE id = ?", params![title, folder, id])?;
            done
        }
        "DELETE chats/:id" => {
            get_chat(&app.db.lock().unwrap(), user, id)?;
            if let Some(job) = app.running.lock().unwrap().get(id) {
                job.abort.notify_one();
            }
            app.db.lock().unwrap().execute("DELETE FROM chats WHERE id = ?", [id])?;
            done
        }
        "POST chats/:id/send" => send(app, user, id, &body)?,
        "POST chats/:id/stop" => {
            get_chat(&app.db.lock().unwrap(), user, id)?;
            if let Some(job) = app.running.lock().unwrap().get(id) {
                job.abort.notify_one();
            }
            done
        }
        "GET chats/:id/stream" => return follow(app, user, id),
        _ => return fail(404, "Tidak ditemukan."),
    };
    Ok(reply(200, &result))
}

// ---------- UI for the laptop itself (the phone loads the same files from GitHub Pages) ----------
fn serve_file(app: &App, path: &str) -> Result<Response> {
    let missing = || Fail(404, "Tidak ditemukan.".into());
    let path = percent_encoding::percent_decode_str(path).decode_utf8().map_err(|_| missing())?;
    let relative = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
    // Only plain names: no "..", drive letters or backslashes.
    if relative.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':'])) {
        return Err(missing());
    }
    let file = app.config.docs.join(relative);
    let data = std::fs::read(&file).map_err(|_| missing())?;
    let kind = match file.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    };
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "no-cache"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ];
    Ok((headers, data).into_response())
}

pub async fn handle(State(app): State<Arc<App>>, request: Request) -> Response {
    let origin = request.headers().get(header::ORIGIN).cloned();
    if let Some(origin) = &origin {
        let port = app.config.port;
        let allowed = [app.config.ui_origin.clone(), format!("http://localhost:{port}"), format!("http://127.0.0.1:{port}")];
        if !origin.to_str().is_ok_and(|o| allowed.iter().any(|a| a == o)) {
            return reply(403, &json!({ "error": "Origin tidak diizinkan." }));
        }
    }
    let mut response = if request.method() == Method::OPTIONS {
        (StatusCode::NO_CONTENT, [
            (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, PATCH, DELETE"),
            (header::ACCESS_CONTROL_ALLOW_HEADERS, "authorization, content-type"),
            (header::ACCESS_CONTROL_MAX_AGE, "600"),
        ]).into_response()
    } else {
        let path = request.uri().path().to_string();
        let result = if path.starts_with("/api/") {
            api(&app, request).await
        } else if request.method() == Method::GET {
            serve_file(&app, &path)
        } else {
            fail(405, "Method tidak didukung.")
        };
        result.unwrap_or_else(|Fail(status, error)| reply(status, &json!({ "error": error })))
    };
    if let Some(origin) = origin {
        response.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        response.headers_mut().insert(header::VARY, HeaderValue::from_static("origin"));
    }
    response
}
