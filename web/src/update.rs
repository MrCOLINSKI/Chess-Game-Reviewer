//! A tab left open keeps running the build it loaded, since moving between pages never
//! reloads. When a newer build is live, reload at the next page change or tab return.
use crate::util;
use std::cell::Cell;
use wasm_bindgen::{closure::Closure, JsCast};

thread_local! {
    static LAST: Cell<f64> = const { Cell::new(0.0) };
    static STALE: Cell<bool> = const { Cell::new(false) };
}

/// The build's script name ("web-<hash>.js") in a page's HTML.
fn build_name(html: &str) -> Option<&str> {
    let i = html.find("web-")?;
    let rest = &html[i..];
    let end = rest.find(".js")?;
    let hash = &rest[4..end];
    (!hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| &rest[..end + 3])
}

fn mine() -> Option<String> {
    let doc = util::window().document()?;
    let s = doc.query_selector("script[type=module]").ok()??;
    build_name(&s.text_content()?).map(String::from)
}

/// Looks for a newer build (at most once a minute); `then` runs after.
fn check(then: impl FnOnce() + 'static) {
    let now = js_sys::Date::now();
    let online = util::window().navigator().on_line();
    if STALE.get() || !online || now - LAST.get() < 60_000.0 {
        then();
        return;
    }
    LAST.set(now);
    leptos::task::spawn_local(async move {
        let req = gloo_net::http::Request::get("/").cache(web_sys::RequestCache::NoStore);
        if let Ok(r) = req.send().await {
            if let (Ok(t), Some(cur)) = (r.text().await, mine()) {
                if build_name(&t).is_some_and(|live| live != cur) {
                    STALE.set(true);
                }
            }
        }
        then();
    });
}

fn reload() {
    let _ = util::window().location().reload();
}

pub fn watch() {
    let w = util::window();
    let on_hash = Closure::<dyn Fn()>::new(|| {
        if STALE.get() {
            reload();
        } else {
            check(|| {});
        }
    });
    let _ = w.add_event_listener_with_callback("hashchange", on_hash.as_ref().unchecked_ref());
    on_hash.forget();
    let on_visible = Closure::<dyn Fn()>::new(|| {
        if util::window().document().is_some_and(|d| d.hidden()) {
            return;
        }
        check(|| {
            if STALE.get() {
                reload();
            }
        });
    });
    let _ =
        w.add_event_listener_with_callback("visibilitychange", on_visible.as_ref().unchecked_ref());
    on_visible.forget();
    let first = Closure::<dyn Fn()>::new(|| check(|| {}));
    let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(
        first.as_ref().unchecked_ref(),
        5000,
    );
    first.forget();
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_build() {
        let html = r#"<script type="module">import init from '/web-92c05082983440fc.js';</script>"#;
        assert_eq!(super::build_name(html), Some("web-92c05082983440fc.js"));
        assert_eq!(super::build_name("web-xyz.js"), None);
    }
}
