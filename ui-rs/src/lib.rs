// VION Chat UI. The same files run on GitHub Pages (phone) and on http://localhost (laptop).
mod api;
mod docx;
mod dom;
mod files;
mod markdown;
mod office;

use api::{Error, TOKEN, call};
use dom::*;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{AbortController, Event, HtmlDialogElement, HtmlElement, HtmlInputElement, HtmlTextAreaElement, KeyboardEvent};

const OPEN: &str = "vion-chat-open-folders";
const THINK: &str = "vion-chat-think";
const PANEL: &str = "vion-chat-context";

#[derive(Default)]
struct Live {
    text: String,
    think: String,
    think_open: bool,
    skill: Value,
}

#[derive(Default)]
struct State {
    folders: Vec<Value>,
    chats: Vec<Value>,
    prompts: Vec<Value>,  // the prompt library: {title, text, pick}
    skills: Vec<Value>,   // {id, name, about, mode, tokens}
    chat: Value,          // { id, folderId, title, messages, running, remembersFrom }
    files: Vec<Value>,    // files waiting to be sent: {name, text}, {name, image, thumb} or {name, pages, thumb}
    reading: u32,         // files still being read
    editing: Option<i64>, // id of the message being edited
    answer: Option<Live>,
    view: u32, // changes whenever another chat is shown, so late replies are ignored
    streaming: Option<AbortController>,
    open_folders: BTreeSet<String>,
    setup: bool,
    sending: bool,
    frame: bool,
    chart_total: bool, // the context chart shows totals instead of what each answer added
}

thread_local!(static STATE: RefCell<State> = RefCell::default());
// Never call back into the page while the state is borrowed.
fn state<T>(run: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(run)
}

fn blank(folder: Value) -> Value {
    json!({ "id": null, "folderId": folder, "title": "Chat baru", "messages": [], "running": false })
}
fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}
fn chat_id() -> Option<String> {
    state(|s| s.chat["id"].as_str().map(String::from))
}
fn view() -> u32 {
    state(|s| s.view)
}
fn running() -> bool {
    state(|s| s.chat["running"] == true)
}
fn input() -> HtmlTextAreaElement {
    by("input")
}
fn notice(message: &str) {
    get("notice").set_text_content(Some(message));
}
fn set_status(kind: &str, label: &str) {
    let status = get("status");
    status.set_class_name(kind);
    status.set_text_content(Some(label));
}
fn report(error: Error) {
    match error {
        Error::Offline(message) => {
            notice(&message);
            set_status("bad", "Laptop offline");
        }
        Error::Refused(message) => notice(&message),
        Error::Aborted => {}
    }
}
// Runs an action started by the user and shows what went wrong.
fn attempt(action: impl Future<Output = Result<(), Error>> + 'static) {
    notice("");
    spawn_local(async move {
        if let Err(error) = action.await {
            report(error);
        }
    });
}

// ---------- dialogs ----------
fn dialog_box() -> HtmlDialogElement {
    by("dialog")
}
// Resolves with the clicked button's value, or None when closed.
async fn dialog(content: &[HtmlElement]) -> Option<String> {
    let dialog = dialog_box();
    fill(&dialog.first_element_child().expect("dialog form"), content);
    dialog.set_return_value("");
    let closed = js_sys::Promise::new(&mut |resolve, _| {
        let options = js_sys::Object::new();
        set(&options, "once", true);
        let listen: js_sys::Function = prop(&dialog, "addEventListener").unchecked_into();
        let _ = listen.call3(&dialog, &"close".into(), &resolve, &options);
    });
    let _ = dialog.show_modal();
    let _ = JsFuture::from(closed).await;
    Some(dialog.return_value()).filter(|v| !v.is_empty())
}
fn heading(title: &str) -> HtmlElement {
    text("h3", "", title)
}
fn actions(label: &str, danger: bool) -> HtmlElement {
    let row = el("div", "act");
    let cancel = button("", "Cancel");
    click(&cancel, || dialog_box().close());
    let ok = text("button", if danger { "primary danger" } else { "primary" }, label);
    attr(&ok, "value", "ok");
    add(&row, &[&cancel, &ok]);
    row
}
async fn menu(title: &str, items: &[(String, String, bool)]) -> Option<String> {
    let list = el("div", "menu");
    for (value, label, danger) in items {
        let item = text("button", if *danger { "danger" } else { "" }, label);
        attr(&item, "value", value);
        add(&list, &[&item]);
    }
    dialog(&[heading(title), list]).await
}
fn item(value: &str, label: &str, danger: bool) -> (String, String, bool) {
    (value.into(), label.into(), danger)
}
async fn confirm_delete(title: &str, detail: &str) -> bool {
    dialog(&[heading(title), text("p", "", detail), actions("Delete", true)]).await.is_some()
}
fn labelled(label: &str, field: &HtmlElement) -> HtmlElement {
    let node = text("label", "", label);
    add(&node, &[field]);
    node
}
fn field(tag: &str, value: &str, max: u32) -> HtmlElement {
    let node = el(tag, "");
    attr(&node, "maxlength", &max.to_string());
    set(&node, "value", value);
    node
}
fn value_of(node: &HtmlElement) -> String {
    prop(node, "value").as_string().unwrap_or_default()
}

// ---------- login ----------
pub(crate) fn show_login() {
    let streaming = state(|s| {
        s.view += 1;
        s.folders.clear();
        s.chats.clear();
        s.chat = blank(Value::Null);
        s.answer = None;
        s.streaming.take()
    });
    if let Some(streaming) = streaming {
        streaming.abort();
    }
    if dialog_box().open() {
        dialog_box().close();
    }
    get("app").set_hidden(true);
    get("login").set_hidden(false);
    get("login-error").set_text_content(None);
    spawn_local(async {
        match call("GET", "/api/health", None).await {
            Ok(health) => {
                let setup = health["setup"] == true;
                state(|s| s.setup = setup);
                if setup {
                    get("login-hint").set_text_content(Some("Buat username dan password. Password minimal 12 karakter."));
                    attr(&get("password"), "autocomplete", "new-password");
                    login_button().set_text_content(Some("Simpan"));
                }
            }
            Err(Error::Offline(message) | Error::Refused(message)) => get("login-error").set_text_content(Some(&message)),
            Err(Error::Aborted) => {}
        }
    });
}
fn login_button() -> HtmlElement {
    get("login-form").query_selector("button").ok().flatten().expect("login button").unchecked_into()
}
fn login() {
    let button = login_button();
    set(&button, "disabled", true);
    get("login-error").set_text_content(None);
    let body = json!({ "username": by::<HtmlInputElement>("username").value(), "password": by::<HtmlInputElement>("password").value() });
    let path = if state(|s| s.setup) { "/api/setup" } else { "/api/login" };
    spawn_local(async move {
        let result = async {
            let data = call("POST", path, Some(&body)).await?;
            save(TOKEN, data["token"].as_str());
            by::<HtmlInputElement>("password").set_value("");
            start().await
        }
        .await;
        if let Err(Error::Offline(message) | Error::Refused(message)) = result {
            get("login-error").set_text_content(Some(&message));
        }
        set(&button, "disabled", false);
    });
}

// ---------- sidebar ----------
async fn load_library() -> Result<(), Error> {
    let library = call("GET", "/api/library", None).await?;
    state(|s| {
        s.folders = library["folders"].as_array().cloned().unwrap_or_default();
        s.chats = library["chats"].as_array().cloned().unwrap_or_default();
        s.prompts = library["prompts"].as_array().cloned().unwrap_or_default();
        s.skills = library["skills"].as_array().cloned().unwrap_or_default();
    });
    draw_library();
    Ok(())
}
fn save_open_folders() {
    let saved = state(|s| json!(s.open_folders).to_string());
    save(OPEN, Some(&saved));
}

