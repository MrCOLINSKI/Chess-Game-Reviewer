//! Profiles: sign in with a username and password and course, opening and puzzle progress
//! follows you to every device. The server side is the `server` crate (a Rust worker).
//!
//! The password stays in the browser: it is stretched with PBKDF2 into a key, and only the
//! key is sent. Progress is merged, never overwritten (`review_core::sync::merge`), so
//! work done offline or on two devices at once is kept.
use crate::util;
use gloo_net::http::{Request, RequestBuilder};
use leptos::prelude::*;
use review_core::sync::{merge, Progress, KEYS};
use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

const STORE: &str = "profile";
const PIC: &str = "profile_pic";
const SINCE: &str = "profile_since";
const ROUNDS: u32 = 600_000;
/// Minimum time between automatic syncs (ms).
const QUIET_MS: f64 = 15_000.0;

#[derive(Clone, PartialEq)]
pub struct Session {
    pub name: String,
    token: String,
}

/// The profile signed in on this device.
pub fn session() -> Option<Session> {
    let s = util::store_get(STORE)?;
    let (name, token) = s.split_once('\t')?;
    Some(Session {
        name: name.into(),
        token: token.into(),
    })
}

#[derive(Clone, PartialEq)]
pub enum Status {
    Idle,
    Syncing,
    /// Last good sync, ms since epoch.
    Synced(f64),
    Failed(String),
}

/// Shared sync state: who's signed in, how the last sync went, and a counter that goes up
/// whenever a sync brought progress from another device.
#[derive(Clone, Copy)]
pub struct Sync {
    pub who: RwSignal<Option<String>>,
    /// Profile picture (data URL) and sign-up time (ms), cached in localStorage.
    pub picture: RwSignal<Option<String>>,
    pub since: RwSignal<Option<f64>>,
    pub status: RwSignal<Status>,
    pub pulled: RwSignal<u32>,
}

pub fn ctx() -> Sync {
    expect_context::<Sync>()
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LAST: Cell<f64> = const { Cell::new(f64::NEG_INFINITY) };
    /// A sync was asked for while one ran: run another after it (it may have missed changes).
    static AGAIN: Cell<bool> = const { Cell::new(false) };
}

/// Sets up the shared state and the automatic syncs: now, when the tab comes back into
/// view, on navigation and every minute while open (each at most every 15 s).
pub fn start() {
    let s = Sync {
        who: RwSignal::new(session().map(|s| s.name)),
        picture: RwSignal::new(util::store_get(PIC)),
        since: RwSignal::new(util::store_get(SINCE).and_then(|t| t.parse().ok())),
        status: RwSignal::new(Status::Idle),
        pulled: RwSignal::new(0),
    };
    provide_context(s);
    let soon = move || {
        if !util::window().document().is_some_and(|d| d.hidden())
            && js_sys::Date::now() - LAST.get() >= QUIET_MS
        {
            sync_now(s);
        }
    };
    soon();
    if session().is_some() {
        leptos::task::spawn_local(load_account(s));
    }
    let a = window_event_listener(leptos::ev::hashchange, move |_| soon());
    let b = window_event_listener(leptos::ev::visibilitychange, move |_| {
        // Leaving: send what was just done. Coming back: fetch what changed meanwhile.
        if util::window().document().is_some_and(|d| d.hidden()) {
            sync_now(s);
        } else {
            soon();
        }
    });
    let t = set_interval_with_handle(soon, std::time::Duration::from_secs(60)).ok();
    on_cleanup(move || {
        a.remove();
        b.remove();
        if let Some(t) = t {
            t.clear();
        }
    });
}

/// Syncs now unless a sync is already running or nobody is signed in.
pub fn sync_now(s: Sync) {
    let Some(sess) = session() else { return };
    if BUSY.replace(true) {
        AGAIN.set(true);
        return;
    }
    AGAIN.set(false);
    LAST.set(js_sys::Date::now());
    s.status.set(Status::Syncing);
    leptos::task::spawn_local(async move {
        let r = sync(&sess).await;
        BUSY.set(false);
        let again = AGAIN.replace(false) && r.is_ok();
        match r {
            Ok(changed) => {
                s.status.set(Status::Synced(js_sys::Date::now()));
                if changed {
                    s.pulled.update(|n| *n += 1);
                }
            }
            Err(Error::SignedOut) => {
                forget(s);
                s.status.set(Status::Failed(
                    "You were signed out (the profile was deleted, or the session expired).".into(),
                ));
            }
            Err(e) => s.status.set(Status::Failed(e.to_string())),
        }
        if again {
            sync_now(s);
        }
    });
}

