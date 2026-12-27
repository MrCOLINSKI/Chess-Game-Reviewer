//! Profiles API: username + password accounts that keep course, opening and puzzle progress
//! (and a profile picture) in sync across devices. Runs as the Cloudflare Pages project's
//! worker for `/api/*` (web/_routes.json), storing everything in the KV namespace bound as
//! `PROFILES` (Pages project -> Settings -> Bindings).
//!
//! The password never reaches the server: the browser derives a 32-byte key from it with
//! PBKDF2 (600k rounds, salted with the username) and sends that. The server keeps only
//! SHA-256(random salt || key), so a leaked store can't be used to sign in.
//!
//! Progress goes to the D1 database bound as `PROGRESS_DB` when there is one: the free plan
//! takes 100,000 writes a day there, against KV's 1,000. A profile's progress moves over from
//! KV with its next save. Without the binding everything stays in KV.
//!
//! D1 layout
//!   progress(name, id, rev, body)   body: the record below, as JSON
//!
//! KV layout
//!   user:<name>              {id, salt, hash, created}   id: random, new for every signup
//!   progress:<name>          {id, rev, data, updated, day, writes}   id: the profile's, so a
//!                            record left behind never shows up under a name taken again;
//!                            data: {localStorage key: value}; writes: saves on `day` (a daily
//!                            budget, kept in the record so counting costs no extra write)
//!   picture:<name>           data:image/... URL (small, resized in the browser)
//!   session:<sha256(token)>  <name>\t<id>\t<day issued>   expires 180 days after issue; renewed
//!                            when over 30 days old. Only valid for the profile with that
//!                            id, so a deleted and re-registered name starts clean. (Older
//!                            sessions hold just <name>; they count for profiles without id.)
//!   fail:<name>:<ip>         failed sign-ins from that address in the last 15 minutes
//!                            (per address, so nobody can lock someone else out)
//!   logins:<name>:<ip>       sign-ins from that address in the last 15 minutes
//!   signup:<ip>              profiles created from that address in the last hour
//!   pictures:<name>          picture changes in the last day
//!   gone:<id>                a profile deleted in the last hour: another device still signed in
//!                            can't put its progress back while KV's cached copies run out
//!
//! <ip> is the address, or its /64 network for IPv6 (one connection usually has a whole /64).

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use worker::wasm_bindgen::JsValue;
use worker::{
    event, kv::KvStore, Context, D1Database, EncodeBody, Env, Headers, Method, Request, Response,
    Result,
};

const SESSION_TTL: u64 = 180 * 24 * 3600;
/// Sessions older than this many days get a fresh 180 days on their next use.
const SESSION_RENEW_DAYS: u64 = 30;
const MAX_FAILS: u32 = 10;
/// Successful sign-ins per name and address in 15 minutes (each one writes a session).
const MAX_LOGINS: u32 = 10;
const MAX_SIGNUPS: u32 = 5;
/// The most games and mistakes kept (300 and 150) can come to nearly 60 KB on their own; the
/// rest is room for learned lines, so nobody's syncing stops for having played a lot.
const MAX_DATA: usize = 256 * 1024;
const MAX_PICTURE: usize = 48 * 1024;
/// Progress saves per profile per day. A busy day of puzzles is well under this (the app
/// saves every 5 minutes and on leaving, only after a change); it stops one profile from
/// using up the store's daily writes for everyone.
const MAX_SAVES_PER_DAY: u32 = 200;
/// Picture changes per profile per day.
const MAX_PICTURES_PER_DAY: u32 = 20;
/// How long a deleted profile's id is remembered (KV copies elsewhere last about a minute).
const GONE_TTL: u64 = 3600;

#[derive(Serialize, Deserialize)]
struct User {
    /// Random, set at signup; empty for profiles made before ids existed.
    #[serde(default)]
    id: String,
    /// The name as typed when signing up (sign-in ignores case).
    #[serde(default)]
    display: String,
    salt: String,
    hash: String,
    created: f64,
}

#[derive(Serialize, Deserialize, Default)]
struct Stored {
    /// The profile it belongs to (`User::id`); empty for records from before this existed.
    #[serde(default)]
    id: String,
    rev: u64,
    data: Map<String, Value>,
    #[serde(default)]
    updated: f64,
    /// Day (days since 1970) of the last save, and saves made that day.
    #[serde(default)]
    day: u64,
    #[serde(default)]
    writes: u32,
}

