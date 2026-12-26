//! chess.com and Lichess fetches with an in-memory cache (avoids refetching on navigation).
use crate::app::Site;
use futures::future::{FutureExt, LocalBoxFuture, Shared};
use gloo_net::http::Request;
use review_core::chesscom::{self, ApiGame, GameSummary, Month, Profile};
use review_core::lichess;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

/// Responses kept: a busy month's JSON can be megabytes, and WebAssembly memory never
/// shrinks, so the oldest go once the cache holds this much.
const CACHE_MAX_BYTES: usize = 24 << 20;
/// A request with no answer by then is given up (a Lichess month streams ~20 games a second).
const TIMEOUT_MS: u64 = 45_000;
const TIMEOUT_LIST_MS: u64 = 120_000;

/// Response bodies by URL, oldest first, with when they were fetched (ms) so changing
/// data can expire. Shared, not copied.
#[derive(Default)]
struct Cache {
    entries: HashMap<String, (Rc<str>, f64)>,
    order: VecDeque<String>,
    bytes: usize,
}

impl Cache {
    fn get(&self, url: &str, fresh: impl Fn(f64) -> bool) -> Option<Rc<str>> {
        self.entries
            .get(url)
            .filter(|(_, at)| fresh(*at))
            .map(|(t, _)| t.clone())
    }

    fn insert(&mut self, url: &str, text: Rc<str>, at: f64) {
        if let Some((old, _)) = self.entries.remove(url) {
            self.bytes -= old.len();
            self.order.retain(|u| u != url);
        }
        self.bytes += text.len();
        self.entries.insert(url.to_string(), (text, at));
        self.order.push_back(url.to_string());
        // Keep at least the newest entry, however big.
        while self.bytes > CACHE_MAX_BYTES && self.order.len() > 1 {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((t, _)) = self.entries.remove(&oldest) {
                self.bytes -= t.len();
            }
        }
    }
}

type Pending = Shared<LocalBoxFuture<'static, Result<Rc<str>, FetchError>>>;

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
    /// Requests on their way, so two parts of a page asking for the same URL share one.
    static PENDING: RefCell<HashMap<String, Pending>> = RefCell::new(HashMap::new());
    /// Recently parsed game lists, newest last: (URL, player, the text they came from,
    /// the games). Opening a game from the list, or coming Back to it, reuses the parse.
    static PARSED: RefCell<VecDeque<Parsed>> = const { RefCell::new(VecDeque::new()) };
}

type Parsed = (String, String, Rc<str>, Arc<Vec<GameSummary>>);
/// Parsed lists kept: the month on screen and a few visited before it.
const PARSED_KEEP: usize = 4;

/// `text` (the body of `url`) parsed as a game list for `user`, reusing an earlier parse
/// of the same response.
fn parse_games(site: Site, url: &str, user: &str, text: Rc<str>) -> Option<Arc<Vec<GameSummary>>> {
    let hit = PARSED.with(|p| {
        p.borrow()
            .iter()
            .find(|(u, n, t, _)| u == url && n == user && Rc::ptr_eq(t, &text))
            .map(|e| e.3.clone())
    });
    if hit.is_some() {
        return hit;
    }
    let games = Arc::new(
        match site {
            Site::ChessCom => chesscom::parse_games(&text, user),
            Site::Lichess => lichess::parse_games(&text, user),
        }
        .ok()?,
    );
    PARSED.with(|p| {
        let mut p = p.borrow_mut();
        p.retain(|(u, n, _, _)| !(u == url && n == user));
        p.push_back((url.to_string(), user.to_string(), text, games.clone()));
        while p.len() > PARSED_KEEP {
            p.pop_front();
        }
    });
    Some(games)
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

#[derive(Clone)]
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
    let now = js_sys::Date::now();
    let fresh = |at: f64| match ttl {
        Ttl::Forever => true,
        Ttl::Minutes(m) => now - at < m * 60_000.0,
    };
    if let Some(hit) = CACHE.with(|c| c.borrow().get(url, fresh)) {
        return Ok(hit);
    }
    let pending = PENDING.with(|p| {
        p.borrow_mut()
            .entry(url.to_string())
            .or_insert_with(|| {
                let recheck = matches!(ttl, Ttl::Minutes(_));
                fetch(site, url.to_string(), recheck).boxed_local().shared()
            })
            .clone()
    });
    let result = pending.await;
    PENDING.with(|p| p.borrow_mut().remove(url));
    result
}