enum Error {
    Off,
    Offline,
    SignedOut,
    Wrong,
    Taken,
    TooMany,
    Locked,
    TooBig,
    Server,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Error::Off => "Profiles aren\u{2019}t switched on for this site yet.",
            Error::Offline => "Couldn\u{2019}t reach the server. Check your connection.",
            Error::SignedOut => "Signed out.",
            Error::Wrong => "Wrong username or password.",
            Error::Taken => "That username is taken.",
            Error::TooMany => "Too many new profiles from this network. Try again in an hour.",
            Error::Locked => "Too many wrong passwords. Try again in 15 minutes.",
            Error::TooBig => "Your progress is too large to sync.",
            Error::Server => "Something went wrong on the server. Try again.",
        })
    }
}

fn status_error(code: u16) -> Error {
    match code {
        503 => Error::Off,
        401 => Error::SignedOut,
        413 => Error::TooBig,
        _ => Error::Server,
    }
}

async fn send(req: Result<Request, gloo_net::Error>) -> Result<(u16, serde_json::Value), Error> {
    let res = req
        .map_err(|_| Error::Offline)?
        .send()
        .await
        .map_err(|_| Error::Offline)?;
    let code = res.status();
    let body = res.text().await.unwrap_or_default();
    Ok((code, serde_json::from_str(&body).unwrap_or_default()))
}

fn with_json(r: RequestBuilder, v: &serde_json::Value) -> Result<Request, gloo_net::Error> {
    r.header("content-type", "application/json")
        .body(v.to_string())
}

fn authed(r: RequestBuilder, s: &Session) -> RequestBuilder {
    r.header("authorization", &format!("Bearer {}", s.token))
}

fn local_progress() -> Progress {
    KEYS.iter()
        .filter_map(|k| Some((k.to_string(), util::store_get(k)?)))
        .collect()
}

/// One round of sync. `Ok(true)` when progress from another device came in.
async fn sync(s: &Session) -> Result<bool, Error> {
    let (code, v) = send(authed(Request::get("/api/progress"), s).build()).await?;
    if code != 200 {
        return Err(status_error(code));
    }
    let (mut rev, mut remote) = parse_progress(&v);
    let mut changed = false;
    // A 409 means another device saved in between: merge with that and try again.
    for _ in 0..4 {
        let local = local_progress();
        let merged = merge(&local, &remote);
        for (k, val) in &merged {
            if local.get(k) != Some(val) {
                util::store_set(k, val);
                changed = true;
            }
        }
        if merged == remote {
            return Ok(changed);
        }
        let body = serde_json::json!({ "rev": rev, "data": merged });
        let (code, v) = send(with_json(authed(Request::put("/api/progress"), s), &body)).await?;
        match code {
            200 => return Ok(changed),
            409 => (rev, remote) = parse_progress(&v),
            c => return Err(status_error(c)),
        }
    }
    Err(Error::Server)
}

fn parse_progress(v: &serde_json::Value) -> (u64, Progress) {
    let rev = v["rev"].as_u64().unwrap_or(0);
    let data = v["data"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| KEYS.contains(&k.as_str()))
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    (rev, data)
}

