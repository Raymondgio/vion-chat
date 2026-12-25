// Files are read on this device; only the text or a smaller image is sent.
use crate::{docx, dom::*};
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, File, HtmlCanvasElement, ImageBitmap};

#[wasm_bindgen(raw_module = "../pdf.js")]
unsafe extern "C" {
    #[wasm_bindgen(js_name = readPdf, catch)]
    async fn read_pdf_js(buffer: JsValue, limit: u32) -> Result<JsValue, JsValue>;
}

const SCAN_PAGES: u32 = 10;

fn shrink(bitmap: &ImageBitmap, longest: f64, quality: f64) -> Option<String> {
    let (width, height) = (bitmap.width() as f64, bitmap.height() as f64);
    let scale = (longest / width.max(height)).min(1.0);
    let canvas: HtmlCanvasElement = el("canvas", "").unchecked_into();
    canvas.set_width((width * scale).round().max(1.0) as u32);
    canvas.set_height((height * scale).round().max(1.0) as u32);
    let context: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.unchecked_into();
    context.set_fill_style_str("#fff"); // transparent screenshots would turn black in JPEG
    let (w, h) = (canvas.width() as f64, canvas.height() as f64);
    context.fill_rect(0.0, 0.0, w, h);
    context.draw_image_with_image_bitmap_and_dw_and_dh(bitmap, 0.0, 0.0, w, h).ok()?;
    canvas.to_data_url_with_type_and_encoder_options("image/jpeg", &quality.into()).ok()
}

async fn image(file: &File, name: &str) -> Option<Value> {
    let promise = window().create_image_bitmap_with_blob(file).ok()?;
    let bitmap: ImageBitmap = JsFuture::from(promise).await.ok()?.unchecked_into();
    Some(json!({ "name": name, "image": shrink(&bitmap, 1600.0, 0.85)?, "thumb": shrink(&bitmap, 320.0, 0.75)? }))
}

fn strings(value: &JsValue) -> Vec<String> {
    js_sys::Array::from(value).iter().filter_map(|v| v.as_string()).collect()
}

async fn pdf(buffer: JsValue, name: &str, notice: &mut Option<String>) -> Option<Value> {
    let result = read_pdf_js(buffer, SCAN_PAGES).await.map_err(|e| web_sys_log(&e)).ok()?;
    let total = prop(&result, "total").as_f64()? as u32;
    let pages = prop(&result, "pages");
    if pages.is_undefined() {
        let text: Vec<String> = strings(&prop(&result, "texts")).iter().enumerate().map(|(i, t)| format!("[Page {}]\n{t}", i + 1)).collect();
        return Some(json!({ "name": name, "text": text.join("\n\n") }));
    }
    let count = if total > SCAN_PAGES {
        *notice = Some(format!("PDF scan dibatasi {SCAN_PAGES} halaman. Sisanya kirim sebagai file terpisah."));
        format!("halaman 1-{SCAN_PAGES} dari {total}")
    } else {
        format!("{total} halaman")
    };
    let short: String = name.chars().take(80).collect();
    Some(json!({ "name": format!("{short} (scan, {count})"), "pages": strings(&pages), "thumb": prop(&result, "thumb").as_string()? }))
}

fn web_sys_log(error: &JsValue) {
    let console = prop(&window(), "console");
    if let Ok(log) = prop(&console, "error").dyn_into::<js_sys::Function>() {
        let _ = log.call1(&console, error);
    }
}

// Ok holds the attachment and, sometimes, something the user should know about it.
pub async fn read(file: File) -> Result<(Value, Option<String>), String> {
    let full = file.name();
    let name: String = full.chars().take(120).collect();
    let kind = full.rsplit('.').next().unwrap_or_default().to_lowercase();
    if file.size() > 30e6 {
        return Err(format!("{full} terlalu besar (maksimal 30 MB)."));
    }
    if file.type_().starts_with("image/") || kind == "heic" {
        return image(&file, &name).await.map(|v| (v, None)).ok_or(format!("{full}: gambar tidak bisa dibaca. Coba format JPG atau PNG."));
    }
    if kind == "doc" {
        return Err(format!("{full}: simpan dulu sebagai .docx."));
    }
    if !["pdf", "docx", "txt", "md", "csv", "json", "log"].contains(&kind.as_str()) {
        return Err(format!("{full}: format belum didukung."));
    }
    let unreadable = || format!("{full} tidak bisa dibaca.");
    let text = if kind == "pdf" || kind == "docx" {
        let buffer = JsFuture::from(file.array_buffer()).await.map_err(|_| unreadable())?;
        if kind == "pdf" {
            let mut notice = None;
            return pdf(buffer, &name, &mut notice).await.map(|v| (v, notice)).ok_or_else(unreadable);
        }
        docx::read(&js_sys::Uint8Array::new(&buffer).to_vec()).ok_or_else(unreadable)?
    } else {
        JsFuture::from(file.text()).await.map_err(|_| unreadable())?.as_string().ok_or_else(unreadable)?
    };
    if text.trim().is_empty() {
        return Err(format!("{full} tidak berisi teks."));
    }
    Ok((json!({ "name": name, "text": text }), None))
}
