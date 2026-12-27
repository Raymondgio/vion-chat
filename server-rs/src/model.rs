// Everything that talks to LM Studio, and what of a chat is sent to it.
use crate::{App, db, skills::{self, Choice, Skill}};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::sync::{Notify, mpsc};

pub struct Model {
    pub id: String,
    pub images: bool,
    pub context: usize,
}

impl Model {
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "images": self.images, "context": self.context })
    }
}

pub fn current(app: &App, db: &Connection) -> Model {
    let saved: Option<Value> = db::setting(db, "model").and_then(|v| serde_json::from_str(&v).ok());
    match saved {
        Some(v) => Model {
            id: v["id"].as_str().unwrap_or(&app.config.model).to_string(),
            images: v["images"].as_bool().unwrap_or(false),
            context: v["context"].as_u64().map_or(app.config.context_tokens, |c| c as usize),
        },
        None => Model { id: app.config.model.clone(), images: true, context: app.config.context_tokens },
    }
}

pub fn request(app: &App, method: reqwest::Method, url: String) -> reqwest::RequestBuilder {
    let builder = app.client.request(method, url).header("content-type", "application/json");
    if app.config.lm_token.is_empty() { builder } else { builder.bearer_auth(&app.config.lm_token) }
}

pub async fn online(app: &App) -> bool {
    let url = format!("{}/models", app.config.lm_url);
    request(app, reqwest::Method::GET, url).timeout(Duration::from_secs(4)).send().await.is_ok_and(|r| r.status().is_success())
}

pub async fn list(app: &App) -> Option<Vec<Model>> {
    let base = app.config.lm_url.trim_end_matches('/').trim_end_matches("/v1");
    let res = request(app, reqwest::Method::GET, format!("{base}/api/v0/models")).timeout(Duration::from_secs(4)).send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body: Value = serde_json::from_slice(&res.bytes().await.ok()?).ok()?;
    let limit = app.config.context_tokens;
    Some(body["data"].as_array()?.iter().filter(|m| m["type"] != "embeddings").map(|m| Model {
        id: m["id"].as_str().unwrap_or_default().to_string(),
        images: m["type"] == "vlm",
        context: m["max_context_length"].as_u64().filter(|c| *c > 0).map_or(limit, |c| limit.min(c as usize)),
    }).collect())
}

// ---------- what the model receives ----------
// Cautious estimate: Indonesian text uses about 3 characters per token, but every digit and cell
// border of a table is a token of its own.
pub fn tokens(text: &str) -> usize {
    let (single, rest) = text.chars().fold((0, 0), |(s, r), c| if c.is_ascii_digit() || c == '\t' || c == '\n' { (s + 1, r) } else { (s, r + c.len_utf16()) });
    single + rest.div_ceil(3)
}
const IMAGE_TOKENS: usize = 2000;

pub fn pictures(file: &Value) -> Vec<&str> {
    match file["pages"].as_array() {
        Some(pages) => pages.iter().filter_map(Value::as_str).collect(),
        None => file["image"].as_str().into_iter().collect(),
    }
}

// Estimated tokens in the context, by where they come from.
#[derive(Default, Clone, Copy)]
pub struct Parts {
    pub system: usize,
    pub instructions: usize,
    pub skills: usize,
    pub folder_files: usize,
    pub documents: usize,
    pub images: usize,
    pub user: usize,
    pub assistant: usize,
}

impl Parts {
    pub fn total(&self) -> usize {
        self.system + self.instructions + self.skills + self.folder_files + self.documents + self.images + self.user + self.assistant
    }
    pub fn to_json(self) -> Value {
        json!({ "system": self.system, "instructions": self.instructions, "skills": self.skills, "folderFiles": self.folder_files,
            "documents": self.documents, "images": self.images, "user": self.user, "assistant": self.assistant })
    }
}