/// PBKDF2-SHA256(password, "hindsight-v1:" + name), 32 bytes as hex.
async fn derive_key(name: &str, password: &str) -> Result<String, Error> {
    let subtle = util::window().crypto().map_err(|_| Error::Server)?.subtle();
    let pw = js_sys::Uint8Array::from(password.as_bytes());
    let usages = js_sys::Array::of1(&JsValue::from_str("deriveBits"));
    let base = subtle
        .import_key_with_str("raw", &pw, "PBKDF2", false, &usages)
        .map_err(|_| Error::Server)?;
    let base: web_sys::CryptoKey = JsFuture::from(base)
        .await
        .map_err(|_| Error::Server)?
        .unchecked_into();
    let salt = js_sys::Uint8Array::from(format!("hindsight-v1:{name}").as_bytes());
    let params = web_sys::Pbkdf2Params::new("PBKDF2", &JsValue::from_str("SHA-256"), ROUNDS, &salt);
    let bits = subtle
        .derive_bits_with_object(&params, &base, 256)
        .map_err(|_| Error::Server)?;
    let bits = JsFuture::from(bits).await.map_err(|_| Error::Server)?;
    Ok(js_sys::Uint8Array::new(&bits)
        .to_vec()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Signs this device out (local progress stays).
fn forget(s: Sync) {
    for k in [STORE, PIC, SINCE] {
        util::store_remove(k);
    }
    s.who.set(None);
    s.picture.set(None);
    s.since.set(None);
}

/// Picture, sign-up date and display name from the server.
async fn load_account(s: Sync) {
    let Some(sess) = session() else { return };
    let Ok((200, v)) = send(authed(Request::get("/api/account"), &sess).build()).await else {
        return;
    };
    match v["picture"].as_str() {
        Some(p) => util::store_set(PIC, p),
        None => util::store_remove(PIC),
    }
    s.picture.set(v["picture"].as_str().map(String::from));
    if let Some(t) = v["created"].as_f64() {
        util::store_set(SINCE, &t.to_string());
        s.since.set(Some(t));
    }
    if let Some(n) = v["name"].as_str().filter(|n| *n != sess.name) {
        util::store_set(STORE, &format!("{n}\t{}", sess.token));
        s.who.set(Some(n.to_string()));
    }
}

pub fn valid_name(n: &str) -> bool {
    (3..=24).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Signs in, or creates the profile first; then syncs.
async fn enter(s: Sync, name: String, password: String, create: bool) -> Result<(), Error> {
    let name = name.trim().to_string();
    // The key is salted with the lower-case name: sign-in ignores case.
    let key = derive_key(&name.to_ascii_lowercase(), &password).await?;
    let path = if create {
        "/api/account/signup"
    } else {
        "/api/account/login"
    };
    let body = serde_json::json!({ "name": name, "key": key });
    let (code, v) = send(with_json(Request::post(path), &body)).await?;
    match (code, v["error"].as_str()) {
        (200, _) => {}
        (401, _) => return Err(Error::Wrong),
        (409, _) => return Err(Error::Taken),
        (429, Some("locked")) => return Err(Error::Locked),
        (429, _) => return Err(Error::TooMany),
        (c, _) => return Err(status_error(c)),
    }
    let (Some(name), Some(token)) = (v["name"].as_str(), v["token"].as_str()) else {
        return Err(Error::Server);
    };
    util::store_set(STORE, &format!("{name}\t{token}"));
    s.who.set(Some(name.to_string()));
    LAST.set(f64::NEG_INFINITY);
    sync_now(s);
    leptos::task::spawn_local(load_account(s));
    Ok(())
}

async fn leave(s: Sync, delete: bool) -> Result<(), Error> {
    let Some(sess) = session() else { return Ok(()) };
    let req = if delete {
        authed(Request::delete("/api/account"), &sess)
    } else {
        authed(Request::post("/api/account/logout"), &sess)
    };
    let (code, _) = send(req.build()).await?;
    if delete && code != 200 && code != 401 {
        return Err(status_error(code));
    }
    forget(s);
    s.status.set(Status::Idle);
    Ok(())
}

const GAMES: &str = "games_log";

/// The player's reviewed games on this device.
pub fn games() -> Vec<review_core::played::Played> {
    util::store_get(GAMES)
        .map(|s| review_core::played::parse(&s))
        .unwrap_or_default()
}

/// Logs a finished review of the player's own game.
pub fn record_game(p: review_core::played::Played) {
    let log = review_core::played::record(&games(), p);
    util::store_set(GAMES, &review_core::played::format(&log));
}

/// Side of the square picture kept for a profile (px).
const PIC_SIZE: u32 = 192;

/// The chosen image cropped to a centred square and shrunk to a small JPEG data URL.
async fn shrink(file: web_sys::File) -> Result<String, String> {
    let bad = || "That file couldn\u{2019}t be read as a picture.".to_string();
    let url = web_sys::Url::create_object_url_with_blob(&file).map_err(|_| bad())?;
    let img = web_sys::HtmlImageElement::new().map_err(|_| bad())?;
    img.set_src(&url);
    let loaded = JsFuture::from(img.decode()).await;
    let _ = web_sys::Url::revoke_object_url(&url);
    loaded.map_err(|_| bad())?;
    let (w, h) = (img.natural_width() as f64, img.natural_height() as f64);
    let side = w.min(h);
    if side < 1.0 {
        return Err(bad());
    }
    let canvas: web_sys::HtmlCanvasElement = util::window()
        .document()
        .and_then(|d| d.create_element("canvas").ok())
        .ok_or_else(bad)?
        .unchecked_into();
    canvas.set_width(PIC_SIZE);
    canvas.set_height(PIC_SIZE);
    let ctx: web_sys::CanvasRenderingContext2d = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .ok_or_else(bad)?
        .unchecked_into();
    let s = PIC_SIZE as f64;
    // JPEG has no transparency: see-through parts of a PNG or WebP turn white, not black.
    ctx.set_fill_style_str("#fff");
    ctx.fill_rect(0.0, 0.0, s, s);
    ctx.draw_image_with_html_image_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        &img,
        (w - side) / 2.0,
        (h - side) / 2.0,
        side,
        side,
        0.0,
        0.0,
        s,
        s,
    )
    .map_err(|_| bad())?;
    for q in [0.85, 0.7, 0.5] {
        let data = canvas
            .to_data_url_with_type_and_encoder_options("image/jpeg", &JsValue::from_f64(q))
            .map_err(|_| bad())?;
        if data.len() < 46_000 {
            return Ok(data);
        }
    }
    Err(bad())
}

/// Saves (or with `None` removes) the profile picture.
async fn set_picture(s: Sync, pic: Option<String>) -> Result<(), String> {
    let Some(sess) = session() else { return Ok(()) };
    let body = serde_json::json!({ "picture": pic.clone().unwrap_or_default() });
    match send(with_json(
        authed(Request::put("/api/account/picture"), &sess),
        &body,
    ))
    .await
    {
        Ok((200, _)) => {
            match &pic {
                Some(p) => util::store_set(PIC, p),
                None => util::store_remove(PIC),
            }
            s.picture.set(pic);
            Ok(())
        }
        Ok((c, _)) => Err(status_error(c).to_string()),
        Err(e) => Err(e.to_string()),
    }
}

const ICON: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8.5" r="3.6"/><path d="M5.5 19.5a6.5 6.5 0 0 1 13 0"/></svg>"#;

/// A round profile picture: the photo, else the name's first letter, else a person icon.
#[component]
pub fn Avatar(#[prop(optional)] class: &'static str) -> impl IntoView {
    let s = ctx();
    view! {
        <span class=format!("avatar-c {class}")>
            {move || match (s.picture.get(), s.who.get()) {
                (Some(p), Some(_)) => view! { <img src=p alt=""/> }.into_any(),
                (_, Some(n)) => view! { <span class="avatar-letter">{n.chars().next().unwrap_or('?').to_uppercase().to_string()}</span> }.into_any(),
                _ => view! { <span class="avatar-none" inner_html=ICON></span> }.into_any(),
            }}
        </span>
    }
}

/// Top bar link to the profile page.
#[component]
pub fn ProfileButton(active: Signal<bool>) -> impl IntoView {
    let s = ctx();
    view! {
        <a class="profile-btn" href="#/account" class:on=move || s.who.get().is_some()
            class:active=move || active.get()
            aria-current=move || active.get().then_some("page")
            aria-label=move || match s.who.get() { Some(n) => format!("Profile: {n}"), None => "Profile".into() }
            title=move || match s.who.get() { Some(n) => format!("Signed in as {n}"), None => "Sign in to sync progress".into() }>
            <Avatar/>
        </a>
    }
}

fn ago(ms: f64) -> String {
    let s = ((js_sys::Date::now() - ms) / 1000.0).max(0.0) as u64;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

fn month_year(ms: f64) -> String {
    let d = js_sys::Date::new(&JsValue::from_f64(ms));
    const M: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!("{} {}", M[d.get_month() as usize % 12], d.get_full_year())
}

/// Progress on this device, for the stat tiles.
struct Stats {
    rating: Option<i32>,
    played: u32,
    streak: u32,
    lines: usize,
    openings: usize,
    due: usize,
}

fn stats() -> Stats {
    let played = util::store_get("puz_played")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    Stats {
        rating: util::store_get("puz_rating")
            .and_then(|v| v.parse().ok())
            .filter(|_| played > 0),
        played,
        streak: crate::pages::learn::streak(),
        lines: crate::pages::learn::all_memory()
            .iter()
            .filter(|(_, m)| m.level >= 1)
            .count(),
        openings: util::store_get("op_learned")
            .map(|v| v.split(',').filter(|x| !x.trim().is_empty()).count())
            .unwrap_or(0),
        due: crate::pages::learn::due().len(),
    }
}

fn tiles(st: &Stats) -> impl IntoView {
    let tile = |n: String, label: &'static str, href: &'static str, icon: Option<&'static str>| {
        view! {
            <a class="acct-tile" href=href>
                <span class="acct-tile-n">
                    {icon.map(|i| view! { <span class="acct-tile-ico" inner_html=crate::ui::icons::ui(i)></span> })}
                    {n}
                </span>
                <span class="acct-tile-l">{label}</span>
            </a>
        }
    };
    view! {
        <div class="acct-tiles">
            {tile(st.rating.map(|r| r.to_string()).unwrap_or("\u{2013}".into()), "Puzzle rating", "#/puzzles", None)}
            {tile(st.played.to_string(), "Puzzles played", "#/puzzles", None)}
            {tile(st.streak.to_string(), "Day streak", "#/openings", (st.streak > 0).then_some("flame"))}
            {tile(st.lines.to_string(), "Course lines learned", "#/openings", None)}
            {tile(st.openings.to_string(), "Openings learned", "#/openings", None)}
            {tile(st.due.to_string(), "Lines to review today", "#/learn/review", None)}
        </div>
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The opening played most with one colour, its record, and the next few.
fn side_card(log: &[review_core::played::Played], white: bool) -> impl IntoView {
    let mine: Vec<_> = log.iter().filter(|p| p.white == white).cloned().collect();
    let fams = review_core::played::families(&mine);
    let side = if white { "White" } else { "Black" };
    let head = view! {
        <p class="acct-side-head">
            <span class=format!("side-dot {}", side.to_lowercase())></span>
            {format!("As {side}")}
            <span class="muted small">{plural(mine.len(), "game", "games")}</span>
        </p>
    };
    let Some(top) = fams.first().cloned() else {
        return view! {
            <div class="acct-side">
                {head}
                <p class="muted small">{format!("No games as {side} yet.")}</p>
            </div>
        }
        .into_any();
    };
    let variation = top
        .top_line
        .0
        .split_once(':')
        .map(|(_, v)| v.trim().to_string())
        .filter(|_| top.top_line.1 > 1 || top.games == 1);
    let pct = |n: usize| n as f64 * 100.0 / top.games.max(1) as f64;
    let share = top.games * 100 / mine.len().max(1);
    let max = top.games.max(1);
    let others = fams
        .iter()
        .skip(1)
        .take(4)
        .map(|f| {
            view! {
                <li>
                    <span class="acct-fav-name">{f.name.clone()}</span>
                    <span class="acct-fav-bar"><span style=format!("width:{}%", f.games * 100 / max)></span></span>
                    <span class="muted small">{f.games}</span>
                </li>
            }
        })
        .collect_view();
    let has_others = fams.len() > 1;
    view! {
        <div class="acct-side">
            {head}
            <p class="acct-fav-top">{top.name.clone()}</p>
            {variation.map(|v| view! { <p class="muted acct-fav-var">{v}</p> })}
            <p class="acct-fav-meta">
                {format!("{} \u{b7} {share}% of your {side} games", plural(top.games, "game", "games"))}
                {top.accuracy.map(|a| format!(" \u{b7} {a:.0}% accuracy"))}
            </p>
            <div class="acct-wdl" title="Wins, draws and losses">
                <span class="w" style=format!("width:{}%", pct(top.wins))></span>
                <span class="d" style=format!("width:{}%", pct(top.draws))></span>
                <span class="l" style=format!("width:{}%", pct(top.losses))></span>
            </div>
            <p class="muted small">{format!("{} won \u{b7} {} drawn \u{b7} {} lost", top.wins, top.draws, top.losses)}</p>
            {has_others.then(|| view! {
                <p class="acct-fav-label acct-also">"Also played"</p>
                <ul class="acct-fav-list">{others}</ul>
            })}
        </div>
    }
    .into_any()
}

/// Favourite openings as White and as Black, from scanned and reviewed games.
fn favourites() -> impl IntoView {
    let sc = crate::services::scan::ctx();
    let s = ctx();
    move || {
        sc.found.track();
        s.pulled.track();
        let log = crate::services::scan::all_games();
        if log.is_empty() {
            let linked = !sc.linked.get().accounts().is_empty();
            return view! {
                <div class="acct-fav empty-fav">
                    <p class="acct-fav-label">"Favorite openings"</p>
                    <p class="muted">{if linked {
                        "Your games show up here as soon as the scan of your linked account finds them."
                    } else {
                        "Link your chess.com or Lichess account below and every game you\u{2019}ve played is scanned for the openings you play most. Games you review count too."
                    }}</p>
                </div>
            }
            .into_any();
        }
        view! {
            <div class="acct-fav">
                {side_card(&log, true)}
                {side_card(&log, false)}
            </div>
        }
        .into_any()
    }
}

/// chess.com and Lichess accounts linked to the profile, with the scan's progress.
fn linked_accounts() -> impl IntoView {
    use crate::app::Site;
    let sc = crate::services::scan::ctx();
    let row = move |site: Site| {
        let input = RwSignal::new(String::new());
        let busy = RwSignal::new(false);
        let err = RwSignal::new(None::<String>);
        let link = move || {
            let name = input.get_untracked().trim().to_string();
            if name.is_empty() || busy.get_untracked() {
                return;
            }
            busy.set(true);
            err.set(None);
            leptos::task::spawn_local(async move {
                // Checks the account exists before linking it.
                let r = crate::services::api::archives(site, &name).await;
                match r {
                    Ok(_) => {
                        // The name as the player writes it, when the site says.
                        let clean = review_core::chesscom::clean_username(&name);
                        let p = crate::services::api::profile(site, &clean).await;
                        let shown = p
                            .and_then(|p| {
                                p.url
                                    .and_then(|u| {
                                        u.trim_end_matches('/').rsplit('/').next().map(String::from)
                                    })
                                    .or(Some(p.username))
                            })
                            .filter(|n| n.eq_ignore_ascii_case(&clean))
                            .unwrap_or(clean);
                        busy.set(false);
                        input.set(String::new());
                        crate::services::scan::set_link(sc, site, &shown);
                    }
                    Err(e) => {
                        busy.set(false);
                        err.set(Some(e.msg));
                    }
                }
            });
        };
        let slug = if site == Site::Lichess {
            "lichess"
        } else {
            "chesscom"
        };
        view! {
            <div class="acct-link" data-site=slug>
                <span class="acct-link-site">{site.name()}</span>
                {move || match crate::services::scan::account(&sc.linked.get(), site) {
                    Some(name) => {
                        let games = crate::app::Route::Games { site, user: name.clone(), month: None }.to_hash();
                        let status = move || {
                            sc.found.track();
                            let p = sc.progress.get();
                            if p.site == Some(site) && p.total > 0 {
                                format!("Scanning games\u{2026} {} of {} months", p.done, p.total)
                            } else {
                                let n = crate::services::scan::scanned_for(site);
                                plural(n, "game scanned", "games scanned")
                            }
                        };
                        view! {
                            <a class="acct-link-name" href=games>{name}</a>
                            <span class="muted small acct-link-status">{status}</span>
                            <button class="btn sm ghost" on:click=move |_| crate::services::scan::set_link(sc, site, "")>"Unlink"</button>
                        }.into_any()
                    }
                    None => view! {
                        <form class="acct-link-form" on:submit=move |ev| { ev.prevent_default(); link(); }>
                            <input type="text" autocapitalize="none" spellcheck="false" maxlength="40"
                                placeholder=format!("{} username", site.name()) aria-label=format!("{} username", site.name())
                                prop:value=move || input.get() on:input=move |ev| input.set(event_target_value(&ev))/>
                            <button type="submit" class="btn sm" disabled=move || busy.get() || input.get().trim().is_empty()>
                                {move || if busy.get() { "Checking\u{2026}" } else { "Link" }}
                            </button>
                        </form>
                        <p class="err small">{move || err.get()}</p>
                    }.into_any(),
                }}
            </div>
        }
    };
    let any = move || !sc.linked.get().accounts().is_empty();
    let scanning = move || sc.progress.get().total > 0;
    view! {
        <div class="acct-links">
            {row(Site::ChessCom)}
            {row(Site::Lichess)}
            <p class="err small">{move || sc.progress.get().error.map(|e| format!("Scan stopped: {e}"))}</p>
            {move || any().then(|| view! {
                <p class="muted small acct-links-note">
                    "Openings are read from every game you\u{2019}ve played with the opening book. Review a game for its accuracy too. "
                    <button class="link-btn" disabled=scanning
                        on:click=move |_| crate::services::scan::run(sc, true)>"Rescan now"</button>
                </p>
            })}
        </div>
    }
}

/// Light, dark or the system's choice; kept per device.
fn appearance() -> impl IntoView {
    let theme = RwSignal::new(util::theme());
    let opt = move |value: &'static str, label: &'static str| {
        view! {
            <button type="button" class="site-opt" class:active=move || theme.get() == value
                aria-pressed=move || (theme.get() == value).to_string()
                on:click=move |_| { util::set_theme(value, true); theme.set(value.to_string()); }>{label}</button>
        }
    };
    let pieces = expect_context::<crate::ui::board::Pieces>().0;
    let sets = crate::ui::board::PIECE_SETS
        .iter()
        .map(|&(key, label, _)| {
            view! {
                <button type="button" class="piece-opt" class:active=move || pieces.get() == key
                    aria-pressed=move || (pieces.get() == key).to_string()
                    on:click=move |_| { util::store_set("pieces", key); pieces.set(key); }>
                    // Drawn from the set's own sprite so each option shows its pieces.
                    <span class="piece-opt-img" inner_html=piece_sample(key)></span>
                    <span>{label}</span>
                </button>
            }
        })
        .collect_view();
    view! {
        <div class="acct-appearance">
            <span class="acct-fav-label">"Appearance"</span>
            <div class="site-pick" role="group" aria-label="Appearance">
                {opt("", "Auto")}{opt("light", "Light")}{opt("dark", "Dark")}
            </div>
        </div>
        <div class="acct-appearance acct-pieces">
            <span class="acct-fav-label">"Pieces"</span>
            <div class="piece-pick" role="group" aria-label="Piece set">{sets}</div>
        </div>
    }
}

/// A white and a black knight from one piece set, as a standalone picture (an image, so its
/// ids and styles can't clash with the set in use).
fn piece_sample(key: &str) -> String {
    let sprite = crate::ui::board::sprite(key);
    let pick = |id: &str| {
        let start = sprite.find(&format!(r#"id="{id}""#)).unwrap_or(0);
        let open = sprite[..start].rfind('<').unwrap_or(0);
        let tag = &sprite[open..start];
        let close = if tag.starts_with("<svg") {
            "</svg>"
        } else {
            "</g>"
        };
        // Nested elements of the same kind: find the matching close by counting.
        let name = if close == "</svg>" { "<svg" } else { "<g" };
        let (mut depth, mut i) = (0i32, open);
        while i < sprite.len() {
            if sprite[i..].starts_with(name) {
                depth += 1;
                i += name.len();
            } else if sprite[i..].starts_with(close) {
                depth -= 1;
                i += close.len();
                if depth == 0 {
                    break;
                }
            } else {
                i += sprite[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
        sprite[open..i].to_string()
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 80 40"><g>{}</g><g transform="translate(40 0)">{}</g></svg>"#,
        pick("wn"),
        pick("bn")
    );
    let data: String = js_sys::encode_uri_component(&svg).into();
    format!(r#"<img alt="" src="data:image/svg+xml,{data}">"#)
}

fn course_rows() -> impl IntoView {
    let mem = crate::pages::learn::all_memory();
    review_core::course::courses()
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let total = c.chapters.len();
            let done = (0..total)
                .filter(|&i| {
                    let k = crate::pages::learn::chapter_key(c, i);
                    mem.iter().any(|(mk, m)| *mk == k && m.level >= 1)
                })
                .count();
            view! {
                <a class="acct-course" href=crate::app::Route::Course(ci).to_hash()>
                    <span class="acct-course-name">{c.name.clone()}</span>
                    <span class="op-bar"><span style=format!("width:{}%", done * 100 / total.max(1))></span></span>
                    <span class="muted small">{format!("{done}/{total}")}</span>
                </a>
            }
        })
        .collect_view()
}

#[component]
pub fn Account() -> impl IntoView {
    let s = ctx();
    let name = RwSignal::new(String::new());
    let pass = RwSignal::new(String::new());
    let create = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let err = RwSignal::new(None::<String>);
    // Re-renders "x min ago".
    let tick = RwSignal::new(0u32);
    if let Ok(t) = set_interval_with_handle(
        move || tick.update(|n| *n += 1),
        std::time::Duration::from_secs(20),
    ) {
        on_cleanup(move || t.clear());
    }

    let ok = move || valid_name(name.get().trim()) && pass.get().len() >= 8;
    let submit = move || {
        if busy.get_untracked() || !ok() {
            return;
        }
        busy.set(true);
        err.set(None);
        leptos::task::spawn_local(async move {
            let r = enter(
                s,
                name.get_untracked(),
                pass.get_untracked(),
                create.get_untracked(),
            )
            .await;
            busy.set(false);
            match r {
                Ok(()) => pass.set(String::new()),
                Err(e) => err.set(Some(e.to_string())),
            }
        });
    };
    let out = move |delete: bool| {
        if delete
            && !util::window()
                .confirm_with_message(
                    "Delete this profile and the progress saved with it? Progress on this device stays.",
                )
                .unwrap_or(false)
        {
            return;
        }
        busy.set(true);
        err.set(None);
        leptos::task::spawn_local(async move {
            let r = leave(s, delete).await;
            busy.set(false);
            if let Err(e) = r {
                err.set(Some(e.to_string()));
            }
        });
    };
    let picture = move |pic: Option<web_sys::File>| {
        busy.set(true);
        err.set(None);
        leptos::task::spawn_local(async move {
            let r = match pic {
                Some(f) => match shrink(f).await {
                    Ok(p) => set_picture(s, Some(p)).await,
                    Err(e) => Err(e),
                },
                None => set_picture(s, None).await,
            };
            busy.set(false);
            if let Err(e) = r {
                err.set(Some(e));
            }
        });
    };
    let on_file = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let file = input.files().and_then(|f| f.get(0));
        input.set_value("");
        if let Some(f) = file {
            picture(Some(f));
        }
    };

    let signed_in = move || {
        // Redrawn when a sync brings progress from another device.
        s.pulled.track();
        let st = stats();
        view! {
            <div class="acct-head">
                <label class="acct-pic" title="Change picture">
                    <Avatar class="big"/>
                    <span class="acct-pic-edit" inner_html=crate::ui::icons::ui("camera")></span>
                    <input type="file" accept="image/*" class="visually-hidden" on:change=on_file
                        disabled=move || busy.get() aria-label="Change profile picture"/>
                </label>
                <div class="acct-id">
                    <h1>{move || s.who.get().unwrap_or_default()}</h1>
                    <p class="muted acct-meta">
                        {move || s.since.get().map(|t| format!("Member since {}", month_year(t)))}
                        <span class="acct-sync" class:bad=move || matches!(s.status.get(), Status::Failed(_))>{move || {
                            tick.track();
                            match s.status.get() {
                                Status::Idle => "Not synced yet".to_string(),
                                Status::Syncing => "Syncing\u{2026}".into(),
                                Status::Synced(t) => format!("Synced {}", ago(t)),
                                Status::Failed(e) => format!("Not synced: {e}"),
                            }
                        }}</span>
                    </p>
                </div>
                <div class="acct-head-btns">
                    <button class="btn acct-sync-btn" disabled=move || busy.get() || s.status.get() == Status::Syncing
                        on:click=move |_| sync_now(s)>"Sync now"</button>
                    {move || s.picture.get().is_some().then(|| view! {
                        <button class="link-btn acct-pic-remove" disabled=move || busy.get() on:click=move |_| picture(None)>"Remove picture"</button>
                    })}
                </div>
            </div>
            <p class="err">{move || err.get()}</p>
            {tiles(&st)}
            <h3 class="op-section">"Your openings"</h3>
            {favourites()}
            <h3 class="op-section">"Linked accounts"</h3>
            {linked_accounts()}
            <h3 class="op-section">"Courses"</h3>
            <div class="acct-courses">{course_rows()}</div>
            {appearance()}
            <div class="acct-foot">
                <button class="btn acct-signout" disabled=move || busy.get() on:click=move |_| out(false)>"Sign out"</button>
                <button class="btn ghost acct-delete" disabled=move || busy.get() on:click=move |_| out(true)>"Delete profile"</button>
            </div>
        }
    };
    let signed_out = move || {
        let st = stats();
        view! {
            <div class="acct-split">
                <form class="acct-form" on:submit=move |ev| { ev.prevent_default(); submit(); }>
                    <span class="acct-pic"><Avatar class="big"/></span>
                    <h1>{move || if create.get() { "Create a profile" } else { "Sign in" }}</h1>
                    <p class="muted">"Keep your courses, openings and puzzle rating on every device."</p>
                    <label>"Username"
                        <input type="text" autocomplete="username" autocapitalize="none" spellcheck="false" maxlength="24"
                            prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                    </label>
                    <label>"Password"
                        <input type="password" minlength="8"
                            autocomplete=move || if create.get() { "new-password" } else { "current-password" }
                            prop:value=move || pass.get() on:input=move |ev| pass.set(event_target_value(&ev))/>
                    </label>
                    <p class="form-hint show">{move || if create.get() {
                        "3\u{2013}24 letters, numbers, - or _. Password at least 8 characters. There\u{2019}s no email, so write the password down: it can\u{2019}t be reset."
                    } else { "" }}</p>
                    <button type="submit" class="btn primary acct-submit" disabled=move || busy.get() || !ok()>
                        {move || match (busy.get(), create.get()) {
                            (true, _) => "Please wait\u{2026}",
                            (false, true) => "Create profile",
                            (false, false) => "Sign in",
                        }}
                    </button>
                    <p class="err">{move || err.get()}</p>
                    <button type="button" class="link-btn" on:click=move |_| { create.update(|c| *c = !*c); err.set(None); }>
                        {move || if create.get() { "I already have a profile" } else { "New here? Create a profile" }}
                    </button>
                </form>
                <div class="acct-preview">
                    <h3 class="op-section">"On this device"</h3>
                    <p class="muted small">"Signing in keeps all of this and adds it to your profile."</p>
                    {tiles(&st)}
                    {favourites()}
                    <h3 class="op-section">"Linked accounts"</h3>
                    {linked_accounts()}
                    {appearance()}
                </div>
            </div>
        }
    };
    view! {
        <section class="acct">
            {move || if s.who.get().is_some() { signed_in().into_any() } else { signed_out().into_any() }}
        </section>
    }
}