fn chat_row(chat: &Value, current: Option<&str>) -> HtmlElement {
    let (id, title) = (str_of(chat, "id").to_string(), str_of(chat, "title"));
    let row = el("div", if current == Some(id.as_str()) { "row on" } else { "row" });
    let open = button("open", "");
    add(&open, &[&text("span", "label", title)]);
    click(&open, move || open_chat(id.clone()));
    let more = icon_button("icon", &format!("Menu {title}"), "more");
    let chat = chat.clone();
    click(&more, move || chat_menu(chat.clone()));
    add(&row, &[&open, &more]);
    row
}
fn folder_block(folder: &Value, chats: &[&Value], force_open: bool, current: Option<&str>) -> Vec<HtmlElement> {
    let (id, label) = (str_of(folder, "id").to_string(), str_of(folder, "name"));
    let open = force_open || state(|s| s.open_folders.contains(&id));
    let toggle = button("open folder", "");
    attr(&toggle, "aria-expanded", &open.to_string());
    add(&toggle, &[&icon("chevron", "chev"), &icon("folder", ""), &text("span", "label", label)]);
    let key = id.clone();
    click(&toggle, move || {
        state(|s| {
            if !s.open_folders.remove(&key) {
                s.open_folders.insert(key.clone());
            }
        });
        save_open_folders();
        draw_library();
    });
    let new = icon_button("icon", &format!("Chat baru di {label}"), "plus");
    let key = id.clone();
    click(&new, move || new_chat(json!(key)));
    let more = icon_button("icon", &format!("Menu folder {label}"), "more");
    let owned = folder.clone();
    click(&more, move || folder_menu(owned.clone()));
    let row = el("div", "row");
    add(&row, &[&toggle, &new, &more]);
    if !open {
        return vec![row];
    }
    let inside = el("div", "inside");
    for chat in chats {
        add(&inside, &[&chat_row(chat, current)]);
    }
    if chats.is_empty() {
        add(&inside, &[&text("p", "hint", "Belum ada chat.")]);
    }
    vec![row, inside]
}
fn draw_library() {
    let query = by::<HtmlInputElement>("search").value().trim().to_lowercase();
    let matches = |s: &str| s.to_lowercase().contains(&query);
    let (folders, chats) = state(|s| (s.folders.clone(), s.chats.clone()));
    let current = chat_id();
    let group = text("div", "group", "Folder");
    let new = icon_button("icon", "Folder baru", "plus");
    click(&new, || attempt(edit_folder(Value::Null)));
    add(&group, &[&new]);
    let mut nodes = vec![group];
    for folder in &folders {
        let inside: Vec<&Value> = chats.iter().filter(|c| c["folderId"] == folder["id"]).collect();
        let by_name = query.is_empty() || matches(str_of(folder, "name"));
        let hits: Vec<&Value> = if by_name { inside } else { inside.into_iter().filter(|c| matches(str_of(c, "title"))).collect() };
        if by_name || !hits.is_empty() {
            nodes.extend(folder_block(folder, &hits, !query.is_empty(), current.as_deref()));
        }
    }
    if folders.is_empty() {
        nodes.push(text("p", "hint", "Buat folder untuk mengelompokkan chat."));
    }
    let loose: Vec<&Value> = chats.iter().filter(|c| c["folderId"].is_null() && matches(str_of(c, "title"))).collect();
    nodes.push(text("div", "group", "Chat terbaru"));
    nodes.extend(loose.iter().map(|c| chat_row(c, current.as_deref())));
    if loose.is_empty() {
        nodes.push(text("p", "hint", if query.is_empty() { "Chat tanpa folder muncul di sini." } else { "Tidak ada yang cocok." }));
    }
    fill(&get("library"), &nodes);
}

// `folder` is Null for a new one.
async fn edit_folder(folder: Value) -> Result<(), Error> {
    let name = field("input", str_of(&folder, "name"), 120);
    attr(&name, "required", "");
    let instructions = field("textarea", str_of(&folder, "instructions"), 20000);
    attr(&instructions, "placeholder", "Contoh: Jawab singkat, pakai tabel untuk perbandingan.");
    let title = if folder.is_null() { "Folder baru" } else { "Edit folder" };
    let kept = match folder["id"].as_str() {
        Some(id) => call("GET", &format!("/api/folders/{id}"), None).await?["files"].as_array().cloned().unwrap_or_default(),
        None => Vec::new(),
    };
    let save_row = actions("Save", false);
    let (attached, chosen) = folder_picker(kept, &save_row);
    let content = [heading(title), labelled("Nama", &name), labelled("Instructions untuk semua chat di folder ini", &instructions), chosen, save_row];
    if dialog(&content).await.is_none() {
        return Ok(());
    }
    let body = json!({ "name": value_of(&name), "instructions": value_of(&instructions), "files": *attached.borrow() });
    if folder.is_null() {
        let created = call("POST", "/api/folders", Some(&body)).await?;
        state(|s| s.open_folders.insert(str_of(&created, "id").to_string()));
        save_open_folders();
    } else {
        call("PATCH", &format!("/api/folders/{}", str_of(&folder, "id")), Some(&body)).await?;
    }
    load_library().await?;
    draw_header();
    Ok(())
}
type Attached = Rc<RefCell<Vec<Value>>>;
// The reference files of a folder inside its dialog: a list with remove buttons and a picker.
fn folder_picker(kept: Vec<Value>, save_row: &HtmlElement) -> (Attached, HtmlElement) {
    let attached: Attached = Rc::new(RefCell::new(kept));
    let (list, error) = (el("div", ""), el("p", "error"));
    let picker = el("input", "");
    attr(&picker, "type", "file");
    attr(&picker, "multiple", "");
    attr(&picker, "accept", &files::DOCUMENTS.map(|d| format!(".{d}")).join(","));
    attr(&picker, "aria-label", "Tambah file ke folder");
    let choose = button("", "+ Tambah file (PDF, Office, teks)");
    picker.set_hidden(true);
    let open = picker.clone();
    click(&choose, move || open.click());
    draw_folder_files(&list, attached.clone());
    let (node, target, files, message, save) = (picker.clone(), list.clone(), attached.clone(), error.clone(), save_row.clone());
    on(&picker, "change", move |_: Event| {
        let input: &HtmlInputElement = node.unchecked_ref();
        let chosen = file_list(input.files());
        input.set_value("");
        let (target, files, message, save) = (target.clone(), files.clone(), message.clone(), save.clone());
        message.set_text_content(None);
        // Save waits until the files are read.
        let ok: Option<HtmlElement> = save.query_selector("[value=ok]").ok().flatten().map(JsCast::unchecked_into);
        if let Some(ok) = &ok {
            set(ok, "disabled", true);
        }
        spawn_local(async move {
            for file in chosen {
                match files::read(file).await {
                    Ok((data, note)) if data.get("text").is_some() => {
                        files.borrow_mut().push(data);
                        if note.is_some() {
                            message.set_text_content(note.as_deref());
                        }
                    }
                    Ok(_) => message.set_text_content(Some("Folder hanya menerima file berisi teks.")),
                    Err(err) => message.set_text_content(Some(&err)),
                }
                draw_folder_files(&target, files.clone());
            }
            if let Some(ok) = ok {
                set(&ok, "disabled", false);
            }
        });
    });
    let box_ = el("div", "");
    add(&box_, &[&text("p", "", "File acuan, dibaca model di semua chat folder ini"), &list, &choose, &picker, &error]);
    (attached, box_)
}
fn draw_folder_files(list: &HtmlElement, files: Attached) {
    let chips: Vec<HtmlElement> = files.borrow().iter().enumerate().map(|(i, f)| {
        let (files, target) = (files.clone(), list.clone());
        let remove = Box::new(move || {
            if i < files.borrow().len() {
                files.borrow_mut().remove(i);
            }
            draw_folder_files(&target, files.clone());
        });
        file_chip(str_of(f, "name"), None, Some(remove))
    }).collect();
    fill(list, &chips);
}

