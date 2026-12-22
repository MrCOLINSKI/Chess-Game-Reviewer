//! Playing on against Stockfish from the end of a line, and the lesson's message texts.
use super::courses::{plural, side_name};
use super::drill::Phase;
use super::today;
use crate::services::engine::level_label;
use crate::ui::sound;
use leptos::prelude::*;
use review_core::course::{Chapter, Memory, MAX_LEVEL};
use shakmaty::fen::Fen;
use shakmaty::{Chess, Color, EnPassantMode, Move, Position};
use std::time::Duration;

/// The game against Stockfish that follows a line: positions from the end of the line and
/// the moves between them.
#[derive(Clone, Copy)]
pub(super) struct PlayOn {
    pub(super) ch: &'static Chapter,
    pub(super) side: Color,
    pub(super) token: RwSignal<u32>,
    pub(super) game: RwSignal<Vec<Chess>>,
    pub(super) game_moves: RwSignal<Vec<Move>>,
    pub(super) thinking: RwSignal<bool>,
    pub(super) over: RwSignal<Option<(String, bool)>>,
    pub(super) elo: RwSignal<u32>,
}

impl PlayOn {
    /// The current position of the game (the end of the line before it starts).
    pub(super) fn pos(self) -> Chess {
        self.game
            .with_untracked(|g| g.last().cloned())
            .unwrap_or_else(|| self.ch.positions[self.ch.steps.len()].clone())
    }

    /// Ends the game on mate or a draw (repetition and the 50-move rule too); true if it
    /// ended.
    pub(super) fn check_over(self) -> bool {
        let Some(end) = self.game.with_untracked(|g| review_core::play::ending(g)) else {
            return false;
        };
        let msg = if end.result == "1/2-1/2" {
            (format!("Draw by {}.", end.reason), false)
        } else if (end.result == "1-0") == (self.side == Color::White) {
            ("Checkmate. You win!".to_string(), true)
        } else {
            ("Checkmate. Stockfish wins.".to_string(), false)
        };
        self.over.set(Some(msg.clone()));
        if msg.1 {
            set_timeout(|| sound::play("solved"), Duration::from_millis(180));
        }
        true
    }

    pub(super) fn push(self, mv: Move) {
        let pos = self.pos();
        let Ok(next) = pos.clone().play(mv) else {
            return;
        };
        sound::play_move(&pos, &mv);
        self.game.update(|g| g.push(next));
        self.game_moves.update(|m| m.push(mv));
    }

    /// Asks Stockfish for its move and plays it (unless the lesson moved on meanwhile).
    pub(super) fn engine_turn(self) {
        let t = self.token.get_untracked();
        let pos = self.pos();
        let fen = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
        let strength = self.elo.get_untracked();
        self.thinking.set(true);
        leptos::task::spawn_local(async move {
            let res = crate::services::engine::play(&fen, strength).await;
            if self.token.try_get_untracked() != Some(t) {
                return;
            }
            self.thinking.set(false);
            match res
                .ok()
                .and_then(|u| review_core::review::uci_to_move(&pos, &u))
            {
                Some(m) => {
                    self.push(m);
                    self.check_over();
                }
                None => self.over.set(Some((
                    "Stockfish couldn\u{2019}t move. Restart to try again.".into(),
                    false,
                ))),
            }
        });
    }

    /// The message bubble while playing on: (title, text, tone).
    pub(super) fn bubble(self) -> (String, String, &'static str) {
        let elo = self.elo;
        if let Some((msg, won)) = self.over.get() {
            return (
                msg,
                "Restart to play the position again, or go back to the line.".into(),
                if won { "good" } else { "bad" },
            );
        }
        if self.thinking.get() {
            return (
                "Stockfish is thinking\u{2026}".into(),
                format!("Level: {}.", level_label(elo.get())),
                "",
            );
        }
        let k = self.game_moves.with(|m| m.len());
        let text = if k == 0 {
            format!("The book ends here. Play any move against Stockfish ({}) and see if you can use the position. Change the level below.", level_label(elo.get()))
        } else {
            format!(
                "{} past the book. Level: {}.",
                plural(k, "move"),
                level_label(elo.get())
            )
        };
        ("Your move".into(), text, "learn")
    }
}

/// The message bubble once a lesson is over: (title, text, tone).
pub(super) fn done_bubble(
    side: Color,
    finished: Phase,
    result: Option<Memory>,
    mistakes: u32,
    streak: u32,
) -> (String, String, &'static str) {
    let streak_txt = if streak > 1 {
        format!(" {streak}-day streak.")
    } else {
        String::new()
    };
    match (finished, result) {
        (Phase::Drill, Some(m)) if mistakes == 0 => (
            "Perfect, no mistakes!".into(),
            if m.level >= MAX_LEVEL {
                let d = m.due.saturating_sub(today());
                format!("Mastered. Next review in {}.{streak_txt}", plural(d as usize, "day"))
            } else {
                let d = m.due.saturating_sub(today());
                format!("Next review in {}.{streak_txt}", plural(d as usize, "day"))
            },
            "good",
        ),
        (Phase::Drill, _) => (
            format!("Done, with {}", plural(mistakes as usize, "mistake")),
            format!("Play it again until it\u{2019}s clean. It\u{2019}ll also come back for review tomorrow.{streak_txt}"),
            "bad",
        ),
        _ => (
            "You played the whole line".into(),
            format!(
                "Now play it from memory as {}: no arrows this time.",
                side_name(side)
            ),
            "good",
        ),
    }
}

/// The note for a move: the hand-written one, or a generated sentence.
pub(super) fn note_for(ch: &Chapter, i: usize) -> String {
    let s = &ch.steps[i];
    if !s.note.is_empty() {
        return s.note.clone();
    }
    let next = ch.steps.get(i + 1).map(|s| s.mv);
    review_core::teach::move_note(&ch.positions[i], &s.mv, next.as_ref(), false)
}
