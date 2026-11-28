//! Small browser helpers: localStorage, hash routing, dates.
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
pub fn store_set(key: &str, val: &str) {
    store_try_set(key, val);
}
pub fn store_remove(key: &str) {
    if let Some(s) = local() {
        let _ = s.remove_item(key);
    }
}
/// sessionStorage (survives reloads of this tab).
pub fn session_get(key: &str) -> Option<String> {
    session()?.get_item(key).ok().flatten()
}
pub fn session_set(key: &str, val: &str) {
    if let Some(s) = session() {
        let _ = s.set_item(key, val);
    }
}

pub fn current_hash() -> String {
    window().location().hash().unwrap_or_default()
}

/// Change the hash without adding a history entry (for correcting the URL).
pub fn replace_hash(h: &str) {
    let _ = window().location().replace(h);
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
    format!("{month} {}, {}", d.get_date(), d.get_full_year())
}

/// chess.com game url -> short id usable in the hash ("live-123", "daily-456").
pub fn game_id(url: &str) -> String {
    let tail = url.split("/game/").nth(1).unwrap_or(url);
    tail.trim_matches('/').replace('/', "-")
}