fn folder_menu(folder: Value) {
    attempt(async move {
        let name = str_of(&folder, "name").to_string();
        match menu(&name, &[item("edit", "Edit nama, instructions, dan file", false), item("delete", "Delete folder", true)]).await.as_deref() {
            Some("edit") => edit_folder(folder.clone()).await?,
            Some("delete") if confirm_delete(&format!("Delete folder \"{name}\"?"), "Chat di dalamnya tidak ikut deleted, tapi pindah ke Recents.").await => {
                call("DELETE", &format!("/api/folders/{}", str_of(&folder, "id")), None).await?;
                state(|s| {
                    if s.chat["folderId"] == folder["id"] {
                        s.chat["folderId"] = Value::Null;
                    }
                });
                load_library().await?;
                draw_header();
            }
            _ => {}
        }
        Ok(())
    });
}
fn chat_menu(chat: Value) {
    attempt(async move {
        let (id, title) = (str_of(&chat, "id").to_string(), str_of(&chat, "title").to_string());
        let path = format!("/api/chats/{id}");
        let choice = menu(&title, &[item("rename", "Rename", false), item("move", "Pindah ke folder", false), item("delete", "Delete chat", true)]).await;
        let mut change = None;
        match choice.as_deref() {
            Some("rename") => {
                let name = field("input", &title, 120);
                attr(&name, "required", "");
                if dialog(&[heading("Rename chat"), labelled("Judul", &name), actions("Save", false)]).await.is_some() {
                    change = Some(json!({ "title": value_of(&name) }));
                }
            }
            Some("move") => {
                let select = el("select", "");
                let mut options = vec![(String::new(), "Tanpa folder".to_string())];
                options.extend(state(|s| s.folders.iter().map(|f| (str_of(f, "id").into(), str_of(f, "name").into())).collect::<Vec<_>>()));
                for (value, label) in options {
                    let option = text("option", "", &label);
                    attr(&option, "value", &value);
                    add(&select, &[&option]);
                }
                set(&select, "value", str_of(&chat, "folderId"));
                if dialog(&[heading("Pindah ke folder"), labelled("Folder", &select), actions("Pindah", false)]).await.is_some() {
                    let folder = Some(value_of(&select)).filter(|v| !v.is_empty());
                    change = Some(json!({ "folderId": folder }));
                }
            }
            _ => {}
        }
        if let Some(change) = change {
            call("PATCH", &path, Some(&change)).await?;
            if chat_id().as_deref() == Some(&id) {
                state(|s| {
                    for (key, value) in change.as_object().into_iter().flatten() {
                        s.chat[key.as_str()] = value.clone();
                    }
                });
            }
        }
        if choice.as_deref() == Some("delete") && confirm_delete(&format!("Delete \"{title}\"?"), "Chat ini hilang permanen.").await {
            call("DELETE", &path, None).await?;
            if chat_id().as_deref() == Some(&id) {
                new_chat(Value::Null);
            }
        }
        load_library().await?;
        draw_header();
        Ok(())
    });
}

