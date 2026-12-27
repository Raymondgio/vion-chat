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

// ---------- backup ----------
// All copies sit in one folder: vion-chat-2026-12-27.db every day, and
// vion-chat-2026-12-27-before-update-2335.db made by server/install.ps1. Copies older than 7 days are deleted.
const BACKUP_DAYS: i64 = 7;

fn backup_day(name: &str) -> Option<chrono::NaiveDate> {
    name.strip_prefix("vion-chat-")?.strip_suffix(".db")?.get(..10)?.parse().ok()
}

// Copies the database as it is, also while the server is using it.
pub fn copy(db: &Connection, dir: &Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{name}.tmp"));
    let _ = std::fs::remove_file(&temp);
    db.execute("VACUUM INTO ?", [temp.to_string_lossy()])?;
    std::fs::rename(&temp, dir.join(name))?; // a half-written copy never counts as a backup
    Ok(())
}

pub fn backup(app: &App) {
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let dir = &app.config.backup_dir;
        let today = chrono::Local::now().date_naive();
        let name = format!("vion-chat-{today}.db");
        if !dir.join(&name).exists() {
            copy(&app.db.lock().unwrap(), dir, &name)?;
        }
        for entry in std::fs::read_dir(dir)?.filter_map(Result::ok) {
            let old = entry.file_name().to_str().and_then(backup_day).is_some_and(|day| (today - day).num_days() >= BACKUP_DAYS);
            if old {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    })();
    if let Err(err) = result {
        eprintln!("{} backup failed: {err}", chrono::Utc::now().to_rfc3339());
    }
}

// `vion-chat backup` on the laptop, before an update: a copy from before the new version touches anything.
pub fn backup_now(data: &Path, dir: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let file = data.join("vion-chat.db");
    if !file.exists() {
        return Ok("Belum ada database untuk di-backup.".into());
    }
    let name = format!("vion-chat-{}.db", chrono::Local::now().format("%Y-%m-%d-before-update-%H%M"));
    copy(&Connection::open(file)?, dir, &name)?;
    Ok(format!("Backup: {}", dir.join(name).display()))
}
