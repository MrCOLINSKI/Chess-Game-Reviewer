//! Linked chess.com / Lichess accounts, and a scan of every game they played for the
//! profile's opening stats. Openings come from the opening book (no engine: analysing
//! thousands of games in a browser would take hours), so a scan is a few seconds a month.
//!
//! Links are synced with the profile (`linked`). Scans are per device: each keeps the
//! games found per site plus which past months are done, so a rescan only fetches new
//! months (and the current one).
use crate::app::Site;
use crate::util;
use leptos::prelude::*;
use review_core::linked::Linked;
use review_core::played::{self, Played};
use std::cell::Cell;

const LINKED: &str = "linked";
/// Automatic rescans at most this often (ms); the Rescan button skips the wait.
const AUTO_EVERY_MS: f64 = 6.0 * 3600.0 * 1000.0;
/// While scanning, found games are stored (and shown) at most this often (ms): storing
/// rewrites every game found so far, so doing it per month is quadratic in a long history.
const SAVE_EVERY_MS: f64 = 2000.0;

fn key(site: Site) -> &'static str {
    match site {
        Site::ChessCom => "scan_chesscom",
        Site::Lichess => "scan_lichess",
    }
}

pub fn linked() -> Linked {
    Linked::parse(&util::store_get(LINKED).unwrap_or_default())
}

pub fn account(l: &Linked, site: Site) -> Option<String> {
    let link = match site {
        Site::ChessCom => &l.chesscom,
        Site::Lichess => &l.lichess,
    };
    Some(link.name.clone()).filter(|n| !n.is_empty())
}

/// One site's scan as stored: whose games, when, past months done ("2024-5"), games.
struct Stored {
    name: String,
    at: f64,
    months: Vec<String>,
    games: Vec<Played>,
}

fn load(site: Site) -> Option<Stored> {
    let s = util::store_get(key(site))?;
    let (head, games) = s.split_once('\n').unwrap_or((&s, ""));
    let mut h = head.split('\t');
    Some(Stored {
        name: h.next()?.to_string(),
        at: h.next()?.parse().ok()?,
        months: h
            .next()
            .unwrap_or("")
            .split(',')
            .filter(|m| !m.is_empty())
            .map(String::from)
            .collect(),
        games: played::parse(games),
    })
}

fn save(site: Site, s: &Stored) {
    let text = format!(
        "{}\t{}\t{}\n{}",
        s.name,
        s.at,
        s.months.join(","),
        played::format(&s.games)
    );
    if !util::store_try_set(key(site), &text) {
        // Storage full: keep half rather than nothing (the months are scanned again).
        let half = s.games.len() / 2;
        let text = format!(
            "{}\t{}\t\n{}",
            s.name,
            s.at,
            played::format(&s.games[half..])
        );
        util::store_try_set(key(site), &text);
    }
}

/// Drops one site's stored scan to free storage (it is scanned again later); false if there is
/// none.
pub fn drop_one() -> bool {
    [Site::ChessCom, Site::Lichess].into_iter().any(|site| {
        let stored = util::store_get(key(site)).is_some();
        if stored {
            util::store_remove(key(site));
        }
        stored
    })
}

/// Games found in the linked accounts on this device.
fn scanned() -> Vec<Played> {
    let l = linked();
    [Site::ChessCom, Site::Lichess]
        .into_iter()
        .filter_map(|site| {
            let name = account(&l, site)?;
            load(site).filter(|s| s.name.eq_ignore_ascii_case(&name))
        })
        .flat_map(|s| s.games)
        .collect()
}

/// Games scanned for the account linked on `site`.
pub fn scanned_for(site: Site) -> usize {
    let Some(name) = account(&linked(), site) else {
        return 0;
    };
    load(site)
        .filter(|s| s.name.eq_ignore_ascii_case(&name))
        .map_or(0, |s| s.games.len())
}

