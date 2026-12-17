//! Lesson state shared by the lesson view: phases, the auto-reply loop and where a line comes from.
use super::{bump_streak, chapter_key, memory, save, today};
use crate::app::Route;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::course::{courses, Chapter, Memory};
use shakmaty::{Chess, Color};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Phase {
    /// Guided: arrows show each move, with the reason.
    Learn,
    /// From memory: no arrows; mistakes count.
    Drill,
    /// Finished; `Lesson::result` says how a drill went.
    Done,
    /// Playing on from the end of the line against Stockfish.
    Play,
}

/// Everything the auto-reply loop needs (all Copy).
#[derive(Clone, Copy)]
pub(super) struct Ctx {
    pub(super) ch: &'static Chapter,
    pub(super) src: Src,
    pub(super) ply: RwSignal<usize>,
    pub(super) phase: RwSignal<Phase>,
    /// Phase the lesson finished from.
    pub(super) finished: RwSignal<Phase>,
    pub(super) token: RwSignal<u32>,
    pub(super) mistakes: RwSignal<u32>,
    pub(super) result: RwSignal<Option<Memory>>,
    /// Day streak after this drill, when it moved.
    pub(super) streak: RwSignal<u32>,
}

/// Plays the other side's moves until it's the learner's turn; finishes at the end.
pub(super) fn reply(x: Ctx) {
    let p = x.ply.get_untracked();
    let n = x.ch.steps.len();
    if p >= n {
        finish(x);
        return;
    }
    if x.ch.turn(p) == x.ch.side {
        return;
    }
    let t = x.token.get_untracked();
    let ms = if x.phase.get_untracked() != Phase::Drill {
        900
    } else {
        500
    };
    set_timeout(
        move || {
            if x.token.try_get_untracked() == Some(t) {
                x.ply.set(p + 1);
                reply(x);
            }
        },
        Duration::from_millis(ms),
    );
}

fn finish(x: Ctx) {
    let key = x.src.key();
    let ph = x.phase.get_untracked();
    match ph {
        Phase::Learn => {
            if memory(&key).is_none() {
                save(&key, Memory::default());
            }
            x.result.set(None);
        }
        Phase::Drill => {
            let m = memory(&key)
                .unwrap_or_default()
                .after_drill(x.mistakes.get_untracked(), today());
            save(&key, m);
            if let Src::Book(i) = x.src {
                if x.mistakes.get_untracked() == 0 {
                    crate::pages::openings::mark_learned(i);
                }
            }
            x.result.set(Some(m));
            x.streak.set(bump_streak());
        }
        Phase::Done | Phase::Play => return,
    }
    x.finished.set(ph);
    x.phase.set(Phase::Done);
    set_timeout(|| sound::play("solved"), Duration::from_millis(250));
}

/// Where a lesson's line comes from: a chapter of a hand-written course, or any book line.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Src {
    Course(usize, usize),
    Book(usize),
}

impl Src {
    pub(super) fn key(self) -> String {
        match self {
            Src::Course(c, i) => chapter_key(&courses()[c], i),
            Src::Book(i) => format!("book/{i}"),
        }
    }
    /// Title line above the lesson: the course, or the opening family.
    pub(super) fn label(self) -> String {
        match self {
            Src::Course(c, _) => courses()[c].name.clone(),
            Src::Book(i) => review_core::book::lines()[i].family().to_string(),
        }
    }
    pub(super) fn back(self) -> Route {
        match self {
            Src::Course(c, _) => Route::Course(c),
            Src::Book(i) => Route::Opening(i, false),
        }
    }
    /// The lesson page for this line: step by step, or from memory.
    pub(super) fn route(self, drill: bool) -> Route {
        match self {
            Src::Course(c, i) => Route::Lesson(c, i, drill),
            Src::Book(i) => Route::BookLesson(i, drill),
        }
    }
    /// The line a review key belongs to; None for a line that no longer exists.
    pub(super) fn from_key(key: &str) -> Option<Src> {
        if let Some(i) = key.strip_prefix("book/") {
            let i: usize = i.parse().ok()?;
            // Before the opening book has loaded, keep it (it can't be checked yet).
            let lines = review_core::book::lines();
            return (lines.is_empty() || i < lines.len()).then_some(Src::Book(i));
        }
        let (slug, i) = key.rsplit_once('/')?;
        let i: usize = i.parse().ok()?;
        let c = courses().iter().position(|c| c.slug == slug)?;
        (i < courses()[c].chapters.len()).then_some(Src::Course(c, i))
    }
    /// The line itself; None for an opening the book can't build a lesson from.
    pub(super) fn chapter(self) -> Option<&'static Chapter> {
        match self {
            Src::Course(c, i) => courses().get(c)?.chapters.get(i),
            Src::Book(i) => review_core::course::book_chapter(i),
        }
    }
}

/// Position of a phase in the Step by step → From memory strip.
pub(super) fn stage_rank(p: Phase) -> usize {
    match p {
        Phase::Learn => 0,
        _ => 1,
    }
}

pub(super) fn turn_of(pos: &Chess) -> Color {
    shakmaty::Position::turn(pos)
}

/// A one-off burst of paper over the board for a perfect run.
pub(super) fn confetti() -> impl IntoView {
    const COLORS: [&str; 5] = ["#2f7d5b", "#d9a22a", "#e06c4f", "#4a7fc1", "#9b6bc9"];
    let bits = (0..36)
        .map(|i| {
            let r = js_sys::Math::random;
            let style = format!(
                "left:{:.0}%;background:{};animation-delay:{:.2}s;--dx:{:.0}px;--rot:{:.0}deg;width:{:.0}px",
                r() * 100.0,
                COLORS[i % COLORS.len()],
                r() * 0.35,
                (r() - 0.5) * 140.0,
                r() * 720.0 - 360.0,
                6.0 + r() * 5.0,
            );
            view! { <i style=style></i> }
        })
        .collect_view();
    view! { <div class="confetti" aria-hidden="true">{bits}</div> }
}
