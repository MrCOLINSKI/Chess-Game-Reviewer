//! Pieces of the single-line trainer: its modes, header label and timed play.
use super::book::mark_learned;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::pgn::turn_at;
use shakmaty::Color;
use std::time::Duration;

/// Pause before the trainer plays the other side's move.
const REPLY_MS: u64 = 450;
/// Pause between moves when the line plays itself.
const AUTOPLAY_MS: u64 = 900;

/// "then 12 more moves of main line" for the header.
pub(super) fn depth_label(named: usize, extra: usize) -> String {
    let full = named + extra;
    if extra == 0 {
        format!("{} moves", full.div_ceil(2))
    } else {
        format!("{} moves with the main line", full.div_ceil(2))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Watch,
    Practice,
    /// Playing on from the end of the line against Stockfish.
    Play,
}

/// Practice: play the other side's moves until it's the player's turn; at the end of
/// the line, say how it went and mark it learned after a clean run from move 1.
#[allow(clippy::too_many_arguments)]
pub(super) fn reply(
    ply: RwSignal<usize>,
    side: RwSignal<Color>,
    token: RwSignal<u32>,
    note: RwSignal<Option<String>>,
    n: usize,
    mistakes: RwSignal<u32>,
    is_learned: RwSignal<bool>,
    index: usize,
    from: RwSignal<usize>,
) {
    let t = token.get_untracked();
    let p = ply.get_untracked();
    if p >= n {
        let m = mistakes.get_untracked();
        if m == 0 && from.get_untracked() > 0 {
            note.set(Some(format!(
                "Clean from move {} to the end. Play it from move 1 without mistakes to mark it learned.",
                from.get_untracked() / 2 + 1
            )));
        } else if m == 0 {
            mark_learned(index);
            is_learned.set(true);
            note.set(Some("You know this line! Marked as learned.".into()));
        } else {
            note.set(Some(format!(
                "Line done with {m} mistake{} or hint{0}. Do it once without help to mark it learned.",
                if m == 1 { "" } else { "s" }
            )));
        }
        set_timeout(|| sound::play("solved"), Duration::from_millis(180));
        return;
    }
    if turn_at(p) == side.get_untracked() {
        return;
    }
    set_timeout(
        move || {
            if token.try_get_untracked() == Some(t) {
                ply.set(p + 1);
                reply(ply, side, token, note, n, mistakes, is_learned, index, from);
            }
        },
        Duration::from_millis(REPLY_MS),
    );
}

/// Watch mode: step `ply` forward every [`AUTOPLAY_MS`] until `end` or until paused. `run`
/// counts the starts, so a pause and a quick restart don't leave two timers stepping.
pub(super) fn tick(autoplay: RwSignal<bool>, run: RwSignal<u32>, ply: RwSignal<usize>, end: usize) {
    let mine = run.get_untracked();
    set_timeout(
        move || {
            if autoplay.try_get_untracked() != Some(true) || run.try_get_untracked() != Some(mine) {
                return;
            }
            let p = ply.get_untracked() + 1;
            if p > end {
                autoplay.set(false);
                return;
            }
            ply.set(p);
            if p == end {
                autoplay.set(false);
            } else {
                tick(autoplay, run, ply, end);
            }
        },
        Duration::from_millis(AUTOPLAY_MS),
    );
}
