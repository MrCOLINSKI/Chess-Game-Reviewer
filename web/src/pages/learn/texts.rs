//! What a lesson says: the message for each step, the move feed, and where "Next" goes.
use super::courses::side_name;
use super::drill::{Phase, Src};
use super::play_on::note_for;
use crate::app::Route;
use leptos::prelude::*;
use review_core::course::{courses, Chapter};
use review_core::pgn::move_number as move_label;
use shakmaty::Color;

/// "1. e4: note" for the move before ply `p`.
fn last_move(ch: &Chapter, p: usize) -> Option<String> {
    (p > 0).then(|| {
        format!(
            "{} {}: {}",
            move_label(p - 1),
            ch.steps[p - 1].san,
            note_for(ch, p - 1)
        )
    })
}

/// The message bubble while stepping through or drilling a line: (title, text, tone).
pub(super) fn step_bubble(
    ch: &Chapter,
    p: usize,
    ph: Phase,
    wrong: bool,
    hint: bool,
    also: Option<&str>,
) -> (String, String, &'static str) {
    let n = ch.steps.len();
    let side = ch.side;
    if p < n && ch.turn(p) == side {
        if let Some(name) = also {
            return (crate::pages::openings::also_book(name), String::new(), "");
        }
        if wrong {
            let t = if hint {
                "Not that one. Follow the arrow."
            } else {
                "Not that one. Try again."
            };
            return (t.into(), String::new(), "bad");
        }
        if ph == Phase::Learn {
            return (
                format!("Play {} {}", move_label(p), ch.steps[p].san),
                note_for(ch, p),
                "learn",
            );
        }
        let t = if hint {
            "Follow the arrow"
        } else {
            "Your move"
        };
        return (
            t.into(),
            last_move(ch, p).unwrap_or_else(|| "Play the first move of the line.".into()),
            "",
        );
    }
    (
        format!("{} to move\u{2026}", side_name(!side)),
        last_move(ch, p).unwrap_or_default(),
        "",
    )
}

/// Moves so far with their notes, newest first.
pub(super) fn feed(ch: &'static Chapter, side: Color, p: usize) -> impl IntoView {
    (0..p)
        .rev()
        .map(|i| {
            let s = &ch.steps[i];
            let mine = ch.turn(i) == side;
            view! {
                <div class="crs-feed-row" class:mine=mine class:latest={i + 1 == p}>
                    <span class="crs-feed-mv">{move_label(i)}" "{s.san.clone()}</span>
                    <span class="crs-feed-note">{note_for(ch, i)}</span>
                </div>
            }
        })
        .collect_view()
}

/// Where "Next" goes after a lesson: the review queue, the review list, or the next line.
pub(super) fn next_target(src: Src, reviewing: bool, picked: bool) -> Option<Route> {
    if reviewing {
        return Some(Route::ReviewNext);
    }
    if picked {
        return Some(Route::ReviewDue);
    }
    match src {
        Src::Course(course, chapter) if chapter + 1 < courses()[course].chapters.len() => {
            Some(Route::Lesson(course, chapter + 1, false))
        }
        _ => None,
    }
}
