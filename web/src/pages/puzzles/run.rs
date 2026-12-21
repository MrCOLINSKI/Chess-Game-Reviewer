//! A puzzle being solved: where the solver is, the line, and playing out the solution.
use crate::ui::sound;
use crate::util;
use leptos::prelude::*;
use review_core::puzzle::Puzzle;
use shakmaty::{Chess, Color, Move};
use std::sync::Arc;
use std::time::Duration;

/// Where the solver is in the current puzzle.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Status {
    /// The opponent's set-up move (or reply) is about to be played.
    Waiting,
    YourMove,
    /// A wrong move is on the board; Retry, Solution or Next.
    Wrong,
    Solved,
    /// The solution was shown.
    Revealed,
}

/// One puzzle being played: its full line and how far into it the board is.
#[derive(Clone)]
pub(super) struct Run {
    pub(super) puzzle: Arc<Puzzle<'static>>,
    pub(super) start: Chess,
    pub(super) line: Arc<Vec<(Chess, Move)>>,
    pub(super) solver: Color,
    /// Moves of `line` on the board.
    pub(super) step: usize,
    /// A move played off the line: a different mate (solves it) or a mistake (shown until Retry).
    pub(super) extra: Option<(Chess, Move)>,
}

impl Run {
    pub(super) fn new(p: &Puzzle<'static>) -> Option<Run> {
        Some(Run {
            start: p.initial()?,
            line: Arc::new(p.line()?),
            solver: p.solver()?,
            puzzle: Arc::new(p.clone()),
            step: 0,
            extra: None,
        })
    }
    pub(super) fn current(&self) -> (&Chess, Option<&Move>) {
        match (&self.extra, self.step) {
            (Some((pos, m)), _) => (pos, Some(m)),
            (None, 0) => (&self.start, None),
            (None, s) => (&self.line[s - 1].0, Some(&self.line[s - 1].1)),
        }
    }
    /// Play the next move of the line, with its sound.
    pub(super) fn step_forward(&mut self) {
        if let Some((_, m)) = self.line.get(self.step) {
            sound::play_move(self.current().0, m);
            self.step += 1;
        }
    }
    pub(super) fn at_end(&self) -> bool {
        self.step == self.line.len()
    }
}

pub(super) fn stored<T: std::str::FromStr>(key: &str, default: T) -> T {
    util::store_get(key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Plays the rest of the line, one move at a time, from the puzzle's start.
pub(super) fn begin_reveal(
    run: RwSignal<Option<Run>>,
    status: RwSignal<Status>,
    verdict: RwSignal<Option<(u8, bool)>>,
    selected: RwSignal<Option<u8>>,
    hint: RwSignal<u8>,
    token: RwSignal<u32>,
) {
    token.update(|t| *t += 1);
    // Drop a wrong move; keep the correct ones already played.
    run.update(|r| {
        if let Some(r) = r {
            r.extra = None;
            r.step = r.step.max(1);
        }
    });
    selected.set(None);
    verdict.set(None);
    hint.set(0);
    status.set(Status::Revealed);
    fn step(run: RwSignal<Option<Run>>, token: RwSignal<u32>) {
        let t = token.get_untracked();
        set_timeout(
            move || {
                if token.try_get_untracked() != Some(t) {
                    return;
                }
                let more = run
                    .try_update(|r| {
                        r.as_mut().map(|r| {
                            r.step_forward();
                            !r.at_end()
                        })
                    })
                    .flatten()
                    .unwrap_or(false);
                if more {
                    step(run, token);
                }
            },
            Duration::from_millis(600),
        );
    }
    step(run, token);
}

pub(super) fn theme_label(tag: &str) -> String {
    let mut out = String::new();
    for (i, ch) in tag.chars().enumerate() {
        if i == 0 {
            out.extend(ch.to_uppercase());
        } else if ch.is_ascii_uppercase() {
            out.push(' ');
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_ascii_digit() && !out.ends_with(|c: char| c.is_ascii_digit()) {
            out.push(' ');
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

/// The message above the board: (title, text, tone). `fresh` is this attempt's rating
/// change, `delta` the puzzle's; `correct`: the solver's last move was right.
pub(super) fn message(
    status: Status,
    fresh: Option<i32>,
    delta: Option<i32>,
    hint: u8,
    side: Color,
    correct: bool,
    coach: Option<(String, &'static str)>,
) -> (String, String, &'static str) {
    match status {
        Status::Wrong => (
            "Incorrect".to_string(),
            "That wasn\u{2019}t it. Want to try again?".to_string(),
            "bad",
        ),
        Status::Solved => {
            // `delta` stays for the whole puzzle; `fresh` only for this attempt, so a
            // replay after Again isn't credited a second time.
            let (title, text) = match (fresh, delta) {
                (Some(d), _) if d > 0 => (
                    "Solved!",
                    format!("Nice work. Your puzzle rating went up by {d}."),
                ),
                (None, Some(d)) if d > 0 => (
                    "Solved",
                    "Solved again. Replays don\u{2019}t change your rating.".to_string(),
                ),
                (_, Some(d)) if d < 0 => (
                    "Solved",
                    format!(
                        "You got there. The hint or miss cost {} rating point{}.",
                        -d,
                        if d == -1 { "" } else { "s" }
                    ),
                ),
                _ => ("Solved", "You got there.".to_string()),
            };
            (title.to_string(), text, "good")
        }
        Status::Revealed => (
            "Solution".to_string(),
            "Here\u{2019}s how it goes. On to the next one.".to_string(),
            "",
        ),
        _ if hint == 1 => (
            "Hint".to_string(),
            format!(
                "{} The ringed piece makes the move.",
                coach.map(|c| c.1).unwrap_or("")
            )
            .trim_start()
            .to_string(),
            "hint",
        ),
        _ if hint > 1 => (
            "Hint".to_string(),
            "The arrow shows the move. Play it to carry on.".to_string(),
            "hint",
        ),
        _ => {
            let s = if side == Color::White {
                "White"
            } else {
                "Black"
            };
            (
                format!("{s} to move"),
                if correct {
                    "Correct. Keep going!".to_string()
                } else {
                    coach.map(|c| c.0).unwrap_or_default()
                },
                if correct { "good" } else { "" },
            )
        }
    }
}