impl Stored {
    /// Whether this record is `user`'s, not one left by an earlier profile of the same name.
    fn belongs_to(&self, user_id: &str) -> bool {
        self.id.is_empty() || self.id == user_id
    }
}

/// The values to store: what was sent, plus stored keys the sender left out. An app from
/// before a key existed doesn't know to send it back, and mustn't erase it.
pub fn keep_missing(sent: &Map<String, Value>, stored: &Map<String, Value>) -> Map<String, Value> {
    let mut all = stored.clone();
    all.extend(sent.iter().map(|(k, v)| (k.clone(), v.clone())));
    all
}

/// Saves already made today, given the record's day and count.
pub fn saves_today(day: u64, writes: u32, today: u64) -> u32 {
    if day == today {
        writes
    } else {
        0
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn random(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("no randomness");
    hex(&b)
}

/// SHA-256(salt || key) as hex.
pub fn hash_key(salt: &str, key: &str) -> Option<String> {
    let mut both = unhex(salt)?;
    both.extend(unhex(key)?);
    Some(sha256(&both))
}

/// Compares without stopping at the first difference.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

pub fn valid_name(n: &str) -> bool {
    (3..=24).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn valid_key(k: &str) -> bool {
    k.len() == 64
        && k.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A small picture as a data URL: JPEG, PNG or WebP, base64.
pub fn valid_picture(p: &str) -> bool {
    p.len() <= MAX_PICTURE
        && [
            "data:image/jpeg;base64,",
            "data:image/png;base64,",
            "data:image/webp;base64,",
        ]
        .iter()
        .any(|h| {
            p.strip_prefix(h).is_some_and(|b| {
                !b.is_empty()
                    && b.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
            })
        })
}

fn reply(body: Value, status: u16) -> Result<Response> {
    let mut r = Response::from_json(&body)?.with_status(status);
    r.headers_mut().set("cache-control", "no-store")?;
    // Worker responses don't get the site's _headers rules.
    r.headers_mut().set("x-content-type-options", "nosniff")?;
    Ok(r)
}

fn fail(status: u16, error: &str) -> Result<Response> {
    reply(json!({ "error": error }), status)
}

async fn body(req: &mut Request) -> Option<Value> {
    // Refused before reading when the size is announced, so a huge upload isn't buffered.
    let announced = req.headers().get("content-length").ok().flatten();
    if announced
        .and_then(|n| n.parse::<usize>().ok())
        .is_some_and(|n| n > MAX_DATA * 2)
    {
        return None;
    }
    let text = req.text().await.ok()?;
    if text.len() > MAX_DATA * 2 {
        return None;
    }
    serde_json::from_str(&text).ok()
}

fn ip(req: &Request) -> String {
    let addr = req
        .headers()
        .get("cf-connecting-ip")
        .ok()
        .flatten()
        .unwrap_or_else(|| "unknown".into());
    ip_bucket(&addr)
}

/// The key a client address is counted under: IPv4 as it is, IPv6 by its /64 network, since
/// a single connection is usually handed a whole /64 and could otherwise rotate through it.
pub fn ip_bucket(addr: &str) -> String {
    match addr.trim().parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
        Ok(a) => a.to_string(),
        Err(_) => addr.to_string(),
    }
}

fn today() -> u64 {
    worker::Date::now().as_millis() / 86_400_000
}

/// A stored session: (name, profile id, day issued). Old sessions are just the name, with
/// no id and no day.
pub fn parse_session(v: &str) -> (&str, &str, Option<u64>) {
    let mut parts = v.split('\t');
    let name = parts.next().unwrap_or("");
    let id = parts.next().unwrap_or("");
    let day = parts.next().and_then(|d| d.parse().ok());
    (name, id, day)
}

pub fn session_value(name: &str, id: &str, day: u64) -> String {
    format!("{name}\t{id}\t{day}")
}

/// Whether a session issued on `issued` (None: an old one, age unknown) should be renewed.
pub fn needs_renewal(issued: Option<u64>, today: u64) -> bool {
    issued.is_none_or(|d| today.saturating_sub(d) > SESSION_RENEW_DAYS)
}

async fn count(kv: &KvStore, key: &str) -> Result<u32> {
    Ok(kv
        .get(key)
        .text()
        .await?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0))
}

async fn put_session(kv: &KvStore, key: &str, name: &str, id: &str) -> Result<()> {
    kv.put(key, session_value(name, id, today()))?
        .expiration_ttl(SESSION_TTL)
        .execute()
        .await?;
    Ok(())
}

async fn new_session(kv: &KvStore, name: &str, user: &User) -> Result<String> {
    let token = random(32);
    let key = format!("session:{}", sha256(token.as_bytes()));
    put_session(kv, &key, name, &user.id).await?;
    Ok(token)
}

/// The signed-in profile: (name, session key, profile).
async fn auth(kv: &KvStore, req: &Request) -> Result<Option<(String, String, User)>> {
    let header = req.headers().get("authorization")?.unwrap_or_default();
    let Some(token) = header.strip_prefix("Bearer ").filter(|t| valid_key(t)) else {
        return Ok(None);
    };
    let key = format!("session:{}", sha256(token.as_bytes()));
    let Some(value) = kv.get(&key).text().await? else {
        return Ok(None);
    };
    let (name, id, issued) = parse_session(&value);
    // A deleted profile's sessions stop working, also once someone else takes the name.
    let user: Option<User> = kv.get(&format!("user:{name}")).json().await?;
    let Some(user) = user.filter(|u| same(&u.id, id)) else {
        return Ok(None);
    };
    // Still in use: keep it going (one write a month at most). Not renewed (the store may be
    // out of writes for the day) is no reason to refuse it: the next use tries again.
    if needs_renewal(issued, today()) {
        let _ = put_session(kv, &key, name, id).await;
    }
    Ok(Some((name.to_string(), key, user)))
}

/// (name as typed, key) from a sign-in body.
fn credentials(b: &Option<Value>) -> (String, String) {
    let get = |k: &str| {
        b.as_ref()
            .and_then(|b| b[k].as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    (get("name"), get("key"))
}

fn signed_in(user: &User, name: &str, token: &str) -> Result<Response> {
    let display = if user.display.is_empty() {
        name
    } else {
        &user.display
    };
    reply(json!({ "name": display, "token": token }), 200)
}

async fn signup(kv: &KvStore, mut req: Request) -> Result<Response> {
    let (display, key) = credentials(&body(&mut req).await);
    let name = display.to_ascii_lowercase();
    if !valid_name(&name) {
        return fail(400, "name");
    }
    if !valid_key(&key) {
        return fail(400, "key");
    }
    let limit = format!("signup:{}", ip(&req));
    let made = count(kv, &limit).await?;
    if made >= MAX_SIGNUPS {
        return fail(429, "too_many");
    }
    let user_key = format!("user:{name}");
    if kv.get(&user_key).text().await?.is_some() {
        return fail(409, "taken");
    }
    // Counted first: when many arrive at once this write is the one that fails, before a name
    // is taken by a profile nobody got a sign-in for.
    kv.put(&limit, (made + 1).to_string())?
        .expiration_ttl(3600)
        .execute()
        .await?;
    let salt = random(16);
    let user = User {
        id: random(16),
        display,
        hash: hash_key(&salt, &key).unwrap_or_default(),
        salt,
        created: worker::Date::now().as_millis() as f64,
    };
    kv.put(&user_key, serde_json::to_string(&user)?)?
        .execute()
        .await?;
    let token = new_session(kv, &name, &user).await?;
    signed_in(&user, &name, &token)
}

async fn login(kv: &KvStore, mut req: Request) -> Result<Response> {
    let (name, key) = credentials(&body(&mut req).await);
    let name = name.to_ascii_lowercase();
    if !valid_name(&name) || !valid_key(&key) {
        return fail(401, "wrong");
    }
    let addr = ip(&req);
    let fail_key = format!("fail:{name}:{addr}");
    let fails = count(kv, &fail_key).await?;
    if fails >= MAX_FAILS {
        return fail(429, "locked");
    }
    // Each sign-in writes a session; a loop of them would use up the store's daily writes.
    let logins_key = format!("logins:{name}:{addr}");
    let logins = count(kv, &logins_key).await?;
    if logins >= MAX_LOGINS {
        return fail(429, "too_many");
    }
    let user: Option<User> = kv.get(&format!("user:{name}")).json().await?;
    let Some(user) = user else {
        // No such profile: nothing to protect, so no count is written (KV writes are the
        // scarce resource, and random names would otherwise each cost one).
        return fail(401, "wrong");
    };
    if !hash_key(&user.salt, &key).is_some_and(|h| same(&h, &user.hash)) {
        kv.put(&fail_key, (fails + 1).to_string())?
            .expiration_ttl(900)
            .execute()
            .await?;
        return fail(401, "wrong");
    }
    kv.put(&logins_key, (logins + 1).to_string())?
        .expiration_ttl(900)
        .execute()
        .await?;
    let token = new_session(kv, &name, &user).await?;
    signed_in(&user, &name, &token)
}

/// Runs a statement on the progress table and gives its first row's `col`; makes the table
/// the first time.
async fn row(db: &D1Database, sql: &str, args: &[JsValue], col: &str) -> Result<Option<Value>> {
    let first = || async { db.prepare(sql).bind(args)?.first::<Value>(Some(col)).await };
    match first().await {
        Err(e) if e.to_string().contains("no such table") => {
            db.prepare(
                "CREATE TABLE IF NOT EXISTS progress (name TEXT PRIMARY KEY, id TEXT NOT NULL, \
                 rev INTEGER NOT NULL, body TEXT NOT NULL) WITHOUT ROWID",
            )
            .run()
            .await?;
            first().await
        }
        r => r,
    }
}

/// `user`'s stored progress: from D1, or from KV if it hasn't moved over yet.
async fn load(
    kv: &KvStore,
    db: Option<&D1Database>,
    name: &str,
    user: &User,
) -> Result<Option<Stored>> {
    if let Some(db) = db {
        let sql = "SELECT body FROM progress WHERE name = ?1";
        let body = row(db, sql, &[name.into()], "body").await?;
        let found: Option<Stored> = match body.as_ref().and_then(Value::as_str) {
            Some(text) => Some(serde_json::from_str(text)?),
            None => None,
        };
        if let Some(s) = found.filter(|s| s.belongs_to(&user.id)) {
            return Ok(Some(s));
        }
    }
    let found: Option<Stored> = kv.get(&format!("progress:{name}")).json().await?;
    Ok(found.filter(|s| s.belongs_to(&user.id)))
}

/// Stores `new` in place of revision `new.rev - 1`; false when another device was faster.
async fn save(kv: &KvStore, db: Option<&D1Database>, name: &str, new: &Stored) -> Result<bool> {
    let text = serde_json::to_string(new)?;
    let Some(db) = db else {
        kv.put(&format!("progress:{name}"), text)?.execute().await?;
        return Ok(true);
    };
    let sql = "INSERT INTO progress (name, id, rev, body) VALUES (?1, ?2, ?3, ?4) \
               ON CONFLICT (name) DO UPDATE SET id = ?2, rev = ?3, body = ?4 \
               WHERE progress.rev = ?3 - 1 OR progress.id <> ?2 RETURNING rev";
    let args = [
        name.into(),
        new.id.as_str().into(),
        (new.rev as f64).into(),
        text.into(),
    ];
    Ok(row(db, sql, &args, "rev").await?.is_some())
}

async fn progress(
    kv: &KvStore,
    db: Option<&D1Database>,
    mut req: Request,
    name: &str,
    user: &User,
) -> Result<Response> {
    let found = load(kv, db, name, user).await?;
    let first = found.is_none();
    let stored = found.unwrap_or_default();
    // The day by the server's clock, so a device whose clock is wrong can tell.
    let day = today();
    if req.method() == Method::Get {
        return reply(
            json!({ "rev": stored.rev, "data": stored.data, "day": day }),
            200,
        );
    }
    let Some(b) = body(&mut req).await else {
        return fail(400, "data");
    };
    let Some(data) = b["data"].as_object() else {
        return fail(400, "data");
    };
    if data.iter().any(|(k, v)| k.len() > 32 || !v.is_string()) {
        return fail(400, "data");
    }
    let data = keep_missing(data, &stored.data);
    let saves = saves_today(stored.day, stored.writes, day);
    let new = Stored {
        id: user.id.clone(),
        rev: stored.rev + 1,
        data,
        updated: worker::Date::now().as_millis() as f64,
        day,
        writes: saves + 1,
    };
    if serde_json::to_string(&new)?.len() > MAX_DATA {
        return fail(413, "too_big");
    }
    // Changed elsewhere since this device last read it: it merges and tries again.
    if b["rev"].as_u64() != Some(stored.rev) {
        return reply(
            json!({ "rev": stored.rev, "data": stored.data, "day": day }),
            409,
        );
    }
    // Nothing new: no write.
    if new.data == stored.data {
        return reply(json!({ "rev": stored.rev }), 200);
    }
    if saves >= MAX_SAVES_PER_DAY {
        return fail(429, "too_many");
    }
    // Nothing stored yet: a new profile, or one just deleted on another device.
    if first && !user.id.is_empty() && kv.get(&gone_key(&user.id)).text().await?.is_some() {
        return fail(401, "signed_out");
    }
    if !save(kv, db, name, &new).await? {
        let now = load(kv, db, name, user).await?.unwrap_or_default();
        return reply(json!({ "rev": now.rev, "data": now.data, "day": day }), 409);
    }
    reply(json!({ "rev": new.rev }), 200)
}

fn gone_key(id: &str) -> String {
    format!("gone:{id}")
}

/// Deletes the profile and everything stored under it. The profile itself and this sign-in go
/// last: if a step fails, the person is still signed in and can try again.
async fn delete_account(
    kv: &KvStore,
    db: Option<&D1Database>,
    name: &str,
    session: &str,
    user: &User,
) -> Result<Response> {
    if !user.id.is_empty() {
        // A precaution: failing to write it mustn't stop the deletion.
        let _ = kv
            .put(&gone_key(&user.id), "1")?
            .expiration_ttl(GONE_TTL)
            .execute()
            .await;
    }
    if let Some(db) = db {
        let sql = "DELETE FROM progress WHERE name = ?1 RETURNING name";
        row(db, sql, &[name.into()], "name").await?;
    }
    for k in [
        &format!("progress:{name}"),
        &format!("picture:{name}"),
        &format!("pictures:{name}"),
        &format!("user:{name}"),
        session,
    ] {
        kv.delete(k).await?;
    }
    reply(json!({}), 200)
}

async fn account(kv: &KvStore, name: &str, user: &User) -> Result<Response> {
    let picture = kv.get(&format!("picture:{name}")).text().await?;
    let display = Some(user.display.as_str())
        .filter(|d| !d.is_empty())
        .unwrap_or(name);
    reply(
        json!({ "name": display, "created": user.created, "picture": picture }),
        200,
    )
}

async fn set_picture(kv: &KvStore, mut req: Request, name: &str) -> Result<Response> {
    // Only an explicit "" removes the picture; a missing or unreadable body changes nothing.
    let Some(pic) = body(&mut req)
        .await
        .and_then(|b| b["picture"].as_str().map(String::from))
    else {
        return fail(400, "picture");
    };
    if !pic.is_empty() && !valid_picture(&pic) {
        return fail(400, "picture");
    }
    let key = format!("picture:{name}");
    let old = kv.get(&key).text().await?;
    // Unchanged: no write.
    if old.as_deref().unwrap_or("") == pic {
        return reply(json!({}), 200);
    }
    let limit = format!("pictures:{name}");
    let changes = count(kv, &limit).await?;
    if changes >= MAX_PICTURES_PER_DAY {
        return fail(429, "too_many");
    }
    kv.put(&limit, (changes + 1).to_string())?
        .expiration_ttl(24 * 3600)
        .execute()
        .await?;
    if pic.is_empty() {
        kv.delete(&key).await?;
    } else {
        kv.put(&key, pic)?.execute().await?;
    }
    reply(json!({}), 200)
}

async fn route(req: Request, env: Env) -> Result<Response> {
    let Ok(kv) = env.kv("PROFILES") else {
        return fail(503, "off");
    };
    let db = env.d1("PROGRESS_DB").ok();
    let url = req.url()?;
    let path = url.path().trim_start_matches("/api/").to_string();
    let method = req.method();
    // Bodies come from this site only.
    if method != Method::Get && method != Method::Head {
        if let Some(origin) = req.headers().get("origin")? {
            if origin != url.origin().ascii_serialization() {
                return fail(403, "origin");
            }
        }
    }
    match (path.as_str(), &method) {
        ("account/signup", Method::Post) => return signup(&kv, req).await,
        ("account/login", Method::Post) => return login(&kv, req).await,
        _ => {}
    }
    let who = auth(&kv, &req).await?;
    if (path.as_str(), &method) == ("account/logout", &Method::Post) {
        if let Some((_, session, _)) = who {
            kv.delete(&session).await?;
        }
        return reply(json!({}), 200);
    }
    let Some((name, session, user)) = who else {
        return fail(401, "signed_out");
    };
    match (path.as_str(), method) {
        ("account", Method::Get) => account(&kv, &name, &user).await,
        ("account", Method::Delete) => {
            delete_account(&kv, db.as_ref(), &name, &session, &user).await
        }
        ("account/picture", Method::Put) => set_picture(&kv, req, &name).await,
        ("progress", Method::Get | Method::Put) => {
            progress(&kv, db.as_ref(), req, &name, &user).await
        }
        _ => fail(404, "not_found"),
    }
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // Everything outside /api is the static site (web/_routes.json normally keeps those
    // requests away from the worker).
    if !req.path().starts_with("/api/") {
        return static_file(req, env).await;
    }
    match route(req, env).await {
        Ok(r) => Ok(r),
        Err(_) => fail(500, "server"),
    }
}

/// The content type of a build file that has a brotli copy next to it (see tools/src/bin/
/// precompress.rs); None for everything else.
fn precompressed_type(path: &str) -> Option<&'static str> {
    let hashed = path.starts_with("/web-")
        || path.starts_with("/style-")
        || path.starts_with("/stockfish/")
        || path.starts_with("/puzzles/")
        || path == "/openings.txt"
        || path == "/master_book.bin";
    if !hashed || path.contains("..") {
        return None;
    }
    match path.rsplit_once('.')?.1 {
        "wasm" => Some("application/wasm"),
        "js" => Some("text/javascript; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "txt" => Some("text/plain; charset=utf-8"),
        "bin" => Some("application/octet-stream"),
        _ => None,
    }
}

/// Serves the static site. The largest files (app and engine WebAssembly, opening book,
/// puzzles, styles) are stored brotli-compressed at the strongest level at build time,
/// which is 10-20% smaller than what the CDN compresses on the fly, and sent as they are.
async fn static_file(req: Request, env: Env) -> Result<Response> {
    let assets = env.assets("ASSETS")?;
    let path = req.path();
    // Any trouble with the brotli copy falls back to the plain file: never break the site.
    if let Ok(Some(r)) = precompressed(&req, &assets).await {
        return Ok(r);
    }
    let r = assets.fetch_request(req).await?;
    // A file this deploy doesn't have comes back as the app's page (single-page fallback), under
    // caching rules meant for the file: a browser would keep a page as that script for a year
    // and the app would never start there again. Happens while a deploy spreads.
    let html = r
        .headers()
        .get("content-type")?
        .is_some_and(|t| t.starts_with("text/html"));
    if html && precompressed_type(&path).is_some() {
        let mut missing = Response::error("Not found", 404)?;
        missing.headers_mut().set("cache-control", "no-store")?;
        missing
            .headers_mut()
            .set("x-content-type-options", "nosniff")?;
        return Ok(missing);
    }
    if html {
        // The app's page under one of those paths (/puzzles/daily): checked on every visit.
        let headers = r.headers().clone();
        headers.set("cache-control", "no-cache")?;
        return Ok(r.with_headers(headers));
    }
    Ok(r)
}

async fn precompressed(req: &Request, assets: &worker::Fetcher) -> Result<Option<Response>> {
    let path = req.path();
    let accepts_br = req
        .headers()
        .get("accept-encoding")?
        .is_some_and(|a| a.split(',').any(|e| e.trim().starts_with("br")));
    let Some(kind) = precompressed_type(&path) else {
        return Ok(None);
    };
    if !accepts_br || req.method() != Method::Get {
        return Ok(None);
    }
    let url = format!(
        "{}.br",
        req.url()?.as_str().split(['?', '#']).next().unwrap_or("")
    );
    let br = assets.fetch(url, None).await?;
    // A missing file comes back as the app's index.html (single-page fallback), also 200.
    let html = br
        .headers()
        .get("content-type")?
        .is_some_and(|t| t.starts_with("text/html"));
    if br.status_code() != 200 || html {
        return Ok(None);
    }
    let headers = Headers::new();
    headers.set("content-type", kind)?;
    headers.set("content-encoding", "br")?;
    headers.set("vary", "accept-encoding")?;
    headers.set("cache-control", "public, max-age=31536000, immutable")?;
    headers.set("x-content-type-options", "nosniff")?;
    Ok(Some(
        Response::from_body(br.body().clone())?
            .with_headers(headers)
            .with_encode_body(EncodeBody::Manual),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precompressed() {
        assert_eq!(
            precompressed_type("/web-12ab_bg.wasm"),
            Some("application/wasm")
        );
        assert_eq!(
            precompressed_type("/puzzles/03.txt"),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(
            precompressed_type("/openings.txt"),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(precompressed_type("/index.html"), None);
        assert_eq!(
            precompressed_type("/stockfish/COPYING.txt"),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(precompressed_type("/brand/icon.svg"), None);
        assert_eq!(
            precompressed_type("/master_book.bin"),
            Some("application/octet-stream")
        );
        assert_eq!(precompressed_type("/other.bin"), None);
        assert_eq!(precompressed_type("/puzzles/../x.txt"), None);
    }

    #[test]
    fn ip_buckets() {
        assert_eq!(ip_bucket("203.0.113.9"), "203.0.113.9");
        assert_eq!(ip_bucket("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::/64");
        assert_eq!(ip_bucket("2001:DB8:1:2::9"), "2001:db8:1:2::/64");
        assert_eq!(ip_bucket("2001:db8::1"), "2001:db8:0:0::/64");
        assert_eq!(
            ip_bucket("2001:db8::1"),
            ip_bucket("2001:0db8:0000:0000:ffff:ffff:ffff:ffff")
        );
        assert_eq!(ip_bucket("::ffff:198.51.100.4"), "198.51.100.4");
        assert_eq!(ip_bucket("unknown"), "unknown");
    }

    #[test]
    fn sessions() {
        let v = session_value("ann", "ab12", 20_000);
        assert_eq!(parse_session(&v), ("ann", "ab12", Some(20_000)));
        // Old sessions: only the name, which matches profiles without an id.
        assert_eq!(parse_session("ann"), ("ann", "", None));
        assert_eq!(
            parse_session(&session_value("ann", "", 5)),
            ("ann", "", Some(5))
        );
        assert!(same("", "") && !same("", "ab12") && !same("ab12", ""));
        assert!(needs_renewal(None, 20_000));
        assert!(!needs_renewal(Some(20_000), 20_000));
        assert!(!needs_renewal(Some(19_970), 20_000));
        assert!(needs_renewal(Some(19_969), 20_000));
        // A clock behind the issue day doesn't renew.
        assert!(!needs_renewal(Some(20_001), 20_000));
    }

    #[test]
    fn daily_saves() {
        assert_eq!(saves_today(20_000, 7, 20_000), 7);
        // A new day starts from nothing; so does a record from before the count existed.
        assert_eq!(saves_today(19_999, 7, 20_000), 0);
        assert_eq!(saves_today(0, 0, 20_000), 0);
        let old: Stored = serde_json::from_str(r#"{"rev":3,"data":{},"updated":1}"#).unwrap();
        assert_eq!((old.day, old.writes), (0, 0));
    }

    #[test]
    fn records_belong_to_one_profile() {
        let of = |id: &str| Stored {
            id: id.into(),
            ..Stored::default()
        };
        assert!(of("ab12").belongs_to("ab12"));
        assert!(!of("ab12").belongs_to("cd34"));
        // From before records had an id.
        assert!(of("").belongs_to("ab12") && of("").belongs_to(""));
    }

    #[test]
    fn older_apps_dont_erase_newer_keys() {
        let map = |v: Value| v.as_object().unwrap().clone();
        let stored = map(json!({ "puz_played": "3", "puz_daily": "20000:1" }));
        let sent = map(json!({ "puz_played": "4", "crs_last": "italian/0" }));
        assert_eq!(
            keep_missing(&sent, &stored),
            map(json!({ "puz_played": "4", "puz_daily": "20000:1", "crs_last": "italian/0" }))
        );
        assert_eq!(keep_missing(&sent, &Map::new()), sent);
    }

    #[test]
    fn checks() {
        assert!(valid_name("mr_colinski-2"));
        assert!(!valid_name("Mr") && !valid_name("a b c") && !valid_name("ab"));
        assert!(valid_key(&"ab".repeat(32)) && !valid_key(&"AB".repeat(32)));
        assert!(valid_picture("data:image/jpeg;base64,/9j/4AAQ=="));
        assert!(!valid_picture("data:image/svg+xml;base64,PHN2Zz4="));
        assert!(!valid_picture("data:image/png;base64,<script>"));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("ab", "abc"));
        let h = hash_key(&"00".repeat(16), &"11".repeat(32)).unwrap();
        assert_eq!(h.len(), 64);
        assert_eq!(hash_key("0", "11"), None);
    }
}