/// `recheck`: for data that changes, asks the site whether the browser's own copy is still
/// good instead of trusting it (a small answer when nothing changed), so new games show.
async fn fetch(site: Site, url: String, recheck: bool) -> Result<Rc<str>, FetchError> {
    let name = site.name();
    let unreachable = || {
        FetchError::Other(format!(
            "Couldn\u{2019}t reach {name}. Check your connection and try again."
        ))
    };
    let list = site == Site::Lichess && url.contains("/api/games/user/");
    // The query goes in as parameters: gloo appends its own (empty) query to a URL that
    // already has one, which left a stray "&" on the end.
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let mut req = Request::get(path).query(
        query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .collect::<Vec<_>>(),
    );
    if recheck {
        req = req.cache(web_sys::RequestCache::NoCache);
    }
    if site == Site::Lichess {
        // Game lists stream one JSON game a line; a single game is plain JSON
        // (without this it would come back as PGN).
        req = req.header(
            "Accept",
            if list {
                "application/x-ndjson"
            } else {
                "application/json"
            },
        );
    }
    // Give up on a request that hangs, so the page can offer Retry.
    let abort = web_sys::AbortController::new().ok();
    if let Some(a) = &abort {
        req = req.abort_signal(Some(&a.signal()));
        let a = a.clone();
        leptos::prelude::set_timeout(
            move || a.abort(),
            std::time::Duration::from_millis(if list { TIMEOUT_LIST_MS } else { TIMEOUT_MS }),
        );
    }
    let resp = req.send().await.map_err(|_| unreachable())?;
    match resp.status() {
        200 => {
            let text: Rc<str> = resp.text().await.map_err(|_| unreachable())?.into();
            // An error page or a cut-off answer is never kept, so Retry asks again.
            if !list && serde_json::from_str::<serde::de::IgnoredAny>(&text).is_err() {
                return Err(FetchError::Other(format!(
                    "Unexpected response from {name}."
                )));
            }
            CACHE.with(|c| {
                c.borrow_mut()
                    .insert(&url, text.clone(), js_sys::Date::now())
            });
            Ok(text)
        }
        404 | 410 => Err(FetchError::NotFound),
        // chess.com also answers heavy use with 403 ("too heavy for this API").
        s if s == 429 || (s == 403 && site == Site::ChessCom) => Err(FetchError::Other(format!(
            "{name} is rate-limiting requests. Wait a minute and retry."
        ))),
        s => Err(FetchError::Other(format!(
            "{name} returned an error ({s}). Try again later."
        ))),
    }
}

/// Opens the connection to a site's API ahead of the first request (someone is about to
/// search), saving the connection setup on that request.
pub fn preconnect(site: Site) {
    let href = match site {
        Site::ChessCom => "https://api.chess.com",
        Site::Lichess => lichess::SITE,
    };
    let Some(doc) = crate::util::window().document() else {
        return;
    };
    let selector = format!("link[rel=preconnect][href=\"{href}\"]");
    if doc.query_selector(&selector).ok().flatten().is_some() {
        return;
    }
    let (Ok(link), Ok(Some(head))) = (doc.create_element("link"), doc.query_selector("head"))
    else {
        return;
    };
    let _ = link.set_attribute("rel", "preconnect");
    let _ = link.set_attribute("href", href);
    // The API requests are CORS requests without credentials.
    let _ = link.set_attribute("crossorigin", "anonymous");
    let _ = head.append_child(&link);
}

/// chess.com players with the newest month their archive listed when last loaded
/// ("name:2026-12,…", most recent last), so a return visit can fetch that month early.
const NEWEST_KEY: &str = "cc_newest";
const NEWEST_KEEP: usize = 30;

