//! The height boards are sized by (`--svh`, and `short` on the page for small phones).
//! Phone browsers change the page's height as their bars slide in and out, and some (Chrome
//! on iPhones) even what CSS calls the small viewport: a board sized by it would grow and
//! shrink while scrolling. On touch screens the height is kept until it really changes.
use crate::util;
use std::cell::Cell;
use wasm_bindgen::{closure::Closure, JsCast};

thread_local! {
    /// The window's width and height as last used.
    static USED: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
}

/// Browser bars take less than this share of the height; a rotation or a resized window more.
const BARS: f64 = 0.25;
/// Phones this low get a tighter review page.
const SHORT: f64 = 740.0;

fn update() {
    let w = util::window();
    let size = |v: Result<wasm_bindgen::JsValue, _>| v.ok().and_then(|v| v.as_f64());
    let (Some(width), Some(height)) = (size(w.inner_width()), size(w.inner_height())) else {
        return;
    };
    let Some(document) = w.document() else { return };
    let touch = w.navigator().max_touch_points() > 0;
    let (old_width, old_height) = USED.get();
    if touch && width == old_width {
        let typing = document
            .active_element()
            .is_some_and(|e| matches!(e.tag_name().as_str(), "INPUT" | "TEXTAREA"));
        if typing || (height - old_height).abs() < old_height * BARS {
            return;
        }
    }
    USED.set((width, height));
    let Some(page) = document.document_element() else {
        return;
    };
    let _ = page
        .class_list()
        .toggle_with_force("short", height <= SHORT);
    if touch {
        if let Some(page) = page.dyn_ref::<web_sys::HtmlElement>() {
            let _ = page.style().set_property("--svh", &format!("{height}px"));
        }
    }
}

pub fn watch() {
    update();
    let f = Closure::<dyn Fn()>::new(update);
    let _ = util::window().add_event_listener_with_callback("resize", f.as_ref().unchecked_ref());
    f.forget();
}