// Documents and text together, images as separate parts.
// Returns the tokens of the whole message, of its documents and of its images.
fn message(role: &str, content: &str, files: &str, can_see: bool) -> ([usize; 3], Value) {
    let files: Vec<Value> = serde_json::from_str(files).unwrap_or_default();
    let name = |f: &Value| f["name"].as_str().unwrap_or_default().to_string();
    let mut words: Vec<String> = files.iter()
        .filter_map(|f| f["text"].as_str().map(|t| format!("<document name=\"{}\">\n{t}\n</document>", name(f))))
        .collect();
    if can_see {
        words.extend(files.iter().filter(|f| f["pages"].is_array()).map(|f| format!(
            "<document name=\"{}\">\nScanned document: its {} pages are attached as images, in order.\n</document>",
            name(f), pictures(f).len())));
    }
    let documents = tokens(&words.join("\n\n"));
    words.push(content.to_string());
    let words = words.join("\n\n");
    let images: Vec<&str> = if can_see { files.iter().flat_map(pictures).collect() } else { Vec::new() };
    let size = tokens(&words) + images.len() * IMAGE_TOKENS + 8;
    let content = if images.is_empty() {
        Value::String(words)
    } else {
        let mut parts: Vec<Value> = images.iter().map(|url| json!({ "type": "image_url", "image_url": { "url": url } })).collect();
        parts.push(json!({ "type": "text", "text": words }));
        Value::Array(parts)
    };
    ([size, documents, images.len() * IMAGE_TOKENS], json!({ "role": role, "content": content }))
}

pub struct History {
    pub system: String,
    pub messages: Vec<Value>,
    pub from: Option<i64>, // oldest message that still fits, when not all of them do
    pub parts: Parts,
}

fn append(message: &mut Value, words: &str) {
    let content = &mut message["content"];
    let place = if content.is_array() { content.as_array_mut().and_then(|parts| parts.last_mut()).map(|p| &mut p["text"]) } else { Some(content) };
    if let Some(Value::String(text)) = place {
        text.push_str(words);
    }
}

