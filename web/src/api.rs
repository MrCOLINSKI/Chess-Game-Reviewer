//! chess.com fetches with an in-memory cache (avoids refetching on navigation).
use gloo_net::http::Request;
use review_core::chesscom::{self, GameSummary, Month, Profile};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    // Shared, not copied: a busy month's JSON can be megabytes.
    static CACHE: RefCell<HashMap<String, Rc<str>>> = RefCell::new(HashMap::new());
}

pub enum FetchError {
    NotFound,
    Other(String),
}

async fn get_text(url: &str, cache: bool) -> Result<Rc<str>, FetchError> {
    if cache {
        if let Some(hit) = CACHE.with(|c| c.borrow().get(url).cloned()) {
            return Ok(hit);
        }
    }
    let resp = Request::get(url).send().await.map_err(|_| {
        FetchError::Other("Couldn't reach chess.com. Check your connection and try again.".into())
    })?;
    match resp.status() {
        200 => {
            let text: Rc<str> = resp
                .text()
                .await
                .map_err(|e| FetchError::Other(e.to_string()))?
                .into();
            if cache {
                CACHE.with(|c| c.borrow_mut().insert(url.to_string(), text.clone()));
            }
            Ok(text)
        }
        404 | 410 => Err(FetchError::NotFound),
        429 => Err(FetchError::Other(
            "chess.com is rate-limiting requests. Wait a few seconds and retry.".into(),
        )),
        s => Err(FetchError::Other(format!(
            "chess.com returned an error ({s}). Try again later."
        ))),
    }
}

pub async fn archives(user: &str) -> Result<Vec<Month>, String> {
    let name = chesscom::clean_username(user);
    if name.is_empty() {
        return Err("Enter a chess.com username.".into());
    }
    match get_text(&chesscom::archives_url(&name), true).await {
        Ok(t) => chesscom::parse_archives(&t)
            .map_err(|_| "Unexpected response from chess.com.".to_string()),
        Err(FetchError::NotFound) => {
            Err(format!("No chess.com player named \u{201c}{name}\u{201d}."))
        }
        Err(FetchError::Other(e)) => Err(e),
    }
}

pub async fn games(month: &Month, user: &str) -> Result<Vec<GameSummary>, String> {
    // The current month keeps changing, so don't cache it forever.
    let now = js_sys::Date::new_0();
    let is_current = month.year == now.get_full_year() && month.month == now.get_month() + 1;
    match get_text(&month.url, !is_current).await {
        Ok(t) => chesscom::parse_games(&t, user)
            .map_err(|_| "Unexpected response from chess.com.".to_string()),
        Err(FetchError::NotFound) => Ok(vec![]),
        Err(FetchError::Other(e)) => Err(e),
    }
}

pub async fn profile(user: &str) -> Option<Profile> {
    let t = get_text(&chesscom::profile_url(user), true).await.ok()?;
    chesscom::parse_profile(&t)
}
