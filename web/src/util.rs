//! Small browser helpers: localStorage, hash routing, dates.
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::JsValue;

pub fn window() -> web_sys::Window {
    web_sys::window().expect("no window")
}

fn local() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}
fn session() -> Option<web_sys::Storage> {
    window().session_storage().ok().flatten()
}

/// localStorage (survives restarts).
pub fn store_get(key: &str) -> Option<String> {
    local()?.get_item(key).ok().flatten()
}
/// localStorage write that reports failure (e.g. storage full).
pub fn store_try_set(key: &str, val: &str) -> bool {
    local().is_some_and(|s| s.set_item(key, val).is_ok())
}
/// localStorage write for things that must not be lost (progress, settings, the sign-in): when
/// storage is full, saved reviews and scans, which can be made again, give up their space.
pub fn store_set(key: &str, val: &str) -> bool {
    // Each round halves the saved reviews (200 at most), so a handful empties them.
    for _ in 0..12 {
        if store_try_set(key, val) {
            return true;
        }
        if !crate::services::saved::free_space() {
            break;
        }
    }
    false
}
pub fn store_remove(key: &str) {
    if let Some(s) = local() {
        let _ = s.remove_item(key);
    }
}
thread_local! {
    /// What the browser wouldn't store (storage blocked or full): kept until the page closes.
    static UNSTORED: RefCell<HashMap<String, String>> = RefCell::default();
}

/// sessionStorage (survives reloads of this tab).
pub fn session_get(key: &str) -> Option<String> {
    UNSTORED
        .with_borrow(|u| u.get(key).cloned())
        .or_else(|| session()?.get_item(key).ok().flatten())
}
pub fn session_remove(key: &str) {
    UNSTORED.with_borrow_mut(|u| u.remove(key));
    if let Some(s) = session() {
        let _ = s.remove_item(key);
    }
}
pub fn session_set(key: &str, val: &str) {
    session_remove(key);
    if session().is_none_or(|s| s.set_item(key, val).is_err()) {
        UNSTORED.with_borrow_mut(|u| u.insert(key.into(), val.into()));
    }
}

pub fn current_hash() -> String {
    window().location().hash().unwrap_or_default()
}

/// Remembers the page's scroll position in the current history entry.
pub fn save_scroll() {
    let w = window();
    let y = w.scroll_y().unwrap_or(0.0);
    // Browsers rate-limit replaceState: skip when nothing changed.
    if saved_scroll() == Some(y) || (y == 0.0 && saved_scroll().is_none()) {
        return;
    }
    history_put("y", &y.into());
}

/// Sets one field of the current history entry's state, keeping the others.
fn history_put(key: &str, val: &wasm_bindgen::JsValue) {
    let Ok(h) = window().history() else { return };
    let o = js_sys::Object::new();
    if let Ok(st) = h.state() {
        if st.is_object() {
            js_sys::Object::assign(&o, &st.into());
        }
    }
    let _ = js_sys::Reflect::set(&o, &key.into(), val);
    let _ = h.replace_state(&o, "");
}

/// Page state kept in the current history entry (a list's filters and length), so Back
/// returns to the page as it was left; a fresh visit starts clean.
pub fn history_get(key: &str) -> Option<String> {
    let st = window().history().ok()?.state().ok()?;
    js_sys::Reflect::get(&st, &key.into()).ok()?.as_string()
}

/// Adds a history entry for something opened on this page (same address), marked with `key`,
/// so the phone's Back closes it instead of leaving the page. False if it couldn't be added.
pub fn history_open(key: &str) -> bool {
    let Ok(h) = window().history() else {
        return false;
    };
    let o = js_sys::Object::new();
    if let Ok(st) = h.state() {
        if st.is_object() {
            js_sys::Object::assign(&o, &st.into());
        }
    }
    let _ = js_sys::Reflect::set(&o, &key.into(), &"1".into());
    h.push_state_with_url(&o, "", None).is_ok()
}

pub fn history_set(key: &str, val: &str) {
    if history_get(key).as_deref() != Some(val) {
        history_put(key, &val.into());
    }
}

