//! chess.com fetches with an in-memory cache (avoids refetching on navigation).
use gloo_net::http::Request;
use review_core::chesscom::{self, GameSummary, Month, Profile};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    // Shared, not copied: a busy month's JSON can be megabytes.
    // Value: (body, fetched-at ms) so changing data can expire.
    static CACHE: RefCell<HashMap<String, (Rc<str>, f64)>> = RefCell::new(HashMap::new());
}

/// An error to show the user; `retry` says whether trying again can help.
#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    pub msg: String,
    pub retry: bool,
}

impl ApiError {
    fn retryable(msg: impl Into<String>) -> Self {
        ApiError {
            msg: msg.into(),
            retry: true,
        }
    }
    pub(crate) fn fatal(msg: impl Into<String>) -> Self {
        ApiError {
            msg: msg.into(),
            retry: false,
        }
    }
}

enum FetchError {
    NotFound,
    Other(String),
}

/// How long a cached response stays fresh.
#[derive(Clone, Copy)]
enum Ttl {
    Forever,
    Minutes(f64),
}

async fn get_text(url: &str, ttl: Ttl) -> Result<Rc<str>, FetchError> {
    let now = js_sys::Date::now();
    let fresh = |at: f64| match ttl {
        Ttl::Forever => true,
        Ttl::Minutes(m) => now - at < m * 60_000.0,
    };
    if let Some(hit) = CACHE.with(|c| {
        c.borrow()
            .get(url)
            .filter(|(_, at)| fresh(*at))
            .map(|(t, _)| t.clone())
    }) {
        return Ok(hit);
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
            CACHE.with(|c| c.borrow_mut().insert(url.to_string(), (text.clone(), now)));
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

pub async fn archives(user: &str) -> Result<Vec<Month>, ApiError> {
    let name = chesscom::clean_username(user);
    if name.is_empty() {
        return Err(ApiError::fatal("Enter a chess.com username."));
    }
    // New months appear over time; refresh the list now and then.
    match get_text(&chesscom::archives_url(&name), Ttl::Minutes(30.0)).await {
        Ok(t) => chesscom::parse_archives(&t)
            .map_err(|_| ApiError::retryable("Unexpected response from chess.com.")),
        Err(FetchError::NotFound) => Err(ApiError::fatal(format!(
            "No chess.com player named \u{201c}{name}\u{201d}."
        ))),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

pub async fn games(month: &Month, user: &str) -> Result<Vec<GameSummary>, ApiError> {
    // Past months never change; the current one gets new games, so keep it briefly.
    let now = js_sys::Date::new_0();
    let is_current = month.year == now.get_full_year() && month.month == now.get_month() + 1;
    let ttl = if is_current {
        Ttl::Minutes(2.0)
    } else {
        Ttl::Forever
    };
    match get_text(&month.url, ttl).await {
        Ok(t) => chesscom::parse_games(&t, user)
            .map_err(|_| ApiError::retryable("Unexpected response from chess.com.")),
        Err(FetchError::NotFound) => Ok(vec![]),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

pub async fn profile(user: &str) -> Option<Profile> {
    let t = get_text(&chesscom::profile_url(user), Ttl::Forever)
        .await
        .ok()?;
    chesscom::parse_profile(&t)
}