fn newest_seen() -> Vec<(String, u32, u32)> {
    crate::util::store_get(NEWEST_KEY)
        .map(|s| {
            s.split(',')
                .filter_map(|e| {
                    let (name, ym) = e.split_once(':')?;
                    let (y, m) = ym.split_once('-')?;
                    Some((name.to_string(), y.parse().ok()?, m.parse().ok()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn remember_newest(name: &str, year: u32, month: u32) {
    let mut all = newest_seen();
    all.retain(|(n, _, _)| n != name);
    all.push((name.to_string(), year, month));
    let keep = &all[all.len().saturating_sub(NEWEST_KEEP)..];
    let text: Vec<String> = keep
        .iter()
        .map(|(n, y, m)| format!("{n}:{y}-{m}"))
        .collect();
    crate::util::store_set(NEWEST_KEY, &text.join(","));
}

/// Starts fetching the month a player's list most likely opens on while the month list
/// itself loads; the list's own request for it then joins this one instead of waiting for
/// the month list first. Lichess: the latest games (always there). chess.com: the current
/// month, but only when the player's archive had it last time, since a wrong guess is a 404.
pub fn prefetch_newest(site: Site, user: &str) {
    let name = chesscom::clean_username(user);
    if name.is_empty() {
        return;
    }
    let url = match site {
        Site::ChessCom => {
            let now = js_sys::Date::new_0();
            let (y, m) = (now.get_utc_full_year(), now.get_utc_month() + 1);
            let known = newest_seen()
                .iter()
                .any(|(n, ny, nm)| *n == name && (*ny, *nm) == (y, m));
            if !known {
                return;
            }
            chesscom::month_url(&name, y, m)
        }
        Site::Lichess => lichess::latest(&name).url,
    };
    leptos::task::spawn_local(async move {
        let _ = get_text(site, &url, Ttl::Minutes(1.0)).await;
    });
}

/// The months a player has games in, newest first (Lichess: "Latest games" first).
pub async fn archives(site: Site, user: &str) -> Result<Vec<Month>, ApiError> {
    archives_within(site, user, 5.0).await
}

/// [`archives`], no older than `minutes`.
pub async fn archives_within(site: Site, user: &str, minutes: f64) -> Result<Vec<Month>, ApiError> {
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
    match get_text(site, &chesscom::archives_url(&name), Ttl::Minutes(minutes)).await {
        Ok(t) => chesscom::parse_archives(&t)
            .inspect(|months| {
                if let Some(m) = months.first() {
                    remember_newest(&name, m.year, m.month);
                }
            })
            .map_err(|_| ApiError::retryable("Unexpected response from chess.com.")),
        Err(FetchError::NotFound) => Err(ApiError::fatal(format!(
            "No chess.com player named \u{201c}{name}\u{201d}."
        ))),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

pub async fn games(
    site: Site,
    month: &Month,
    user: &str,
) -> Result<Arc<Vec<GameSummary>>, ApiError> {
    games_within(site, month, user, 1.0).await
}

/// [`games`], with a month still being played no older than `minutes`.
pub async fn games_within(
    site: Site,
    month: &Month,
    user: &str,
    minutes: f64,
) -> Result<Arc<Vec<GameSummary>>, ApiError> {
    // Past months never change; the current one (and Lichess's latest games) gets
    // new games, so keep it briefly. So does one that ended in the last two days: its last
    // games may be missing from the copy kept here. Archives are by UTC month; near midnight on the
    // 1st the local month can differ, so either counts as current.
    let now = js_sys::Date::new_0();
    let lately = js_sys::Date::new(&(js_sys::Date::now() - 2.0 * 86_400_000.0).into());
    let is_current = month.year == 0
        || (month.year == now.get_utc_full_year() && month.month == now.get_utc_month() + 1)
        || (month.year == now.get_full_year() && month.month == now.get_month() + 1)
        || (month.year == lately.get_utc_full_year() && month.month == lately.get_utc_month() + 1);
    let ttl = if is_current {
        Ttl::Minutes(minutes)
    } else {
        Ttl::Forever
    };
    match get_text(site, &month.url, ttl).await {
        Ok(t) => parse_games(site, &month.url, user, t).ok_or_else(|| {
            ApiError::retryable(format!("Unexpected response from {}.", site.name()))
        }),
        Err(FetchError::NotFound) => Ok(Arc::new(vec![])),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

/// The list `month` again if it may have new games since `known` was loaded, else `None`.
/// Lichess streams a list slowly and in full each time, so its newest game is asked for
/// first; chess.com's list comes back as "not changed" without its contents.
pub async fn new_games(
    site: Site,
    month: &Month,
    user: &str,
    known: &[GameSummary],
) -> Result<Option<Arc<Vec<GameSummary>>>, ApiError> {
    if site == Site::Lichess && !known.is_empty() {
        let url = lichess::newest_url(&chesscom::clean_username(user));
        let newest = match get_text(site, &url, Ttl::Minutes(0.0)).await {
            Ok(t) => lichess::parse_games(&t, user).unwrap_or_default(),
            Err(FetchError::NotFound) => return Ok(None),
            Err(FetchError::Other(e)) => return Err(ApiError::retryable(e)),
        };
        if newest
            .iter()
            .all(|n| known.iter().any(|g| g.game.url == n.game.url))
        {
            return Ok(None);
        }
    }
    games_within(site, month, user, 0.0).await.map(Some)
}

/// A month's games if its list is in the cache, however old: a finished game never
/// changes, so a game opened from the list needs no second request.
pub fn cached_games(site: Site, month: &Month, user: &str) -> Option<Arc<Vec<GameSummary>>> {
    let t = CACHE.with(|c| c.borrow().get(&month.url, |_| true))?;
    parse_games(site, &month.url, user, t)
}

/// The player's profile (closed accounts too), or `None` when there is none or the site
/// couldn't be reached.
pub async fn profile(site: Site, user: &str) -> Option<Profile> {
    fetch_profile(site, user, Ttl::Forever).await.ok().flatten()
}

/// Whether a player exists: their profile (the name spelt their way) when they do,
/// `Ok(None)` when the site says there is no such player or the account is closed, and
/// an error when it couldn't say (offline, rate limit, server trouble).
pub async fn lookup(site: Site, user: &str) -> Result<Option<Profile>, ApiError> {
    match fetch_profile(site, user, Ttl::Minutes(30.0)).await {
        Ok(Some(p)) if p.closed() => Ok(None),
        Ok(p) => Ok(p),
        Err(FetchError::NotFound) => Ok(None),
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}

/// `Ok(None)`: not a username at all.
async fn fetch_profile(site: Site, user: &str, ttl: Ttl) -> Result<Option<Profile>, FetchError> {
    let name = chesscom::clean_username(user);
    if name.is_empty() {
        return Ok(None);
    }
    let unexpected = || FetchError::Other(format!("Unexpected response from {}.", site.name()));
    match site {
        Site::ChessCom => {
            let t = get_text(site, &chesscom::profile_url(&name), ttl).await?;
            chesscom::parse_profile(&t).map(Some).ok_or_else(unexpected)
        }
        // Same request as the month list (and the same freshness), so this usually comes
        // from the cache.
        Site::Lichess => {
            let t = get_text(site, &lichess::user_url(&name), Ttl::Minutes(30.0)).await?;
            let u = lichess::parse_user(&t).ok_or_else(unexpected)?;
            Ok(Some(Profile {
                url: None,
                avatar: None,
                username: u.username,
                title: u.title,
                status: u.disabled.then(|| "closed".to_string()),
            }))
        }
    }
}

/// One Lichess game by id.
pub async fn lichess_game(id: &str) -> Result<ApiGame, ApiError> {
    // Ids come from the address bar: only a real game id goes into the request URL.
    if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(ApiError::fatal("That Lichess game doesn\u{2019}t exist."));
    }
    match get_text(Site::Lichess, &lichess::game_url(id), Ttl::Forever).await {
        Ok(t) => lichess::parse_game(t.lines().next().unwrap_or(""))
            .ok_or_else(|| ApiError::retryable("Unexpected response from Lichess.")),
        Err(FetchError::NotFound) => {
            Err(ApiError::fatal("That Lichess game doesn\u{2019}t exist."))
        }
        Err(FetchError::Other(e)) => Err(ApiError::retryable(e)),
    }
}
