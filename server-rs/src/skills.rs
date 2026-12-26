// Skills: instructions a user saves once. "always" ones go into every chat; of the "auto" ones
// the model picks at most one per message, from the names and descriptions alone.
use crate::{App, http::{Fail, Result, fail, name, text, uuid}, model::{self, Model}};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub about: String, // when to use it: all the model sees when picking
    pub body: String,
    pub mode: String, // auto, always or off
}

// How the skill of one answer is decided.
pub enum Choice {
    Auto,
    None,
    This(Box<Skill>),
}

const MOST: i64 = 50;
const COLUMNS: &str = "id, name, about, body, mode";

fn read(row: &Row) -> rusqlite::Result<Skill> {
    Ok(Skill { id: row.get(0)?, name: row.get(1)?, about: row.get(2)?, body: row.get(3)?, mode: row.get(4)? })
}
pub fn list(db: &Connection, user: i64) -> rusqlite::Result<Vec<Skill>> {
    db.prepare(&format!("SELECT {COLUMNS} FROM skills WHERE user_id = ? ORDER BY mode = 'always' DESC, mode = 'off', name COLLATE NOCASE"))?
        .query_map([user], read)?.collect()
}
pub fn get(db: &Connection, user: i64, id: &str) -> Result<Skill> {
    let skill = db.query_row(&format!("SELECT {COLUMNS} FROM skills WHERE id = ? AND user_id = ?"), params![id, user], read).optional()?;
    skill.ok_or_else(|| Fail(404, "Skill tidak ditemukan.".into()))
}
// The "always" skills of the account a chat belongs to, as one piece of the system prompt.
pub fn always(db: &Connection, chat: &str) -> rusqlite::Result<String> {
    let user: Option<i64> = db.query_row("SELECT user_id FROM chats WHERE id = ?", [chat], |r| r.get(0)).optional()?;
    let skills = user.map(|u| list(db, u)).transpose()?.unwrap_or_default();
    Ok(skills.iter().filter(|s| s.mode == "always").map(|s| format!("\n\n<skill name=\"{}\">\n{}\n</skill>", s.name, s.body)).collect())
}

impl Skill {
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "about": self.about, "mode": self.mode, "tokens": model::tokens(&self.body) })
    }
    pub fn full(&self) -> Value {
        let mut all = self.to_json();
        all["body"] = json!(self.body);
        all
    }
    // Added after the user's message, so the chat before it stays the same for LM Studio's cache.
    pub fn prompt(&self) -> String {
        format!("\n\n<skill name=\"{}\">\nInstructions for this answer:\n{}\n</skill>", self.name, self.body)
    }
}

// Adds a skill, or changes the given fields of an existing one. `file` is the text of a SKILL.md;
// one with a known name replaces that skill and keeps its mode.
pub fn save(db: &Connection, user: i64, id: Option<&str>, change: &Value) -> Result<Skill> {
    let parsed;
    let mut change = change;
    let mut old = id.map(|id| get(db, user, id)).transpose()?;
    if let Some(file) = change["file"].as_str() {
        parsed = parse(file, change["filename"].as_str().unwrap_or_default());
        change = &parsed;
        old = list(db, user)?.into_iter().find(|s| s.name.to_lowercase() == str_of(change, "name").to_lowercase());
    }
    let count: i64 = db.query_row("SELECT count(*) FROM skills WHERE user_id = ?", [user], |r| r.get(0))?;
    if old.is_none() && count >= MOST {
        return fail(400, &format!("Maksimal {MOST} skill."));
    }
    let before = old.as_ref().map_or(json!({ "mode": "auto", "about": "" }), Skill::full);
    let value = |key: &str| change.get(key).unwrap_or(&before[key]).clone();
    let mode = value("mode").as_str().filter(|m| ["auto", "always", "off"].contains(m)).map(String::from)
        .ok_or_else(|| Fail(400, "Mode skill tidak valid.".into()))?;
    let skill = Skill {
        id: old.map_or_else(uuid, |s| s.id),
        name: name(&value("name"), "Nama skill")?.replace(['"', '<', '>', '\r', '\n'], "_"),
        about: text(&value("about"), 2000, "Kapan dipakai")?,
        body: text(&value("body"), 30_000, "Instruksi (maksimal 30.000 karakter)")?,
        mode,
    };
    if skill.body.is_empty() {
        return fail(400, "Instruksi skill tidak boleh kosong.");
    }
    if skill.mode == "auto" && skill.about.is_empty() {
        return fail(400, "Isi \"Kapan dipakai\", karena itu yang dibaca model untuk memilih.");
    }
    db.execute("INSERT INTO skills (id, user_id, name, about, body, mode) VALUES (?, ?, ?, ?, ?, ?)
        ON CONFLICT(id) DO UPDATE SET name = excluded.name, about = excluded.about, body = excluded.body, mode = excluded.mode",
        params![skill.id, user, skill.name, skill.about, skill.body, skill.mode])?;
    Ok(skill)
}
fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

// SKILL.md: name and description between "---" lines, then the instructions.
fn parse(file: &str, filename: &str) -> Value {
    let file = file.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let stem = filename.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut found = json!({ "name": stem.rsplit_once('.').map_or(stem, |s| s.0), "about": "", "body": file });
    let Some((head, body)) = file.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")) else { return found };
    found["body"] = json!(body.trim_start_matches('-').trim());
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in head.lines() {
        match line.split_once(':') {
            Some((key, value)) if !line.starts_with([' ', '\t']) => entries.push((key.trim().to_string(), value.trim().to_string())),
            // A value that continues on the next lines.
            _ => if let Some(last) = entries.last_mut() {
                last.1 = format!("{} {}", last.1.trim_start_matches(['>', '|', '-']), line.trim()).trim().to_string();
            },
        }
    }
    for (key, value) in entries {
        let value = match value.chars().next() {
            Some('"') => serde_json::from_str(&value).unwrap_or_else(|_| value.trim_matches('"').to_string()),
            Some('\'') => value.trim_matches('\'').replace("''", "'"),
            _ => value,
        };
        match key.as_str() {
            "name" if !value.is_empty() => found["name"] = json!(value),
            "description" => found["about"] = json!(value),
            "mode" => found["mode"] = json!(value),
            _ => {}
        }
    }
    found
}

