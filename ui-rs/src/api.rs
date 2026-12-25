// Calls to the server on the laptop.
use crate::dom::*;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortSignal, Headers, Request, RequestInit, Response};

pub const TOKEN: &str = "vion-chat-token";

pub enum Error {
    Offline(String), // the laptop or our server cannot be reached
    Refused(String), // the server answered with a reason
    Aborted,
}

fn base() -> String {
    let host = window().location().hostname().unwrap_or_default();
    if host == "localhost" || host == "127.0.0.1" {
        return String::new();
    }
    prop(&window(), "VION_API").as_string().unwrap_or_default().trim_end_matches('/').to_string()
}

fn failed(err: JsValue) -> Error {
    if prop(&err, "name") == "AbortError" {
        return Error::Aborted;
    }
    Error::Offline("Laptop tidak bisa dihubungi. Pastikan laptop menyala dan online.".into())
}

pub async fn send(method: &str, path: &str, body: Option<&Value>, signal: Option<&AbortSignal>) -> Result<Response, Error> {
    let headers = Headers::new().map_err(failed)?;
    let _ = headers.set("authorization", &format!("Bearer {}", store(TOKEN).unwrap_or_default()));
    let options = RequestInit::new();
    options.set_method(method);
    if let Some(body) = body {
        let _ = headers.set("content-type", "application/json");
        options.set_body(&body.to_string().into());
    }
    options.set_headers(&headers);
    options.set_signal(signal);
    let request = Request::new_with_str_and_init(&format!("{}{path}", base()), &options).map_err(failed)?;
    let response: Response = JsFuture::from(window().fetch_with_request(&request)).await.map_err(failed)?.unchecked_into();
    if response.ok() {
        return Ok(response);
    }
    // Without a JSON answer the reply came from the tunnel, not from our server.
    let Some(data) = json(&response).await else { return Err(Error::Offline("Server VION Chat di laptop belum jalan.".into())) };
    if response.status() == 401 && path != "/api/login" {
        save(TOKEN, None);
        crate::show_login();
    }
    Err(Error::Refused(data["error"].as_str().unwrap_or("Ada error.").to_string()))
}

async fn json(response: &Response) -> Option<Value> {
    let text = JsFuture::from(response.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

pub async fn call(method: &str, path: &str, body: Option<&Value>) -> Result<Value, Error> {
    let response = send(method, path, body, None).await?;
    json(&response).await.ok_or_else(|| Error::Offline("Server VION Chat di laptop belum jalan.".into()))
}
