//! The game shown on an opening page: the book line plus any moves played against
//! Stockfish, and what's derived from it (move notes, the named opening so far).
use crate::services::engine::{level_label, LEVELS as ELOS};
use crate::ui::sound;
use leptos::prelude::*;
use review_core::book::{lines, Book, Line};
use review_core::pgn::move_number as move_no;
use shakmaty::{Chess, Color, Move, Position};
use std::time::Duration;

const ENGINE_FAILED: &str = "Stockfish couldn\u{2019}t move.";

#[derive(Clone, Copy)]
pub(super) struct Game {
    pub(super) positions: RwSignal<Vec<Chess>>,
    pub(super) moves: RwSignal<Vec<Move>>,
    pub(super) sans: RwSignal<Vec<String>>,
    pub(super) ply: RwSignal<usize>,
    /// The side the player plays.
    pub(super) side: RwSignal<Color>,
    /// Bumped to cancel a pending engine move.
    pub(super) token: RwSignal<u32>,
    /// Message under the board (mistakes, game over).
    pub(super) note: RwSignal<Option<String>>,
    pub(super) elo: RwSignal<u32>,
}

impl Game {
    pub(super) fn len(self) -> usize {
        self.moves.with(Vec::len)
    }

    fn last(self) -> Option<Chess> {
        self.positions.with_untracked(|ps| ps.last().cloned())
    }

    /// Adds a move to the end of the game and shows it.
    pub(super) fn push(self, m: Move) {
        let Some(pos) = self.last() else {
            return;
        };
        let san = shakmaty::san::SanPlus::from_move(pos.clone(), m).to_string();
        let Ok(next) = pos.play(m) else { return };
        self.positions.update(|v| v.push(next));
        self.moves.update(|v| v.push(m));
        self.sans.update(|v| v.push(san));
        self.ply.set(self.len());
    }

    /// Ends the game if it's over; true when it is.
    pub(super) fn check_over(self) -> bool {
        let Some(end) = self
            .positions
            .with_untracked(|ps| review_core::play::ending(ps))
        else {
            return false;
        };
        let won = (end.result == "1-0") == (self.side.get_untracked() == Color::White);
        let msg = if end.result == "1/2-1/2" {
            format!("Draw by {}.", end.reason)
        } else if won {
            "Checkmate. You win!".into()
        } else {
            "Checkmate. Stockfish wins.".into()
        };
        self.note.set(Some(msg));
        if end.result != "1/2-1/2" && won {
            set_timeout(|| sound::play("solved"), Duration::from_millis(180));
        }
        true
    }

    /// Asks Stockfish for its move and plays it, unless the page moved on meanwhile.
    pub(super) fn engine_turn(self) {
        let t = self.token.get_untracked();
        let Some(pos) = self.last() else {
            return;
        };
        let fen =
            shakmaty::fen::Fen::from_position(&pos, shakmaty::EnPassantMode::Legal).to_string();
        let strength = self.elo.get_untracked();
        self.note.set(None);
        leptos::task::spawn_local(async move {
            let res = crate::services::engine::play(&fen, strength).await;
            if self.token.try_get_untracked() != Some(t) {
                return;
            }
            match res
                .ok()
                .and_then(|u| review_core::review::uci_to_move(&pos, &u))
            {
                Some(m) => {
                    self.push(m);
                    self.check_over();
                }
                None => self.note.set(Some(ENGINE_FAILED.into())),
            }
        });
    }

