//! Finished reviews saved in the browser (localStorage), so reopening a game
//! is instant. Keeps the most recent reviews and drops the oldest when full.
use crate::util;
use review_core::cache;
use review_core::pgn::Game;
use review_core::review::PosEval;

const INDEX: &str = "reviews";
const KEEP: usize = 200;

fn key(game: &Game, depth: u32) -> String {
    format!("rv{}:{}:{depth}", cache::VERSION, cache::game_key(game))
}

fn index() -> Vec<String> {
    util::store_get(INDEX)
        .map(|s| {
            s.split(',')
                .filter(|k| !k.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// The saved review at `depth`, or else one made at a greater depth (just as good, and
/// already there).
pub fn load(game: &Game, depth: u32) -> Option<Vec<Option<PosEval>>> {
    std::iter::once(depth)
        .chain(
            crate::app::DEPTHS
                .iter()
                .map(|d| d.0)
                .filter(|&d| d > depth),
        )
        .find_map(|d| {
            let text = util::store_get(&key(game, d))?;
            cache::decode(&text, game.positions.len())
        })
}

pub fn save(game: &Game, depth: u32, evals: &[Option<PosEval>]) {
    let k = key(game, depth);
    let text = cache::encode(evals);
    let mut idx = index();
    idx.retain(|x| *x != k);
    // Make room: drop the oldest reviews while over the limit or the write fails.
    while idx.len() >= KEEP {
        util::store_remove(&idx.remove(0));
    }
    while !util::store_try_set(&k, &text) {
        if idx.is_empty() {
            return;
        }
        let n = idx.len().div_ceil(2);
        for old in idx.drain(..n) {
            util::store_remove(&old);
        }
    }
    idx.push(k);
    util::store_try_set(INDEX, &idx.join(","));
}

/// Makes room in full storage for something that can't be made again: drops the older half of
/// the saved reviews, then the scans of linked accounts. False once there is nothing to drop.
pub fn free_space() -> bool {
    let mut idx = index();
    if !idx.is_empty() {
        for old in idx.drain(..idx.len().div_ceil(2)) {
            util::store_remove(&old);
        }
        util::store_remove(INDEX);
        if !idx.is_empty() {
            util::store_try_set(INDEX, &idx.join(","));
        }
        return true;
    }
    crate::services::scan::drop_one()
}
