//! Profiles: sign in with a username and password and course, opening and puzzle progress
//! follows you to every device. The server side is `functions/api/[[route]].js`.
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
    pub status: RwSignal<Status>,
    pub pulled: RwSignal<u32>,
}

pub fn ctx() -> Sync {
    expect_context::<Sync>()
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LAST: Cell<f64> = const { Cell::new(f64::NEG_INFINITY) };
}

/// Sets up the shared state and the automatic syncs: now, when the tab comes back into
/// view, on navigation and every minute while open (each at most every 15 s).
pub fn start() {
    let s = Sync {
        who: RwSignal::new(session().map(|s| s.name)),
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
        return;
    }
    LAST.set(js_sys::Date::now());
    s.status.set(Status::Syncing);
    leptos::task::spawn_local(async move {
        let r = sync(&sess).await;
        BUSY.set(false);
        match r {
            Ok(changed) => {
                s.status.set(Status::Synced(js_sys::Date::now()));
                if changed {
                    s.pulled.update(|n| *n += 1);
                }
            }
            Err(Error::SignedOut) => {
                forget();
                s.who.set(None);
                s.status.set(Status::Failed(
                    "You were signed out (the profile was deleted, or the session expired).".into(),
                ));
            }
            Err(e) => s.status.set(Status::Failed(e.to_string())),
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
            Error::Server => "Something went wrong on the server. Try again.",
        })
    }
}

fn status_error(code: u16) -> Error {
    match code {
        503 => Error::Off,
        401 => Error::SignedOut,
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

fn forget() {
    util::store_remove(STORE);
}

fn valid_name(n: &str) -> bool {
    (3..=24).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Signs in, or creates the profile first; then syncs.
async fn enter(s: Sync, name: String, password: String, create: bool) -> Result<(), Error> {
    let name = name.trim().to_ascii_lowercase();
    let key = derive_key(&name, &password).await?;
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
    forget();
    s.who.set(None);
    s.status.set(Status::Idle);
    Ok(())
}

const ICON: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/></svg>"#;

/// Top bar link to the profile page; a dot shows when signed in.
#[component]
pub fn ProfileButton(active: Signal<bool>) -> impl IntoView {
    let s = ctx();
    view! {
        <a class="sound-btn profile-btn" href="#/account" class:on=move || s.who.get().is_some()
            class:active=move || active.get()
            aria-label=move || match s.who.get() { Some(n) => format!("Profile: {n}"), None => "Profile".into() }
            title=move || match s.who.get() { Some(n) => format!("Signed in as {n}"), None => "Sign in to sync progress".into() }
            inner_html=ICON></a>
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

    let signed_in = move || {
        let who = s.who.get().unwrap_or_default();
        view! {
            <h1>"Profile"</h1>
            <p class="acct-who">"Signed in as "<b>{who}</b></p>
            <p class="muted acct-status">{move || {
                tick.track();
                match s.status.get() {
                    Status::Idle => "Your courses, learned openings and puzzle rating sync to every device you sign in on.".to_string(),
                    Status::Syncing => "Syncing\u{2026}".into(),
                    Status::Synced(t) => format!("Progress synced {}.", ago(t)),
                    Status::Failed(e) => format!("Not synced: {e}"),
                }
            }}</p>
            <div class="row acct-actions">
                <button class="btn primary" disabled=move || busy.get() || s.status.get() == Status::Syncing
                    on:click=move |_| sync_now(s)>"Sync now"</button>
                <button class="btn" disabled=move || busy.get() on:click=move |_| out(false)>"Sign out"</button>
                <button class="btn ghost acct-delete" disabled=move || busy.get() on:click=move |_| out(true)>"Delete profile"</button>
            </div>
            <p class="err">{move || err.get()}</p>
        }
    };
    let signed_out = move || {
        view! {
            <h1>{move || if create.get() { "Create a profile" } else { "Sign in" }}</h1>
            <p class="muted">"Sign in on each device and your courses, learned openings and puzzle rating stay in sync. Progress already on this device is kept and added in."</p>
            <form class="acct-form" on:submit=move |ev| { ev.prevent_default(); submit(); }>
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
                <div class="row">
                    <button type="submit" class="btn primary" disabled=move || busy.get() || !ok()>
                        {move || match (busy.get(), create.get()) {
                            (true, _) => "Please wait\u{2026}",
                            (false, true) => "Create profile",
                            (false, false) => "Sign in",
                        }}
                    </button>
                    <button type="button" class="link-btn" on:click=move |_| { create.update(|c| *c = !*c); err.set(None); }>
                        {move || if create.get() { "I have a profile" } else { "New here? Create a profile" }}
                    </button>
                </div>
                <p class="err">{move || err.get()}</p>
            </form>
        }
    };
    view! {
        <section class="acct">
            {move || if s.who.get().is_some() { signed_in().into_any() } else { signed_out().into_any() }}
        </section>
    }
}