/// The scroll position saved in the current history entry (set when coming Back).
pub fn saved_scroll() -> Option<f64> {
    let st = window().history().ok()?.state().ok()?;
    js_sys::Reflect::get(&st, &"y".into()).ok()?.as_f64()
}

/// Scrolls once the new page has rendered; retries for up to 2 s while it is still too short
/// (a list still loading), and stops as soon as the reader scrolls somewhere else.
pub fn restore_scroll(y: f64) {
    fn attempt(y: f64, set: f64, left: u32) {
        let w = window();
        // Moved since the last try: the reader took over.
        if (w.scroll_y().unwrap_or(0.0) - set).abs() > 2.0 {
            return;
        }
        let max = w
            .document()
            .and_then(|d| d.document_element())
            .map(|e| e.scroll_height() as f64)
            .unwrap_or(0.0)
            - w.inner_height()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
        let to = y.min(max.max(0.0));
        w.scroll_to_with_x_and_y(0.0, to);
        let now = w.scroll_y().unwrap_or(to);
        if y > max + 1.0 && left > 0 {
            leptos::prelude::set_timeout(
                move || attempt(y, now, left - 1),
                std::time::Duration::from_millis(50),
            );
        }
    }
    window().scroll_to_with_x_and_y(0.0, 0.0);
    leptos::prelude::request_animation_frame(move || attempt(y, 0.0, 40));
}

thread_local! {
    /// Where the entry being replaced came from, handed to the entry that replaces it.
    static CARRIED_FROM: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Change the hash without adding a history entry (for correcting the URL). The new
/// entry keeps the old one's "from", so Back still knows where the page was opened from.
pub fn replace_hash(h: &str) {
    if current_hash() != h {
        let from = history_get("from").unwrap_or_default();
        CARRIED_FROM.with(|c| *c.borrow_mut() = Some(from));
    }
    let _ = window().location().replace(h);
}

/// The "from" handed over by the last `replace_hash`, once.
pub fn take_carried_from() -> Option<String> {
    CARRIED_FROM.with(|c| c.borrow_mut().take())
}

pub fn set_hash(h: &str) {
    let _ = window().location().set_hash(h);
}

/// "Nov 3, 2026" from a unix timestamp.
pub fn format_date(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let d = js_sys::Date::new(&JsValue::from_f64(unix as f64 * 1000.0));
    let month = review_core::chesscom::MONTH_ABBR[d.get_month() as usize % 12];
    format!("{} {month} {}", d.get_date(), d.get_full_year())
}

/// Game url -> short id usable in the hash: chess.com "live-123" / "daily-456",
/// Lichess "q7ZvsdUF".
pub fn game_id(url: &str) -> String {
    if let Some(id) = url.strip_prefix("https://lichess.org/") {
        return id.trim_matches('/').to_string();
    }
    let tail = url.split("/game/").nth(1).unwrap_or(url);
    tail.trim_matches('/').replace('/', "-")
}

/// The chosen theme: "light", "dark", or "" to follow the system.
pub fn theme() -> String {
    store_get("theme")
        .filter(|t| t == "light" || t == "dark")
        .unwrap_or_default()
}

/// Applies (and with `save`, remembers) a theme choice on <html data-theme>.
pub fn set_theme(t: &str, save: bool) {
    if save {
        if t.is_empty() {
            store_remove("theme");
        } else {
            store_set("theme", t);
        }
    }
    let Some(doc) = window().document() else {
        return;
    };
    if let Some(el) = doc.document_element() {
        let _ = if t.is_empty() {
            el.remove_attribute("data-theme")
        } else {
            el.set_attribute("data-theme", t)
        };
    }
    // The browser's bar colour (one <meta name=theme-color> per system scheme): a chosen
    // theme uses its own colour whatever the system says.
    for scheme in ["light", "dark"] {
        let sel = format!("meta[name=theme-color][data-scheme={scheme}]");
        if let Ok(Some(m)) = doc.query_selector(&sel) {
            let media = match t {
                "" => format!("(prefers-color-scheme: {scheme})"),
                _ if t == scheme => "all".into(),
                _ => "not all".into(),
            };
            let _ = m.set_attribute("media", &media);
        }
    }
}
