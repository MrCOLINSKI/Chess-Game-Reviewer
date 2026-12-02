//! chess.com and Lichess fetches with an in-memory cache (avoids refetching on navigation).
use crate::app::Site;
use gloo_net::http::Request;
use review_core::chesscom::{self, ApiGame, GameSummary, Month, Profile};
use review_core::lichess;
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
    pub(crate) fn retryable(msg: impl Into<String>) -> Self {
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

/// GET `url` from `site` (for messages), cached for `ttl`.
async fn get_text(site: Site, url: &str, ttl: Ttl) -> Result<Rc<str>, FetchError> {
    let name = site.name();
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
    let mut req = Request::get(url);
    if site == Site::Lichess {
        // Game lists stream one JSON game a line; a single game is plain JSON
        // (without this it would come back as PGN).
        let accept = if url.contains("/api/games/user/") {
            "application/x-ndjson"
        } else {
            "application/json"
        };
        req = req.header("Accept", accept);
    }
    let resp = req.send().await.map_err(|_| {
        FetchError::Other(format!(
            "Couldn't reach {name}. Check your connection and try again."
        ))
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
        429 => Err(FetchError::Other(format!(
            "{name} is rate-limiting requests. Wait a minute and retry."
        ))),
        s => Err(FetchError::Other(format!(
            "{name} returned an error ({s}). Try again later."
        ))),
    }
}

/// The months a player has games in, newest first (Lichess: "Latest games" first).
pub async fn archives(site: Site, user: &str) -> Result<Vec<Month>, ApiError> {
    let name = chesscom::clean_username(user);
    if name.is_empty() {
        return Err(ApiError::fatal(format!(
            "Enter a {} username.",
            site.name()
        )));
    }
    if site == Site::Lichess {
        return match get_text(site, &lichess::user_url(&name), Ttl::Minutes(30.0)).await {
            Ok(t) => match lichess::parse_user(&t) {
                Some(u) if u.disabled => Err(ApiError::fatal(format!(
                    "The Lichess account \u{201c}{name}\u{201d} is closed."
                ))),
                Some(u) => {
                    let now = js_sys::Date::new_0();
                    Ok(lichess::months(
                        &name,
                        u.created_at,
                        now.get_utc_full_year(),
                        now.get_utc_month() + 1,
                    ))
                }
                None => Err(ApiError::retryable("Unexpected response from Lichess.")),
            },
            Err(FetchError::NotFound) => Err(ApiError::fatal(format!(
                "No Lichess player named \u{201c}{name}\u{201d}."
            ))),
            Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
        };
    }
    // New months appear over time; refresh the list now and then.
    match get_text(site, &chesscom::archives_url(&name), Ttl::Minutes(30.0)).await {
        Ok(t) => chesscom::parse_archives(&t)
            .map_err(|_| ApiError::retryable("Unexpected response from chess.com.")),
        Err(FetchError::NotFound) => Err(ApiError::fatal(format!(
            "No chess.com player named \u{201c}{name}\u{201d}."
        ))),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

pub async fn games(site: Site, month: &Month, user: &str) -> Result<Vec<GameSummary>, ApiError> {
    // Past months never change; the current one (and Lichess's latest games) gets
    // new games, so keep it briefly.
    let now = js_sys::Date::new_0();
    let is_current = month.year == 0
        || (month.year == now.get_full_year() && month.month == now.get_month() + 1);
    let ttl = if is_current {
        Ttl::Minutes(2.0)
    } else {
        Ttl::Forever
    };
    let parse = |t: &str| match site {
        Site::ChessCom => chesscom::parse_games(t, user),
        Site::Lichess => lichess::parse_games(t, user),
    };
    match get_text(site, &month.url, ttl).await {
        Ok(t) => parse(&t)
            .map_err(|_| ApiError::retryable(format!("Unexpected response from {}.", site.name()))),
        Err(FetchError::NotFound) => Ok(vec![]),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

pub async fn profile(site: Site, user: &str) -> Option<Profile> {
    match site {
        Site::ChessCom => {
            let t = get_text(site, &chesscom::profile_url(user), Ttl::Forever)
                .await
                .ok()?;
            chesscom::parse_profile(&t)
        }
        // Same request as the month list, so this comes from the cache.
        Site::Lichess => {
            let t = get_text(site, &lichess::user_url(user), Ttl::Minutes(30.0))
                .await
                .ok()?;
            let u = lichess::parse_user(&t)?;
            Some(Profile {
                avatar: None,
                username: u.username,
                title: u.title,
            })
        }
    }
}

/// One Lichess game by id.
pub async fn lichess_game(id: &str) -> Result<ApiGame, ApiError> {
    match get_text(Site::Lichess, &lichess::game_url(id), Ttl::Forever).await {
        Ok(t) => lichess::parse_game(t.lines().next().unwrap_or(""))
            .ok_or_else(|| ApiError::retryable("Unexpected response from Lichess.")),
        Err(FetchError::NotFound) => {
            Err(ApiError::fatal("That Lichess game doesn\u{2019}t exist."))
        }
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}