// "qwen3.8-9b-distill-..." becomes "Qwen3.8 9B"; other names are shown as they are.
fn short_model(id: &str) -> String {
    let name = id.rsplit('/').next().unwrap_or(id);
    let mut parts = name.split('-');
    let family = parts.next().unwrap_or_default();
    let size = parts.find(|p| p.len() > 1 && p.ends_with(['b', 'B']) && p[..p.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.'));
    match size {
        Some(size) => {
            let mut letters = family.chars();
            let family: String = letters.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(letters).collect();
            format!("{family} {}", size.to_ascii_uppercase())
        }
        None => name.to_string(),
    }
}

async fn pick_model() -> Result<(), Error> {
    let data = call("GET", "/api/models", None).await?;
    let current = str_of(&data, "current");
    let items: Vec<_> = data["models"].as_array().into_iter().flatten().map(|m| {
        let id = str_of(m, "id");
        let mark = if id == current { "✓ " } else { "" };
        let note = if m["images"] == true { "" } else { " (tanpa gambar)" };
        item(id, &format!("{mark}{id}{note}"), false)
    }).collect();
    let Some(id) = menu("Pilih model", &items).await.filter(|id| id != current) else { return Ok(()) };
    call("POST", "/api/model", Some(&json!({ "id": id }))).await?;
    check_status().await;
    Ok(())
}

async fn change_password() -> Result<(), Error> {
    let secret = |autocomplete: &str| {
        let node = field("input", "", 200);
        attr(&node, "type", "password");
        attr(&node, "autocomplete", autocomplete);
        attr(&node, "required", "");
        node
    };
    let (current, next, again) = (secret("current-password"), secret("new-password"), secret("new-password"));
    let error = el("p", "error");
    attr(&error, "role", "alert");
    // The dialog opens again with the reason until it works or is cancelled.
    loop {
        let content = [heading("Ganti password"), labelled("Password lama", &current), labelled("Password baru (minimal 12 karakter)", &next),
            labelled("Ulangi password baru", &again), error.clone(), actions("Simpan", false)];
        if dialog(&content).await.is_none() {
            return Ok(());
        }
        if value_of(&next) != value_of(&again) {
            error.set_text_content(Some("Password baru tidak sama."));
            continue;
        }
        match call("POST", "/api/password", Some(&json!({ "current": value_of(&current), "password": value_of(&next) }))).await {
            Ok(data) => {
                save(TOKEN, data["token"].as_str());
                let row = el("div", "act");
                let ok = text("button", "primary", "OK");
                attr(&ok, "value", "ok");
                add(&row, &[&ok]);
                dialog(&[heading("Password sudah diganti"), text("p", "", "Device lain sudah logout. Login lagi di sana dengan password baru."), row]).await;
                return Ok(());
            }
            Err(Error::Offline(message) | Error::Refused(message)) if store(TOKEN).is_some() => error.set_text_content(Some(&message)),
            Err(_) => return Ok(()),
        }
    }
}
async fn account() -> Result<(), Error> {
    let choice = menu("Account", &[item("skills", "Skills", false), item("password", "Ganti password", false), item("one", "Logout di device ini", false), item("all", "Logout semua device", true)]).await;
    match choice.as_deref() {
        Some("skills") => manage_skills().await,
        Some("password") => change_password().await,
        Some(which) => {
            call("POST", "/api/logout", Some(&json!({ "all": which == "all" }))).await?;
            save(TOKEN, None);
            show_login();
            Ok(())
        }
        None => Ok(()),
    }
}
// A button that closes the dialog with a value, for choices that are not the default on Enter.
fn closing(class: &str, label: &str, value: &'static str) -> HtmlElement {
    let node = button(class, label);
    click(&node, move || dialog_box().close_with_return_value(value));
    node
}

// ---------- skills ----------
const MODES: [(&str, &str); 3] = [("auto", "Otomatis"), ("always", "Selalu"), ("off", "Off")];

async fn manage_skills() -> Result<(), Error> {
    let error = el("p", "error");
    attr(&error, "role", "alert");
    loop {
        let skills = state(|s| s.skills.clone());
        let list = el("div", "skills");
        for skill in &skills {
            let id = str_of(skill, "id").to_string();
            let open = el("button", "");
            attr(&open, "value", &id);
            add(&open, &[&text("b", "", str_of(skill, "name")), &text("small", "", str_of(skill, "about"))]);
            let mode = el("select", str_of(skill, "mode"));
            attr(&mode, "aria-label", &format!("Mode {}", str_of(skill, "name")));
            for (value, label) in MODES {
                let option = text("option", "", label);
                attr(&option, "value", value);
                add(&mode, &[&option]);
            }
            set(&mode, "value", str_of(skill, "mode"));
            let (node, message) = (mode.clone(), error.clone());
            on(&mode, "change", move |_: Event| {
                let (node, message, path) = (node.clone(), message.clone(), format!("/api/skills/{id}"));
                spawn_local(async move {
                    let mode = value_of(&node);
                    match call("PATCH", &path, Some(&json!({ "mode": mode }))).await {
                        Ok(_) => {
                            node.set_class_name(&mode);
                            message.set_text_content(None);
                            let _ = load_library().await;
                        }
                        Err(Error::Offline(reason) | Error::Refused(reason)) => message.set_text_content(Some(&reason)),
                        Err(Error::Aborted) => {}
                    }
                });
            });
            let row = el("div", "skill");
            add(&row, &[&open, &mode]);
            add(&list, &[&row]);
        }
        if skills.is_empty() {
            add(&list, &[&text("p", "", "Belum ada skill. Upload file SKILL.md atau tulis sendiri.")]);
        }
        let picker = el("input", "");
        attr(&picker, "type", "file");
        attr(&picker, "multiple", "");
        attr(&picker, "accept", ".md,.txt");
        attr(&picker, "aria-label", "Upload SKILL.md");
        picker.set_hidden(true);
        let (node, message) = (picker.clone(), error.clone());
        on(&picker, "change", move |_: Event| {
            let files = file_list(node.unchecked_ref::<HtmlInputElement>().files());
            let message = message.clone();
            spawn_local(async move {
                message.set_text_content(None);
                let mut problems = Vec::new();
                for file in files {
                    let name = file.name();
                    let Some(content) = JsFuture::from(file.text()).await.ok().and_then(|t| t.as_string()) else { continue };
                    if let Err(Error::Offline(reason) | Error::Refused(reason)) = call("POST", "/api/skills", Some(&json!({ "file": content, "filename": name }))).await {
                        problems.push(format!("{name}: {reason}"));
                    }
                }
                message.set_text_content(Some(&problems.join(" ")));
                let _ = load_library().await;
                dialog_box().close_with_return_value("again");
            });
        });
        let row = el("div", "act");
        let upload = button("", "Upload SKILL.md");
        add(&row, &[&picker, &upload]);
        click(&upload, move || picker.click());
        let new = text("button", "primary", "+ Tambah");
        attr(&new, "value", "new");
        add(&row, &[&new]);
        let head = el("div", "head");
        let close = icon_button("icon", "Tutup", "x");
        click(&close, || dialog_box().close());
        add(&head, &[&heading("Skills"), &close]);
        let note = text("p", "", "Otomatis: model yang pilih, maksimal satu per pesan. Selalu: ikut di semua chat.");
        let Some(choice) = dialog(&[head, note, list, error.clone(), row]).await else { break };
        if choice == "again" {
            continue;
        }
        error.set_text_content(None);
        let skill = if choice == "new" { Value::Null } else { call("GET", &format!("/api/skills/{choice}"), None).await? };
        edit_skill(skill).await?;
        load_library().await?;
    }
    draw();
    Ok(())
}
// `skill` is Null for a new one.
async fn edit_skill(skill: Value) -> Result<(), Error> {
    let title = field("input", str_of(&skill, "name"), 120);
    attr(&title, "required", "");
    let about = field("textarea", str_of(&skill, "about"), 2000);
    attr(&about, "placeholder", "Contoh: Saat user minta review atau check PRD.");
    about.set_class_name("low");
    let body = field("textarea", str_of(&skill, "body"), 30000);
    attr(&body, "required", "");
    let size = text("p", "", "");
    // The same estimate as the server.
    let measure = {
        let (body, size) = (body.clone(), size.clone());
        move || size.set_text_content(Some(&format!("±{} token setiap kali dipakai", compact(office::tokens(&value_of(&body)) as i64))))
    };
    measure();
    on(&body, "input", move |_: Event| measure());
    let mode = Rc::new(RefCell::new(skill["mode"].as_str().unwrap_or("auto").to_string()));
    let choice = el("div", "choice");
    attr(&choice, "role", "group");
    attr(&choice, "aria-label", "Mode");
    for (value, label) in MODES {
        let node = button("", label);
        attr(&node, "aria-pressed", &(*mode.borrow() == value).to_string());
        let (mode, group, own) = (mode.clone(), choice.clone(), node.clone());
        click(&node, move || {
            *mode.borrow_mut() = value.into();
            for other in all(&group, "button") {
                attr(&other, "aria-pressed", "false");
            }
            attr(&own, "aria-pressed", "true");
        });
        add(&choice, &[&node]);
    }
    let error = el("p", "error");
    attr(&error, "role", "alert");
    let old = skill["id"].as_str().map(|id| format!("/api/skills/{id}"));
    loop {
        let row = actions("Save", false);
        if old.is_some() {
            let _ = row.prepend_with_node_1(&closing("danger", "Delete", "delete"));
        }
        let content = [heading(if old.is_some() { "Edit skill" } else { "Skill baru" }), labelled("Nama", &title), labelled("Kapan dipakai (ini yang dibaca model untuk memilih)", &about),
            labelled("Instruksi", &body), choice.clone(), size.clone(), error.clone(), row];
        let result = match (dialog(&content).await.as_deref(), &old) {
            (Some("delete"), Some(path)) => {
                if !confirm_delete(&format!("Delete skill \"{}\"?", str_of(&skill, "name")), "Jawaban yang sudah ada tidak berubah.").await {
                    continue;
                }
                call("DELETE", path, None).await
            }
            (Some(_), path) => {
                let change = json!({ "name": value_of(&title), "about": value_of(&about), "body": value_of(&body), "mode": *mode.borrow() });
                call(if path.is_some() { "PATCH" } else { "POST" }, path.as_deref().unwrap_or("/api/skills"), Some(&change)).await
            }
            (None, _) => return Ok(()),
        };
        // A refusal keeps the form open, so nothing typed is lost.
        match result {
            Ok(_) => return Ok(()),
            Err(Error::Offline(reason) | Error::Refused(reason)) if store(TOKEN).is_some() => error.set_text_content(Some(&reason)),
            Err(error) => return Err(error),
        }
    }
}
// Above the newest answer: which skill was used, and a way to answer again with another one.
fn skill_label(message: &Value, change: bool) -> Option<HtmlElement> {
    let used = message["skill"]["name"].as_str();
    let label = format!("✦ Skill: {}", used.unwrap_or("tidak ada"));
    let skills: Vec<Value> = state(|s| s.skills.iter().filter(|k| k["mode"] == "auto").cloned().collect());
    if !change || skills.is_empty() {
        return used.map(|_| text("span", "skill-label", &label));
    }
    let node = button("skill-label", &format!("{label} ▾"));
    attr(&node, "title", "Ganti skill dan jawab ulang");
    let (id, current) = (message["id"].clone(), message["skill"]["id"].as_str().map(String::from));
    click(&node, move || {
        let (id, current, skills) = (id.clone(), current.clone(), skills.clone());
        attempt(async move {
            let mark = |on: bool| if on { "✓ " } else { "" };
            let mut items: Vec<_> = skills.iter().map(|s| item(str_of(s, "id"), &format!("{}{}", mark(current.as_deref() == s["id"].as_str()), str_of(s, "name")), false)).collect();
            items.push(item("none", &format!("{}Tanpa skill", mark(current.is_none())), false));
            if let Some(choice) = menu("Jawab ulang dengan skill", &items).await {
                submit(json!({ "from": id, "skill": Some(choice).filter(|c| c != "none") }));
            }
            Ok(())
        });
    });
    Some(node)
}

fn drawer(open: bool) {
    let body = document().body().expect("body");
    let _ = body.class_list().toggle_with_force("drawer", open);
}

// ---------- messages ----------
// Some model builds write their reasoning inside the answer as <think>...</think>.
fn split_think(text: &str, think: &str) -> (String, String) {
    let (mut text, mut think) = (text.to_string(), think.to_string());
    if let Some(end) = text.find("</think>") {
        think.push_str(&text[..end].replacen("<think>", "", 1));
        text = text[end + 8..].to_string();
    } else if text.trim_start().starts_with("<think>") {
        think.push_str(&text.replacen("<think>", "", 1));
        text.clear();
    }
    (text.trim().to_string(), think.trim().to_string())
}

fn copy(content: String, target: HtmlElement) {
    spawn_local(async move {
        let _ = JsFuture::from(window().navigator().clipboard().write_text(&content)).await;
        target.set_text_content(Some("Copied"));
        later(2000, move || target.set_text_content(Some("Copy")));
    });
}
fn copy_button(content: String) -> HtmlElement {
    let node = button("", "Copy");
    let target = node.clone();
    click(&node, move || copy(content.clone(), target.clone()));
    node
}
fn answer_body(source: &str) -> HtmlElement {
    let body = el("div", "body");
    body.set_inner_html(&markdown::render(source));
    body
}
fn all(parent: &HtmlElement, selector: &str) -> Vec<HtmlElement> {
    let found = parent.query_selector_all(selector).expect("selector");
    (0..found.length()).filter_map(|i| found.item(i)).map(JsCast::unchecked_into).collect()
}
fn formatted(source: &str) -> HtmlElement {
    let body = answer_body(source);
    for link in all(&body, "a") {
        attr(&link, "target", "_blank");
        attr(&link, "rel", "noopener noreferrer");
    }
    for pre in all(&body, "pre") {
        let code = pre.text_content().unwrap_or_default();
        let wrap = el("div", "code");
        let _ = pre.replace_with_with_node_1(&wrap);
        let node = copy_button(code);
        attr(&node, "aria-label", "Copy kode");
        add(&wrap, &[&node, &pre]);
    }
    body
}

// Saves one answer as a file on this device.
async fn download(content: String) -> Result<(), Error> {
    let Some(kind) = menu("Download jawaban", &[item("docx", "Word (.docx)", false), item("md", "Markdown (.md)", false)]).await else { return Ok(()) };
    let (bytes, mime) = if kind == "docx" {
        (docx::write(&answer_body(&content)), "application/vnd.openxmlformats-officedocument.wordprocessingml.document")
    } else {
        (content.into_bytes(), "text/markdown")
    };
    let options = web_sys::BlobPropertyBag::new();
    options.set_type(mime);
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice()));
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options) else { return Ok(()) };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else { return Ok(()) };
    let mut title = state(|s| str_of(&s.chat, "title").to_string());
    if let Some((stem, end)) = title.rsplit_once('.') {
        if files::DOCUMENTS.iter().chain(&["jpg", "jpeg", "png"]).any(|d| end.eq_ignore_ascii_case(d)) {
            title = stem.to_string();
        }
    }
    let title: String = title.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let title = if title.trim().is_empty() { "jawaban" } else { title.trim() };
    let link = el("a", "");
    attr(&link, "href", &url);
    attr(&link, "download", &format!("{title}.{kind}"));
    link.click();
    later(60000, move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    Ok(())
}