// The newest messages that fit in the model's context. `skill` goes with the newest user message.
pub fn history(db: &Connection, chat: &str, limit: usize, model: &Model, skill: Option<&Skill>) -> rusqlite::Result<History> {
    let folder: Option<(String, String)> = db.query_row(
        "SELECT folders.instructions, folders.files FROM chats JOIN folders ON folders.id = chats.folder_id WHERE chats.id = ?",
        [chat], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let (instructions, files) = folder.unwrap_or_default();
    let mut system = String::from("You are VION Chat, a helpful assistant. Reply in the language the user writes in. Format with Markdown. Write formulas as plain text (x² + 1/2), never as LaTeX.");
    if !instructions.is_empty() {
        system.push_str("\n\nInstructions for this folder:\n");
        system.push_str(&instructions);
    }
    let mut parts = Parts::default();
    let with_instructions = tokens(&system);
    parts.instructions = if instructions.is_empty() { 0 } else { tokens(&instructions) };
    parts.system = with_instructions - parts.instructions.min(with_instructions);
    let files: Vec<Value> = serde_json::from_str(&files).unwrap_or_default();
    if !files.is_empty() {
        system.push_str("\n\nReference documents of this folder:");
        for file in &files {
            let part = |key: &str| file[key].as_str().unwrap_or_default();
            system.push_str(&format!("\n<document name=\"{}\">\n{}\n</document>", part("name"), part("text")));
        }
    }
    parts.folder_files = tokens(&system) - with_instructions;
    let always = skills::always(db, chat)?;
    if !always.is_empty() {
        system.push_str("\n\nAlways follow these skills:");
        system.push_str(&always);
    }
    let mut skill = skill.map(Skill::prompt);
    parts.skills = tokens(&always) + skill.as_deref().map_or(0, tokens);
    let mut room = model.context as i64 - limit as i64 - tokens(&system) as i64 - skill.as_deref().map_or(0, tokens) as i64;
    let mut picked: Vec<(i64, Value, [usize; 3])> = Vec::new();
    let mut dropped = false;
    let mut query = db.prepare("SELECT id, role, content, files FROM messages WHERE chat_id = ? ORDER BY id DESC")?;
    let mut rows = query.query([chat])?;
    while let Some(row) = rows.next()? {
        let (role, content): (String, String) = (row.get(1)?, row.get(2)?);
        if role == "assistant" && content.is_empty() {
            continue;
        }
        let (sizes, mut part) = message(&role, &content, &row.get::<_, String>(3)?, model.images);
        room -= sizes[0] as i64;
        if room < 0 {
            dropped = true;
            break;
        }
        if role == "user" && let Some(skill) = skill.take() {
            append(&mut part, &skill);
        }
        picked.push((row.get(0)?, part, sizes));
    }
    picked.reverse();
    let skip = picked.iter().take_while(|(_, m, _)| m["role"] == "assistant").count();
    picked.drain(..skip);
    let from = if dropped { picked.first().map(|p| p.0) } else { None };
    for (_, part, [size, documents, images]) in &picked {
        parts.documents += documents;
        parts.images += images;
        let words = size.saturating_sub(documents + images);
        if part["role"] == "assistant" { parts.assistant += words } else { parts.user += words }
    }
    Ok(History { system, messages: picked.into_iter().map(|p| p.1).collect(), from, parts })
}

pub fn answer_limit(app: &App, think: bool, model: &Model) -> usize {
    let wanted = if think { app.config.think_tokens } else { app.config.answer_tokens };
    wanted.min(model.context / 2)
}

// ---------- generation ----------
#[derive(Default)]
pub struct Live {
    pub text: String,
    pub think: String,
    pub usage: (i64, i64), // prompt and answer tokens, reported at the end
    pub first: Option<Instant>, // when the first piece came in
    pub skill: Value, // {id, name, manual} once it is known
    pub listeners: Vec<mpsc::UnboundedSender<Value>>,
}

#[derive(Default)]
pub struct Job {
    pub live: Mutex<Live>,
    pub abort: Notify,
}

impl Job {
    fn add(&self, think: &str, text: &str) {
        let mut live = self.live.lock().unwrap();
        live.first.get_or_insert_with(Instant::now);
        live.think.push_str(think);
        live.text.push_str(text);
        let event = json!({ "think": think, "text": text });
        live.listeners.retain(|l| l.send(event.clone()).is_ok());
    }
}

// Reads the stream from LM Studio. Returns true when the answer was cut at the token limit.
async fn stream(app: &App, job: &Job, body: Value) -> Result<bool, String> {
    let url = format!("{}/chat/completions", app.config.lm_url);
    let connect = |e: reqwest::Error| if e.is_connect() { "ECONNREFUSED".to_string() } else { e.to_string() };
    let mut res = request(app, reqwest::Method::POST, url).body(body.to_string()).send().await.map_err(connect)?;
    if !res.status().is_success() {
        let status = res.status().as_u16();
        let detail: String = res.text().await.unwrap_or_default().chars().take(300).collect();
        return Err(format!("LM Studio {status}: {detail}"));
    }
    let mut buffer: Vec<u8> = Vec::new();
    let mut cut = false;
    while let Some(part) = res.chunk().await.map_err(|e| e.to_string())? {
        buffer.extend_from_slice(&part);
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.strip_prefix("data:") else { continue };
            if data.contains("[DONE]") {
                continue;
            }
            let data: Value = serde_json::from_str(data.trim()).map_err(|e| e.to_string())?;
            if !data["error"].is_null() {
                return Err(format!("LM Studio: {}", data["error"]["message"].as_str().unwrap_or("error")));
            }
            if let Some(prompt) = data["usage"]["prompt_tokens"].as_i64() {
                job.live.lock().unwrap().usage = (prompt, data["usage"]["completion_tokens"].as_i64().unwrap_or(0));
            }
            let choice = &data["choices"][0];
            cut |= choice["finish_reason"] == "length";
            let delta = &choice["delta"];
            let think = delta["reasoning_content"].as_str().or(delta["reasoning"].as_str()).unwrap_or("");
            let text = delta["content"].as_str().unwrap_or("");
            if !think.is_empty() || !text.is_empty() {
                job.add(think, text);
            }
        }
    }
    Ok(cut)
}

