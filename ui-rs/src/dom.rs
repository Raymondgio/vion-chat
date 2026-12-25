// Small helpers around the browser.
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{Document, Element, Event, HtmlElement, Window};

pub fn window() -> Window {
    web_sys::window().expect("window")
}
pub fn document() -> Document {
    window().document().expect("document")
}
pub fn by<T: JsCast>(id: &str) -> T {
    document().get_element_by_id(id).expect(id).unchecked_into()
}
pub fn get(id: &str) -> HtmlElement {
    by(id)
}
pub fn set(target: &JsValue, key: &str, value: impl Into<JsValue>) {
    let _ = js_sys::Reflect::set(target, &key.into(), &value.into());
}
pub fn prop(target: &JsValue, key: &str) -> JsValue {
    js_sys::Reflect::get(target, &key.into()).unwrap_or(JsValue::UNDEFINED)
}

pub fn el(tag: &str, class: &str) -> HtmlElement {
    let node: HtmlElement = document().create_element(tag).expect("element").unchecked_into();
    if !class.is_empty() {
        node.set_class_name(class);
    }
    node
}
pub fn text(tag: &str, class: &str, content: &str) -> HtmlElement {
    let node = el(tag, class);
    node.set_text_content(Some(content));
    node
}
pub fn attr(node: &Element, name: &str, value: &str) {
    let _ = node.set_attribute(name, value);
}
pub fn add(parent: &Element, children: &[&HtmlElement]) {
    for child in children {
        let _ = parent.append_child(child);
    }
}
pub fn fill(parent: &Element, children: &[HtmlElement]) {
    parent.set_text_content(None);
    for child in children {
        let _ = parent.append_child(child);
    }
}

// The listener lives as long as its element (the build uses --weak-refs).
pub fn on<E: JsCast + 'static>(target: &web_sys::EventTarget, name: &str, mut run: impl FnMut(E) + 'static) {
    let callback = Closure::<dyn FnMut(Event)>::new(move |event: Event| run(event.unchecked_into())).into_js_value();
    let _ = target.add_event_listener_with_callback(name, callback.unchecked_ref());
}
pub fn click(node: &HtmlElement, mut run: impl FnMut() + 'static) {
    on(node, "click", move |_: Event| run());
}

pub fn button(class: &str, label: &str) -> HtmlElement {
    let node = text("button", class, label);
    attr(&node, "type", "button");
    node
}
pub fn icon(id: &str, class: &str) -> HtmlElement {
    let ns = Some("http://www.w3.org/2000/svg");
    let svg = document().create_element_ns(ns, "svg").expect("svg");
    attr(&svg, "class", class);
    attr(&svg, "aria-hidden", "true");
    let used = document().create_element_ns(ns, "use").expect("use");
    attr(&used, "href", &format!("#i-{id}"));
    let _ = svg.append_child(&used);
    svg.unchecked_into()
}
pub fn icon_button(class: &str, label: &str, id: &str) -> HtmlElement {
    let node = button(class, "");
    attr(&node, "aria-label", label);
    add(&node, &[&icon(id, "")]);
    node
}

pub fn media(query: &str) -> bool {
    window().match_media(query).ok().flatten().is_some_and(|m| m.matches())
}
pub fn later(ms: i32, run: impl FnOnce() + 'static) {
    let callback = Closure::once_into_js(run);
    let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), ms);
}
pub fn every(ms: i32, run: impl FnMut() + 'static) -> i32 {
    let callback = Closure::<dyn FnMut()>::new(run).into_js_value();
    window().set_interval_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), ms).unwrap_or(0)
}
pub fn store(key: &str) -> Option<String> {
    window().local_storage().ok().flatten()?.get_item(key).ok().flatten()
}
pub fn save(key: &str, value: Option<&str>) {
    if let Some(storage) = window().local_storage().ok().flatten() {
        let _ = match value {
            Some(v) => storage.set_item(key, v),
            None => storage.remove_item(key),
        };
    }
}