fn file_chip(label: &str, thumb: Option<&str>, remove: Option<Box<dyn FnMut()>>) -> HtmlElement {
    let chip = el("span", "chip");
    match thumb {
        Some(source) => {
            let img = el("img", "");
            attr(&img, "src", source);
            attr(&img, "alt", "");
            add(&chip, &[&img]);
        }
        None => add(&chip, &[&icon("file", "")]),
    }
    add(&chip, &[&text("span", "", label)]);
    if let Some(mut remove) = remove {
        let node = icon_button("", &format!("Remove {label}"), "x");
        click(&node, move || remove());
        add(&chip, &[&node]);
    }
    chip
}

fn answer_parts(text_: &str, think: &str, error: &str, live: Option<bool>) -> Vec<HtmlElement> {
    let (content, thought) = split_think(text_, think);
    let mut parts = Vec::new();
    if !thought.is_empty() {
        let details = el("details", "think");
        if live == Some(true) {
            attr(&details, "open", "");
        }
        if live.is_some() {
            let node = details.clone();
            on(&details, "toggle", move |_: Event| {
                let open = prop(&node, "open") == JsValue::TRUE;
                state(|s| {
                    if let Some(answer) = &mut s.answer {
                        answer.think_open = open;
                    }
                });
            });
        }
        let summary = text("summary", "", if live.is_some() && content.is_empty() { "VION sedang berpikir..." } else { "Proses berpikir" });
        add(&details, &[&summary, &text("div", "", &thought)]);
        parts.push(details);
    }
    if !content.is_empty() {
        parts.push(formatted(&content));
    }
    if live.is_some() && content.is_empty() {
        let wait = el("span", "wait");
        attr(&wait, "role", "img");
        attr(&wait, "aria-label", "VION sedang menjawab");
        parts.push(wait);
    }
    if !error.is_empty() {
        parts.push(text("p", "error", error));
    }
    if live.is_none() && content.is_empty() && error.is_empty() {
        parts.push(text("p", "hint", "Jawaban dihentikan."));
    }
    parts
}

fn message_node(message: &Value, last: bool) -> HtmlElement {
    let tools = el("div", "tools");
    let id = message["id"].as_i64().unwrap_or_default();
    let raw = str_of(message, "content");
    let (content, _) = split_think(raw, "");
    let assistant = str_of(message, "role") == "assistant";
    if !content.is_empty() {
        add(&tools, &[&copy_button(content.clone())]);
        if assistant {
            let node = button("", "Download");
            let content = content.clone();
            click(&node, move || attempt(download(content.clone())));
            add(&tools, &[&node]);
        }
    }
    if !assistant {
        if !running() {
            let node = button("", "Edit");
            let content = raw.to_string();
            click(&node, move || {
                state(|s| s.editing = Some(id));
                input().set_value(&content);
                draw_files();
                grow();
                let _ = input().focus();
            });
            add(&tools, &[&node]);
        }
        let article = el("article", "msg user");
        let chips = el("div", "");
        for file in message["files"].as_array().into_iter().flatten() {
            add(&chips, &[&file_chip(str_of(file, "name"), file["thumb"].as_str(), None)]);
        }
        add(&article, &[&chips]);
        if !raw.is_empty() {
            add(&article, &[&text("div", "body", raw)]);
        }
        add(&article, &[&tools]);
        return article;
    }
    if last && !running() {
        let node = button("", "Retry");
        // A skill chosen by hand stays; otherwise the model chooses again.
        let mut again = json!({ "from": id });
        if message["skill"]["manual"] == true {
            again["skill"] = message["skill"]["id"].clone();
        }
        click(&node, move || submit(again.clone()));
        add(&tools, &[&node]);
    }
    let article = el("article", "msg assistant");
    if let Some(label) = skill_label(message, last && !running()) {
        add(&article, &[&label]);
    }
    for part in answer_parts(raw, str_of(message, "think"), str_of(message, "error"), None) {
        add(&article, &[&part]);
    }
    if let Some(line) = speed(message) {
        add(&article, &[&text("p", "speed", &line)]);
    }
    add(&article, &[&tools]);
    article
}
// "12,4 dtk · 68 token/dtk · 843 token". Answers from before this was measured have none.
fn speed(message: &Value) -> Option<String> {
    let number = |key: &str| message[key].as_i64().unwrap_or(0);
    let (total, write, tokens) = (number("totalMs"), number("writeMs"), number("tokens"));
    if total == 0 {
        return None;
    }
    let mut line = match total {
        ..60_000 => format!("{:.1} dtk", total as f64 / 1000.0).replace('.', ","),
        _ => format!("{} mnt {} dtk", total / 60_000, total % 60_000 / 1000),
    };
    if tokens > 0 && write > 0 {
        line.push_str(&format!(" · {} token/dtk", (tokens * 1000 + write / 2) / write));
    }
    if tokens > 0 {
        line.push_str(&format!(" · {tokens} token"));
    }
    Some(line)
}

// The prompt library: starting points for daily use, edited by the owner.
fn starters() -> HtmlElement {
    let row = el("div", "starters");
    for prompt in state(|s| s.prompts.clone()) {
        let node = button("", str_of(&prompt, "title"));
        click(&node, move || {
            input().set_value(str_of(&prompt, "text"));
            grow();
            if prompt["pick"] == true {
                get("picker").click();
            } else {
                let _ = input().focus();
            }
        });
        add(&row, &[&node]);
    }
    let manage = button("manage", "Atur prompt");
    click(&manage, || attempt(manage_prompts()));
    add(&row, &[&manage]);
    row
}
async fn save_prompts(list: Vec<Value>) -> Result<(), Error> {
    call("POST", "/api/prompts", Some(&json!({ "prompts": list }))).await?;
    load_library().await?;
    draw();
    Ok(())
}
async fn manage_prompts() -> Result<(), Error> {
    let mut list = state(|s| s.prompts.clone());
    let mut items: Vec<_> = list.iter().enumerate().map(|(i, p)| item(&i.to_string(), str_of(p, "title"), false)).collect();
    items.push(item("new", "+ Prompt baru", false));
    let Some(choice) = menu("Atur prompt", &items).await else { return Ok(()) };
    let index = choice.parse::<usize>().ok().filter(|i| *i < list.len());
    let old = index.map_or(Value::Null, |i| list[i].clone());
    let title = field("input", str_of(&old, "title"), 60);
    attr(&title, "required", "");
    let content = field("textarea", str_of(&old, "text"), 4000);
    attr(&content, "required", "");
    let pick = el("input", "");
    attr(&pick, "type", "checkbox");
    set(&pick, "checked", old["pick"] == true);
    let check = el("label", "row-check");
    add(&check, &[&pick, &text("span", "", "Langsung pilih file")]);
    let row = actions("Save", false);
    if index.is_some() {
        let _ = row.prepend_with_node_1(&closing("danger", "Delete", "delete"));
    }
    let head = if index.is_some() { "Edit prompt" } else { "Prompt baru" };
    let answer = dialog(&[heading(head), labelled("Judul tombol", &title), labelled("Isi prompt", &content), check, row]).await;
    let new = json!({ "title": value_of(&title), "text": value_of(&content), "pick": prop(&pick, "checked") == JsValue::TRUE });
    match (answer.as_deref(), index) {
        (Some("ok"), Some(i)) => list[i] = new,
        (Some("ok"), None) => list.push(new),
        (Some("delete"), Some(i)) => {
            list.remove(i);
        }
        _ => return Ok(()),
    }
    save_prompts(list).await
}
fn folder_name() -> Option<String> {
    state(|s| s.folders.iter().find(|f| f["id"] == s.chat["folderId"]).map(|f| str_of(f, "name").to_string()))
}
fn draw_header() {
    get("crumb").set_text_content(folder_name().as_deref());
    let title = state(|s| str_of(&s.chat, "title").to_string());
    get("title").set_text_content(Some(&title));
    get("chat-menu").set_hidden(chat_id().is_none());
    draw_context();
}

