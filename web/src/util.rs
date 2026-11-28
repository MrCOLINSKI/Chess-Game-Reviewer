//! Small browser helpers: localStorage, hash routing, dates.
use wasm_bindgen::JsValue;

pub fn window() -> web_sys::Window {
    web_sys::window().expect("no window")
}

fn storage(session: bool) -> Option<web_sys::Storage> {
    let w = window();
    if session {
        w.session_storage()
    } else {
        w.local_storage()
    }
    .ok()
    .flatten()
}

fn get(session: bool, key: &str) -> Option<String> {
    storage(session)?.get_item(key).ok().flatten()
}

fn set(session: bool, key: &str, val: &str) {
    if let Some(s) = storage(session) {
        let _ = s.set_item(key, val);
    }
}

/// localStorage (survives restarts).
pub fn store_get(key: &str) -> Option<String> {
    get(false, key)
}
pub fn store_set(key: &str, val: &str) {
    set(false, key, val)
}
/// localStorage write that reports failure (e.g. storage full).
pub fn store_try_set(key: &str, val: &str) -> bool {
    storage(false).is_some_and(|s| s.set_item(key, val).is_ok())
}
pub fn store_remove(key: &str) {
    if let Some(s) = storage(false) {
        let _ = s.remove_item(key);
    }
}
/// sessionStorage (survives reloads of this tab).
pub fn session_get(key: &str) -> Option<String> {
    get(true, key)
}
pub fn session_set(key: &str, val: &str) {
    set(true, key, val)
}

/// Recently searched usernames, newest first (max 6).
pub fn recent_users() -> Vec<String> {
    store_get("recent_users")
        .map(|s| {
            s.split(',')
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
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

/// Change the hash without adding a history entry (for correcting the URL).
pub fn replace_hash(h: &str) {
    let loc = window().location();
    let base = loc.href().unwrap_or_default();
    let base = base.split('#').next().unwrap_or("").to_string();
    let _ = loc.replace(&format!("{base}{h}"));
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