/// Every known game of the player: scanned ones plus reviewed ones (with accuracy).
pub fn all_games() -> Vec<Played> {
    played::combine(&scanned(), &crate::pages::profile::games())
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Progress {
    pub site: Option<Site>,
    /// Months done and in total for the account being scanned.
    pub done: usize,
    pub total: usize,
    pub error: Option<String>,
}

/// Scan state, shared: progress, and a counter that goes up whenever new games are in.
#[derive(Clone, Copy)]
pub struct Scanner {
    pub progress: RwSignal<Progress>,
    pub found: RwSignal<u32>,
    pub linked: RwSignal<Linked>,
    sync: crate::pages::profile::Sync,
}

pub fn ctx() -> Scanner {
    expect_context::<Scanner>()
}

thread_local! {
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// Bumped on link changes: a scan of an older generation stops.
    static GEN: Cell<u32> = const { Cell::new(0) };
}

pub fn start() {
    let sync = crate::pages::profile::ctx();
    let s = Scanner {
        progress: RwSignal::new(Progress::default()),
        found: RwSignal::new(0),
        linked: RwSignal::new(linked()),
        sync,
    };
    provide_context(s);
    // A sync can bring links made on another device.
    Effect::new(move |_| {
        sync.pulled.track();
        let now = linked();
        if s.linked.get_untracked() != now {
            s.linked.set(now);
        }
        run(s, false);
    });
}

/// Links (or with an empty name unlinks) an account here and on synced devices.
pub fn set_link(s: Scanner, site: Site, name: &str) {
    let mut l = linked();
    let link = match site {
        Site::ChessCom => &mut l.chesscom,
        Site::Lichess => &mut l.lichess,
    };
    *link = link.change(name, js_sys::Date::now());
    util::store_set(LINKED, &l.format());
    if name.trim().is_empty() {
        util::store_remove(key(site));
    }
    GEN.set(GEN.get() + 1);
    s.linked.set(l);
    s.found.update(|n| *n += 1);
    crate::pages::profile::sync_now(s.sync);
    run(s, false);
}

/// Scans the linked accounts: new ones in full, the rest when last scanned a while ago
/// (or always, with `force`). Does nothing while a scan runs.
pub fn run(s: Scanner, force: bool) {
    if RUNNING.get() {
        if force {
            // The running scan picks up from here; make it start over afterwards.
            GEN.set(GEN.get() + 1);
        }
        return;
    }
    let l = linked();
    let todo: Vec<(Site, String)> = [Site::ChessCom, Site::Lichess]
        .into_iter()
        .filter_map(|site| {
            let name = account(&l, site)?;
            let fresh = load(site).is_some_and(|st| {
                st.name.eq_ignore_ascii_case(&name) && js_sys::Date::now() - st.at < AUTO_EVERY_MS
            });
            (force || !fresh).then_some((site, name))
        })
        .collect();
    if todo.is_empty() {
        return;
    }
    RUNNING.set(true);
    leptos::task::spawn_local(async move {
        let gen = GEN.get();
        s.progress.set(Progress::default());
        let mut error = None;
        // Book first: it names the openings.
        if let Err(e) = crate::services::assets::opening_book().await {
            error = Some(e);
        }
        for (site, name) in todo {
            if error.is_some() || GEN.get() != gen {
                break;
            }
            if let Err(e) = scan_account(s, site, &name, gen).await {
                error = Some(e);
            }
        }
        RUNNING.set(false);
        s.progress.set(Progress {
            error,
            ..Progress::default()
        });
        // Links changed meanwhile: scan what's linked now.
        if GEN.get() != gen {
            run(s, true);
        }
    });
}

async fn scan_account(s: Scanner, site: Site, name: &str, gen: u32) -> Result<(), String> {
    let months = crate::services::api::archives(site, name)
        .await
        .map_err(|e| e.msg)?;
    let mut st = load(site)
        .filter(|st| st.name.eq_ignore_ascii_case(name))
        .unwrap_or(Stored {
            name: name.to_string(),
            at: 0.0,
            months: vec![],
            games: vec![],
        });
    let now = js_sys::Date::new_0();
    let current = (now.get_utc_full_year(), now.get_utc_month() + 1);
    // Lichess's "Latest games" overlaps the months; the months cover everything.
    let months: Vec<_> = months.into_iter().filter(|m| m.year != 0).collect();
    let total = months.len();
    let mut saved_at = js_sys::Date::now();
    let mut unsaved = false;
    // Stopped early: keep what was found, unless the account was unlinked meanwhile.
    let keep = |st: &Stored| {
        if account(&linked(), site).is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            save(site, st);
            s.found.update(|n| *n += 1);
        }
    };
    for (i, m) in months.iter().enumerate() {
        if GEN.get() != gen {
            if unsaved {
                keep(&st);
            }
            return Ok(());
        }
        s.progress.set(Progress {
            site: Some(site),
            done: i,
            total,
            error: None,
        });
        let tag = format!("{}-{}", m.year, m.month);
        if st.months.contains(&tag) {
            continue;
        }
        let games = crate::services::api::games(site, m, name).await;
        let games = match games {
            Ok(g) if GEN.get() == gen => g,
            Ok(_) => {
                if unsaved {
                    keep(&st);
                }
                return Ok(());
            }
            Err(e) => {
                if unsaved {
                    keep(&st);
                }
                return Err(e.msg);
            }
        };
        let mut found = Vec::with_capacity(games.len());
        for (n, g) in games.iter().enumerate() {
            if let Some(p) = played::from_summary(g) {
                found.push(p);
            }
            // Keep the page responsive on big months.
            if n % 40 == 39 {
                crate::services::assets::sleep(0).await;
            }
        }
        if !found.is_empty() {
            st.games = played::combine(&st.games, &found);
        }
        if (m.year, m.month) != current {
            st.months.push(tag);
        }
        unsaved = true;
        if js_sys::Date::now() - saved_at >= SAVE_EVERY_MS {
            save(site, &st);
            s.found.update(|n| *n += 1);
            saved_at = js_sys::Date::now();
            unsaved = false;
        }
    }
    st.at = js_sys::Date::now();
    save(site, &st);
    if unsaved {
        s.found.update(|n| *n += 1);
    }
    Ok(())
}
