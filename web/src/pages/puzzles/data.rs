//! Loading puzzles: rating bands near the player first, the rest in the background.
use crate::services::assets::PUZZLE_BANDS;
use leptos::prelude::*;
use leptos::task::spawn_local;
use review_core::puzzle::{parse_all, Puzzle};
use std::cell::RefCell;
use std::sync::Arc;

/// Puzzles are loaded this far either side of the player's rating.
pub(super) const WINDOW: i32 = 250;

/// Bands loaded so far (or on their way), and their puzzles together.
pub(super) struct Loaded {
    pub(super) bands: Vec<bool>,
    pub(super) all: Arc<Vec<Puzzle<'static>>>,
}

thread_local! {
    pub(super) static LOADED: RefCell<Loaded> = RefCell::new(Loaded {
        bands: vec![false; PUZZLE_BANDS.len()],
        all: Arc::new(Vec::new()),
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
    LOADED.with(|l| bands_for(rating).iter().any(|&i| !l.borrow().bands[i]))
}

/// Fetches the bands around `rating` not loaded yet and returns every puzzle loaded.
pub(super) async fn load(rating: i32) -> Result<Arc<Vec<Puzzle<'static>>>, String> {
    load_bands(bands_for(rating)).await
}

/// Fetches those of `bands` not loaded yet; returns every puzzle loaded.
pub(super) async fn load_bands(bands: Vec<usize>) -> Result<Arc<Vec<Puzzle<'static>>>, String> {
    let need: Vec<usize> = LOADED.with(|l| {
        let mut l = l.borrow_mut();
        let need: Vec<usize> = bands.into_iter().filter(|&i| !l.bands[i]).collect();
        for &i in &need {
            l.bands[i] = true;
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
        let mut all: Vec<Puzzle<'static>> = l.all.as_ref().clone();
        for (&i, text) in need.iter().zip(texts) {
            // Kept for the life of the page: the puzzles borrow their text from it.
            let got = text
                .map(|t| parse_all(Box::leak(t.into_boxed_str())))
                .unwrap_or_default();
            // A failed band (or an error page in its place) is tried again next time.
            if got.is_empty() {
                l.bands[i] = false;
            }
            all.extend(got);
        }
        l.all = Arc::new(all);
        if l.all.is_empty() {
            Err("Couldn\u{2019}t load the puzzles. Check your connection and try again.".into())
        } else {
            Ok(l.all.clone())
        }
    })
}

thread_local! {
    pub(super) static FILLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Recently seen puzzle ids, so they don't come back straight away (kept across visits
    /// to the page).
    pub(super) static RECENT: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Once play has started, downloads the remaining bands one at a time, nearest to `rating`
/// first, so puzzles keep coming after the connection drops (with the site still open).
/// Runs once per page load; `all` gets each band as it arrives.
pub(super) fn fill_in_background(
    rating: i32,
    all: RwSignal<Option<Result<Arc<Vec<Puzzle<'static>>>, String>>>,
) {
    if FILLING.with(|f| f.replace(true)) {
        return;
    }
    spawn_local(async move {
        let mut order: Vec<usize> = (0..PUZZLE_BANDS.len()).collect();
        order.sort_by_key(|&i| gap(rating, &PUZZLE_BANDS[i]));
        for i in order {
            if LOADED.with(|l| l.borrow().bands[i]) {
                continue;
            }
            match load_bands(vec![i]).await {
                Ok(more) => {
                    let _ = all.try_set(Some(Ok(more)));
                }
                // Offline already: stop, and try again on the next visit to Puzzles.
                Err(_) => break,
            }
            if !LOADED.with(|l| l.borrow().bands[i]) {
                break;
            }
        }
        FILLING.with(|f| f.set(false));
    });
}
