//! Board facts behind a Brilliant: what a move leaves en prise, measured with a real
//! exchange evaluation (legal moves only, so pins and king safety count).
use shakmaty::{Chess, Color, Move, Position, Role, Square};

pub fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}

/// Material gained by a capture move itself (captured piece plus promotion bonus).
fn capture_gain(m: &Move) -> i32 {
    m.capture().map_or(0, value) + m.promotion().map_or(0, |p| value(p) - 1)
}

/// Least valuable legal capture onto `sq` for the side to move.
fn cheapest_capture(pos: &Chess, sq: Square) -> Option<Move> {
    pos.legal_moves()
        .into_iter()
        .filter(|m| m.to() == sq && m.is_capture() && !m.is_en_passant())
        .min_by_key(|m| (value(m.role()), m.promotion().is_none()))
}

/// What the side to move wins on `sq` by continuing the exchange there (each side takes
/// with its cheapest piece and may stop at any point, so never below 0).
fn exchange(pos: &Chess, sq: Square, depth: u32) -> i32 {
    if depth == 0 {
        return 0;
    }
    let Some(m) = cheapest_capture(pos, sq) else {
        return 0;
    };
    let mut next = pos.clone();
    next.play_unchecked(m);
    let reply = if next.is_checkmate() {
        0
    } else {
        exchange(&next, sq, depth - 1)
    };
    (capture_gain(&m) - reply).max(0)
}

/// Net material the side to move wins with capture `m`, given best play in the exchange.
pub fn see(pos: &Chess, m: &Move) -> i32 {
    let mut next = pos.clone();
    next.play_unchecked(*m);
    if next.is_checkmate() {
        return capture_gain(m);
    }
    capture_gain(m) - exchange(&next, m.to(), 16)
}

/// The best capture the side to move has against a knight, bishop, rook or queen,
/// as (move, net gain).
pub fn best_offer_capture(pos: &Chess) -> Option<(Move, i32)> {
    pos.legal_moves()
        .into_iter()
        .filter(|m| {
            m.capture()
                .is_some_and(|r| !matches!(r, Role::Pawn | Role::King))
        })
        .map(|m| {
            let g = see(pos, &m);
            (m, g)
        })
        .max_by_key(|&(_, g)| g)
}

/// Best net gain over all captures for the side to move (any target).
pub fn best_capture_gain(pos: &Chess) -> i32 {
    pos.legal_moves()
        .into_iter()
        .filter(|m| m.is_capture())
        .map(|m| see(pos, &m))
        .max()
        .unwrap_or(0)
        .max(0)
}

pub fn material(pos: &Chess, c: Color) -> i32 {
    let b = pos.board();
    [
        Role::Pawn,
        Role::Knight,
        Role::Bishop,
        Role::Rook,
        Role::Queen,
    ]
    .iter()
    .map(|&r| value(r) * (b.by_role(r) & b.by_color(c)).count() as i32)
    .sum()
}

/// What a move offers the opponent. All material in pawns.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// Best net gain for the opponent by taking a knight, bishop, rook or queen.
    pub gain: i32,
    /// What the move itself took.
    pub captured: i32,
    /// The offered piece is the one that just moved.
    pub moved_piece: bool,
    /// Square of the offered piece.
    pub square: Square,
    /// After the opponent takes, the best capture the mover has back (net).
    pub regain: i32,
    /// After the opponent takes, the mover can mate in one.
    pub mate_after_accept: bool,
    /// The mover's own best capture if it were their turn again (a counter-threat).
    pub threat: i32,
}

impl Offer {
    /// Material the mover is down after the offer is taken and they take back what they can.
    pub fn net_after_regain(&self) -> i32 {
        self.captured - self.gain + self.regain
    }
}

fn mate_in_one(pos: &Chess) -> bool {
    pos.legal_moves().into_iter().any(|m| {
        let mut p = pos.clone();
        p.play_unchecked(m);
        p.is_checkmate()
    })
}

