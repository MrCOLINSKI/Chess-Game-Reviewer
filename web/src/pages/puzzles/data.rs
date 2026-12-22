//! Loading puzzles: rating bands near the player first, the rest in the background.
use crate::services::assets::PUZZLE_BANDS;
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::puzzle::{parse_all, Puzzle};
use std::cell::RefCell;
use std::sync::Arc;

/// Puzzles are loaded this far either side of the player's rating.
pub(super) const WINDOW: i32 = 250;

/// Every band's puzzles once fetched, by band. Cheap to clone: a band arriving later
/// doesn't copy the ones already here.
#[derive(Clone, Default)]
pub(super) struct Pool(pub(super) Vec<Option<Arc<Vec<Puzzle<'static>>>>>);

impl Pool {
    /// Every puzzle loaded so far.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Puzzle<'static>> {
        self.0.iter().flatten().flat_map(|b| b.iter())
    }
    pub(super) fn is_empty(&self) -> bool {
        self.0.iter().flatten().all(|b| b.is_empty())
    }
    /// The puzzles of band `i`, if it has arrived.
    pub(super) fn band(&self, i: usize) -> Option<&[Puzzle<'static>]> {
        self.0.get(i)?.as_deref().map(|v| v.as_slice())
    }
}

/// Bands loaded so far, and those on their way.
pub(super) struct Loaded {
    pub(super) pool: Pool,
    pub(super) loading: Vec<bool>,
}

impl Loaded {
    pub(super) fn has(&self, i: usize) -> bool {
        self.pool.0[i].is_some()
    }
}

thread_local! {
    pub(super) static LOADED: RefCell<Loaded> = RefCell::new(Loaded {
        pool: Pool(vec![None; PUZZLE_BANDS.len()]),
        loading: vec![false; PUZZLE_BANDS.len()],
    });
}

/// How far `rating` is outside a band's range (0 inside it).
pub(super) fn gap(rating: i32, &(_, _, lo, hi): &(&str, &str, u16, u16)) -> i32 {
    (lo as i32 - rating).max(rating - hi as i32).max(0)
}

/// The band nearest `rating` (the one holding it, if any).
pub(super) fn nearest_band(rating: i32) -> usize {
    (0..PUZZLE_BANDS.len())
        .min_by_key(|&i| gap(rating, &PUZZLE_BANDS[i]))
        .unwrap_or(0)
}

/// Bands with puzzles within `WINDOW` of `rating`, or else the nearest one.
pub(super) fn bands_for(rating: i32) -> Vec<usize> {
    let near: Vec<usize> = (0..PUZZLE_BANDS.len())
        .filter(|&i| gap(rating, &PUZZLE_BANDS[i]) <= WINDOW)
        .collect();
    if near.is_empty() {
        vec![nearest_band(rating)]
    } else {
        near
    }
}

/// Whether the bands around `rating` still have to be fetched.
pub(super) fn missing(rating: i32) -> bool {
    LOADED.with(|l| bands_for(rating).iter().any(|&i| !l.borrow().has(i)))
}

/// Fetches the bands around `rating` not loaded yet and returns every puzzle loaded.
pub(super) async fn load(rating: i32) -> Result<Pool, String> {
    load_bands(bands_for(rating)).await
}

/// Fetches those of `bands` not loaded yet (waiting for any already on their way); returns
/// every puzzle loaded.
pub(super) async fn load_bands(bands: Vec<usize>) -> Result<Pool, String> {
    let need: Vec<usize> = LOADED.with(|l| {
        let mut l = l.borrow_mut();
        let need: Vec<usize> = bands
            .iter()
            .copied()
            .filter(|&i| !l.has(i) && !l.loading[i])
            .collect();
        for &i in &need {
            l.loading[i] = true;
        }
        need
    });
    let texts = futures::future::join_all(
        need.iter()
            .map(|&i| crate::services::assets::fetch_text((PUZZLE_BANDS[i].0, PUZZLE_BANDS[i].1))),
    )
    .await;
    LOADED.with(|l| {
        let mut l = l.borrow_mut();
        for (&i, text) in need.iter().zip(texts) {
            l.loading[i] = false;
            // Kept for the life of the page: the puzzles borrow their text from it.
            let got = text
                .map(|t| parse_all(Box::leak(t.into_boxed_str())))
                .unwrap_or_default();
            // A failed band (or an error page in its place) is tried again next time.
            if !got.is_empty() {
                l.pool.0[i] = Some(Arc::new(got));
            }
        }
    });
    // Bands another call is fetching: wait for them, so the caller sees them.
    while LOADED.with(|l| bands.iter().any(|&i| l.borrow().loading[i])) {
        crate::services::assets::sleep(100).await;
    }
    LOADED.with(|l| {
        let pool = l.borrow().pool.clone();
        if pool.is_empty() {
            Err("Couldn\u{2019}t load the puzzles. Check your connection and try again.".into())
        } else {
            Ok(pool)
        }
    })
}

/// A slow or metered connection (Save-Data on, or 3G and below): no background downloads.
fn slow_connection() -> bool {
    let Some(c) = js_sys::Reflect::get(&crate::util::window().navigator(), &"connection".into())
        .ok()
        .filter(|c| c.is_object())
    else {
        return false;
    };
    let get = |k: &str| js_sys::Reflect::get(&c, &k.into()).ok();
    get("saveData").and_then(|v| v.as_bool()).unwrap_or(false)
        || get("effectiveType")
            .and_then(|v| v.as_string())
            .is_some_and(|t| matches!(t.as_str(), "slow-2g" | "2g" | "3g"))
}

thread_local! {
    pub(super) static FILLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How many recently seen puzzles are kept back: about two weeks of daily solving, so they
/// don't come round again while unseen ones near the rating are left (about 6 KB stored).
const SEEN: usize = 1000;

/// Recently seen puzzle ids, oldest first, so they don't come back straight away (kept
/// across visits).
pub(super) fn seen() -> Vec<String> {
    crate::util::store_get("puz_seen")
        .map(|s| {
            s.split(',')
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn mark_seen(id: &str) {
    let old = crate::util::store_get("puz_seen").unwrap_or_default();
    let mut ids: Vec<&str> = old
        .split(',')
        .filter(|x| !x.is_empty() && *x != id)
        .collect();
    ids.push(id);
    let from = ids.len().saturating_sub(SEEN);
    crate::util::store_set("puz_seen", &ids[from..].join(","));
}

/// Once play has started, downloads the remaining bands one at a time, nearest to `rating`
/// first, so puzzles keep coming after the connection drops (with the site still open).
/// Runs once per page load; `all` gets each band as it arrives.
pub(super) fn fill_in_background(rating: i32, all: RwSignal<Option<Result<Pool, String>>>) {
    if slow_connection() || FILLING.with(|f| f.replace(true)) {
        return;
    }
    spawn_local(async move {
        let mut order: Vec<usize> = (0..PUZZLE_BANDS.len()).collect();
        order.sort_by_key(|&i| gap(rating, &PUZZLE_BANDS[i]));
        for i in order {
            if LOADED.with(|l| l.borrow().has(i)) {
                continue;
            }
            match load_bands(vec![i]).await {
                Ok(more) => {
                    let _ = all.try_set(Some(Ok(more)));
                }
                // Offline already: stop, and try again on the next visit to Puzzles.
                Err(_) => break,
            }
            if !LOADED.with(|l| l.borrow().has(i)) {
                break;
            }
        }
        FILLING.with(|f| f.set(false));
    });
}
