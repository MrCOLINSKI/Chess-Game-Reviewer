//! A game between two people ("Play a friend"): the shared state both browsers
//! keep in sync, and the rules for changing it. Moves are UCI strings so the state
//! is plain JSON; every change bumps `v` so the newest state wins.
use serde::{Deserialize, Serialize};
use shakmaty::fen::Epd;
use shakmaty::uci::UciMove;
use shakmaty::{Chess, Color, EnPassantMode, Move, Position};

/// A pending offer from one player that the other can accept.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Offer {
    Draw,
    Takeback,
    Rematch,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    #[serde(default)]
    pub v: u64,
    /// Player ids in each seat (None: free).
    #[serde(default)]
    pub white: Option<String>,
    #[serde(default)]
    pub black: Option<String>,
    #[serde(default)]
    pub moves: Vec<String>,
    /// Set by a resignation or an agreed draw ("1-0", "0-1", "1/2-1/2").
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub offer: Option<(String, Offer)>,
    /// Games played in this room so far (bumped by a rematch).
    #[serde(default)]
    pub round: u32,
}

/// How a finished game ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub result: &'static str,
    pub winner: Option<Color>,
    pub why: &'static str,
}

impl Game {
    pub fn new(white: Option<String>, black: Option<String>) -> Game {
        Game {
            v: 1,
            white,
            black,
            ..Game::default()
        }
    }

