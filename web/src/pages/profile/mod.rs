//! Profiles: sign in with a username and password and course, opening and puzzle progress
//! follows you to every device. The server side is the `server` crate (a Rust worker).
//!
//! The password stays in the browser: it is stretched with PBKDF2 into a key, and only the
//! key is sent. Progress is merged, never overwritten (`review_core::sync::merge`), so
//! work done offline or on two devices at once is kept.
mod page;
mod picture;
mod sections;
mod stats;
mod sync;

use crate::util;

pub use page::Account;
pub use picture::ProfileButton;
pub use sync::{ctx, start, sync_now, Sync};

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