// 950 -> "950", 12_300 -> "12k"
fn compact(n: i64) -> String {
    match n {
        ..1000 => n.to_string(),
        1000..10_000 => format!("{:.1}k", n as f64 / 1000.0),
        _ => format!("{}k", (n + 500) / 1000),
    }
}
fn percent(part: i64, whole: i64) -> String {
    let value = part as f64 * 100.0 / whole.max(1) as f64;
    if value > 0.0 && value < 1.0 { "<1%".into() } else { format!("{value:.0}%") }
}
fn styled(tag: &str, class: &str, style: &str) -> HtmlElement {
    let node = el(tag, class);
    attr(&node, "style", style);
    node
}
fn panel_open() -> bool {
    store(PANEL).as_deref() == Some("open")
}
fn show_panel(open: bool) {
    save(PANEL, Some(if open { "open" } else { "closed" }));
    draw_context();
}

// The button in the header and, when open, the panel with what fills the model's context.
fn draw_context() {
    const SESSION: [(&str, &str, &str); 4] = [("documents", "Dokumen", "k3"), ("images", "Gambar", "k4"), ("user", "Pesan kamu", "k6"), ("assistant", "Jawaban", "k7")];
    const SETUP: [(&str, &str, &str); 4] = [("system", "System", "k1"), ("skills", "Skills", "k8"), ("instructions", "Instructions folder", "k2"), ("folderFiles", "File folder", "k5")];
    let context = state(|s| s.chat["context"].clone());
    let (toggle, panel) = (get("context-button"), get("context"));
    let open = panel_open() && !context.is_null();
    toggle.set_hidden(context.is_null());
    panel.set_hidden(!open);
    attr(&toggle, "aria-expanded", &open.to_string());
    let _ = get("app").class_list().toggle_with_force("with-context", open);
    if context.is_null() {
        return;
    }
    let turns: Vec<i64> = context["turns"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let limit = context["limit"].as_i64().unwrap_or(1).max(1);
    // LM Studio's own count of the last answer when there is one, else our estimate.
    let used = turns.last().copied().unwrap_or_else(|| context["estimate"].as_i64().unwrap_or(0));
    let ring = || styled("span", "ring", &format!("--used: {}%", used * 100 / limit));
    fill(&toggle, &[ring(), text("span", "", &percent(used, limit))]);
    if !open {
        return;
    }
    let head = el("header", "");
    let close = icon_button("icon", "Tutup context", "x");
    click(&close, || show_panel(false));
    add(&head, &[&text("h3", "", "Context"), &close]);
    let total = el("div", "total");
    add(&total, &[&ring(), &text("strong", "", &percent(used, limit)), &text("span", "", &format!("{} / {}", compact(used), compact(limit)))]);
    let source = if turns.is_empty() { "Total masih perkiraan." } else { "Total dari hitungan LM Studio, rincian perkiraan." };
    let estimate = context["estimate"].as_i64().unwrap_or(0);
    let stack = el("div", "stack");
    let mut nodes = vec![head, total, stack.clone(), text("p", "hint", source)];
    // One box per group, as wide as its share; the biggest first.
    let part = |key: &str| context["parts"][key].as_i64().unwrap_or(0);
    let mut tiles = [("Skills", part("skills"), "k8"), ("Dokumen", part("documents"), "k3"), ("Folder", part("folderFiles") + part("instructions"), "k5"),
        ("Chat", part("user") + part("assistant"), "k6"), ("Gambar", part("images"), "k4"), ("System", part("system"), "k1")];
    tiles.sort_by_key(|t| std::cmp::Reverse(t.1));
    // Small groups share one box, so every label stays readable.
    let (mut shown, small): (Vec<_>, Vec<_>) = tiles.iter().copied().filter(|t| t.1 > 0).partition(|t| t.1 * 100 >= estimate * 8);
    let rest: i64 = small.iter().map(|t| t.1).sum();
    if rest > 0 {
        shown.push(("Lain", rest, "k1"));
    }
    let boxes = el("div", "tiles");
    for (label, tokens, color) in &shown {
        let tile = styled("div", "tile", &format!("flex-grow: {tokens}"));
        attr(&tile, "title", &format!("{label}: {tokens} token"));
        add(&tile, &[&el("i", color), &text("span", "", label), &text("b", "", &percent(*tokens, estimate))]);
        add(&boxes, &[&tile]);
    }
    let used_title = el("h4", "");
    add(&used_title, &[&text("span", "", "Context used")]);
    nodes.extend([used_title, boxes]);
    if !turns.is_empty() {
        let totals = state(|s| s.chart_total);
        // What each answer added; a shorter context (an edited chat) counts as nothing.
        let added: Vec<i64> = turns.iter().enumerate().map(|(i, t)| if i == 0 { *t } else { (t - turns[i - 1]).max(0) }).collect();
        let values = if totals { &turns } else { &added };
        let group = el("h4", "");
        let choice = el("span", "choice");
        for (label, wanted) in [("Added", false), ("Total", true)] {
            let node = button("", label);
            attr(&node, "aria-pressed", &(totals == wanted).to_string());
            click(&node, move || {
                state(|s| s.chart_total = wanted);
                draw_context();
            });
            add(&choice, &[&node]);
        }
        add(&group, &[&text("span", "", "Added over time"), &choice]);
        // Only the newest answers fit in the panel.
        let first = values.len().saturating_sub(32);
        let top = values[first..].iter().copied().max().unwrap_or(1).max(1);
        let chart = el("div", "chart");
        attr(&chart, "role", "img");
        attr(&chart, "aria-label", &format!("Token per jawaban, total terakhir {}", compact(used)));
        for (i, value) in values.iter().enumerate().skip(first) {
            let bar = styled("i", "", &format!("height: {}%", value * 100 / top));
            attr(&bar, "title", &format!("Jawaban {}: {value} token", i + 1));
            add(&chart, &[&bar]);
        }
        let peak = added.iter().skip(1).copied().max().unwrap_or(0);
        let caption = el("div", "caption");
        add(&caption, &[&text("span", "", &format!("#1 · {}", compact(turns[0]))), &text("span", "", &format!("peak +{}", compact(peak))),
            &text("span", "", &format!("#{} · {}", turns.len(), compact(used)))]);
        nodes.extend([group, chart, caption]);
    }
    for (title, rows) in [("Chat ini", &SESSION[..]), ("Setup", &SETUP[..])] {
        let value = |key: &str| context["parts"][key].as_i64().unwrap_or(0);
        let sum: i64 = rows.iter().map(|r| value(r.0)).sum();
        let group = el("h4", "");
        add(&group, &[&text("span", "", title), &text("span", "", &compact(sum))]);
        nodes.push(group);
        for (key, label, color) in rows {
            let tokens = value(key);
            if tokens == 0 {
                continue;
            }
            add(&stack, &[&styled("i", color, &format!("width: {:.2}%", tokens as f64 * 100.0 / limit as f64))]);
            let row = el("div", "usage");
            let meter = el("em", "");
            add(&meter, &[&styled("u", color, &format!("width: {}%", tokens * 100 / estimate.max(1)))]);
            add(&row, &[&el("i", color), &text("span", "", label), &meter, &text("b", "", &compact(tokens)), &text("span", "", &percent(tokens, estimate))]);
            nodes.push(row);
        }
    }
    fill(&panel, &nodes);
}
fn live_parts() -> Option<Vec<HtmlElement>> {
    let live = state(|s| s.answer.as_ref().map(|a| (a.text.clone(), a.think.clone(), a.think_open, a.skill.clone())));
    live.map(|(content, think, open, skill)| {
        let mut parts = answer_parts(&content, &think, "", Some(open));
        if let Some(label) = skill_label(&json!({ "skill": skill }), false) {
            parts.insert(0, label);
        }
        parts
    })
}
fn draw() {
    draw_header();
    let (messages, from) = state(|s| (s.chat["messages"].as_array().cloned().unwrap_or_default(), s.chat["remembersFrom"].as_i64()));
    let count = messages.len();
    let mut nodes: Vec<HtmlElement> = messages.iter().enumerate().map(|(i, m)| message_node(m, i + 1 == count)).collect();
    if let Some(cut) = messages.iter().position(|m| from.is_some() && m["id"].as_i64() == from).filter(|cut| *cut > 0) {
        let line = text("p", "cut", "Chat sudah panjang: pesan di atas garis ini tidak dibaca lagi oleh model. Ulangi poin penting, atau mulai chat baru.");
        attr(&line, "role", "note");
        nodes.insert(cut, line);
    }
    if let Some(parts) = live_parts() {
        let article = el("article", "msg assistant");
        article.set_id("live");
        for part in parts {
            add(&article, &[&part]);
        }
        nodes.push(article);
    }
    // An empty chat is laid out differently: the message box sits under the heading.
    let _ = get("chat").class_list().toggle_with_force("fresh", nodes.is_empty());
    if nodes.is_empty() {
        let empty = el("div", "empty");
        let title = folder_name().map_or("Mau bahas apa hari ini?".into(), |f| format!("Chat baru di {f}"));
        let used = state(|s| s.folders.iter().find(|f| f["id"] == s.chat["folderId"])
            .map(|f| (f["fileCount"].as_i64().unwrap_or(0), !str_of(f, "instructions").is_empty())));
        let note = match used {
            Some((files, instructions)) if files > 0 || instructions => format!(
                "Chat ini memakai {}{}{} dari folder.",
                if instructions { "instructions" } else { "" },
                if instructions && files > 0 { " dan " } else { "" },
                if files > 0 { format!("{files} file") } else { String::new() }),
            _ => "Model AI di laptop rumah yang menjawab. Tombol + untuk upload gambar, PDF, Word, Excel, PowerPoint atau teks.".into(),
        };
        add(&empty, &[&text("h3", "", &title), &text("p", "", &note), &starters()]);
        nodes.push(empty);
    }
    fill(&get("messages"), &nodes);
    draw_buttons();
}
fn at_end() -> bool {
    let scroll = get("scroll");
    scroll.scroll_height() - scroll.scroll_top() - scroll.client_height() < 80
}
fn to_end() {
    let scroll = get("scroll");
    scroll.set_scroll_top(scroll.scroll_height());
}
// At most one redraw per screen frame while the answer comes in.
fn draw_live() {
    if state(|s| std::mem::replace(&mut s.frame, true)) {
        return;
    }
    let callback = wasm_bindgen::closure::Closure::once_into_js(|| {
        state(|s| s.frame = false);
        let (Some(node), Some(parts)) = (document().get_element_by_id("live"), live_parts()) else { return };
        let follow = at_end();
        fill(&node, &parts);
        if follow {
            to_end();
        }
    });
    let _ = window().request_animation_frame(callback.unchecked_ref());
}

// Shows another chat: late replies for the old one are ignored.
fn switch() -> u32 {
    let (mine, streaming) = state(|s| {
        s.view += 1;
        (s.view, s.streaming.take())
    });
    if let Some(streaming) = streaming {
        streaming.abort();
    }
    mine
}
fn new_chat(folder: Value) {
    switch();
    state(|s| {
        s.chat = blank(folder);
        s.answer = None;
    });
    reset_composer();
    notice("");
    draw();
    draw_library();
    drawer(false);
    if media("(min-width: 801px)") {
        let _ = input().focus();
    }
}
fn open_chat(id: String) {
    attempt(load_chat(id));
}
async fn load_chat(id: String) -> Result<(), Error> {
    let mine = switch();
    let loaded = call("GET", &format!("/api/chats/{id}"), None).await?;
    if mine != view() {
        return Ok(());
    }
    if chat_id().as_deref() != Some(&id) {
        reset_composer();
    }
    let running = loaded["running"] == true;
    state(|s| {
        s.chat = loaded;
        s.answer = running.then(Live::default);
    });
    draw();
    draw_library();
    drawer(false);
    to_end();
    if running {
        spawn_local(follow(mine, id));
    }
    Ok(())
}

async fn read_stream(mine: u32, id: &str) -> Result<(), Error> {
    let lost = || Error::Offline("Koneksi terputus.".into());
    let controller = AbortController::new().map_err(|_| lost())?;
    let signal = controller.signal();
    state(|s| s.streaming = Some(controller));
    let response = api::send("GET", &format!("/api/chats/{id}/stream"), None, Some(&signal)).await?;
    let reader: web_sys::ReadableStreamDefaultReader = response.body().ok_or_else(lost)?.get_reader().unchecked_into();
    state(|s| {
        let think_open = s.answer.as_ref().is_some_and(|a| a.think_open);
        s.answer = Some(Live { think_open, ..Live::default() });
    });
    let mut buffer: Vec<u8> = Vec::new();
    let mut done = false;
    while !done {
        let part = JsFuture::from(reader.read()).await.map_err(|_| if signal.aborted() { Error::Aborted } else { lost() })?;
        if prop(&part, "done") == JsValue::TRUE {
            return Err(lost());
        }
        buffer.extend(js_sys::Uint8Array::new(&prop(&part, "value")).to_vec());
        while let Some(end) = buffer.windows(2).position(|w| w == b"\n\n") {
            let event: Vec<u8> = buffer.drain(..end + 2).collect();
            let event = String::from_utf8_lossy(&event);
            let Some(data) = event.strip_prefix("data: ") else { continue };
            let data: Value = serde_json::from_str(data.trim()).map_err(|_| lost())?;
            if data["done"] == true {
                done = true;
                break;
            }
            if mine == view() {
                state(|s| {
                    if let Some(answer) = &mut s.answer {
                        answer.text.push_str(str_of(&data, "text"));
                        answer.think.push_str(str_of(&data, "think"));
                        if !data["skill"].is_null() {
                            answer.skill = data["skill"].clone();
                        }
                    }
                });
            }
        }
        if mine != view() {
            return Err(Error::Aborted);
        }
        draw_live();
    }
    let follow = at_end();
    let loaded = call("GET", &format!("/api/chats/{id}"), None).await?;
    if mine != view() {
        return Err(Error::Aborted);
    }
    state(|s| {
        s.chat = loaded;
        s.answer = None;
    });
    draw();
    if follow {
        to_end();
    }
    load_library().await
}
// Shows the answer live. If the phone loses signal, VION keeps writing and we reconnect.
async fn follow(mine: u32, id: String) {
    let result = read_stream(mine, &id).await;
    if mine != view() || matches!(result, Ok(()) | Err(Error::Aborted)) {
        return;
    }
    notice("Koneksi terputus. Mencoba lagi, VION tetap lanjut menjawab.");
    later(3000, move || {
        if mine == view() {
            open_chat(id);
        }
    });
}

// ---------- composer ----------
fn grow() {
    let field = input();
    let style = field.style();
    let _ = style.set_property("height", "auto");
    let _ = style.set_property("height", &format!("{}px", field.scroll_height().min(200)));
    draw_buttons();
}
fn draw_buttons() {
    let empty = input().value().trim().is_empty();
    let (running, blocked) = state(|s| (s.chat["running"] == true, s.reading > 0 || (empty && s.files.is_empty() && s.editing.is_none())));
    let send = get("send");
    set(&send, "disabled", !running && blocked);
    attr(&send, "aria-label", if running { "Stop" } else { "Kirim" });
    fill(&send, &[icon(if running { "stop" } else { "send" }, "")]);
}
fn draw_files() {
    let (files, reading, editing) = state(|s| (s.files.clone(), s.reading, s.editing.is_some()));
    let mut chips: Vec<HtmlElement> = files.into_iter().enumerate().map(|(i, f)| {
        let remove = Box::new(move || {
            state(|s| {
                if i < s.files.len() {
                    s.files.remove(i);
                }
            });
            draw_files();
        });
        file_chip(str_of(&f, "name"), f["thumb"].as_str(), Some(remove))
    }).collect();
    if reading > 0 {
        chips.insert(0, file_chip("Membaca file...", None, None));
    }
    if editing {
        chips.insert(0, file_chip("Edit pesan", None, Some(Box::new(reset_composer))));
    }
    fill(&get("files"), &chips);
    draw_buttons();
}
fn reset_composer() {
    state(|s| {
        s.files.clear();
        s.editing = None;
    });
    input().set_value("");
    draw_files();
    grow();
}
fn thinking() -> bool {
    get("think").get_attribute("aria-pressed").as_deref() == Some("true")
}

fn show_think(on: bool) {
    attr(&get("think"), "aria-pressed", &on.to_string());
    get("think").set_text_content(Some(if on { "Think: on" } else { "Think: off" }));
}

async fn deliver(mut body: Value) -> Result<(), Error> {
    let mine = view();
    if chat_id().is_none() {
        let source = body["content"].as_str().filter(|c| !c.is_empty())
            .or_else(|| body["files"][0]["name"].as_str()).unwrap_or("Chat baru");
        let title: String = source.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        let folder = state(|s| s.chat["folderId"].clone());
        let created = call("POST", "/api/chats", Some(&json!({ "title": title, "folderId": folder }))).await?;
        if mine != view() {
            return Ok(());
        }
        state(|s| {
            s.chat["id"] = created["id"].clone();
            s.chat["title"] = json!(title);
        });
    }
    let id = chat_id().unwrap_or_default();
    body["think"] = json!(thinking());
    call("POST", &format!("/api/chats/{id}/send"), Some(&body)).await?;
    if mine != view() {
        return Ok(());
    }
    if body.get("content").is_some() {
        reset_composer();
    }
    load_chat(id).await?;
    load_library().await
}
// Sends one message at a time.
fn submit(body: Value) {
    if state(|s| std::mem::replace(&mut s.sending, true)) {
        return;
    }
    notice("");
    spawn_local(async move {
        if let Err(error) = deliver(body).await {
            report(error);
        }
        state(|s| s.sending = false);
    });
}
fn compose() {
    if running() {
        let id = chat_id().unwrap_or_default();
        attempt(async move { call("POST", &format!("/api/chats/{id}/stop"), Some(&json!({}))).await.map(|_| ()) });
        return;
    }
    if prop(&get("send"), "disabled") == JsValue::TRUE {
        return;
    }
    let content = input().value().trim().to_string();
    let body = state(|s| {
        let mut body = json!({ "content": content, "files": s.files });
        if let Some(id) = s.editing {
            body["from"] = json!(id);
        }
        body
    });
    submit(body);
}

fn add_files(list: Vec<web_sys::File>) {
    notice("");
    let mine = view();
    spawn_local(async move {
        for file in list {
            state(|s| s.reading += 1);
            draw_files();
            match files::read(file).await {
                Ok((attachment, note)) => {
                    if mine == view() {
                        state(|s| s.files.push(attachment));
                    }
                    if let Some(note) = note {
                        notice(&note);
                    }
                }
                Err(message) => notice(&message),
            }
            state(|s| s.reading -= 1);
            draw_files();
        }
    });
}
fn file_list(list: Option<web_sys::FileList>) -> Vec<web_sys::File> {
    list.map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect()).unwrap_or_default()
}