// `vion-chat import-skills <username> <folder>` on the laptop: every .md file in the folder.
pub fn import(db: &Connection, username: &str, folder: &str) -> std::result::Result<String, String> {
    let user: i64 = db.query_row("SELECT id FROM users WHERE username = ?", [username], |r| r.get(0)).map_err(|_| format!("Account {username} tidak ada."))?;
    let mut files: Vec<_> = std::fs::read_dir(folder).map_err(|e| e.to_string())?.filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))).collect();
    files.sort();
    let mut names = Vec::new();
    for path in files {
        let file = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let skill = save(db, user, None, &json!({ "file": file, "filename": path.to_string_lossy() })).map_err(|f| format!("{}: {}", path.display(), f.1))?;
        names.push(format!("{} ({})", skill.name, skill.mode));
    }
    Ok(format!("{} skill: {}", names.len(), names.join(", ")))
}

// ---------- picking ----------
fn plain(text: &str) -> String {
    let words: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "))
}
fn short(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

// The skill for the newest message of a chat. No answer from the model means no skill.
pub async fn pick(app: &App, chat: &str, user: i64, model: &Model) -> Option<Skill> {
    let (mut skills, message, files, previous) = {
        let db = app.db.lock().unwrap();
        let (message, files): (String, String) = db.query_row(
            "SELECT content, files FROM messages WHERE chat_id = ? AND role = 'user' ORDER BY id DESC LIMIT 1", [chat], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
        let previous: Option<String> = db.query_row(
            "SELECT skill FROM messages WHERE chat_id = ? AND role = 'assistant' ORDER BY id DESC LIMIT 1", [chat], |r| r.get(0)).optional().ok()?;
        (list(&db, user).ok()?, message, files, previous.unwrap_or_default())
    };
    skills.retain(|s| s.mode == "auto");
    if skills.is_empty() {
        return None;
    }
    // Named in the message: no need to ask. The longest name wins ("Review PRD detail" over "Review PRD").
    let said = plain(&message);
    let named = skills.iter().filter(|s| s.name.chars().count() >= 5 && said.contains(&plain(&s.name))).max_by_key(|s| s.name.len());
    if let Some(skill) = named {
        return Some(skill.clone());
    }
    let mut ask = String::from("Skills:\n");
    for (i, skill) in skills.iter().enumerate() {
        ask.push_str(&format!("{}. {}: {}\n", i + 1, skill.name, short(&skill.about.replace('\n', " "), 400)));
    }
    let previous: Value = serde_json::from_str(&previous).unwrap_or_default();
    if let Some(i) = skills.iter().position(|s| previous["id"] == s.id.as_str()) {
        ask.push_str(&format!("\nThe previous answer used skill {}. Choose it again if this message continues that work.\n", i + 1));
    }
    for file in serde_json::from_str::<Vec<Value>>(&files).unwrap_or_default() {
        let kind = if file["text"].is_string() { format!("document, begins: {}", short(&str_of(&file, "text").split_whitespace().collect::<Vec<_>>().join(" "), 400)) }
            else if file["pages"].is_array() { "scanned document".into() } else { "image".into() };
        ask.push_str(&format!("\nAttached file \"{}\" ({kind})\n", str_of(&file, "name")));
    }
    let message = if message.is_empty() { "(only files, no text)".into() } else { short(&message, 1500) };
    ask.push_str(&format!("\nUser message:\n\"\"\"\n{message}\n\"\"\"\n\nNumber of the skill:"));
    let system = "You choose which skill, if any, an assistant uses for a user's message. Reply with one number only: the skill whose description clearly fits what the user asks for. Reply 0 when no description clearly fits, and for greetings, small talk and general questions. An attached document is no reason by itself: asking for a fact or a summary from it is not asking for a review, so reply 0. Never answer the message itself.";
    let body = json!({ "model": model.id, "messages": [{ "role": "system", "content": system }, { "role": "user", "content": ask }],
        "max_tokens": 16, "temperature": 0, "reasoning_effort": "none", "ttl": app.config.ttl_seconds });
    let url = format!("{}/chat/completions", app.config.lm_url);
    // Long enough for a model that still has to be loaded.
    let response = model::request(app, reqwest::Method::POST, url).timeout(Duration::from_secs(180)).body(body.to_string()).send().await.ok()?;
    let answer: Value = serde_json::from_slice(&response.bytes().await.ok()?).ok()?;
    let answer = answer["choices"][0]["message"]["content"].as_str()?;
    let answer = answer.rsplit("</think>").next()?;
    let number: String = answer.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    let index = number.parse::<usize>().ok()?.checked_sub(1)?;
    skills.into_iter().nth(index)
}

pub fn add_table(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS skills (
        id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, name TEXT NOT NULL, about TEXT NOT NULL, body TEXT NOT NULL, mode TEXT NOT NULL);")?;
    // The skill an answer used: {"id", "name", "manual"}, or empty.
    let _ = db.execute("ALTER TABLE messages ADD COLUMN skill TEXT NOT NULL DEFAULT ''", []);
    Ok(())
}