pub struct Ask {
    pub chat: String,
    pub user: i64,
    pub model: Model,
    pub think: bool,
    pub limit: usize,
    pub choice: Choice,
}

// Decides the skill, tells whoever is watching, and writes the answer.
async fn answer(app: &App, job: &Job, ask: &Ask) -> Result<bool, String> {
    let (skill, manual) = match &ask.choice {
        Choice::Auto => (skills::pick(app, &ask.chat, ask.user, &ask.model).await, false),
        Choice::None => (None, true),
        Choice::This(skill) => (Some((**skill).clone()), true),
    };
    let read = |skill: Option<&Skill>| history(&app.db.lock().unwrap(), &ask.chat, ask.limit, &ask.model, skill).map_err(|e| e.to_string());
    let mut found = read(skill.as_ref())?;
    // Too long together with the skill: answer without it.
    let skill = skill.filter(|_| !found.messages.is_empty());
    if found.messages.is_empty() {
        found = read(None)?;
    }
    if skill.is_some() || manual {
        let note = json!({ "id": skill.as_ref().map(|s| &s.id), "name": skill.as_ref().map(|s| &s.name), "manual": manual });
        let mut live = job.live.lock().unwrap();
        live.skill = note.clone();
        live.listeners.retain(|l| l.send(json!({ "skill": note })).is_ok());
    }
    let mut messages = found.messages;
    messages.insert(0, json!({ "role": "system", "content": found.system }));
    // The default Qwen model ignores every other way of turning its reasoning off.
    let mut body = json!({ "model": ask.model.id, "messages": messages, "stream": true, "stream_options": { "include_usage": true }, "max_tokens": ask.limit, "ttl": app.config.ttl_seconds });
    if !ask.think {
        body["reasoning_effort"] = json!("none");
    }
    stream(app, job, body).await
}

pub async fn generate(app: Arc<App>, job: Arc<Job>, ask: Ask) {
    let start = Instant::now();
    // None means stopped by the user.
    let result = tokio::select! {
        result = answer(&app, &job, &ask) => Some(result),
        _ = job.abort.notified() => None,
    };
    let total = start.elapsed().as_millis() as i64;
    let (text, thought, usage, skill, write) = {
        let live = job.live.lock().unwrap();
        (live.text.clone(), live.think.clone(), live.usage, if live.skill.is_null() { String::new() } else { live.skill.to_string() },
            live.first.map_or(0, |f| f.elapsed().as_millis() as i64))
    };
    let error = match result {
        None | Some(Ok(false)) => "",
        Some(Ok(true)) if !text.is_empty() => "Jawaban terpotong karena terlalu panjang. Ketik \"lanjutkan\".",
        Some(Ok(true)) => "VION terlalu lama berpikir. Matikan Think, lalu Retry.",
        Some(Err(err)) => {
            eprintln!("{} generation failed: {err}", chrono::Utc::now().to_rfc3339());
            let lower = err.to_lowercase();
            if err == "ECONNREFUSED" { "LM Studio belum jalan di laptop." }
            else if lower.contains("image") || lower.contains("vision") { "Model ini belum bisa membaca gambar." }
            else { "VION gagal menjawab. Coba Retry." }
        }
    };
    {
        let db = app.db.lock().unwrap();
        // The chat may have been deleted while VION was answering.
        let saved = db.execute(
            "INSERT INTO messages (chat_id, role, content, think, error, prompt_tokens, answer_tokens, skill, total_ms, write_ms) SELECT id, 'assistant', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9 FROM chats WHERE id = ?1",
            params![ask.chat, text, thought, error, usage.0, usage.1, skill, total, write]);
        if let Err(err) = saved.and_then(|_| db.execute("UPDATE chats SET updated = ? WHERE id = ?", params![db::now(), ask.chat])) {
            eprintln!("could not save the answer: {err}");
        }
    }
    app.running.lock().unwrap().remove(&ask.chat);
    let listeners = std::mem::take(&mut job.live.lock().unwrap().listeners);
    for listener in listeners {
        let _ = listener.send(json!({ "done": true }));
    }
}
