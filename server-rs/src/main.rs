// VION Chat server: login, folders, chats, and streaming from LM Studio.
// Listens on 127.0.0.1 only; Tailscale Funnel publishes it.
mod db;
mod http;
mod model;
mod skills;

use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex}};

pub struct Config {
    pub port: u16,
    pub ui_origin: String,
    pub lm_url: String,
    pub lm_token: String,
    pub model: String, // used until another one is picked in the app
    pub ttl_seconds: usize, // LM Studio unloads a model it loaded for us after this long without a chat
    pub context_tokens: usize,
    pub answer_tokens: usize,
    pub think_tokens: usize, // answer limit when Think is on: reasoning counts too
    pub backup_dir: PathBuf, // one copy of the database per day
    pub docs: PathBuf,
}

pub struct App {
    pub config: Config,
    pub db: Mutex<rusqlite::Connection>,
    pub running: Mutex<HashMap<String, Arc<model::Job>>>, // chat id -> answer being written
    pub failures: Mutex<Vec<(u64, String, i64)>>, // failed logins: (attempt, address, time)
    pub client: reqwest::Client,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

// The folder that holds docs/ and data/: the current one, or the one above the program.
fn root() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_default();
    if here.join("docs").is_dir() {
        return here;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors().skip(1).find(|p| p.join("docs").is_dir()).map(PathBuf::from).unwrap_or(here)
}

fn config(root: &std::path::Path, data: &std::path::Path) -> Config {
    let file = std::fs::read_to_string(data.join("config.json")).unwrap_or_else(|_| "{}".into());
    let json: serde_json::Value = serde_json::from_str(file.trim_start_matches('\u{feff}')).expect("data/config.json is not valid JSON");
    let text = |key: &str, default: &str| json[key].as_str().unwrap_or(default).to_string();
    let number = |key: &str, default: usize| json[key].as_u64().map_or(default, |v| v as usize);
    Config {
        port: env("PORT").and_then(|v| v.parse().ok()).unwrap_or(number("port", 8787) as u16),
        ui_origin: text("uiOrigin", "https://raymondgio.github.io"),
        lm_url: env("LM_URL").unwrap_or_else(|| text("lmUrl", "http://127.0.0.1:1234/v1")),
        lm_token: text("lmToken", ""),
        model: text("model", "qwen3.8-9b-distill-uncensored-heretic-i1"),
        ttl_seconds: number("ttlSeconds", 1800),
        context_tokens: number("contextTokens", 65536),
        answer_tokens: number("answerTokens", 8192),
        think_tokens: number("thinkTokens", 16384),
        backup_dir: env("VION_CHAT_BACKUP").map(PathBuf::from).unwrap_or_else(|| match json["backupDir"].as_str() {
            Some(dir) => dir.into(),
            None => root.parent().unwrap_or(root).join("vion-chat-backup"), // next to the app's folder
        }),
        docs: root.join("docs"),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let root = root();
    let data = env("VION_CHAT_DATA").map(PathBuf::from).unwrap_or_else(|| root.join("data"));
    std::fs::create_dir_all(&data).expect("cannot create the data folder");
    // Another account, or a new password for one: the password comes in on the input, never as an argument.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "add-user") {
        let mut password = String::new();
        std::io::stdin().read_line(&mut password).expect("cannot read the password");
        let db = db::open(&data.join("vion-chat.db")).expect("cannot open the database");
        let username = args.get(2).map_or("", String::as_str);
        match http::add_user(&db, username, password.trim_start_matches('\u{feff}').trim_end_matches(['\r', '\n'])) {
            Ok(message) => println!("{message}"),
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.get(1).is_some_and(|a| a == "backup") {
        match db::backup_now(&data, &config(&root, &data).backup_dir) {
            Ok(message) => println!("{message}"),
            Err(err) => {
                eprintln!("Backup gagal: {err}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.get(1).is_some_and(|a| a == "import-skills") {
        let db = db::open(&data.join("vion-chat.db")).expect("cannot open the database");
        let argument = |i: usize| args.get(i).map_or("", String::as_str);
        match skills::import(&db, argument(2), argument(3)) {
            Ok(message) => println!("{message}"),
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(1);
            }
        }
        return;
    }
    // Forgotten password: clears the owner's login, so it can be made again on the laptop. Chats stay.
    if args.iter().any(|a| a == "reset-password") {
        let db = db::open(&data.join("vion-chat.db")).expect("cannot open the database");
        db.execute_batch("DELETE FROM users WHERE id = 1; DELETE FROM sessions WHERE user_id = 1")
            .expect("cannot clear the login");
        println!("Login dihapus. Buka http://localhost:8787 untuk membuat yang baru.");
        return;
    }
    let config = config(&root, &data);
    let port = config.port;
    let app = Arc::new(App {
        db: Mutex::new(db::open(&data.join("vion-chat.db")).expect("cannot open the database")),
        config,
        running: Mutex::default(),
        failures: Mutex::default(),
        client: reqwest::Client::builder().no_proxy().build().expect("http client"),
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("port already in use");
    let daily = app.clone();
    tokio::spawn(async move {
        let mut hourly = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            hourly.tick().await;
            db::backup(&daily);
        }
    });
    let hint = if db::has_password(&app.db.lock().unwrap()) { "" } else { " (buka untuk membuat password)" };
    println!("VION Chat: http://localhost:{port}{hint}");
    let router = axum::Router::new().fallback(http::handle).with_state(app);
    axum::serve(listener, router).await.expect("server stopped");
}