// ---------- start ----------
async fn check_status() {
    if get("app").hidden() || document().hidden() {
        return;
    }
    match call("GET", "/api/status", None).await {
        Ok(status) => {
            let model = status["model"].as_str().unwrap_or_default();
            get("model").set_text_content(Some(&short_model(model)));
            attr(&get("model"), "title", model);
            let online = status["online"] == true;
            set_status(if online { "ok" } else { "bad" }, if online { "Laptop online" } else { "LM Studio belum jalan" });
        }
        Err(Error::Offline(_)) => set_status("bad", "Laptop offline"),
        Err(_) => {}
    }
}
async fn start() -> Result<(), Error> {
    load_library().await?;
    get("login").set_hidden(true);
    get("app").set_hidden(false);
    new_chat(Value::Null);
    check_status().await;
    Ok(())
}

fn wire() {
    on(&get("login-form"), "submit", |e: Event| {
        e.prevent_default();
        login();
    });
    on(&get("search"), "input", |_: Event| draw_library());
    click(&get("new-chat"), || new_chat(Value::Null));
    click(&get("chat-menu"), || {
        let chat = state(|s| s.chats.iter().find(|c| c["id"] == s.chat["id"]).cloned());
        if let Some(chat) = chat {
            chat_menu(chat);
        }
    });
    click(&get("model"), || attempt(pick_model()));
    click(&get("account"), || attempt(account()));
    click(&get("context-button"), || show_panel(!panel_open()));
    click(&get("open-menu"), || drawer(true));
    click(&get("scrim"), || drawer(false));
    on(&window(), "keydown", |e: KeyboardEvent| {
        if e.key() == "Escape" && !dialog_box().open() {
            drawer(false);
        }
    });
    on(&get("composer"), "submit", |e: Event| {
        e.prevent_default();
        compose();
    });
    show_think(store(THINK).as_deref() == Some("true"));
    click(&get("think"), || {
        let next = (!thinking()).to_string();
        save(THINK, Some(&next));
        show_think(next == "true");
    });
    on(&get("input"), "input", |_: Event| grow());
    on(&get("input"), "keydown", |e: KeyboardEvent| {
        // Enter sends on a keyboard; on a phone it makes a new line.
        if e.key() == "Enter" && !e.shift_key() && !e.is_composing() && media("(pointer: fine)") {
            e.prevent_default();
            if !running() {
                compose();
            }
        }
    });
    click(&get("attach"), || get("picker").click());
    on(&get("picker"), "change", |_: Event| {
        let picker: HtmlInputElement = by("picker");
        let list = file_list(picker.files());
        picker.set_value("");
        add_files(list);
    });
    on(&get("input"), "paste", |e: web_sys::ClipboardEvent| {
        let list = file_list(e.clipboard_data().and_then(|d| d.files()));
        if !list.is_empty() {
            e.prevent_default();
            add_files(list);
        }
    });
    on(&get("chat"), "dragover", |e: Event| e.prevent_default());
    on(&get("chat"), "drop", |e: web_sys::DragEvent| {
        e.prevent_default();
        add_files(file_list(e.data_transfer().and_then(|d| d.files())));
    });
    on(&document(), "visibilitychange", |_: Event| spawn_local(check_status()));
    every(30000, || spawn_local(check_status()));
}

#[wasm_bindgen(start)]
pub fn main() {
    let open = store(OPEN).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    state(|s| {
        s.open_folders = open;
        s.chat = blank(Value::Null);
    });
    wire();
    let host = window().location().hostname().unwrap_or_default();
    if host != "localhost" && host != "127.0.0.1" {
        let _ = window().navigator().service_worker().register("sw.js");
    }
    if store(TOKEN).is_none() {
        show_login();
        return;
    }
    spawn_local(async {
        let Err(error) = start().await else { return };
        if store(TOKEN).is_none() {
            return; // the login page is already showing
        }
        get("app").set_hidden(false);
        draw();
        report(error);
        let timer = std::rc::Rc::new(std::cell::Cell::new(0));
        let own = timer.clone();
        timer.set(every(10000, move || {
            let own = own.clone();
            spawn_local(async move {
                if start().await.is_ok() {
                    window().clear_interval_with_handle(own.get());
                }
            });
        }));
    });
}

#[cfg(test)]
mod tests;