/// The offer a move leaves on the board (`after` = position after `mv`), if it is
/// at least two pawns and more than the move itself took.
pub fn offer(mv: &Move, after: &Chess) -> Option<Offer> {
    if after.is_checkmate() {
        return None;
    }
    let (take, gain) = best_offer_capture(after)?;
    let captured = capture_gain(mv);
    if gain < 2 || gain <= captured {
        return None;
    }
    let mut accepted = after.clone();
    accepted.play_unchecked(take);
    let regain = best_capture_gain(&accepted);
    let threat = after
        .clone()
        .swap_turn()
        .map(|p| best_capture_gain(&p))
        .unwrap_or(0);
    Some(Offer {
        gain,
        captured,
        moved_piece: take.to() == mv.to(),
        square: take.to(),
        regain,
        mate_after_accept: mate_in_one(&accepted),
        threat,
    })
}

/// Inputs of the Brilliant model for one move. Win chances are the plain curve, mover's view.
#[derive(Debug, Clone, PartialEq)]
pub struct Features {
    pub offer: Offer,
    /// The offered piece already stood en prise on the same square a move ago.
    pub stale: bool,
    /// The engine's top move.
    pub best: bool,
    /// Win-chance loss against the engine's best line.
    pub loss: f64,
    pub wp_after: f64,
    /// Win chances with the engine's second choice instead (0 if there was none).
    pub wp_second: f64,
    /// Mover's material lead before the move.
    pub lead: i32,
    pub legal_moves: usize,
}

/// Names of `Features::vector`, in order (the benchmark writes them as CSV columns).
pub const NAMES: [&str; N] = [
    "moved",
    "stale",
    "mate",
    "best",
    "loss",
    "net2",
    "lead",
    "lead_hi",
    "counter",
    "wa",
    "wa_lo",
    "wa_hi",
    "sec_win",
    "sec_wp",
    "gap",
    "capt",
    "gain4",
    "nleg",
    "moved_net2neg",
    "loss_big",
];
pub const N: usize = 20;

impl Features {
    pub fn vector(&self) -> [f64; N] {
        let o = &self.offer;
        let b = |x: bool| x as i32 as f64;
        let net2 = o.net_after_regain();
        [
            b(o.moved_piece),
            b(self.stale),
            b(o.mate_after_accept),
            b(self.best),
            self.loss,
            net2.clamp(-4, 3) as f64,
            self.lead.clamp(-3, 6) as f64,
            b(self.lead >= 2),
            b(o.threat >= o.gain),
            self.wp_after / 100.0,
            b(self.wp_after < 50.0),
            b(self.wp_after >= 97.0),
            b(self.wp_second >= 93.0),
            self.wp_second / 100.0,
            (self.wp_after - self.wp_second).clamp(-30.0, 60.0) / 100.0,
            b(o.captured > 0),
            b(o.gain >= 4),
            (self.legal_moves.max(1) as f64).ln(),
            b(o.moved_piece && net2 < 0),
            b(self.loss > 3.0),
        ]
    }

    /// Chance (0..1) that chess.com calls this move Brilliant.
    pub fn probability(&self) -> f64 {
        let z = INTERCEPT
            + self
                .vector()
                .iter()
                .zip(WEIGHTS)
                .map(|(x, w)| x * w)
                .sum::<f64>();
        1.0 / (1.0 + (-z).exp())
    }
}

/// Logistic model fitted on chess.com's own labels (see tools/src/bin/brilliant_bench.rs).
const INTERCEPT: f64 = -7.4535;
#[rustfmt::skip]
const WEIGHTS: [f64; N] = [
    1.1635, -0.8800, 0.5782, 0.5249, -0.1141, -0.3507, -0.0161, -0.9156, -0.5974, 1.2714,
    -1.1139, -0.0489, -0.8502, 0.9748, 0.2551, 0.6236, 0.1930, 1.5509, -0.1503, 0.1894,
];
/// Probability at which a move is called Brilliant.
pub const THRESHOLD: f64 = 0.6;
/// Moves losing more than this (win-chance points) are never Brilliant.
pub const MAX_LOSS: f64 = 12.0;
/// Nor moves leaving the mover worse than this (win chances, about -0.5).
pub const MIN_AFTER: f64 = 45.0;
/// Nor moves by a side already this far ahead in material: chess.com doesn't star sacrifices
/// in games that are long decided (common in low-rated games, where pieces hang freely).
pub const MAX_LEAD: i32 = 6;

