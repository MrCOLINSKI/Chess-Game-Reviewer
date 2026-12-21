//! Signing in and out, and syncing progress with the server: the shared [`Sync`] state,
//! the requests and the key derivation.
use crate::util;
use gloo_net::http::{Request, RequestBuilder};
use leptos::prelude::*;
use review_core::sync::{merge, Progress, KEYS};
use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

pub(super) const STORE: &str = "profile";
pub(super) const PIC: &str = "profile_pic";
const SINCE: &str = "profile_since";
const ROUNDS: u32 = 600_000;
/// Minimum time between automatic syncs (ms).
const QUIET_MS: f64 = 15_000.0;

#[derive(Clone, PartialEq)]
pub(super) struct Session {
    pub name: String,
    token: String,
}

/// The profile signed in on this device. A damaged stored value is dropped, so the page
/// shows "signed out" instead of failing every sync.
pub(super) fn session() -> Option<Session> {
    let s = util::store_get(STORE)?;
    let ok = s.split_once('\t').filter(|(name, token)| {
        valid_name(name)
            && token.len() == 64
            && token
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    });
    let Some((name, token)) = ok else {
        util::store_remove(STORE);
        return None;
    };
    Some(Session {
        name: name.into(),
        token: token.into(),
    })
}

#[derive(Clone, PartialEq)]
pub(crate) enum Status {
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

pub(super) enum Error {
    Off,
    Offline,
    SignedOut,
    Wrong,
    Taken,
    TooMany,
    Locked,
    TooBig,
    /// The server's daily limit on saves for one profile.
    Busy,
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
            Error::Busy => {
                "Saved on this device. Syncing has paused for today: try again tomorrow."
            }
            Error::Server => "Something went wrong on the server. Try again.",
        })
    }
}

pub(super) fn status_error(code: u16) -> Error {
    match code {
        // No profile server behind this address.
        503 | 404 | 405 => Error::Off,
        401 => Error::SignedOut,
        413 => Error::TooBig,
        429 => Error::Busy,
        _ => Error::Server,
    }
}

/// Give up on a request after this long, so "Syncing…" doesn't hang on a stalled network.
const TIMEOUT_MS: i32 = 20_000;

pub(super) async fn send(
    req: Result<Request, gloo_net::Error>,
) -> Result<(u16, serde_json::Value), Error> {
    let req = req.map_err(|_| Error::Offline)?;
    let call = async move {
        let res = req.send().await.map_err(|_| Error::Offline)?;
        let code = res.status();
        let body = res.text().await.unwrap_or_default();
        match serde_json::from_str(&body) {
            Ok(v) => Ok((code, v)),
            // The server always answers in JSON: a page instead means no profile server.
            Err(_) if code == 200 => Err(Error::Off),
            Err(_) => Ok((code, serde_json::Value::Null)),
        }
    };
    let timeout = JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
        let _ = util::window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, TIMEOUT_MS);
    }));
    match futures::future::select(Box::pin(call), timeout).await {
        futures::future::Either::Left((r, _)) => r,
        futures::future::Either::Right(_) => Err(Error::Offline),
    }
}

pub(super) fn with_json(
    r: RequestBuilder,
    v: &serde_json::Value,
) -> Result<Request, gloo_net::Error> {
    r.header("content-type", "application/json")
        .body(v.to_string())
}

pub(super) fn authed(r: RequestBuilder, s: &Session) -> RequestBuilder {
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

pub(super) fn valid_name(n: &str) -> bool {
    (3..=24).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Signs in, or creates the profile first; then syncs.
pub(super) async fn enter(
    s: Sync,
    name: String,
    password: String,
    create: bool,
) -> Result<(), Error> {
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

pub(super) async fn leave(s: Sync, delete: bool) -> Result<(), Error> {
    let Some(sess) = session() else { return Ok(()) };
    let req = if delete {
        authed(Request::delete("/api/account"), &sess)
    } else {
        authed(Request::post("/api/account/logout"), &sess)
    };
    let sent = send(req.build()).await;
    // Deleting must reach the server. Signing out works offline too: the token is dropped
    // from this device, so nobody here can use it again.
    if delete {
        let (code, _) = sent?;
        if code != 200 && code != 401 {
            return Err(status_error(code));
        }
    }
    forget(s);
    s.status.set(Status::Idle);
    Ok(())
}