    /// Whether `self` should replace `other` (newer version; ties broken the same
    /// way on both sides so two simultaneous changes settle on one).
    pub fn newer_than(&self, other: &Game) -> bool {
        match self.v.cmp(&other.v) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => {
                self != other
                    && serde_json::to_string(self).unwrap_or_default()
                        > serde_json::to_string(other).unwrap_or_default()
            }
        }
    }

    /// Positions (start included) and the moves between them. Stops at a bad move.
    pub fn replay(&self) -> (Vec<Chess>, Vec<Move>) {
        let mut pos = Chess::default();
        let mut ps = vec![pos.clone()];
        let mut ms = Vec::new();
        for u in &self.moves {
            let Some(m) = u
                .parse::<UciMove>()
                .ok()
                .and_then(|u| u.to_move(&pos).ok())
            else {
                break;
            };
            let Ok(next) = pos.clone().play(m) else { break };
            pos = next;
            ps.push(pos.clone());
            ms.push(m);
        }
        (ps, ms)
    }

    pub fn color_of(&self, id: &str) -> Option<Color> {
        if self.white.as_deref() == Some(id) {
            Some(Color::White)
        } else if self.black.as_deref() == Some(id) {
            Some(Color::Black)
        } else {
            None
        }
    }

    fn seat(&self, c: Color) -> Option<&str> {
        match c {
            Color::White => self.white.as_deref(),
            Color::Black => self.black.as_deref(),
        }
    }

    /// Take a free seat (preferring `pref`). True if the state changed.
    pub fn sit(&mut self, id: &str, pref: Option<Color>) -> bool {
        if self.color_of(id).is_some() {
            return false;
        }
        let order = match pref {
            Some(Color::Black) => [Color::Black, Color::White],
            _ => [Color::White, Color::Black],
        };
        for c in order {
            if self.seat(c).is_none() {
                match c {
                    Color::White => self.white = Some(id.to_string()),
                    Color::Black => self.black = Some(id.to_string()),
                }
                self.v += 1;
                return true;
            }
        }
        false
    }

    pub fn outcome(&self) -> Option<Outcome> {
        if let Some(r) = &self.result {
            let (result, winner) = match r.as_str() {
                "1-0" => ("1-0", Some(Color::White)),
                "0-1" => ("0-1", Some(Color::Black)),
                _ => ("1/2-1/2", None),
            };
            let why = match self.reason.as_deref() {
                Some("resign") => "resignation",
                Some("timeout") => "time",
                _ => "agreement",
            };
            return Some(Outcome {
                result,
                winner,
                why,
            });
        }
        let (ps, _) = self.replay();
        let pos = ps.last()?;
        let draw = |why| {
            Some(Outcome {
                result: "1/2-1/2",
                winner: None,
                why,
            })
        };
        if pos.is_checkmate() {
            let winner = !pos.turn();
            return Some(Outcome {
                result: if winner == Color::White { "1-0" } else { "0-1" },
                winner: Some(winner),
                why: "checkmate",
            });
        }
        if pos.is_stalemate() {
            return draw("stalemate");
        }
        if pos.is_insufficient_material() {
            return draw("insufficient material");
        }
        if pos.halfmoves() >= 100 {
            return draw("the 50-move rule");
        }
        let key = |p: &Chess| Epd::from_position(p, EnPassantMode::Legal).to_string();
        let now = key(pos);
        if ps.iter().filter(|p| key(p) == now).count() >= 3 {
            return draw("repetition");
        }
        None
    }

    /// Whose move it is (from the moves played).
    pub fn turn(&self) -> Color {
        if self.moves.len() % 2 == 0 {
            Color::White
        } else {
            Color::Black
        }
    }

    /// `id` plays `m` if it's their move. `any_side` lets one device play both.
    pub fn play(&mut self, id: &str, m: Move, any_side: bool) -> bool {
        if self.outcome().is_some() {
            return false;
        }
        let (ps, ms) = self.replay();
        if ms.len() != self.moves.len() {
            return false;
        }
        let pos = ps.last().expect("start position");
        if !any_side && self.seat(pos.turn()) != Some(id) {
            return false;
        }
        if !pos.is_legal(m) {
            return false;
        }
        self.moves
            .push(m.to_uci(shakmaty::CastlingMode::Standard).to_string());
        self.offer = None;
        self.v += 1;
        true
    }

    pub fn resign(&mut self, id: &str) -> bool {
        let Some(c) = self.color_of(id) else {
            return false;
        };
        if self.outcome().is_some() {
            return false;
        }
        self.result = Some(if c == Color::White { "0-1" } else { "1-0" }.into());
        self.reason = Some("resign".into());
        self.offer = None;
        self.v += 1;
        true
    }

    /// Offer a draw, takeback or rematch (whichever fits the game's state).
    pub fn propose(&mut self, id: &str, kind: Offer) -> bool {
        if self.color_of(id).is_none() {
            return false;
        }
        let over = self.outcome().is_some();
        let ok = match kind {
            Offer::Rematch => over,
            Offer::Draw => !over && !self.moves.is_empty(),
            Offer::Takeback => !over && self.takeback_plies(id) > 0,
        };
        if !ok || self.offer == Some((id.to_string(), kind)) {
            return false;
        }
        self.offer = Some((id.to_string(), kind));
        self.v += 1;
        true
    }

    /// Withdraw your own offer or decline the other player's.
    pub fn clear_offer(&mut self) -> bool {
        if self.offer.take().is_some() {
            self.v += 1;
            true
        } else {
            false
        }
    }

    /// Plies a takeback for `id` removes: back to their last move.
    pub fn takeback_plies(&self, id: &str) -> usize {
        let Some(c) = self.color_of(id) else { return 0 };
        let n = self.moves.len();
        // Ply i (0-based) was played by White when i is even.
        let mover = |i: usize| if i % 2 == 0 { Color::White } else { Color::Black };
        if n >= 1 && mover(n - 1) == c {
            1
        } else if n >= 2 {
            2
        } else {
            0
        }
    }

    /// The other player accepts the pending offer.
    pub fn accept(&mut self, id: &str) -> bool {
        let Some((by, kind)) = self.offer.clone() else {
            return false;
        };
        if by == id || self.color_of(id).is_none() {
            return false;
        }
        match kind {
            Offer::Draw => {
                self.result = Some("1/2-1/2".into());
                self.reason = Some("agreed".into());
            }
            Offer::Takeback => {
                let k = self.takeback_plies(&by);
                self.moves.truncate(self.moves.len() - k);
            }
            Offer::Rematch => {
                std::mem::swap(&mut self.white, &mut self.black);
                self.moves.clear();
                self.result = None;
                self.reason = None;
                self.round += 1;
            }
        }
        self.offer = None;
        self.v += 1;
        true
    }

    /// The game as PGN, for the review screen.
    pub fn pgn(&self, white: &str, black: &str, date: &str) -> String {
        let (ps, ms) = self.replay();
        let result = self.outcome().map(|o| o.result).unwrap_or("*");
        let mut out = format!(
            "[Event \"Friendly game\"]\n[Date \"{date}\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n[Result \"{result}\"]\n\n"
        );
        for (i, (p, m)) in ps.iter().zip(&ms).enumerate() {
            if i % 2 == 0 {
                out.push_str(&format!("{}. ", i / 2 + 1));
            }
            out.push_str(&shakmaty::san::SanPlus::from_move(p.clone(), *m).to_string());
            out.push(' ');
        }
        out.push_str(result);
        out.push('\n');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(g: &Game, uci: &str) -> Move {
        let (ps, _) = g.replay();
        uci.parse::<UciMove>()
            .unwrap()
            .to_move(ps.last().unwrap())
            .unwrap()
    }

    fn game() -> Game {
        Game::new(Some("a".into()), Some("b".into()))
    }

    #[test]
    fn players_move_in_turn() {
        let mut g = game();
        let e4 = mv(&g, "e2e4");
        assert!(!g.play("b", e4, false));
        assert!(g.play("a", e4, false));
        let e5 = mv(&g, "e7e5");
        assert!(!g.play("a", e5, false));
        assert!(g.play("b", e5, false));
        assert_eq!(g.moves, ["e2e4", "e7e5"]);
        assert_eq!(g.v, 3);
    }

    #[test]
    fn mate_ends_the_game() {
        let mut g = game();
        for (who, u) in [("a", "f2f3"), ("b", "e7e5"), ("a", "g2g4"), ("b", "d8h4")] {
            let m = mv(&g, u);
            assert!(g.play(who, m, false));
        }
        let o = g.outcome().unwrap();
        assert_eq!((o.result, o.why), ("0-1", "checkmate"));
        assert!(!g.resign("a"));
    }

    #[test]
    fn seats_fill_and_newest_state_wins() {
        let mut g = Game::new(Some("a".into()), None);
        assert!(g.sit("b", Some(Color::White)));
        assert_eq!(g.black.as_deref(), Some("b"));
        assert!(!g.sit("c", None));
        let mut x = g.clone();
        let mut y = g.clone();
        assert!(x.resign("a"));
        let e4 = mv(&y, "e2e4");
        assert!(y.play("a", e4, false));
        // Same version, different content: both sides pick the same one.
        assert!(x.newer_than(&y) != y.newer_than(&x));
    }

    #[test]
    fn takeback_draw_and_rematch() {
        let mut g = game();
        let e4 = mv(&g, "e2e4");
        g.play("a", e4, false);
        let e5 = mv(&g, "e7e5");
        g.play("b", e5, false);
        // White asks after Black replied: both moves go.
        assert_eq!(g.takeback_plies("a"), 2);
        assert!(g.propose("a", Offer::Takeback));
        assert!(!g.accept("a"));
        assert!(g.accept("b"));
        assert!(g.moves.is_empty());
        let e4 = mv(&g, "e2e4");
        g.play("a", e4, false);
        assert!(g.propose("b", Offer::Draw));
        assert!(g.accept("a"));
        assert_eq!(g.outcome().unwrap().result, "1/2-1/2");
        assert!(g.propose("a", Offer::Rematch));
        assert!(g.accept("b"));
        assert_eq!(g.white.as_deref(), Some("b"));
        assert_eq!(g.round, 1);
        assert!(g.outcome().is_none());
        assert!(g.pgn("W", "B", "2026.12.01").ends_with("*\n"));
    }

    #[test]
    fn repetition_is_a_draw() {
        let mut g = game();
        for u in ["g1f3", "g8f6", "f3g1", "f6g8", "g1f3", "g8f6", "f3g1", "f6g8"] {
            let m = mv(&g, u);
            assert!(g.play("", m, true));
        }
        assert_eq!(g.outcome().unwrap().why, "repetition");
    }
}