    /// Opens the game so far (book moves and all) in the game review.
    pub(super) fn review(self, opening: &str) {
        let side = self.side.get_untracked();
        let bot = format!("Stockfish ({})", level_label(self.elo.get_untracked()));
        let (white, black) = if side == Color::White {
            ("You".to_string(), bot)
        } else {
            (bot, "You".to_string())
        };
        let res = self
            .positions
            .with_untracked(|ps| review_core::play::ending(ps))
            .map_or("*", |e| e.result);
        let d = js_sys::Date::new_0();
        let date = format!(
            "{}.{:02}.{:02}",
            d.get_full_year(),
            d.get_month() + 1,
            d.get_date()
        );
        let headers = [
            ("Event", format!("{opening} vs Stockfish")),
            ("Date", date),
            ("White", white),
            ("Black", black),
            ("Result", res.to_string()),
        ];
        let text = self
            .sans
            .with_untracked(|sv| review_core::play::to_pgn(&headers, sv, res));
        crate::util::session_set("pgn", &text);
        crate::app::go(crate::app::Route::Pgn);
    }

    /// A Retry button while Stockfish's last move failed.
    pub(super) fn retry_button(self) -> impl IntoView {
        move || {
            self.note
                .with(|n| n.as_deref() == Some(ENGINE_FAILED))
                .then(|| view! { <button class="btn" on:click=move |_| self.engine_turn()>"Retry"</button> })
        }
    }

    /// Note on the move just played, while watching the book line (`n` book moves, the first
    /// `named` of them the ones it is named for).
    pub(super) fn watch_note(self, n: usize, named: usize, gambit: bool) -> Option<String> {
        let p = self.ply.get();
        if p == 0 || p > n {
            return None;
        }
        let (before, mv) = self
            .positions
            .with(|ps| self.moves.with(|ms| (ps[p - 1].clone(), ms[p - 1])));
        // The book's reply: the line's next move, or the main continuation past its end.
        let next = self.moves.with(|ms| ms.get(p).copied()).or_else(|| {
            let here: Vec<String> = self.sans.with(|s| s[..p].to_vec());
            let (san, _, _) = review_core::teach::alternatives(&here).into_iter().next()?;
            let after = self.positions.with(|ps| ps[p].clone());
            shakmaty::san::San::from_ascii(san.as_bytes())
                .ok()?
                .to_move(&after)
                .ok()
        });
        let note = review_core::teach::move_note(&before, &mv, next.as_ref(), gambit && p <= named);
        let san = self.sans.with(|s| s[p - 1].clone());
        Some(format!("{} {san}: {note}", move_no(p - 1)))
    }

    /// The named opening reached so far (within the first `n` moves).
    pub(super) fn so_far(self, n: usize) -> Option<&'static str> {
        let p = self.ply.get().min(n);
        if p == 0 {
            return None;
        }
        // By position, so a line that transposes into another opening says so.
        self.positions
            .with(|ps| Book::get().openings_along(&ps[..=p]))
            .pop()?
            .map(|o| o.name)
    }
}

/// Longer lines that continue this one (next steps in the tree), direct ones first.
pub(super) fn next_lines(line: &Line) -> Vec<usize> {
    let named = line.moves.len();
    let mut next: Vec<usize> = lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() > named && l.moves.starts_with(&line.moves))
        .map(|(i, _)| i)
        .collect();
    next.sort_by_key(|&i| lines()[i].moves.len());
    next.truncate(12);
    next
}

/// The line this one grows out of.
pub(super) fn parent(line: &Line) -> Option<usize> {
    let named = line.moves.len();
    lines()
        .iter()
        .enumerate()
        .filter(|(_, l)| l.moves.len() < named && line.moves.starts_with(&l.moves))
        .max_by_key(|(_, l)| l.moves.len())
        .map(|(i, _)| i)
}

/// Stockfish strength picker.
pub(super) fn elo_picker(elo: RwSignal<u32>) -> impl IntoView {
    view! {
        <select class="select" aria-label="Stockfish strength" on:change=move |ev| {
            if let Ok(e) = event_target_value(&ev).parse() { elo.set(e) }
        }>
            {ELOS.iter().map(|&e| view! { <option value=e.to_string() selected=move || elo.get() == e>{level_label(e)}</option> }).collect_view()}
        </select>
    }
}
