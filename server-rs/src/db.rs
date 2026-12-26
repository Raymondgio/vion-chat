// SQLite schema and small queries. The file is the same one the Node version used.
use crate::App;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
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
         CREATE INDEX IF NOT EXISTS messages_chat ON messages(chat_id, id);",
    )?;
    // Added later: reference documents kept with a folder. Fails harmlessly when the column exists.
    let _ = db.execute("ALTER TABLE folders ADD COLUMN files TEXT NOT NULL DEFAULT '[]'", []);
    // Token counts that LM Studio reports for an answer, how long it took from sending to the end,
    // and how long the writing itself took (0 when unknown).
    for column in ["prompt_tokens", "answer_tokens", "total_ms", "write_ms"] {
        let _ = db.execute(&format!("ALTER TABLE messages ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"), []);
    }
    // Added later: more than one account. Each has its own chats, folders and prompts.
    // Everything that existed before belongs to account 1, the laptop's owner.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS users (
           id INTEGER PRIMARY KEY AUTOINCREMENT, username TEXT NOT NULL UNIQUE COLLATE NOCASE, password TEXT NOT NULL);",
    )?;
    for table in ["sessions", "folders", "chats"] {
        let _ = db.execute(&format!("ALTER TABLE {table} ADD COLUMN user_id INTEGER NOT NULL DEFAULT 1"), []);
    }
    db.execute_batch(
        "BEGIN;
         INSERT OR IGNORE INTO users (id, username, password)
           SELECT 1, coalesce((SELECT value FROM settings WHERE key = 'username'), ''), value FROM settings WHERE key = 'password';
         DELETE FROM settings WHERE key IN ('username', 'password');
         COMMIT;",
    )?;
    crate::skills::add_table(&db)?;
    Ok(db)
}

pub const OWNER: i64 = 1;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn setting(db: &Connection, key: &str) -> Option<String> {
    db.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).optional().ok().flatten()
}

pub fn set_setting(db: &Connection, key: &str, value: &str) -> rusqlite::Result<usize> {
    db.execute("INSERT OR REPLACE INTO settings VALUES (?, ?)", params![key, value])
}

pub fn has_password(db: &Connection) -> bool {
    db.query_row("SELECT 1 FROM users WHERE id = ?", [OWNER], |_| Ok(())).is_ok()
}

const BACKUPS: usize = 7;

fn is_backup(name: &str) -> bool {
    name.strip_prefix("vion-chat-").and_then(|n| n.strip_suffix(".db")).is_some_and(|day| {
        day.len() == 10 && day.chars().all(|c| c.is_ascii_digit() || c == '-')
    })
}

pub fn backup(app: &App) {
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let dir = &app.config.backup_dir;
        let day = chrono::Local::now().format("%Y-%m-%d");
        let file = dir.join(format!("vion-chat-{day}.db"));
        if file.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(dir)?;
        let temp = dir.join(format!("vion-chat-{day}.db.tmp"));
        let _ = std::fs::remove_file(&temp);
        app.db.lock().unwrap().execute("VACUUM INTO ?", [temp.to_string_lossy()])?;
        std::fs::rename(&temp, &file)?; // a half-written copy never counts as today's backup
        let mut copies: Vec<_> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| is_backup(n))
            .collect();
        copies.sort();
        for old in copies.iter().rev().skip(BACKUPS) {
            std::fs::remove_file(dir.join(old))?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        eprintln!("{} backup failed: {err}", chrono::Utc::now().to_rfc3339());
    }
}
