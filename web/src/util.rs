//! Small browser helpers: localStorage, hash routing, dates.
use wasm_bindgen::JsValue;

pub fn window() -> web_sys::Window {
    web_sys::window().expect("no window")
}

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

pub fn store_get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

pub fn session_get(key: &str) -> Option<String> {
    window().session_storage().ok().flatten()?.get_item(key).ok().flatten()
}

pub fn session_set(key: &str, val: &str) {
    if let Some(s) = window().session_storage().ok().flatten() {
        let _ = s.set_item(key, val);
    }
}

pub fn store_set(key: &str, val: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, val);
    }
}

/// Recently searched usernames, newest first (max 6).
pub fn recent_users() -> Vec<String> {
    store_get("recent_users")
        .map(|s| s.split(',').filter(|x| !x.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

pub fn push_recent_user(u: &str) {
    let mut list = recent_users();
    list.retain(|x| !x.eq_ignore_ascii_case(u));
    list.insert(0, u.to_string());
    list.truncate(6);
    store_set("recent_users", &list.join(","));
}

pub fn current_hash() -> String {
    window().location().hash().unwrap_or_default()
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
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {}, {}", M[d.get_month() as usize % 12], d.get_date(), d.get_full_year())
}

/// chess.com game url -> short id usable in the hash ("live-123", "daily-456").
pub fn game_id(url: &str) -> String {
    let tail = url.split("/game/").nth(1).unwrap_or(url);
    tail.trim_matches('/').replace('/', "-")
}