/// The model's inputs for move `i` of a game (`positions[i]` -> `positions[i + 1]`, played as
/// `uci`), or None
/// when the move can't be Brilliant: nothing offered, a promotion, played out of check,
/// clearly worse than the engine's choice, or the game already decided on material.
pub fn features(
    positions: &[Chess],
    i: usize,
    mv: &Move,
    uci: &str,
    before: &crate::review::PosEval,
    after: &crate::review::PosEval,
) -> Option<Features> {
    let (pos, next) = (&positions[i], &positions[i + 1]);
    if pos.is_check() || mv.promotion().is_some() {
        return None;
    }
    let us = pos.turn();
    let wp_after = after.score.win_pct_for(us);
    let loss = (before.score.win_pct_for(us) - wp_after).max(0.0);
    if loss > MAX_LOSS || wp_after < MIN_AFTER {
        return None;
    }
    let lead = material(pos, us) - material(pos, !us);
    if lead >= MAX_LEAD {
        return None;
    }
    let offer = offer(mv, next)?;
    let stale = !offer.moved_piece
        && i >= 1
        && positions[i - 1].board().piece_at(offer.square) == next.board().piece_at(offer.square)
        && positions[i - 1]
            .legal_moves()
            .iter()
            .any(|m| m.to() == offer.square && see(&positions[i - 1], m) >= 2);
    let best = before.best.as_deref() == Some(uci);
    Some(Features {
        offer,
        stale,
        best,
        loss,
        wp_after,
        wp_second: before.second.map_or(0.0, |s| s.win_pct_for(us)),
        lead,
        legal_moves: pos.legal_moves().len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse;

    fn offer_at(pgn: &str, ply: usize) -> Option<Offer> {
        let g = parse(pgn).unwrap();
        offer(&g.moves[ply].mv, &g.positions[ply + 1])
    }

    #[test]
    fn bishop_sac_on_f7() {
        // 3. Bxf7+: the king takes a bishop for a pawn.
        let o = offer_at("1. e4 e5 2. Bc4 Nc6 3. Bxf7+", 4).unwrap();
        assert_eq!((o.gain, o.captured, o.moved_piece), (3, 1, true));
    }

    #[test]
    fn quiet_and_traded_moves_offer_nothing() {
        assert!(offer_at("1. e4", 0).is_none());
        // A defended pawn trade isn't an offer.
        assert!(offer_at("1. e4 d5 2. exd5", 2).is_none());
        // A knight attacked but defended by a pawn: taking it with a bishop only trades.
        assert!(offer_at("1. e4 e5 2. Nf3 Nc6 3. d4 Bb4+ 4. c3 Ba5 5. Nbd2", 8).is_none());
    }

    #[test]
    fn exchange_counts_recaptures() {
        // Legal's trap: 5. Nxe5 leaves the queen to ...Bxd1, but White takes the bishop back.
        let g = parse("1. e4 e5 2. Nf3 d6 3. Bc4 Bg4 4. Nc3 g6 5. Nxe5").unwrap();
        let o = offer(&g.moves[8].mv, &g.positions[9]).unwrap();
        assert_eq!((o.gain, o.captured), (9 - 3, 1));
        assert!(!o.moved_piece);
    }

    #[test]
    fn no_brilliant_when_already_decided() {
        use crate::review::PosEval;
        use crate::score::Score;
        // White is a queen and rook up, then hangs the bishop with 2. Bxf7+.
        let g = parse("[FEN \"r1b1kbn1/pppp1ppp/2n5/4p3/2B1P3/8/PPPP1PPP/RNBQK1NR w KQq - 0 1\"]\n\n1. Bxf7+ *").unwrap();
        let ev = |cp| PosEval {
            score: Score::Cp(cp),
            best: Some("c4f7".into()),
            second: None,
        };
        assert!(offer(&g.moves[0].mv, &g.positions[1]).is_some());
        assert!(features(
            &g.positions,
            0,
            &g.moves[0].mv,
            "c4f7",
            &ev(1500),
            &ev(1500)
        )
        .is_none());
    }

    #[test]
    fn mating_queen_offer() {
        // Opera game: 16. Qb8+ Nxb8 17. Rd8#.
        let g = parse("1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+").unwrap();
        let o = offer(&g.moves[30].mv, &g.positions[31]).unwrap();
        assert!(o.moved_piece && o.mate_after_accept);
        assert_eq!(o.gain, 9);
    }
}
